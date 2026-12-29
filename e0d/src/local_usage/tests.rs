use super::*;
use crate::local_usage::{Totals, hour, read};
use chrono::{DateTime, Utc};
use serde_json::{Value, json};
use std::{
    io::Write,
    os::unix::fs::{PermissionsExt, symlink},
};

struct Logs {
    _temp: tempfile::TempDir,
    home: PathBuf,
    root: PathBuf,
    codex: PathBuf,
    archive: PathBuf,
    claude: PathBuf,
    at: i64,
}

impl Logs {
    fn new() -> Result<Self> {
        let temp = tempfile::tempdir()?;
        let home = temp.path().canonicalize()?;
        let root = home.join("Library/Application Support/e0");
        let codex = home.join(".codex/sessions/2026/12/28");
        let archive = home.join(".codex/archived_sessions");
        let claude = home.join(".claude/projects/isolated");
        for dir in [&root, &codex, &archive, &claude.join("run/subagents")] {
            fs::create_dir_all(dir)?
        }
        Ok(Self {
            _temp: temp,
            home,
            root,
            codex,
            archive,
            claude,
            at: Utc::now().timestamp_millis(),
        })
    }

    // 每次都重新打开数据库，验证实际持久化的断点，而不依赖上一轮的内存表。
    fn scan(&self) -> Result<Vec<(String, u64)>> {
        let mut db = index::open(&self.root)?;
        let mut offsets = Vec::new();
        let mut files = collect(&self.home, &self.root, &mut HashMap::new());
        while let Some(source) = files.pop() {
            if let Some(mut reader) = source.start(&db)? {
                offsets.push((
                    source
                        .path
                        .file_name()
                        .unwrap()
                        .to_string_lossy()
                        .into_owned(),
                    reader.progress.position,
                ));
                while !reader.batch(&source, &self.root, &mut db)?.0 {}
            }
        }
        Ok(offsets)
    }

    fn totals(&self) -> Result<Totals> {
        read(&self.root, self.at - 61 * 86_400_000, self.at, None)
    }

    fn count(&self) -> Result<(u64, u64)> {
        let data = self.totals()?;
        Ok(data
            .hours
            .iter()
            .chain(&data.older)
            .fold((0, 0), |(requests, tokens), row| {
                (requests + row.requests, tokens + row.counts.tokens())
            }))
    }
}
fn stamp(at: i64) -> String {
    DateTime::from_timestamp_millis(at).unwrap().to_rfc3339()
}
fn header(session: &str, parent: Option<&str>, model: &str) -> String {
    let meta = json!({"type":"session_meta","payload":{"id":session,"forked_from_id":parent}});
    let context = json!({"type":"turn_context","payload":{"model":model}});
    format!("{meta}\n{context}\n")
}
fn usage(at: i64, total: u64) -> String {
    let record = json!({"timestamp":stamp(at),"type":"event_msg","payload":{"type":"token_count","info":{
        "total_token_usage":{"total_tokens":total},
        "last_token_usage":{"input_tokens":10,"cached_input_tokens":7,"output_tokens":6,"reasoning_output_tokens":1,"total_tokens":16}}}});
    format!("{record}\n")
}
fn answer(at: i64, request: &str, cwd: &Path) -> Value {
    json!({"type":"assistant","cwd":cwd,"timestamp":stamp(at),"requestId":request,"sessionId":"claude-session-private",
        "message":{"id":"private-message-id","model":"claude-sonnet-4-6","content":[{"text":"仅用于检测正文泄露"}],
            "usage":{"input_tokens":9,"output_tokens":11,"cache_creation_input_tokens":13,"cache_read_input_tokens":17}}})
}
fn append(path: &Path, data: &[u8]) -> Result<()> {
    OpenOptions::new()
        .append(true)
        .open(path)?
        .write_all(data)?;
    Ok(())
}

#[test]
fn incremental_complete_lines_context_and_replacement() -> Result<()> {
    let logs = Logs::new()?;
    let path = logs.codex.join("rollout-a.jsonl");
    let text = header("session-a", None, "gpt-6.3-astra")
        + &usage(logs.at - 2000, 16)
        + &usage(logs.at - 1000, 16);
    let second = usage(logs.at, 32);
    fs::write(&path, text.clone() + &second[..56])?;
    assert_eq!(logs.scan()?[0].1, 0);
    assert_eq!(logs.count()?, (1, 16));
    assert!(logs.scan()?.is_empty());
    append(&path, &second.as_bytes()[56..])?;
    assert_eq!(logs.scan()?[0].1, text.len() as u64);
    assert_eq!(logs.count()?, (2, 32));
    let next = format!(
        "{{\"type\":\"turn_context\",\"payload\":{{\"model\":\"gpt-6-sol\"}}}}\n{}",
        usage(logs.at, 48)
    );
    append(&path, next.as_bytes())?;
    assert_eq!(logs.scan()?[0].1, (text.len() + second.len()) as u64);
    assert!(
        logs.totals()?
            .hours
            .iter()
            .any(|row| row.model == "gpt-6-sol" && row.counts.tokens() == 16)
    );
    fs::write(
        &path,
        header("session-b", None, "gpt-6-sol") + &usage(logs.at, 16),
    )?;
    assert_eq!(logs.scan()?[0].1, 0);
    assert_eq!(logs.count()?, (4, 64), "不同会话用量相同也必须计入");
    Ok(())
}

#[test]
fn compressed_then_archived_resumed_and_removed_never_recounts_or_forgets() -> Result<()> {
    let logs = Logs::new()?;
    let plain = logs.codex.join("rollout-a.jsonl");
    let packed = plain.with_extension("jsonl.zst");
    let old = logs.at - 70 * 86_400_000;
    let text = header("session-a", None, "gpt-6.3-astra") + &usage(old, 16);
    fs::write(&plain, &text)?;
    logs.scan()?;
    assert_eq!(logs.count()?, (1, 16));
    let compressed = zstd::encode_all(text.as_bytes(), 1)?;
    fs::write(&packed, &compressed)?;
    logs.scan()?;
    assert_eq!(logs.count()?, (1, 16));
    let archived = logs.archive.join("rollout-other-name.jsonl.zst");
    fs::rename(&packed, &archived)?;
    fs::remove_file(&plain)?;
    assert!(logs.scan()?.is_empty());
    let tail = usage(logs.at, 32);
    append(&archived, &zstd::encode_all(tail.as_bytes(), 1)?)?;
    assert_eq!(logs.scan()?[0].1, compressed.len() as u64);
    assert_eq!(logs.count()?, (2, 32));
    fs::write(&plain, text + &tail + &usage(logs.at, 48))?;
    logs.scan()?;
    assert_eq!(logs.count()?, (3, 48));
    fs::remove_file(archived)?;
    fs::remove_file(plain)?;
    assert!(logs.scan()?.is_empty());
    let data = logs.totals()?;
    assert_eq!(data.older[0].requests, 1);
    assert_eq!(data.hours[0].requests, 2);
    assert_eq!(data.minutes, vec![(0, 32)]);
    Ok(())
}

#[test]
fn forked_replays_restore_the_parent_hour_in_either_order() -> Result<()> {
    for child_first in [true, false] {
        let logs = Logs::new()?;
        let parent = logs.archive.join("rollout-parent.jsonl.zst");
        let child = logs.codex.join("rollout-fork.jsonl");
        let earlier = logs.at - 33 * 3_600_000;
        let original = header("root", None, "gpt-6.3-astra") + &usage(earlier, 16);
        let replay = header("child", Some("root"), "gpt-6.3-astra")
            + &usage(logs.at, 16)
            + &usage(logs.at, 32);
        let main = || fs::write(&parent, zstd::encode_all(original.as_bytes(), 1)?);
        let fork = || fs::write(&child, &replay);
        if child_first {
            fork()?
        } else {
            main()?
        }
        logs.scan()?;
        if child_first {
            main()?
        } else {
            fork()?
        }
        logs.scan()?;
        assert_eq!(logs.count()?, (2, 32));
        let totals = read(
            &logs.root,
            earlier - 3600000,
            logs.at,
            Some((earlier - 1000, earlier)),
        )?;
        assert_eq!(totals.minutes, vec![(0, 16)]);
        assert_eq!(totals.yesterday[0].counts.tokens(), 16);
        assert!(
            totals
                .hours
                .iter()
                .any(|r| r.hour == hour(earlier).unwrap() && r.requests == 1)
        );
        let grandchild = json!({"type":"session_meta","payload":{"id":"next","source":{"subagent":{"thread_spawn":{"parent_thread_id":"child"}}}}});
        fs::write(
            logs.codex.join("rollout-next.jsonl"),
            format!("{grandchild}\n{replay}{}", usage(logs.at, 48)),
        )?;
        logs.scan()?;
        assert_eq!(logs.count()?, (3, 48));
    }
    Ok(())
}

#[test]
fn claude_is_keyed_by_message_and_request_including_subagents_but_excludes_our_cwd() -> Result<()> {
    let logs = Logs::new()?;
    let project = logs.home.join("work");
    let first = answer(logs.at, "request-a", &project);
    let file = logs.claude.join("sample.jsonl");
    let second = answer(logs.at, "request-b", &project);
    let mut third = first.clone();
    third["message"]["id"] = json!("second-private-message");
    let mut fake = answer(logs.at, "never-user", &project);
    fake["type"] = json!("user");
    fs::write(&file, format!("{first}\n{first}\n{second}\n{fake}\n"))?;
    fs::write(
        logs.claude.join("run/subagents/child.jsonl"),
        format!("{first}\n{third}\n"),
    )?;
    let mut internal = answer(logs.at, "our-account", &logs.root.join("work/core"));
    internal["sessionId"] = json!("member-owned");
    let mut no_context = answer(logs.at, "our-next", &project);
    no_context.as_object_mut().unwrap().remove("cwd");
    fs::write(
        logs.claude.join("member.jsonl"),
        format!("{internal}\n{no_context}\n"),
    )?;
    let other = answer(logs.at, "external", &logs.root.with_file_name("e0-similar"));
    fs::write(logs.claude.join("other.jsonl"), format!("{other}\n"))?;
    logs.scan()?;
    assert_eq!(logs.count()?, (4, 200));
    let mut complete = first.clone();
    complete["message"]["usage"]["output_tokens"] = json!(15);
    append(&file, format!("{complete}\n{first}\n").as_bytes())?;
    logs.scan()?;
    assert_eq!(logs.count()?, (4, 204));
    fs::remove_dir_all(&logs.claude)?;
    logs.scan()?;
    assert_eq!(logs.count()?, (4, 204));
    Ok(())
}

#[test]
fn only_allowed_regular_logs_contribute_no_transcript_or_plain_identifiers_persist() -> Result<()> {
    let logs = Logs::new()?;
    let stamp = usage(logs.at, 16);
    let log = header("private-session-value", None, "gpt-6-sol") + &stamp;
    let outside = logs.home.join("unrelated");
    fs::create_dir(&outside)?;
    let auth = outside.join("rollout-unrelated.jsonl");
    fs::write(&auth, &log)?;
    symlink(&auth, logs.codex.join("rollout-link.jsonl"))?;
    fs::hard_link(&auth, logs.archive.join("rollout-hard-link.jsonl"))?;
    symlink(&outside, logs.archive.join("subdir"))?;
    fs::write(logs.home.join(".codex/auth.json"), &log)?;
    fs::write(logs.codex.join("random.jsonl"), &log)?;
    fs::write(
        logs.claude.join("not-usage.json"),
        answer(logs.at, "unused", &logs.home).to_string(),
    )?;
    fs::write(logs.codex.join("rollout-poison.jsonl"),json!({"type":"response_item","payload":{
        "type":"message","model":"private-model","text":stamp,"content":[serde_json::from_str::<Value>(&stamp)?]}}).to_string())?;
    logs.scan()?;
    assert_eq!(logs.count()?, (0, 0));
    fs::write(logs.codex.join("rollout-private-filename.jsonl"), &log)?;
    fs::write(
        logs.claude.join("private-filename.jsonl"),
        answer(logs.at, "private-request", &logs.home).to_string(),
    )?;
    logs.scan()?;
    assert_eq!(logs.count()?, (2, 66));
    let bytes = fs::read(logs.root.join("local-usage.sqlite"))?;
    for token in [
        "仅用于检测正文泄露",
        "private-session-value",
        "claude-session-private",
        "private-message-id",
        "private-request",
        "private-filename",
        logs.home.to_str().unwrap(),
    ] {
        assert!(!bytes.windows(token.len()).any(|s| s == token.as_bytes()));
    }
    assert_eq!(
        fs::metadata(logs.root.join("local-usage.sqlite"))?
            .permissions()
            .mode()
            & 0o777,
        0o600
    );
    Ok(())
}

#[test]
fn newest_first_and_then_no_rescan_for_unchanged_files() -> Result<()> {
    let logs = Logs::new()?;
    let old = logs.codex.join("rollout-old.jsonl");
    fs::write(
        &old,
        header("old", None, "gpt-6-sol") + &usage(logs.at - 86_400_000, 16),
    )?;
    fs::File::open(&old)?.set_modified(SystemTime::now() - Duration::from_secs(86_400))?;
    let new = logs.claude.join("new.jsonl");
    fs::write(&new, answer(logs.at, "new", &logs.home).to_string())?;
    let mut previous = HashMap::new();
    assert_eq!(
        collect(&logs.home, &logs.root, &mut previous)
            .pop()
            .unwrap()
            .path,
        new
    );
    assert!(collect(&logs.home, &logs.root, &mut previous).is_empty());
    assert_eq!(logs.scan()?[0].0, "new.jsonl");
    assert!(logs.scan()?.is_empty());
    append(&old, usage(logs.at, 32).as_bytes())?;
    let files = collect(&logs.home, &logs.root, &mut previous);
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].path, old);
    Ok(())
}

#[test]
fn late_parent_cwd_excludes_already_seen_claude_children_and_future_appends() -> Result<()> {
    let logs = Logs::new()?;
    let child = logs.claude.join("run/subagents/agent-1.jsonl");
    let mut msg = answer(logs.at, "without-cwd", &logs.root);
    msg.as_object_mut().unwrap().remove("cwd");
    fs::write(&child, format!("{msg}\n"))?;
    logs.scan()?;
    let parent = json!({"type":"user","cwd":logs.root.join("native/claude/core"),"sessionId":"claude-session-private"});
    fs::write(logs.claude.join("run.jsonl"), format!("{parent}\n"))?;
    logs.scan()?;
    assert_eq!(logs.count()?, (0, 0));
    msg["requestId"] = json!("child-next");
    append(&child, format!("{msg}\n").as_bytes())?;
    logs.scan()?;
    assert_eq!(logs.count()?, (0, 0));
    Ok(())
}

#[test]
fn parent_link_may_arrive_after_both_ends_of_a_fork_chain() -> Result<()> {
    let logs = Logs::new()?;
    for (name, parent) in [
        ("root", None),
        ("child", Some("middle")),
        ("middle", Some("root")),
    ] {
        fs::write(
            logs.codex.join(format!("rollout-{name}.jsonl")),
            header(name, parent, "gpt-6-sol") + &usage(logs.at, 16),
        )?;
        logs.scan()?;
    }
    assert_eq!(logs.count()?, (1, 16));
    Ok(())
}

#[test]
fn earlier_hours_and_last_millisecond_of_the_comparison_window_are_exact() -> Result<()> {
    let logs = Logs::new()?;
    let start = hour(logs.at - 30 * 3_600_000).unwrap();
    let end = start + 3_600_000 + 42_000;
    let mut lines = header("time", None, "gpt-6.2-sol");
    for (i, at) in [
        start - 1,
        start,
        start + 3_599_999,
        end,
        end + 1,
        logs.at - 3_600_000,
        logs.at - 3_599_999,
        logs.at,
    ]
    .into_iter()
    .enumerate()
    {
        lines += &usage(at, (i as u64 + 1) * 16)
    }
    fs::write(logs.codex.join("rollout-times.jsonl"), lines)?;
    logs.scan()?;
    let data = read(&logs.root, start - 3_600_000, logs.at, Some((start, end)))?;
    assert_eq!(
        data.yesterday
            .iter()
            .map(|r| r.counts.tokens())
            .sum::<u64>(),
        48
    );
    assert_eq!(data.minutes, vec![(0, 16), (59, 16)]);
    assert!(
        data.hours
            .iter()
            .any(|r| r.hour == start && r.requests == 2)
    );
    assert_eq!(logs.count()?, (8, 128));
    Ok(())
}

#[test]
fn a_panel_read_during_first_index_creation_does_not_block_member_totals() -> Result<()> {
    let logs = Logs::new()?;
    fs::File::create(logs.root.join("local-usage.sqlite"))?;
    assert!(logs.totals()?.hours.is_empty());
    fs::write(
        logs.codex.join("rollout-first.jsonl"),
        header("first", None, "gpt-6-sol") + &usage(logs.at, 16),
    )?;
    logs.scan()?;
    assert_eq!(logs.count()?, (1, 16));
    Ok(())
}

#[test]
fn a_record_split_across_appended_zstd_frames_resumes_from_a_safe_boundary() -> Result<()> {
    let logs = Logs::new()?;
    let file = logs.archive.join("rollout-split.jsonl.zst");
    let head = header("split", None, "gpt-6-sol") + &usage(logs.at, 16);
    let initial = zstd::encode_all(head.as_bytes(), 1)?;
    fs::write(&file, &initial)?;
    logs.scan()?;
    let record = usage(logs.at, 32);
    append(&file, &zstd::encode_all(&record.as_bytes()[..75], 1)?)?;
    logs.scan()?;
    assert_eq!(logs.count()?, (1, 16));
    assert!(logs.scan()?.is_empty());
    append(&file, &zstd::encode_all(&record.as_bytes()[75..], 1)?)?;
    assert_eq!(logs.scan()?[0].1, initial.len() as u64);
    assert_eq!(logs.count()?, (2, 32));
    Ok(())
}

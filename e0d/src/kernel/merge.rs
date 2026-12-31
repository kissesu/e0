//! 只有这里可以跑全量和更新项目 main。成员不能传命令、远端或提交号。
//! 所有 Git 操作在独立仓库中完成，不切换项目工作副本的分支。
use crate::{
    checklist::{self, check, preflight, review},
    control,
    db::*,
    environment::{self, git, git_command},
    improve::check::Replay,
};
use anyhow::{Context, Result, bail, ensure};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::atomic::{AtomicBool, Ordering},
};

mod release;
pub(crate) use release::loaded;
#[cfg(test)]
pub(crate) use release::packaged;
// 源码授权修订后，尚未完成的 e0 合入和交接不能借新授权继续。
pub(crate) fn revoke(db: &Connection) -> Result<()> {
    release::revoke(db)?;
    for item in query(
        db,
        "SELECT list_id FROM work_merges WHERE project='e0-self' AND stage IN ('queued','sending','merged')",
        [],
    )? {
        crate::queue::finish_task(
            db,
            field(&item, "list_id"),
            crate::queue::TaskState::Failed,
            "改进 e0 的源码授权已变更，已停止自动合并和换版。",
            "host",
            json!({}),
        )?;
    }
    Ok(())
}

fn answer(db: &Connection, list: &str, goal: &str, text: &str) -> Result<String> {
    if let Some(id) = db.query_row("SELECT proof FROM work_items WHERE list_id=? AND kind='reply' AND completed_at IS NOT NULL",[list],|r|r.get::<_,String>(0)).optional()?{
        return Ok(id)
    }
    let co = crate::goals::coordinator(db, goal)?;
    let reply = message(db, list, &co, "answer", text, json!({}))?;
    db.execute(
        "UPDATE artifacts SET message_id=? WHERE task_id=? AND message_id=''",
        params![reply, list],
    )?;
    Ok(reply)
}

pub(crate) fn admit(db: &Connection, task: &str) -> Result<()> {
    let Some(row)=query(db,"SELECT l.task_id,l.project,l.space,l.candidate,t.rev,t.goal_id,t.origin,
        json_extract(e.data,'$.tree_hash') tree_hash FROM work_lists l JOIN tasks t ON t.id=l.task_id
        JOIN work_items v ON v.list_id=l.task_id AND v.kind='independent' AND v.completed_at IS NOT NULL
        JOIN events e ON e.id=v.proof AND e.kind='work.reviewed' AND e.task_id=l.task_id
        WHERE l.flow_id=(SELECT flow_id FROM tasks WHERE id=?) AND l.mode IN ('code','fix')
        AND t.state IN ('running','queued','waiting') AND t.worktree=l.space AND l.candidate<>'' AND l.candidate<>l.base
        AND json_extract(e.data,'$.commit')=l.candidate AND json_extract(e.data,'$.passed')=1 AND json_extract(e.data,'$.rev')=t.rev
        AND NOT EXISTS(SELECT 1 FROM work_merges q WHERE q.list_id=l.task_id)
        AND NOT EXISTS(SELECT 1 FROM work_items i WHERE i.list_id=l.task_id AND i.completed_at IS NULL
            AND (i.section='do' OR i.kind='review'))
        AND NOT EXISTS(SELECT 1 FROM tasks a JOIN jobs j ON j.task_id=a.id AND j.rev=a.rev
            WHERE a.flow_id=l.flow_id AND j.state IN ('claimed','running','queued','waiting','unknown'))",[task])?.pop()
        else{return Ok(())};
    let list = field(&row, "task_id");
    if !checklist::check::missing(db, list, field(&row, "tree_hash"))?.is_empty() {
        return Ok(());
    }
    db.execute("INSERT INTO work_merges(list_id,rev,space,project,candidate,tree_hash,queued_at) VALUES(?,?,?,?,?,?,?)",
        params![list,row["rev"].as_i64(),field(&row,"space"),field(&row,"project"),field(&row,"candidate"),field(&row,"tree_hash"),now()])?;
    if row["origin"] != "improvement" {
        checklist::add(
            db,
            list,
            "deliver",
            "merge",
            "合并并推送",
            "最新主线的整批检查通过后合入",
        )?;
    }
    let reply = if row["origin"] == "improvement"
        || db.query_row(
            "SELECT EXISTS(SELECT 1 FROM work_items WHERE list_id=? AND kind='full')",
            [list],
            |r| r.get::<_, bool>(0),
        )? {
        None
    } else {
        Some(answer(
            db,
            list,
            field(&row, "goal_id"),
            "已修好，排队合并",
        )?)
    };
    event(
        db,
        "merge.queued",
        list,
        "host",
        json!({"candidate":row["candidate"],"tree_hash":row["tree_hash"],"message_id":reply}),
    )?;
    Ok(())
}

pub(crate) fn withdraw(db: &Connection, list: &str) -> Result<()> {
    if db.execute("DELETE FROM work_merges WHERE list_id=?", [list])? > 0 {
        crate::improve::end_observation(db, Some(list))?;
        db.execute(
            "DELETE FROM work_items WHERE list_id=? AND kind='merge'",
            [list],
        )?;
        release::revoke(db)?;
    }
    Ok(())
}

// 有人等回复时，后台修复只能随同一批前台候选合入。已经发出的推送始终先核对回执。
const PENDING:&str="WITH ready AS (SELECT q.*,q.rowid position,t.goal_id,t.origin,l.mode FROM work_merges q JOIN work_lists l ON l.task_id=q.list_id AND l.space=q.space AND l.candidate=q.candidate
    JOIN tasks t ON t.id=l.task_id AND t.rev=q.rev AND t.worktree=q.space LEFT JOIN goals g ON g.id=t.goal_id
    WHERE q.stage IN ('queued','sending') AND t.state='waiting' AND coalesce(g.state,'active')='active'
    AND (q.project<>'e0-self' OR NOT EXISTS(SELECT 1 FROM work_releases WHERE stage IN ('building','awaiting','ready','installing')))
    AND NOT EXISTS(SELECT 1 FROM work_blocks WHERE list_id=q.list_id)
    AND NOT EXISTS(SELECT 1 FROM work_items i WHERE i.list_id=q.list_id AND i.completed_at IS NULL AND i.section IN ('do','check') AND i.kind<>'full')
    AND NOT EXISTS(SELECT 1 FROM tasks a JOIN jobs j ON j.task_id=a.id AND j.rev=a.rev
        WHERE a.flow_id=l.flow_id AND j.state IN ('claimed','running','queued','waiting','unknown')))
    SELECT q.* FROM ready q WHERE (q.origin<>'improvement' OR q.stage='sending'
        OR NOT EXISTS(SELECT 1 FROM foreground_waiting)
        OR EXISTS(SELECT 1 FROM ready h WHERE h.origin='human' AND h.project=q.project AND h.stage='queued'))";

pub(crate) fn needed(store: &Store) -> Result<bool> {
    store.read(|db| {
        Ok(release::needed(db)? || !query(db, &format!("{PENDING} LIMIT 1"), [])?.is_empty())
    })
}

fn current_items(db: &Connection, items: &[Value]) -> Result<()> {
    for item in items {
        let list = required(item, "list_id")?;
        let live = one(db, &format!("{PENDING} AND q.list_id=?"), [list])
            .context("合并工作已暂停或撤回")?;
        ensure!(
            live["space"] == item["space"]
                && live["candidate"] == item["candidate"]
                && live["rev"] == item["rev"],
            "待合入的提交已变更"
        );
        let row = check::source(db, list)?;
        ensure!(
            row["source"] == item["source"] && row["source_rev"] == item["source_rev"],
            "合并期间项目授权已变化"
        );
    }
    Ok(())
}

pub(crate) fn pending(store: &Store) -> Result<Vec<Value>> {
    store.write(|db| {
        let items = query(
            db,
            &format!("{PENDING} ORDER BY (q.stage='sending') DESC,q.origin='improvement',q.queued_at,q.position"),
            [],
        )?;
        let mut rows: Vec<Value> = vec![];
        for mut item in items {
            if let Some(first) = rows.first()
                && (item["project"] != first["project"] || item["merged"] != first["merged"])
            {
                continue;
            }
            let list = field(&item, "list_id");
            if item["project"] != "e0-self"
                && !checklist::granted(db, field(&item, "goal_id"), field(&item, "project"))?
            {
                crate::queue::finish_task(
                    db,
                    list,
                    crate::queue::TaskState::Failed,
                    "项目已撤回授权，已停止自动合并。",
                    "host",
                    json!({}),
                )?;
                continue;
            }
            let data = check::source(db, list)?;
            item["source"] = data["source"].clone();
            item["source_rev"] = data["source_rev"].clone();
            rows.push(item);
        }
        Ok(rows)
    })
}

fn candidate(store: &Store, item: &Value, repo: &Path) -> Result<()> {
    let list = required(item, "list_id")?;
    let space = required(item, "space")?;
    let commit = required(item, "candidate")?;
    let dir = store.root.join("trees").join(space);
    environment::managed(&store.root, &dir)?;
    let work = dir.join("work");
    let local = dir.join("repo");
    environment::managed(&store.root, &work)?;
    environment::check_tree(&local, &work, &format!("e0/{space}"))?;
    ensure!(
        git(&work, &["rev-parse", "HEAD"])? == commit,
        "工作树已移到其他提交"
    );
    let bundle = dir.join(format!("{commit}.bundle"));
    let info=store.read(|db|one(db,"SELECT json_extract(data,'$.package.sha256') digest,json_extract(data,'$.tree') tree,
        json_extract(data,'$.tree_hash') hash FROM events WHERE task_id=? AND kind='work.candidate'
        AND json_extract(data,'$.space')=? AND json_extract(data,'$.commit')=? ORDER BY seq DESC LIMIT 1",params![list,space,commit]))?;
    ensure!(
        info["hash"] == item["tree_hash"]
            && environment::tree_hash(&work)? == info["hash"]
            && environment::digest(&bundle)? == info["digest"],
        "复核后的候选发生变化"
    );
    let heads = git(
        repo,
        &[
            "bundle",
            "unbundle",
            bundle.to_str().context("候选包路径无效")?,
        ],
    )?;
    ensure!(
        heads == format!("{commit} refs/heads/e0/{space}")
            && git(repo, &["rev-parse", &format!("{commit}^{{tree}}")])? == info["tree"],
        "交回提交与复核的代码树不一致"
    );
    Ok(())
}

// 全量和远端写入是队列唯一的两个外部动作。测试用本地仓库与离线替身。
pub(crate) trait Backend {
    fn main(&mut self, source: &Path, repo: &Path) -> Result<(String, String)>;
    fn suite(
        &mut self,
        store: &Store,
        repo: &Path,
        revision: &str,
        tree: &str,
        items: &[Value],
        current: &dyn Fn() -> Result<()>,
    ) -> Result<(bool, String)>;
    fn publish(
        &mut self,
        source: &Path,
        repo: &Path,
        remote: &str,
        base: &str,
        commit: &str,
    ) -> Result<()>;
}

pub(crate) struct Host;

pub(crate) fn repository_ready(store: &Store, row: &Value) -> Result<()> {
    let path = required(row, "source")?;
    ensure!(
        control::check_scope(&store.root, &json!({"roots":[path]}))?["roots"][0] == path,
        "项目目录已变化"
    );
    let repo = preflight::workspace()?;
    environment::init(repo.path())?;
    Host.main(Path::new(path), repo.path())?;
    Ok(())
}

fn origin(source: &Path) -> Result<String> {
    let url = git(source, &["remote", "get-url", "origin"])?;
    ensure!(
        !url.is_empty()
            && !url.starts_with('-')
            && !url.contains(['\r', '\n'])
            && git(source, &["remote", "get-url", "--push", "--all", "origin"])? == url,
        "请配置唯一的同源 origin"
    );
    Ok(url)
}

fn remote(repo: &Path, url: &str, op: &str, branch: &str) -> Result<()> {
    // 只在宿主新建的仓库中使用项目原有的 origin。禁止外部协议、钩子、交互和非快进更新。
    // 同包 Git 只含本地主程序。网络操作用系统 Git 的传输助手和本人已配置的非交互凭据。
    let mut cmd = Command::new("/usr/bin/git");
    cmd.env_clear()
        .current_dir(repo)
        .env("PATH", "/usr/bin:/bin:/usr/local/bin:/opt/homebrew/bin")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_ASKPASS", "/usr/bin/false")
        .env(
            "GIT_SSH_COMMAND",
            "/usr/bin/ssh -o BatchMode=yes -o ConnectTimeout=15",
        )
        .env("GIT_ALLOW_PROTOCOL", "ssh:https");
    for name in ["HOME", "SSH_AUTH_SOCK"] {
        if let Some(value) = std::env::var_os(name) {
            cmd.env(name, value);
        }
    }
    let output = cmd
        .args([
            "-c",
            "core.hooksPath=/dev/null",
            "-c",
            "submodule.recurse=false",
            "-c",
            "credential.interactive=false",
            "-c",
            "http.lowSpeedLimit=1",
            "-c",
            "http.lowSpeedTime=60",
            op,
            "--quiet",
            "--",
            url,
            branch,
        ])
        .stdin(Stdio::null())
        .output()?;
    ensure!(
        output.status.success(),
        "origin/main 同步失败，请检查网络、凭据和快进条件"
    );
    Ok(())
}

fn head(repo: &Path, url: &str) -> Result<String> {
    remote(repo, url, "fetch", "refs/heads/main")?;
    git(repo, &["rev-parse", "--verify", "FETCH_HEAD^{commit}"])
}

impl Backend for Host {
    fn main(&mut self, source: &Path, repo: &Path) -> Result<(String, String)> {
        let url = origin(source)?;
        let base = head(repo, &url)?;
        Ok((base, sha(&url)))
    }
    fn publish(
        &mut self,
        source: &Path,
        repo: &Path,
        endpoint: &str,
        base: &str,
        commit: &str,
    ) -> Result<()> {
        let url = origin(source)?;
        ensure!(
            sha(&url) == endpoint && head(repo, &url)? == base,
            "合入前 origin/main 已推进，保留队列重新核对"
        );
        remote(repo, &url, "push", &format!("{commit}:refs/heads/main"))?;
        ensure!(head(repo, &url)? == commit, "远端 main 未确认本次提交");
        Ok(())
    }

    fn suite(
        &mut self,
        store: &Store,
        repo: &Path,
        revision: &str,
        tree: &str,
        items: &[Value],
        current: &dyn Fn() -> Result<()>,
    ) -> Result<(bool, String)> {
        let row = &items[0];
        let copy = checkout(repo, revision)?;
        let work = copy.path().join("code");
        let cargo = if work.join("e0d/Cargo.toml").is_file() {
            Some("e0d")
        } else if work.join("Cargo.toml").is_file() {
            Some("")
        } else {
            None
        };
        let node = check::node_directory(&work);
        let desktop = node == Some("desktop");
        ensure!(
            cargo.is_some() || node.is_some(),
            "项目缺少支持的全量测试入口"
        );
        let deps = node
            .map(|dir| check::node_dependencies(row, &work, dir))
            .transpose()?;
        if node == Some("") {
            std::os::unix::fs::symlink(deps.as_ref().unwrap(), work.join("node_modules"))?;
        }
        let cache = check::build_cache(store, row, "merge")?;
        let lock = fs::File::open(&cache)?;
        lock.lock()?;
        check::mount(&work, &cache, deps.as_deref().filter(|_| desktop))?;
        let run = Replay {
            store,
            work: &work,
            root: copy.path(),
            tree,
            revision,
            cache: Some(&cache),
            deps: deps.as_deref(),
        };
        let mut passed = vec![];
        let mut stages = vec![];
        // 清单回合的离线测试会加载桌面编排器，干净检出也须先构建它。
        if desktop {
            stages.push(("desktop", "node", vec!["scripts/build.mjs"]));
        }
        if let Some(dir) = cargo {
            stages.push((
                dir,
                "cargo",
                vec!["test", "--offline", "--locked", "--no-fail-fast"],
            ));
        }
        if desktop && cargo == Some("e0d") {
            stages.push((
                "e0d",
                "cargo",
                vec!["build", "--locked", "--offline", "--bin", "e0d"],
            ));
        }
        let mut files = vec![];
        if row["project"] == "e0-self" {
            ensure!(desktop && cargo == Some("e0d"), "缺少 e0 的完整测试入口");
            // 和桌面 test 脚本相同的文件集合。串行复用这次检查的端口，避免窗口启动互相争抢。
            for entry in fs::read_dir(work.join("desktop/tests"))? {
                let name = entry?
                    .file_name()
                    .into_string()
                    .map_err(|_| anyhow::anyhow!("桌面用例路径编码无效"))?;
                if name.ends_with(".test.ts") && !name.starts_with('.') {
                    files.push(format!("tests/{name}"));
                }
            }
            ensure!(!files.is_empty(), "未找到桌面测试");
            files.sort();
            let mut args = vec![
                "node_modules/tsx/dist/cli.mjs",
                "--test",
                "--test-concurrency=1",
            ];
            args.extend(files.iter().map(String::as_str));
            stages.push(("desktop", "node", args));
        } else if let Some(dir) = node {
            stages.push((dir, "npm", vec!["test"]));
        }
        let total = stages.len();
        for (index, (dir, bin, args)) in stages.into_iter().enumerate() {
            let phase = match (bin, args[0]) {
                ("node", "scripts/build.mjs") => "构建桌面端",
                ("cargo", "test") => "宿主测试",
                ("cargo", "build") => "构建宿主",
                ("node", _) => "桌面测试",
                _ => "项目测试",
            };
            store.receipt(|db|{
                current_items(db,items)?;
                event(db,"merge.progress",field(row,"list_id"),"host",
                    json!({"phase":phase,"step":index+1,"total":total,"lists":items.iter().map(|i|&i["list_id"]).collect::<Vec<_>>() }))?;
                Ok(())
            })?;
            let out = run.perform(dir, bin, &args, current)?;
            if !out.success() {
                let text = format!(
                    "{}\n{}",
                    String::from_utf8_lossy(&out.out),
                    String::from_utf8_lossy(&out.err)
                );
                let summary = text
                    .lines()
                    .filter(|s| {
                        s.contains("FAILED")
                            || s.contains("not ok")
                            || s.contains("error")
                            || s.contains("失败")
                    })
                    .take(20)
                    .collect::<Vec<_>>()
                    .join("\n");
                return Ok((
                    false,
                    redact(&format!(
                        "{dir} {bin} 退出码 {}，输出摘要 {}。\n{summary}",
                        out.code,
                        out.digest()
                    )),
                ));
            }
            passed.push(out.digest());
        }
        Ok((true, passed.join(" ")))
    }
}

fn checkout(repo: &Path, revision: &str) -> Result<tempfile::TempDir> {
    let dir = preflight::workspace()?;
    git(
        dir.path(),
        &[
            "clone",
            "-q",
            "--local",
            "--no-hardlinks",
            "--no-checkout",
            "--",
            repo.to_str().context("仓库路径无效")?,
            "code",
        ],
    )?;
    git(
        &dir.path().join("code"),
        &["checkout", "-q", "--detach", revision],
    )?;
    Ok(dir)
}

struct Batch<'a> {
    store: &'a Store,
    repo: &'a Path,
    stop: &'a AtomicBool,
    backend: &'a mut dyn Backend,
    base: &'a str,
    project: &'a str,
    tip: String,
    receipt: String,
    good: Vec<Value>,
}

impl Batch<'_> {
    fn test(&mut self, group: &[Value]) -> Result<()> {
        let mut items = self.good.clone();
        items.extend_from_slice(group);
        let current = || {
            ensure!(!self.stop.load(Ordering::Acquire), "宿主已停止");
            self.store.read(|db| current_items(db, &items))
        };
        current()?;
        let mut commit = self.tip.clone();
        let mut conflict = false;
        for item in group {
            let next = required(item, "candidate")?;
            let merge = git_command(self.repo, &["merge-tree", "--write-tree", &commit, next])?;
            match merge.status.code() {
                Some(0) => {}
                Some(1) => {
                    conflict = true;
                    break;
                }
                _ => bail!("无法确定候选和 main 的共同基线"),
            }
            let tree = std::str::from_utf8(&merge.stdout)?
                .lines()
                .next()
                .context("合并结果缺少代码树")?;
            let subject = format!("合入清单 {}", field(item, "list_id"));
            commit = git(
                self.repo,
                &[
                    "commit-tree",
                    tree,
                    "-p",
                    &commit,
                    "-p",
                    next,
                    "-m",
                    &subject,
                ],
            )?;
        }
        let tree = git(self.repo, &["rev-parse", &format!("{commit}^{{tree}}")])?;
        let cached = if conflict {
            Ok(None)
        } else {
            self.store.read(|db|Ok(query(db,"SELECT passed,receipt,summary FROM work_suites WHERE project=? AND base=? AND tree=?",params![self.project,self.base,tree])?.pop()))
        }?;
        let lists = items.iter().map(|r| &r["list_id"]).collect::<Vec<_>>();
        let (passed, receipt, summary) = if let Some(row) = cached {
            self.store.receipt(|db| {
                current_items(db, &items)?;
                event(
                    db,
                    "merge.suite_reused",
                    field(&group[0], "list_id"),
                    "host",
                    json!({"lists":lists,"tree":tree,"receipt":row["receipt"]}),
                )?;
                Ok(())
            })?;
            (
                row["passed"] == 1,
                field(&row, "receipt").to_owned(),
                field(&row, "summary").to_owned(),
            )
        } else {
            let (ok, reason) = if conflict {
                (false, "当前候选与最新主线或本批其他改动冲突".to_owned())
            } else {
                self.backend
                    .suite(self.store, self.repo, &commit, &tree, &items, &current)?
            };
            let proof=self.store.receipt(|db|{
                current_items(db,&items)?;
                let receipt=event(db,if conflict{"merge.conflict"}else{"merge.suite"},field(&group[0],"list_id"),"host",
                    json!({"base":self.base,"tree":tree,"commit":commit,"passed":ok,"summary":reason,
                        "lists":lists,"candidates":items.iter().map(|r|&r["candidate"]).collect::<Vec<_>>() }))?;
                if !conflict{
                    db.execute("INSERT INTO work_suites VALUES(?,?,?,?,?,?)",params![self.project,self.base,tree,receipt,ok,reason])?;
                }
                Ok(receipt)
            })?;
            (ok, proof, reason)
        };
        if passed {
            self.tip = commit;
            self.receipt = receipt;
            self.good.extend_from_slice(group);
        } else if group.len() == 1 {
            let list = field(&group[0], "list_id");
            self.store.write(|db| {
                current_items(db, group)?;
                review::reject(db, list, &receipt, &summary)
            })?;
        } else {
            // 已通过的一半成为后续试合的起点，最后一次绿灯必须覆盖实际要推送的组合。
            let (left, right) = group.split_at(group.len().div_ceil(2));
            self.test(left)?;
            self.test(right)?;
        }
        Ok(())
    }
}

fn acknowledge(
    store: &Store,
    items: &[Value],
    commit: &str,
    base: &str,
    proof: &str,
) -> Result<()> {
    store.receipt(|db| {
        current_items(db, items)?;
        for item in items {
            let list = field(item, "list_id");
            let receipt = event(
                db,
                "merge.pushed",
                list,
                "host",
                json!({"commit":commit,"base":base,"candidate":item["candidate"],"suite":proof}),
            )?;
            db.execute(
                "UPDATE work_merges SET stage='merged',merged=?,suite=?,base=? WHERE list_id=?",
                params![commit, proof, base, list],
            )?;
            checklist::complete(db, list, "merge", &receipt)?;
            if db.execute("UPDATE work_items SET proof=?,completed_at=? WHERE list_id=? AND kind='full' AND completed_at IS NULL",params![proof,now(),list])?==1{
                checklist::checks(db,list)?;
                if item["origin"] != "improvement" {
                    answer(db,list,field(item,"goal_id"),"全量测试通过，已合并")?;
                }
            }
            if item["origin"] == "improvement" && item["mode"] == "fix" {
                crate::improve::remember(db, list, commit)?;
            }
            db.execute(
                "UPDATE tasks SET progress=?,updated_at=? WHERE id=?",
                params![
                    if item["project"] == "e0-self" {
                        "等待换版"
                    } else {
                        "已合并，正在收回资源"
                    },
                    now(),
                    list
                ],
            )?;
        }
        if items[0]["project"] == "e0-self" {
            db.execute(
                "INSERT OR IGNORE INTO work_releases VALUES(?,?,'building','','',?)",
                params![commit, items[0]["source_rev"].as_i64(), now()],
            )?;
        }
        Ok(())
    })
}

pub(crate) fn process(
    store: &Store,
    stop: &AtomicBool,
    backend: &mut dyn Backend,
    items: &[Value],
) -> Result<bool> {
    let first = &items[0];
    let path = required(first, "source")?;
    let safe = control::check_scope(&store.root, &json!({"roots":[path]}))?;
    ensure!(safe["roots"][0] == path, "项目目录已变化");
    let source = Path::new(path);
    let scratch = preflight::workspace()?;
    let repo = scratch.path();
    environment::init(repo)?;
    let (base, endpoint) = backend.main(source, repo)?;
    let sent = field(first, "merged");
    if !sent.is_empty() {
        ensure!(endpoint == first["remote"], "上次推送所用的远端已变化");
        // 推送成功与回执之间重启，不重复推送，不重复打包。
        if base == sent
            || git_command(repo, &["merge-base", "--is-ancestor", sent, &base])?
                .status
                .success()
        {
            acknowledge(
                store,
                items,
                sent,
                field(first, "base"),
                field(first, "suite"),
            )?;
            return Ok(true);
        }
    }
    let mut accepted = vec![];
    for row in items {
        if let Err(e) = candidate(store, row, repo) {
            let list = field(row, "list_id");
            store.write(|db| {
                current_items(db, std::slice::from_ref(row))?;
                let proof = event(
                    db,
                    "merge.changed",
                    list,
                    "host",
                    json!({"candidate":row["candidate"]}),
                )?;
                review::reject(db, list, &proof, &redact(&e.to_string()))
            })?;
        } else {
            accepted.push(row.clone());
        }
    }
    if accepted.is_empty() {
        return Ok(true);
    }
    store.receipt(|db| {
        current_items(db, &accepted)?;
        event(
            db,
            "merge.batch",
            field(&accepted[0], "list_id"),
            "host",
            json!({
            "lists":accepted.iter().map(|i|&i["list_id"]).collect::<Vec<_>>() }),
        )?;
        Ok(())
    })?;
    let mut batch = Batch {
        store,
        repo,
        stop,
        backend,
        base: &base,
        project: path,
        tip: base.clone(),
        receipt: String::new(),
        good: vec![],
    };
    batch.test(&accepted)?;
    let Batch {
        tip, receipt, good, ..
    } = batch;
    if !good.is_empty() {
        ensure!(!stop.load(Ordering::Acquire), "宿主已停止");
        store.receipt(|db|{
            current_items(db,&good)?;
            for item in &good{
                db.execute("UPDATE work_merges SET stage='sending',merged=?,base=?,suite=?,remote=? WHERE list_id=?",
                    params![tip,base,receipt,endpoint,field(item,"list_id")])?;
            }
            Ok(())
        })?;
        backend.publish(source, repo, &endpoint, &base, &tip)?;
        acknowledge(store, &good, &tip, &base, &receipt)?;
    }
    Ok(true)
}

pub(crate) fn locked(store: &Store) -> Result<Option<fs::File>> {
    let dir = store.root.join("checks");
    environment::managed(&store.root, &dir)?;
    fs::create_dir_all(&dir)?;
    let lock = fs::File::open(&dir)?;
    match lock.try_lock() {
        Ok(()) => Ok(Some(lock)),
        Err(fs::TryLockError::WouldBlock) => Ok(None),
        Err(e) => Err(e.into()),
    }
}

fn suspend(store: &Store, items: &[Value], code: &str) -> Result<()> {
    store.write(|db| {
        for item in items {
            if current_items(db, std::slice::from_ref(item)).is_ok() {
                let list = field(item, "list_id");
                preflight::block(db, list, code)?;
                preflight::waiting(db, list)?;
            }
        }
        Ok(())
    })
}

// 窗口和临时空间是共同环境。锁文件只影响相应候选，不能让同批的其他工作一起挂起。
pub(crate) fn prepared(store: &Store) -> Result<Vec<Value>> {
    let items = pending(store)?;
    if items.is_empty() {
        return Ok(items);
    }
    let work = |i: &Value| {
        store
            .root
            .join("trees")
            .join(field(i, "space"))
            .join("work")
    };
    if let Some(code) = preflight::probe(
        store,
        items
            .iter()
            .any(|i| work(i).join("desktop/package.json").is_file()),
    ) {
        suspend(store, &items, code)?;
        return Ok(vec![]);
    }
    let mut ready = Vec::new();
    for item in items {
        let dir = work(&item);
        if item["stage"] == "queued"
            && let Some(project) = check::node_directory(&dir)
            && check::node_dependencies(&item, &dir, project).is_err()
        {
            suspend(store, std::slice::from_ref(&item), "dependencies")?;
        } else {
            ready.push(item)
        }
    }
    Ok(ready)
}

pub(crate) fn advance(store: &Store, stop: &AtomicBool) -> Result<bool> {
    let Some(_lock) = locked(store)? else {
        return Ok(false);
    };
    if release::advance(store, stop)? {
        return Ok(true);
    }
    let items = prepared(store)?;
    if items.is_empty() {
        return Ok(false);
    }
    let outcome = process(store, stop, &mut Host, &items);
    if outcome.is_err() && !stop.load(Ordering::Acquire) {
        suspend(store, &items, "repository")?;
    }
    outcome
}

#[cfg(test)]
#[test]
fn checkout_runs_the_queue_tree_without_a_branch() -> Result<()> {
    let repo = tempfile::tempdir()?;
    let path = repo.path();
    environment::init(path)?;
    let before = git(path, &["rev-parse", "HEAD"])?;
    fs::write(path.join("清单"), "本批代码")?;
    git(path, &["add", "清单"])?;
    let tree = git(path, &["write-tree"])?;
    let queued = git(
        path,
        &["commit-tree", &tree, "-p", &before, "-m", "队列组合"],
    )?;
    let copy = checkout(path, &queued)?;
    let work = copy.path().join("code");
    assert_eq!(fs::read_to_string(work.join("清单"))?, "本批代码");
    assert_eq!(git(&work, &["rev-parse", "HEAD"])?, queued);
    assert_eq!(git(path, &["rev-parse", "HEAD"])?, before);
    Ok(())
}

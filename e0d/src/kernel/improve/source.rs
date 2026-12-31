//! 换版校验源码摘要和受保护路径。单次失败复现只提取已授权主线的源码。
use super::*;
use crate::environment::{git, git_bytes};
use std::{
    fs,
    io::{Seek, Write},
    path::PathBuf,
    process::Command,
};

const INPUTS: &[&str] = &[
    "desktop/package-lock.json",
    "e0d/Cargo.lock",
    "e0d/Cargo.toml",
    "e0d/src",
    "desktop/package.json",
    "desktop/src",
    "desktop/runtime",
    "desktop/index.html",
    "desktop/tsconfig.json",
    "desktop/scripts/build.mjs",
    "desktop/scripts/package.mjs",
    "desktop/scripts/icon.mjs",
    "desktop/scripts/bridge.mjs",
    "desktop/scripts/presence.mjs",
];

pub(crate) fn digest(work: &Path) -> Result<String> {
    fn visit(at: &Path, root: &Path, files: &mut Vec<(String, String)>) -> Result<()> {
        let meta = at.symlink_metadata()?;
        if meta.is_dir() {
            for entry in fs::read_dir(at)? {
                visit(&entry?.path(), root, files)?;
            }
        } else {
            ensure!(meta.is_file(), "构建清单只允许普通文件");
            files.push((
                at.strip_prefix(root)?
                    .to_str()
                    .context("路径编码无效")?
                    .into(),
                environment::digest(at)?,
            ));
        }
        Ok(())
    }
    let mut files = vec![];
    for path in INPUTS {
        visit(&work.join(path), work, &mut files)?;
    }
    files.sort_unstable();
    Ok(sha(serde_json::to_vec(&files)?))
}

fn hash_ref(key: &str) -> Result<&str> {
    ensure!(
        matches!(key.len(), 40 | 64) && key.bytes().all(|b| b.is_ascii_hexdigit()),
        "提交号无效"
    );
    Ok(key)
}
pub(super) fn archive(repo: &Path, commit: &str, work: &Path) -> Result<()> {
    hash_ref(commit)?;
    let files = git_bytes(
        repo,
        &[
            "--no-replace-objects",
            "ls-tree",
            "-r",
            "-z",
            "-l",
            commit,
            "--",
            "desktop",
            "e0d",
        ],
    )?;
    let mut total = 0u64;
    for entry in std::str::from_utf8(&files)?.split_terminator('\0') {
        let (meta, name) = entry.split_once('\t').context("缺少文件清单")?;
        ensure!(
            (meta.starts_with("100644 blob ") || meta.starts_with("100755 blob "))
                && (name.starts_with("desktop/") || name.starts_with("e0d/"))
                && !name
                    .split('/')
                    .any(|c| matches!(c, "" | "." | "..") || c.eq_ignore_ascii_case(".git"))
                && !name.chars().any(char::is_control),
            "不能导出链接、子模块或含非法名称的源码"
        );
        total = total.saturating_add(
            meta.split_whitespace()
                .last()
                .context("缺少文件长度")?
                .parse::<u64>()?,
        );
        ensure!(total <= 128 * 1024 * 1024, "源码归档过大");
    }
    ensure!(total > 0, "缺少源码");
    let mut tar = tempfile::tempfile()?;
    tar.write_all(&git_bytes(
        repo,
        &[
            "--no-replace-objects",
            "archive",
            "--format=tar",
            commit,
            "--",
            "e0d",
            "desktop",
        ],
    )?)?;
    tar.rewind()?;
    ensure!(
        Command::new("/usr/bin/tar")
            .env_clear()
            .current_dir(work)
            .args(["-xf", "-"])
            .stdin(tar)
            .output()?
            .status
            .success(),
        "无法还原源码提交"
    );
    Ok(())
}

pub(super) fn authorized(store: &Store, row: &Value) -> Result<PathBuf> {
    let spec = store.read(|db| {
        let picked = one(
            db,
            "SELECT s.body,g.state FROM approval_policy s JOIN goals g ON g.id='e0-self'
          WHERE s.kind='source' AND s.rev=? AND g.goal_rev=?",
            params![row["source_rev"].as_i64(), row["goal_rev"].as_i64()],
        )?;
        ensure!(picked["state"] == "active", "目标已暂停或终止");
        Ok(parsed(field(&picked, "body")))
    })?;
    let path = Path::new(required(&spec, "directory")?);
    let scope = control::check_scope(&store.root, &json!({"network":false,"roots":[path]}))?;
    ensure!(scope["roots"][0] == spec["directory"], "指定源码已改变位置");
    ensure!(
        git(path, &["rev-parse", "--show-toplevel"])? == path.to_string_lossy(),
        "源码根已改变"
    );
    Ok(path.to_owned())
}

pub(crate) fn sensitive(path: &str) -> bool {
    path.starts_with("e0d/src/kernel/")
        || path == "e0d/src/problems.rs"
        || path == "e0d/src/checklist/check.rs"
        || path == "e0d/src/checklist/rules.rs"
        || path == "e0d/src/checklist/review.rs"
        || path == "e0d/src/checklist/preflight.rs"
        || path == "e0d/src/native/process/commands.rs"
        || path.starts_with("desktop/src/phone/")
        || path.starts_with("desktop/src/live/")
        || path.starts_with("desktop/runtime/relay/")
        || path == "desktop/src/renderer/phone.tsx"
        || matches!(
            path,
            "e0d/src/lib.rs"
                | "e0d/src/main.rs"
                | "desktop/src/renderer/approvals.tsx"
                | "desktop/src/renderer/runtimes.ts"
                | "e0d/Cargo.toml"
                | "e0d/src/native.rs"
                | "e0d/src/checklist.rs"
                | "e0d/src/runtime.rs"
                | "e0d/src/native/home.rs"
                | "e0d/src/native/events.rs"
                | "e0d/src/native/transport.rs"
                | "e0d/src/claude.rs"
                | "desktop/runtime/Login.m"
                | "desktop/runtime/Permissions.m"
                | "desktop/scripts/build.mjs"
                | "desktop/runtime/claude-tools.mjs"
                | "desktop/runtime/claude.mjs"
                | "desktop/runtime/claude-account.mjs"
                | "desktop/scripts/package.mjs"
        )
        || path
            .strip_prefix("desktop/src/")
            .is_some_and(|rest| !rest.contains('/'))
}

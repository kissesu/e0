//! 仅从登记的提交导出 tracked 源码。修复群的仓库不可成为构建入口。
//! 宿主在独立 Git 对象库中固定源码，构建和回退都重新导出，不保留旧程序。
use super::*;
use crate::environment::{git, git_bytes, managed};
use std::{
    io::{Seek, Write},
    process::Command,
};
use tempfile::tempdir;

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

pub(super) fn history(root: &Path) -> Result<PathBuf> {
    let repo = root.join("improvements/revisions.git");
    managed(root, &repo)?;
    if !repo.join("HEAD").is_file() {
        fs::create_dir_all(&repo)?;
        git(&repo, &["init", "-q", "--bare"])?;
    }
    Ok(repo)
}
fn freeze(repo: &Path, work: &Path, parent: Option<&str>, message: &str) -> Result<String> {
    let dir = format!("--work-tree={}", work.to_str().context("工作目录无效")?);
    git(repo, &[&dir, "read-tree", "--empty"])?;
    git(repo, &[&dir, "add", "-f", "--", "e0d", "desktop"])?;
    let tree = git(repo, &["write-tree"])?;
    let mut args = vec!["commit-tree", &tree, "-m", message];
    if let Some(prior) = parent {
        args.extend(["-p", hash_ref(prior)?]);
    }
    let hash = git(repo, &args)?;
    git(repo, &["update-ref", &format!("refs/e0/{hash}"), &hash])?;
    Ok(hash)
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

// 同一仓库可以继续推进。只按运行清单读取那一次提交，不复制当前分支或上一次留下的改动。
pub(super) fn checkout(store: &Store, row: &Value) -> Result<String> {
    let repo = authorized(store, row)?;
    let root = &store.root;
    let history = history(root)?;
    let info = parsed(field(row, "initial_manifest"));
    ensure!(info == supervise::manifest()?, "当前运行程序已更换");
    let commit = if field(&info, "commit").is_empty() {
        // 开发构建可验证修复，但没有正式安装身份，不能热换程序。
        git(&repo, &["rev-parse", "--verify", "HEAD"])?
    } else {
        field(&info, "commit").to_owned()
    };
    let local = history.join("refs/e0").join(hash_ref(&commit)?).is_file();
    let from = if local { &history } else { &repo };
    if !field(&info, "tree").is_empty() {
        ensure!(
            git(
                from,
                &[
                    "--no-replace-objects",
                    "rev-parse",
                    &format!("{commit}^{{tree}}")
                ]
            )? == info["tree"],
            "版本来源不符"
        );
    }
    let work = environment::work(root, required(row, "fix_group")?);
    managed(root, &work)?;
    environment::check_repo(&work)?;
    for path in ["desktop", "e0d"] {
        let dir = work.join(path);
        if dir.try_exists()? {
            managed(root, &dir)?;
            fs::remove_dir_all(dir)?;
        }
    }
    archive(from, &commit, &work)?;
    if !field(&info, "source_hash").is_empty() {
        ensure!(
            digest(&work)? == info["source_hash"],
            "提取的源码与当前运行程序登记不符"
        );
    }
    environment::commit(&work, "固定修复前的源码")?;
    if local {
        Ok(commit)
    } else {
        freeze(&history, &work, None, &format!("导入当前运行源码 {commit}"))
    }
}

pub(super) struct Revision {
    pub commit: String,
    pub diff: String,
    pub protected: bool,
    /// 新增的复现用例，即 `e0d/tests/<名称>.rs` 的测试目标名。
    pub tests: Vec<String>,
}

/// 把候选新增的复现用例放进已导出的旧版源码，用来确认问题在旧版存在。
pub(super) fn add_tests(root: &Path, commit: &str, tests: &[String], work: &Path) -> Result<()> {
    let repo = history(root)?;
    for name in tests {
        let path = format!("e0d/tests/{name}.rs");
        let target = work.join(&path);
        ensure!(!target.exists(), "旧版已有同名测试");
        fs::write(
            target,
            git_bytes(&repo, &["show", &format!("{}:{path}", hash_ref(commit)?)])?,
        )?;
    }
    Ok(())
}
pub(super) fn candidate(store: &Store, row: &Value) -> Result<Revision> {
    authorized(store, row)?;
    let root = &store.root;
    let work = environment::work(root, required(row, "fix_group")?);
    managed(root, &work)?;
    environment::check_repo(&work)?;
    let commit=store.read(|db|one(db,"SELECT json_extract(data,'$.commit') ref FROM events WHERE kind='resources.cleaned' AND task_id=? ORDER BY seq DESC LIMIT 1",[field(row,"fix_task")]))?;
    let frozen = tempdir()?;
    archive(&work, required(&commit, "ref")?, frozen.path())?;
    let repo = history(root)?;
    let base = hash_ref(required(row, "initial_commit")?)?;
    let commit = freeze(
        &repo,
        frozen.path(),
        Some(base),
        &format!("修复问题 {}", field(row, "issue")),
    )?;
    revision(root, base, &commit)
}

pub(super) fn revision(root: &Path, base: &str, commit: &str) -> Result<Revision> {
    let repo = history(root)?;
    let base = hash_ref(base)?;
    let commit = hash_ref(commit)?.to_owned();
    ensure!(
        git(&repo, &["rev-parse", &format!("{commit}^")])? == base,
        "候选来源提交有变"
    );
    let paths = git(
        &repo,
        &["diff", "--no-renames", "--name-status", base, &commit],
    )?;
    let mut protected = false;
    let mut tests = vec![];
    let mut changed = false;
    for line in paths.lines() {
        let (status, path) = line.split_once('\t').context("缺少改动清单")?;
        // 复现用例只能新增，已有测试、依赖和构建脚本保持冻结。
        if let Some(name) = path
            .strip_prefix("e0d/tests/")
            .and_then(|name| name.strip_suffix(".rs"))
            .filter(|name| !name.contains('/'))
        {
            ensure!(status == "A", "不能改动或删除已有测试");
            tests.push(name.to_owned());
            continue;
        }
        ensure!(
            (path.starts_with("e0d/src/") || path.starts_with("desktop/src/"))
                && path != "e0d/src/kernel/sandbox/build.rs",
            "不能修改已有测试、构建脚本和依赖"
        );
        changed = true;
        protected |= sensitive(path);
        if path.ends_with(".rs") && status != "A" {
            // 内联测试与被修复代码可能在同一文件，不能靠删除旧用例通过复跑。
            let before = git_bytes(&repo, &["show", &format!("{base}:{path}")])?;
            if let Some(old) = inline_tests(std::str::from_utf8(&before)?) {
                let after = if status == "D" {
                    vec![]
                } else {
                    git_bytes(&repo, &["show", &format!("{commit}:{path}")])?
                };
                ensure!(
                    inline_tests(std::str::from_utf8(&after)?) == Some(old),
                    "不能改动基准版本的内联测试"
                );
            }
        }
    }
    ensure!(changed, "修复群没有产生源码改动");
    ensure!(!tests.is_empty(), "修复须在 e0d/tests 下新增复现用例");
    let diff = git(
        &repo,
        &[
            "diff",
            "--no-ext-diff",
            "--no-textconv",
            "--full-index",
            base,
            &commit,
        ],
    )?;
    ensure!(
        diff.len() <= 2 * 1024 * 1024 && !diff.contains("Binary files "),
        "只接受可完整查看的文本改动"
    );
    Ok(Revision {
        commit,
        diff,
        protected,
        tests,
    })
}

fn inline_tests(text: &str) -> Option<&str> {
    let start = ["#[cfg(test)]", "#[test]"]
        .iter()
        .filter_map(|marker| text.find(marker))
        .min()?;
    Some(&text[start..])
}

// 宿主内核集中在 e0d/src/kernel。还保护命令与检查的执行入口、桌面主进程、签名助手及核签界面。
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

pub(super) fn restore(root: &Path, commit: &str, work: &Path) -> Result<String> {
    let repo = history(root)?;
    archive(&repo, commit, work)?;
    git(&repo, &["rev-parse", &format!("{commit}^{{tree}}")])
}

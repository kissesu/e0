//! 以已推送的提交为换版单位。验包、内核签名和实际加载均沿用原有换版链路。
use super::*;
use crate::{approval, improve::source, supervise};

pub(crate) fn revoke(db: &Connection) -> Result<()> {
    db.execute("UPDATE work_releases SET stage='revoked',updated_at=? WHERE stage IN ('building','awaiting','ready')
        AND (source_rev<>(SELECT rev FROM approval_policy WHERE kind='source')
        OR NOT EXISTS(SELECT 1 FROM work_merges m WHERE m.merged=commit_id AND m.stage='merged'))",[now()])?;
    db.execute("DELETE FROM release_permits WHERE proposal IN (SELECT proposal FROM work_releases WHERE stage='revoked' AND proposal<>'')",[])?;
    db.execute(
        "UPDATE proposals SET state='superseded',resolved_at=? WHERE state='pending'
        AND id IN (SELECT proposal FROM work_releases WHERE stage='revoked')",
        [now()],
    )?;
    Ok(())
}

const READY:&str="SELECT r.*,p.state decision FROM work_releases r LEFT JOIN proposals p ON p.id=r.proposal
    WHERE (r.stage IN ('building','ready') OR r.stage='awaiting' AND coalesce(p.state,'')<>'pending'
        OR r.stage='installing' AND r.updated_at<?)
    AND r.source_rev=(SELECT rev FROM approval_policy WHERE kind='source')
    AND EXISTS(SELECT 1 FROM work_merges m JOIN tasks t ON t.id=m.list_id AND t.rev=m.rev
        LEFT JOIN goals g ON g.id=t.goal_id WHERE m.merged=r.commit_id AND m.stage='merged'
        AND t.state='waiting' AND coalesce(g.state,'active')='active'
        AND NOT EXISTS(SELECT 1 FROM work_blocks WHERE list_id=m.list_id)) ORDER BY r.rowid LIMIT 1";

pub(super) fn needed(db: &Connection) -> Result<bool> {
    Ok(!query(db,READY,[now()-60000])?.is_empty() || db.query_row("SELECT EXISTS(SELECT 1 FROM work_releases WHERE stage IN ('loaded','revoked','failed'))",[],|r|r.get::<_,bool>(0))?)
}

fn directory(store: &Store, commit: &str) -> Result<PathBuf> {
    let path = store.root.join("checks/releases").join(commit);
    environment::managed(&store.root, &path)?;
    Ok(path)
}

fn cleanup(store: &Store) -> Result<()> {
    for row in store.read(|db| {
        query(
            db,
            "SELECT commit_id FROM work_releases WHERE stage IN ('loaded','revoked','failed')",
            [],
        )
    })? {
        let commit = required(&row, "commit_id")?;
        let dir = directory(store, commit)?;
        if dir.try_exists()? {
            fs::remove_dir_all(dir)?;
        }
        store.write(|db|{
            db.execute("UPDATE work_releases SET stage=stage||'_cleaned' WHERE commit_id=? AND stage IN ('loaded','revoked','failed')",[commit])?;
            Ok(())
        })?;
    }
    Ok(())
}

fn basis(db: &Connection, row: &Value) -> Result<Value> {
    let item=one(db,"SELECT m.list_id,m.remote FROM work_merges m JOIN tasks t ON t.id=m.list_id AND t.rev=m.rev
        JOIN work_releases r ON m.merged=r.commit_id JOIN goals g ON t.goal_id=g.id AND g.goal_rev=t.goal_rev
        WHERE g.state='active' AND m.stage='merged' AND r.commit_id=? AND r.stage=? AND t.state='waiting'
        AND r.source_rev=(SELECT rev FROM approval_policy WHERE kind='source') LIMIT 1",
        params![field(row,"commit_id"),field(row,"stage")])?;
    let mut source = check::source(db, field(&item, "list_id"))?;
    source["remote"] = item["remote"].clone();
    Ok(source)
}

fn latest(store: &Store, original: &Value, commit: &str) -> Result<tempfile::TempDir> {
    let path = required(original, "source")?;
    ensure!(
        control::check_scope(&store.root, &json!({"roots":[path]}))?["roots"][0] == path,
        "项目目录已变化"
    );
    let repo = preflight::workspace()?;
    environment::init(repo.path())?;
    let (head, remote) = Host.main(Path::new(path), repo.path())?;
    ensure!(
        head == commit && remote == original["remote"],
        "主线或远端已变更，未换版"
    );
    Ok(repo)
}

fn build(store: &Store, row: &Value, stop: &AtomicBool) -> Result<()> {
    let commit = required(row, "commit_id")?;
    let original = store.read(|db| basis(db, row))?;
    let current = || {
        ensure!(
            !stop.load(Ordering::Acquire) && store.read(|db| basis(db, row))? == original,
            "换版依据已变更"
        );
        Ok(())
    };
    let repo = latest(store, &original, commit)?;
    let previous = supervise::manifest()?;
    let before = required(&previous, "commit")?;
    let tree = git(repo.path(), &["rev-parse", &format!("{commit}^{{tree}}")])?;
    let copy = checkout(repo.path(), commit)?;
    let work = copy.path().join("code");
    let source_hash = source::digest(&work)?;
    let dir = directory(store, commit)?;
    let candidate = dir.join("e0.app");
    if !candidate.exists() {
        let deps = check::dependencies(&original, &work)?;
        let exe = std::env::current_exe()?;
        let app = supervise::packaged(&exe).context("没有已安装的程序包")?;
        let mut icon = fs::File::create_new(work.join("current.icns"))?;
        std::io::copy(
            &mut environment::regular(&app.join("Contents/Resources/e0.icns"))?,
            &mut icon,
        )?;
        let cache = check::build_cache(store, &original, "merge")?;
        check::mount(&work, &cache, Some(&deps))?;
        let run = Replay {
            store,
            root: copy.path(),
            work: &work,
            deps: Some(&deps),
            cache: Some(&cache),
            tree: &tree,
            revision: commit,
        };
        let output = run.perform("desktop", "node", &["scripts/package.mjs"], current)?;
        ensure!(
            output.success(),
            "合并提交打包失败，输出摘要 {}",
            output.digest()
        );
        let bundle = work.join("desktop/release/e0.app");
        environment::managed(&work, &bundle)?;
        let built = supervise::inspect_candidate(&bundle)?;
        ensure!(
            built["source_hash"] == source_hash
                && built["commit"] == commit
                && built["tree"] == tree,
            "打包的来源与合并提交不符"
        );
        fs::create_dir_all(&dir)?;
        let temp = tempfile::tempdir_in(&dir)?;
        let staged = temp.path().join("e0.app");
        ensure!(
            Command::new("/usr/bin/ditto")
                .args(["--norsrc", "--noextattr", "--noqtn"])
                .arg(&bundle)
                .arg(&staged)
                .status()?
                .success()
                && supervise::inspect_candidate(&staged)? == built,
            "无法保留已核对的程序"
        );
        fs::rename(staged, &candidate)?;
    }
    let manifest = supervise::inspect_candidate(&candidate)?;
    ensure!(
        manifest["commit"] == commit
            && manifest["tree"] == tree
            && manifest["source_hash"] == source_hash,
        "候选包与合并提交不一致"
    );
    packaged(store, row, repo.path(), before, &manifest)
}

// 确认打包来源后，以运行版本到本批合并提交的完整差异决定是否需要本人签名。
pub(crate) fn packaged(
    store: &Store,
    row: &Value,
    repo: &Path,
    before: &str,
    manifest: &Value,
) -> Result<()> {
    let commit = required(row, "commit_id")?;
    let changes = environment::git_bytes(
        repo,
        &[
            "diff",
            "--name-only",
            "--no-renames",
            "-z",
            before,
            commit,
            "--",
        ],
    )?;
    let protected = std::str::from_utf8(&changes)?
        .split_terminator('\0')
        .any(source::sensitive);
    let diff = if protected {
        String::from_utf8(environment::git_bytes(
            repo,
            &[
                "diff",
                "--no-ext-diff",
                "--no-textconv",
                "--no-renames",
                "--full-index",
                "--binary",
                before,
                commit,
                "--",
            ],
        )?)?
    } else {
        String::new()
    };
    store.write(|db|{
        basis(db,row)?;
        let (stage,proposal)=if protected{
            let proposal=approval::kernel(db,manifest,&diff,"host","合并后的源码涉及受保护的宿主内核，请核对完整差异")?;
            ("awaiting",required(&proposal,"id")?.to_owned())
        }else{
            let permit=id("MERGE");
            approval::permit(db,manifest,&permit)?;
            ("ready",permit)
        };
        db.execute("UPDATE work_releases SET stage=?,manifest=?,proposal=?,updated_at=? WHERE commit_id=?",params![stage,manifest.to_string(),proposal,now(),commit])?;
        db.execute("UPDATE tasks SET progress=?,updated_at=? WHERE id IN (SELECT list_id FROM work_merges WHERE merged=?) AND state='waiting'",
            params![if protected{format!("等待{}核对内核差异并用 Touch ID 确认",crate::db::person(db)?)}else{"等待换版".to_owned()},now(),commit])?;
        let lists=query(db,"SELECT list_id FROM work_merges WHERE merged=? AND stage='merged'",[commit])?;
        event(db,"merge.packaged","","host",json!({"lists":lists.iter().map(|r|&r["list_id"]).collect::<Vec<_>>(),"commit":commit,"tree":manifest["tree"],"build":manifest["build"],"stage":stage,"proposal":proposal}))?;
        Ok(())
    })
}

fn install(store: &Store, row: &Value) -> Result<bool> {
    let commit = required(row, "commit_id")?;
    if row["stage"] == "installing" {
        ensure!(
            store.root.join("upgrade.json").exists(),
            "换版进程没有交回确认，保留当前版本"
        );
        return Ok(false);
    }
    ensure!(
        row["stage"] == "ready" || row["decision"] == "applied",
        "内核改动没有获得确认，保留当前版本"
    );
    let exe = std::env::current_exe()?;
    let app = supervise::packaged(&exe).context("缺少已安装应用")?;
    if supervise::can_exchange(app).is_err() {
        return Ok(false);
    }
    // 等待核签期间远端也可能前进。交接前重新确认远端、目录和提交。
    let original = store.read(|db| basis(db, row))?;
    latest(store, &original, commit)?;
    let candidate = directory(store, commit)?.join("e0.app");
    let manifest = parsed(required(row, "manifest")?);
    ensure!(
        supervise::inspect_candidate(&candidate)? == manifest && manifest["commit"] == commit,
        "合入后程序包已变更"
    );
    let previous = supervise::manifest()?;
    store.write(|db| {
        basis(db, row)?;
        approval::check_release(db, &previous, &manifest)?;
        db.execute(
            "UPDATE work_releases SET stage='installing',updated_at=? WHERE commit_id=?",
            params![now(), commit],
        )?;
        event(
            db,
            "merge.handoff",
            "",
            "host",
            json!({"commit":commit,"build":manifest["build"]}),
        )?;
        Ok(())
    })?;
    let child = Command::new(&exe)
        .args(["upgrade", "--data"])
        .arg(&store.root)
        .arg("--app")
        .arg(app)
        .arg("--candidate")
        .arg(candidate)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
    let mut child = match child {
        Ok(child) => child,
        Err(e) => {
            store.write(|db| failed(db, commit, "无法启动换版进程"))?;
            return Err(e.into());
        }
    };
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(true)
}

fn failed(db: &Connection, commit: &str, reason: &str) -> Result<()> {
    db.execute("UPDATE work_releases SET stage='failed',updated_at=? WHERE commit_id=? AND stage IN ('ready','awaiting','installing','building')",params![now(),commit])?;
    db.execute("DELETE FROM release_permits WHERE proposal IN (SELECT proposal FROM work_releases WHERE commit_id=?)",[commit])?;
    for task in query(
        db,
        "SELECT list_id FROM work_merges WHERE merged=? AND stage='merged'",
        [commit],
    )? {
        let list = field(&task, "list_id");
        let title = format!("已合并，未换版。{reason}");
        let receipt = event(
            db,
            "merge.install_failed",
            list,
            "host",
            json!({"reason":reason,"commit":commit}),
        )?;
        crate::queue::finish_task(
            db,
            list,
            crate::queue::TaskState::Failed,
            &title,
            "host",
            json!({"receipt":receipt,"commit":commit}),
        )?;
    }
    Ok(())
}

pub(super) fn advance(store: &Store, stop: &AtomicBool) -> Result<bool> {
    cleanup(store)?;
    let Some(row) = store.read(|db| Ok(query(db, READY, [now() - 60000])?.pop()))? else {
        return Ok(false);
    };
    let result = if row["stage"] == "building" {
        build(store, &row, stop).map(|_| true)
    } else {
        install(store, &row)
    };
    if let Err(e) = &result
        && !stop.load(Ordering::Acquire)
        && store.read(|db| basis(db, &row)).is_ok()
    {
        store.write(|db| failed(db, field(&row, "commit_id"), &redact(&e.to_string())))?;
    }
    result
}

// 只由版本登记在核对了正在运行的实例、安装包和交接回执后调用。
pub(crate) fn loaded(db: &Connection, manifest: &Value, phase: &str, receipt: &str) -> Result<()> {
    for row in query(
        db,
        "SELECT * FROM work_releases WHERE stage='installing'",
        [],
    )? {
        let commit = field(&row, "commit_id");
        if phase == "reverted" {
            failed(db, commit, "候选启动失败，已恢复原版")?;
            continue;
        }
        if phase != "confirmed"
            || manifest["commit"] != commit
            || parsed(field(&row, "manifest")) != *manifest
        {
            continue;
        }
        db.execute(
            "UPDATE work_releases SET stage='loaded',updated_at=? WHERE commit_id=?",
            params![now(), commit],
        )?;
        for item in query(
            db,
            "SELECT m.list_id,t.origin,t.source,l.mode FROM work_merges m JOIN tasks t ON t.id=m.list_id AND t.rev=m.rev
            JOIN work_lists l ON l.task_id=m.list_id
            WHERE m.stage='merged' AND m.merged=? AND t.state='waiting'",
            [commit],
        )? {
            let list = field(&item, "list_id");
            checklist::complete(db, list, "rollout", receipt)?;
            db.execute(
                "UPDATE work_merges SET stage='released' WHERE list_id=?",
                [list],
            )?;
            if item["origin"] == "improvement" {
                crate::improve::adopted(db, &item, manifest, receipt)?;
            } else {
                message(
                    db,
                    list,
                    &crate::goals::owner(db, list)?,
                    "answer",
                    "已生效",
                    json!({"commit":commit}),
                )?;
            }
            event(
                db,
                "merge.loaded",
                list,
                "host",
                json!({"commit":commit,"receipt":receipt}),
            )?;
        }
    }
    Ok(())
}

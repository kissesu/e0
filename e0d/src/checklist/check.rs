//! 检查只接受项目内的固定入口。按实际目录内容复用，交回或重放时再把凭证绑定到清单。
use super::*;
use crate::improve::check::{Output, Replay};
use std::{os::unix::fs::symlink, path::PathBuf};

pub(crate) fn source(db: &Connection, list: &str) -> Result<Value> {
    let mut row=one(db,"SELECT l.task_id,l.space,l.base,l.project,l.mode,t.rev,t.goal_id,
        (SELECT coalesce(json_extract(data,'$.source_rev'),0) FROM events e WHERE kind='work.started'
            AND task_id=l.task_id ORDER BY seq DESC LIMIT 1) source_rev
        FROM work_lists l JOIN tasks t ON t.id=l.task_id AND t.worktree=l.space
        WHERE l.flow_id=(SELECT flow_id FROM tasks WHERE id=?) AND l.space<>'' AND t.state IN ('queued','running','waiting')",[list])?;
    let project = required(&row, "project")?;
    let path = if project == "e0-self" {
        db.query_row("SELECT json_extract(body,'$.directory') FROM approval_policy WHERE kind='source' AND rev=?",
            [row["source_rev"].as_i64().context("缺少源码修订")?],|r|r.get::<_,String>(0)).context("改进 e0 的源码授权已变化")?
    } else if project == "资料" {
        String::new()
    } else {
        ensure!(
            granted(db, field(&row, "goal_id"), project)?,
            "项目授权已变化"
        );
        project.to_owned()
    };
    row["scope"] = sha(serde_json::to_vec(&(
        &path,
        &row["source_rev"],
        &row["goal_id"],
        &row["base"],
    ))?)
    .into();
    row["source"] = path.into();
    Ok(row)
}

pub(crate) fn needs_desktop(args: &Value) -> bool {
    matches!(field(args, "kind"), "desktop" | "types" | "screenshot")
        || field(args, "target").ends_with(".test.ts")
}

pub(crate) fn valid_name(s: &str) -> bool {
    !s.is_empty()
        && !s.starts_with('-')
        && s.bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-')
}

pub(crate) fn validate(row: &Value, args: &Value) -> Result<()> {
    let kind = required(args, "kind")?;
    let target = field(args, "target");
    let case = field(args, "case");
    let desktop = target.strip_suffix(".test.ts").is_some_and(valid_name);
    let named = !case.is_empty() && !case.starts_with('-') && !case.contains(['\r', '\n', '\0']);
    let valid = match kind {
        "diff" | "types" => target.is_empty() && case.is_empty(),
        "rust" => valid_name(target) && named,
        "desktop" => desktop && named,
        "reproduce" => {
            row["mode"] == "fix" && (desktop || valid_name(target) && target != "lib") && named
        }
        "screenshot" => {
            case.is_empty() && target.strip_suffix("-screen.ts").is_some_and(valid_name)
        }
        _ => false,
    };
    ensure!(
        valid
            && (kind == "screenshot" || args.get("image").is_none())
            && (row["mode"] != "material" || kind == "diff"),
        "检查项或具名用例无效。全量和打包只由合并队列执行"
    );
    Ok(())
}

pub(crate) fn build_cache(store: &Store, row: &Value, stage: &str) -> Result<PathBuf> {
    let project = sha(field(row, "source"));
    let path = store
        .root
        .join("checks/build")
        .join(project)
        .join(stage)
        .join("e0d/target");
    environment::managed(&store.root, &path)?;
    fs::create_dir_all(&path)?;
    Ok(path)
}

pub(crate) fn dependencies(row: &Value, work: &Path) -> Result<PathBuf> {
    node_dependencies(row, work, "desktop")
}

pub(crate) fn node_directory(work: &Path) -> Option<&'static str> {
    ["desktop", ""]
        .into_iter()
        .find(|dir| work.join(dir).join("package.json").is_file())
}

pub(crate) fn node_dependencies(row: &Value, work: &Path, dir: &str) -> Result<PathBuf> {
    let source = Path::new(required(row, "source")?).join(dir);
    let deps = source.join("node_modules");
    let lock = work.join(dir).join("package-lock.json");
    environment::managed(work, &lock)?;
    ensure!(
        deps.canonicalize()? == deps
            && deps.is_dir()
            && environment::digest(&source.join("package-lock.json"))?
                == environment::digest(&lock)?,
        "本机离线依赖与候选锁文件不符"
    );
    Ok(deps)
}

pub(crate) fn mount(work: &Path, cache: &Path, deps: Option<&Path>) -> Result<()> {
    for (name, source) in [("e0d/target", Some(cache)), ("desktop/node_modules", deps)] {
        let path = work.join(name);
        if let Some(source) = source
            && path.parent().unwrap().is_dir()
        {
            environment::managed(work, &path)?;
            symlink(source, &path)?;
        }
    }
    Ok(())
}

// 既支持成员尚未交回的修改，也能复核已经固定的候选。不往成员的索引、工作树写构建产物。
fn copy_tree(src: &Path, dest: &Path) -> Result<()> {
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        if entry.file_name() == ".git" {
            continue;
        }
        let path = entry.path();
        let out = dest.join(entry.file_name());
        let kind = entry.file_type()?;
        if kind.is_dir() {
            fs::create_dir(&out)?;
            copy_tree(&path, &out)?;
        } else if kind.is_symlink() {
            symlink(fs::read_link(&path)?, out)?;
        } else {
            ensure!(kind.is_file(), "工作树中有非常规文件");
            let mut file = environment::regular(&path)?;
            let mut target = fs::File::create_new(out)?;
            std::io::copy(&mut file, &mut target)?;
            target.set_permissions(file.metadata()?.permissions())?;
        }
    }
    Ok(())
}

fn snapshot(store: &Store, row: &Value, root: &Path, hash: &str) -> Result<PathBuf> {
    let dir = store.root.join("trees").join(required(row, "space")?);
    let work = dir.join("work");
    environment::managed(&store.root, &work)?;
    let repo = dir.join("repo");
    let lock = fs::File::open(&repo)?;
    lock.lock()?;
    environment::check_tree(&repo, &work, &format!("e0/{}", field(row, "space")))?;
    let copy = root.join("code");
    fs::create_dir(&copy)?;
    copy_tree(&work, &copy)?;
    ensure!(
        environment::tree_hash(&copy)? == hash,
        "检查期间工作树发生变化"
    );
    Ok(copy)
}

fn save_images(store: &Store, root: &Path, dir: &Path, images: &mut Vec<Value>) -> Result<()> {
    ensure!(!dir.is_symlink(), "截图目录不能经过链接");
    let mut files = fs::read_dir(dir)?.collect::<std::io::Result<Vec<_>>>()?;
    files.sort_by_key(|f| f.file_name());
    for entry in files {
        let path = entry.path();
        if entry.file_type()?.is_dir() {
            save_images(store, root, &path, images)?;
            continue;
        }
        if !matches!(
            path.extension().and_then(|s| s.to_str()),
            Some("jpg" | "jpeg" | "png")
        ) {
            continue;
        }
        ensure!(
            environment::regular(&path)?.metadata()?.len() <= 16 * 1024 * 1024,
            "截图超过 16 MiB，请缩小单张截图"
        );
        let hash = environment::digest(&path)?;
        let saved = store.root.join("checks/images").join(&hash);
        environment::managed(&store.root, &saved)?;
        fs::create_dir_all(saved.parent().unwrap())?;
        if !saved.exists() {
            let mut f = tempfile::NamedTempFile::new_in(saved.parent().unwrap())?;
            std::io::copy(&mut environment::regular(&path)?, &mut f)?;
            f.persist(&saved)?;
        }
        images.push(json!({"name":path.strip_prefix(root)?,"hash":hash}));
    }
    Ok(())
}

fn saved_image(store: &Store, image: &Value) -> Result<PathBuf> {
    let hash = required(image, "hash")?;
    let path = store.root.join("checks/images").join(hash);
    environment::managed(&store.root, &path)?;
    ensure!(environment::digest(&path)? == hash, "验证截图的内容已变化");
    Ok(path)
}

// 参数只选回执列出的图片，不能指定要读取的磁盘路径。编码结果不落入事件和调用记录。
pub(crate) fn attach(store: &Store, result: &mut Value, name: &str) -> Result<()> {
    if let Some(image) = result["images"].as_array().and_then(|rows| {
        rows.iter()
            .find(|row| name.is_empty() || row["name"] == name)
    }) {
        let path = saved_image(store, image)?;
        let input = crate::native::image_input(&path)?;
        result["screenshot"] = input["url"].clone();
    }
    Ok(())
}

pub(crate) fn images(store: &Store, job: &str) -> Result<Vec<PathBuf>> {
    let records=store.read(|db|query(db,"SELECT c.result FROM handoffs h JOIN work_reviews r ON r.request=h.id
        JOIN work_items i ON i.list_id=r.list_id AND i.kind='host' JOIN work_checks c ON c.receipt=i.proof AND c.tree_hash=r.tree_hash
        WHERE h.target_job=? AND h.kind='verify' AND r.summary='' AND i.completed_at IS NOT NULL ORDER BY i.rowid",[job]))?;
    let mut paths = vec![];
    for record in records {
        let data = parsed(field(&record, "result"));
        // 脚本可产出多套分辨率。随回合交第一张，其余由验证者点名领取。
        if let Some(image) = data["images"].get(0) {
            paths.push(saved_image(store, image)?);
        }
    }
    Ok(paths)
}

const DIFF: &str = r#"{"kind":"diff"}"#;

pub(super) fn diff(db: &Connection, list: &str, hash: &str, tree: &str) -> Result<Option<bool>> {
    let row = source(db, list)?;
    Ok(db
        .query_row(
            "SELECT json_extract(result,'$.passed') FROM work_checks WHERE scope=? AND tree_hash=?
        AND spec=? AND json_extract(result,'$.tree')=?",
            params![field(&row, "scope"), hash, DIFF, tree],
            |r| r.get(0),
        )
        .optional()?)
}

// 交回时的固定差异检查和成员申请是同一项。清单只列自动项，凭证共享。
pub(super) fn save_diff(
    db: &Connection,
    list: &str,
    hash: &str,
    tree: &str,
    receipt: &str,
    passed: bool,
) -> Result<()> {
    let row = source(db, list)?;
    let result = json!({"passed":passed,"base":row["base"],"tree":tree});
    db.execute("INSERT INTO work_checks VALUES(?,?,?,?,'','',?) ON CONFLICT(scope,tree_hash,spec) DO NOTHING",
        params![field(&row,"scope"),hash,DIFF,receipt,result.to_string()])?;
    Ok(())
}

fn pattern(case: &str) -> String {
    let mut result = String::from("--test-name-pattern=^");
    for ch in case.chars() {
        if r"\^$.*+?()[]{}|".contains(ch) {
            result.push('\\')
        }
        result.push(ch);
    }
    result.push('$');
    result
}

fn named(
    run: &Replay<'_>,
    args: &Value,
    current: &impl Fn() -> Result<()>,
) -> Result<(Output, bool)> {
    let target = field(args, "target");
    let case = field(args, "case");
    if target.ends_with(".test.ts") {
        let out = run.perform(
            "desktop",
            "node",
            &[
                "node_modules/tsx/dist/cli.mjs",
                "--test",
                "--test-reporter=tap",
                &pattern(case),
                &format!("tests/{target}"),
            ],
            current,
        )?;
        let ok = std::str::from_utf8(&out.out).is_ok_and(|s| {
            s.lines().any(|line| {
                line.strip_prefix(if out.success() { "ok " } else { "not ok " })
                    .and_then(|line| line.split_once(" - "))
                    .is_some_and(|(_, name)| name == case)
            })
        });
        return Ok((out, ok));
    }
    let mut flags = vec!["test", "--offline", "--locked"];
    if target == "lib" {
        flags.push("--lib")
    } else {
        flags.extend(["--test", target]);
    }
    flags.extend([case, "--", "--exact"]);
    let out = run.perform("e0d", "cargo", &flags, current)?;
    let expected = format!(
        "test {case} ... {}",
        if out.success() { "ok" } else { "FAILED" }
    );
    let matched = std::str::from_utf8(&out.out).is_ok_and(|s| s.lines().any(|l| l == expected));
    Ok((out, matched))
}

fn result(out: &Output, ok: bool) -> Value {
    let text = |v: &[u8]| {
        redact(
            &std::str::from_utf8(v)
                .unwrap_or("输出并非 UTF-8 文本")
                .chars()
                .rev()
                .take(4096)
                .collect::<String>()
                .chars()
                .rev()
                .collect::<String>(),
        )
    };
    json!({"passed":out.success()&&ok,"exit_code":out.code,"digest":out.digest(),"stdout":text(&out.out),"stderr":text(&out.err)})
}

pub(crate) fn targeted(
    run: &Replay<'_>,
    args: &Value,
    current: &impl Fn() -> Result<()>,
) -> Result<Value> {
    let kind = field(args, "kind");
    if kind == "types" {
        let out = run.perform(
            "desktop",
            "node",
            &["node_modules/typescript/bin/tsc", "--noEmit"],
            current,
        )?;
        return Ok(result(&out, true));
    }
    if kind == "screenshot" || field(args, "target").ends_with(".test.ts") {
        if run.work.join("e0d/Cargo.toml").is_file() {
            let out = run.perform(
                "e0d",
                "cargo",
                &["build", "--locked", "--offline", "--bin", "e0d"],
                current,
            )?;
            if !out.success() {
                return Ok(result(&out, false));
            }
        }
        let build = run.perform("desktop", "node", &["scripts/build.mjs"], current)?;
        if !build.success() {
            return Ok(result(&build, false));
        }
        if kind == "screenshot" {
            let out = run.perform(
                "desktop",
                "node",
                &[
                    "node_modules/tsx/dist/cli.mjs",
                    &format!("tests/{}", field(args, "target")),
                ],
                current,
            )?;
            let mut images = vec![];
            if out.success() && run.root.join("screens").is_dir() {
                let dir = run.root.join("screens");
                save_images(run.store, &dir, &dir, &mut images)?;
            }
            let mut response = result(&out, !images.is_empty());
            response["images"] = json!(images);
            return Ok(response);
        }
    }
    let (out, matched) = named(run, args, current)?;
    let mut response = result(&out, matched);
    response["matched"] = matched.into();
    Ok(response)
}

fn perform(
    store: &Store,
    row: &Value,
    hash: &str,
    args: &Value,
    cache: &Path,
    current: &impl Fn() -> Result<()>,
) -> Result<Value> {
    let dir = preflight::workspace()?;
    let root = dir.path();
    let copy = snapshot(store, row, root, hash)?;
    let repo = store
        .root
        .join("trees")
        .join(field(row, "space"))
        .join("repo");
    let base = required(row, "base")?;
    let kind = field(args, "kind");
    if kind == "diff" {
        let path = repo.to_str().context("仓库路径无效")?;
        environment::git(
            root,
            &[
                "clone",
                "-q",
                "--local",
                "--no-hardlinks",
                "--no-checkout",
                "--",
                path,
                "diff",
            ],
        )?;
        fs::rename(root.join("diff/.git"), copy.join(".git"))?;
        environment::git(&copy, &["reset", "-q", "--mixed", base])?;
        let commit = environment::commit(&copy, "检查候选差异")?;
        let pass = environment::diff_check(&copy, base, &commit)?;
        return Ok(
            json!({"passed":pass,"base":base,"tree":environment::git(&copy,&["rev-parse","HEAD^{tree}"])?}),
        );
    }
    let desktop = needs_desktop(args);
    let deps = if desktop {
        Some(dependencies(row, &copy)?)
    } else {
        None
    };
    let mut failure = None;
    if kind == "reproduce" {
        let old = preflight::workspace()?;
        let path = repo.to_str().context("仓库路径无效")?;
        environment::git(
            old.path(),
            &[
                "clone",
                "-q",
                "--local",
                "--no-hardlinks",
                "--no-checkout",
                "--",
                path,
                "code",
            ],
        )?;
        let work = old.path().join("code");
        environment::git(&work, &["checkout", "-q", "--detach", base])?;
        let test = if desktop {
            format!("desktop/tests/{}", field(args, "target"))
        } else {
            format!("e0d/tests/{}.rs", field(args, "target"))
        };
        environment::managed(&work, &work.join(&test))?;
        environment::managed(&copy, &copy.join(&test))?;
        fs::create_dir_all(work.join(&test).parent().unwrap())?;
        fs::copy(copy.join(&test), work.join(&test))?;
        // 候选快照早于基线编译。分开缓存，防止 Cargo 按时间戳把基线二进制误当候选。
        let baseline_cache = build_cache(store, row, "baseline")?;
        mount(&work, &baseline_cache, deps.as_deref())?;
        let run = Replay {
            store,
            work: &work,
            root: old.path(),
            cache: Some(&baseline_cache),
            deps: deps.as_deref(),
            tree: base,
            revision: base,
        };
        let baseline = targeted(&run, args, current)?;
        if baseline["passed"] == true || baseline["matched"] != true {
            return Ok(
                json!({"passed":false,"reason":"原版未能复现指定用例的失败","baseline":baseline}),
            );
        }
        failure = Some(
            json!({"base":base,"matched":true,"exit_code":baseline["exit_code"],"digest":baseline["digest"]}),
        );
    }
    mount(&copy, cache, deps.as_deref())?;
    let run = Replay {
        store,
        work: &copy,
        root,
        cache: Some(cache),
        deps: deps.as_deref(),
        tree: hash,
        revision: "",
    };
    let mut response = targeted(&run, args, current)?;
    if let Some(baseline) = failure {
        response["baseline"] = baseline;
        response["reproduced"] = true.into();
    }
    Ok(response)
}

fn spec(args: &Value) -> Value {
    let mut input = args.clone();
    input
        .as_object_mut()
        .unwrap()
        .retain(|key, value| key != "image" && value != "");
    input
}

// 等待锁时也响应停止和撤权，等待和执行均不占数据库写锁。
fn acquire(store: &Store, current: &impl Fn() -> Result<()>) -> Result<fs::File> {
    loop {
        current()?;
        if let Some(slot) = crate::kernel::merge::locked(store)? {
            return Ok(slot);
        }
        std::thread::sleep(std::time::Duration::from_millis(200))
    }
}

// 与合并队列、自我改进共用检查名额，等候者获得锁后重新查结果。
pub(crate) fn run(
    store: &Store,
    task: &str,
    job: &str,
    call: &str,
    hash: &str,
    args: &Value,
    before: &impl Fn(&Connection) -> Result<()>,
) -> Result<()> {
    let row = store.read(|db| source(db, task))?;
    validate(&row, args)?;
    let args = &spec(args);
    let list = field(&row, "task_id");
    let scope = field(&row, "scope");
    let spec = args.to_string();
    let current = || {
        store.read(|db|{
        before(db)?;
        let running = job.is_empty() || db.query_row("SELECT EXISTS(SELECT 1 FROM jobs j JOIN tasks t ON t.id=j.task_id AND j.rev=t.rev
            WHERE j.id=? AND j.state='running' AND t.state='running')",[job],|r|r.get::<_,bool>(0))?;
        ensure!(running && source(db,task)?==row,"检查依据已变化");
        Ok(())
    })
    };
    let cached = || {
        store.read(|db| {
            Ok(db.query_row(
                "SELECT EXISTS(SELECT 1 FROM work_checks WHERE scope=? AND tree_hash=? AND spec=?)
        OR EXISTS(SELECT 1 FROM work_blocks WHERE list_id=?)",
                params![scope, hash, spec, list],
                |r| r.get::<_, bool>(0),
            )?)
        })
    };
    if cached()? {
        return Ok(());
    }
    let _lock = acquire(store, &current)?;
    if cached()? {
        return Ok(());
    }
    let cache = build_cache(store, &row, "check")?;
    let work = store
        .root
        .join("trees")
        .join(field(&row, "space"))
        .join("work");
    let desktop = needs_desktop(args);
    let failure = preflight::probe(store, desktop)
        .or_else(|| (desktop && dependencies(&row, &work).is_err()).then_some("dependencies"));
    if let Some(code) = failure {
        return store.write(|db| {
            before(db)?;
            ensure!(source(db, task)? == row, "环境检查依据已变化");
            preflight::block(db, list, code)?;
            if job.is_empty() {
                preflight::waiting(db, list)?;
                return Ok(());
            }
            let request = json!({"job":job,"call":call,"hash":hash,"args":args});
            db.execute(
                "UPDATE work_blocks SET pending=? WHERE list_id=?",
                params![request.to_string(), list],
            )?;
            Ok(())
        });
    }
    record(store, &row, hash, args, &cache, job, call, &current)
}

const DUE: &str = "FROM work_due d WHERE NOT EXISTS(SELECT 1 FROM tasks t
    WHERE t.id=d.list_id AND t.origin='improvement' AND EXISTS(SELECT 1 FROM foreground_waiting))";

pub(crate) fn due(store: &Store) -> Result<bool> {
    store.read(|db| Ok(db.query_row(&format!("SELECT EXISTS(SELECT 1 {DUE})"), [], |r| r.get(0))?))
}

// 最后一项交回后，先由宿主跑清单里的具名检查，再让协调者看到结果和发起复核。
pub(crate) fn advance(store: &Store, stop: &std::sync::atomic::AtomicBool) -> Result<bool> {
    let Some(rule)=store.read(|db|Ok(query(db,&format!("SELECT * {DUE} ORDER BY created_at,json_extract(resource,'$.kind')<>'types',id LIMIT 1"),[])?.pop()))? else {return Ok(false)};
    let list = field(&rule, "list_id");
    let item = field(&rule, "id");
    let hash = required(&rule, "tree_hash")?;
    let spec = field(&rule, "resource");
    let current = |db: &Connection| -> Result<bool> {
        Ok(!stop.load(std::sync::atomic::Ordering::Acquire)
            && db.query_row(
                &format!("SELECT EXISTS(SELECT 1 {DUE} AND id=? AND candidate=? AND tree_hash=?)"),
                params![item, field(&rule, "candidate"), hash],
                |r| r.get::<_, bool>(0),
            )?)
    };
    let result = run(store, list, "", item, hash, &parsed(spec), &|db| {
        ensure!(current(db)?, "候选已变化或宿主已停止");
        Ok(())
    })
    .and_then(|()| {
        let work = store
            .root
            .join("trees")
            .join(field(&rule, "space"))
            .join("work");
        ensure!(
            environment::tree_hash(&work)? == hash,
            "检查期间工作树发生变化，请重新交回"
        );
        Ok(())
    });
    store.receipt(|db| {
        if !current(db)? {
            return Ok(db.query_row(
                "SELECT EXISTS(SELECT 1 FROM work_blocks WHERE list_id=?)",
                [list],
                |r| r.get(0),
            )?);
        }
        if let Err(e) = &result {
            let reason = redact(&e.to_string());
            let proof = event(
                db,
                "work.check_failed",
                list,
                "host",
                json!({"item_id":item,"reason":reason,"tree_hash":hash}),
            )?;
            db.execute(
                "UPDATE work_items SET proof=? WHERE id=?",
                params![proof, item],
            )?;
        } else {
            let row = source(db, list)?;
            let saved = one(
                db,
                "SELECT receipt,result FROM work_checks WHERE scope=? AND tree_hash=? AND spec=?",
                params![field(&row, "scope"), hash, spec],
            )?;
            apply(
                db,
                list,
                field(&saved, "receipt"),
                spec,
                &parsed(field(&saved, "result")),
            )?;
        }
        Ok(true)
    })
}

fn record(
    store: &Store,
    row: &Value,
    hash: &str,
    args: &Value,
    cache: &Path,
    job: &str,
    call: &str,
    current: &impl Fn() -> Result<()>,
) -> Result<()> {
    let result = perform(store, row, hash, args, cache, current)?;
    let list = field(row, "task_id");
    let scope = field(row, "scope");
    let spec = args.to_string();
    current()?;
    store.receipt(|db|{
        ensure!(source(db,list)?==*row,"检查依据已变化");
        let receipt=event(db,"work.checked",list,"host",json!({"spec":args,"tree_hash":hash,"passed":result["passed"],"result":result,"job_id":job}))?;
        db.execute("INSERT INTO work_checks VALUES(?,?,?,?,?,?,?) ON CONFLICT(scope,tree_hash,spec) DO NOTHING",params![scope,hash,spec,receipt,job,call,result.to_string()])?;
        Ok(())
    })
}

// 勾选时间只供显示。复核和入队读同一套依据，任一旧回执都不能替新版本过关。
pub(crate) fn missing(db: &Connection, list: &str, hash: &str) -> Result<Vec<Value>> {
    let row = source(db, list)?;
    query(db,"SELECT i.kind,i.title,i.resource,i.proof FROM work_items i
        JOIN work_lists l ON i.list_id=l.task_id
        LEFT JOIN events e ON e.id=i.proof AND e.task_id=l.task_id
        LEFT JOIN work_checks c ON c.receipt=i.proof AND c.tree_hash=?2 AND c.scope=?3
        WHERE i.list_id=?1 AND (i.section='check' AND i.kind NOT IN ('review','independent','full') OR i.kind='commit')
        AND (i.completed_at IS NULL OR NOT coalesce(CASE i.kind
          WHEN 'commit' THEN i.proof=l.candidate
          WHEN 'environment' THEN (e.kind='work.ready' OR e.kind='work.candidate' AND json_extract(e.data,'$.environment')=1)
              AND json_extract(e.data,'$.commit')=l.candidate AND json_extract(e.data,'$.tree_hash')=?2
              AND json_extract(e.data,'$.rev')=?4 AND NOT EXISTS(SELECT 1 FROM work_blocks WHERE list_id=?1)
          WHEN 'diff' THEN e.kind='work.candidate' AND json_extract(e.data,'$.diff_check')=1
              AND json_extract(e.data,'$.commit')=l.candidate AND json_extract(e.data,'$.tree_hash')=?2
              AND json_extract(e.data,'$.rev')=?4
          WHEN 'custom' THEN EXISTS(SELECT 1 FROM events v JOIN work_reviews r ON r.request=json_extract(v.data,'$.request'),
              json_each(v.data,'$.checks') p WHERE v.id=i.proof AND v.kind='verification.submitted' AND r.list_id=i.list_id
              AND r.tree_hash=?2 AND json_extract(v.data,'$.tree_hash')=?2 AND json_extract(v.data,'$.verdict')='supported'
              AND json_extract(p.value,'$.item_id')=i.id AND json_extract(p.value,'$.receipt') IS NOT NULL)
          WHEN 'host' THEN c.spec=i.resource AND json_extract(c.result,'$.passed')=1
          WHEN 'reproduce' THEN json_extract(c.spec,'$.kind')='reproduce' AND json_extract(c.result,'$.passed')=1
              AND json_extract(c.result,'$.matched')=1 AND json_extract(c.result,'$.reproduced')=1
              AND json_extract(c.result,'$.baseline.base')=l.base AND json_extract(c.result,'$.baseline.matched')=1
              AND json_extract(c.result,'$.baseline.exit_code')<>0
        END,0)) ORDER BY i.rowid",params![list,hash,field(&row,"scope"),row["rev"].as_i64()])
}

// 成员仍在等待时，由宿主补跑原检查。内容已变则只恢复原回合，不能给新树套用旧凭证。
pub(super) fn resume(
    store: &Store,
    block: &Value,
    stop: &std::sync::atomic::AtomicBool,
) -> Result<()> {
    let list = required(block, "list_id")?;
    let request = parsed(required(block, "pending")?);
    let job = required(&request, "job")?;
    let hash = required(&request, "hash")?;
    let args = &request["args"];
    let row = store.read(|db| source(db, list))?;
    let cache = build_cache(store, &row, "check")?;
    let current = || {
        store.read(|db|{
        ensure!(!stop.load(std::sync::atomic::Ordering::Acquire),"宿主已停止");
        ensure!(source(db,list)?==row && db.query_row("SELECT EXISTS(SELECT 1 FROM work_blocks b JOIN jobs j
            ON j.id=? AND j.state='queued' JOIN tasks t ON t.id=j.task_id AND j.rev=t.rev LEFT JOIN goals g ON g.id=t.goal_id
            WHERE b.list_id=? AND b.pending=? AND coalesce(g.state,'active')='active')",params![job,list,field(block,"pending")],|r|r.get::<_,bool>(0))?,"阻塞工作已变化");
        Ok(())
    })
    };
    let _lock = acquire(store, &current)?;
    let work = store
        .root
        .join("trees")
        .join(field(&row, "space"))
        .join("work");
    if environment::tree_hash(&work)? != hash {
        return Ok(());
    }
    let spec = args.to_string();
    let scope = field(&row, "scope");
    if !store.read(|db| {
        Ok(db.query_row(
            "SELECT EXISTS(SELECT 1 FROM work_checks WHERE scope=? AND tree_hash=? AND spec=?)",
            params![scope, hash, spec],
            |r| r.get::<_, bool>(0),
        )?)
    })? {
        record(
            store,
            &row,
            hash,
            args,
            &cache,
            job,
            required(&request, "call")?,
            &current,
        )?;
    }
    if environment::tree_hash(&work)? != hash {
        return Ok(());
    }
    store.write(|db| {
        ensure!(source(db, list)? == row, "恢复期间任务已变化");
        let saved = one(
            db,
            "SELECT receipt,result FROM work_checks WHERE scope=? AND tree_hash=? AND spec=?",
            params![scope, hash, spec],
        )?;
        apply(
            db,
            list,
            field(&saved, "receipt"),
            &spec,
            &parsed(field(&saved, "result")),
        )
    })
}

pub(super) fn title(args: &Value) -> String {
    match field(args, "kind") {
        "types" => "桌面类型检查".to_owned(),
        "reproduce" => format!("复现并复测 {}", field(args, "case")),
        "screenshot" => format!("截图核对 {}", field(args, "target")),
        _ => format!("{} · {}", field(args, "target"), field(args, "case")),
    }
}

fn apply(db: &Connection, list: &str, receipt: &str, spec: &str, result: &Value) -> Result<()> {
    if spec == DIFF {
        return Ok(());
    }
    let args = parsed(spec);
    let title = title(&args);
    let passed = result["passed"] == true;
    db.execute("INSERT INTO work_items(id,list_id,section,kind,title,reason,resource,proof,created_at,completed_at)
        VALUES(?,?,'check','host',?,'成员申请，宿主执行',?,?,?,?)
        ON CONFLICT DO UPDATE SET proof=excluded.proof,completed_at=excluded.completed_at",
        params![id("WI"),list,title,spec,receipt,now(),passed.then(now)])?;
    if args["kind"] == "reproduce" && passed {
        complete(db, list, "reproduce", receipt)?;
    }
    if !passed {
        db.execute(
            "UPDATE work_items SET completed_at=NULL,proof='' WHERE list_id=? AND kind='checks'",
            [list],
        )?;
    }
    checks(db, list)
}

pub(crate) fn bind(
    db: &Connection,
    task: &str,
    job: &str,
    call: &str,
    member: &str,
    attempt: &str,
    hash: &str,
    args: &Value,
) -> Result<Value> {
    let row = source(db, task)?;
    let list = field(&row, "task_id");
    if let Some(blocked) =
        query(db, "SELECT reason FROM work_blocks WHERE list_id=?", [list])?.pop()
    {
        return Ok(json!({"blocked":blocked["reason"],"end_turn":true}));
    }
    let spec = spec(args).to_string();
    let check = one(
        db,
        "SELECT * FROM work_checks WHERE scope=? AND tree_hash=? AND spec=?",
        params![field(&row, "scope"), hash, spec],
    )
    .context("检查完成后候选已变化，请重新申请")?;
    let mut result = parsed(field(&check, "result"));
    let receipt = field(&check, "receipt");
    if let Some(name) = args.get("image") {
        ensure!(
            result["images"]
                .as_array()
                .is_some_and(|images| images.iter().any(|image| image["name"] == *name)),
            "未找到本次检查的指定截图"
        );
    }
    apply(db, list, receipt, &spec, &result)?;
    result["receipt"] = receipt.into();
    result["tree_hash"] = hash.into();
    result["reused"] = json!(check["job_id"] != job || check["call_id"] != call);
    event(
        db,
        "receipt",
        task,
        member,
        json!({"attempt_id":attempt,"job_id":job,"stage":"completed","action":call,"host_tool":"e0_check",
        "item":{"id":call,"type":"hostCheck","receipt":receipt,"tree_hash":hash,"success":result["passed"],
            "status":if result["passed"]==true{"completed"}else{"failed"},"reused":result["reused"]}}),
    )?;
    Ok(result)
}

pub(crate) fn restore(db: &Connection, list: &str, hash: &str) -> Result<()> {
    let specs = query(
        db,
        "SELECT resource,owner FROM work_items WHERE list_id=? AND kind='host'",
        [list],
    )?;
    if specs.is_empty() {
        return Ok(());
    }
    let row = source(db, list)?;
    for item in specs {
        let spec = field(&item, "resource");
        if let Some(result) = query(
            db,
            "SELECT receipt,result FROM work_checks WHERE scope=? AND tree_hash=? AND spec=?",
            params![field(&row, "scope"), hash, spec],
        )?
        .pop()
        {
            if item["owner"] == "host" {
                event(
                    db,
                    "work.reused",
                    list,
                    "host",
                    json!({"receipt":result["receipt"],"tree_hash":hash}),
                )?;
            }
            apply(
                db,
                list,
                field(&result, "receipt"),
                spec,
                &parsed(field(&result, "result")),
            )?;
        }
    }
    Ok(())
}

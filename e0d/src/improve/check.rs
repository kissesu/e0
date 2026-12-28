//! 验证群由宿主以固定命令复跑。修复者的文字和工作目录不用于判定结果。
use super::*;
use std::{
    io::{Read, Seek},
    os::unix::{fs::symlink, process::CommandExt},
    process::{Command, Stdio},
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::{Duration, Instant},
};
use tempfile::{TempDir, tempdir};

pub(super) const APP: &str = "e0 Next.app";

pub(super) fn location(root: &Path, row: &Value) -> Result<PathBuf> {
    let key = required(row, "id")?;
    ensure!(
        key.starts_with("IM-") && key.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'),
        "无效的候选目录"
    );
    let dir = root.join("improvements").join(key);
    environment::managed(root, &dir)?;
    Ok(dir)
}

struct Run<'a> {
    store: &'a Store,
    row: &'a Value,
    stop: &'a AtomicBool,
    workspace: TempDir,
    tree: String,
    revision: String,
    deps: PathBuf,
    member: String,
}
struct Output {
    code: i32,
    out: Vec<u8>,
    err: Vec<u8>,
}
impl Output {
    fn success(&self) -> bool {
        self.code == 0
    }
    fn digest(&self) -> String {
        sha(format!(
            "{}:{}:{}",
            self.code,
            sha(&self.out),
            sha(&self.err)
        ))
    }
    fn reason(&self) -> String {
        // 不把编译器回显的源码、文件路径或原始输出写入事件。
        format!("退出码 {}，输出摘要 {}", self.code, self.digest())
    }
}

impl<'a> Run<'a> {
    fn new(store: &'a Store, row: &'a Value, stop: &'a AtomicBool, revision: &str) -> Result<Self> {
        let source = source::authorized(store, row)?;
        let workspace = tempdir()?;
        let root = workspace.path();
        let tree = source::restore(&store.root, revision, root)?;
        let deps = source
            .join("desktop/node_modules")
            .canonicalize()
            .context("本机缺少已安装的桌面依赖")?;
        ensure!(
            deps.ends_with("desktop/node_modules")
                && deps.is_dir()
                && !deps.starts_with(&store.root)
                && !store.root.starts_with(&deps),
            "依赖目录不能与数据目录交叉"
        );
        ensure!(
            environment::digest(&source.join("desktop/package-lock.json"))?
                == environment::digest(&root.join("desktop/package-lock.json"))?,
            "离线依赖与源码锁定版本不同"
        );
        symlink(&deps, root.join("desktop/node_modules"))?;
        let member = format!("{}-ve-1", field(row, "check_group"));
        Ok(Self {
            store,
            row,
            stop,
            workspace,
            revision: revision.to_owned(),
            tree,
            deps,
            member,
        })
    }

    fn perform(&self, dir: &str, bin: &str, args: &[&str]) -> Result<Output> {
        // 命令和选项只能来自下面的固定复跑列表。隔离用户主目录、凭据、业务库及外部写入。
        let root = self.workspace.path().canonicalize()?;
        let home =
            PathBuf::from(std::env::var_os("HOME").context("没有用户目录")?).canonicalize()?;
        let cargo = home.join(".cargo");
        let runtime = home.join(".rustup");
        let local = home.join(".local/bin");
        let node = local
            .join("node")
            .canonicalize()
            .ok()
            .filter(|p| p.is_file());
        let cache = root.join("cache");
        let lab = root.join("home");
        let sandbox = root.join("tmp");
        for path in [&cache, &lab, &sandbox] {
            fs::create_dir_all(path)?;
        }
        if !cache.join("registry").try_exists()? && cargo.join("registry").is_dir() {
            symlink(cargo.join("registry"), cache.join("registry"))?;
        }
        let tools = [
            cargo.join("bin"),
            local,
            "/opt/homebrew/bin".into(),
            "/usr/local/bin".into(),
            "/usr/bin".into(),
            "/bin".into(),
            "/usr/sbin".into(),
            "/sbin".into(),
        ];
        let mut paths = vec![
            root.clone(),
            runtime.clone(),
            cargo.join("bin"),
            cargo.join("registry"),
            self.deps.clone(),
        ];
        let quote = |p: &Path| serde_json::to_string(&p.to_string_lossy()).unwrap();
        let mut profile = String::from(
            "(version 1)(allow default)(deny network*)(deny file-write*)(deny file-read-data (subpath \"/Users\") (subpath \"/Volumes\") (subpath \"/private/tmp\") (subpath \"/private/var/folders\") (subpath \"/private/var/root\"))",
        );
        for dir in [
            "/usr",
            "/System",
            "/bin",
            "/sbin",
            "/Library",
            "/private/etc",
            "/private/var/db",
            "/dev",
            "/opt/homebrew",
        ] {
            paths.push(dir.into());
        }
        profile.push_str(&format!(
            "(allow file-read-data (path-ancestors {}))",
            quote(&root)
        ));
        for path in &paths {
            profile.push_str(&format!("(allow file-read-data (subpath {}))", quote(path)));
        }
        if let Some(node) = node {
            profile.push_str(&format!(
                "(allow file-read-data (literal {}))",
                quote(&node)
            ));
        }
        if Path::new(bin).is_absolute() {
            profile.push_str(&format!(
                "(allow file-read-data (literal {}))",
                quote(Path::new(bin))
            ));
        }
        profile.push_str(&format!(
            "(allow file-write* (subpath {}) (literal \"/dev/null\"))",
            quote(&root)
        ));
        profile.push_str(&format!(
            "(deny file-read* file-write* (subpath {}))",
            quote(&self.store.root)
        ));
        let mut out = tempfile::tempfile_in(&root)?;
        let mut err = tempfile::tempfile_in(&root)?;
        let mut cmd = Command::new("/usr/bin/sandbox-exec");
        cmd.env_clear()
            .args(["-p", &profile, "/usr/bin/env", bin])
            .args(args)
            .current_dir(root.join(dir))
            .env("PATH", std::env::join_paths(tools)?)
            .env("HOME", &lab)
            .env("TMPDIR", &sandbox)
            .env("CARGO_HOME", &cache)
            .env("RUSTUP_HOME", runtime)
            .env("CARGO_BUILD_JOBS", "3")
            .env("RUST_TEST_THREADS", "2")
            .env("CARGO_NET_OFFLINE", "true")
            .env("E0_BACKGROUND_TEST", "1")
            .env("E0_REUSE_APP_ICON", root.join("current.icns"))
            .env("E0_SOURCE_TREE", &self.tree)
            .env("E0_SOURCE_COMMIT", &self.revision)
            .env("CLANG_MODULE_CACHE_PATH", root.join("clang"))
            .env("SWIFT_MODULECACHE_PATH", root.join("swift"))
            .stdin(Stdio::null())
            .stdout(out.try_clone()?)
            .stderr(err.try_clone()?)
            .process_group(0);
        current_read(self.store, self.row)?;
        let mut child = cmd.spawn()?;
        let start = Instant::now();
        let code = loop {
            if let Some(status) = child.try_wait()? {
                break status.code().unwrap_or(-1);
            }
            if self.stop.load(Ordering::Acquire)
                || start.elapsed() > Duration::from_secs(1200)
                || current_read(self.store, self.row).is_err()
            {
                // SAFETY: 只停止刚用独立进程组启动且尚未回收的本次复跑。
                unsafe {
                    libc::kill(-(child.id() as i32), libc::SIGKILL);
                }
                let _ = child.wait();
                bail!("处理依据已变更、后台停止或命令超时");
            }
            thread::sleep(Duration::from_millis(250));
        };
        let read = |file: &mut fs::File| -> Result<Vec<u8>> {
            file.rewind()?;
            let mut bytes = vec![];
            file.take(16 * 1024 * 1024).read_to_end(&mut bytes)?;
            Ok(bytes)
        };
        Ok(Output {
            code,
            out: read(&mut out)?,
            err: read(&mut err)?,
        })
    }

    fn record(
        &self,
        kind: &str,
        round: i64,
        command: &str,
        out: &Output,
        passed: bool,
    ) -> Result<()> {
        self.store.write(|db|{
            current(db,self.row)?;
            let digest=out.digest();
            let receipt=event(db,"improvement.executed",field(self.row,"check_task"),&self.member,
                json!({"run":self.row["id"],"kind":kind,"round":round,"revision":self.revision,"tree":self.tree,
                   "command":command,"exit_code":out.code,"result_hash":digest,"passed":passed}))?;
            db.execute("INSERT INTO improvement_checks(receipt,run,kind,revision,round,status,passed,result_hash,at)
                VALUES(?,?,?,?,?,?,?,?,?)",params![receipt,field(self.row,"id"),kind,self.revision,round,out.code,passed,digest,now()])?;
            Ok(())
        })?;
        ensure!(passed, "{kind} 未通过，{}", out.reason());
        Ok(())
    }

    fn package(&self, rollback: bool) -> Result<(PathBuf, Value)> {
        let source = source::digest(self.workspace.path())?;
        let exe = std::env::current_exe()?;
        let app = supervise::packaged(&exe).context("没有已安装的程序包")?;
        fs::copy(
            app.join("Contents/Resources/e0.icns"),
            self.workspace.path().join("current.icns"),
        )?;
        let output = self.perform("desktop", "node", &["scripts/package.mjs"])?;
        self.record(
            if rollback { "rebuild" } else { "build" },
            0,
            "node scripts/package.mjs",
            &output,
            output.success(),
        )?;
        let app = self
            .workspace
            .path()
            .join("desktop/release")
            .join(APP)
            .canonicalize()?;
        ensure!(
            app.starts_with(self.workspace.path().canonicalize()?),
            "构建输出发生重定向"
        );
        let manifest = supervise::inspect_candidate(&app)?;
        ensure!(
            manifest["source_hash"] == source
                && manifest["commit"] == self.revision
                && manifest["tree"] == self.tree,
            "构建来源和验证提交不符"
        );
        Ok((app, manifest))
    }
    fn sample(&self, app: &Path, recipe: &str, kind: &str, round: i64) -> Result<()> {
        let exe = app.join("Contents/Resources/e0d");
        let output = self.perform(
            "",
            exe.to_str().context("程序入口无效")?,
            &["replay", recipe],
        )?;
        let actual = serde_json::from_slice::<Value>(&output.out).ok();
        let expected = replay::expected(recipe)?;
        let pass = output.success()
            && actual.as_ref().is_some_and(|v| {
                v["handled"].is_boolean() && (v == &expected) == (kind != "baseline")
            });
        self.record(kind, round, &format!("e0d replay {recipe}"), &output, pass)
    }

    fn suite(&self, kind: &str, round: i64, suite: &str, failed: &[String]) -> Result<Vec<String>> {
        let mut args = vec!["test", "--offline", "--locked"];
        if suite == "lib" {
            args.push("--lib")
        } else if !suite.is_empty() {
            args.extend(["--test", suite])
        }
        let out = self.perform("e0d", "cargo", &args)?;
        let text = std::str::from_utf8(&out.out).unwrap_or_default();
        let (pass, failures) = suite_result(out.code, text, kind == "baseline", failed);
        self.record(
            kind,
            round,
            &format!("cargo {}", args.join(" ")),
            &out,
            pass,
        )?;
        Ok(failures)
    }

    fn extra(&self, test: &str, round: i64) -> Result<()> {
        match test {
            "rust" => self.suite("rust", round, "", &[]).map(|_| ()),
            "lint" => {
                let args = [
                    "clippy",
                    "--offline",
                    "--locked",
                    "--all-targets",
                    "--",
                    "-D",
                    "warnings",
                ];
                let out = self.perform("e0d", "cargo", &args)?;
                self.record(
                    test,
                    round,
                    &format!("cargo {}", args.join(" ")),
                    &out,
                    out.success(),
                )
            }
            "desktop" => {
                let args = ["node_modules/typescript/bin/tsc", "--noEmit"];
                let out = self.perform("desktop", "node", &args)?;
                self.record(test, round, "tsc --noEmit", &out, out.success())?;
                let build = self.perform("desktop", "node", &["scripts/build.mjs"])?;
                self.record(
                    test,
                    round,
                    "node scripts/build.mjs",
                    &build,
                    build.success(),
                )?;
                let tests = self.perform(
                    "desktop",
                    "node",
                    &[
                        "node_modules/tsx/dist/cli.mjs",
                        "--test",
                        "tests/renderer.test.ts",
                    ],
                )?;
                self.record(
                    test,
                    round,
                    "tsx --test tests/renderer.test.ts",
                    &tests,
                    tests.success() && String::from_utf8_lossy(&tests.out).contains("# fail 0"),
                )
            }
            "original" | "history" | "normal" => Ok(()),
            _ => bail!("评测用例没有登记"),
        }
    }
    fn retain(&self, app: &Path, manifest: &Value) -> Result<()> {
        let dir = location(&self.store.root, self.row)?;
        if dir.exists() {
            fs::remove_dir_all(&dir)?;
        }
        fs::create_dir_all(&dir)?;
        let dest = dir.join(APP);
        ensure!(
            Command::new("/usr/bin/ditto")
                .args(["--norsrc", "--noextattr", "--noqtn"])
                .arg(app)
                .arg(&dest)
                .status()?
                .success(),
            "保留候选失败"
        );
        ensure!(
            supervise::inspect_candidate(&dest)? == *manifest,
            "校验后的程序已改变"
        );
        Ok(())
    }
}

fn suite_result(code: i32, text: &str, baseline: bool, failed: &[String]) -> (bool, Vec<String>) {
    let names = |status: &str| {
        text.lines()
            .filter_map(|line| {
                line.strip_prefix("test ")?
                    .strip_suffix(status)
                    .map(str::to_owned)
            })
            .collect::<Vec<_>>()
    };
    let failures = names(" ... FAILED");
    let passed = names(" ... ok");
    let valid = if baseline {
        code == 101 && text.contains("test result: FAILED.") && !failures.is_empty()
    } else {
        code == 0
            && text.contains("test result: ok.")
            && !passed.is_empty()
            && failures.is_empty()
            && failed.iter().all(|name| passed.contains(name))
    };
    (valid, failures)
}

fn suite(step: &str) -> Result<&'static str> {
    Ok(match step {
        "command" | "file" => "environment",
        "turn" | "usage" => "recovery",
        "tool" => "ensemble",
        "follow" => "kernel",
        "reply" => "groups",
        "upgrade" => "upgrade_recovery",
        "delivery" => "repair",
        _ => bail!("没有相应的离线复跑入口"),
    })
}

pub(super) fn verify(store: &Store, row: &Value, stop: &AtomicBool) -> Result<bool> {
    let task = field(row, "check_task");
    let step = field(row, "reproduce");
    let base = required(row, "initial_commit")?;
    let revision = source::revision(&store.root, base, required(row, "commit_id")?)?;
    let (policy,history)=store.write(|db|{
        current(db,row)?;
        let reviewer=one(db,"SELECT t.member_id FROM tasks t JOIN members m ON m.id=t.member_id AND t.group_id=m.group_id
            JOIN groups g ON g.id=m.group_id WHERE t.id=? AND t.group_id=? AND t.group_id<>? AND m.role='ve'
            AND m.status='active' AND g.status='active' AND g.goal_id='e0-self' AND t.state IN ('queued','running')",
            params![task,field(row,"check_group"),field(row,"fix_group")])?;
        let changed=db.execute("UPDATE tasks SET state='running',progress='独立复跑',build=?,updated_at=? WHERE id=? AND state='queued'",params![build(),now(),task])?;
        if changed>0 {
            let version=crate::versions::bind(db,task)?;
            event(db,"verification.assigned",task,"host",json!({"run":row["id"],"worker":reviewer["member_id"],"runner":"host","commit":revision.commit,"version":version}))?;
        }
        Ok((approval::body(db,"evaluation")?,replay::history(db,step)?))
    })?;
    let app = std::env::current_exe()?;
    let installed = supervise::packaged(&app).context("开发构建没有可换版的已安装应用")?;
    ensure!(
        parsed(field(row, "initial_manifest")) == supervise::inspect_candidate(installed)?,
        "验证期间运行版本已变化"
    );
    // 首先用旧版确认失败确实存在。启动失败、缺依赖和空测试都不算复现。
    let reminder = step.starts_with("reminder.");
    let baseline = Run::new(store, row, stop, base)?;
    let failures = if reminder {
        baseline.sample(installed, step, "baseline", 0)?;
        ensure!(!history.is_empty(), "缺少过往已成功的同类回执，先保留问题");
        vec![]
    } else {
        baseline.suite("baseline", 0, suite(step)?, &[])?
    };
    drop(baseline);
    let run = Run::new(store, row, stop, &revision.commit)?;
    let (candidate, manifest) = run.package(false)?;
    let n = policy["repetitions"].as_i64().context("复跑判据无效")?;
    ensure!((1..=10).contains(&n), "复跑次数超出范围");
    for round in 1..=n {
        if reminder {
            run.sample(&candidate, step, "original", round)?;
            let normal = if step == "reminder.interval" {
                "reminder.repeat"
            } else {
                "reminder.interval"
            };
            run.sample(&candidate, normal, "normal", round)?;
            for item in &history {
                run.sample(&candidate, required(item, "recipe")?, "history", round)?;
            }
        } else {
            run.suite("original", round, suite(step)?, &failures)?;
            run.suite("normal", round, "lib", &[])?;
            run.suite(
                "history",
                round,
                if suite(step)? == "recovery" {
                    "upgrade_recovery"
                } else {
                    "recovery"
                },
                &[],
            )?;
        }
        for test in policy["cases"].as_array().context("缺少复跑用例")? {
            run.extra(test.as_str().context("复跑用例未登记")?, round)?;
        }
    }
    ensure!(
        source::digest(run.workspace.path())? == manifest["source_hash"],
        "独立复跑期间源码已变化"
    );
    run.retain(&candidate, &manifest)?;
    store.write(|db|{
        current(db,row)?;
        let checked=query(db,"SELECT receipt,kind,revision,round,result_hash FROM improvement_checks WHERE run=? AND passed=1 ORDER BY rowid",[field(row,"id")])?;
        ensure!(checked.iter().any(|r|r["kind"]=="baseline" && r["revision"]==base),"原失败回执没有绑定原提交");
        ensure!(checked.iter().any(|r|r["kind"]=="build" && r["revision"]==revision.commit),"构建回执与候选提交不符");
        let receipts:Vec<_>=checked.iter().map(|r|&r["receipt"]).collect();
        for round in 1..=n{
            for kind in ["original","normal","history"]{
                ensure!(checked.iter().any(|r|r["revision"]==revision.commit&&r["kind"]==kind&&r["round"]==round),"缺少同一提交的独立复跑回执");
            }
        }
        let proof=json!({"run":row["id"],"issue":row["issue"],"commit":revision.commit,"source_hash":manifest["source_hash"],"build":manifest["build"],
            "verdict":"supported","runner":"host","receipts":receipts,"baseline":base,"failed_tests":failures,"history":history.iter().map(|v|&v["id"]).collect::<Vec<_>>(),"repetitions":n,
            "rev":1,"goal_rev":row["goal_rev"],"stale":false});
        let receipt=event(db,"verification.submitted",task,&run.member,proof.clone())?;
        let text=format!("{} 在旧版本可复现。源码 {} 的原失败条件、正常样本和历史回放均独立通过 {} 轮。变更摘要 {}。采用后仍须核对复发。",row["cluster"],revision.commit,n,sha(&revision.diff));
        let key=id("MEM");
        db.execute("INSERT INTO goal_memory(id,goal_id,group_id,member_id,task_id,topic,text,scope,groups,verification,verdict,evidence,created_at)
            VALUES(?,'e0-self',?,?,?,?,?,'本次复跑条件','[]',?,'supported',?,?)",params![key,field(row,"check_group"),run.member,task,field(row,"cluster"),text,receipt,proof.to_string(),now()])?;
        event(db,"memory.written",task,&run.member,json!({"id":key,"verification":receipt,"topic":row["cluster"],"scope":"本次复跑条件","groups":[],"verdict":"supported","sha256":sha(&text)}))?;
        db.execute("UPDATE tasks SET state='done',updated_at=?,progress='三类样本已独立复跑' WHERE id=?",params![now(),task])?;
        event(db,"task.completed",task,"host",json!({"verification":receipt}))?;
        close_group(db,field(row,"check_group"),"独立验证回执与经验已经留存")?;
        let (stage,proposal)=if revision.protected {
            let proposal=approval::kernel(db,&manifest,&revision.diff,&run.member,"候选涉及受保护的宿主内核、授权、监控或评测")?;
            ("awaiting",required(&proposal,"id")?.to_owned())
        }else{
            approval::permit(db,&manifest,field(row,"id"))?;
            ("ready",String::new())
        };
        db.execute("UPDATE improvement_runs SET stage=?,proposal=?,candidate=?,updated_at=? WHERE id=?",params![stage,proposal,manifest.to_string(),now(),field(row,"id")])?;
        db.execute("UPDATE problems SET state=? WHERE id=?",params![stage,field(row,"issue")])?;
        event(db,"improvement.verified",task,"host",json!({"run":row["id"],"revision":revision.commit,"verification":receipt,"stage":stage,"proposal_id":proposal}))?;
        Ok(true)
    })
}

pub(super) fn rebuild(store: &Store, row: &Value, stop: &AtomicBool) -> Result<Value> {
    let run = Run::new(store, row, stop, required(row, "initial_commit")?)?;
    let (app, manifest) = run.package(true)?;
    let initial = parsed(field(row, "initial_manifest"));
    for name in [
        "source_hash",
        "lock_hash",
        "data_format",
        "protocol",
        "version",
    ] {
        ensure!(
            manifest[name] == initial[name],
            "重建时源版本、依赖或格式不符"
        );
    }
    run.retain(&app, &manifest)?;
    Ok(manifest)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn failed_cases_must_reappear_and_pass() {
        let (ok, failures) = suite_result(
            101,
            "test a::one ... FAILED\ntest result: FAILED.",
            true,
            &[],
        );
        assert!(ok);
        assert!(!suite_result(101, "error: failed to compile", true, &[]).0);
        assert!(!suite_result(0, "test result: ok. 0 passed", false, &failures).0);
        assert!(
            !suite_result(
                0,
                "test a::other ... ok\ntest result: ok.",
                false,
                &failures
            )
            .0
        );
        assert!(suite_result(0, "test a::one ... ok\ntest result: ok.", false, &failures).0);
    }
}

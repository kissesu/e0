// 全部在临时目录中的真实 Git 仓库上运行真实命令，不连接模型。
use super::process::{Guard, guard, reap};
use super::*;
use std::process::Command;

struct Temp(PathBuf);
impl Temp {
    fn new() -> Result<Self> {
        let dir = Self(
            env::temp_dir()
                .canonicalize()?
                .join(format!("e0-test-{}", id())),
        );
        fs::create_dir(&dir.0)?;
        Ok(dir)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        for dir in [&self.0, &backup::store(&self.0)] {
            let _ = fs::remove_dir_all(dir);
        }
    }
}
fn commit(repo: &Path, files: &[(&str, &str)]) -> Result<String> {
    for (name, text) in files {
        let path = repo.join(name);
        fs::create_dir_all(path.parent().unwrap())?;
        fs::write(path, text)?;
    }
    workspace::git(repo, &["add", "--all"])?;
    workspace::git(repo, &["commit", "--quiet", "-m", "测试提交"])?;
    workspace::git(repo, &["rev-parse", "HEAD"])
}
fn call(app: &mut App, p: &str, cmd: &str, body: V) -> Result<V> {
    app.call(&json!({"project":p,"cmd":cmd,"body":body,"request":id(),"owner":app.owner}))
}
// 命令是否套上了系统保护。常规测试已在沙箱内时不能再套一层。
fn protected(guard: &Guard) -> bool {
    matches!(guard, Guard::Sandbox(_)) && !crate::guard::nested()
}
struct Bench {
    app: App,
    p: String,
    repo: Temp,
    base: String,
    root: Temp,
}
impl Bench {
    fn new(files: &[(&str, &str)]) -> Result<Self> {
        let (root, repo) = (Temp::new()?, Temp::new()?);
        workspace::git(&repo.0, &["init", "--quiet", "-b", "main"])?;
        let base = commit(&repo.0, files)?;
        let mut app = App::open(root.0.clone())?;
        let p = call(&mut app, "global", "project", json!({"name":"验证"}))?["id"]
            .as_str()
            .unwrap()
            .to_owned();
        let mut bench = Self {
            app,
            p,
            repo,
            base,
            root,
        };
        bench.bind()?;
        Ok(bench)
    }
    fn bind(&mut self) -> Result<()> {
        let path = json!({"path":self.repo.0});
        self.call("bindRepository", path).map(drop)
    }
    fn call(&mut self, cmd: &str, body: V) -> Result<V> {
        call(&mut self.app, &self.p.clone(), cmd, body)
    }
    fn save(&mut self, command: &str, extra: V) -> Result<V> {
        let mut body =
            json!({"name":"测试","command":command,"timeout":60,"output":64,"env":[],"files":[]});
        for (key, value) in extra.as_object().unwrap() {
            body[key] = value.clone();
        }
        self.call("saveCheck", body)
    }
    fn wait(&mut self, run: &V) -> Result<V> {
        for _ in 0..6000 {
            self.app.settle_checks();
            let view = self.call("checks", json!({}))?;
            let found = view["runs"]
                .as_array()
                .unwrap()
                .iter()
                .find(|r| r["id"] == run["id"])
                .cloned()
                .unwrap();
            if found["result"] != "running" {
                self.app.settle_checks();
                assert!(self.app.checks.is_empty());
                assert_eq!(fs::read_dir(self.root.0.join("checks"))?.count(), 0);
                return Ok(found);
            }
            thread::sleep(Duration::from_millis(20));
        }
        Err("等待验证超时".into())
    }
    fn verify(&mut self, check: &V, extra: V) -> Result<V> {
        let mut body = json!({"id":check["id"]});
        for (key, value) in extra.as_object().unwrap() {
            body[key] = value.clone();
        }
        let run = self.call("runCheck", body)?;
        self.wait(&run)
    }
    fn output(&mut self, run: &V, role: &str) -> Result<String> {
        let v = self.call("checks", json!({"run":run["id"],"role":role}))?;
        Ok(v["output"].as_str().unwrap().to_owned())
    }
    fn state(&self) -> Result<Vec<String>> {
        [
            &["rev-parse", "HEAD"][..],
            &["status", "--porcelain", "--ignored"],
            &["for-each-ref"],
            &["worktree", "list", "--porcelain"],
            &["config", "--local", "--list"],
        ]
        .into_iter()
        .map(|args| workspace::git(&self.repo.0, args))
        .collect()
    }
}
fn gone(pid: i32) -> bool {
    let result = unsafe { libc::kill(pid, 0) };
    result != 0 && std::io::Error::last_os_error().raw_os_error() == Some(libc::ESRCH)
}

#[test]
fn four_outcomes_keep_real_evidence() -> Result<()> {
    let mut b = Bench::new(&[("run.sh", "echo 标准输出; echo 错误输出 >&2; exit $1\n")])?;
    fs::write(b.repo.0.join("未提交"), "保留")?;
    let before = b.state()?;
    for (command, extra, result, status, exit, signal, text) in [
        (
            "sh run.sh 0",
            json!({}),
            "pass",
            "pass",
            json!(0),
            V::Null,
            "标准输出\n错误输出\n",
        ),
        (
            "sh run.sh 3",
            json!({}),
            "existing",
            "fail",
            json!(3),
            V::Null,
            "标准输出\n错误输出\n",
        ),
        (
            "echo 已开始; exec sleep 60",
            json!({}),
            "existing",
            "timeout",
            V::Null,
            json!(libc::SIGTERM),
            "已开始\n",
        ),
        (
            "e0-no-such-command",
            json!({}),
            "environment",
            "missing",
            json!(127),
            V::Null,
            "not found",
        ),
        // 前一行失败后不能由后一行的成功掩盖。
        (
            "sh run.sh 4\ntrue",
            json!({}),
            "existing",
            "fail",
            json!(4),
            V::Null,
            "标准输出\n错误输出\n",
        ),
    ] {
        // 机器繁忙时命令可能来不及输出就到了时限。只在这种情况下放宽时限重跑，其余断言不变。
        let mut limit = 1;
        let (run, output) = loop {
            let extra = if status == "timeout" {
                json!({"timeout":limit})
            } else {
                extra.clone()
            };
            let check = b.save(command, extra)?;
            let run = b.verify(&check, json!({}))?;
            let output = b.output(&run, "candidate")?;
            if status != "timeout" || output.contains(text) || limit >= 64 {
                break (run, output);
            }
            limit *= 2;
        };
        assert_eq!(run["result"], result, "{run}");
        assert_eq!(run["command"], command);
        assert_eq!(run["head"], b.base);
        assert_eq!(run["compared"], 0);
        let steps = run["steps"].as_array().unwrap();
        assert_eq!(steps.len(), 1);
        let step = &steps[0];
        assert_eq!(step["status"], status);
        assert_eq!(step["exit"], exit);
        assert_eq!(step["signal"], signal);
        assert_eq!(step["commit"], b.base);
        assert_eq!(step["truncated"], 0);
        assert!(output.contains(text), "{output}");
        assert_eq!(step["digest"], hash(&output));
        assert_eq!(step["bytes"], output.len());
        if status == "timeout" {
            let limit = limit * 1000;
            assert!((limit..limit + 9000).contains(&step["elapsed"].as_i64().unwrap()));
        }
    }
    // 证据只增不改，来源仓库的提交、改动、引用、工作树和配置都不变。
    for sql in [
        "update check_run set result='pass'",
        "update check_step set output=''",
        "update project_check set command='true'",
    ] {
        assert!(b.app.db.execute(sql, []).is_err());
    }
    assert_eq!(b.state()?, before);
    let feed = b.call("read", json!({}))?["feed"].to_string();
    assert!(feed.contains("原有失败") && feed.contains("环境故障"));
    Ok(())
}

#[test]
fn baseline_separates_new_and_existing_failures() -> Result<()> {
    let old = "echo 'test old::a ... FAILED'; echo 'test ok::b ... ok'; exit 101\n";
    let mut b = Bench::new(&[("t.sh", old)])?;
    let check = b.save("sh t.sh", json!({}))?;
    commit(&b.repo.0, &[("说明.md", "无关改动")])?;
    let run = b.verify(&check, json!({}))?;
    assert_eq!(run["result"], "existing");
    assert_eq!(run["compared"], 1);
    assert_eq!(run["detail"]["existing"], json!(["old::a"]));
    assert_eq!(run["detail"]["new"], json!([]));
    assert_eq!(run["steps"][0]["role"], "baseline");
    assert_eq!(run["steps"][0]["commit"], b.base);
    assert_eq!(run["steps"][1]["exit"], 101);

    // 绑定的基线不移动，新提交里多出的失败单列。
    let both = "echo 'test old::a ... FAILED'; echo 'test new::c ... FAILED'; exit 101\n";
    commit(&b.repo.0, &[("t.sh", both)])?;
    let run = b.verify(&check, json!({}))?;
    assert_eq!(run["result"], "new");
    assert_eq!(run["detail"]["new"], json!(["new::c"]));
    assert_eq!(run["detail"]["existing"], json!(["old::a"]));

    let run = b.verify(&check, json!({"baseline":false}))?;
    assert_eq!(run["result"], "failed");
    assert_eq!(run["steps"].as_array().unwrap().len(), 1);

    commit(&b.repo.0, &[("t.sh", "exit 0\n")])?;
    assert_eq!(b.verify(&check, json!({}))?["result"], "pass");
    let missing = b.save("./absent.sh", json!({}))?;
    let run = b.verify(&missing, json!({}))?;
    assert_eq!(run["result"], "environment");
    assert_eq!(run["steps"][1]["exit"], 127);
    // 指定旧提交时与它自己的基线一致。
    let base = b.base.clone();
    let run = b.verify(&check, json!({"ref":base}))?;
    assert_eq!(run["result"], "existing");
    for name in ["absent", "--all", "a b", "HEAD:t.sh"] {
        assert!(
            b.call("runCheck", json!({"id":check["id"],"ref":name}))
                .is_err()
        );
    }
    Ok(())
}

#[test]
fn tap_failures_are_relative_to_the_checkout_and_reach_review() -> Result<()> {
    // 各步骤的检出目录、用例序号及源码行号都可能变化。
    let script = r#"while read -r number file line; do
  echo "not ok $number - 检查总额"
  echo "  ---"
  echo "  location: '$PWD/$file:$line:21'"
  echo "  ..."
done < cases
exit 1
"#;
    let mut b = Bench::new(&[("t.sh", script), ("cases", "1 a.test.cjs 5\n")])?;
    let check = b.save("sh t.sh", json!({}))?;
    let head = commit(&b.repo.0, &[("cases", "1 b.test.cjs 5\n2 a.test.cjs 10\n")])?;
    let run = b.verify(&check, json!({}))?;
    assert_eq!(run["result"], "new", "{run}");
    assert_eq!(run["detail"]["existing"], json!(["a.test.cjs · 检查总额"]));
    assert_eq!(run["detail"]["new"], json!(["b.test.cjs · 检查总额"]));
    let found = evidence(&b.app.db, &b.p, &b.base, &head, now(), HANDOFF)?;
    let sent = &found["runs"][0];
    assert_eq!(sent["newCount"], 1);
    assert_eq!(sent["steps"][1]["failureCount"], 2);
    assert_eq!(sent["steps"][1]["failures"][0], "b.test.cjs · 检查总额");

    // 即使用例名和失败总数都没有变，另一个文件失败也要归入新增。
    commit(&b.repo.0, &[("cases", "1 b.test.cjs 5\n")])?;
    let run = b.verify(&check, json!({}))?;
    assert_eq!(run["result"], "new");
    assert_eq!(run["detail"]["existing"], json!([]));
    Ok(())
}

#[test]
fn comparison_never_hides_a_new_failure() {
    let mark = |status, exit, names: &[&str]| Mark {
        status,
        exit,
        failures: names.iter().map(|v| v.to_string()).collect(),
    };
    let pass = mark("pass", Some(0), &[]);
    let plain = mark("fail", Some(1), &[]);
    let named = mark("fail", Some(1), &["a"]);
    let late = mark("timeout", None, &[]);
    let absent = mark("missing", Some(127), &[]);
    for (head, base, result) in [
        (&pass, Some(&plain), "pass"),
        (&plain, Some(&pass), "new"),
        (&plain, Some(&plain), "existing"),
        (&mark("fail", Some(2), &[]), Some(&plain), "new"),
        (&plain, Some(&named), "new"),
        (&named, Some(&plain), "new"),
        (&named, Some(&named), "existing"),
        (&mark("fail", Some(1), &["a", "a"]), Some(&named), "new"),
        (&late, Some(&pass), "new"),
        (&late, Some(&named), "new"),
        (&late, Some(&late), "existing"),
        (&absent, Some(&pass), "new"),
        (&absent, Some(&absent), "environment"),
        (&plain, Some(&absent), "unknown"),
        (&plain, Some(&late), "unknown"),
        (&plain, None, "failed"),
        (&absent, None, "environment"),
    ] {
        assert_eq!(classify(head, base, false).result, result);
    }
    assert_eq!(classify(&plain, None, true).result, "existing");
}

#[test]
fn timeout_and_cancel_end_every_process() -> Result<()> {
    // 三种后代：忽略退出信号、另建会话、父进程先退出。各自输出编号后再登记就绪。
    let script = "sh -c 'trap \"\" TERM; echo pid $$; echo $$ >> \"$READY\"; while :; do sleep 1; done' &
/usr/bin/perl -MPOSIX -e 'POSIX::setsid(); $| = 1; print \"pid $$\\n\"; open(F, \">>\", $ENV{READY}); print F \"$$\\n\"; close F; sleep 600' &
sh -c 'sleep 600 & echo pid $!; echo $! >> \"$READY\"'
echo pid $$
echo $$ >> \"$READY\"
wait
";
    let mut b = Bench::new(&[("tree.sh", script)])?;
    let marks = Temp::new()?;
    // 四个进程都就绪后才算测到了收尾。机器繁忙时固定的等待时间不够，因此按就绪情况取消，超时则放宽时限重跑。
    let mut limit = 2;
    for cancel in [false, true] {
        if cancel {
            limit = 600;
        }
        let (run, done) = loop {
            let mark = marks.0.join(id());
            let ready = || fs::read_to_string(&mark).is_ok_and(|v| v.lines().count() == 4);
            let command = format!("READY='{}' sh tree.sh", mark.display());
            let check = b.save(&command, json!({"timeout":limit}))?;
            let run = b.call("runCheck", json!({"id":check["id"]}))?;
            // 同一项目同时只运行一次。
            assert!(b.call("runCheck", json!({"id":check["id"]})).is_err());
            if cancel {
                let start = std::time::Instant::now();
                while !ready() {
                    assert!(start.elapsed() < Duration::from_secs(120), "进程未就绪");
                    thread::sleep(Duration::from_millis(20));
                }
                b.app.settle_checks();
                b.call("cancelCheck", json!({"id":run["id"]}))?;
            }
            let done = b.wait(&run)?;
            if cancel || ready() || limit >= 64 {
                break (run, done);
            }
            limit *= 2;
        };
        assert_eq!(
            done["result"],
            if cancel { "cancelled" } else { "existing" }
        );
        assert_eq!(
            done["steps"][0]["status"],
            if cancel { "cancelled" } else { "timeout" }
        );
        let output = b.output(&done, "candidate")?;
        let pids = output
            .lines()
            .filter_map(|line| line.strip_prefix("pid ")?.parse::<i32>().ok())
            .collect::<Vec<_>>();
        assert_eq!(pids.len(), 4, "{output}");
        assert!(pids.iter().all(|pid| gone(*pid)), "{pids:?}");
        let process: String = b.app.db.query_row(
            "select process from check_run where run_id=?",
            [run["id"].as_str()],
            |r| r.get(0),
        )?;
        let leader = serde_json::from_str::<V>(&process)?["pid"]
            .as_i64()
            .unwrap() as i32;
        assert!(gone(-leader));
        // 系统进程列表中按进程组核对，不只依赖信号探测。
        assert!(process::members(leader).is_empty());
        assert!(b.call("cancelCheck", json!({"id":run["id"]})).is_err());
    }
    // 正常结束后遗留的后台进程同样收尾，不影响退出码。
    let check = b.save("sleep 600 & echo pid $!", json!({}))?;
    let run = b.verify(&check, json!({}))?;
    assert_eq!(run["result"], "pass");
    let output = b.output(&run, "candidate")?;
    assert!(gone(output.trim().strip_prefix("pid ").unwrap().parse()?));
    Ok(())
}

#[test]
fn pause_and_shutdown_stop_the_command() -> Result<()> {
    let mut b = Bench::new(&[("a", "a")])?;
    let check = b.save("sleep 600", json!({}))?;
    let run = b.call("runCheck", json!({"id":check["id"]}))?;
    let rev = b.call("read", json!({}))?["rev"].clone();
    b.call("pause", json!({"enabled":true,"rev":rev}))?;
    let run = b.wait(&run)?;
    assert_eq!(run["result"], "cancelled");
    assert_eq!(run["detail"]["reason"], "项目已暂停，验证已停止");
    assert!(b.call("runCheck", json!({"id":check["id"]})).is_err());

    let mut b = Bench::new(&[("a", "a")])?;
    let check = b.save("sleep 600", json!({}))?;
    b.call("runCheck", json!({"id":check["id"]}))?;
    b.app.stop_checks();
    assert!(b.app.checks.is_empty());
    let view = b.call("checks", json!({}))?;
    assert_eq!(view["runs"][0]["result"], "interrupted");
    Ok(())
}

#[test]
fn crash_leaves_no_process_and_no_false_result() -> Result<()> {
    let mut b = Bench::new(&[("a", "a")])?;
    let check = b.save("sleep 600", json!({}))?;
    b.call("runCheck", json!({"id":check["id"]}))?;
    let mut process = None::<String>;
    for _ in 0..1000 {
        b.app.settle_checks();
        process = b
            .app
            .db
            .query_row("select process from check_run", [], |r| r.get(0))?;
        if process.is_some() {
            break;
        }
        thread::sleep(Duration::from_millis(20));
    }
    let pid = serde_json::from_str::<V>(&process.unwrap())?["pid"]
        .as_i64()
        .unwrap() as i32;
    // 丢弃运行句柄而不通知它停止，等同服务崩溃后只剩数据库记录。
    std::mem::take(&mut b.app.checks)
        .into_iter()
        .for_each(std::mem::forget);
    let Bench { app, root, p, .. } = b;
    drop(app);
    let mut app = App::open(root.0.clone())?;
    let view = call(&mut app, &p, "checks", json!({}))?;
    assert_eq!(view["runs"][0]["result"], "interrupted");
    assert_eq!(view["runs"][0]["steps"], json!([]));
    for _ in 0..100 {
        if gone(pid) {
            break;
        }
        thread::sleep(Duration::from_millis(20));
    }
    assert!(gone(pid));
    // 编号相同但启动时间不符的进程不属于这次验证，不发送信号。
    let mut other = Command::new("/bin/sleep").arg("30").spawn()?;
    reap(
        &root.0.join("checks/none"),
        &json!({"pid":other.id(),"sec":1,"usec":1}),
    );
    assert!(other.try_wait()?.is_none());
    other.kill()?;
    other.wait()?;
    Ok(())
}

#[test]
fn candidate_cannot_replace_or_weaken_the_registered_command() -> Result<()> {
    let strict = "test:\n\t@grep -q 正确 value.txt\n";
    let mut b = Bench::new(&[("Makefile", strict), ("value.txt", "正确\n")])?;
    let check = b.save("make test", json!({}))?;
    workspace::git(&b.repo.0, &["checkout", "--quiet", "-b", "candidate"])?;
    let head = commit(
        &b.repo.0,
        &[
            ("Makefile", "test:\n\t@true\n"),
            ("value.txt", "错误\n"),
            ("说明/jest.config.js", "module.exports = {}\n"),
        ],
    )?;
    workspace::git(&b.repo.0, &["checkout", "--quiet", "main"])?;
    let run = b.verify(&check, json!({"ref":"candidate"}))?;
    assert_eq!(run["command"], "make test");
    assert_eq!(run["head"], head);
    assert_eq!(run["result"], "review");
    assert_eq!(
        run["detail"]["config"],
        json!(["Makefile", "说明/jest.config.js"])
    );
    let steps = run["steps"].as_array().unwrap();
    let state = |i: usize| {
        (
            steps[i]["role"].as_str().unwrap(),
            steps[i]["status"].as_str().unwrap(),
        )
    };
    assert_eq!(state(0), ("baseline", "pass"));
    assert_eq!(state(1), ("candidate", "pass"));
    assert_eq!(state(2), ("original", "fail"));
    assert!(
        run["detail"]["reason"]
            .as_str()
            .unwrap()
            .contains("交独立复核")
    );

    // 独立复核拿到同一份真实记录，发起之后才结束的验证不混入。
    let found = evidence(&b.app.db, &b.p, &b.base, &head, now(), HANDOFF)?;
    assert_eq!((&found["total"], &found["omitted"]), (&json!(1), &json!(0)));
    let first = &found["runs"][0];
    assert_eq!(first["command"], "make test");
    assert_eq!(first["configuration"], run["detail"]["config"]);
    assert_eq!(first["steps"][2]["status"], "fail");
    let earlier = run["finished"].as_i64().unwrap() - 1;
    assert!(evidence(&b.app.db, &b.p, &b.base, &head, earlier, HANDOFF)?.is_null());

    // 改动配置但原配置仍通过时给出提示，不转成人工批准。
    workspace::git(&b.repo.0, &["checkout", "--quiet", "candidate"])?;
    commit(&b.repo.0, &[("value.txt", "正确\n")])?;
    workspace::git(&b.repo.0, &["checkout", "--quiet", "main"])?;
    let run = b.verify(&check, json!({"ref":"candidate"}))?;
    assert_eq!(run["result"], "pass");
    assert!(run["detail"]["reason"].as_str().unwrap().contains("原配置"));
    // 登记的附加文件同样视为测试配置。
    let files = [String::from("scripts/check.sh"), String::from("ci/")];
    assert!(configures("scripts/check.sh", &files) && configures("ci/a/b", &files));
    assert!(!configures("scripts/check.sh.bak", &files) && !configures("src/main.rs", &files));
    Ok(())
}

// 基线本来就有失败时，候选跳过自己改坏的用例，候选步骤看上去只剩原有失败。
#[test]
fn skipped_new_failure_is_listed_beside_existing_ones() -> Result<()> {
    // 原有失败多于交给复核的名称上限，且排序都在新增失败之前。
    let script = "for i in 01 02 03 04 05 06 07 08 09 10; do echo \"test old::$i ... FAILED\"; done
if [ \"$SKIP\" != 1 ] && grep -q 坏 value.txt; then echo 'test z::broken ... FAILED'; fi
exit 101
";
    let mut b = Bench::new(&[
        ("t.sh", script),
        ("Makefile", "test:\n\t@sh t.sh\n"),
        ("value.txt", "好\n"),
    ])?;
    let check = b.save("make test", json!({}))?;
    let files = [
        ("Makefile", "test:\n\t@SKIP=1 sh t.sh\n"),
        ("value.txt", "坏\n"),
    ];
    let head = commit(&b.repo.0, &files)?;
    let run = b.verify(&check, json!({}))?;
    assert_eq!(run["result"], "review", "{run}");
    let detail = &run["detail"];
    assert_eq!(detail["new"], json!(["z::broken"]));
    assert_eq!(detail["hidden"], json!(["z::broken"]));
    assert_eq!(detail["existing"].as_array().unwrap().len(), 10);
    let reason = detail["reason"].as_str().unwrap();
    assert!(
        reason.contains("1 项新增失败只在原配置下出现") && reason.contains("交独立复核"),
        "{reason}"
    );
    assert_eq!(run["steps"][1]["failures"].as_array().unwrap().len(), 10);

    let found = evidence(&b.app.db, &b.p, &b.base, &head, now(), HANDOFF)?;
    let sent = &found["runs"][0];
    assert_eq!(sent["result"], "review");
    assert_eq!(sent["new"], json!(["z::broken"]));
    assert_eq!(sent["steps"][2]["failureCount"], 11);
    assert_eq!(sent["steps"][2]["failures"][0], "z::broken");

    // 不跑基线时无法区分新旧，但只在原配置下出现的失败仍要列出并交复核。
    let run = b.verify(&check, json!({"baseline":false}))?;
    assert_eq!(run["result"], "review");
    assert_eq!(run["detail"]["new"], json!([]));
    assert_eq!(run["detail"]["hidden"], json!(["z::broken"]));
    Ok(())
}

#[test]
fn original_configuration_is_always_compared() {
    let plan = Plan {
        run: id(),
        project: id(),
        repo: PathBuf::new(),
        root: PathBuf::new(),
        base: "a".into(),
        head: "b".into(),
        compare: true,
        command: "test".into(),
        timeout: 1,
        output: 1,
        env: vec![],
        files: vec![],
    };
    type Outcome<'a> = (&'static str, i32, &'a [&'a str]);
    let run = |base: Option<Outcome>, head: Outcome, original: Outcome| {
        let step = |role, (status, exit, names): Outcome| Step {
            role,
            commit: String::new(),
            status,
            exit: Some(exit),
            signal: None,
            elapsed: 0,
            output: String::new(),
            bytes: 0,
            digest: String::new(),
            truncated: false,
            failures: names.iter().map(|v| v.to_string()).collect(),
            leftover: 0,
        };
        let steps = base
            .map(|v| step("baseline", v))
            .into_iter()
            .chain([step("candidate", head), step("original", original)])
            .collect::<Vec<_>>();
        let (result, detail) = judge(&plan, &steps, &["Makefile".into()]);
        (
            result,
            ["new", "existing", "hidden"].map(|key| detail[key].clone()),
        )
    };
    let fail = |names| ("fail", 1, names);
    let pass: Outcome = ("pass", 0, &[]);
    for (base, head, original, result, lists) in [
        // 两种配置一致，保留原结论。
        (
            Some(fail(&["a"][..])),
            fail(&["a"][..]),
            fail(&["a"][..]),
            "existing",
            json!([[], ["a"], []]),
        ),
        // 同名的新增失败被候选配置跳过，仍需单列并送交复核。
        (
            Some(fail(&["a"])),
            fail(&["a"]),
            fail(&["a", "a"]),
            "review",
            json!([["a"], ["a"], ["a"]]),
        ),
        // 候选自身已有新增失败，原配置多出的一并单列。
        (
            Some(fail(&["a"])),
            fail(&["a", "a"]),
            fail(&["a", "a", "a"]),
            "new",
            json!([["a", "a"], ["a"], ["a"]]),
        ),
        (
            Some(fail(&["a"])),
            fail(&["a", "c"]),
            fail(&["a", "b", "c"]),
            "new",
            json!([["c", "b"], ["a"], ["b"]]),
        ),
        // 只跳过原有失败，也交复核判断。
        (
            Some(fail(&["a", "b"])),
            fail(&["a"]),
            fail(&["a", "b"]),
            "review",
            json!([[], ["a", "b"], ["b"]]),
        ),
        (
            Some(fail(&["a"])),
            pass,
            fail(&["a", "b"]),
            "review",
            json!([["b"], ["a"], ["a", "b"]]),
        ),
        // 没有逐项名称时按退出码和状态比较。
        (
            Some(fail(&[])),
            fail(&[]),
            ("fail", 2, &[]),
            "review",
            json!([[], [], []]),
        ),
        (
            Some(("timeout", 1, &[])),
            ("timeout", 1, &[]),
            fail(&[]),
            "review",
            json!([[], [], []]),
        ),
        // 原配置通过，候选自身的结论不变。
        (
            Some(fail(&["a"])),
            fail(&["a"]),
            pass,
            "existing",
            json!([[], ["a"], []]),
        ),
        (Some(pass), pass, pass, "pass", json!([[], [], []])),
    ] {
        let found = run(base, head, original);
        assert_eq!((found.0, json!(found.1)), (result, lists));
    }
    // 达到记录上限后可能还有未列出的失败，不能断言全是原有失败。
    let names = (0..NAMES).map(|i| i.to_string()).collect::<Vec<_>>();
    let full = Mark {
        status: "fail",
        exit: Some(1),
        failures: names,
    };
    assert_eq!(classify(&full, Some(&full), false).result, "unknown");
}

#[test]
fn every_run_reaches_the_reviewer() -> Result<()> {
    let mut b = Bench::new(&[("a", "a")])?;
    // 登记数量达到上限，命令很长，失败的一条最后才运行。
    let long = "长".repeat(1200);
    for i in 0..20 {
        let exit = if i == 19 { 3 } else { 0 };
        let check = b.save(&format!(": {long}\necho 第 {i} 条\nexit {exit}"), json!({}))?;
        b.verify(&check, json!({}))?;
    }
    let found = evidence(&b.app.db, &b.p, &b.base, &b.base, now(), HANDOFF)?;
    let runs = found["runs"].as_array().unwrap();
    assert_eq!((&found["total"], runs.len()), (&json!(20), 20));
    assert_eq!(
        (&found["omitted"], &found["omittedResults"]),
        (&json!(0), &json!({}))
    );
    assert!(found["runs"].to_string().len() <= HANDOFF);
    // 失败排在最前并保留最多细节，其余记录仍有结论、退出码和摘要。
    assert_eq!(runs[0]["result"], "existing");
    assert_eq!(runs[0]["steps"][0]["exit"], 3);
    for run in &runs[1..] {
        assert_eq!(run["result"], "pass");
        assert_eq!(run["steps"][0]["exit"], 0);
        assert_eq!(run["steps"][0]["digest"].as_str().unwrap().len(), 64);
    }

    // 压缩后仍放不下时从最后面省略，写明总数和被省略记录的结论。
    let record = |result: &str| {
        json!({"result":result,"reason":"因".repeat(600),"command":"命".repeat(4000),
            "new":["新".repeat(160)],"hidden":[],"configuration":[],
            "steps":[{"role":"candidate","exit":0,"digest":"d","commit":"c","failures":[],"outputTail":"尾".repeat(800)}]})
    };
    let mut list = vec![record("review"), record("new")];
    list.extend((0..30).map(|_| record("pass")));
    let packed = pack(list.clone(), HANDOFF);
    let kept = packed["runs"].as_array().unwrap();
    let omitted = packed["omitted"].as_u64().unwrap() as usize;
    assert!(omitted > 0 && kept.len() + omitted == 32);
    assert_eq!(packed["total"], 32);
    assert_eq!(packed["omittedResults"], json!({"pass":omitted}));
    assert_eq!(
        (&kept[0]["result"], &kept[1]["result"]),
        (&json!("review"), &json!("new"))
    );
    assert!(packed["runs"].to_string().len() <= HANDOFF);
    // 差异占满正文时可能一条也放不下，数量和各项结论仍如实写明，不能看上去像没有验证过。
    let packed = pack(list, 0);
    assert_eq!(
        (&packed["total"], &packed["omitted"]),
        (&json!(32), &json!(32))
    );
    assert_eq!(
        packed["omittedResults"],
        json!({"review":1,"new":1,"pass":30})
    );
    assert_eq!(packed["runs"], json!([]));
    Ok(())
}

#[test]
fn environment_passes_only_registered_names() -> Result<()> {
    // Cargo 为测试进程设置的变量在这里充当未登记和已登记的例子。
    assert!(env::var("CARGO_MANIFEST_DIR").is_ok());
    let mut b = Bench::new(&[("a", "a")])?;
    let check = b.save(
        "env; umask; pwd",
        json!({"env":["CARGO_PKG_VERSION"],"output":16}),
    )?;
    let run = b.verify(&check, json!({}))?;
    let output = b.output(&run, "candidate")?;
    assert!(!output.contains("CARGO_MANIFEST_DIR"), "{output}");
    assert!(output.contains("CARGO_PKG_VERSION=[已隐藏 CARGO_PKG_VERSION]"));
    assert!(!output.contains(&env::var("CARGO_PKG_VERSION")?));
    assert!(output.contains("0022") && output.contains("PATH=/"));
    let dir = output.lines().last().unwrap();
    assert!(dir.ends_with("/candidate") && !dir.contains(' '));
    let check = b.save("true", json!({"env":["E0_ABSENT_VARIABLE"]}))?;
    let run = b.verify(&check, json!({}))?;
    assert_eq!(run["result"], "environment");
    assert_eq!(run["steps"], json!([]));
    assert!(
        run["detail"]["reason"]
            .as_str()
            .unwrap()
            .contains("E0_ABSENT_VARIABLE")
    );
    Ok(())
}

#[test]
fn output_is_capped_and_scrubbed() {
    let hidden = vec![("TOKEN".to_owned(), "值得隐藏的内容-12345".to_owned())];
    let secret = hidden[0].1.as_bytes();
    // 逐字节改变位置，让凭据跨过首段和尾段的截断处，任何一段都不能露出。
    for shift in 0..80 {
        let mut capture = Capture::new(400, &hidden);
        let mut raw = vec![b'a'; 60 + shift];
        for _ in 0..200 {
            raw.extend_from_slice(secret);
            raw.extend_from_slice(b"-gap-");
        }
        for part in raw.chunks(7) {
            capture.push(part);
        }
        let v = capture.take(&hidden);
        assert!(v.truncated && v.text.len() < 600);
        assert!(
            !v.text.contains("隐藏的内容") && !v.text.contains("12345"),
            "{}",
            v.text
        );
        assert_eq!((v.bytes, v.digest), (raw.len(), hash(&raw)));
    }
    let mut capture = Capture::new(64_000, &[]);
    capture.push("\u{1b}[31m红色\u{1b}[0m\r\n进度 1\r进度 2\n".as_bytes());
    let v = capture.take(&[]);
    assert_eq!(v.text, "红色\n进度 1\n进度 2\n");
    assert!(!v.truncated);

    let token = "A1b2C3d4E5f6G7h8I9j0";
    for text in [
        format!("ghp_{token}"),
        format!("Authorization: Bearer {token}.{token}"),
        format!("sk-ant-{token}"),
        format!("https://user:{token}@example.com/x"),
    ] {
        let clean = scrub(&text);
        assert!(
            clean.contains("[已隐藏凭据]") && !clean.contains(token),
            "{clean}"
        );
    }
    let block =
        |kind: &str| format!("前\n-----BEGIN {kind}-----\n{token}\n-----END {kind}-----\n后");
    for kind in [
        "PRIVATE KEY",
        "RSA PRIVATE KEY",
        "OPENSSH PRIVATE KEY",
        "PGP PRIVATE KEY BLOCK",
    ] {
        assert_eq!(scrub(&block(kind)), "前\n[已隐藏凭据]\n后", "{kind}");
    }
    for kind in ["CERTIFICATE", "PUBLIC KEY"] {
        assert_eq!(scrub(&block(kind)), block(kind));
    }
    for text in [
        "cargo test --locked",
        "npm_config_registry_and_more",
        "sk-folding-cube-animation",
        "https://example.com/a@b",
        "bearer of the news 第 1 条",
    ] {
        assert_eq!(scrub(text), text);
    }
}

#[test]
fn repeated_failures_keep_their_count_without_recounting_the_node_summary() {
    let mut capture = Capture::new(400, &[]);
    let raw = "not ok 1 - 重名\nnot ok 2 - 重名\n";
    for b in raw.as_bytes().chunks(3) {
        capture.push(b);
    }
    assert_eq!(capture.take(&[]).failures, ["重名", "重名"]);
    let mut capture = Capture::new(400, &[]);
    let spec = concat!(
        "\u{2716} 重名 (1ms)\n\u{2716} 重名 (2ms)\n\u{2716} failing tests:\n\n",
        "test at a.cjs:2:5\n\u{2716} 重名 (1ms)\n",
        "test at b.cjs:2:9\n\u{2716} 重名 (2ms)\n",
    );
    capture.push(spec.as_bytes());
    assert_eq!(capture.take(&[]).failures, ["a.cjs · 重名", "b.cjs · 重名"]);
    let mut capture = Capture::new(400, &[]);
    capture.push("not ok 1 - 重名\r".repeat(NAMES + 1).as_bytes());
    assert_eq!(capture.take(&[]).failures.len(), NAMES);
}

#[test]
fn failure_names_come_from_tool_output() {
    let mut capture = Capture::new(64_000, &[]);
    capture.push(
        "test a::b ... FAILED
test a::c ... ok
not ok 3 - 子测试
not ok 4 - 待办 # TODO
✖ 用例名称 (12.5ms)
✖ failing tests:
  ✕ jest 用例 (5 ms)
FAILED tests/test_a.py::test_b - AssertionError: 1
FAILED
--- FAIL: TestGo (0.00s)
Test Case '-[Suite case]' failed (0.1 seconds).
test result: FAILED. 1 passed"
            .as_bytes(),
    );
    let mut names = capture.take(&[]).failures;
    names.sort();
    let mut expected = vec![
        "a::b",
        "子测试",
        "用例名称",
        "jest 用例",
        "tests/test_a.py::test_b",
        "TestGo",
        "-[Suite case]",
    ];
    expected.sort();
    assert_eq!(names, expected);
}

#[test]
fn registration_is_versioned_and_validated() -> Result<()> {
    let mut b = Bench::new(&[("a", "a")])?;
    let check = b.save("true", json!({}))?;
    for extra in [
        json!({"timeout":0}),
        json!({"timeout":7201}),
        json!({"output":15}),
        json!({"output":1025}),
        json!({"command":"  "}),
        json!({"command":"curl https://u:p4ss@example.com"}),
        json!({"env":["1A"]}),
        json!({"env":["PATH"]}),
        json!({"env":["A=B"]}),
        json!({"files":["../x"]}),
        json!({"files":["/etc/hosts"]}),
        json!({"id":check["id"],"rev":2}),
        json!({"id":id(),"rev":1}),
    ] {
        assert!(b.save("true", extra.clone()).is_err(), "{extra}");
    }
    let next = b.save("false", json!({"id":check["id"],"rev":1}))?;
    assert_eq!((&next["id"], &next["rev"]), (&check["id"], &json!(2)));
    let other = call(&mut b.app, "global", "project", json!({"name":"另一项目"}))?["id"]
        .as_str()
        .unwrap()
        .to_owned();
    for cmd in ["runCheck", "removeCheck"] {
        let body = json!({"id":check["id"],"rev":2});
        assert!(call(&mut b.app, &other, cmd, body).is_err());
    }
    // 登记和运行都会在本机执行命令，没有主进程的来源凭证时不受理，也不留下记录。
    for (cmd, body) in [
        (
            "saveCheck",
            json!({"name":"测试","command":"true","timeout":60,"output":64,"env":[],"files":[]}),
        ),
        ("removeCheck", json!({"id":check["id"],"rev":2})),
        ("runCheck", json!({"id":check["id"]})),
    ] {
        for owner in [V::Null, json!("其他窗口")] {
            let request = json!({"project":b.p,"cmd":cmd,"body":body,"request":id(),"owner":owner});
            let error = b.app.call(&request).unwrap_err().to_string();
            assert_eq!(error, crate::confirmation::SOURCE);
        }
    }
    assert!(b.app.checks.is_empty());
    let view = b.call("checks", json!({}))?;
    assert_eq!(view["checks"][0]["rev"], 2);
    assert_eq!(view["runs"], json!([]));
    // 同一请求重放不会再次运行。
    let request = json!({"project":b.p,"cmd":"runCheck","body":{"id":check["id"]},"request":id(),"owner":b.app.owner});
    let first = b.app.call(&request)?;
    assert_eq!(b.app.call(&request)?, first);
    assert_eq!(b.app.checks.len(), 1);
    let run = b.wait(&first)?;
    assert_eq!(run["rev"], 2);
    b.call("removeCheck", json!({"id":check["id"],"rev":2}))?;
    let view = b.call("checks", json!({}))?;
    assert_eq!(view["checks"], json!([]));
    assert_eq!(view["runs"][0]["command"], "false");
    assert!(b.call("runCheck", json!({"id":check["id"]})).is_err());
    // 解绑后登记与历史仍在，重新绑定前不能运行。
    let check = b.save("true", json!({}))?;
    b.call("unbindRepository", json!({}))?;
    let view = b.call("checks", json!({}))?;
    assert_eq!(
        (&view["bound"], view["runs"].as_array().unwrap().len()),
        (&json!(false), 1)
    );
    let error = b.call("runCheck", json!({"id":check["id"]})).unwrap_err();
    assert_eq!(error.to_string(), "请先绑定项目仓库");
    Ok(())
}

// Git 没有给出回答时如实上报，不说成「没有提交」，也不当作基线没有这个文件而删掉它。
#[test]
fn unanswered_git_is_not_a_repository_fault() -> Result<()> {
    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            workspace::GIT_UNSURE.set("");
        }
    }
    let _reset = Reset;
    let mut b = Bench::new(&[("Makefile", "test:\n\t@true\n")])?;
    let check = b.save("true", json!({}))?;
    for body in [
        json!({"id":check["id"]}),
        json!({"id":check["id"],"ref":"main"}),
    ] {
        workspace::GIT_UNSURE.set("--end-of-options");
        let error = b.call("runCheck", body.clone()).unwrap_err();
        workspace::GIT_UNSURE.set("");
        assert!(error.is::<workspace::Uncertain>(), "{error}");
        let run = b.call("runCheck", body)?;
        assert_eq!(b.wait(&run)?["result"], "pass");
    }
    let kept = b.repo.0.join("Makefile");
    let files = [String::from("Makefile")];
    workspace::GIT_UNSURE.set("cat-file");
    let error = restore(&b.repo.0, &b.base, &files).unwrap_err();
    workspace::GIT_UNSURE.set("");
    assert!(error.is::<workspace::Uncertain>() && kept.exists());
    // Git 明确回答没有时才删除候选新增的配置。
    let extra = b.repo.0.join("jest.config.js");
    fs::write(&extra, "")?;
    restore(&b.repo.0, &b.base, &["jest.config.js".into()])?;
    assert!(!extra.exists() && kept.exists());
    Ok(())
}

// 测试框架不显示已通过用例的 eprintln 输出。直接写标准错误，让普通测试日志也能看出是否真正实测。
fn note(text: &str) {
    // 一次写完整行，避免与其他用例的结果行交错。
    let _ = std::io::stderr().write_all(format!("{text}\n").as_bytes());
}

// 登记的命令与执行器使用同一份保护。真实写入只落在普通目录，系统目录只查询能否写入。
#[cfg(feature = "native-acceptance")]
#[test]
fn registered_command_runs_under_system_protection() -> Result<()> {
    crate::guard::native::outside();
    let mut b = Bench::new(&[("a", "a")])?;
    let system = crate::guard::native::exposed();
    assert!(!system.is_empty(), "本机没有当前用户可写的系统目录");
    let list = system
        .iter()
        .map(|dir| format!("'{dir}' '/System/Volumes/Data{dir}'"))
        .collect::<Vec<_>>()
        .join(" ");
    // 对照：测试进程不受限，同样的查询全部可写。
    let script = format!(
        "for dir in {list}; do if /bin/test -w \"$dir\"; then echo \"可写 $dir\"; fi; done; echo 查完"
    );
    let control = Command::new("/bin/bash").args(["-c", &script]).output()?;
    let control = String::from_utf8(control.stdout)?;
    assert_eq!(
        control.matches("可写 ").count(),
        system.len() * 2,
        "{control}"
    );
    let check = b.save(&script, json!({}))?;
    let run = b.verify(&check, json!({}))?;
    assert_eq!(run["result"], "pass", "{run}");
    assert_eq!(b.output(&run, "candidate")?, "查完\n");
    // 提权程序启动不了，没有密码询问，退出码照实记录。
    let check = b.save("/usr/bin/sudo -n /usr/bin/true", json!({}))?;
    let run = b.verify(&check, json!({}))?;
    assert_eq!(run["steps"][0]["exit"], 126, "{run}");
    // 另建会话、清空环境、父进程先退出并离开检出目录的后代只能凭系统保护的标记找到。
    let marks = Temp::new()?;
    let beat = marks.0.join("beat");
    let check = b.save(
        &format!(
            "/usr/bin/env -i /usr/bin/perl -e 'use POSIX; fork and exit; setsid(); chdir(q(/)); while (1) {{ open(F, q(>>), q({0})); print F q(.); close F; select(undef, undef, undef, 0.02) }}'\nwhile [ ! -s '{0}' ]; do sleep 0.05; done",
            beat.display()
        ),
        json!({}),
    )?;
    assert_eq!(b.verify(&check, json!({}))?["result"], "pass");
    let size = beat.metadata()?.len();
    thread::sleep(Duration::from_millis(300));
    assert!(
        size > 0 && beat.metadata()?.len() == size,
        "结束后仍有新动作"
    );
    Ok(())
}

// 验收 4：命令在仓库外、未登记、也不属于临时或缓存位置的普通用户目录中新建、读写、改名和清理。
#[test]
fn command_uses_unregistered_user_directory() -> Result<()> {
    struct Clean(PathBuf);
    impl Drop for Clean {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    // 优先用户主目录。测试进程自己都写不进去时，那是外部环境的限制，改用源码所在的普通目录。
    // 测试进程能写而命令写不进去，就是产品误拦，仍然判失败。临时和缓存位置不能充当普通目录。
    let home = env::home_dir().ok_or("缺少用户目录")?.canonicalize()?;
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).canonicalize()?;
    let name = format!("e0-check-test-{}", id());
    let writable = |dir: &Path| {
        let path = dir.join(&name);
        fs::create_dir(&path).and_then(|_| fs::remove_dir(&path))
    };
    let place = match writable(&home) {
        Ok(()) => home,
        Err(e) => {
            note(&format!(
                "测试进程不能写入用户主目录（{e}），改用源码目录，主目录未实测"
            ));
            let special = [
                env::temp_dir().canonicalize()?,
                "/private/tmp".into(),
                "/private/var".into(),
                home.join("Library/Caches"),
                home.join(".cache"),
            ];
            assert!(!special.iter().any(|dir| source.starts_with(dir)));
            writable(&source)?;
            source
        }
    };
    let real = env::home_dir().is_some_and(|home| home.canonicalize().is_ok_and(|v| v == place));
    let outside = Clean(place.join(&name));
    let target = outside.0.display();
    let mut b = Bench::new(&[("a", "仓库内容")])?;
    let before = b.state()?;
    let check = b.save(
        &format!(
            "mkdir '{target}'\ncp a '{target}/一'\necho 追加 >> '{target}/一'\nmv '{target}/一' '{target}/二'\ncat '{target}/二'\nrm '{target}/二'\necho 保留 > '{target}/结果'"
        ),
        json!({}),
    )?;
    let run = b.verify(&check, json!({}))?;
    let output = b.output(&run, "candidate")?;
    assert_eq!(run["result"], "pass", "{output}");
    assert_eq!(output, "仓库内容追加\n");
    assert_eq!(fs::read_to_string(outside.0.join("结果"))?, "保留\n");
    assert_eq!(fs::read_dir(&outside.0)?.count(), 1);
    // 另一次运行能清理前一次留在仓库外的输出。
    let check = b.save(&format!("rm -r '{target}'"), json!({}))?;
    assert_eq!(b.verify(&check, json!({}))?["result"], "pass");
    assert!(!outside.0.exists());
    assert_eq!(b.state()?, before);
    let protected = protected(&guard(&id(), &[&b.root.0])?);
    note(&format!(
        "普通目录读写、改名和清理完成：位置{}，{}",
        if real {
            "用户主目录"
        } else {
            "源码目录"
        },
        if protected {
            "在系统保护内"
        } else {
            "没有套上系统保护"
        }
    ));
    Ok(())
}

#[test]
fn upgrade_from_previous_version_keeps_data() -> Result<()> {
    for version in 2..=6 {
        let root = Temp::new()?;
        let mut app = App::open(root.0.clone())?;
        let p = call(&mut app, "global", "project", json!({"name":"旧项目"}))?["id"]
            .as_str()
            .unwrap()
            .to_owned();
        storage::fixture(&app.db, version)?;
        drop(app);
        let mut app = App::open(root.0.clone())?;
        assert_eq!(
            call(&mut app, &p, "checks", json!({}))?["checks"],
            json!([])
        );
        let current: i64 = app.db.query_row("pragma user_version", [], |r| r.get(0))?;
        assert_eq!(current, 7, "由格式 {version} 升级");
    }
    Ok(())
}

// 验收 4：在 e0 仓库当前内容的两份独立检出中，分别由项目验证和直接运行执行全部 Rust 测试，再比较结果。
// 两侧命令相同，只排除本用例自身，否则提交后会无限嵌套。
// 它要编译两次并各跑一整套测试，与其他用例同时运行会抢占处理器，让两侧和计时用例都不稳定。
// 因此只在启用 self-check 时编译，由 tests/own_repository.rs 在单元测试结束后启用并运行。
// `cargo test` 默认会执行到那个入口，没有真正运行本用例时入口判失败。
#[cfg(feature = "self-check")]
#[test]
fn own_repository_matches_terminal() -> Result<()> {
    let origin = Path::new(env!("CARGO_MANIFEST_DIR")).canonicalize()?;
    // 独立检出不含忽略文件，讨论用例需要的 Node 依赖由命令自己接入，两侧相同。
    let shared = format!(
        "ln -s '{}' node_modules\ncargo test --locked -- --skip own_repository_matches_terminal",
        origin.join("node_modules").display()
    );
    let root = Temp::new()?;
    // 未提交的改动也要验证，否则对照的只是上一个提交。先在另一份检出中提交，不写入原仓库。
    let base = workspace::git(&origin, &["rev-parse", "HEAD"])?;
    let repo = root.0.join("source");
    checkout(&origin, &base, &repo)?;
    let admin = format!("--git-dir={}", repo.join(".git").display());
    let files = format!("--work-tree={}", origin.display());
    workspace::git(&repo, &[&admin, &files, "add", "--all"])?;
    if !workspace::git(&repo, &["diff", "--cached", "--name-only"])?.is_empty() {
        workspace::git(&repo, &["commit", "--quiet", "-m", "未提交的改动"])?;
    }
    let head = workspace::git(&repo, &["rev-parse", "HEAD"])?;
    let content = workspace::git(&repo, &["rev-parse", "HEAD^{tree}"])?;
    let protected = protected(&guard(&id(), &[&root.0])?);
    let plan = Plan {
        run: id(),
        project: "self".into(),
        repo: repo.clone(),
        root: root.0.clone(),
        base: head.clone(),
        head: head.clone(),
        compare: false,
        command: shared.clone(),
        timeout: 1800,
        output: 1024 * 1024,
        env: vec![],
        files: vec![],
    };
    let (events, receiver) = mpsc::channel();
    let finish = work(&plan, &AtomicU8::new(0), &events);
    let step = receiver
        .try_iter()
        .find_map(|e| match e {
            Event::Step(step) => Some(step),
            Event::Process(_) => None,
        })
        .ok_or_else(|| format!("没有运行：{finish:?}"))?;
    // 直接运行使用同一提交的另一份检出，环境与本测试进程一致。
    let tree = root.0.join("terminal");
    checkout(&repo, &head, &tree)?;
    let out = Command::new("/bin/bash")
        .args(["-c", &shared])
        .env_remove("CARGO_MANIFEST_DIR")
        .env_remove("CARGO_TARGET_DIR")
        .current_dir(&tree)
        .output()?;
    let mut direct = Capture::new(1024 * 1024, &[]).in_tree(&tree);
    direct.push(&out.stdout);
    direct.push(&out.stderr);
    let direct = direct.take(&[]);
    // 部分用例会派生子测试进程，集成测试也有自己的汇总。实际运行数量最多的一条才是整套单元测试的结果。
    let summary = |text: &str| {
        let ran = |line: &str| {
            let count = |part: &str| {
                let (number, kind) = part.trim().rsplit_once(' ')?;
                let number = number.rsplit(' ').next()?.parse::<usize>().ok()?;
                matches!(kind, "passed" | "failed").then_some(number)
            };
            line.split(';').filter_map(count).sum::<usize>()
        };
        text.lines()
            .filter(|line| line.starts_with("test result:"))
            .max_by_key(|line| ran(line))
            .and_then(|line| line.split_once("; finished"))
            .map(|v| v.0.to_owned())
    };
    eprintln!(
        "对照内容：基于提交 {base}，文件树 {content}，{}\n\
         对照验证：{:?} {:?} {:?}\n对照直接：{:?} {:?} {:?}",
        if protected {
            "验证一侧在系统保护内"
        } else {
            "没有套上系统保护"
        },
        step.exit,
        summary(&step.output),
        step.failures,
        out.status.code(),
        summary(&direct.text),
        direct.failures
    );
    // 两侧不一致时写明是哪一侧、哪个用例以及它自己的输出。没有用例名称可查时给出结尾部分。
    let same = step.exit == out.status.code()
        && summary(&step.output) == summary(&direct.text)
        && step.failures == direct.failures;
    let sides = [
        ("验证", &step.output, &step.failures, &direct.failures),
        ("直接", &direct.text, &direct.failures, &step.failures),
    ];
    for (side, text, own, other) in sides.into_iter().filter(|_| !same) {
        for name in own.iter().filter(|name| !other.contains(name)) {
            let mark = format!("---- {name} stdout ----");
            let detail = text.split_once(&mark).map_or("输出中没有详情", |v| {
                v.1.split("\n---- ").next().unwrap_or_default()
            });
            eprintln!("只在{side}一侧失败：{name}{detail:.4000}");
        }
        if own == other {
            let from = text.ceil_char_boundary(text.len().saturating_sub(4000));
            eprintln!("{side}一侧的输出结尾：\n{}", &text[from..]);
        }
    }
    assert!(summary(&step.output).is_some());
    assert_eq!(step.exit, out.status.code());
    assert_eq!(summary(&step.output), summary(&direct.text));
    assert_eq!(step.failures, direct.failures);
    Ok(())
}

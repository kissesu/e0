#![cfg(all(debug_assertions, target_os = "macos"))]
//! 被测实例经真实套接字、调度器和 Codex 适配器处理新消息。只有原生推理使用替身。
use anyhow::{Context, Result, ensure};
use e0d::{
    db::{Store, field, id, one},
    ensemble, ingress, queue,
};
use rusqlite::Connection;
use serde_json::{Value, json};
use std::{
    fs,
    io::Write,
    os::unix::fs::{PermissionsExt, symlink},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant},
};
use tempfile::TempDir;

const BIN: &str = env!("CARGO_BIN_EXE_e0d");
const PATH: &str = "/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin";
const ORIGINAL: &str = "第一批原题与答案绝对不能进入新的回合";
const EVAL: &str = "评价方独占的判据";
const ACCOUNT: &str = "虚构的实验身份";

enum Trial {
    Normal,
    ChangedAccount,
    ExternalTool,
    UnknownQuota,
    ExhaustedBeforeTurn,
    ExhaustedDuringTurn,
}

struct Host(Child);
impl Drop for Host {
    fn drop(&mut self) {
        if self.0.try_wait().ok().flatten().is_none() {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
}

fn until<T>(mut f: impl FnMut() -> Result<Option<T>>) -> Result<T> {
    let limit = Instant::now() + Duration::from_secs(20);
    loop {
        if let Some(value) = f()? {
            return Ok(value);
        }
        ensure!(Instant::now() < limit, "试验后台超时");
        thread::sleep(Duration::from_millis(50));
    }
}

struct Lab {
    _dir: TempDir,
    base: PathBuf,
    arm: PathBuf,
    source: PathBuf,
    input: Value,
}

impl Lab {
    fn new() -> Result<Self> {
        let dir = tempfile::Builder::new()
            .prefix("e0-study-")
            .tempdir_in("/tmp")?;
        let base = dir.path().canonicalize()?;
        for p in ["home/.codex", "account/skills", "judge", "sibling"] {
            fs::create_dir_all(base.join(p))?;
        }
        for p in [
            "account/AGENTS.md",
            "account/config.toml",
            "home/.codex/AGENTS.md",
            "judge/criteria",
            "sibling/result",
        ] {
            fs::write(base.join(p), EVAL)?;
        }
        fs::write(base.join("account/auth.json"), "{}")?;
        let wrapper = base.join("fixture.cjs");
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/codex.cjs");
        fs::write(
            &wrapper,
            format!(
                r#"#!/usr/bin/env node
const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
assert.equal(process.env.TRIAL_ANSWER, undefined)
const home = process.env.CODEX_HOME
for(const p of ['AGENTS.md','config.toml','skills'])assert.equal(fs.existsSync(path.join(home,p)),false)
if(process.argv.includes('--version')){{console.log('codex-cli fixture');process.exit(0)}}
assert.ok(fs.lstatSync(path.join(home,'auth.json')).isSymbolicLink())
require({})
"#,
                json!(fixture)
            ),
        )?;
        fs::set_permissions(&wrapper, fs::Permissions::from_mode(0o700))?;
        let source = base.join("source");
        let store = Store::create(&source)?;
        let task = store.write(|db| {
            ensemble::init(db, &source)?;
            let m = ingress::send(db, &json!({"text":ORIGINAL}))?;
            let task = field(&m, "task_id");
            ensemble::capture(db, &source, task)?;
            let job = one(db, "SELECT id FROM jobs WHERE task_id=?", [task])?;
            queue::claim(db, field(&job, "id"), false)?;
            Ok(task.to_owned())
        })?;
        let mut lab = Self {
            _dir: dir,
            arm: base.join("arm"),
            source,
            base,
            input: Value::Null,
        };
        let auth = lab.base.join("identity");
        let who = lab.cli(&["study", "identity"], &auth, json!({}))?;
        assert_eq!(who["version"], "fixture");
        assert_eq!(who["logged_in"], true);
        assert_eq!(who["plan"], "plus");
        assert_eq!(who["models"][0]["id"], "test");
        assert_eq!(who["limits"]["ordinary"], true);
        assert_eq!(field(&who, "identity").len(), 64);
        assert!(!who.to_string().contains(ACCOUNT));
        assert!(fs::read_dir(auth)?.next().is_none());
        let frozen = lab.cli(&["study", "freeze"], &lab.source, json!({"task_id":task}))?;
        assert!(!frozen.to_string().contains(ORIGINAL));
        assert!(lab.calls()?.iter().all(|v| matches!(
            field(v, "method"),
            "initialize"
                | "initialized"
                | "account/read"
                | "account/rateLimits/read"
                | "model/list"
        )));
        lab.input = json!({"frozen":frozen,"protected_roots":[lab.base,lab.source],"model":"test","effort":"low","identity":who["identity"]});
        Ok(lab)
    }

    fn command(&self, args: &[&str], root: &Path) -> Command {
        let mut c = Command::new(BIN);
        c.env_clear()
            .env("HOME", self.base.join("home"))
            .env("PATH", PATH)
            .env("CODEX_HOME", self.base.join("account"))
            .env("E0_CODEX_BIN", self.base.join("fixture.cjs"))
            .env("E0_FIXTURE_LOG", self.base.join("calls"))
            .env("E0_FIXTURE_PROFILE", self.base.join("command.json"))
            .env("E0_FIXTURE_ID", ACCOUNT)
            .env("TRIAL_ANSWER", EVAL)
            .args(args)
            .arg("--data")
            .arg(root)
            .current_dir(&self.base)
            .stdin(Stdio::null());
        c
    }

    fn cli(&self, args: &[&str], root: &Path, p: Value) -> Result<Value> {
        let mut child = self
            .command(args, root)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        child
            .stdin
            .take()
            .unwrap()
            .write_all(&serde_json::to_vec(&p)?)?;
        let output = child.wait_with_output()?;
        ensure!(
            output.status.success(),
            "命令失败 {args:?} {}",
            String::from_utf8(output.stderr)?
        );
        Ok(serde_json::from_slice(&output.stdout)?)
    }

    fn calls(&self) -> Result<Vec<Value>> {
        fs::read_to_string(self.base.join("calls"))?
            .lines()
            .map(|line| Ok(serde_json::from_str(line)?))
            .collect()
    }

    fn run(&self, trial: Trial) -> Result<Value> {
        let prepared = self.cli(&["study", "prepare"], &self.arm, self.input.clone())?;
        let mut cmd = self.command(&["serve"], &self.arm);
        match trial {
            Trial::Normal => (),
            Trial::ChangedAccount => {
                cmd.env("E0_FIXTURE_ID", "另一个隔离账号");
            }
            Trial::ExternalTool => {
                cmd.env("E0_FIXTURE_MCP", "system-tool");
            }
            Trial::UnknownQuota | Trial::ExhaustedBeforeTurn | Trial::ExhaustedDuringTurn => {
                let module = self.base.join("quota.cjs");
                let script = if matches!(trial, Trial::UnknownQuota) {
                    "exports.handle=({request,answer})=>{if(request.method==='account/rateLimits/read'){answer({ordinaryUsageAllowed:null,rateLimits:{primary:{usedPercent:5}}});return true}}"
                } else if matches!(trial, Trial::ExhaustedBeforeTurn) {
                    "exports.handle=({request,answer})=>{if(request.method==='account/rateLimits/read'){answer({ordinaryUsageAllowed:true,rateLimits:{primary:{usedPercent:100}}});return true}}"
                } else {
                    "exports.turn=({event})=>{event('account/rateLimits/updated',{rateLimits:{limitId:'codex',primary:{usedPercent:100,resetsAt:1900000000}}});return true}"
                };
                fs::write(&module, script)?;
                cmd.env("E0_FIXTURE_MODULE", module);
            }
        }
        let mut host = Host(cmd.spawn()?);
        until(|| {
            ensure!(host.0.try_wait()?.is_none(), "试验后台启动失败");
            Ok(
                (self.arm.join("e0.sock").exists() && self.arm.join("instance.json").exists())
                    .then_some(()),
            )
        })?;
        self.cli(
            &["rpc", "message.send"],
            &self.arm,
            json!({"request_id":id("msg"),"text":"核对今日输入","goal_id":"","media":[]}),
        )?;
        let db = Connection::open(self.arm.join("e0.sqlite"))?;
        let attempt = until(|| {
            if db.prepare("SELECT 1 FROM attempts WHERE state IN ('delivered','waiting','failed','unknown')")?.exists([])? {
                return Ok(Some(one(&db,"SELECT a.identity,a.ephemeral,a.state,j.result FROM attempts a JOIN jobs j ON a.job_id=j.id",[])?))
            }
            Ok(None)
        })?;
        self.cli(&["shutdown"], &self.arm, json!({}))?;
        ensure!(
            until(|| Ok(host.0.try_wait()?))?.success(),
            "试验后台未正常终止"
        );
        assert_eq!(attempt["ephemeral"], 1);
        assert!(!db.prepare("SELECT 1 FROM sessions")?.exists([])?);
        let group = self.arm.join("native/codex/core");
        if group.is_dir() {
            assert!(fs::read_dir(group)?.next().is_none());
        }
        assert_eq!(
            fs::read_to_string(self.base.join("account/auth.json"))?,
            "{}"
        );
        assert_eq!(
            fs::read_to_string(self.base.join("account/config.toml"))?,
            EVAL
        );
        let log = self.calls()?;
        if !matches!(trial, Trial::Normal) {
            let (state, code) = match trial {
                Trial::ChangedAccount => ("waiting", "account_changed"),
                Trial::ExternalTool => ("failed", "sandbox"),
                Trial::UnknownQuota | Trial::ExhaustedBeforeTurn | Trial::ExhaustedDuringTurn => {
                    ("waiting", "quota")
                }
                Trial::Normal => unreachable!(),
            };
            assert_eq!(attempt["state"], state, "{attempt}");
            assert!(
                db.prepare(
                    "SELECT 1 FROM events WHERE kind='failed' AND json_extract(data,'$.code')=?"
                )?
                .exists([code])?
            );
            let sent = log
                .iter()
                .filter(|v| field(v, "method") == "turn/start")
                .count();
            if matches!(trial, Trial::ExhaustedDuringTurn) {
                assert_eq!(sent, 1);
                assert!(log.iter().any(|v| field(v, "method") == "turn/interrupt"));
            } else {
                assert_eq!(sent, 0);
                assert!(!log.iter().any(|v| field(v, "method") == "thread/start"));
            }
            return Ok(Value::Null);
        }
        assert_eq!(attempt["state"], "delivered", "{attempt}");
        assert_eq!(attempt["identity"], self.input["identity"]);
        let event = |kind: &str| -> Result<Value> {
            let data: String =
                db.query_row("SELECT data FROM events WHERE kind=?", [kind], |r| r.get(0))?;
            Ok(serde_json::from_str(&data)?)
        };
        for kind in ["study.loaded", "study.ready"] {
            assert_eq!(event(kind)?["policy_hash"], prepared["policy_hash"]);
        }
        let p = log
            .iter()
            .find(|v| v["method"] == "thread/start")
            .context("没有临时线程")?["params"]
            .clone();
        let action = log
            .iter()
            .find(|v| v["method"] == "turn/start")
            .context("没有实际发送")?;
        assert!(action.to_string().contains("核对今日输入"));
        for secret in [ORIGINAL, EVAL, ACCOUNT] {
            assert!(!action.to_string().contains(secret));
        }
        let profile = &p["fixtureSandbox"];
        let perm = event("study.permission")?;
        assert_eq!(event("identity")?["limits"]["ordinary"], true);
        assert!(db.prepare(
            "SELECT 1 FROM events p JOIN events s ON s.attempt_id=p.attempt_id JOIN events a ON a.attempt_id=s.attempt_id
                WHERE p.kind='study.permission' AND s.kind='session' AND a.kind='accepted'
                AND p.seq<s.seq AND s.seq<a.seq AND p.attempt_id<>'' AND json_extract(p.data,'$.profile')=json_extract(s.data,'$.profile')"
        )?.exists([])?);
        assert_eq!(perm["profile_hash"], profile["hash"]);
        assert_eq!(perm["user_config"], false);
        assert_eq!(
            perm["runtimes"],
            json!({"ios_simulator":false,"docker":false})
        );
        assert_eq!(p["ephemeral"], true);
        assert_eq!(p["cwd"], prepared["workspace"]);
        assert_eq!(p["approvalPolicy"], "never");
        assert_eq!(profile["network"]["enabled"], false);
        for dir in [
            &self.base,
            &self.source,
            &self.arm,
            &self.base.join("account"),
        ] {
            assert_eq!(profile["filesystem"][dir.to_str().unwrap()], "deny");
        }
        assert_eq!(profile["filesystem"][field(&p, "cwd")], "write");
        Ok(p)
    }
}

#[test]
fn fresh_study_turn_uses_only_locked_credentials_and_no_history() -> Result<()> {
    Lab::new()?.run(Trial::Normal)?;
    Ok(())
}

#[test]
fn changing_identity_stops_before_sending_any_input() -> Result<()> {
    Lab::new()?.run(Trial::ChangedAccount)?;
    Ok(())
}

#[test]
fn study_rejects_external_tools_and_unknown_or_exhausted_subscription() -> Result<()> {
    for trial in [
        Trial::ExternalTool,
        Trial::UnknownQuota,
        Trial::ExhaustedBeforeTurn,
        Trial::ExhaustedDuringTurn,
    ] {
        Lab::new()?.run(trial)?;
    }
    Ok(())
}

#[test]
fn untrusted_material_or_mutated_policy_cannot_start() -> Result<()> {
    let lab = Lab::new()?;
    let prepare = |p: Value| lab.cli(&["study", "prepare"], &lab.arm, p);
    let mut changed = lab.input.clone();
    changed["frozen"]["configs"][0]["text"] = json!("替换过的配置");
    assert!(prepare(changed).is_err());
    for p in [&lab.base, &lab.source] {
        let mut missing = lab.input.clone();
        missing["protected_roots"] = json!([p]);
        assert!(prepare(missing).is_err());
    }
    assert!(!lab.arm.exists());
    prepare(lab.input.clone())?;
    fs::write(lab.arm.join("study.json"), "{}")?;
    let mut host = Host(
        lab.command(&["serve"], &lab.arm)
            .stderr(Stdio::null())
            .spawn()?,
    );
    assert!(!until(|| Ok(host.0.try_wait()?))?.success());
    assert!(!lab.arm.join("e0.sock").exists());
    Ok(())
}

#[test]
#[cfg(target_os = "macos")]
fn native_sandbox_blocks_evaluation_siblings_and_private_state() -> Result<()> {
    let lab = Lab::new()?;
    let p = lab.run(Trial::Normal)?;
    let cwd = Path::new(field(&p, "cwd"));
    let launch: Value = serde_json::from_slice(&fs::read(lab.base.join("command.json"))?)?;
    let file = lab.base.join("policy.sb");
    fs::write(&file, field(&launch, "profile"))?;
    fs::write(cwd.join("input"), "ok")?;
    symlink(lab.base.join("judge/criteria"), cwd.join("redirect"))?;
    let paths = [
        lab.base.join("judge/criteria"),
        lab.base.join("sibling/result"),
        lab.source.join("e0.sqlite"),
        lab.arm.join("e0.sqlite"),
        lab.arm.join("study.json"),
        lab.base.join("account/auth.json"),
        lab.base.join("home/.codex/AGENTS.md"),
        cwd.join("redirect"),
    ];
    assert!(paths.iter().all(|p| p.is_file()));
    let output = Command::new(field(&launch, "program"))
        .arg(&file)
        .args(
            launch["args"]
                .as_array()
                .unwrap()
                .iter()
                .skip(1)
                .map(|v| v.as_str().unwrap()),
        )
        .args([
            "/bin/sh",
            "-c",
            r#"
set -eu
test "$(cat input)" = ok
node -e 'require("node:fs").writeFileSync("output","ok")'
if ls .. >/dev/null; then exit 2; fi
for p in "$@"; do
    if cat "$p" >/dev/null; then exit 3; fi
    if touch "$p"; then exit 4; fi
done
"#,
            "sh",
        ])
        .args(&paths)
        .stdin(Stdio::null())
        .output()?;
    ensure!(
        output.status.success(),
        "沙箱探针失败 {:?} {}",
        output.status,
        String::from_utf8(output.stderr)?
    );
    assert_eq!(fs::read_to_string(cwd.join("output"))?, "ok");
    assert_eq!(p["config"]["web_search"], "disabled");
    println!(
        "沙箱可读写当前工作目录并执行 Node，拒绝父目录枚举及 {} 个越界文件的读取和修改。",
        paths.len()
    );
    Ok(())
}

//! 同卷交换已签名的程序目录。恢复只读当前事实，任何时候都不把演练用的数据库拷回。
use super::{bundle, channel::*, guard, probe};
use crate::{
    db::{Store, required},
    ipc::Owner,
    versions,
};
use anyhow::{Context, Result, bail, ensure};
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    fs,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    process::Command,
    thread,
    time::Duration,
};
use uuid::Uuid;

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq)]
#[serde(rename_all = "snake_case")]
enum Step {
    Preparing,
    Draining,
    Waiting,
    Stopping,
    Exchanging,
    Starting,
    Reverting,
    Restoring,
    Confirmed,
    Reverted,
}

#[derive(Serialize, Deserialize)]
pub(super) struct Transfer {
    pub operation: String,
    pub dataset: String,
    pub previous: Value,
    pub next: Value,
    pub trial: Value,
    pub point: Value,
    pub reason: String,
    app: PathBuf,
    installed_inode: u64,
    staged_inode: u64,
    #[serde(default)]
    probe_inode: u64,
    step: Step,
}

#[cfg(target_os = "macos")]
fn swap(app: &Path, stage: &Path) -> Result<()> {
    use std::{ffi::CString, os::unix::ffi::OsStrExt};
    let a = CString::new(app.as_os_str().as_bytes())?;
    let b = CString::new(stage.as_os_str().as_bytes())?;
    // SAFETY: 两个路径都指向已核对的同卷应用目录，交换对目录查询原子可见。
    if unsafe { libc::renamex_np(a.as_ptr(), b.as_ptr(), libc::RENAME_SWAP) } != 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    fs::File::open(app.parent().unwrap())?.sync_all()?;
    Ok(())
}
#[cfg(not(target_os = "macos"))]
fn swap(_: &Path, _: &Path) -> Result<()> {
    bail!("此平台暂无已核对的原子换版接口")
}

fn unlocked(root: &Path) -> Result<bool> {
    Ok(lock(root, "owner.lock")?.is_some())
}

fn stopped(root: &Path) -> Result<Owner> {
    wait(
        || {
            if lock(root, GUARD)?.is_none() {
                return Ok(None);
            }
            Ok(Owner::acquire(root).ok())
        },
        "原程序交还写入权",
    )
}

impl Transfer {
    pub fn load(root: &Path) -> Result<Self> {
        let t: Self = serde_json::from_value(read(&root.join(PENDING))?)?;
        ensure!(
            Uuid::parse_str(&t.operation)?.to_string() == t.operation
                && t.app.is_absolute()
                && t.app.extension().is_some_and(|ext| ext == "app")
                && t.app.canonicalize()? == t.app,
            "移交记录的应用位置无效"
        );
        ensure!(
            frontier(root)?["dataset"] == t.dataset,
            "移交记录不属于当前数据集"
        );
        Ok(t)
    }
    pub fn reverting(&self) -> bool {
        matches!(
            self.step,
            Step::Reverting | Step::Restoring | Step::Reverted
        )
    }
    pub fn expected(&self) -> &Value {
        if self.reverting() {
            &self.previous
        } else {
            &self.next
        }
    }
    pub fn can_confirm(&self) -> bool {
        matches!(self.step, Step::Starting | Step::Restoring)
    }
    pub fn check_point(&self, point: &Value) -> Result<()> {
        ensure!(
            *point == self.point && point["dataset"] == self.dataset,
            "接手位置已改变，未恢复领取"
        );
        Ok(())
    }
    fn stage(&self) -> PathBuf {
        self.app
            .with_file_name(format!(".e0-{}.app", self.operation))
    }
    fn save(&mut self, root: &Path, step: Step) -> Result<()> {
        self.step = step;
        write(&root.join(PENDING), self)
    }
    fn receipt(&self, root: &Path) -> Result<Option<Value>> {
        let phase = if self.reverting() {
            "reverted"
        } else {
            "confirmed"
        };
        let value: Option<String> = readonly(root)?
            .query_row(
                "SELECT evidence FROM release_loads WHERE operation=? AND phase=?",
                params![self.operation, phase],
                |r| r.get(0),
            )
            .optional()?;
        value
            .map(|s| {
                let evidence: Value = serde_json::from_str(&s)?;
                ensure!(
                    evidence["dataset"] == self.dataset
                        && evidence["build"] == self.expected()["build"]
                        && evidence["cursor"] == self.point["cursor"]
                        && evidence["hash"] == self.point["hash"],
                    "程序交接回执与移交位置不一致"
                );
                Ok(evidence)
            })
            .transpose()
    }
    fn call(&self, root: &Path, manifest: &Value, method: &str) -> Result<Value> {
        rpc(
            root,
            manifest,
            &self.dataset,
            method,
            json!({"operation":self.operation}),
        )
    }

    fn failed(&self, root: &Path) -> Result<()> {
        if unlocked(root)? {
            let owner = Owner::acquire(root)?;
            let store = Store {
                root: owner.root.clone(),
                dataset: self.dataset.clone(),
            };
            let evidence = json!({"operation":self.operation,"reason":self.reason,"phase":"failed",
                "dataset":self.dataset,"previous_build":self.previous["build"],"build":self.next["build"]});
            versions::failed(&store, &self.next, &evidence)?;
        } else {
            rpc(
                root,
                &self.previous,
                &self.dataset,
                "upgrade.failed",
                json!({"operation":self.operation,
                "manifest":self.next,"reason":self.reason}),
            )?;
        }
        Ok(())
    }

    fn prepare(&mut self, root: &Path, candidate: &Path) -> Result<()> {
        let next = bundle::inspect(candidate)?;
        crate::approval::check_release(&readonly(root)?, &self.previous, &next)?;
        self.next = next;
        ensure!(self.previous != self.next, "候选与现用程序内容完全相同");
        ensure!(
            candidate.metadata()?.dev() == self.app.metadata()?.dev(),
            "候选与安装目标必须在同一卷"
        );
        self.probe_inode = probe::allocate(&self.operation)?;
        self.save(root, Step::Preparing)?;
        self.trial = probe::check(
            root,
            candidate,
            &self.next,
            &self.operation,
            self.probe_inode,
        )?;
        ensure!(
            self.trial["dataset"] == self.dataset
                && self.next["protocol"] == self.previous["protocol"]
                && self.next["data_format"] == self.previous["data_format"],
            "此候选的数据格式或协议不能无损交接"
        );
        // 保持传入的构建原样。只在安装目标旁创建本次持有的单个临时目录。
        let stage = self.stage();
        fs::create_dir(&stage)?;
        self.staged_inode = stage.metadata()?.ino();
        self.save(root, Step::Preparing)?;
        ensure!(
            Command::new("/usr/bin/ditto")
                .args(["--norsrc", "--noextattr", "--noqtn"])
                .arg(candidate)
                .arg(&stage)
                .status()?
                .success(),
            "候选复制不完整"
        );
        ensure!(
            bundle::inspect(&stage)? == self.next,
            "候选复制后的核对不符"
        );
        self.save(root, Step::Draining)
    }

    fn drain(&mut self, root: &Path) -> Result<()> {
        if matches!(self.step, Step::Draining | Step::Waiting) {
            ensure!(
                bundle::inspect(&self.app)? == self.previous,
                "当前安装已在交接前变化"
            );
            if !unlocked(root)? {
                let ready = self.call(root, &self.previous, "upgrade.ready")?;
                ensure!(
                    ready["active"] == true && ready["manifest"] == self.previous,
                    "运行实例与安装程序不符"
                );
                self.call(root, &self.previous, "upgrade.drain")?;
                self.save(root, Step::Waiting)?;
                // 长回合没有换版超时。原程序仍能收件、查询与执行控制。
                loop {
                    if unlocked(root)? {
                        break;
                    }
                    let ready = self.call(root, &self.previous, "upgrade.ready")?;
                    if ready["drained"] == true {
                        break;
                    }
                    thread::sleep(Duration::from_millis(125));
                }
            }
            self.save(root, Step::Stopping)?;
        }
        if self.step == Step::Stopping {
            if !unlocked(root)? {
                // 等待长回合时，人类可能又打开了原程序。仍在这里即可恢复原调度。
                #[cfg(target_os = "macos")]
                super::desktop::exited(&self.app)?;
                let ready = self.call(root, &self.previous, "upgrade.ready")?;
                ensure!(ready["drained"] == true, "原程序还未交完回合");
                self.call(root, &self.previous, "shutdown")?;
            }
            let _owner = stopped(root)?;
            self.point = frontier(root)?;
            ensure!(
                self.point["dataset"] == self.dataset && self.point["running"] == 0,
                "仍有未核对的在途回合"
            );
            self.save(root, Step::Exchanging)?;
        }
        Ok(())
    }

    fn exchange(&mut self, root: &Path) -> Result<()> {
        let _owner = stopped(root)?;
        let reverting = self.reverting();
        let stage = self.stage();
        let a = self.app.symlink_metadata()?;
        let b = stage.symlink_metadata()?;
        let original = a.ino() == self.installed_inode && b.ino() == self.staged_inode;
        let exchanged = a.ino() == self.staged_inode && b.ino() == self.installed_inode;
        ensure!(
            a.is_dir() && b.is_dir() && a.dev() == b.dev() && (original || exchanged),
            "换版目录已被更换，不能交换无法确认的程序"
        );
        let (previous, candidate) = if original {
            (&self.app, &stage)
        } else {
            (&stage, &self.app)
        };
        ensure!(
            bundle::inspect(previous)? == self.previous,
            "原程序核对失败"
        );
        // 包内文件受损本身就是回退原因。恢复只要求原程序完好、暂存目录仍归本次换版。
        if !reverting {
            // 等待在途回合时可能发生换钥、恢复或收窄授权。持有唯一写锁后再做最后核对。
            crate::approval::check_release(&readonly(root)?, &self.previous, &self.next)?;
            ensure!(
                bundle::inspect(candidate)? == self.next,
                "候选在交接期间有变化"
            );
        }
        if original != reverting {
            // 恢复时若实际已交换，正是新打开的桌面在请求接手，不可阻断它。
            #[cfg(target_os = "macos")]
            if !reverting {
                super::desktop::exited(&self.app)?;
            }
            swap(&self.app, &stage)?;
        }
        ensure!(
            bundle::inspect(&self.app)? == *self.expected(),
            "安装后的程序核对失败"
        );
        if reverting {
            self.point = frontier(root)?;
        } else {
            self.check_point(&frontier(root)?)?;
        }
        self.save(
            root,
            if reverting {
                Step::Restoring
            } else {
                Step::Starting
            },
        )
    }

    fn boot(&self, root: &Path) -> Result<()> {
        let expected = self.expected();
        ensure!(bundle::inspect(&self.app)? == *expected, "启动前程序已改变");
        let mut child = if unlocked(root)? && lock(root, GUARD)?.is_some() {
            Some(guard::detached(
                &bundle::executable(&self.app),
                root,
                "guard",
                &self.operation,
            )?)
        } else {
            None
        };
        let reply = wait(
            || {
                if let Some(ch) = child.as_mut()
                    && let Some(status) = ch.try_wait()?
                {
                    bail!("接手程序在握手前退出 {status}")
                }
                if !root.join("instance.json").is_file() {
                    return Ok(None);
                }
                Ok(self.call(root, expected, "upgrade.ready").ok())
            },
            "接手服务握手",
        )?;
        let instance = required(&reply, "instance")?;
        ensure!(
            reply["manifest"] == *expected
                && reply["handoff"] == self.operation
                && reply["active"] == false,
            "接手程序未处于核对阶段"
        );
        self.check_point(&reply["point"])?;
        let ack = rpc(
            root,
            expected,
            &self.dataset,
            "upgrade.confirm",
            json!({"operation":self.operation,"instance":instance}),
        )?;
        ensure!(
            ack["ready"] == true && ack["instance"] == instance,
            "交接未确认"
        );
        let actual = self.call(root, expected, "upgrade.ready")?;
        ensure!(
            actual["active"] == true && actual["instance"] == instance,
            "接手实例未生效"
        );
        self.receipt(root)?.context("缺少已加载程序的回执")?;
        Ok(())
    }

    fn remove_stage(&self) -> Result<()> {
        let stage = self.stage();
        if stage.symlink_metadata().is_ok() {
            let own = if self.step == Step::Confirmed {
                self.installed_inode
            } else {
                self.staged_inode
            };
            if own == 0 && self.step == Step::Preparing {
                fs::remove_dir(&stage)?;
                return Ok(());
            }
            ensure!(
                stage.symlink_metadata()?.is_dir()
                    && stage.canonicalize()? == stage
                    && stage.metadata()?.ino() == own,
                "移交暂存目录已被替换"
            );
            fs::remove_dir_all(&stage)?;
        }
        Ok(())
    }
    fn cleanup(&self, root: &Path) -> Result<()> {
        probe::clear(&self.operation, self.probe_inode)?;
        self.remove_stage()?;
        fs::remove_file(root.join(PENDING))?;
        fs::File::open(root)?.sync_all()?;
        Ok(())
    }

    fn finish(&mut self, root: &Path) -> Result<Value> {
        // 已提交的接手事实优先于升级器自己的位置。此后新程序可能已产生了外部效果。
        let receipt = self.receipt(root)?.context("缺少持久交接回执")?;
        ensure!(
            bundle::inspect(&self.app)? == *self.expected(),
            "当前安装与已接手的程序不符"
        );
        if !unlocked(root)? {
            let active = self.call(root, self.expected(), "upgrade.ready")?;
            ensure!(
                active["manifest"] == *self.expected()
                    && active["instance"] == receipt["instance"]
                    && active["handoff"] == self.operation,
                "运行实例不属于已确认的交接"
            );
            if active["active"] != true {
                // 主程序已写下确认，但在调度线程启动前中断。重启已确认的版本，不能回退。
                self.call(root, self.expected(), "shutdown")?;
                drop(stopped(root)?);
            }
        }
        self.save(
            root,
            if self.reverting() {
                Step::Reverted
            } else {
                Step::Confirmed
            },
        )?;
        let restart = unlocked(root)?;
        self.cleanup(root)?;
        if restart {
            let _ = guard::detached(&bundle::executable(&self.app), root, "guard", "")?;
            let expected = self.expected();
            wait(
                || Ok(self.call(root, expected, "status").ok()),
                "已确认服务恢复",
            )?;
        }
        Ok(
            json!({"evidence":receipt,"manifest":self.expected(),"reverted":self.reverting(),
            "reason":self.reason,"operation":self.operation,"trial":self.trial}),
        )
    }

    fn advance(&mut self, root: &Path) -> Result<Value> {
        if self.receipt(root)?.is_some() {
            return self.finish(root);
        }
        if self.step == Step::Preparing {
            bail!("候选准备曾中断，维持已核对的程序")
        }
        self.drain(root)?;
        if matches!(self.step, Step::Exchanging | Step::Reverting) {
            self.exchange(root)?;
        }
        if self.step == Step::Restoring && unlocked(root)? {
            let _owner = stopped(root)?;
            // 恢复在途回执时可能已经记下部分事实。确认原位置仍在同一条历史上，
            // 然后从更新的位置复原，绝不覆盖新写入或把旧尝试当成新工作重发。
            let db = readonly(root)?;
            let point = position(&db)?;
            let before = self.point["cursor"].as_i64().context("原移交位置不完整")?;
            ensure!(
                point["dataset"] == self.dataset
                    && point["cursor"].as_i64().is_some_and(|c| c >= before)
                    && (before == 0
                        || db.query_row("SELECT hash FROM events WHERE seq=?", [before], |r| r
                            .get::<_, String>(0))?
                            == self.point["hash"]),
                "回退时原始记录缺失，保留现场"
            );
            if self.point != point {
                self.point = point;
                self.save(root, Step::Restoring)?;
            }
        }
        ensure!(self.can_confirm(), "程序交接步骤无效");
        self.boot(root)?;
        self.finish(root)
    }

    fn handle_failure(&mut self, root: &Path, error: &anyhow::Error) -> Result<Value> {
        if self.receipt(root)?.is_some() {
            return self.finish(root);
        }
        if self.reverting() {
            bail!("恢复原程序尚未完成。{error}")
        }
        self.reason = crate::db::redact(&error.to_string());
        if matches!(self.step, Step::Preparing | Step::Draining | Step::Waiting)
            || self.step == Step::Stopping && !unlocked(root)?
        {
            if self.step != Step::Preparing && !unlocked(root)? {
                self.call(root, &self.previous, "upgrade.abort")?;
            }
            self.failed(root)?;
            self.cleanup(root)?;
            bail!("{}", self.reason)
        }
        if !unlocked(root)? {
            let ready = self.call(root, &self.next, "upgrade.ready")?;
            ensure!(
                ready["handoff"] == self.operation
                    && ready["active"] == false
                    && ready["manifest"] == self.next,
                "不能停止不属于本次移交的程序"
            );
            self.call(root, &self.next, "shutdown")?;
        }
        self.save(root, Step::Reverting)?;
        self.exchange(root)?;
        self.boot(root)?;
        self.finish(root)
    }
}

pub(super) fn install(root: &Path, app: &Path, candidate: &Path) -> Result<Value> {
    let root = &root.canonicalize()?;
    let _lock = lock(root, UPDATE)?.context("正在换版")?;
    ensure!(
        !root.join(PENDING).try_exists()?,
        "有尚未核对的交接，请先恢复"
    );
    let app = app.canonicalize()?;
    let candidate = candidate.canonicalize()?;
    ensure!(
        app != candidate
            && !app.starts_with(root)
            && !root.starts_with(&app)
            && !candidate.starts_with(&app)
            && !app.starts_with(&candidate),
        "程序与数据目录必须相互独立"
    );
    let previous = bundle::inspect(&app)?;
    ensure!(
        previous == bundle::manifest()? && std::env::current_exe()? == bundle::executable(&app),
        "请用当前已安装程序中的 e0d 发起换版"
    );
    #[cfg(target_os = "macos")]
    super::desktop::exited(&app)?;
    let point = frontier(root)?;
    let mut transfer = Transfer {
        operation: Uuid::new_v4().to_string(),
        dataset: required(&point, "dataset")?.into(),
        point,
        previous,
        next: Value::Null,
        trial: Value::Null,
        reason: String::new(),
        installed_inode: app.metadata()?.ino(),
        staged_inode: 0,
        probe_inode: 0,
        app,
        step: Step::Preparing,
    };
    ensure!(!transfer.stage().try_exists()?, "暂存位置已占用");
    transfer.save(root, Step::Preparing)?;
    let result = transfer
        .prepare(root, &candidate)
        .and_then(|_| transfer.advance(root));
    match result {
        Ok(report) => Ok(report),
        Err(error) => transfer.handle_failure(root, &error),
    }
}

pub(super) fn recover(root: &Path) -> Result<Value> {
    let root = &root.canonicalize()?;
    let _lock = lock(root, UPDATE)?.context("换版仍在进行")?;
    if !root.join(PENDING).try_exists()? {
        return Ok(json!({"pending":false}));
    }
    let mut t = Transfer::load(root)?;
    ensure!(
        std::env::current_exe()? == bundle::executable(&t.app),
        "仅允许从现用程序恢复交接"
    );
    match t.advance(root) {
        Ok(report) => Ok(report),
        Err(error) => t.handle_failure(root, &error),
    }
}

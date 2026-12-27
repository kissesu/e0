//! 试运行完全绕开本模块。正式接手者在握手前只有只读的交接位置，不能领取工作。
use super::{channel::*, manifest, upgrade::Transfer};
use crate::{
    api,
    db::{Store, field, required},
    ipc::{Owner, Server},
    runtime::Runtime,
    versions,
};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, JoinHandle},
};

struct Gate {
    store: Store,
    plan: Option<PathBuf>,
    instance: String,
    guard: String,
    handoff: String,
    manifest: Value,
    stopping: Arc<AtomicBool>,
    startup: OnceLock<Result<(), String>>,
    runtime: OnceLock<Arc<Runtime>>,
    worker: Mutex<Option<JoinHandle<()>>>,
}

impl Gate {
    fn evidence(&self, phase: &str, op: &str, point: &Value) -> Value {
        json!({"operation":op,"phase":phase,"instance":self.instance,"dataset":self.store.dataset,
            "build":self.manifest["build"],"cursor":point["cursor"],"hash":point["hash"],
            "desktop_loaded":phase=="desktop","previous_build":""})
    }

    fn activate(&self, transfer: Option<&Transfer>) -> Result<Value> {
        let mut worker = self.worker.lock().unwrap();
        ensure!(!self.stopping.load(Ordering::Acquire), "后台正在停止");
        if self.runtime.get().is_some() {
            return Ok(json!({"ready":true,"instance":self.instance}));
        }
        let point = frontier(&self.store.root)?;
        let evidence = if let Some(t) = transfer {
            ensure!(
                self.handoff == t.operation && self.manifest == *t.expected() && t.can_confirm(),
                "本次交接与运行程序不符"
            );
            t.check_point(&point)?;
            let phase = if t.reverting() {
                "reverted"
            } else {
                "confirmed"
            };
            let mut e = self.evidence(phase, &t.operation, &t.point);
            e["previous_build"] = t.previous["build"].clone();
            e["probe"] = t.trial.clone();
            if t.reverting() {
                e["failed_manifest"] = t.next.clone();
                e["reason"] = json!(t.reason);
            }
            e
        } else {
            ensure!(self.handoff.is_empty(), "接手程序尚未取得交接记录");
            self.evidence("started", "", &point)
        };
        let store = if transfer.is_some() {
            Store::create(&self.store.root)?
        } else {
            self.store.clone()
        };
        ensure!(
            store.dataset == self.store.dataset,
            "接手期间数据集发生变化"
        );
        let plan = match &self.plan {
            Some(p) => p.clone(),
            None => store.read(|db| {
                let path: String = db.query_row(
                    "SELECT coalesce(json_extract(nullif(imported,''),'$.plan'),'') FROM settings",
                    [],
                    |r| r.get(0),
                )?;
                Ok(PathBuf::from(path))
            })?,
        };
        // 群初始化、确认和移交处于同一把锁的保护下，恢复队列在确认提交之后。
        let rt = Runtime::start_verified(store, plan, &self.manifest, &evidence)?;
        self.runtime
            .set(rt.clone())
            .map_err(|_| anyhow::anyhow!("正在运行的服务不能再次启动"))?;
        *worker = Some(thread::spawn(move || rt.drive()));
        Ok(json!({"ready":true,"instance":self.instance}))
    }

    fn failed(&self, operation: &str, candidate: &Value, reason: &str) -> Result<Value> {
        let mut e = self.evidence("failed", operation, &frontier(&self.store.root)?);
        e["reason"] = json!(crate::db::redact(reason));
        versions::failed(&self.store, candidate, &e)?;
        Ok(json!({"recorded":true}))
    }

    fn dispatch(&self, method: &str, p: &Value) -> Result<Value> {
        let root = &self.store.root;
        if method == "shutdown" {
            let _activation = self.worker.lock().unwrap();
            if !self.guard.is_empty() {
                write(
                    &root.join("stopped.json"),
                    &json!({"guard":self.guard,"instance":self.instance}),
                )?;
            }
            self.stopping.store(true, Ordering::Release);
            if let Some(rt) = self.runtime.get() {
                rt.shutdown();
            }
            return Ok(json!({"stopping":true}));
        }
        ensure!(!self.stopping.load(Ordering::Acquire), "后台正在停止");
        if method == "upgrade.ready" {
            let rt = self.runtime.get();
            return Ok(
                json!({"instance":self.instance,"manifest":self.manifest,"point":frontier(root)?,
                "active":rt.is_some(),"drained":rt.is_some_and(|r|r.drained()),"handoff":self.handoff}),
            );
        }
        // 普通实例可能先发布套接字，稍后才完成自握手。调用者等同一个启动结果，
        // 不占运行时和数据库的锁。候选实例只能由升级器显式确认。
        if self.handoff.is_empty() {
            self.startup
                .wait()
                .as_ref()
                .map_err(|reason| anyhow::anyhow!("{reason}"))?;
        }
        if matches!(
            method,
            "upgrade.confirm" | "upgrade.drain" | "upgrade.abort"
        ) {
            let transfer = Transfer::load(root)?;
            ensure!(
                transfer.operation == required(p, "operation")?
                    && transfer.dataset == self.store.dataset,
                "移交请求与本机记录不符"
            );
            if method == "upgrade.confirm" {
                ensure!(
                    p["instance"] == self.instance && self.handoff == transfer.operation,
                    "换版确认对应其他后台"
                );
                return self.activate(Some(&transfer));
            }
            ensure!(
                transfer.previous == self.manifest,
                "只有原服务可以处理排空请求"
            );
            let rt = self.runtime.get().context("原服务尚未启动")?;
            rt.set_draining(method == "upgrade.drain");
            return Ok(json!({"drained":rt.drained()}));
        }
        let rt = self.runtime.get().context("后台正在核对交接位置")?;
        match method {
            "desktop.loaded" => {
                ensure!(
                    p["build"] == self.manifest["build"]
                        && p["instance"] == self.instance
                        && !field(&self.manifest, "main_hash").is_empty()
                        && p["main_hash"] == self.manifest["main_hash"]
                        && p["desktop_hash"] == self.manifest["desktop_hash"],
                    "桌面主入口、资源或后台实例不符"
                );
                let proof = self.evidence("desktop", "", &frontier(root)?);
                versions::confirm(&self.store, &self.manifest, &proof)?;
                Ok(json!({"loaded":true}))
            }
            "upgrade.failed" => {
                ensure!(lock(root, UPDATE)?.is_none(), "没有进行中的换版");
                self.failed(
                    required(p, "operation")?,
                    &p["manifest"],
                    required(p, "reason")?,
                )
            }
            _ => api::handle(rt, method, p),
        }
    }
}

pub(super) fn serve(
    root: &Path,
    plan: Option<PathBuf>,
    guard: String,
    handoff: String,
) -> Result<()> {
    let owner = Owner::acquire(root)?;
    let root = &owner.root;
    let manifest = manifest()?;
    let store = if handoff.is_empty() {
        ensure!(
            !root.join(PENDING).try_exists()?,
            "程序移交尚未核对，先恢复换版"
        );
        Store::create(root)?
    } else {
        let t = Transfer::load(root)?;
        ensure!(
            t.operation == handoff && t.can_confirm() && manifest == *t.expected(),
            "本次交接不属于当前程序"
        );
        t.check_point(&frontier(root)?)?;
        Store {
            root: root.clone(),
            dataset: t.dataset,
        }
    };
    let server = Server::bind(owner, &store)?;
    let instance = read(&store.root.join("instance.json"))?;
    let gate = Arc::new(Gate {
        store,
        plan,
        guard,
        handoff,
        manifest,
        instance: required(&instance, "instance")?.into(),
        stopping: Arc::new(AtomicBool::new(false)),
        startup: OnceLock::new(),
        runtime: OnceLock::new(),
        worker: Mutex::new(None),
    });
    let handler = gate.clone();
    let stop = gate.stopping.clone();
    // Server 及其 owner.lock 留在主线程，运行时完全结束后才允许下一实例进入。
    let startup = gate.clone();
    let init = thread::spawn(move || {
        if !startup.handoff.is_empty() {
            return Ok(());
        }
        let result = (|| -> Result<()> {
            let ready = rpc(
                &startup.store.root,
                &startup.manifest,
                &startup.store.dataset,
                "upgrade.ready",
                json!({}),
            )?;
            ensure!(
                ready["instance"] == startup.instance && ready["manifest"] == startup.manifest,
                "本机启动握手不符"
            );
            startup.activate(None)?;
            Ok(())
        })();
        let _ = startup
            .startup
            .set(result.as_ref().map(|_| ()).map_err(ToString::to_string));
        if result.is_err() {
            startup.stopping.store(true, Ordering::Release);
        }
        result
    });
    let result = server.serve(stop, Arc::new(move |method, p| handler.dispatch(method, p)));
    gate.stopping.store(true, Ordering::Release);
    if let Some(rt) = gate.runtime.get() {
        rt.shutdown();
    }
    let started = init
        .join()
        .map_err(|_| anyhow::anyhow!("启动核对异常结束"))?;
    if let Some(worker) = gate.worker.lock().unwrap().take() {
        worker
            .join()
            .map_err(|_| anyhow::anyhow!("调度服务异常结束"))?;
    }
    started?;
    result
}

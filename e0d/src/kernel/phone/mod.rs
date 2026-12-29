//! 宿主的第二个人类入口。桌面用本地受限连接管理它，公网只到 http 的白名单。
use crate::{approval, db::*, ingress, runtime::Runtime};
use anyhow::{Context, Result, bail, ensure};
use rusqlite::{Connection, params};
use serde_json::{Value, json};
use std::{
    os::unix::net::UnixListener,
    path::Path,
    sync::{
        Arc, Mutex,
        atomic::{AtomicI64, Ordering},
    },
    thread,
    time::Duration,
};

mod auth;
mod http;
mod power;
pub(crate) mod push;
mod relay;
#[cfg(test)]
mod tests;
use relay::{Relay, Site};

struct Running {
    app: http::App,
    _stop: tokio::sync::oneshot::Sender<()>,
    power: power::Power,
    enabled: bool,
}
#[derive(Default)]
struct State {
    relay: Option<Relay>,
    server: Option<Running>,
    error: String,
}

#[derive(Default)]
pub(crate) struct Phone {
    state: Mutex<State>,
    pub changed: tokio::sync::Notify,
    pub desktop_until: AtomicI64,
    #[cfg(test)]
    pub helper: Mutex<Option<std::path::PathBuf>>,
}

fn config(db: &Connection) -> Result<Value> {
    one(db, "SELECT enabled,host FROM phone_access", [])
}
impl Phone {
    pub(crate) fn away_from_mac(&self) -> bool {
        self.desktop_until.load(Ordering::Acquire) < now()
    }

    pub fn resume(rt: &Arc<Runtime>) -> Result<()> {
        let mut state = rt.phone.state.lock().unwrap();
        if state.relay.is_some() || rt.stopping.load(Ordering::Acquire) {
            return Ok(());
        }
        let row = rt.store.read(config)?;
        if row["enabled"] == 1
            && let Err(e) = Self::start(rt, &mut state, field(&row, "host"), "")
        {
            state.error = e.to_string();
            Self::retry(rt);
        }
        Ok(())
    }

    // 只恢复已经签名开启的入口。本人关闭后不再启动组件。
    fn retry(rt: &Arc<Runtime>) {
        let weak = Arc::downgrade(rt);
        thread::spawn(move || {
            thread::sleep(Duration::from_secs(10));
            if let Some(rt) = weak.upgrade()
                && let Err(e) = Self::resume(&rt)
            {
                rt.phone.state.lock().unwrap().error = e.to_string();
            }
        });
    }

    fn start(rt: &Arc<Runtime>, state: &mut State, host: &str, login: &str) -> Result<()> {
        ensure!(state.relay.is_none(), "中转正在运行");
        state.relay = Some(Relay::start(rt, host, login)?);
        state.error.clear();
        Ok(())
    }

    fn advance(rt: &Arc<Runtime>, state: &mut State, step: Value) -> Result<()> {
        let relay = state.relay.as_mut().unwrap();
        match required(&step, "state")? {
            "installed" => {
                rt.store.write(|db| {
                    db.execute(
                        "UPDATE phone_access SET host=? WHERE enabled=0 AND host<>?",
                        params![relay.site.host, relay.site.host],
                    )?;
                    push::init(db)
                })?;
            }
            "ready" if state.server.is_none() => {
                let row = rt.store.read(config)?;
                ensure!(row["host"] == relay.site.host, "中转地址和登记不一致");
                let listener = relay.listener.try_clone()?;
                let site = relay.site.clone();
                Self::listen(rt, state, listener, site, row["enabled"] == 1)?;
            }
            "error" => bail!("{}", field(&step, "message")),
            "ready" | "installing" | "terminal" | "conflict" | "dns" | "certificate"
            | "connecting" => (),
            _ => bail!("中转返回了未知状态"),
        }
        state.error = if step["state"] == "ready" {
            field(&step, "message").to_owned()
        } else {
            String::new()
        };
        state.relay.as_mut().unwrap().step = step;
        Ok(())
    }

    fn listen(
        rt: &Arc<Runtime>,
        state: &mut State,
        listener: UnixListener,
        site: Site,
        enabled: bool,
    ) -> Result<()> {
        let auth = auth::Auth::new(&site)?;
        let app = http::App {
            rt: Arc::downgrade(rt),
            auth: Arc::new(auth),
            site,
            sleeping: Default::default(),
        };
        let mut power = power::Power::default();
        power.sync(enabled)?;
        state.server = Some(Running {
            app: app.clone(),
            _stop: http::start(listener, app.clone())?,
            power,
            enabled,
        });
        #[cfg(target_os = "macos")]
        power::watch(&app);
        // 仅在提供手机入口期间运行。弱引用避免监听器阻碍后台停机和换版。
        let weak = Arc::downgrade(rt);
        thread::spawn(move || {
            while let Some(rt) = weak.upgrade() {
                if rt.stopping.load(Ordering::Acquire) {
                    break;
                }
                let enabled = {
                    let mut state = rt.phone.state.lock().unwrap();
                    let Some(server) = state
                        .server
                        .as_mut()
                        .filter(|s| Arc::ptr_eq(&s.app.auth, &app.auth))
                    else {
                        break;
                    };
                    let mut pair = server.app.auth.pair.lock().unwrap();
                    if pair.as_ref().is_some_and(|p| p.expires <= now()) {
                        *pair = None
                    }
                    server.enabled
                };
                if enabled
                    && let Err(e) = push::deliver(&rt.store, &app.site, rt.phone.away_from_mac())
                {
                    rt.phone.state.lock().unwrap().error = e.to_string();
                }
                drop(rt);
                thread::sleep(Duration::from_secs(1));
            }
        });
        Ok(())
    }

    fn disconnect(rt: &Runtime, state: &mut State) -> Result<()> {
        rt.store.write(|db| {
            db.execute("DELETE FROM phone_sessions", [])?;
            if db.execute("UPDATE phone_access SET enabled=0 WHERE enabled=1", [])? == 1 {
                event(db, "phone.disabled", "", "human", json!({}))?;
            }
            Ok(())
        })?;
        state.server = None;
        rt.notify();
        Ok(())
    }

    fn close(rt: &Runtime, state: &mut State) -> Result<()> {
        Self::disconnect(rt, state)?;
        state.relay = None;
        state.error.clear();
        Ok(())
    }

    pub fn desktop(rt: &Arc<Runtime>, method: &str, p: &Value) -> Result<Value> {
        let mut state = rt.phone.state.lock().unwrap();
        let store = &rt.store;
        match method {
            "phone.status" => (),
            "phone.setup" => {
                let host = required(p, "host")?.trim().to_ascii_lowercase();
                let login = required(p, "login")?.trim();
                ensure!(!login.is_empty(), "请填入 SSH 登录");
                ensure!(
                    store.read(config)?["enabled"] == 0,
                    "请先关闭原来的手机访问"
                );
                Self::start(rt, &mut state, &host, login)?;
            }
            "phone.approve" => state
                .relay
                .as_mut()
                .context("没有待确认的配置")?
                .approve(required(p, "digest")?)?,
            "phone.begin" => {
                let row = store.read(config)?;
                Self::start(rt, &mut state, field(&row, "host"), "")?;
            }
            "phone.challenge" | "phone.confirm" => {
                ensure!(
                    state
                        .relay
                        .as_ref()
                        .is_some_and(|r| r.step["state"] == "ready"),
                    "请等中转连接完成"
                );
                let server = state.server.as_mut().context("手机入口未开启")?;
                let site = &server.app.site;
                if method == "phone.challenge" {
                    let pair = auth::Pair::new(p["enable_only"] == true);
                    let signing = store.read(|db| pair.signing(db, site))?;
                    *server.app.auth.pair.lock().unwrap() = Some(pair);
                    return Ok(signing);
                }
                store.write(|db| {
                    let mut current = server.app.auth.pair.lock().unwrap();
                    let pair = current.as_mut().context("配对已过期")?;
                    pair.confirm(db, site, p)?;
                    if pair.enable_only {
                        *current = None
                    }
                    Ok(())
                })?;
                server.enabled = true;
                server.power.sync(true)?;
                rt.notify();
                return Ok(json!({"enabled":true}));
            }
            "phone.cancel" => {
                if let Some(server) = &state.server {
                    *server.app.auth.pair.lock().unwrap() = None;
                } else if store.read(config)?["enabled"] == 0 {
                    Self::close(rt, &mut state)?
                }
            }
            "phone.disable" => Self::close(rt, &mut state)?,
            "phone.revoke" => {
                store.write(|db| auth::revoke(db, required(p, "id")?))?;
                rt.notify();
            }
            _ => bail!("未知的手机访问操作"),
        }
        store.read(|db|{
            let server=state.server.as_ref();
            let pending=server.and_then(|s|s.app.auth.pair.lock().unwrap().as_ref().and_then(|p|p.summary()));
            let row=config(db)?;
            let devices=query(db,"SELECT id,name,host,created_at FROM phone_devices ORDER BY created_at DESC,rowid DESC",[])?;
            let step=state.relay.as_ref().map(|r|&r.step);
            let listening=step.is_some_and(|s|s["state"]=="ready");
            Ok(json!({"enabled":row["enabled"]==1,"listening":listening,"setup":step.filter(|_|!listening),
                "awake":server.is_some_and(|s|s.power.held()),"origin":server.map(|s|s.app.site.origin()),"host":row["host"],
                "devices":devices,"pending":pending,"error":state.error}))
        })
    }
}

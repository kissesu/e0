//! 宿主的第二个人类入口。桌面用本地受限连接管理它，公网只到 http 的白名单。
use crate::{approval, db::*, ingress, runtime::Runtime};
use anyhow::{Context, Result, bail, ensure};
use rusqlite::{Connection, params};
use serde_json::{Value, json};
use std::{
    net::TcpListener,
    path::Path,
    sync::{
        Arc, Mutex,
        atomic::{AtomicI64, Ordering},
    },
    thread,
    time::Duration,
};

mod auth;
mod funnel;
mod http;
mod power;
pub(crate) mod push;
#[cfg(test)]
mod tests;
use funnel::{Funnel, Site, Step};

struct Running {
    app: http::App,
    _stop: tokio::sync::oneshot::Sender<()>,
    power: power::Power,
    enabled: bool,
}
#[derive(Default)]
struct State {
    funnel: Option<Funnel>,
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
    one(db, "SELECT enabled,host,local_port FROM phone_access", [])
}
impl Phone {
    pub(crate) fn away_from_mac(&self) -> bool {
        self.desktop_until.load(Ordering::Acquire) < now()
    }

    pub fn resume(rt: &Arc<Runtime>) -> Result<()> {
        let mut state = rt.phone.state.lock().unwrap();
        if state.funnel.is_some() || rt.stopping.load(Ordering::Acquire) {
            return Ok(());
        }
        let row = rt.store.read(config)?;
        if row["enabled"] == 1
            && let Err(e) = Self::start(rt, &mut state, &row)
        {
            state.error = e.to_string();
            Self::retry(rt);
        }
        Ok(())
    }

    // 只恢复已经签名开启的入口。用户关闭、改名或撤销访问后，不再启动组件。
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

    fn start(rt: &Arc<Runtime>, state: &mut State, row: &Value) -> Result<()> {
        let port = if row["enabled"] == 1 {
            row["local_port"].as_u64().unwrap() as u16
        } else {
            0
        };
        state.funnel = Some(Funnel::start(rt, port)?);
        state.error.clear();
        Ok(())
    }

    fn advance(rt: &Arc<Runtime>, state: &mut State, step: Step) -> Result<()> {
        let row = rt.store.read(config)?;
        let enabled = row["enabled"] == 1;
        match &step {
            Step::Ready { host } => {
                ensure!(
                    host.ends_with(".ts.net")
                        && host.split('.').all(|label| !label.is_empty()
                            && label
                                .bytes()
                                .all(|c| c.is_ascii_alphanumeric() || c == b'-')),
                    "Tailscale 返回的手机地址无效"
                );
                if enabled && field(&row, "host") != host {
                    Self::close(rt, state)?;
                    bail!("e0 的 ts.net 地址已变化，请重新配对");
                }
                let listener = state.funnel.as_ref().unwrap().listener.try_clone()?;
                let site = Site {
                    host: host.clone(),
                    local: listener.local_addr()?.port(),
                };
                Self::listen(rt, state, listener, site, enabled)?;
            }
            Step::Renamed => {
                Self::close(rt, state)?;
                bail!("e0 的 ts.net 地址已变化，请重新配对");
            }
            Step::Error => bail!("连接 Tailscale 失败，请检查网络后重试"),
            _ => {
                // 设备被移除、权限被收回时，撤销会话，仍由这个组件等待本人重新登录。
                if enabled || state.server.is_some() {
                    Self::disconnect(rt, state)?
                }
            }
        }
        state.funnel.as_mut().unwrap().step = step;
        state.error.clear();
        Ok(())
    }

    fn listen(
        rt: &Arc<Runtime>,
        state: &mut State,
        listener: TcpListener,
        site: Site,
        enabled: bool,
    ) -> Result<()> {
        let auth = auth::Auth::new(&site)?;
        if !enabled {
            let enable_only = rt.store.write(|db| {
                db.execute(
                    "UPDATE phone_access SET host=?,local_port=? WHERE enabled=0",
                    params![site.host, site.local],
                )?;
                push::init(db)?;
                Ok(db.query_row(
                    "SELECT EXISTS(SELECT 1 FROM phone_devices WHERE host=?)",
                    [&site.host],
                    |r| r.get::<_, bool>(0),
                )?)
            })?;
            *auth.pair.lock().unwrap() = Some(auth::Pair::new(enable_only));
        }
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
                    let expire = !server.enabled && pair.is_none();
                    drop(pair);
                    if expire {
                        if let Err(e) = Self::close(&rt, &mut state) {
                            state.error = e.to_string()
                        }
                        break;
                    }
                    server.enabled
                };
                if enabled
                    && rt.phone.away_from_mac()
                    && let Err(e) = push::deliver(&rt.store, &app.site)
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
        state.funnel = None;
        state.error.clear();
        Ok(())
    }

    pub fn desktop(rt: &Arc<Runtime>, method: &str, p: &Value) -> Result<Value> {
        let mut state = rt.phone.state.lock().unwrap();
        let store = &rt.store;
        match method {
            "phone.status" => (),
            "phone.link" => {
                // 浏览器链接只交给本机桌面主进程，短期登录地址不进入界面快照、数据库或事件。
                let link = match state.funnel.as_ref().map(|f| &f.step) {
                    Some(Step::Login { url }) if p["step"] == "login" => url,
                    Some(Step::Funnel { url }) if p["step"] == "funnel" => url,
                    _ => bail!("登录步骤已变化，请刷新"),
                };
                return Ok(json!({"url":link}));
            }
            "phone.begin" => {
                let row=store.read(|db|one(db,"SELECT a.enabled,a.local_port,k.public_key FROM phone_access a CROSS JOIN approval_key k",[]))?;
                ensure!(
                    !field(&row, "public_key").is_empty(),
                    "请先在本机登记确认密钥"
                );
                if let Some(server) = &state.server {
                    ensure!(server.enabled, "配对已在进行");
                    *server.app.auth.pair.lock().unwrap() = Some(auth::Pair::new(false));
                } else if state.funnel.is_none() {
                    Self::start(rt, &mut state, &row)?
                }
            }
            "phone.challenge" | "phone.confirm" => {
                let server = state.server.as_mut().context("手机入口未开启")?;
                let site = &server.app.site;
                let response = store.write(|db| {
                    let mut current = server.app.auth.pair.lock().unwrap();
                    let pair = current.as_mut().context("配对已过期")?;
                    if method == "phone.challenge" {
                        return pair.signing(db, site, p);
                    }
                    pair.confirm(db, site, p)?;
                    Ok(json!({"enabled":true}))
                })?;
                if method == "phone.confirm" {
                    server.app.auth.pair.lock().unwrap().as_mut().unwrap().done = true;
                    server.enabled = true;
                    server.power.sync(true)?;
                    rt.notify();
                }
                return Ok(response);
            }
            "phone.cancel" => {
                if let Some(server) = &state.server
                    && server.enabled
                {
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
            let pending=if let Some(s)=server {
                s.app.auth.pair.lock().unwrap().as_ref().map(|p|p.summary(db,&s.app.site)).transpose()?
            }else{None};
            let row=config(db)?;
            let devices=query(db,"SELECT id,name,host,created_at FROM phone_devices ORDER BY created_at",[])?;
            Ok(json!({"enabled":row["enabled"]==1,"listening":server.is_some(),"setup":state.funnel.as_ref().and_then(Funnel::setup),
                "awake":server.is_some_and(|s|s.power.held()),"origin":server.map(|s|s.app.site.origin()),"host":row["host"],
                "devices":devices,"pending":pending,"error":state.error}))
        })
    }
}

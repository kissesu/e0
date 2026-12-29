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
use funnel::{Funnel, Site};

struct Running {
    app: http::App,
    funnel: Funnel,
    _stop: tokio::sync::oneshot::Sender<()>,
    power: power::Power,
    enabled: bool,
}
#[derive(Default)]
struct State {
    server: Option<Running>,
    error: String,
}

#[derive(Default)]
pub(crate) struct Phone {
    state: Mutex<State>,
    pub changed: tokio::sync::Notify,
    pub desktop_until: AtomicI64,
    #[cfg(test)]
    pub cli: Mutex<Option<std::path::PathBuf>>,
}

fn config(db: &Connection) -> Result<Value> {
    one(
        db,
        "SELECT enabled,host,port,local_port,published FROM phone_access",
        [],
    )
}
impl Phone {
    fn inspect(&self) -> Result<Funnel> {
        #[cfg(test)]
        if let Some(cli) = self.cli.lock().unwrap().clone() {
            return Funnel::inspect(cli);
        }
        Funnel::inspect(funnel::find()?)
    }
    pub fn resume(rt: &Arc<Runtime>) -> Result<()> {
        let row = rt.store.read(config)?;
        if row["enabled"] == 0 && row["published"] == 0 {
            return Ok(());
        }
        let weak = Arc::downgrade(rt);
        // 登录项可能先于 Tailscale 启动。只在授权仍有效且没有监听器时重试。
        thread::spawn(move || {
            while let Some(rt) = weak.upgrade() {
                if rt.stopping.load(Ordering::Acquire) {
                    break;
                }
                let mut state = rt.phone.state.lock().unwrap();
                let mut resume = || -> Result<()> {
                    let row = rt.store.read(config)?;
                    if row["enabled"] == 0 {
                        if row["published"] == 1 {
                            Self::close(&rt, &mut state)?
                        }
                    } else if state.server.is_none() {
                        let cli = rt.phone.inspect()?;
                        let site = Site::from_row(&row);
                        if cli.host != site.host {
                            Self::close(&rt, &mut state)?;
                            bail!("Mac 的 ts.net 地址已变化，请重新配对")
                        }
                        Self::start(&rt, &mut state, cli, Some(site))?;
                    }
                    Ok(())
                };
                let Err(e) = resume() else { break };
                if state.error != e.to_string() {
                    state.error = e.to_string();
                    eprintln!("恢复手机访问失败。{e}");
                }
                if !rt.store.read(config).is_ok_and(|row| row["enabled"] == 1) {
                    break;
                }
                drop(state);
                drop(rt);
                thread::sleep(Duration::from_secs(10));
            }
        });
        Ok(())
    }

    fn start(
        rt: &Arc<Runtime>,
        state: &mut State,
        cli: Funnel,
        existing: Option<Site>,
    ) -> Result<()> {
        let enabled = existing.is_some();
        let listener = TcpListener::bind(("127.0.0.1", existing.as_ref().map_or(0, |s| s.local)))
            .context("手机访问的本机端口无法监听，请检查占用情况")?;
        let site = match existing {
            Some(s) => s,
            None => cli.choose(listener.local_addr()?.port())?,
        };
        let app = http::App {
            rt: Arc::downgrade(rt),
            auth: Arc::new(auth::Auth::new(&site)?),
            site: site.clone(),
            sleeping: Default::default(),
        };
        let stop = http::start(listener, app.clone())?;
        if !enabled {
            rt.store.write(|db|{
                db.execute("UPDATE phone_access SET host=?,port=?,local_port=?,published=1 WHERE enabled=0",params![site.host,site.port,site.local])?;
                push::init(db)
            })?;
        }
        if let Err(e) = cli.publish(&site, enabled) {
            if !enabled {
                cli.remove(&site)?;
                rt.store
                    .write(|db| Ok(db.execute("UPDATE phone_access SET published=0", [])?))?;
            }
            return Err(e);
        }
        let mut power = power::Power::default();
        power.sync(enabled)?;
        state.server = Some(Running {
            app: app.clone(),
            funnel: cli,
            _stop: stop,
            power,
            enabled,
        });
        #[cfg(target_os = "macos")]
        power::watch(&app);
        state.error.clear();
        // 仅在提供手机入口期间运行。弱引用避免监听器阻碍后台停机和换版。
        let weak = Arc::downgrade(rt);
        thread::spawn(move || {
            let mut tick = 0;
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
                if enabled {
                    if tick % 60 == 59 {
                        match rt.phone.inspect() {
                            Ok(f) if f.host != app.site.host => {
                                let mut state = rt.phone.state.lock().unwrap();
                                if state
                                    .server
                                    .as_ref()
                                    .is_some_and(|s| Arc::ptr_eq(&s.app.auth, &app.auth))
                                {
                                    state.error = match Self::close(&rt, &mut state) {
                                        Ok(_) => "Mac 的 ts.net 地址已变化，请重新配对".into(),
                                        Err(e) => e.to_string(),
                                    }
                                }
                                break;
                            }
                            Err(e) => rt.phone.state.lock().unwrap().error = e.to_string(),
                            _ => (),
                        }
                    }
                    if rt.phone.desktop_until.load(Ordering::Acquire) < now()
                        && let Err(e) = push::deliver(&rt.store, &app.site)
                    {
                        rt.phone.state.lock().unwrap().error = e.to_string();
                    }
                }
                tick += 1;
                drop(rt);
                thread::sleep(Duration::from_secs(1));
            }
        });
        Ok(())
    }

    fn close(rt: &Runtime, state: &mut State) -> Result<()> {
        let row = rt.store.write(|db| {
            db.execute("DELETE FROM phone_sessions", [])?;
            let row = config(db)?;
            db.execute("UPDATE phone_access SET enabled=0", [])?;
            if row["enabled"] == 1 {
                event(db, "phone.disabled", "", "human", json!({}))?;
            }
            Ok(row)
        })?;
        let cli = state.server.take().map(|s| s.funnel);
        rt.notify();
        if row["published"] == 1 {
            let cli = match cli {
                Some(v) => v,
                None => rt.phone.inspect()?,
            };
            cli.remove(&Site::from_row(&row))?;
            rt.store
                .write(|db| Ok(db.execute("UPDATE phone_access SET published=0", [])?))?;
        }
        state.error.clear();
        Ok(())
    }

    pub fn desktop(rt: &Arc<Runtime>, method: &str, p: &Value) -> Result<Value> {
        let mut state = rt.phone.state.lock().unwrap();
        let store = &rt.store;
        match method {
            "phone.check" => {
                let cli = rt.phone.inspect()?;
                let site = if let Some(server) = &state.server {
                    ensure!(
                        cli.host == server.app.site.host,
                        "Mac 地址已变化，请关闭手机访问后重新配对"
                    );
                    server.app.site.clone()
                } else {
                    cli.choose(0)?
                };
                return Ok(json!({"origin":site.origin(),"host":site.host}));
            }
            "phone.status" => (),
            "phone.begin" => {
                let row=store.read(|db|one(db,"SELECT a.enabled,a.published,k.public_key FROM phone_access a CROSS JOIN approval_key k",[]))?;
                ensure!(
                    !field(&row, "public_key").is_empty(),
                    "请先在本机登记确认密钥"
                );
                if state.server.is_none() {
                    let cli = rt.phone.inspect()?;
                    if row["enabled"] == 1 {
                        let site = Site::from_row(&store.read(config)?);
                        if site.host == cli.host {
                            Self::start(rt, &mut state, cli, Some(site))?
                        } else {
                            Self::close(rt, &mut state)?;
                            Self::start(rt, &mut state, cli, None)?
                        }
                    } else {
                        if row["published"] == 1 {
                            Self::close(rt, &mut state)?
                        }
                        Self::start(rt, &mut state, cli, None)?;
                    }
                }
                let server = state.server.as_ref().unwrap();
                let enable_only = !server.enabled
                    && store.read(|db| {
                        Ok(db.query_row(
                            "SELECT EXISTS(SELECT 1 FROM phone_devices WHERE host=?)",
                            [&server.app.site.host],
                            |r| r.get::<_, bool>(0),
                        )?)
                    })?;
                *server.app.auth.pair.lock().unwrap() = Some(auth::Pair::new(enable_only));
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
                if let Some(server) = &state.server {
                    *server.app.auth.pair.lock().unwrap() = None;
                    if !server.enabled {
                        Self::close(rt, &mut state)?
                    }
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
            Ok(json!({"enabled":row["enabled"]==1,"listening":server.is_some(),"published":row["published"]==1,
                "awake":server.is_some_and(|s|s.power.held()),"origin":server.map(|s|s.app.site.origin()),"host":row["host"],
                "devices":devices,"pending":pending,"error":state.error}))
        })
    }
}

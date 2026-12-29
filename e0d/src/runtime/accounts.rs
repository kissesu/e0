//! 客户端核对与 UI 读取分离。账户摘要单独存放，不成为团队事件或研究输入。
use super::{Arc, AtomicBool, Mutex, Ordering, Runtime, Store, Value, json, thread};
use crate::{
    api,
    db::{field, now, query, sha},
};
use anyhow::{Result, bail};
use rusqlite::params;

#[derive(Default, Clone, Copy)]
pub(super) struct Revision {
    catalogue: u64,
    limits: u64,
}

struct Reading {
    tag: String,
    limits: Value,
    at: i64,
}

impl Reading {
    fn apply(self, record: &mut Value) -> bool {
        if record["logged_in"] != true || record["account_tag"] != self.tag {
            return false;
        }
        // 正式事件有时只更新状态。如果同一窗口的上次读数仍然有效，保留它。
        let keep = self.limits.is_null()
            && record["limits"]["primary"]["resetsAt"]
                .as_i64()
                .is_some_and(|end| end > self.at / 1000);
        if !keep {
            record["limits"] = self.limits;
            record["quota_updated_at"] = json!(self.at);
        }
        record["quota_known"] = json!(true);
        record["quota_failed"] = json!(false);
        true
    }
}

#[derive(Default)]
struct State {
    record: Option<Value>,
    early: Option<Reading>,
    refreshing: bool,
    manual: bool,
    pending: bool,
    cancel: Arc<AtomicBool>,
    revision: Revision,
    issued: u64,
}
impl State {
    // 先发出的核对可以先显示，但不能取消稍后主动发起的查验。
    fn begin(&mut self) -> Revision {
        self.issued += 1;
        Revision {
            catalogue: self.issued,
            limits: self.revision.limits,
        }
    }
}
#[derive(Default)]
struct Client {
    state: Mutex<State>,
    probe: Mutex<()>,
    write: Mutex<()>,
}
#[derive(Default)]
pub(super) struct Checks {
    codex: Client,
    claude: Client,
}
impl Checks {
    fn get(&self, provider: &str) -> Result<&Client> {
        match provider {
            "codex" => Ok(&self.codex),
            "claude" => Ok(&self.claude),
            _ => bail!("未识别的宿主"),
        }
    }
    pub(super) fn load(store: &Store, enabled: bool) -> Result<Self> {
        let checks = Self::default();
        if enabled {
            let rows =
                store.read(|db| query(db, "SELECT provider,summary FROM client_checks", []))?;
            for row in rows {
                let name = field(&row, "provider");
                let Ok(value) = serde_json::from_str::<Value>(field(&row, "summary")) else {
                    continue;
                };
                if value["provider"] == name
                    && value["models"].is_array()
                    && value["checked_at"].is_number()
                {
                    checks.get(name)?.state.lock().unwrap().record = Some(value);
                }
            }
        }
        Ok(checks)
    }
}

#[derive(PartialEq)]
enum Refresh {
    Read,
    Startup,
    Manual,
    Changed,
}

impl Runtime {
    pub(crate) fn warm_models(self: &Arc<Self>) {
        if self.study.is_some() {
            return;
        }
        for provider in ["codex", "claude"] {
            // 离线测试只运行显式指定的客户端，另一侧不能回退到机器上安装的真实程序。
            #[cfg(debug_assertions)]
            {
                let codex = std::env::var_os("E0_CODEX_BIN").is_some();
                let claude = std::env::var_os("E0_CLAUDE_BRIDGE").is_some();
                if (codex || claude) && !(if provider == "codex" { codex } else { claude }) {
                    continue;
                }
            }
            if let Err(e) = self.refresh_models(provider, Refresh::Startup) {
                super::log_error("无法启动账号核对", &e);
            }
        }
    }

    pub(crate) fn list_models(self: &Arc<Self>, provider: &str, force: bool) -> Result<Value> {
        self.refresh_models(
            provider,
            if force {
                Refresh::Manual
            } else {
                Refresh::Read
            },
        )
    }

    pub(super) fn claude_login_changed(self: &Arc<Self>) {
        if let Err(e) = self.refresh_models("claude", Refresh::Changed) {
            super::log_error("无法重查 Claude 账号", &e);
        }
    }

    fn refresh_models(self: &Arc<Self>, provider: &str, reason: Refresh) -> Result<Value> {
        let client = self.accounts.get(provider)?;
        let mut state = client.state.lock().unwrap();
        // 出口暂停时保留上次的目录和核对时间，不让手动刷新一直转圈。
        if let Some(reason) = crate::kernel::egress::paused(provider) {
            let mut record = state.record.clone().unwrap_or_else(|| {
                json!({"account":"暂停核对","provider":provider,"models":[],"available":false,"error":reason})
            });
            record["paused"] = json!(true);
            return Ok(record);
        }
        let record = state.record.clone().unwrap_or_else(
            || json!({"checking":true,"account":"","provider":provider,"models":[]}),
        );
        let recent = record["checked_at"]
            .as_i64()
            .is_some_and(|at| (0..60_000).contains(&(now().saturating_sub(at))));
        if state.refreshing {
            // 只撤销本客户端已过时的后台核对。原线程收回子进程后补查，连续点击共用这次结果。
            if reason == Refresh::Changed || (reason == Refresh::Manual && !state.manual) {
                state.pending = true;
                state.manual |= reason == Refresh::Manual;
                state.revision.catalogue = state.begin().catalogue;
                state.cancel.store(true, Ordering::Release);
            }
            return Ok(record);
        }
        if (reason != Refresh::Read || !recent)
            && self.study.is_none()
            && !self.stopping.load(Ordering::Acquire)
        {
            state.refreshing = true;
            state.manual = reason == Refresh::Manual;
            state.pending = false;
            let mut expected = state.begin();
            state.cancel = Arc::default();
            let mut cancel = Arc::clone(&state.cancel);
            let runtime = Arc::clone(self);
            let name = provider.to_owned();
            drop(state);
            let result = thread::Builder::new()
                .name(format!("account-{provider}"))
                .spawn(move || {
                    let client = runtime.accounts.get(&name).unwrap();
                    let _guard = client.probe.lock().unwrap();
                    loop {
                        if !runtime.stopping.load(Ordering::Acquire)
                            && client.state.lock().unwrap().revision.catalogue < expected.catalogue
                        {
                            match api::probe_catalog(&name, Some(Arc::clone(&cancel))) {
                                _ if cancel.load(Ordering::Acquire) => {}
                                Ok(record) => {
                                    runtime.remember_models(&name, record, expected);
                                }
                                Err(_) if !crate::kernel::egress::accepting(&name) => {}
                                Err(e) => super::log_error("无法核对客户端", &e),
                            }
                        }
                        // 换号通知可在任何一个请求尚未返回时抵达。旧结果作废后，仍由这个线程补查。
                        let mut state = client.state.lock().unwrap();
                        if !state.pending || runtime.stopping.load(Ordering::Acquire) {
                            state.refreshing = false;
                            break;
                        }
                        expected = state.begin();
                        state.cancel = Arc::default();
                        cancel = Arc::clone(&state.cancel);
                        state.pending = false;
                    }
                });
            if let Err(e) = result {
                client.state.lock().unwrap().refreshing = false;
                return Err(e.into());
            }
        }
        Ok(record)
    }

    // 确认登录和保存选型都须重新访问客户端。即使手头有记录，也不能用它授权新操作。
    pub(crate) fn check_models_now(&self, provider: &str) -> Result<Value> {
        if self.study.is_some() {
            bail!("研究实例不访问工作区客户端");
        }
        let client = self.accounts.get(provider)?;
        let _guard = client.probe.lock().unwrap();
        let revision = client.state.lock().unwrap().begin();
        let record = api::catalog(provider)?;
        if !self.remember_models(provider, record.clone(), revision) {
            bail!("核对时登录身份已变化，请重新核对");
        }
        if record["quota_failed"] == true {
            bail!("未能核对订阅额度，请重新核对");
        }
        Ok(record)
    }

    pub(super) fn codex_revision(&self) -> Revision {
        self.accounts.codex.state.lock().unwrap().begin()
    }

    fn remember_models(&self, provider: &str, mut record: Value, expected: Revision) -> bool {
        if self.study.is_some() || self.stopping.load(Ordering::Acquire) {
            return false;
        }
        let client = self.accounts.get(provider).unwrap();
        let _write = client.write.lock().unwrap();
        let mut state = client.state.lock().unwrap();
        if expected.catalogue < state.revision.catalogue {
            return state
                .record
                .as_ref()
                .is_some_and(|latest| latest["account_tag"] == record["account_tag"]);
        }
        if let Some(latest) = &state.record {
            let same = latest["account_tag"] == record["account_tag"];
            // 同一账号的新额度不能被较早发出的查询覆盖。旧账号的通知不能使新身份的查询作废。
            // Claude 的按需核对只读登录状态和机型，不能用空额度覆盖已核实的回合读数。
            let keep_claude = provider == "claude"
                && record["logged_in"] == true
                && record["account_tag"].is_string()
                && latest["quota_known"] == true;
            if same && (keep_claude || expected.limits != state.revision.limits) {
                record["limits"] = latest["limits"].clone();
                record["quota_known"] = latest["quota_known"].clone();
                record["quota_failed"] = latest["quota_failed"].clone();
                record["quota_updated_at"] = latest["quota_updated_at"].clone();
            }
        }
        if let Some(early) = state.early.take() {
            early.apply(&mut record);
        }
        state.pending = false;
        state.revision.catalogue = expected.catalogue;
        record["checked_at"] = json!(now());
        self.publish_models(provider, record, state);
        true
    }

    fn publish_models(
        &self,
        provider: &str,
        record: Value,
        mut state: std::sync::MutexGuard<'_, State>,
    ) {
        state.record = Some(record.clone());
        drop(state);
        if let Err(e) = self.store.write(|db| {
            db.execute(
                "INSERT INTO client_checks(provider,summary) VALUES(?1,?2)
                ON CONFLICT(provider) DO UPDATE SET summary=excluded.summary",
                params![provider, record.to_string()],
            )?;
            Ok(())
        }) {
            super::log_error("无法保存客户端核对记录", &e)
        }
        // 只推送「哪个客户端更新了」。不改业务游标，观察者和模型上下文也不读取账户。
        self.ui_update("models.updated", json!({"provider":provider}));
    }

    pub(super) fn observe_limits(&self, provider: &str, identity: &str, raw: &Value) {
        if identity.is_empty() || self.study.is_some() || self.stopping.load(Ordering::Acquire) {
            return;
        }
        let Some(limits) = (match provider {
            "codex" => Some(api::quota_summary(raw)).filter(|v| !v.is_null()),
            "claude" => claude_quota(&raw["primary"]),
            _ => None,
        }) else {
            return;
        };
        let client = self.accounts.get(provider).unwrap();
        let _write = client.write.lock().unwrap();
        let mut state = client.state.lock().unwrap();
        let reading = Reading {
            tag: sha(identity)[..8].to_owned(),
            limits,
            at: now(),
        };
        let Some(mut entry) = state.record.clone() else {
            // 重启时队列可能先于首次核对恢复。只暂存摘要，核对成功且同号后再发布。
            if provider == "claude" {
                state.early = Some(reading)
            }
            return;
        };
        if !reading.apply(&mut entry) {
            return;
        }
        state.revision.limits += 1;
        self.publish_models(provider, entry, state);
    }

    pub(super) fn observe_account(self: &Arc<Self>, data: &Value, revision: Revision) {
        if self.study.is_some() || self.stopping.load(Ordering::Acquire) {
            return;
        }
        if data["kind"] == "catalogue" {
            self.remember_models("codex", data["value"].clone(), revision);
            return;
        }
        let client = &self.accounts.codex;
        let write = client.write.lock().unwrap();
        let mut state = client.state.lock().unwrap();
        if data["kind"] != "account" {
            return;
        }
        let mut entry = api::catalog_summary(
            "codex",
            &json!({"account":data["account"],"available":true}),
        );
        if let Some(old) = &state.record {
            // 旧会话晚到的通知不得把已经换好的账号改回去。
            if old["account_tag"] != sha(field(data, "previous"))[..8]
                && old["account_tag"] != entry["account_tag"]
            {
                return;
            }
            if old["account_tag"] == entry["account_tag"] && entry["logged_in"] == true {
                for key in [
                    "models",
                    "quota_known",
                    "quota_failed",
                    "limits",
                    "checked_at",
                    "quota_updated_at",
                ] {
                    entry[key] = old[key].clone()
                }
            }
        }
        if !entry["checked_at"].is_number() {
            state.revision.catalogue = state.begin().catalogue;
            entry["checked_at"] = json!(now());
        }
        state.pending = entry["logged_in"] == true && entry["models"] == json!([]);
        let probe = state.pending && !state.refreshing;
        self.publish_models("codex", entry, state);
        drop(write);
        if probe {
            let _ = self.refresh_models("codex", Refresh::Changed);
        }
    }
}

// 只认正式 rate_limit_event。周窗口另有独立读数，不能用它代替成员回合的额度。
fn claude_quota(part: &Value) -> Option<Value> {
    let Some(ratio) = part["utilization"].as_f64() else {
        // 正式事件可只给状态。点亮上报标记，不推算使用比例。
        return matches!(
            field(part, "status"),
            "allowed" | "allowed_warning" | "rejected"
        )
        .then_some(Value::Null);
    };
    if !(0.0..=1.0).contains(&ratio) {
        return None;
    }
    let minutes = match field(part, "rateLimitType") {
        "five_hour" => 300,
        "seven_day" => 10080,
        _ => return None,
    };
    Some(
        json!({"primary":{"usedPercent":(ratio * 10000.0).round()/100.0,
        "resetsAt":part["resetsAt"].as_i64(), "windowDurationMins": minutes}}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn model_specific_weekly_quota_is_not_the_subscription_window() {
        let opus = json!({"rateLimitType":"seven_day_opus","utilization":0.81});
        assert_eq!(claude_quota(&opus), None);
        let week = json!({"rateLimitType":"seven_day","utilization":0.54});
        assert_eq!(claude_quota(&week).unwrap()["primary"]["usedPercent"], 54.0);
    }

    #[test]
    fn claude_limits_wait_for_a_matching_first_check_and_preserve_the_last_reading() -> Result<()> {
        for identity in ["甲", "乙"] {
            let temp = tempfile::tempdir()?;
            let host = Runtime::new(Store::create(&temp.path().join("账号"))?, PathBuf::new())?;
            let client = &host.accounts.claude;
            let revision = client.state.lock().unwrap().begin();
            let event = json!({"primary":{"status":"allowed","rateLimitType":"five_hour","utilization":0.155,"resetsAt":1900000000}});
            host.observe_limits("claude", "甲", &event);
            assert!(client.state.lock().unwrap().record.is_none());
            let record = api::catalog_summary(
                "claude",
                &json!({"available":true,"account":{"logged_in":true,"identity":identity}}),
            );
            assert!(host.remember_models("claude", record, revision));
            let read = || client.state.lock().unwrap().record.clone().unwrap();
            assert_eq!(read()["quota_known"], identity == "甲");
            let status = json!({"primary":{"rateLimitType":"five_hour","status":"allowed","resetsAt":1900000000}});
            host.observe_limits("claude", identity, &status);
            let latest = read();
            assert_eq!(latest["quota_known"], true);
            if identity == "甲" {
                assert_eq!(latest["limits"]["primary"]["usedPercent"], 15.5);
            } else {
                assert!(latest["limits"].is_null());
            }
            host.observe_limits("claude", identity, &json!({"primary":{"utilization":1.5}}));
            assert_eq!(read(), latest);
        }
        Ok(())
    }
}

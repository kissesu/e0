use crate::{control, db::*, ensemble, environment, ingress, native, runtime::Runtime};
use anyhow::{Context, Result, bail, ensure};
use rusqlite::params;
use serde_json::{Value, json};
use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

pub fn catalog(provider: &str) -> Result<Value> {
    probe_catalog(provider, None)
}

pub(crate) fn probe_catalog(provider: &str, cancel: Option<Arc<AtomicBool>>) -> Result<Value> {
    ensure!(matches!(provider, "codex" | "claude"), "未识别的宿主");
    crate::kernel::egress::check(provider)?;
    let native = match provider {
        "codex" => native::probe_catalog(cancel),
        "claude" => crate::claude::probe_catalog(cancel),
        _ => bail!("未识别的宿主"),
    };
    let native = match native {
        Ok(value) => value,
        Err(error) => {
            if !crate::kernel::egress::accepting(provider) {
                return Err(error);
            }
            // 不保存客户端错误原文。任意上游文本都可能包含本机路径或凭据。
            let missing = matches!(
                error.to_string().as_str(),
                "找不到本机 Codex 客户端" | "找不到本机 Claude Code 客户端"
            );
            let message = if missing {
                "未找到客户端"
            } else {
                "客户端核对失败，请重新核对"
            };
            return Ok(
                json!({"provider":provider,"models":[],"account":"无法读取","available":false,
                "missing":missing,"error":message}),
            );
        }
    };
    Ok(catalog_summary(provider, &native))
}

// 只投影应用所需字段。客户端私有资料不进入账号记录或 UI 事件正文。
pub(crate) fn catalog_summary(provider: &str, native: &Value) -> Value {
    let account = &native["account"];
    let label = if account["logged_in"] == true {
        format!(
            "已登录 · {} {}",
            if provider == "codex" {
                "ChatGPT"
            } else {
                "Claude"
            },
            redact(field(account, "plan"))
        )
        .trim()
        .to_owned()
    } else {
        "未登录".into()
    };
    let mut models:Vec<Value>=native["models"].as_array().into_iter().flatten().filter_map(|m|{
        if !m["id"].is_string()||!m["name"].is_string(){return None}
        let efforts=m["efforts"].as_array()?.iter().map(|e|json!({"id":field(e,"id"),"label":field(e,"label"),"description":field(e,"description")})).collect::<Vec<_>>();
        Some(clean(json!({"id":m["id"],"name":m["name"],"inputs":m["inputs"],"default":m["default"]==true,"default_effort":m["default_effort"],"efforts":efforts})))
    }).collect();
    if let Some(mut auto) = models.iter().find(|m| m["default"] == true).cloned() {
        auto["name"] = json!("自动选型");
        auto["id"] = json!("");
        auto["default"] = json!(false);
        models.insert(0, auto);
    }
    let limits = quota_summary(&native["limits"]);
    json!({"provider":provider,"models":models,"account":label,"logged_in":account["logged_in"]==true,
        "account_tag":account["identity"].as_str().map(|id|crate::db::sha(id)[..8].to_owned()),
        "quota_known":!limits.is_null(),"quota_failed":native["quota_failed"]==true,"limits":limits,
        "available":native["available"]==true,"error":native["error"].as_str().map(|_|"客户端核对失败，请重新核对")})
}

pub(crate) fn quota_summary(raw: &Value) -> Value {
    let mut out = Value::Null;
    for name in ["primary", "secondary"] {
        let part = &raw[name];
        if part["usedPercent"].is_number() {
            out[name] = json!({"usedPercent":part["usedPercent"],"resetsAt":part["resetsAt"].as_i64(),
                "windowDurationMins":part["windowDurationMins"].as_i64()});
        }
    }
    out
}

pub fn handle(rt: &std::sync::Arc<Runtime>, method: &str, p: &Value) -> Result<Value> {
    let s = &rt.store;
    let root = &s.root;
    if rt.stopping.load(Ordering::Acquire) && !matches!(method, "shutdown" | "status") {
        bail!("宿主正在停止")
    }
    match method{
        "study.progress"=>return s.read(crate::queue::progress),
        "status"=>return s.read(|db|one(db,"SELECT dataset,provider,model,effort,(SELECT count(*) FROM jobs WHERE state IN ('claimed','running')) running,(SELECT count(*) FROM jobs WHERE state='queued') queued,(SELECT coalesce(max(seq),0) FROM events) cursor,
            EXISTS(SELECT 1 FROM work_releases w JOIN release_permits r ON r.proposal=w.proposal
                JOIN work_merges m ON m.merged=w.commit_id AND m.stage='merged'
                JOIN tasks t ON t.id=m.list_id AND t.rev=m.rev AND t.state='waiting'
                JOIN goals g ON g.id=t.goal_id AND g.goal_rev=t.goal_rev AND g.state='active'
                WHERE w.stage IN ('ready','awaiting') AND w.source_rev=(SELECT rev FROM approval_policy WHERE kind='source')
                AND NOT EXISTS(SELECT 1 FROM work_blocks WHERE list_id=m.list_id)) exchange_ready FROM settings",[])),
        "shutdown"=>{rt.shutdown();return Ok(json!({"stopping":true}));}
        "view.read" if p["scope"]=="research"=>return s.read(|db|crate::research::read(db,p)),
        "view.read" if p["scope"]=="monitor"=>return crate::observer::query(s,p),
        "events.subscribe" if p["scope"]=="monitor"=>return crate::observer::subscribe(s,p),
        "monitor.annotate"=>return crate::observer::annotate(s,p),
        "view.read" if p["scope"]=="discussion"=>return s.read(|db|crate::references::discussion(db,p)),
        "view.read"=>return s.read(|db|crate::view::read(db,p)),
        name if name.starts_with("phone.")=>return crate::kernel::phone::Phone::desktop(rt,name,p),
        "notices.pending"=>return crate::kernel::phone::push::desktop(rt,p),
        "events.subscribe"=>return rt.subscribe(p),
        "media.result"=>return s.read(|db|{
            let result=one(db,"SELECT r.result,json_extract(e.data,'$.sha256') AS digest
                FROM media_results r JOIN events e ON e.id=r.receipt AND e.kind='media.analyzed'
                WHERE media_id=? AND receipt=?",params![required(p,"id")?,required(p,"receipt")?])?;
            ensure!(sha(field(&result,"result"))==field(&result,"digest"),"分析结果与登记摘要不一致");
            Ok(result["result"].clone())
        }),
        "media.read"=>return s.read(|db|ingress::media(db,required(p,"id")?)),
        "models.list"=>return rt.list_models(required(p,"provider")?,p["force"]==true),
        "models.recheck"=>{
            let provider=required(p,"provider")?;
            let options=rt.check_models_now(provider)?;
            ensure!(options["logged_in"]==true,"仍未检测到订阅登录，请在官方客户端核对身份");
            s.write(|db|crate::queue::retry::logged_in(db,provider))?;
            rt.notify();
            return Ok(options)
        }
        "config.read"=>return s.write(|db|ensemble::read_config(db,root,field(p,"member_id"))),
        "artifact.open"=>{
            let a=s.read(|db|one(db,"SELECT path,hash FROM artifacts WHERE id=?",[required(p,"id")?]))?;
            let path=PathBuf::from(field(&a,"path")).canonicalize()?;
            ensure!(path.starts_with(root.join("artifacts")) && environment::digest(&path)?==field(&a,"hash"),"成果原件与留存摘要不符");
            return Ok(json!({"path":path}));
        }
        "model.set"=>{
            let provider=required(p,"provider")?;
            let model=p["model"].as_str().context("缺少模型")?;
            let effort=required(p,"effort")?;
            let options=rt.check_models_now(provider)?;
            ensure!(options["models"].as_array().into_iter().flatten().any(|m|m["id"]==model&&m["efforts"].as_array().into_iter().flatten().any(|e|e["id"]==effort)),"模型或思考选项已失效");
            s.write(|db|{
                let changed=db.execute("UPDATE settings SET provider=?,model=?,effort=?,model_rev=model_rev+1 WHERE model_rev=?",params![provider,model,effort,p["rev"].as_i64()])?;
                ensure!(changed==1,"另一处已经修改模型配置");
                event(db,"model.selected","","human",json!({"provider":provider,"model":model,"effort":effort}))?;
                Ok(())
            })?;
            rt.notify();
            return Ok(json!({"saved":true}))
        }
        _=>{}
    }
    let result=s.write(|db|match method{
        // 只有这一次响应可以携带恢复码，不能使用会存储响应的请求去重表。
        name if name.starts_with("approval.")=>crate::approval::request(db,root,name,p),
        "research.lock"=>once(db,method,p,||crate::research::lock(db,p)),
        "research.publish"=>once(db,method,p,||crate::research::publish(db,p)),
        "message.send"=>once(db,method,p,||ingress::send(db,p)),
        "work.control"=>once(db,method,p,||control::apply(db,root,p)),
        "media.stage"=>ingress::stage(db,p),
        "media.release"=>{let owner=if p["startup"]==true {None} else {Some(required(p,"window_id")?)};
            Ok(json!({"released":ingress::release_uploads(db,owner)?}))}
        "media.discard"=>{db.execute("DELETE FROM media WHERE id=? AND message_id=''",[required(p,"id")?])?;Ok(Value::Null)}
        "config.save"=>ensemble::save_config_with_draft(db,root,field(p,"member_id"),required(p,"rev")?,required(p,"text")?,field(p,"draft_id")),
        "notice.receipt"=>{
            let state=field(p,"receipt");
            ensure!(matches!(state,"visible"|"notified"),"通知状态无效");
            if p["message_id"]=="model.egress"{
                let claimed=db.execute("UPDATE model_egress SET desktop=0 WHERE desktop=1 AND warning=?",[required(p,"warning")?])?;
                return Ok(json!({"claimed":claimed==1}))
            }
            let claimed=db.execute("UPDATE outbox SET state='acknowledged',receipt=? WHERE message_id=? AND receiver='human' AND state='local'",params![state,required(p,"message_id")?])?;
            Ok(json!({"claimed":claimed==1}))
        }
        _=>bail!("未注册的本机操作")
    })?;
    if matches!(method, "work.control" | "message.send" | "approval.confirm") {
        rt.cancel_invalid()?;
    }
    rt.notify();
    Ok(result)
}

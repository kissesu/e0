use crate::{control, db::*, ensemble, environment, ingress, native, runtime::Runtime};
use anyhow::{Context, Result, bail, ensure};
use rusqlite::params;
use serde_json::{Value, json};
use std::{path::PathBuf, sync::atomic::Ordering};

pub fn catalog(provider: &str) -> Result<Value> {
    ensure!(provider == "codex", "该宿主尚未接入");
    let native = native::catalog()?;
    let account = &native["account"];
    let label = if account["logged_in"] == true {
        format!("已登录 · ChatGPT {}", field(account, "plan"))
    } else {
        "未登录".into()
    };
    let mut models = native["models"].as_array().cloned().unwrap_or_default();
    if let Some(mut auto) = models.iter().find(|m| m["default"] == true).cloned() {
        auto["name"] = json!("自动选型");
        auto["id"] = json!("");
        auto["default"] = json!(false);
        models.insert(0, auto);
    }
    Ok(json!({"provider":provider,"models":models,"account":label,"available":native["available"]}))
}
pub fn handle(rt: &Runtime, method: &str, p: &Value) -> Result<Value> {
    let s = &rt.store;
    let root = &s.root;
    if rt.stopping.load(Ordering::Acquire) && !matches!(method, "shutdown" | "status") {
        bail!("后台正在停止")
    }
    match method{
        "status"=>return s.read(|db|one(db,"SELECT dataset,provider,model,effort,(SELECT count(*) FROM jobs WHERE state IN ('claimed','running')) running,(SELECT count(*) FROM jobs WHERE state='queued') queued,(SELECT coalesce(max(seq),0) FROM events) cursor FROM settings",[])),
        "shutdown"=>{rt.shutdown();return Ok(json!({"stopping":true}));}
        "view.read"=>return s.read(|db|crate::view::read(db,p)),
        "notices.pending"=>return s.read(|db|Ok(json!(query(db,"SELECT o.message_id,m.project_id,m.text,o.kind FROM outbox o JOIN messages m ON m.id=o.message_id WHERE o.state='local' AND o.receiver='human' AND m.group_id='core' AND m.role IN ('host','core')
            AND (o.kind IN ('reminder','failure') OR (o.kind='decision' AND EXISTS(SELECT 1 FROM decisions d
            WHERE d.message_id=m.id AND d.kind IN ('proposal','question') AND d.state='pending'))) ORDER BY o.rowid",[])?))),
        "events.subscribe"=>return rt.subscribe(p),
        "media.read"=>return s.read(|db|ingress::media(db,required(p,"id")?)),
        "models.list"=>return catalog(required(p,"provider")?),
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
            let options=catalog(provider)?;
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
        "message.send"=>once(db,method,p,||ingress::send(db,p)),
        "work.control"=>once(db,method,p,||control::apply(db,root,p)),
        "media.stage"=>ingress::stage(db,p),
        "media.discard"=>{db.execute("DELETE FROM media WHERE id=? AND message_id=''",[required(p,"id")?])?;Ok(Value::Null)}
        "config.save"=>ensemble::save_config_with_draft(db,root,field(p,"member_id"),required(p,"rev")?,required(p,"text")?,field(p,"draft_id")),
        "notice.receipt"=>{
            let state=field(p,"receipt");
            ensure!(matches!(state,"visible"|"notified"),"通知状态无效");
            db.execute("UPDATE outbox SET state='acknowledged',receipt=? WHERE message_id=? AND receiver='human'",params![state,required(p,"message_id")?])?;
            Ok(Value::Null)
        }
        _=>bail!("未注册的本机操作")
    })?;
    if matches!(method, "work.control" | "message.send") {
        rt.cancel_invalid()?;
    }
    rt.notify();
    Ok(result)
}

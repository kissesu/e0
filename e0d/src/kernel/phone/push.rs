//! 桌面和手机原子领取同一个发件箱条目。锁屏、闲置或没有桌面时才向手机发送。
use super::*;
use axum::http::{Request, Uri};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD as B64};
use web_push_native::{
    Auth, WebPushBuilder,
    jwt_simple::algorithms::{ECDSAP256PublicKeyLike, ES256KeyPair},
    p256::PublicKey,
};

pub(super) fn init(db: &Connection) -> Result<()> {
    let empty: bool = db.query_row("SELECT vapid='' FROM phone_access", [], |r| r.get(0))?;
    if empty {
        db.execute(
            "UPDATE phone_access SET vapid=?",
            [B64.encode(ES256KeyPair::generate().to_bytes())],
        )?;
    }
    Ok(())
}
fn vapid(db: &Connection) -> Result<ES256KeyPair> {
    let raw: String = db.query_row("SELECT vapid FROM phone_access", [], |r| r.get(0))?;
    ES256KeyPair::from_bytes(&B64.decode(raw)?)
}
pub(super) fn settings(db: &Connection, device: &Value) -> Result<Value> {
    let key = vapid(db)?.public_key();
    let subscribed = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM phone_push WHERE device_id=?)",
        [field(device, "id")],
        |r| r.get::<_, bool>(0),
    )?;
    Ok(
        json!({"subscribed":subscribed,"vapid":B64.encode(key.public_key().to_bytes_uncompressed())}),
    )
}

fn target(endpoint: &str, key: &str, secret: &str) -> Result<WebPushBuilder> {
    let uri: Uri = endpoint.parse()?;
    let host = uri.host().context("缺少推送域名")?;
    ensure!(
        uri.scheme_str() == Some("https")
            && uri.authority().is_some_and(|a| a.as_str() == host)
            && host.ends_with(".push.apple.com")
            && host
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.')),
        "请使用 iPhone 主屏幕安装的网页订阅"
    );
    let pk = PublicKey::from_sec1_bytes(&B64.decode(key)?)
        .map_err(|_| anyhow::anyhow!("推送公钥无效"))?;
    let auth = Auth::try_from(B64.decode(secret)?.as_slice())?;
    Ok(WebPushBuilder::new(uri, pk, auth))
}
pub(super) fn subscribe(db: &Connection, device: &Value, p: &Value) -> Result<Value> {
    let endpoint = required(p, "endpoint")?;
    let key = required(&p["keys"], "p256dh")?;
    let secret = required(&p["keys"], "auth")?;
    target(endpoint, key, secret)?;
    db.execute("INSERT OR REPLACE INTO phone_push(endpoint,device_id,p256dh,auth,updated_at) VALUES(?,?,?,?,?)",
        params![endpoint,field(device,"id"),key,secret,now()])?;
    Ok(json!({"subscribed":true}))
}

fn pending(db: &Connection) -> Result<Vec<Value>> {
    query(db,"SELECT o.message_id,m.goal_id,m.member_id,m.text,o.kind FROM outbox o JOIN messages m ON m.id=o.message_id
        WHERE o.state='local' AND o.receiver='human' AND m.group_id='core' AND m.role IN ('host','core')
        AND (o.kind IN ('answer','reminder','failure') OR (o.kind='decision' AND EXISTS(SELECT 1 FROM decisions d
        WHERE d.message_id=m.id AND d.kind IN ('proposal','question') AND d.state='pending'))) ORDER BY o.rowid",[])
}

const SUBSCRIPTION:&str="SELECT s.endpoint,s.device_id,s.p256dh,s.auth FROM phone_push s JOIN phone_devices d ON d.id=s.device_id
    JOIN phone_access a ON d.host=a.host AND a.enabled=1 ORDER BY s.updated_at DESC,s.rowid DESC LIMIT 1";
pub(crate) fn desktop(rt: &Runtime, p: &Value) -> Result<Value> {
    let away = p["away"] == true;
    if p["away"].is_boolean() {
        rt.phone
            .desktop_until
            .store(if away { 0 } else { now() + 8000 }, Ordering::Release);
    }
    if p["pulse"] == true {
        return Ok(Value::Null);
    }
    rt.store.read(|db| {
        let mut rows=query(db,"SELECT 'model.egress' message_id,'' goal_id,warning text,'egress' kind FROM model_egress WHERE desktop=1",[])?;
        if !away || query(db,SUBSCRIPTION,[])?.is_empty(){rows.extend(pending(db)?)}
        Ok(json!(rows))
    })
}
fn payload(row: &Value) -> Value {
    if row["kind"] == "egress" {
        return json!({"title":"e0 · 模型请求暂停","body":row["text"]});
    }
    let sender = match field(row, "member_id") {
        "" | "host" => "e0",
        s => s,
    };
    let body = field(row, "text")
        .trim()
        .split_inclusive(['。', '！', '？', '!', '?', '\n'])
        .next()
        .unwrap_or("")
        .trim();
    let body = body.find(". ").map_or(body, |i| &body[..=i]);
    let title = sender.chars().take(24).collect::<String>();
    json!({"title":title,"body":body.chars().take(60-title.chars().count()).collect::<String>(),
        "message_id":row["message_id"],"goal_id":row["goal_id"]})
}

pub(super) fn deliver(store: &Store, site: &Site, away: bool) -> Result<()> {
    send_with(store, site, away, |request| {
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .max_redirects(0)
            .timeout_global(Some(Duration::from_secs(10)))
            .http_status_as_error(false)
            .build()
            .into();
        let response = agent
            .run(request)
            .map_err(|_| anyhow::anyhow!("无法连接手机推送服务"))?;
        Ok(response.status().as_u16())
    })
}
pub(super) fn send_with(
    store: &Store,
    site: &Site,
    away: bool,
    mut transport: impl FnMut(Request<Vec<u8>>) -> Result<u16>,
) -> Result<()> {
    let rows = store.read(|db| {
        if query(db, SUBSCRIPTION, [])?.is_empty() {
            return Ok(Vec::new());
        }
        // 出口中断独立于普通消息的前台分流，Mac 和手机分别只领一次。
        let mut rows=query(db,"SELECT 'model.egress' message_id,warning text,'egress' kind FROM model_egress WHERE phone=1",[])?;
        if away {rows.extend(pending(db)?)}
        Ok(rows)
    })?;
    for row in rows {
        let id = field(&row, "message_id");
        let claim=store.write(|db|{
            let Some(sub)=query(db,SUBSCRIPTION,[])?.pop() else{return Ok(None)};
            let builder=target(field(&sub,"endpoint"),field(&sub,"p256dh"),field(&sub,"auth"))?;
            let request=builder.with_vapid(&vapid(db)?,&site.origin()).build(serde_json::to_vec(&payload(&row))?)
                .map_err(|_|anyhow::anyhow!("无法加密手机提醒"))?;
            let claimed=if row["kind"]=="egress" {
                db.execute("UPDATE model_egress SET phone=0 WHERE phone=1 AND warning=?",[field(&row,"text")])?
            }else{db.execute("UPDATE outbox SET state='sending',receipt='push' WHERE message_id=? AND receiver='human' AND state='local'",[id])?};
            Ok((claimed==1).then_some((request,sub)))
        })?;
        let Some((request, sub)) = claim else {
            continue;
        };
        let status = transport(request);
        let ok = matches!(status, Ok(200..=299));
        store.write(|db| {
            if matches!(status, Ok(404 | 410)) {
                db.execute(
                    "DELETE FROM phone_push WHERE endpoint=? AND device_id=?",
                    params![field(&sub, "endpoint"), field(&sub, "device_id")],
                )?;
            }
            db.execute(
                "UPDATE outbox SET state=? WHERE message_id=? AND state='sending'",
                params![if ok { "acknowledged" } else { "failed" }, id],
            )?;
            event(
                db,
                if ok {
                    "phone.pushed"
                } else {
                    "phone.push_failed"
                },
                "",
                "",
                json!({"message_id":id,"device_id":sub["device_id"],"status":status.as_ref().ok()}),
            )?;
            Ok(())
        })?;
        ensure!(ok, "手机提醒未送达，请检查网络和订阅状态");
    }
    Ok(())
}

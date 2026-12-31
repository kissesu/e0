//! 公网入口是具名的手机操作，无通用 RPC、目录服务或本地连接转发。
use super::*;
use axum::{
    Json, Router,
    body::{Body, Bytes, to_bytes},
    extract::State,
    http::{HeaderMap, Request, StatusCode, header::*},
    response::{IntoResponse, Response},
};
use serde::Deserialize;
use std::sync::Weak;
use tokio::sync::oneshot;

#[derive(Clone)]
pub(super) struct App {
    pub rt: Weak<Runtime>,
    pub site: Site,
    pub auth: Arc<auth::Auth>,
    pub sleeping: Arc<std::sync::atomic::AtomicBool>,
}
pub(super) fn start(listener: UnixListener, app: App) -> Result<oneshot::Sender<()>> {
    listener.set_nonblocking(true)?;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .max_blocking_threads(12)
        .build()?;
    let (stop, closed) = oneshot::channel();
    let socket = {
        let _guard = runtime.enter();
        tokio::net::UnixListener::from_std(listener)?
    };
    thread::Builder::new().name("e0-phone".into()).spawn(move||{
        runtime.block_on(async {
            let router=Router::new().fallback(handle).with_state(app);
            tokio::select! {
                _ = closed=>(),
                result=axum::serve(socket,router)=>if result.is_err(){eprintln!("手机入口监听失败")},
            }
        });
    })?;
    Ok(stop)
}

fn cookie<'a>(headers: &'a HeaderMap, name: &str) -> &'a str {
    headers
        .get(COOKIE)
        .and_then(|h| h.to_str().ok())
        .unwrap_or("")
        .split(';')
        .find_map(|s| s.trim().strip_prefix(name))
        .unwrap_or("")
}
fn with_cookie(mut res: Response, key: &str, token: &str, seconds: i64) -> Response {
    res.headers_mut().append(
        SET_COOKIE,
        format!(
            "__Host-e0-{key}={token}; Max-Age={seconds}; Path=/; Secure; HttpOnly; SameSite=Strict"
        )
        .parse()
        .unwrap(),
    );
    res
}
fn html(text: String, nonce: &str) -> Response {
    let csp = format!(
        "default-src 'none'; script-src 'self' 'nonce-{nonce}'; style-src 'self' 'unsafe-inline'; connect-src 'self'; img-src 'self' data: blob:; manifest-src 'self'; worker-src 'self'; frame-ancestors 'none'; base-uri 'none'; form-action 'none'"
    );
    (
        [
            (CONTENT_TYPE, "text/html; charset=utf-8"),
            (CONTENT_SECURITY_POLICY, &csp),
        ],
        text,
    )
        .into_response()
}

fn login(app: &App) -> Response {
    let gate = app.auth.issue();
    with_cookie(
        html(
            include_str!("login.html").replace("GATE_VALUE", &gate),
            &gate,
        ),
        "gate",
        &gate,
        auth::WINDOW,
    )
}

fn asset(path: &str, csrf: &str) -> Result<Response> {
    let exe = std::env::current_exe()?;
    let dist = match crate::supervise::packaged(&exe) {
        Some(app) => app.join("Contents/Resources/app/dist"),
        None => Path::new(env!("CARGO_MANIFEST_DIR")).join("../desktop/dist"),
    };
    let files: Value = serde_json::from_slice(&std::fs::read(dist.join("phone-assets.json"))?)?;
    if path == "/" {
        let mut page = include_str!("index.html").replace("CSRF_VALUE", csrf);
        for field in [
            "script",
            "style",
            "icon",
            "background",
            "manifest",
            "worker",
        ] {
            page = page.replace(
                &format!("PHONE_{}", field.to_uppercase()),
                required(&files, field)?,
            )
        }
        let mut preload = String::new();
        for name in files["preload"].as_array().context("缺少预加载列表")? {
            preload.push_str(&format!(
                r#"<link rel="modulepreload" href="/{}">"#,
                name.as_str().context("预加载脚本无效")?
            ));
        }
        return Ok(html(page.replace("PHONE_PRELOAD", &preload), csrf));
    }
    let name = path.trim_start_matches('/');
    if !files["files"]
        .as_array()
        .is_some_and(|list| list.iter().any(|n| n == name))
    {
        return Ok(StatusCode::NOT_FOUND.into_response());
    }
    let kind = match name.rsplit('.').next().unwrap_or("") {
        "js" => "text/javascript",
        "css" => "text/css",
        "png" => "image/png",
        "jpg" => "image/jpeg",
        "webmanifest" => "application/manifest+json",
        _ => return Ok(StatusCode::NOT_FOUND.into_response()),
    };
    Ok((
        [
            (CONTENT_TYPE, kind),
            (CACHE_CONTROL, "public, max-age=31536000, immutable"),
        ],
        std::fs::read(dist.join("phone").join(name))?,
    )
        .into_response())
}

async fn handle(State(app): State<App>, request: Request<Body>) -> Response {
    let mut response = exchange(app, request)
        .await
        .unwrap_or_else(|status| status.into_response());
    let headers = response.headers_mut();
    headers
        .entry(CACHE_CONTROL)
        .or_insert("no-store".parse().unwrap());
    headers.insert(REFERRER_POLICY, "no-referrer".parse().unwrap());
    headers.insert(X_CONTENT_TYPE_OPTIONS, "nosniff".parse().unwrap());
    headers.insert(X_FRAME_OPTIONS, "DENY".parse().unwrap());
    response
}

// 先订阅再查游标，跨过查询与等待之间的写入。只有可见内容变化才结束长轮询。
// 在同一响应中送回类别与补读的字段，服务器内部跳过的序号不会提前交给手机。
async fn changes(rt: &Runtime, app: &App, p: &Value, mut cursor: i64) -> Result<Value> {
    let until = tokio::time::Instant::now() + Duration::from_secs(22);
    loop {
        let notified = rt.phone.changed.notified();
        if app.sleeping.load(Ordering::Acquire) {
            return Ok(json!({"unavailable":"sleep"}));
        }
        if rt.stopping.load(Ordering::Acquire) {
            return Ok(json!({"unavailable":"stopped"}));
        }
        let (first,messages):(Option<i64>,bool)=rt.store.read(|db|Ok(db.query_row(
            "SELECT (SELECT at FROM events WHERE seq>?1 ORDER BY seq LIMIT 1),
             ?2 AND EXISTS(SELECT 1 FROM messages WHERE goal_id=?3 AND group_id='core' AND seq>?4 AND role IN ('human','core','host'))",
             params![cursor,p["live"]!=true,field(p,"goal_id"),p["after"].as_i64().unwrap_or(0)],|r|Ok((r.get(0)?,r.get(1)?)))?))?;
        if first.is_some() || messages {
            // 从批次首条事件算起，已经在路上或断线期间经过的时间不重复等。
            let elapsed = first.map_or(0, |at| now().saturating_sub(at).clamp(0, 500));
            tokio::time::sleep(Duration::from_millis((500 - elapsed) as u64)).await;
            let data = rt
                .store
                .read(|db| crate::view::phone_delta(db, p, Some(cursor)))?;
            if data["changed"] != json!([]) {
                return Ok(data);
            }
            cursor = data["cursor"].as_i64().unwrap();
            if tokio::time::Instant::now() < until {
                continue;
            }
        } else if tokio::time::timeout_at(until, notified).await.is_ok() {
            continue;
        }
        return Ok(json!({"cursor":cursor,"changed":[]}));
    }
}

async fn exchange(app: App, req: Request<Body>) -> Result<Response, StatusCode> {
    let (parts, body) = req.into_parts();
    let headers = parts.headers;
    if headers.get(HOST).and_then(|v| v.to_str().ok()) != Some(&app.site.origin()[8..]) {
        return Err(StatusCode::NOT_FOUND);
    }
    let rt = app.rt.upgrade().ok_or(StatusCode::SERVICE_UNAVAILABLE)?;
    if rt.stopping.load(Ordering::Acquire) {
        return Err(StatusCode::SERVICE_UNAVAILABLE);
    }
    let path = parts.uri.path().to_owned();
    // 只有本次构建列出的带指纹资源可以在会话之外取得。这里既不查库也不续期。
    if parts.method == "GET" && path != "/" && path != "/pair" {
        return asset(&path, "").map_err(|_| StatusCode::INTERNAL_SERVER_ERROR);
    }
    let gate = cookie(&headers, "__Host-e0-gate=");
    let token = cookie(&headers, "__Host-e0-session=").to_owned();
    let csrf = sha(format!("e0.csrf.{token}"));
    if parts.method == "GET" && (path == "/pair" || (path == "/" && token.is_empty())) {
        return Ok(login(&app));
    }
    let pairing = matches!(path.as_str(), "/pair/start" | "/pair/finish");
    let public = pairing || path == "/login";
    if !public {
        if token.is_empty()
            || rt
                .store
                .read(|db| auth::session(db, &app.site, &token))
                .is_err()
        {
            if parts.method == "GET" && path == "/" {
                return Ok(login(&app));
            }
            return Err(StatusCode::UNAUTHORIZED);
        }
        if parts.method == "GET" {
            let res = asset(&path, &csrf).map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
            if !res.status().is_success() {
                return Ok(res);
            }
            rt.store
                .write(|db| extend(db, &token))
                .map_err(|_| StatusCode::UNAUTHORIZED)?;
            return Ok(with_cookie(res, "session", &token, auth::LIFE));
        }
    }
    let expected = if public { gate } else { &csrf };
    if parts.method != "POST"
        || expected.is_empty()
        || headers.get(ORIGIN).and_then(|h| h.to_str().ok()) != Some(&app.site.origin())
        || headers.get("x-e0-csrf").and_then(|h| h.to_str().ok()) != Some(expected)
        || headers
            .get(CONTENT_TYPE)
            .is_none_or(|v| v != "application/json")
    {
        return Err(StatusCode::FORBIDDEN);
    }
    let limit = if path == "/api/send" {
        46 * 1024 * 1024
    } else {
        128 * 1024
    };
    let bytes = tokio::time::timeout(Duration::from_secs(45), to_bytes(body, limit))
        .await
        .map_err(|_| StatusCode::REQUEST_TIMEOUT)?
        .map_err(|_| StatusCode::PAYLOAD_TOO_LARGE)?;
    if path == "/api/changes" {
        let p: Value = serde_json::from_slice(&bytes).map_err(|_| StatusCode::BAD_REQUEST)?;
        let cursor = p["cursor"].as_i64().ok_or(StatusCode::BAD_REQUEST)?;
        // 长连接只在页面内容改变时交回 JSON。空白行既可保活也允许 fetch 监测掉线，
        // 没有内容变化时不需要定期重发页面状态、摘要和游标。
        let seconds = rt
            .store
            .read(|db| {
                Ok(db.query_row(
                    "SELECT (expires-?)/1000 FROM phone_sessions WHERE token=?",
                    params![now(), sha(&token)],
                    |r| r.get::<_, i64>(0),
                )?)
            })
            .map_err(|_| StatusCode::UNAUTHORIZED)?;
        let extend_session = seconds < auth::LIFE - 60;
        if extend_session {
            rt.store
                .write(|db| extend(db, &token))
                .map_err(|_| StatusCode::UNAUTHORIZED)?;
        }
        let mut response = if p["refresh"] == true {
            Json(
                rt.store
                    .read(|db| crate::view::phone_delta(db, &p, None))
                    .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?,
            )
            .into_response()
        } else {
            let state = Some((app, p, cursor, token.clone()));
            let stream = futures_util::stream::unfold(state, |state| async move {
                let (app, p, cursor, token) = state?;
                let rt = app.rt.upgrade()?;
                let data = changes(&rt, &app, &p, cursor).await;
                // 等待期间本机可能撤销这台设备。每次向手机写入前都重新核对。
                let data = if rt
                    .store
                    .read(|db| auth::session(db, &app.site, &token))
                    .is_err()
                {
                    json!({"unavailable":"revoked"})
                } else {
                    data.unwrap_or_else(|_| json!({"unavailable":"stopped"}))
                };
                if data["changed"] == json!([]) {
                    let next = data["cursor"].as_i64()?;
                    Some((
                        Ok::<_, std::convert::Infallible>(Bytes::from_static(b"\n")),
                        Some((app, p, next, token)),
                    ))
                } else {
                    Some((Ok(Bytes::from(data.to_string())), None))
                }
            });
            (
                [(CONTENT_TYPE, "application/json")],
                Body::from_stream(stream),
            )
                .into_response()
        };
        if extend_session {
            response = with_cookie(response, "session", &token, auth::LIFE);
        }
        return Ok(response);
    }
    let gate = gate.to_owned();
    tokio::task::spawn_blocking(move||{
        if public {
            let op=if pairing {"pair"} else {"login"};
            let p:Value=serde_json::from_slice(&bytes).map_err(|_|StatusCode::BAD_REQUEST)?;
            let result=rt.store.write(|db|{
                if pairing && !app.auth.available(&path,&gate,&p) {
                    return Ok(Ok(StatusCode::CONFLICT.into_response()))
                }
                auth::attempt(db,op,||{
                    let (data,session)=if pairing{
                        app.auth.pair(db,&app.site,&path,&gate,&p)?
                    }else{
                        (json!({"ok":true}),Some(app.auth.login(db,&app.site,&gate,&p)?))
                    };
                    let response=Json(data).into_response();
                    Ok(if let Some(token)=session{
                        with_cookie(with_cookie(response,"gate","",0),"session",&token,auth::LIFE)
                    }else{response})
                })
            }).map_err(|_|StatusCode::INTERNAL_SERVER_ERROR)?;
            return match result{
                Ok(response)=>Ok(response),
                Err(retry)=>Ok((StatusCode::TOO_MANY_REQUESTS,[(RETRY_AFTER,(((retry-now()).max(1)+999)/1000).to_string())]).into_response())
            }
        }
        let p:Value=serde_json::from_slice(&bytes).map_err(|_|StatusCode::BAD_REQUEST)?;
        if !matches!(path.as_str(),"/api/view"|"/api/phone"|"/api/review"|"/api/image"|"/api/send"|"/api/control"|"/api/reject"|"/api/confirm"|"/api/revoke"|"/api/subscribe"){
            return Err(StatusCode::NOT_FOUND)
        }
        let read=matches!(path.as_str(),"/api/view"|"/api/phone"|"/api/review"|"/api/image");
        let operation=|db:&Connection|{
            let device=auth::session(db,&app.site,&token)?;
            if !read {extend(db,&token)?}
            let root=&rt.store.root;
            match path.as_str(){
                "/api/view"=>crate::view::phone(db,&p),
                "/api/phone"=>push::settings(db,&device),
                "/api/review"=>auth::review(db,&device,&p),
                "/api/image"=>{
                    let id=required(&p,"id")?;
                    ensure!(db.query_row("SELECT EXISTS(SELECT 1 FROM media b JOIN messages m ON m.id=b.message_id WHERE b.id=? AND m.group_id='core' AND b.type LIKE 'image/%')",[id],|r|r.get::<_,bool>(0))?,"仅可查看对话图片");
                    ingress::media(db,id)
                }
                "/api/send"=>once(db,"phone.send",&p,||send(db,&p)),
                "/api/control"=>once(db,"phone.control",&p,||control(db,root,&p)),
                "/api/reject"=>{
                    let id=required(&p,"id")?;
                    let decision=&approval::detail(db,id)?["change"]["decision"];
                    let result=approval::request(db,root,"approval.reject",&json!({"id":id}))?;
                    // 由对话卡转来的授权与原提议是同一次决定，点不采纳时一起结清。
                    if let Some(item)=decision["id"].as_str()
                        && db.query_row("SELECT EXISTS(SELECT 1 FROM decisions WHERE id=? AND state='pending' AND rev=?)",
                            params![item,decision["rev"]],|r|r.get::<_,bool>(0))? {
                        crate::control::apply(db,root,&json!({"action":"reject","id":item,"rev":decision["rev"]}))?;
                    }
                    Ok(result)
                }
                "/api/confirm"=>app.auth.approve(db,root,&device,&p),
                "/api/revoke"=>auth::revoke(db,field(&device,"id")),
                "/api/subscribe"=>push::subscribe(db,&device,&p),
                _=>unreachable!()
            }
        };
        let result=if read {rt.store.read(operation)}else{rt.store.write(operation)}.map_err(|_|StatusCode::CONFLICT)?;
        if read {rt.store.write(|db|extend(db,&token)).map_err(|_|StatusCode::UNAUTHORIZED)?;}
        if matches!(path.as_str(),"/api/send"|"/api/control"|"/api/reject"|"/api/confirm"|"/api/revoke") {
            rt.cancel_invalid().map_err(|_|StatusCode::SERVICE_UNAVAILABLE)?;
            rt.notify();
        }
        Ok(with_cookie(Json(result).into_response(),"session",&token,if path=="/api/revoke"{0}else{auth::LIFE}))
    }).await.map_err(|_|StatusCode::INTERNAL_SERVER_ERROR)?
}

fn extend(db: &Connection, token: &str) -> Result<()> {
    ensure!(
        db.execute(
            "UPDATE phone_sessions SET expires=? WHERE token=? AND expires>?",
            params![now() + auth::LIFE * 1000, sha(token), now()]
        )? == 1,
        "登录已过期"
    );
    Ok(())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Send {
    request_id: String,
    goal_id: String,
    text: String,
    #[serde(default)]
    reply_to: String,
    #[serde(default)]
    task_id: String,
    #[serde(default)]
    images: Vec<Value>,
}
fn send(db: &Connection, p: &Value) -> Result<Value> {
    let input: Send = serde_json::from_value(p.clone())?;
    ensure!(input.images.len() <= 6, "每次最多 6 张图片");
    let mut ids = Vec::new();
    for image in input.images {
        let ty = required(&image, "type")?;
        ensure!(ty.starts_with("image/"), "只支持图片");
        let file = ingress::stage(
            db,
            &json!({"name":image["name"],"type":ty,"data":image["data"]}),
        )?;
        ids.push(file["id"].clone());
    }
    let mut data = json!({"request_id":input.request_id,"goal_id":input.goal_id,"text":input.text,"reply_to":input.reply_to,"media":ids});
    if !input.task_id.is_empty() {
        let original = one(
            db,
            "SELECT task_id FROM messages WHERE id=? AND goal_id=? AND group_id='core'",
            params![input.reply_to, input.goal_id],
        )?;
        ensure!(original["task_id"] == input.task_id, "引用与任务不一致");
        data["task_id"] = original["task_id"].clone();
    }
    ingress::send(db, &data)
}
fn control(db: &Connection, root: &Path, p: &Value) -> Result<Value> {
    ensure!(
        matches!(
            field(p, "action"),
            "pause" | "resume" | "terminate" | "review" | "approve" | "reject" | "require_work"
        ) && p.as_object().is_some_and(|o| o.keys().all(|k| matches!(
            k.as_str(),
            "request_id" | "id" | "rev" | "action" | "reason"
        ))),
        "手机上不支持这项操作"
    );
    if p["action"] == "review" {
        // 「去确认」只生成待签内容。单独改目标、收窄授权也先看差异，不能在打开页面时就采纳。
        let input = json!({"action":"approve","id":required(p,"id")?,"rev":p["rev"]});
        return Ok(approval::control_request(db, root, &input)?.unwrap_or(json!({"pending":false})));
    }
    crate::control::apply(
        db,
        root,
        &json!({"id":required(p,"id")?,"rev":p["rev"],"action":p["action"],"reason":field(p,"reason")}),
    )
}

#[test]
fn phone_promotes_only_the_current_ordinary_answer() -> Result<()> {
    use crate::{ensemble, queue, view};
    let tmp = tempfile::tempdir()?;
    let store = Store::create(tmp.path())?;
    store.write(|db| {
        ensemble::init(db, &store.root)?;
        let input = send(
            db,
            &json!({"request_id":"手机提问","text":"能否核对","goal_id":""}),
        )?;
        let task = field(&input, "task_id");
        let job: String =
            db.query_row("SELECT id FROM jobs WHERE task_id=?", [task], |r| r.get(0))?;
        ensemble::capture(db, &store.root, task)?;
        let claim = queue::claim(db, &job, false)?;
        let attempt = field(&claim, "attempt_id");
        queue::begin(db, &job, attempt)?;
        assert!(queue::returned(db, &job, attempt, "可以")?);
        let reply = message(db, task, "co-1", "answer", "可以", json!({}))?;
        assert!(queue::delivered(db, &job, attempt)?);
        let before = view::phone(db, &json!({}))?;
        assert_eq!(before["tasks"][0]["work_mode"], "question");
        assert_eq!(before["tasks"][0]["work_remaining"], 0);
        assert_eq!(before["tasks"][0]["can_require_work"], 1);
        let request = |id: &str| {
            control(
                db,
                &store.root,
                &json!({"action":"require_work","id":id,"request_id":"手机改派"}),
            )
        };
        assert!(request(field(&input, "message_id")).is_err());
        db.execute("UPDATE tasks SET state='stopped' WHERE id=?", [task])?;
        assert!(request(&reply).is_err());
        db.execute("UPDATE tasks SET state='done' WHERE id=?", [task])?;
        request(&reply)?;
        request(&reply)?;
        let after = view::phone_delta(
            db,
            &json!({"after":before["messages"][1]["seq"]}),
            before["cursor"].as_i64(),
        )?;
        assert_eq!(after["tasks"][0]["work_mode"], "planning");
        assert_eq!(after["tasks"][0]["can_require_work"], 0);
        assert_eq!(after["tasks"][0]["work_remaining"], 1);
        assert_eq!(
            db.query_row(
                "SELECT count(*) FROM jobs WHERE kind='work_plan'",
                [],
                |r| r.get::<_, i64>(0)
            )?,
            1
        );
        Ok(())
    })
}

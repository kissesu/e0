//! 只有扫码时的一次登记和无用户名登录可以在会话前进行。密钥、来源及挑战值由宿主选定。
use super::*;
use base64::{
    Engine,
    engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD as B64},
};
use rand_core::{OsRng, RngCore};
use std::collections::VecDeque;
use webauthn_rs_core::{
    WebauthnCore,
    proto::{
        AuthenticationState, COSEAlgorithm, Credential, PublicKeyCredential,
        RegisterPublicKeyCredential, RegistrationState, UserVerificationPolicy,
    },
};

pub(super) const LIFE: i64 = 30 * 86400;
const WINDOW: i64 = 120_000;
pub(super) fn random() -> String {
    let mut bytes = [0; 32];
    OsRng.fill_bytes(&mut bytes);
    B64.encode(bytes)
}

pub(super) struct Auth {
    web: WebauthnCore,
    // 只保留在两分钟内打开过登录页的浏览器挑战，不把凭据列表发到公网。
    gates: Mutex<VecDeque<(String, i64)>>,
    pub pair: Mutex<Option<Pair>>,
}

pub(super) struct Pair {
    pub expires: i64,
    token: String,
    id: String,
    gate: String,
    name: String,
    registration: Option<RegistrationState>,
    credential: Option<Credential>,
    enable_only: bool,
    pub done: bool,
}

impl Pair {
    pub fn new(enable_only: bool) -> Self {
        Self {
            expires: now() + WINDOW,
            token: random(),
            id: id("PHONE"),
            gate: String::new(),
            name: String::new(),
            registration: None,
            credential: None,
            enable_only,
            done: false,
        }
    }
    pub fn active(&self) -> bool {
        !self.done && self.expires > now()
    }
    fn payload(&self, db: &Connection, site: &Site) -> Result<String> {
        ensure!(
            self.active() && (self.enable_only || self.credential.is_some()),
            "配对已失效或还没收到手机公钥"
        );
        let key = one(
            db,
            "SELECT dataset,approval_key.generation FROM settings CROSS JOIN approval_key",
            [],
        )?;
        let credential = self.credential.as_ref().map(|c| (&c.cred_id, &c.cred));
        Ok(STANDARD.encode(serde_json::to_vec(&(
            "e0.phone.v1",
            key,
            site.origin(),
            site.local,
            &self.id,
            &self.token,
            self.expires,
            &self.name,
            credential,
        ))?))
    }
    pub fn summary(&self, db: &Connection, site: &Site) -> Result<Value> {
        if !self.active() {
            return Ok(Value::Null);
        }
        let mut info = json!({"id":self.id,"expires":self.expires,"enable_only":self.enable_only});
        if self.credential.is_some() || self.enable_only {
            info["name"] = json!(self.name);
            info["code"] = json!(self.code(db, site)?);
        } else if self.gate.is_empty() {
            let url = format!("{}/#pair={}", site.origin(), self.token);
            let svg = qrcode::QrCode::new(url.as_bytes())?
                .render::<qrcode::render::svg::Color>()
                .min_dimensions(216, 216)
                .build();
            info["qr"] = json!(format!(
                "data:image/svg+xml;base64,{}",
                STANDARD.encode(svg)
            ));
        }
        Ok(info)
    }
    fn code(&self, db: &Connection, site: &Site) -> Result<String> {
        let digest = sha(self.payload(db, site)?);
        Ok(format!(
            "{:06}",
            u64::from_str_radix(&digest[..12], 16)? % 1_000_000
        ))
    }
    pub fn signing(&self, db: &Connection, site: &Site, p: &Value) -> Result<Value> {
        ensure!(
            p["id"] == self.id && p["code"] == self.code(db, site)? && p["name"] == self.name,
            "设备名或核对码不一致"
        );
        let key = one(db, "SELECT public_key FROM approval_key", [])?;
        Ok(json!({"payload":self.payload(db,site)?,"public_key":required(&key,"public_key")?}))
    }
    pub fn confirm(&self, db: &Connection, site: &Site, p: &Value) -> Result<()> {
        let signing = self.signing(db, site, p)?;
        approval::verify(
            required(&signing, "public_key")?,
            required(&signing, "payload")?,
            required(p, "signature")?,
        )?;
        if let Some(c) = &self.credential {
            db.execute("INSERT INTO phone_devices(id,name,host,credential_id,credential,created_at) VALUES(?,?,?,?,?,?)",
                params![self.id,self.name,site.host,B64.encode(&c.cred_id),serde_json::to_string(c)?,now()])?;
            event(
                db,
                "phone.registered",
                "",
                "human",
                json!({"device_id":self.id,"name":self.name,"fingerprint":sha(serde_json::to_vec(&c.cred)?)}),
            )?;
        } else {
            ensure!(
                db.query_row(
                    "SELECT EXISTS(SELECT 1 FROM phone_devices WHERE host=?)",
                    [&site.host],
                    |row| row.get::<_, bool>(0)
                )?,
                "请先登记新手机"
            );
        }
        ensure!(db.execute("UPDATE phone_access SET enabled=1 WHERE published=1 AND host=? AND port=? AND local_port=?",
            params![site.host,site.port,site.local])?==1,"发布地址有变化");
        event(
            db,
            "phone.enabled",
            "",
            "human",
            json!({"host":site.host,"port":site.port}),
        )?;
        Ok(())
    }
}

impl Auth {
    pub fn new(site: &Site) -> Result<Self> {
        let web = WebauthnCore::new_unsafe_experts_only(
            "e0",
            &site.host,
            vec![site.origin().parse()?],
            Duration::from_secs(90),
            Some(false),
            Some(false),
        );
        Ok(Self {
            web,
            gates: Mutex::default(),
            pair: Mutex::default(),
        })
    }
    pub fn issue(&self) -> String {
        let mut gates = self.gates.lock().unwrap();
        let token = random();
        if gates.len() >= 512 {
            gates.pop_front();
        }
        gates.push_back((token.clone(), now() + WINDOW));
        token
    }
    pub fn consume(&self, token: &str) -> Result<()> {
        let mut gates = self.gates.lock().unwrap();
        let index = gates
            .iter()
            .position(|(n, t)| n == token && *t > now())
            .context("登录挑战失效")?;
        gates.remove(index);
        Ok(())
    }
    pub fn pair_open(&self, op: &str, gate: &str) -> bool {
        self.pair.lock().unwrap().as_ref().is_some_and(|pair| {
            !pair.enable_only
                && pair.expires > now()
                && (!pair.done || (op == "/pair/status" && pair.gate == gate))
        })
    }
    pub fn pair(
        &self,
        db: &Connection,
        site: &Site,
        op: &str,
        gate: &str,
        p: &Value,
    ) -> Result<Value> {
        let mut pending = self.pair.lock().unwrap();
        let pair = pending.as_mut().context("未开启配对")?;
        ensure!(!pair.enable_only && pair.expires > now(), "配对已过期");
        if op == "/pair/status" {
            ensure!(
                !gate.is_empty() && pair.gate == gate && pair.credential.is_some(),
                "不是这次配对"
            );
            return Ok(json!({"done":pair.done}));
        }
        ensure!(!pair.done, "配对已使用");
        if op == "/pair/start" {
            ensure!(
                pair.token == required(p, "token")? && pair.gate.is_empty(),
                "配对码无效"
            );
            self.consume(gate)?;
            let name = required(p, "name")?.trim();
            ensure!(
                !name.is_empty()
                    && name.chars().count() <= 36
                    && !name.chars().any(char::is_control),
                "设备名无效"
            );
            let builder = self
                .web
                .new_challenge_register_builder(pair.id.as_bytes(), name, name)?
                .credential_algorithms(vec![COSEAlgorithm::ES256])
                .user_verification_policy(UserVerificationPolicy::Required)
                .require_resident_key(true);
            let (challenge, state) = self.web.generate_challenge_register(builder)?;
            pair.registration = Some(state);
            pair.gate = gate.into();
            pair.name = name.into();
            return Ok(serde_json::to_value(challenge)?);
        }
        ensure!(
            op == "/pair/finish" && !gate.is_empty() && pair.gate == gate,
            "配对不符"
        );
        let state = pair.registration.take().context("配对码已使用")?;
        let reply: RegisterPublicKeyCredential = serde_json::from_value(p["credential"].clone())?;
        let credential = self.web.register_credential(&reply, &state, None)?;
        ensure!(
            credential.user_verified
                && credential.cred_id == reply.raw_id
                && reply.type_ == "public-key",
            "未完成用户验证"
        );
        pair.credential = Some(credential);
        Ok(json!({"code":pair.code(db,site)?,"name":pair.name}))
    }

    fn verify(&self, device: &Value, challenge: &str, input: &Value, login: bool) -> Result<()> {
        let reply: PublicKeyCredential = serde_json::from_value(input.clone())?;
        let credential: Credential = serde_json::from_str(required(device, "credential")?)?;
        let handle = reply.get_user_unique_id();
        ensure!(
            reply.type_ == "public-key"
                && (!login || handle.is_some())
                && handle.is_none_or(|h| h == field(device, "id").as_bytes()),
            "凭据与设备不符"
        );
        // 保留库的来源、RP、签名、UP 和 UV 检查。挑战只取自宿主签发的登录随机数或原提议。
        let state: AuthenticationState = serde_json::from_value(json!({"credentials":[],
            "policy":UserVerificationPolicy::Required,"challenge":challenge,"appid":null,
            "allow_backup_eligible_upgrade":false}))?;
        let result = self
            .web
            .authenticate_single_credential(&reply, &state, &credential)?;
        ensure!(result.user_verified(), "未完成用户验证");
        Ok(())
    }
    pub fn login(&self, db: &Connection, site: &Site, gate: &str, p: &Value) -> Result<String> {
        self.consume(gate)?;
        let input = &p["credential"];
        let device = one(
            db,
            "SELECT d.id,d.credential FROM phone_devices d JOIN phone_access a ON a.host=d.host
            WHERE d.credential_id=? AND d.host=? AND a.enabled=1",
            params![required(input, "rawId")?, site.host],
        )?;
        self.verify(&device, gate, input, true)?;
        let token = random();
        db.execute("DELETE FROM phone_sessions WHERE expires<=?", [now()])?;
        db.execute(
            "INSERT INTO phone_sessions(token,device_id,expires) VALUES(?,?,?)",
            params![sha(&token), field(&device, "id"), now() + LIFE * 1000],
        )?;
        event(
            db,
            "phone.login",
            "",
            "human",
            json!({"device_id":device["id"]}),
        )?;
        Ok(token)
    }
    pub fn approve(
        &self,
        db: &Connection,
        root: &Path,
        device: &Value,
        p: &Value,
    ) -> Result<Value> {
        let row = approval::detail(db, required(p, "id")?)?;
        ensure!(row["digest"] == p["digest"], "提议内容有变化");
        self.verify(device, &challenge(&row)?, &p["credential"], false)?;
        approval::apply_signed(
            db,
            root,
            &row,
            Some((required(device, "id")?, required(device, "name")?)),
        )
    }
}
fn challenge(row: &Value) -> Result<String> {
    Ok(B64.encode(STANDARD.decode(required(row, "payload")?)?))
}
pub(super) fn review(db: &Connection, device: &Value, p: &Value) -> Result<Value> {
    let row = approval::detail(db, required(p, "id")?)?;
    Ok(
        json!({"id":row["id"],"kind":row["kind"],"author":row["author"],"reason":row["reason"],
        "change":row["change"],"digest":row["digest"],"challenge":challenge(&row)?,"credential_id":device["credential_id"]}),
    )
}
pub(super) fn session(db: &Connection, site: &Site, token: &str) -> Result<Value> {
    ensure!(!token.is_empty(), "请登录");
    one(db,"SELECT d.id,d.name,d.credential_id,d.credential FROM phone_sessions s JOIN phone_devices d ON d.id=s.device_id
        JOIN phone_access a ON a.host=d.host AND a.enabled=1 WHERE s.token=? AND s.expires>? AND a.host=? AND a.port=?",
        params![sha(token),now(),site.host,site.port])
}
pub(super) fn revoke(db: &Connection, id: &str) -> Result<Value> {
    ensure!(
        db.execute("DELETE FROM phone_devices WHERE id=?", [id])? == 1,
        "设备已撤销"
    );
    event(db, "phone.revoked", "", "human", json!({"device_id":id}))?;
    Ok(json!({"revoked":true}))
}

// 失败和被限速也提交审计，但不能把失败请求中的写入一起提交。
pub(super) fn attempt<T>(
    db: &Connection,
    action: &str,
    op: impl FnOnce() -> Result<T>,
) -> Result<Result<T, i64>> {
    let limited: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM phone_limits WHERE action=? AND retry_at>?)",
        params![action, now()],
        |r| r.get(0),
    )?;
    if !limited {
        db.execute_batch("SAVEPOINT authentication")?;
        if let Ok(output) = op() {
            db.execute("DELETE FROM phone_limits WHERE action=?", [action])?;
            db.execute_batch("RELEASE authentication")?;
            return Ok(Ok(output));
        }
        db.execute_batch("ROLLBACK TO authentication; RELEASE authentication")?;
        db.execute("INSERT INTO phone_limits(action,failures,retry_at) VALUES(?1,1,?2+1000)
            ON CONFLICT(action) DO UPDATE SET failures=failures+1,retry_at=?2+min(60000,1000 << min(failures,6))",
            params![action,now()])?;
    }
    let retry: i64 = db.query_row(
        "SELECT retry_at FROM phone_limits WHERE action=?",
        [action],
        |r| r.get(0),
    )?;
    event(
        db,
        "phone.auth_failed",
        "",
        "",
        json!({"action":action,"limited":limited,"retry_at":retry}),
    )?;
    Ok(Err(retry))
}

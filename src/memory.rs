use super::*;

// 恢复时缺少可信的遗忘记录，隐私库用这个前缀的世代占位。记忆一直隔离，不开放检索、收录和注入。
pub const HELD: &str = "isolated-";
const HOLDING: &str = "这份数据恢复时缺少遗忘记录，项目记忆保持隔离。任务、讨论和草稿不受影响";
pub fn held(privacy: &Db, instance: &str) -> Result<bool> {
    let lineage: Option<String> = privacy
        .query_row(
            "select lineage from privacy_root where instance_id=?",
            [instance],
            |r| r.get(0),
        )
        .optional()?;
    Ok(lineage.is_some_and(|v| v.starts_with(HELD)))
}

pub fn initialize(db: &Db, p: &str) -> Result<()> {
    db.execute(
        "insert into memory_partition select ?1,instance_id,?1,null,null,null from root",
        [p],
    )?;
    db.execute(
        "insert into memory_policy values(?1,1,1,1,null,0,'local')",
        [p],
    )?;
    db.execute("insert into capture_span values(?1,1,null,1,1)", [p])?;
    Ok(())
}
pub fn validate(text: &str) -> Result<()> {
    let lower = text.to_ascii_lowercase();
    let compact: String = lower.chars().filter(|c| !c.is_whitespace()).collect();
    if [
        "ghp_",
        "github_pat_",
        "akia",
        "bearer",
        "privatekey",
        "password",
        "token=",
        "token:",
        "api_key",
        "api-key",
        "apikey",
        "secret",
        "密码",
        "密钥",
    ]
    .iter()
    .any(|x| compact.contains(x))
        || lower
            .match_indices("sk-")
            .any(|(i, _)| !lower[..i].ends_with(|c: char| c.is_ascii_alphanumeric()))
    {
        return Err("疑似凭据，请移除后再提交".into());
    }
    Ok(())
}

pub fn policy(db: &Db, p: &str) -> Result<V> {
    let raw:Option<String>=db.query_row("select json_object('rev',policy_rev,'capture',capture,'recall',recall) from readable_partition where scope=?1 and project_id=?1",[p],|r|r.get(0)).optional()?;
    if let Some(raw) = raw {
        return Ok(serde_json::from_str(&raw)?);
    }
    if db.query_row("select state='ready' from memory_gate", [], |r| r.get(0))? {
        return Err("项目记忆不可用".into());
    }
    Ok(json!({"rev":0,"capture":0,"recall":0,"isolated":true}))
}

fn capture(db: &Db, p: &str, key: &str, kind: &str, text: &str) -> Result<()> {
    validate(text)?;
    let inserted=db.execute("insert into memory_source
        select ?1,?2,1,?3,'owner','local',null,'explicit',?2,null,'all',?4,'private','valid',start_seq,
        max(start_seq,1+coalesce((select max(source_seq) from memory_source where scope=?1),0),
        1+coalesce((select max(source_seq) from [forget] where scope=?1),0))
        from capture_span where scope=?1 and end_seq is null",params![p,key,kind,hash(text)])?;
    if inserted != 1 {
        return Err("缺少有效收录区间".into());
    }
    Ok(())
}

pub fn remember(db: &Db, p: &str, text: &str) -> Result<()> {
    let settings = policy(db, p)?;
    if settings["isolated"] == true {
        return Err(HOLDING.into());
    }
    if settings["capture"] != 1 || settings["recall"] != 1 {
        return Err("请先开启收录与检索再记住偏好".into());
    }
    let m = id();
    capture(db, p, &m, "manual", text)?;
    db.execute(
        "insert into blob values(?1,?2,'local',?3,?4,'preference',1)",
        params![m, p, hash(text), text.len()],
    )?;
    db.execute("insert into memory values(?1,1,'preference','手动偏好',?1,'local',100,null,null,'pending',null)",[&m])?;
    db.execute(
        "insert into memory_scope values(?1,1,1,?2,'brief',null,null,'active')",
        params![m, p],
    )?;
    db.execute(
        "insert into memory_link values(?1,?2,1,1,?2,1,'support',1)",
        params![p, m],
    )?;
    db.execute(
        "insert into preferences values(?1,?2,?3,?4)",
        params![m, p, text, now()],
    )?;
    db.execute("update memory set state='active' where memory_id=?", [&m])?;
    board::emit(db, p, "remember", &m, "已记住一条项目偏好")
}
pub fn recover(db: &mut Db, privacy: &Db, instance: &str) -> Result<()> {
    db.execute("update memory_gate set state='isolated'", [])?;
    let (lineage, applied): (String, i64) = db.query_row(
        "select lineage,applied_epoch from memory_gate where instance_id=?",
        [instance],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    let independent: String = privacy.query_row(
        "select lineage from privacy_root where instance_id=?",
        [instance],
        |r| r.get(0),
    )?;
    if independent != lineage {
        if held(privacy, instance)? {
            return Ok(());
        }
        return Err("隐私记录世代不匹配".into());
    }
    let tx = db.transaction()?;
    tx.execute("update memory_gate set state='checking'", [])?;
    let mut high = 0;
    let mut st=privacy.prepare("select e.epoch,e.digest,l.scope,l.target_ref,l.receipt_id,l.requested_at,l.source_seq,(select count(*) from privacy_log where epoch=e.epoch) from privacy_epoch e left join privacy_log l on l.epoch=e.epoch and l.target_kind='source' order by e.epoch")?;
    let mut items = st.query([])?;
    while let Some(row) = items.next()? {
        let (epoch, digest, p, m, r, at, seq, count): (
            i64,
            String,
            String,
            String,
            String,
            i64,
            i64,
            i64,
        ) = (
            row.get(0)?,
            row.get(1)?,
            row.get(2)?,
            row.get(3)?,
            row.get(4)?,
            row.get(5)?,
            row.get(6)?,
            row.get(7)?,
        );
        high += 1;
        let valid=privacy.query_row("select count(*) from privacy_log where epoch=?1 and scope=?2 and target_ref=?3 and receipt_id=?4 and requested_at=?5 and source_seq=?6 and item_id=target_kind",params![epoch,p,m,r,at,seq],|r|r.get::<_,i64>(0))?;
        // 关闭流只登记一条来源禁用意图。原话无长期记忆，用独立摘要区分截断的旧双条记录。
        let raw = count == 1
            && digest == hash(json!(["note", instance, epoch, p, m, r, at, seq]).to_string());
        let setting = match m.as_str() {
            "policy:capture" => Some("capture"),
            "policy:recall" => Some("recall"),
            _ => None,
        };
        if epoch != high
            || count != if setting.is_some() || raw { 1 } else { 2 }
            || valid != count
            || (!raw && digest != hash(json!([instance, epoch, p, m, r, at, seq]).to_string()))
        {
            return Err("隐私记录不完整，已保持隔离".into());
        }
        if epoch <= applied {
            if setting.is_none() && tx.query_row("select count(*) from [forget] where instance_id=? and epoch=? and scope=? and target_ref=? and receipt_id=? and source_seq=? and item_id=target_kind",params![instance,epoch,p,m,r,seq],|r|r.get::<_,i64>(0))? != count {
                return Err("隐私投影不完整，已保持隔离".into());
            }
            continue;
        }
        if let Some(setting) = setting {
            set_policy(&tx, &p, setting, false)?;
            continue;
        }
        if m == "schedule:stop" {
            tx.execute("delete from lesson_schedule where project=?", [&p])?;
        }
        for kind in ["source", "memory"] {
            if raw && kind == "memory" {
                continue;
            }
            tx.execute("insert into \"forget\" values(?1,?2,?3,?4,?3,?5,null,'local',?6,'hidden',?7,null,?8)",params![instance,epoch,kind,p,m,at,r,seq])?;
        }
        tx.execute(
            "delete from preferences where memory_id=?1 and project=?2",
            params![m, p],
        )?;
    }
    if high < applied {
        return Err("隐私记录已回退，保持隔离".into());
    }
    tx.execute(
        "update memory_gate set state='rebuilding',applied_epoch=?1",
        [high],
    )?;
    tx.execute("update memory_gate set state='ready'", [])?;
    // 就绪标记和重建同一事务提交，失败时仍隔离。
    experience::rebuild(&tx, None)?;
    tx.commit()?;
    Ok(())
}
pub fn protect(
    db: &mut Db,
    privacy: &Db,
    instance: &str,
    p: &str,
    cmd: &str,
    b: &V,
    r: &str,
) -> Result<()> {
    let disable = cmd == "memoryPolicy";
    let (m, seq) = if cmd == "maintenance" {
        if !db
            .prepare("select 1 from lesson_schedule where project=?")?
            .exists([p])?
        {
            return Ok(());
        }
        ("schedule:stop".to_owned(), 0)
    } else if cmd == "bot" {
        let bot = b["id"].as_str().unwrap_or("general");
        let ctl:Option<String>=db.query_row("select bot_ctl_ref from live_bot_context c where project_id=? and bot_id=? and exists(select 1 from lesson_move where origin=c.bot_ctl_ref or destination=c.bot_ctl_ref)",params![p,bot],|r|r.get(0)).optional()?;
        let Some(ctl) = ctl else { return Ok(()) };
        (format!("context:{ctl}"), 0)
    } else if cmd == "lesson" {
        let key = match field(b, "op", 16)? {
            "withdraw" => "id",
            "undo" => "head",
            "unshare" => "target",
            _ => return Err("撤回类型无效".into()),
        };
        (format!("lesson:{}", field(b, key, 64)?), 0)
    } else if disable {
        let setting = field(b, "setting", 16)?;
        let state = policy(db, p)?;
        if state["isolated"] == true {
            return Err(HOLDING.into());
        }
        let enabled = b["enabled"].as_bool().ok_or("开关无效")?;
        if !matches!(setting, "capture" | "recall")
            || b["rev"] != state["rev"]
            || state[setting] == i64::from(enabled)
        {
            return Err("设置已变化，请刷新后重试".into());
        }
        if enabled {
            return Ok(());
        }
        (format!("policy:{setting}"), 0)
    } else {
        let key = field(b, "id", 64)?;
        let seq: i64 = db.query_row(
            "select source_seq from current_source where scope=?1 and source_id=?2",
            params![p, key],
            |r| r.get(0),
        )?;
        (key.to_owned(), seq)
    };
    let e: i64 = privacy.query_row(
        "select coalesce(max(epoch),0)+1 from privacy_epoch",
        [],
        |r| r.get(0),
    )?;
    let at = now();
    db.execute("update memory_gate set state='isolated'", [])?;
    let tx = privacy.unchecked_transaction()?;
    let raw =
        matches!(cmd, "lesson" | "maintenance" | "bot") || cmd == "forget" && b["kind"] == "note";
    let record = if raw {
        json!(["note", instance, e, p, m, r, at, seq])
    } else {
        json!([instance, e, p, m, r, at, seq])
    };
    tx.execute("insert into privacy_epoch select instance_id,?1,lineage,?2,'recorded',?3 from privacy_root",params![e,hash(record.to_string()),at])?;
    for kind in ["source", "memory"] {
        if (disable || raw) && kind == "memory" {
            continue;
        }
        tx.execute(
            "insert into privacy_log values(?1,?2,?3,?4,?3,?5,null,null,?6,?7,'local',?8,'deny')",
            params![instance, e, kind, p, m, seq, r, at],
        )?;
    }
    tx.commit()?;
    recover(db, privacy, instance)
}

// 本机讨论和手动偏好均为一次写入、不可修改的本人来源。
fn lookup(db: &Db, p: &str, kind: &str, key: &str, query: &str) -> Result<V> {
    let source=match kind{
        "manual"=>"preferences a join current_memory m on m.memory_id=a.memory_id and m.scope=a.project and m.purpose='brief' and m.body_ref=a.memory_id and m.revision=1 and m.scope_rev=1
          join current_source s on s.source_id=a.memory_id
          join memory_link l on l.scope=s.scope and l.memory_id=m.memory_id and l.revision=m.revision and l.scope_rev=m.scope_rev and l.source_id=s.source_id and l.source_rev=s.source_rev and l.relation='support' and l.required=1",
        "note"=>"note a join current_source s on s.source_id=a.note_id",
        _=>return Err("来源类型无效".into())
    };
    let mut statement=db.prepare(&format!("select s.source_id,a.content,a.created,s.digest,k.policy_rev,g.nonce
        from {source} join readable_partition k on k.scope=s.scope join readable_project g on g.project_id=k.project_id
        where a.project=?1 and s.scope=?1 and k.project_id=?1 and s.kind=?2 and s.actor_id='local'
        and s.author_kind='owner' and s.proof='explicit' and s.visibility='private' and s.target_ref=s.source_id
        and s.source_rev=1 and (?3='' or s.source_id=?3)
        and (instr(lower(a.content),lower(?4)) or instr(s.source_id,?4))
        order by a.created desc limit 100"))?;
    let mut rows = statement.query(params![p, kind, key, query])?;
    let mut items = vec![];
    while let Some(row) = rows.next()? {
        let text: String = row.get(1)?;
        if hash(&text) == row.get::<_, String>(3)? && validate(&text).is_ok() {
            items.push(json!({"id":row.get::<_,String>(0)?,"text":text,"created":row.get::<_,i64>(2)?,"policy":row.get::<_,i64>(4)?,"access":hash(row.get::<_,String>(5)?),"kind":kind,"rev":1}));
        }
    }
    Ok(V::Array(items))
}

pub fn preferences(db: &Db, p: &str) -> Result<V> {
    lookup(db, p, "manual", "", "")
}

pub fn search(db: &Db, p: &str, b: &V) -> Result<V> {
    if let Some(note) = b.get("note") {
        let used: Option<(String, String, i64)> = db
            .query_row(
                "select s.kind,u.source_id,u.policy_rev from memory_use u
            join current_source s using(scope,source_id,source_rev)
            where u.project_id=?1 and u.scope=?1 and u.brief_id=?2 and u.purpose='discussion'",
                params![p, note.as_str().ok_or("讨论无效")?],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?;
        if let Some((kind, key, rev)) = used
            && policy(db, p)?["rev"] == rev
        {
            return lookup(db, p, &kind, &key, "");
        }
        return Ok(json!([]));
    }
    if b["kind"] == "lesson" {
        return experience::list(db, p);
    }
    let q = b["query"].as_str().unwrap_or("").trim();
    if q.len() > 1024 {
        return Err("检索词过长".into());
    }
    lookup(db, p, field(b, "kind", 16)?, "", q)
}

pub fn citation(db: &Db, p: &str, cite: &V) -> Result<V> {
    let settings = policy(db, p)?;
    let key = field(cite, "id", 64)?;
    let kind = field(cite, "kind", 16)?;
    let found = lookup(db, p, kind, key, "")?;
    if found[0].is_null()
        || cite["rev"] != 1
        || cite["access"] != found[0]["access"]
        || cite["policy"] != settings["rev"]
    {
        return Err("引用已失效，请重新检索或本次不用".into());
    }
    Ok(found[0].clone())
}

pub fn record_use(
    db: &Db,
    p: &str,
    note: &str,
    cite: &V,
    receipt: &str,
    execution: bool,
) -> Result<()> {
    if !cite.is_null() {
        let item = citation(db, p, cite)?;
        let key = field(&item, "id", 64)?;
        let kind = field(&item, "kind", 16)?;
        let size = item["text"].as_str().ok_or("引用不可用")?.len();
        db.execute(
            "insert into brief values(?1,?2,null,null,null,null,null,?3)",
            params![note, p, size],
        )?;
        let memory = (kind == "manual").then_some(key);
        db.execute(
            "insert into memory_use values(?1,1,?2,null,null,?2,?3,?4,?5,?3,?6,1,?7,?8,?9,'本人本轮指定')",
            params![
                receipt,
                p,
                memory.map(|_| 1),
                item["policy"].as_i64(),
                memory,
                key,
                note,
                if execution { "execution" } else { "discussion" },
                if execution { "queued" } else { "local" },
            ],
        )?;
        db.execute(
            "insert into brief_item values(?1,1,?2,?3,1)",
            params![note, p, receipt],
        )?;
    }
    Ok(())
}

pub fn discussion(db: &Db, p: &str, note: &str, text: &str, b: &V, receipt: &str) -> Result<()> {
    validate(text)?;
    let settings = policy(db, p)?;
    record_use(db, p, note, &b["citation"], receipt, false)?;
    if settings["capture"] == 1 {
        capture(db, p, note, "note", text)?
    }
    Ok(())
}

fn set_policy(db: &Db, p: &str, setting: &str, on: bool) -> Result<()> {
    db.execute(
        "insert into memory_policy select scope,policy_rev+1,
        case when ?2='capture' then ?3 else capture end,
        case when ?2='recall' then ?3 else recall end,tidy_window,retention,'local'
        from memory_policy where scope=?1 order by policy_rev desc limit 1",
        params![p, setting, on],
    )?;
    if setting == "capture" {
        db.execute("update capture_span set end_seq=max(start_seq+1,1+coalesce((select max(source_seq) from memory_source where scope=?1),0)) where scope=?1 and end_seq is null",[p])?;
        db.execute("insert into capture_span select scope,(select max(end_seq) from capture_span where scope=?1),null,policy_rev,capture from memory_policy where scope=?1 order by policy_rev desc limit 1",[p])?;
    }
    Ok(())
}

pub fn configure(db: &Db, p: &str, b: &V) -> Result<()> {
    if b["enabled"] == true {
        set_policy(db, p, field(b, "setting", 16)?, true)?
    }
    board::emit(db, p, "memoryPolicy", p, "项目记忆设置已更新")
}

// 执行前核对来源仍在本项目有效，纠正还须允许收录。
pub fn check(db: &Db, p: &str, cmd: &str, b: &V) -> Result<()> {
    let kind = if cmd == "forget" && b["kind"] == "note" {
        "note"
    } else {
        "manual"
    };
    let current = lookup(db, p, kind, field(b, "id", 64)?, "")?;
    current[0]["text"].as_str().ok_or("来源已失效")?;
    if cmd == "correct" {
        validate(field(b, "text", 1024)?)?;
        if policy(db, p)?["capture"] != 1 {
            return Err("请先开启收录".into());
        }
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;

    include!("experience_tests.rs");
    struct Temp(PathBuf);
    impl Drop for Temp {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).unwrap();
        }
    }
    #[test]
    fn local_citation() -> Result<()> {
        let root = Temp(test_dir().join(format!("e0-memory-{}", id())));
        fs::create_dir(&root.0)?;
        let mut app = App::open(root.0.clone())?;
        let p = app.call(
            &json!({"project":"global","cmd":"project","body":{"name":"记忆"},"request":id()}),
        )?["id"]
            .clone();
        let cmd = |cmd: &str, body: V| json!({"project":p,"cmd":cmd,"body":body,"request":id()});
        app.call(&cmd("remember", json!({"text":"合成偏好"})))?;
        assert!(
            app.call(&cmd(
                "note",
                json!({"text":"讨论","citation":{"id":"无权"}})
            ))
            .is_err()
        );
        let search = cmd("memorySearch", json!({"kind":"manual","query":"偏好"}));
        let citation = app.call(&search)?[0].clone();
        assert_eq!(citation["text"], "合成偏好");
        let other = app.call(
            &json!({"project":"global","cmd":"project","body":{"name":"记忆"},"request":id()}),
        )?["id"]
            .clone();
        let mut foreign = search.clone();
        foreign["project"] = other.clone();
        assert_eq!(app.call(&foreign)?, json!([]));
        let cite = || cmd("note", json!({"text":"本地核对","citation":citation}));
        let mut forged = cite();
        forged["project"] = other;
        assert!(app.call(&forged).is_err());
        let round = cite();
        let receipt = app.call(&round)?;
        assert_eq!(app.call(&round)?, receipt);
        let note: String = app.db.query_row(
            "select brief_id from memory_use where receipt_id=?",
            [receipt["receipt"].as_str().unwrap()],
            |r| r.get(0),
        )?;
        let history = cmd("memorySearch", json!({"note":note}));
        assert_eq!(app.call(&history)?[0], citation);
        app.call(&cmd("note", json!({"text":"本次不用"})))?;
        assert_eq!(
            app.db
                .query_row("select count(*) from memory_use", [], |r| r
                    .get::<_, i64>(0))?,
            1
        );
        let original = cmd("memorySearch", json!({"kind":"note","query":"核对"}));
        let raw = app.call(&original)?[0].clone();
        assert_eq!(raw["text"], "本地核对");
        app.call(&cmd("note", json!({"text":"引用原话","citation":raw})))?;
        for target in ["remember", "note", "saveDraft"] {
            assert!(
                app.call(&cmd(
                    target,
                    json!({"mode":"remember","rev":0,"text":"sk-synthetic-only"})
                ))
                .is_err()
            );
        }
        app.db.execute(
            "insert into board_grant(project,allowed) values(?,0)",
            [p.as_str().unwrap()],
        )?;
        assert!(app.call(&search).is_err());
        assert!(app.call(&cite()).is_err());
        app.db.execute(
            "insert into board_grant(project,allowed) values(?,1)",
            [p.as_str().unwrap()],
        )?;
        assert!(app.call(&cite()).is_err());
        let fresh = app.call(&search)?[0].clone();
        assert_ne!(fresh["access"], citation["access"]);
        app.db
            .execute("update memory_scope set state='revoked'", [])?;
        assert!(
            app.call(&cmd("note", json!({"text":"撤权","citation":fresh})))
                .is_err()
        );
        assert_eq!(app.call(&history)?, json!([]));
        assert!(app.call(&cite()).is_err());
        assert_eq!(app.call(&search)?, json!([]));
        app.db.execute(
            "update memory_source set state='withdrawn' where kind='note'",
            [],
        )?;
        assert_eq!(app.call(&original)?, json!([]));
        Ok(())
    }

    fn submitted(app: &mut App, mut v: V) -> Result<()> {
        assert_eq!(app.call(&v).unwrap_err().to_string(), confirmation::SOURCE);
        v["owner"] = json!(app.owner);
        app.call(&v)?;
        Ok(())
    }

    #[test]
    fn stale_index() -> Result<()> {
        let root = Temp(test_dir().join(format!("e0-memory-{}", id())));
        fs::create_dir(&root.0)?;
        let mut app = App::open(root.0.clone())?;
        let p = app.call(
            &json!({"project":"global","cmd":"project","body":{"name":"记忆"},"request":id()}),
        )?["id"]
            .clone();
        let cmd = |cmd: &str, body: V| json!({"project":p,"cmd":cmd,"body":body,"request":id()});
        app.call(&cmd("remember", json!({"text":"旧规则"})))?;
        let key = app.call(&cmd("memorySearch", json!({"kind":"manual"})))?[0]["id"].clone();
        app.db.execute_batch("insert into memory_index select scope,99,source_seq,source_seq,1,'current',null from memory_source;
        insert into memory_term select scope,99,'旧规则',source_id,1,1 from memory_source;")?;
        submitted(&mut app, cmd("forget", json!({"kind":"manual","id":key})))?;
        assert!(!app.db.prepare("select 1 from memory_term")?.exists([])?);
        assert!(app.db.execute_batch("insert into memory_term select scope,99,'迟到',source_id,1,1 from memory_source;").is_err());
        app.call(&cmd("remember", json!({"text":"新规则"})))?;
        let current = app.call(&cmd("memorySearch", json!({"kind":"manual"})))?[0]["id"].clone();
        app.db.execute_batch("create temp trigger fail_rebuild before insert on memory_index begin select raise(abort,'模拟重建失败'); end;")?;
        assert!(
            submitted(
                &mut app,
                cmd("forget", json!({"kind":"manual","id":current}))
            )
            .unwrap_err()
            .to_string()
            .contains("模拟重建失败")
        );
        assert!(
            !app.db
                .prepare("select 1 from readable_partition")?
                .exists([])?
        );
        drop(app);
        let mut app = App::open(root.0.clone())?;
        assert_eq!(
            app.call(&cmd("memorySearch", json!({"kind":"manual"})))?,
            json!([])
        );
        assert!(!app.db.prepare("select 1 from memory_term")?.exists([])?);
        Ok(())
    }

    #[test]
    fn rollback_and_switches() -> Result<()> {
        let root = Temp(test_dir().join(format!("e0-memory-{}", id())));
        fs::create_dir(&root.0)?;
        let open = || App::open(root.0.clone());
        let mut app = open()?;
        let p = app.call(
            &json!({"project":"global","cmd":"project","body":{"name":"记忆"},"request":id()}),
        )?["id"]
            .clone();
        let cmd = |cmd: &str, body: V| json!({"project":p,"cmd":cmd,"body":body,"request":id()});
        let toggle = |setting: &str, enabled: bool, rev: i64| {
            cmd(
                "memoryPolicy",
                json!({"setting":setting,"enabled":enabled,"rev":rev}),
            )
        };
        app.call(&cmd("remember", json!({"text":"旧规则"})))?;
        app.call(&cmd("note", json!({"text":"原话"})))?;
        let search = cmd("memorySearch", json!({"kind":"manual"}));
        let notes = cmd("memorySearch", json!({"kind":"note"}));
        let old = app.call(&search)?[0].clone();
        let raw = app.call(&notes)?[0].clone();
        // N5：历史任务和动态里曾出现同样的字句，恢复旧库也不能从标题或摘要取回。
        app.call(&cmd("create", json!({"title":"旧规则与原话"})))?;
        let point = app.call(&cmd("rewind", json!({})))?["events"][0]["key"].clone();
        drop(app);
        let file = root.0.join("business.db");
        let snapshot = fs::read(&file)?;
        let mut app = open()?;
        submitted(
            &mut app,
            cmd("correct", json!({"id":old["id"],"text":"新规则"})),
        )?;
        assert_eq!(app.call(&search)?[0]["text"], "新规则");
        let stale = || cmd("note", json!({"text":"迟到","citation":old}));
        assert!(app.call(&stale()).is_err());
        submitted(
            &mut app,
            cmd("forget", json!({"kind":"note","id":raw["id"]})),
        )?;
        app.call(&toggle("capture", false, 1))?;
        app.call(&cmd("note", json!({"text":"关闭期"})))?;
        app.call(&toggle("capture", true, 2))?;
        assert_eq!(app.call(&notes)?, json!([]));
        let active = app.call(&search)?[0].clone();
        app.call(&toggle("recall", false, 3))?;
        assert_eq!(app.call(&search)?, json!([]));
        assert!(
            app.call(&cmd("note", json!({"text":"禁用","citation":active})))
                .is_err()
        );
        // 模拟并行启动子进程时短暂持有同一打开文件的描述符。
        let inherited = app._lock.0.try_clone()?;
        assert_eq!(open().err().unwrap().to_string(), "该实例已在使用");
        drop(app);
        fs::write(file, snapshot)?;
        let mut app = open()?;
        drop(inherited);
        let timeline = app.call(&cmd("rewind", json!({})))?;
        let frame = app.call(&cmd("rewind", json!({"at":point})))?;
        assert_eq!(frame["rows"].as_array().unwrap().len(), 1);
        for result in [timeline, frame] {
            let text = result.to_string();
            assert!(!text.contains("原话") && !text.contains("旧规则"));
        }
        let state = app.call(&cmd("read", json!({})))?;
        assert_eq!(
            state["memoryPolicy"],
            json!({"rev":3,"capture":0,"recall":0})
        );
        app.call(&toggle("capture", true, 3))?;
        app.call(&toggle("recall", true, 4))?;
        assert!(app.call(&stale()).is_err());
        assert_eq!(app.call(&search)?, json!([]));
        assert_eq!(app.call(&notes)?, json!([]));
        assert!(
            app.call(&cmd("note", json!({"text":"恢复后迟到","citation":raw})))
                .is_err()
        );
        app.call(&cmd("remember", json!({"text":"重新确认"})))?;
        Ok(())
    }
}

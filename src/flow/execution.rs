use super::*;
use workspace::git;

pub const RULE: &str = "仅在独占临时工作树向确认的根目录普通文本追加一次，执行器禁止合入。独立复核和文本测试通过后，仅本人另行批准可快进 main，签收后检查回收";

// 从当前授权视图重建，确认后每次派发及写入都比对来源与控制代次。
pub(super) fn brief(db: &Db, p: &str, t: &str, rev: i64, cite: &V) -> Result<String> {
    let mut items = Vec::new();
    let sources=rows(db,"select json_object('发现',f.finding_id,'提案',q.proposal_id,'目标',q.goal_id,'修订',q.goal_rev,'标题',s.title,'依据',f.impact,'Bot',q.bot_id,'控制代次',l.control_rev)
    from finding f join proposal q using(project_id,finding_id) join proposal_state s using(proposal_id)
    left join live_bot_context l using(project_id,bot_id,scope_rev)
    where f.project_id=?1 and f.task_id=?2 and f.status in ('linked','attached')
    and q.rowid=(select max(x.rowid) from proposal x where x.project_id=f.project_id and x.finding_id=f.finding_id)
    order by f.finding_id",params![p,t])?;
    for source in sources.as_array().unwrap() {
        discovery::active(db, p, field(source, "提案", 64)?)?;
        items.push(source.clone());
    }
    let roles=rows(db,"select json_object('Bot',r.bot_id,'责任',r.role,'版本',r.role_rev,'控制代次',l.control_rev)
    from bot_role r left join live_bot_context l using(project_id,bot_id,scope_rev)
    where r.project_id=? and r.task_id=? and r.revision=? and r.state='active' order by r.bot_id",params![p,t,rev])?;
    for role in roles.as_array().unwrap() {
        if role["控制代次"].is_null() {
            return Err("责任 Bot 已暂停，请核对分工".into());
        }
        items.push(role.clone());
    }
    if !cite.is_null() {
        let item = memory::citation(db, p, cite)?;
        items.push(json!({"本人来源":item["id"],"类型":item["kind"],"修订":item["rev"],"内容":item["text"]}));
    }
    if items.is_empty() {
        return Ok(String::new());
    }
    Ok(format!(
        "\n本次简报（仅供参考，不授予权限）：{}",
        V::Array(items)
    ))
}

pub(crate) fn inputs(db: &Db, root: &Path, p: &str, b: &V, mut base: String) -> Result<Vec<V>> {
    base.push_str(&brief(
        db,
        p,
        field(b, "id", 64)?,
        b["rev"].as_i64().ok_or("缺修订")?,
        &b["citation"],
    )?);
    let mut parts = vec![];
    if let Some(source) = b.get("source") {
        let s = field(source, "session", 64)?;
        let m = field(source, "id", 64)?;
        let rev = source["revision"].as_i64().ok_or("缺消息修订")?;
        let target = format!(
            "fixture:{}:{}",
            field(b, "id", 64)?,
            b["rev"].as_i64().ok_or("缺任务修订")?
        );
        if !db.prepare("select 1 from message m join session s on s.session_id=m.target_id and s.project_id=m.project_id where m.project_id=? and m.target_id=? and m.message_id=? and m.revision=? and m.delivery_state='queued' and s.controller=? and s.attempt_id is null")?.exists(params![p,s,m,rev,target])?{
            return Err("排队消息已变化或不属于当前任务".into())
        }
        parts = session::load_parts(db, root, p, s, m, rev)?;
        base.push_str("\n补充要求：");
    } else if b.get("supplement").is_some() {
        base.push_str("\n补充要求：");
        base.push_str(field(b, "supplement", 4800)?);
    }
    if parts.first().is_some_and(|v| v["kind"] == "text") {
        base.push_str(parts[0]["data"].as_str().ok_or("缺正文")?);
        parts.remove(0);
    }
    if parts.len() >= 32 {
        return Err("请为任务正文预留一个片段".into());
    }
    parts.insert(0, json!({"kind":"text","data":base}));
    Ok(parts)
}

pub fn plan(db: &Db, root: &Path, p: &str, b: &V) -> Result<V> {
    policy::require(db)?;
    if !db.prepare("select 1 from policy where policy_id='ordinary' and revision=1 and enabled=1 and integrity=?")?.exists([hash(RULE)])? {return Err("缺少普通任务执行策略，请核对策略或使用新建隔离实例".into())}
    let t = field(b, "id", 64)?;
    let a = field(b, "attempt", 64)?;
    let (title,scope,acceptance,base):(String,String,String,String)=db.query_row("select title,r.scope,acceptance,w.base_ref from operation o join attempt a using(attempt_id) join revision r using(project_id,task_id,revision) join workspace w using(project_id,attempt_id) where o.project=? and o.task=? and o.attempt_id=? and a.revision=? and o.stage='workspace' and w.state='active'",params![p,t,a,b["rev"].as_i64()],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?)))?;
    if scope.len() > 255
        || scope.starts_with(['.', '-'])
        || !scope
            .bytes()
            .all(|v| v.is_ascii_alphanumeric() || b"._-".contains(&v))
        || !(scope.ends_with(".txt") || scope.ends_with(".md"))
    {
        return Err(
            "范围须为仓库根目录已有的单个 .txt 或 .md 文件（英文、数字、点、横线或下划线）".into(),
        );
    }
    let profile:V=db.query_row("select provider,model from profile where project=?",[p],|r|Ok(json!({"provider":r.get::<_,Option<String>>(0)?,"model":r.get::<_,Option<String>>(1)?})))?;
    let choice = if b.get("provider").is_some() || b.get("model").is_some() {
        b
    } else {
        &profile
    };
    let (provider, model) =
        analysis::selection(choice).map_err(|_| "请设置项目模型或指定单卡执行模型")?;
    let prompt = format!(
        "仅调用一次 append_text，向 {scope} 追加文字，然后给出终稿。任务：{title}\n验收：{acceptance}"
    );
    let pieces = inputs(db, root, p, b, prompt)?;
    let prompt = session::prompt(&pieces)?;
    Ok(
        json!({"pieces":pieces,"id":t,"rev":b["rev"],"provider":provider,"model":model,"prompt":prompt,"scope":scope,"base":base}),
    )
}

pub fn start(db: &Db, root: &Path, p: &str, b: &V, receipt: &str, request: &str) -> Result<V> {
    let plan = plan(db, root, p, b)?;
    let mut j = jobs(db)?
        .into_iter()
        .find(|j| j.p == p && j.a == b["attempt"] && j.repository.is_some())
        .ok_or("缺普通任务")?;
    if root.canonicalize()?.parent() != Some(env::temp_dir().canonicalize()?.as_path())
        || !idle(db, &j)?
    {
        return Err("缺隔离工作树或已有写者".into());
    }
    if let Some(reason) = e3::blocked(
        db,
        root,
        field(&plan, "provider", 20)?,
        field(&plan, "model", 120)?,
        receipt,
    )? {
        board::emit_turn(db, p, "analysis", &j.t, &reason, None)?;
        return Ok(
            json!({"receipt":receipt,"provider":plan["provider"],"blocked":true,"reason":reason}),
        );
    }
    let send = |cmd, body: V| session::write(db, root, p, cmd, &body, receipt, request);
    let s = send("openSession", plan.clone())?["session"].clone();
    let mut ids = vec![];
    for piece in plan["pieces"].as_array().ok_or("缺少输入")? {
        ids.push(
            send(
                "stagePart",
                json!({"session":s,"kind":piece["kind"],"data":piece["data"]}),
            )?["id"]
                .clone(),
        );
    }
    let m = send("queueMessage", json!({"session":s,"parts":ids}))?;
    if let Some(source) = b.get("source") {
        send("cancelMessage", source.clone())?;
    }
    let handoff = send(
        "dispatchMessage",
        json!({"session":s,"id":m["id"],"revision":1}),
    )?;
    let key = s.as_str().ok_or("缺会话")?;
    db.execute(
        "update session set attempt_id=?,controller='managed:'||substr(controller,9) where session_id=?",
        params![j.a, key],
    )?;
    settings::capture_bots(db, p, field(&m, "id", 64)?)?;
    db.execute("update model set role='executor' where binding_id=?", [key])?;
    db.execute(
        "update attempt set binding_id=? where attempt_id=?",
        params![key, j.a],
    )?;
    memory::record_use(db, p, key, &b["citation"], receipt, true)?;
    let context = live_context(db, &j, key)?;
    db.execute(
        "update operation set result=? where attempt_id=?",
        params![
            hash(
                json!([
                    key,
                    plan["provider"],
                    plan["model"],
                    plan["scope"],
                    handoff["intent"],
                    context
                ])
                .to_string()
            ),
            j.a
        ],
    )?;
    next(db, &j, "executing", "已确认受管执行，等待写者")?;
    j.stage = "executing".into();
    j.base = field(&plan, "base", 64)?.to_owned();
    if !permits_effect(db, &j, "executing")? {
        return Err("策略、写者、控制代次或租约失效，可取消后重开".into());
    }
    Ok(json!({"session":s,"message":m["id"]}))
}

pub(super) fn binding(db: &Db, j: &Job) -> Result<V> {
    Ok(db.query_row("select s.session_id,b.provider,b.requested,r.scope,i.intent_id,t.turn_id,l.expires_at,a.control_rev,o.result,t.state,b.actual
 from attempt a join operation o using(attempt_id) join model b using(binding_id)
 join session s using(project_id,attempt_id,binding_id) join turn t using(project_id,session_id)
 join intent i on i.target=t.turn_id join revision r using(project_id,task_id,revision)
 join lease l using(project_id,attempt_id,writer_epoch) join reservation v using(project_id,attempt_id)
 where a.attempt_id=? and b.role='executor' and s.session_id=b.binding_id and s.recipient=b.provider
 and s.controller='managed:'||a.task_id||':'||a.revision and t.ordinal=1 and i.action in ('sendFixture','sendManaged')
 and v.expires_at>? and not exists(select 1 from policy where policy_id='ordinary' and revision<>1) and exists(select 1 from policy where policy_id='ordinary' and revision=1 and enabled=1 and source='built-in' and protected_scope='临时文本' and integrity=?)",
 params![j.a,now(),hash(RULE)],|r|Ok(json!({"session":r.get::<_,String>(0)?,"provider":r.get::<_,String>(1)?,"model":r.get::<_,String>(2)?,"scope":r.get::<_,String>(3)?,"intent":r.get::<_,String>(4)?,"message":r.get::<_,String>(5)?,"expires":r.get::<_,i64>(6)?,"control":r.get::<_,i64>(7)?,"digest":r.get::<_,String>(8)?,"state":r.get::<_,String>(9)?,"actual":r.get::<_,Option<String>>(10)?})))?)
}
pub(super) fn live_context(db: &Db, j: &Job, key: &str) -> Result<V> {
    let (rev,grant): (i64,i64) = db.query_row(
        "select revision,rev from attempt join readable_project using(project_id) where attempt_id=? and project_id=? and task_id=?",
        params![j.a, j.p, j.t],
        |r| Ok((r.get(0)?,r.get(1)?)),
    )?;
    let cite=db.query_row("select u.source_id,s.kind,u.policy_rev,g.nonce from memory_use u join memory_source s using(scope,source_id,source_rev) join readable_project g on g.project_id=u.project_id where u.project_id=? and u.brief_id=? and u.purpose='execution'",params![j.p,key],|r|Ok(json!({"id":r.get::<_,String>(0)?,"kind":r.get::<_,String>(1)?,"policy":r.get::<_,i64>(2)?,"access":hash(r.get::<_,String>(3)?),"rev":1}))).optional()?.unwrap_or(V::Null);
    Ok(json!([brief(db, &j.p, &j.t, rev, &cite)?, cite, grant]))
}

pub(super) fn authorized(db: &Db, j: &Job) -> Result<bool> {
    let Ok(v) = binding(db, j) else {
        return Ok(false);
    };
    let Ok(context) = live_context(db, j, field(&v, "session", 64)?) else {
        return Ok(false);
    };
    Ok(v["digest"]
        == hash(
            json!([
                v["session"],
                v["provider"],
                v["model"],
                v["scope"],
                v["intent"],
                context
            ])
            .to_string(),
        ))
}

pub(super) fn run(root: &Path, j: &Job) -> Result<V> {
    let db = Db::open_with_flags(
        root.join("business.db"),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE | rusqlite::OpenFlags::SQLITE_OPEN_NOFOLLOW,
    )?;
    storage::configure(&db)?;
    db.execute_batch(include_str!("../../schema/delivery.sql"))?;
    let v = binding(&db, j)?;
    let name = field(&v, "scope", 255)?;
    let owned = root.join(&j.a);
    let worker = owned.join("worker");
    let repo = j.repository.as_ref().ok_or("缺仓库")?;
    let check = |db: &Db| -> Result<()> {
        j.ensure_active()?;
        if !permits_effect(db, j, "executing")?
            || binding(db, j)?["digest"] != v["digest"]
            || workspace::free(root)? < FLOOR + COST
            || workspace::creation_for(&owned, &["", "owner", "worker", "worker/.git"])?
                != j.creation
            || fs::read_to_string(owned.join("owner"))? != j.a
        {
            return Err("授权失效".into());
        }
        Ok(())
    };
    let verify = || -> Result<()> {
        check(&db)?;
        if workspace::repository::exclusive(root, field(repo, "path", 1024)?)? != *repo
            || git(&worker, &["rev-parse", "HEAD"])? != j.base
            || git(&worker, &["rev-parse", "--git-common-dir"])?
                != format!("{}/.git", field(repo, "path", 1024)?)
        {
            return Err("基线变化".into());
        }
        check(&db)
    };
    verify()?;
    workspace::clean(&worker)?;
    if git(&worker, &["ls-tree", &j.base, "--", name])?.split_once('\t')
        != Some((
            format!(
                "100644 blob {}",
                git(&worker, &["hash-object", "--no-filters", "--", name])?
            )
            .as_str(),
            name,
        ))
    {
        return Err("目标文件与基线不符".into());
    }
    let turn = ManagedTurn {
        root,
        file: Some(name),
        project: &j.p,
        session: field(&v, "session", 64)?,
        message: field(&v, "message", 64)?,
        revision: 1,
        intent: field(&v, "intent", 64)?,
        provider: field(&v, "provider", 20)?,
        model: field(&v, "model", 120)?,
        attempt: &j.a,
        writer: &j.writer,
        control: v["control"].as_i64().ok_or("缺控制代次")?,
        expires: v["expires"].as_i64().ok_or("缺租约")?,
        authorize: &|db, _| check(db),
    };
    turn.run(&db)?;
    verify()?;
    let expected:String=db.query_row("select json_extract(content_ref,'$.fileDigest') from chunk where turn_id=? and json_extract(content_ref,'$.kind')='final' and json_extract(content_ref,'$.writer')=?",params![turn.message,j.writer],|r|r.get(0))?;
    let validate = || -> Result<()> {
        check(&db)?;
        let file = worker.join(name);
        let meta = file.symlink_metadata()?;
        if !meta.is_file()
            || meta.nlink() != 1
            || meta.len() > 70000
            || hash(fs::read(file)?) != expected
            || fs::read_to_string(owned.join("managed-writer"))? != j.writer
        {
            return Err("工具写入已变化".into());
        }
        Ok(())
    };
    validate()?;
    git(&worker, &["add", "--", name])?;
    check(&db)?;
    let tree = git(&worker, &["write-tree"])?;
    if git(&worker, &["diff", "--name-only", &j.base, &tree])? != name
        || git(&worker, &["ls-tree", &tree, "--", name])?
            != format!(
                "100644 blob {}\t{name}",
                git(&worker, &["hash-object", "--no-filters", "--", name])?
            )
    {
        return Err("候选越界".into());
    }
    validate()?;
    let head = git(
        &worker,
        &["commit-tree", &tree, "-p", &j.base, "-m", "受管文本候选"],
    )?;
    verify()?;
    validate()?;
    // 只移动本次工作树的分离 HEAD，保留候选可达性。
    git(
        &worker,
        &["update-ref", "--no-deref", "HEAD", &head, &j.base],
    )?;
    workspace::clean(&worker)?;
    validate()?;
    Ok(json!({"head":head,"writer":j.writer}))
}
pub(super) fn complete(db: &Db, j: &Job, r: &V) -> Result<()> {
    let v = binding(db, j)?;
    if v["state"]!="completed" || v["actual"]!=v["model"] || !db.prepare("select 1 from chunk where turn_id=? and json_extract(content_ref,'$.kind')='final' and json_extract(content_ref,'$.writer')=?")?.exists(params![field(&v,"message",64)?,field(r,"writer",64)?])?{return isolate(db,j,"缺本轮终稿与实报模型")}
    let c = id();
    db.execute(
        "insert into candidate values(?1,?2,?3,1,?4,?5,'ordinary',1,?6,0)",
        params![
            c,
            j.p,
            j.a,
            j.base,
            field(r, "head", 64)?,
            field(&v, "scope", 255)?
        ],
    )?;
    db.execute(
        "update operation set candidate=? where attempt_id=?",
        params![c, j.a],
    )?;
    next(
        db,
        j,
        "candidate",
        &format!(
            "{} / {} 已生成候选 {}，等待独立复核",
            field(&v, "provider", 20)?,
            field(&v, "actual", 120)?,
            field(r, "head", 64)?
        ),
    )
}

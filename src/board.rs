use super::*;
pub fn emit(db: &Db, p: &str, kind: &str, subject: &str, text: &str) -> Result<()> {
    emit_turn(db, p, kind, subject, text, None)
}

// 来源由已核验的回合给出。历史记录或项目事件缺少来源时不借用任务当前的会话。
pub fn emit_turn(
    db: &Db,
    p: &str,
    kind: &str,
    subject: &str,
    text: &str,
    turn: Option<&str>,
) -> Result<()> {
    record(db, p, kind, subject, text, turn, kind)
}
fn record(
    db: &Db,
    p: &str,
    kind: &str,
    subject: &str,
    text: &str,
    turn: Option<&str>,
    action: &str,
) -> Result<()> {
    let seq: i64 = db.query_row(
        "select coalesce(max(seq),0)+1 from activity where project=?",
        [p],
        |r| r.get(0),
    )?;
    db.execute("insert into event select instance_id,'project',?1,?2,epoch,?3,?2,?4,?5,?6 from instance order by epoch desc limit 1",params![p,seq,subject,kind,turn,rewind::capture(db,p,action,subject,turn)?])?;
    db.execute(
        "insert into activity values(?1,?2,?3,?4,?5,?6)",
        params![p, seq, kind, subject, text, now()],
    )?;
    db.execute(
        "insert into outbox select instance_id,'project',?1,?2,'board','pending',0,0 from root",
        params![p, seq],
    )?;
    Ok(())
}
pub fn state(db: &Db, p: &str, t: &str, stage: &str, text: &str) -> Result<()> {
    state_event(db, p, t, stage, text, stage)
}
fn state_event(db: &Db, p: &str, t: &str, stage: &str, text: &str, action: &str) -> Result<()> {
    db.execute("insert into progress values(?1,?2,?3,?4,?5) on conflict(task_id) do update set stage=excluded.stage,detail=excluded.detail,changed=excluded.changed",params![t,p,stage,text,now()])?;
    record(db, p, stage, t, text, None, action)
}
pub fn control(db: &Db, p: &str) -> Result<(i64, bool)> {
    Ok(db.query_row("select control_rev,paused from control where project_id=? order by control_rev desc limit 1",[p],|r|Ok((r.get(0)?,r.get(1)?)))?)
}
// 仅当通知成功入队或整批不可见时，才越过这段已提交日志。
pub fn notify(
    db: &Db,
    updates: &mpsc::SyncSender<String>,
    sent: &mut i64,
    grant: &mut i64,
) -> Result<bool> {
    let mut changed = std::collections::BTreeSet::<String>::new();
    let mut through = *grant;
    let mut grants=db.prepare_cached(
        "select rev,project,exists(select 1 from board_grant old where old.project=g.project and old.rev<g.rev)
         from board_grant g where rev>? order by rev",
    )?;
    let mut rs = grants.query([*grant])?;
    while let Some(r) = rs.next()? {
        through = r.get(0)?;
        if r.get::<_, bool>(2)? {
            changed.insert(r.get(1)?);
        }
    }
    let mut batch = std::collections::BTreeSet::<String>::new();
    let mut until = *sent;
    let mut events=db.prepare_cached(
        "select a.rowid,a.project,b.event_id is not null and exists(select 1 from readable_project where project_id=a.project)
         from activity a left join board_event b using(project,seq) where a.rowid>? order by a.rowid",
    )?;
    let mut rs = events.query([*sent])?;
    while let Some(r) = rs.next()? {
        until = r.get(0)?;
        if r.get::<_, bool>(2)? {
            batch.insert(r.get(1)?);
        }
    }
    if (!batch.is_empty() || !changed.is_empty())
        && updates
            .try_send(json!({"committed":batch,"invalidate":changed}).to_string())
            .is_err()
    {
        return Ok(false);
    }
    *grant = through;
    *sent = until;
    Ok(true)
}

fn cursor_token(nonce: &str, event: &str) -> String {
    format!("{event}{}", hash(format!("local:board:{nonce}:{event}")))
}
fn position(db: &Db, p: &str, token: &str) -> Result<Option<i64>> {
    let Some(event) = token.get(..32) else {
        return Ok(None);
    };
    let row=db.query_row("select seq,nonce from board_event join readable_project on project_id=project where project=?1 and event_id=?2",params![p,event],|r|Ok((r.get::<_,i64>(0)?,r.get::<_,String>(1)?))).optional()?;
    Ok(row.and_then(|(seq, nonce)| (cursor_token(&nonce, event) == token).then_some(seq)))
}

pub fn ack(db: &Db, p: &str, token: &str) -> Result<V> {
    let seq = position(db, p, token)?.ok_or("订阅已失效")?;
    let written=db.execute("insert into cursor select instance_id,'local:board',project_id,?2,rev,?3 from root,readable_project where project_id=?1
    on conflict(instance_id,consumer_id,scope) do update set cursor_token=excluded.cursor_token,auth_rev=excluded.auth_rev,snapshot_rev=excluded.snapshot_rev
    where cursor.auth_rev<>excluded.auth_rev or cursor.snapshot_rev<=excluded.snapshot_rev",params![p,token,seq])?;
    if written != 1 {
        return Err("消费位置已过期".into());
    }
    Ok(V::Null)
}

// 任务最近一轮分析没有完成时的原因。之后任务有新进展，或本人主动取消，都不再提示。
fn notices(db: &Db, p: &str, items: &V, key: &str) -> Result<V> {
    let mut query = db.prepare_cached(
        "select t.task_id,a.id from task t join progress g on g.task_id=t.task_id
         join analysis_run a on a.rowid=(select max(x.rowid) from analysis_run x where x.project=t.project_id and x.task_id=t.task_id)
         where t.project_id=?1 and t.task_id in (select json_extract(value,?3) from json_each(?2))
         and a.revision=t.head_rev and a.created>=g.changed and a.status in ('cancelled','interrupted')
         and not exists(select 1 from review where binding_id=a.id)",
    )?;
    let mut notices = serde_json::Map::new();
    let mut found = query.query(params![p, items.to_string(), format!("$.{key}")])?;
    while let Some(row) = found.next()? {
        let text = analysis::outcome(db, &row.get::<_, String>(1)?)?;
        let cause = cause::of(&text);
        if cause != cause::OWNER {
            notices.insert(row.get(0)?, json!({"cause":cause,"text":text}));
        }
    }
    Ok(V::Object(notices))
}

#[cfg(test)]
thread_local! { pub(super) static FULL_READS: std::cell::Cell<usize> = const {std::cell::Cell::new(0)}; }
pub fn snapshot(db: &Db, p: &str, b: &V) -> Result<V> {
    let nonce: String = db.query_row(
        "select nonce from readable_project where project_id=?",
        [p],
        |r| r.get(0),
    )?;
    let previous = b["after"].as_str().unwrap_or_default();
    let start = position(db, p, previous)?.unwrap_or(0);
    let order = if start == 0 { "desc" } else { "asc" };
    let mut feed=rows(db,&format!("select json_object('id',event_id,'type',kind,'target',subject,'text',summary,'time',created,
        'source',(select json_object('session',s.session_id,'turn',u.turn_id,'attempt',s.attempt_id,'state',u.state,'provider',m.provider,'role',m.role)
          from event e join turn u on u.turn_id=e.trace_id and u.project_id=e.scope_id
          join session s using(project_id,session_id) join model m using(binding_id)
          where e.instance_id=(select instance_id from root) and e.scope_kind='project'
          and e.scope_id=b.project and e.seq=b.seq and e.entity=a.subject))
        from board_event b cross join activity a using(project,seq) where b.project=?1 and b.seq>?2 order by b.seq {order} limit 101"),params![p,start])?;
    let items = feed.as_array_mut().ok_or("动态格式错误")?;
    let more = start > 0 && items.len() > 100;
    items.truncate(100);
    if start > 0 {
        items.reverse();
    }
    let Some(first) = items.first() else {
        return Ok(json!({"project":p,"previous":previous,"cursor":previous,"unchanged":true}));
    };
    let cursor = cursor_token(&nonce, first["id"].as_str().ok_or("事件缺少标识")?);
    let previous = (start > 0).then_some(previous);
    if start > 0
        && items.iter().all(|x| {
            matches!(
                x["type"].as_str(),
                Some("delta" | "analysis" | "note" | "tool")
            )
        })
    {
        let progress = rows(
            db,
            "select json_object('id',task_id,'detail',detail,'changed',changed) from progress where project=?1 and stage='executing' and task_id in (select json_extract(value,'$.target') from json_each(?2))",
            params![p, feed.to_string()],
        )?;
        let notices = notices(db, p, &feed, "target")?;
        return Ok(
            json!({"project":p,"previous":previous,"cursor":cursor,"more":more,"feed":feed,"partial":true,"progress":progress,"notices":notices}),
        );
    }
    #[cfg(test)]
    FULL_READS.set(FULL_READS.get() + 1);
    let (rev, paused) = control(db, p)?;
    let mut tasks = rows(
        db,
        "select json_object('id',t.task_id,'n',display_no,'rev',head_rev,'title',title,'scope',scope,'acceptance',acceptance,'priority',priority,'status',status,'stage',stage,'detail',detail,'changed',changed,'bot',source_id,
        'cause',(select case when json_valid(o.result) then json_extract(o.result,'$.cause') end from operation o join attempt a using(attempt_id) where o.task=t.task_id and a.revision=t.head_rev order by o.rowid desc limit 1),
        'managed',json((select json_object('session',s.session_id,'id',u.turn_id,'phase',u.state) from session s join turn u using(session_id) where s.project_id=t.project_id and s.controller='managed:'||t.task_id||':'||t.head_rev and s.attempt_id is not null order by s.rowid desc limit 1)),
        'delivery',(select delivery_id from current_delivery d where d.project_id=t.project_id and d.task_id=t.task_id),
        'discoveries',(select json_group_array(json_object('id',q.proposal_id,'botId',q.bot_id,'title',s.title,'bot',b.name,'impact',f.impact,'status',f.status,
        'history',(select json_group_array(proposal_id) from proposal old where old.finding_id=f.finding_id),
        'recurrences',(select json_group_array(impact) from finding x where x.project_id=t.project_id and x.status='recurrent' and x.task_id=t.task_id and x.fingerprint=case when f.status='attached' then f.fingerprint else f.finding_id end)))
        from finding f join proposal q using(project_id,finding_id) join proposal_state s using(proposal_id) join bot b on b.bot_id=q.bot_id
        where f.project_id=t.project_id and f.task_id=t.task_id and (s.state='accepted' or (f.status='attached' and q.rowid=(select max(x.rowid) from proposal x where x.project_id=f.project_id and x.finding_id=f.finding_id)))),
        'roles',(select json_group_object(bot_id,role) from bot_role where project_id=t.project_id and task_id=t.task_id and revision=t.head_rev and state='active'),
        'executor',(select json_object('session',s.session_id,'provider',m.provider,'model',m.requested)
        from operation o join attempt a using(attempt_id) join session s using(project_id,attempt_id,binding_id)
        join model m using(binding_id) where o.project=t.project_id and a.project_id=t.project_id and o.task=t.task_id
        and a.task_id=t.task_id and a.revision=t.head_rev and o.stage not in ('failed','done') and m.role='executor' limit 1),
        'parent',(select parent_id from task_group where task_id=t.task_id and project_id=t.project_id),'deps',(select json_group_array(prerequisite_id) from dependency d where d.project_id=t.project_id and d.task_id=t.task_id),'attempt',(select attempt_id from operation o where o.task=t.task_id and stage not in ('failed','done') limit 1),'candidate',(select candidate from operation o where o.task=t.task_id and o.stage not in ('done','failed') limit 1)) from task t join revision r using(project_id,task_id) join progress g on g.task_id=t.task_id where t.project_id=?1 and head_rev=revision and (?2=0 or exists(select 1 from activity x join board_event using(project,seq) where x.project=?1 and x.seq>?2 and x.subject=t.task_id)) order by priority desc,display_no",
        params![p, start],
    )?;
    let notices = notices(db, p, &tasks, "id")?;
    for task in tasks.as_array_mut().ok_or("任务格式错误")? {
        task["notice"] = notices[task["id"].as_str().ok_or("任务缺少标识")?].clone();
    }
    let proposals = rows(
        db,
        // 合并提案整体采用。任一来源失去当前授权时，不再作为可决定项展示。
        "with visible as (
          select q.proposal_id from proposal q join live_bot_context l using(project_id,bot_id,scope_rev)
          join goal y using(project_id,goal_id,bot_id)
          where q.project_id=?1 and y.revision=q.goal_rev and y.state='confirmed'
          and (y.expires_at is null or y.expires_at>unixepoch('subsec')*1000)
        )
        select json_object('id',p.proposal_id,'botId',p.bot_id,'title',s.title,'goal',g.label,'reason',f.impact,'state',f.status,'task',p.task_id,'rev',p.expected_rev,
        'sources',(select json_group_array(json_object('id',a.proposal_id,'botId',a.bot_id,'bot',b.name,'title',z.title,'reason',m.impact))
        from finding m join proposal a using(project_id,finding_id) join proposal_state z using(proposal_id) join bot b on b.bot_id=a.bot_id
        where m.project_id=p.project_id and m.fingerprint=f.finding_id and m.status='merged' and z.state='open'),'bot',(select name from bot where bot_id=p.bot_id)) from proposal p join proposal_state s using(proposal_id) join finding f using(finding_id) join project_goal g on g.goal_id=p.goal_id and g.project=p.project_id and g.revision=p.goal_rev where p.project_id=?1 and s.state='open' and f.status in ('open','deferred')
        and p.proposal_id in visible and not exists (
          select 1 from finding m join proposal a using(project_id,finding_id) join proposal_state z using(proposal_id)
          where m.project_id=p.project_id and m.fingerprint=f.finding_id and m.status='merged'
          and z.state='open' and a.proposal_id not in visible
        )",
        [p],
    )?;
    let goals = rows(
        db,
        "select json_object('id',g.goal_id,'name',label,'status',coalesce((select state from schedule where goal_id=g.goal_id and project_id=g.project and state<>'done'),'pending')) from project_goal g join goal y on g.project=y.project_id and g.goal_id=y.goal_id and g.revision=y.revision where project=? and y.state='confirmed' and (expires_at is null or expires_at>unixepoch('subsec')*1000)",
        [p],
    )?;
    let bots = bots::list(db, p)?;
    let bot = db.query_row(
        "select exists(select 1 from live_bot_context where project_id=? and bot_id='general')",
        [p],
        |r| r.get::<_, bool>(0),
    )?;
    let memories = memory::preferences(db, p)?;
    let settings = memory::policy(db, p)?;
    let profile:String=db.query_row("select json_object('provider',provider,'model',model,'rev',revision) from profile where project=?",[p],|r|r.get(0))?;
    let profile: V = serde_json::from_str(&profile)?;
    Ok(
        json!({"repository":workspace::repository::view(db,p)?,"profile":profile,"project":p,"reset":start==0,"previous":previous,"more":more,"cursor":cursor,"feed":feed,"tasks":tasks,"proposals":proposals,"goals":goals,"bot":bot,"bots":bots,"memoryPolicy":settings,"memories":memories,"rev":rev,"paused":paused}),
    )
}
fn task_options(business: &Db, p: &str, options: &V) -> Result<V> {
    let priority = options["priority"]
        .as_i64()
        .filter(|n| (1..=3).contains(n))
        .ok_or("草稿优先级无效")?;
    let parent = &options["parent"];
    let deps = options["deps"].as_array().ok_or("草稿前置任务无效")?;
    let mut seen = std::collections::HashSet::new();
    let mut lookup =
        business.prepare_cached("select 1 from task where project_id=? and task_id=?")?;
    for dep in deps {
        let id = dep.as_str().ok_or("草稿前置任务无效")?;
        if !seen.insert(id) || !lookup.exists(params![p, id])? {
            return Err("请重新核对当前项目的前置任务".into());
        }
    }
    if !parent.is_null() && !lookup.exists(params![p, field(options, "parent", 64)?])? {
        return Err("请重新核对当前项目的父任务".into());
    }
    Ok(json!({"priority":priority,"parent":parent,"deps":deps}))
}
pub fn draft(db: &Db, business: &Db, p: &str, cmd: &str, b: &V) -> Result<V> {
    let mode = field(b, "mode", 48)?;
    if !["task", "note", "goal", "remember"].contains(&mode)
        && mode
            .strip_prefix("ask-")
            .or_else(|| mode.strip_prefix("run-"))
            .is_none_or(|k| uuid::Uuid::parse_str(k).is_err())
    {
        return Err("输入模式无效".into());
    }
    let (text,rev)=db.query_row("select text,revision from draft where project_id=?1 and mode=?2 and owner_id='local' and target_id='board'",params![p,mode],|r|Ok((r.get::<_,String>(0)?,r.get::<_,i64>(1)?))).optional()?.unwrap_or_default();
    if cmd == "draft" {
        let mut draft = json!({"text":text,"rev":rev});
        if mode == "task"
            && let Some(options) = db
                .query_row(
                    "select text from draft where owner_id='local' and project_id=? and mode='task'
                 and target_id='options' and revision=?",
                    params![p, rev],
                    |r| r.get::<_, String>(0),
                )
                .optional()?
        {
            draft["options"] = serde_json::from_str(&options)?;
        }
        return Ok(draft);
    }
    if b["rev"] != rev {
        return Err("另一窗口已更改草稿".into());
    }
    let s = b["text"]
        .as_str()
        .filter(|s| s.len() <= 32000)
        .ok_or("草稿过长")?;
    if matches!(mode, "note" | "remember") {
        memory::validate(s)?
    }
    let tx = db.unchecked_transaction()?;
    let time = now();
    tx.execute("insert into draft values('local',?1,?2,'board',?3,'[]',?4,?5) on conflict do update set text=excluded.text,revision=excluded.revision,updated_at=excluded.updated_at",params![p,mode,s,rev+1,time])?;
    if mode == "task" {
        // 正文和选项共用一个修订，旧客户端只保存正文时不能残留之前的关联。
        tx.execute(
            "delete from draft where owner_id='local' and project_id=? and mode='task' and target_id='options'",
            [p],
        )?;
        if let Some(options) = b.get("options") {
            let options = task_options(business, p, options)?;
            tx.execute(
                "insert into draft values('local',?,'task','options',?,'[]',?,?)",
                params![p, options.to_string(), rev + 1, time],
            )?;
        }
    }
    tx.commit()?;
    Ok(json!({"rev":rev+1}))
}
fn optional<'a>(v: &'a V, k: &str) -> Result<&'a str> {
    match v[k].as_str() {
        Some(s) if !s.trim().is_empty() => field(v, k, 4096),
        _ => Ok(""),
    }
}
fn relations(db: &Db, p: &str, t: &str, b: &V) -> Result<()> {
    if let Some(parent) = b.get("parent") {
        db.execute(
            "delete from task_group where project_id=? and task_id=?",
            params![p, t],
        )?;
        if !parent.is_null() {
            db.execute(
                "insert into task_group values(?,?,?)",
                params![p, t, field(b, "parent", 64)?],
            )?;
        }
    }
    if let Some(deps) = b.get("deps") {
        db.execute(
            "delete from dependency where project_id=? and task_id=?",
            params![p, t],
        )?;
        for dep in deps.as_array().ok_or("前置任务列表无效")? {
            db.execute(
                "insert into dependency select ?1,?2,?3,v.delivery_id,
                case when v.delivery_id is null then 'open' else 'verified' end,v.head_rev
                from (select 1) left join current_delivery v on v.project_id=?1 and v.task_id=?3",
                params![p, t, dep.as_str().ok_or("依赖无效")?],
            )?;
        }
    }
    Ok(())
}
fn create(db: &Db, p: &str, b: &V, source: Option<&str>, goal: Option<&str>) -> Result<String> {
    let t = id();
    let title = field(b, "title", 512)?;
    let priority = b["priority"].as_i64().unwrap_or(1).clamp(0, 3);
    db.execute("insert into task select ?1,?2,coalesce(max(display_no),0)+1,1,'pending',?3,?4 from task where project_id=?1",params![p,t,source,priority])?;
    db.execute(
        "insert into revision values(?1,?2,1,?3,?4,?5,?6,?7,'local')",
        params![
            p,
            t,
            goal,
            goal.map(|_| 1),
            title,
            optional(b, "scope")?,
            optional(b, "acceptance")?
        ],
    )?;
    relations(db, p, &t, b)?;
    state(db, p, &t, "pending", &format!("已建卡 · {title}"))?;
    Ok(t)
}
pub fn command(db: &Db, p: &str, cmd: &str, b: &V, receipt: &str, free: i64) -> Result<V> {
    let mut result = json!({"receipt":receipt});
    match cmd {
        "project" if p == "global" => {
            let key = id();
            let name = field(b, "name", 160)?;
            db.execute("insert into project values(?1,?1,?2,1)", params![key, name])?;
            db.execute("insert into control values(?1,1,0,0,'local')", [&key])?;
            db.execute("insert into profile values(?1,null,null,1)", [&key])?;
            memory::initialize(db, &key)?;
            emit(db, &key, "project", &key, "项目已建立")?;
            result["id"] = json!(key);
        }
        "profile" => {
            let (provider, model) = analysis::selection(b)?;
            let rev = b["rev"].as_i64().ok_or("缺少配置版本")?;
            if db.execute("update profile set provider=?1,model=?2,revision=revision+1 where project=?3 and revision=?4",params![provider,model,p,rev])?!=1{
                return Err("项目模型设置已改变，请重新打开".into());
            }
            emit(
                db,
                p,
                "profile",
                p,
                &format!("任务分析和普通执行默认使用 {provider} · {model}，已排队的消息保持原模型"),
            )?;
        }
        "reviseQuestion" => analysis::revise(db, p, b, receipt)?,
        "ask" => result = analysis::enqueue(db, p, b, receipt)?,
        "checkQuota" => analysis::check_quota(db, p, b)?,
        "interrupt" => analysis::cancel(db, p, b)?,
        "create" => result["id"] = json!(create(db, p, b, None, None)?),
        "edit" => {
            let t = field(b, "id", 64)?;
            let rev = b["rev"].as_i64().ok_or("缺修订")?;
            let title = field(b, "title", 512)?;
            let n=db.execute("update task set head_rev=head_rev+1,status='pending',priority=?4 where project_id=?1 and task_id=?2 and head_rev=?3 and status in ('pending','ready')",params![p,t,rev,b["priority"].as_i64().unwrap_or(1).clamp(0,3)])?;
            if n != 1 {
                return Err("当前任务已被其他操作修改，请重新核对".into());
            }
            db.execute("insert into revision select project_id,task_id,revision+1,goal_id,goal_rev,?4,?5,?6,'local' from revision where project_id=?1 and task_id=?2 and revision=?3",params![p,t,rev,title,optional(b,"scope")?,optional(b,"acceptance")?])?;
            relations(db, p, t, b)?;
            state_event(db, p, t, "pending", "修订已保存，确认后可列为待办", cmd)?;
        }
        "ready" | "reopen" => {
            let t = field(b, "id", 64)?;
            let rev = b["rev"].as_i64().ok_or("缺少修订")?;
            if cmd=="reopen" && db.query_row("select exists(select 1 from operation where task=? and stage not in ('done','failed'))",[t],|r|r.get::<_,bool>(0))? {
                return Err("当前执行或回收尚未结束".into());
            }
            if cmd == "reopen" {
                flow::invalidate(db, p, t)?;
                db.execute("insert into revision select project_id,task_id,revision+1,goal_id,goal_rev,title,scope,acceptance,'local' from revision where project_id=?1 and task_id=?2 and revision=?3",params![p,t,rev])?;
            }
            let count=db.execute("update task set status='ready',head_rev=head_rev+?4 where project_id=?1 and task_id=?2 and head_rev=?3 and ((?4=0 and status='pending') or (?4=1 and status in ('failed','stopped','delivered','blocked')))",params![p,t,rev,cmd=="reopen"])?;
            if count != 1 {
                return Err("卡片已变化，请刷新后重试".into());
            }
            let queued = cmd=="reopen" && db.execute(
                "insert into intent select 'rework-'||a.attempt_id,?1,'rework',a.task_id,a.attempt_id,'pending'
                 from attempt a join operation o using(attempt_id)
                 where a.project_id=?2 and a.task_id=?3 and a.revision=?4 and o.stage='failed'",
                params![receipt,p,t,rev])?==1;
            let pending=queued || db.query_row("select exists(select 1 from intent where action='rework' and target=? and outcome='pending')",[t],|r|r.get::<_,bool>(0))?;
            state_event(
                db,
                p,
                t,
                "ready",
                if pending && flow::repair_exhausted(db, p, t)? {
                    flow::REPAIR_STOP
                } else if pending {
                    "返工待发送 · 可修改任务或重新准备工作树，接收后重新复核"
                } else {
                    "已列为待办，派发前将核对依赖"
                },
                cmd,
            )?;
        }
        "note" => {
            let note = id();
            let text = field(b, "text", 4096)?;
            db.execute(
                "insert into note values(?1,?2,?3,?4)",
                params![note, p, text, now()],
            )?;
            memory::discussion(db, p, &note, text, b, receipt)?;
            emit(db, p, "note", &note, text)?;
        }
        "pause" => {
            let rev = control(db, p)?.0;
            let paused = b["enabled"].as_bool().ok_or("开关无效")?;
            if b["rev"] != rev {
                return Err("控制状态已变化".into());
            }
            db.execute(
                "insert into control values(?1,?2,0,?3,'local')",
                params![p, rev + 1, paused],
            )?;
            emit(
                db,
                p,
                "control",
                p,
                if paused {
                    "项目已暂停，停止新派发"
                } else {
                    "项目已恢复"
                },
            )?;
        }
        "botModel" | "role" | "skill" | "checkAcceptance" => bots::command(db, p, cmd, b)?,
        "domain" => {
            let key = id();
            let name = field(b, "name", 120)?;
            if db.query_row(
                "select exists(select 1 from bot where name=?1)",
                [name],
                |r| r.get::<_, bool>(0),
            )? {
                return Err("此名称已使用，可直接绑定已有 Bot".into());
            }
            db.execute(
                "insert into bot select ?1,instance_id,'domain',?2,1,'enabled',?3 from root",
                params![key, name, now()],
            )?;
            db.execute("insert into bot_revision values(?1,1,?2,'已绑定项目内提出建议',null,'local','新建')",params![key,field(b,"purpose",1000)?])?;
            bind(db, p, &key, true)?;
            result["id"] = json!(key);
        }
        "bot" => bind(
            db,
            p,
            b["id"].as_str().unwrap_or("general"),
            b["enabled"].as_bool().ok_or("开关无效")?,
        )?,
        "reviewGoal" | "revokeGoal" => {
            let g = field(b, "id", 64)?;
            if cmd == "revokeGoal" {
                if db.execute("update goal set state='revoked' where project_id=?1 and goal_id=?2 and state='confirmed'",params![p,g])?==0 {return Err("目标已撤销".into())}
                db.execute("update schedule set state='revoked' where project_id=?1 and goal_id=?2 and state='pending'",params![p,g])?;
                discovery::expire(db, p, g, now())?;
                emit(db, p, cmd, g, "已撤销目标，停止复查")?;
            } else {
                if control(db,p)?.1 || !db.query_row("select exists(select 1 from goal g join live_bot_context using(project_id,bot_id,scope_rev)
                where project_id=?1 and goal_id=?2 and g.state='confirmed' and (expires_at is null or expires_at>?3)
                and not exists(select 1 from schedule s where s.goal_id=g.goal_id and s.project_id=g.project_id and s.state<>'done' and (s.state<>'pending' or s.deadline<=?3)))",params![p,g,now()],|r|r.get::<_,bool>(0))? {return Err("目标暂停或计划已停止".into())}
                emit(db, p, cmd, g, "请求核对目标缺口，同窗合并")?;
            }
        }
        "goal" => {
            let bot = b["bot"].as_str().unwrap_or("general");
            if !db.query_row(
                "select exists(select 1 from live_bot_context where project_id=?1 and bot_id=?2)",
                params![p, bot],
                |r| r.get::<_, bool>(0),
            )? {
                return Err("请先启用项目 Bot".into());
            }
            let title = field(b, "text", 460)?;
            let g = id();
            if db.query_row(
                "select exists(select 1 from project_goal x join goal y on y.goal_id=x.goal_id and y.project_id=x.project and y.revision=x.revision where x.project=?1 and x.label=?2 and y.bot_id=?3 and y.state='confirmed' and (y.expires_at is null or y.expires_at>unixepoch('subsec')*1000))",
                params![p, title,bot],
                |r| r.get::<_, bool>(0),
            )? {
                return Err("此 Bot 已跟踪这个目标".into());
            }
            db.execute(
                "insert into goal values(?1,?2,1,?4,1,?3,'local',null,'confirmed')",
                params![p, g, receipt, bot],
            )?;
            db.execute(
                "insert into project_goal values(?1,?2,1,?3,null)",
                params![p, g, title],
            )?;
            result["id"] = json!(g);
            emit(db, p, "goal", &g, &format!("已确认目标 · {title}"))?;
        }
        "finding" => result["id"] = json!(discovery::change(db, p, b)?),
        "adopt" | "dismiss" => {
            let key = field(b, "id", 64)?;
            let (title,goal,finding,target):(String,String,String,Option<String>)=db.query_row("select s.title,p.goal_id,p.finding_id,p.task_id from proposal p join proposal_state s using(proposal_id) join finding f using(project_id,finding_id) where p.project_id=?1 and p.proposal_id=?2 and s.state='open' and f.status='open'",params![p,key],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?))).optional()?.ok_or("提案已处理或过期，请刷新")?;
            if cmd == "adopt" {
                discovery::active(db, p, key)?;
                if target.is_some(){
                    if !db.query_row("select exists(select 1 from proposal join task using(project_id,task_id) where project_id=?1 and proposal_id=?2 and head_rev=expected_rev)",params![p,key],|r|r.get::<_,bool>(0))?{
                        return Err("关联提案过期，请重新核对原卡修订".into());
                    }
                } else if db.query_row(
                    // 和发现目标缺口时一样，按当前修订核对主提案及每个归并来源。
                    "select exists(
                        select 1 from task t join revision r using(project_id,task_id)
                        join proposal q using(project_id) join finding f using(project_id,finding_id)
                        join proposal_state s using(proposal_id)
                        where t.project_id=?1 and t.head_rev=r.revision
                        and (f.finding_id=?2 or (f.fingerprint=?2 and f.status='merged'))
                        and s.state='open' and (r.title=s.title or r.goal_id=q.goal_id)
                    )",
                    params![p, finding],
                    |r| r.get::<_, bool>(0),
                )? {
                    return Err("已有同名任务或关联任务，请核对原卡".into());
                }
                let d = id();
                db.execute("insert into decision(decision_id,actor_id,project_id,action,target_digest,expiry,uses) values(?1,'local',?2,'adopt',?3,?4,1)",params![d,p,key,now()+60000])?;
                db.execute(
                    "insert into decision_use values(?1,1,?2,?3,'adopt',null,?4,?5)",
                    params![d, receipt, p, key, now()],
                )?;
                let t = if let Some(t) = target {
                    t
                } else {
                    create(
                        db,
                        p,
                        &json!({"title":title,"acceptance":"按原目标复查"}),
                        Some(key),
                        Some(&goal),
                    )?
                };
                db.execute("update proposal set adopter='local',task_id=?1,decision_id=?2,consumed_at=?3 where proposal_id=?4",params![t,d,now(),key])?;
                discovery::resolve(db, p, &finding, Some(&t))?;
                result["id"] = json!(t);
            } else {
                discovery::resolve(db, p, &finding, None)?
            }
            db.execute(
                "update proposal_state set state=?1 where proposal_id=?2",
                params![
                    if cmd == "adopt" {
                        "accepted"
                    } else {
                        "dismissed"
                    },
                    key
                ],
            )?;
        }
        "lesson" => experience::change(db, p, b)?,
        "maintenance" => experience::maintain(db, p, b)?,
        "memoryPolicy" => memory::configure(db, p, b)?,
        "correct" | "remember" => memory::remember(db, p, field(b, "text", 1024)?)?,
        "forget" => emit(
            db,
            p,
            "forget",
            field(b, "id", 64)?,
            "来源已遗忘，后续不再引用",
        )?,
        "bindRepository" => {
            workspace::repository::bind(db, p, b, receipt)?;
            result["repository"] = b.clone();
        }
        "unbindRepository" => workspace::repository::unbind(db, p)?,
        "prepareTask" | "retryCleanup" | "cancel" => flow::command(db, p, cmd, b, receipt, free)?,
        _ => return Err("不支持此命令".into()),
    }
    Ok(result)
}
fn bind(db: &Db, p: &str, bot: &str, enabled: bool) -> Result<()> {
    let name: String = db.query_row(
        "select name from bot where bot_id=? and state='enabled'",
        [bot],
        |r| r.get(0),
    )?;
    let rev: i64 = db.query_row(
        "select coalesce(max(control_rev),0)+1 from bot_control where project_id=?1 and bot_id=?2",
        params![p, bot],
        |r| r.get(0),
    )?;
    if rev == 1 {
        if !enabled {
            return Err("尚未绑定".into());
        }
        db.execute(
            "insert into bot_project values(?1,?2,1,1,'本项目目标',null,'active')",
            params![p, bot],
        )?;
    }
    db.execute(
        "insert into bot_control values(?1,?2,1,?3,?4,'local')",
        params![p, bot, rev, !enabled],
    )?;
    db.execute(
        "insert into bot_context values(?1,?2,?3,1,?4)",
        params![id(), p, bot, rev],
    )?;
    emit(
        db,
        p,
        "bot",
        bot,
        &format!(
            "{} · {}",
            name,
            if enabled {
                "已启用，仅提出建议"
            } else {
                "已暂停"
            }
        ),
    )
}

#[cfg(test)]
mod replay_tests {
    use super::*;
    struct Temp(PathBuf);
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    #[test]
    fn v16() -> Result<()> {
        let dir = Temp(test_dir().join(id()));
        fs::create_dir(&dir.0)?;
        let mut app = App::open(dir.0.clone())?;
        let mut call = |p: &str, cmd: &str, b: V| {
            app.call(&json!({"cmd":cmd,"project":p,"request":id(),"body":b}))
        };
        let a = call("global", "project", json!({"name":"同名"}))?;
        let p = a["id"].as_str().unwrap();
        let t = call(p, "create", json!({"title":"手动"}))?;
        let role = json!({"id":t["id"],"rev":1,"bot":"general","role":"lead"});
        assert!(call(p, "role", role.clone()).is_err());
        call(p, "bot", json!({"enabled":true}))?;
        let view = call(p, "read", json!({}))?;
        let ctx = &view["bots"][0]["context"];
        call(
            p,
            "role",
            json!({"id":t["id"],"rev":1,"bot":"general","role":"lead","context":ctx}),
        )?;
        let other = call(p, "domain", json!({"name":"协作","purpose":"补充"}))?;
        let view = call(p, "read", json!({}))?;
        let y = &view["bots"][1];
        assert_eq!(y["id"], other["id"]);
        let mut assist =
            json!({"id":t["id"],"rev":1,"bot":y["id"],"role":"assist","context":y["context"]});
        call(p, "role", assist.clone())?;
        let check = json!({"id":t["id"],"rev":1,"bot":"general","context":ctx});
        assert!(call(p, "checkAcceptance", check.clone()).is_err());
        let grant = json!({"bot":"general","context":ctx,"enabled":true});
        call(p, "skill", grant.clone())?;
        for (provider, model) in [("codex", "first"), ("claude", "second")] {
            call(
                p,
                "botModel",
                json!({"bot":"general","context":ctx,"provider":provider,"model":model}),
            )?;
        }
        call(p, "checkAcceptance", check.clone())?;
        assert!(call(p, "checkAcceptance", assist.clone()).is_err());
        let view = call(p, "read", json!({}))?;
        assert_eq!(view["tasks"][0]["roles"]["general"], "lead");
        assert_eq!(
            view["tasks"][0]["roles"][y["id"].as_str().unwrap()],
            "assist"
        );
        assert_eq!(view["bots"][0]["model"], "second");
        assert_eq!(view["profile"]["model"], V::Null);
        let b = call("global", "project", json!({"name":"同名"}))?;
        let q = b["id"].as_str().unwrap();
        call(q, "bot", json!({"enabled":true}))?;
        assert!(call(q, "skill", grant.clone()).is_err());
        let other_view = call(q, "read", json!({}))?;
        assert_eq!(other_view["bots"][0]["skill"], false);
        assert_eq!(other_view["bots"][0]["model"], V::Null);
        call(q, "bot", json!({"enabled":false}))?;
        call(p, "checkAcceptance", check.clone())?;
        call(
            p,
            "skill",
            json!({"bot":"general","context":ctx,"enabled":false}),
        )?;
        assert!(call(p, "checkAcceptance", check.clone()).is_err());
        call(p, "skill", grant.clone())?;
        call(p, "bot", json!({"enabled":false}))?;
        assert!(call(p, "checkAcceptance", check).is_err());
        assist["role"] = json!("lead");
        call(p, "role", assist)?;
        call(p, "bot", json!({"enabled":true}))?;
        assert!(call(p, "skill", grant).is_err());
        let view = call(p, "read", json!({}))?;
        assert_eq!(view["bots"][0]["skill"], false);
        assert_eq!(view["bots"][0]["model"], "second");
        assert_eq!(
            view["tasks"][0]["roles"],
            json!({(y["id"].as_str().unwrap()):"lead"})
        );
        assert_eq!(view["tasks"][0]["status"], "pending");
        assert_eq!(view["tasks"][0]["rev"], 1);
        call(p, "bot", json!({"id":y["id"],"enabled":false}))?;
        let paused = call(p, "read", json!({}))?;
        call(
            p,
            "role",
            json!({"bot":y["id"],"context":paused["bots"][1]["context"],"id":t["id"],"rev":1,"role":"none"}),
        )?;
        let cleared = call(p, "read", json!({"after":paused["cursor"]}))?;
        assert_eq!(cleared["tasks"][0]["roles"], json!({}));
        assert_eq!(cleared["bots"][1]["active"], 0);
        call(p, "edit", json!({"id":t["id"],"rev":1,"title":"手动修订"}))?;
        assert!(call(p,"role",json!({"bot":"general","context":view["bots"][0]["context"],"id":t["id"],"rev":1,"role":"lead"})).is_err());
        Ok(())
    }
    #[test]
    fn replay_after_disconnect() -> Result<()> {
        let dir = Temp(test_dir().join(id()));
        fs::create_dir(&dir.0)?;
        let mut app = App::open(dir.0.clone())?;
        let create =
            || json!({"cmd":"project","project":"global","request":id(),"body":{"name":"断线"}});
        let project = app.call(&create())?;
        let p = project["id"].as_str().unwrap();
        let read = |after: V| json!({"cmd":"read","project":p,"body":{"after":after}});
        let first = app.call(&read(V::Null))?;
        assert!(first["capacity"].is_string());
        let after = first["cursor"].clone();
        let idle = app.call(&read(after.clone()))?;
        assert_eq!(idle["unchanged"], true);
        assert!(idle["capacity"].is_string());
        let tx = app.db.transaction()?;
        for i in 0..121 {
            emit(&tx, p, "delta", "same", &i.to_string())?;
        }
        tx.commit()?;
        let page = app.call(&read(after.clone()))?;
        assert_eq!(page["partial"], true);
        assert!(page.get("capacity").is_none());
        assert_eq!(page["feed"][99]["text"], "0");
        assert_eq!(page["previous"], after);
        assert_eq!(page["more"], true);
        drop(app);
        let mut app = App::open(dir.0.clone())?;
        assert_eq!(app.call(&read(after))?, page);
        let end = app.call(&read(page["cursor"].clone()))?;
        assert_eq!(end["feed"].as_array().unwrap().len(), 21);
        assert_eq!(end["feed"][0]["text"], "120");
        let ack = |cursor: &V| json!({"cmd":"ackBoard","project":p,"body":{"cursor":cursor}});
        assert_eq!(
            app.db
                .query_row("select count(*) from cursor", [], |r| r.get::<_, i64>(0))?,
            0
        );
        app.call(&ack(&page["cursor"]))?;
        app.call(&ack(&end["cursor"]))?;
        app.call(&ack(&end["cursor"]))?;
        assert!(app.call(&ack(&page["cursor"])).is_err());
        app.call(&json!({"cmd":"create","project":p,"request":id(),"body":{"title":"新卡"}}))?;
        let mixed = app.call(&read(end["cursor"].clone()))?;
        assert_eq!(mixed["reset"], false);
        assert_eq!(mixed["tasks"][0]["title"], "新卡");
        assert_eq!(
            app.db
                .query_row("select cursor_token from cursor", [], |r| r
                    .get::<_, String>(0))?,
            end["cursor"].as_str().unwrap()
        );
        Ok(())
    }

    #[test]
    fn hidden_batches_and_revocation() -> Result<()> {
        let dir = Temp(test_dir().join(id()));
        fs::create_dir(&dir.0)?;
        let mut app = App::open(dir.0.clone())?;
        let create =
            || json!({"cmd":"project","project":"global","request":id(),"body":{"name":"测试"}});
        let project = app.call(&create())?;
        let p = project["id"].as_str().unwrap();
        let q = app.call(&create())?;
        let read = |after: &V| json!({"cmd":"read","project":p,"body":{"after":after}});
        let initial = app.call(&read(&V::Null))?;
        let after = &initial["cursor"];
        let (updates, rx) = mpsc::sync_channel(1);
        let (mut sent, mut grant) = (0, 0);
        assert!(notify(&app.db, &updates, &mut sent, &mut grant)?);
        rx.try_recv()?;
        let before = sent;
        let tx = app.db.transaction()?;
        for _ in 0..201 {
            emit(&tx, p, "internal", "same", "不可见")?;
        }
        tx.commit()?;
        assert!(notify(&app.db, &updates, &mut sent, &mut grant)?);
        assert_eq!(sent - before, 201);
        assert!(rx.try_recv().is_err());
        let empty = app.call(&read(after))?;
        assert_eq!(empty["unchanged"], true);
        assert_eq!(&empty["cursor"], after);
        assert!(empty.get("feed").is_none());
        for i in 0..20 {
            if i == 9 {
                emit(&app.db, p, "internal", "same", "不可见")?;
            }
            emit(&app.db, p, "tool", "same", &format!("工具{i}"))?;
        }
        updates.send("占满".into())?;
        let before = sent;
        assert!(!notify(&app.db, &updates, &mut sent, &mut grant)?);
        assert_eq!(sent, before);
        rx.try_recv()?;
        assert!(notify(&app.db, &updates, &mut sent, &mut grant)?);
        assert_eq!(
            serde_json::from_str::<V>(&rx.try_recv()?)?,
            json!({"committed":[p],"invalidate":[]})
        );
        let page = app.call(&read(after))?;
        assert_eq!(page["partial"], true);
        assert!(page.get("tasks").is_none());
        assert!(!page.to_string().contains("不可见"));
        let items = page["feed"].as_array().unwrap();
        assert_eq!(items.len(), 20);
        assert_eq!(
            items
                .iter()
                .map(|x| x["id"].as_str().unwrap())
                .collect::<std::collections::HashSet<_>>()
                .len(),
            20
        );
        let ack = json!({"cmd":"ackBoard","project":p,"body":{"cursor":page["cursor"]}});
        let mut wrong = ack.clone();
        wrong["project"] = q["id"].clone();
        assert!(app.call(&wrong).is_err());
        app.db
            .execute("insert into board_grant(project,allowed) values(?,0)", [p])?;
        emit(&app.db, p, "tool", "same", "撤权后")?;
        assert!(notify(&app.db, &updates, &mut sent, &mut grant)?);
        assert_eq!(
            serde_json::from_str::<V>(&rx.try_recv()?)?,
            json!({"committed":[],"invalidate":[p]})
        );
        assert!(app.call(&read(after)).is_err());
        assert!(app.call(&ack).is_err());
        assert!(
            app.call(&json!({"cmd":"history","project":p,"body":{"id":"same"}}))
                .is_err()
        );
        app.db
            .execute("insert into board_grant(project,allowed) values(?,1)", [p])?;
        assert!(app.call(&ack).is_err());
        let reset = app.call(&read(after))?;
        assert_eq!(reset["reset"], true);
        assert_ne!(reset["cursor"], page["cursor"]);
        assert!(!reset.to_string().contains("不可见"));
        Ok(())
    }
}

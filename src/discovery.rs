use super::*;
use board::emit;

// 主发现按项目和可复现样例判重。归并来源保留独立的目标、证据和提案，指向主发现。
pub fn report(
    db: &Db,
    p: &str,
    goal: &str,
    rev: i64,
    title: &str,
    fixture: Option<&str>,
    impact: &str,
) -> Result<()> {
    let fingerprint = fixture.map_or_else(
        || hash(format!("goal:{title}")),
        |raw| hash(format!("layout-v1:{raw}")),
    );
    let parent:Option<(String,String,Option<String>)>=db.query_row("select f.finding_id,f.status,f.task_id from finding f join proposal q using(project_id,finding_id) join goal g on g.project_id=q.project_id and g.goal_id=q.goal_id and g.revision=q.goal_rev
 where f.project_id=?1 and f.fingerprint=?2 and (f.status='linked' or (f.status in ('open','deferred','ignored') and g.state='confirmed' and (g.expires_at is null or g.expires_at>?3))) order by f.status='linked' desc limit 1",params![p,fingerprint,now()],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).optional()?;
    let f = id();
    let key = id();
    let (group, status, task) = match &parent {
        Some((root, state, t)) => (
            root,
            match state.as_str() {
                "linked" => "attached",
                "ignored" => "ignored_source",
                _ => "merged",
            },
            t.as_deref(),
        ),
        None => (&fingerprint, "open", None),
    };
    db.execute("insert into finding select ?1,project_id,bot_id,null,?2,?3,?4,?5 from goal where project_id=?6 and goal_id=?7 and revision=?8",params![f,group,task,impact,status,p,goal,rev])?;
    db.execute("insert into proposal(proposal_id,project_id,finding_id,bot_id,scope_rev,goal_id,goal_rev)
 select ?1,project_id,?2,bot_id,scope_rev,goal_id,revision from goal where project_id=?3 and goal_id=?4 and revision=?5",params![key,f,p,goal,rev])?;
    db.execute(
        "insert into proposal_state values(?1,?2,?3)",
        params![
            key,
            title,
            if status == "open" || status == "merged" {
                "open"
            } else {
                "dismissed"
            }
        ],
    )?;
    let action = if parent.is_some() {
        "归并同源发现"
    } else {
        "发现目标缺口"
    };
    emit(
        db,
        p,
        "proposal",
        &key,
        &format!("{action} · {title} · {impact}"),
    )?;
    if let Some(t) = task {
        emit(
            db,
            p,
            "attached",
            t,
            &format!("原卡新增同源证据 · {title} · {key}"),
        )?;
    }
    Ok(())
}

pub fn active(db: &Db, p: &str, key: &str) -> Result<()> {
    if board::control(db,p)?.2 || !db.query_row("select exists(select 1 from proposal q join live_bot_context l using(project_id,bot_id,scope_rev) join goal g using(project_id,goal_id,bot_id) where q.proposal_id=?1 and q.project_id=?2 and g.revision=q.goal_rev and g.state='confirmed' and (g.expires_at is null or g.expires_at>?3))",params![key,p,now()],|r|r.get::<_,bool>(0))?{
 return Err("项目、目标或 Bot 已暂停或过期，请恢复后重新核对".into());
 }
    Ok(())
}

pub fn change(db: &Db, p: &str, b: &V) -> Result<String> {
    let key = field(b, "id", 64)?;
    let op = field(b, "op", 32)?;
    let (f,state,title):(String,String,String)=db.query_row("select finding_id,f.status,s.title from proposal q join finding f using(project_id,finding_id) join proposal_state s using(proposal_id) where q.project_id=?1 and q.proposal_id=?2 and s.state='open'",params![p,key],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?)))?;
    active(db, p, key)?;
    let mut next = key.to_owned();
    let detail = match (op, state.as_str()) {
        ("merge", "open") => {
            let into = field(b, "into", 64)?;
            active(db, p, into)?;
            if db.execute("update finding set status='merged', fingerprint=(select finding_id from proposal where proposal_id=?1)
 where finding_id=?2 and exists(select 1 from proposal q join finding f using(project_id,finding_id) join proposal_state s using(proposal_id) where q.project_id=?3 and q.proposal_id=?1 and s.state='open' and f.status='open' and f.finding_id<>?2)
 and not exists(select 1 from finding where project_id=?3 and fingerprint=?2 and status='merged')
 and exists(select 1 from proposal where proposal_id=?4 and task_id is null)",params![into,f,p,key])?!=1{return Err("仅可将未关联的单条发现归并至其他有效提案".into())}
            format!("已归并至提案 {into}")
        }
        ("split", "merged") => {
            let root: String = db.query_row(
                "select fingerprint from finding where finding_id=?",
                [&f],
                |r| r.get(0),
            )?;
            db.execute(
                "update finding set status='open',fingerprint=?1 where finding_id=?2",
                params![hash(&f), f],
            )?;
            format!("已拆开 · 原发现 {root}")
        }
        ("defer", "open") | ("resume", "deferred") => {
            db.execute(
                "update finding set status=?1 where finding_id=?2",
                params![if op == "defer" { "deferred" } else { "open" }, f],
            )?;
            if op == "defer" {
                "已暂缓".into()
            } else {
                "已恢复".into()
            }
        }
        ("link", "open") => {
            let t = field(b, "task", 64)?;
            let rev = b["rev"].as_i64().ok_or("缺少原卡修订")?;
            next = id();
            // 换用新提案号，避免旧窗口的建卡点击变成关联许可。
            if db.execute("insert into proposal(proposal_id,project_id,finding_id,bot_id,scope_rev,goal_id,goal_rev,task_id,expected_rev)
 select ?1,q.project_id,q.finding_id,q.bot_id,q.scope_rev,q.goal_id,q.goal_rev,t.task_id,t.head_rev from proposal q join task t using(project_id)
 where q.proposal_id=?2 and t.task_id=?3 and t.head_rev=?4",params![next,key,t,rev])?!=1{return Err("原卡已变化，请刷新".into())}
            db.execute(
                "update proposal_state set state='dismissed' where proposal_id=?",
                [key],
            )?;
            db.execute(
                "insert into proposal_state values(?,?,'open')",
                params![next, title],
            )?;
            format!("待确认关联 · {t} 修订 {rev} · 原提案 {key}")
        }
        _ => return Err("发现已变化，请刷新".into()),
    };
    emit(db, p, "finding", &next, &format!("{title} · {detail}"))?;
    Ok(next)
}

pub fn resolve(db: &Db, p: &str, f: &str, task: Option<&str>) -> Result<()> {
    let sources=rows(db,"select json_object('key',q.proposal_id,'title',s.title,'bot',b.name) from finding f join proposal q using(project_id,finding_id) join proposal_state s using(proposal_id) join bot b on b.bot_id=q.bot_id
 where f.project_id=?1 and (f.finding_id=?2 or (f.fingerprint=?2 and f.status='merged')) and s.state='open'",params![p,f])?;
    for source in sources.as_array().unwrap() {
        let key = field(source, "key", 64)?;
        let title = format!(
            "{} · {}",
            field(source, "bot", 512)?,
            field(source, "title", 512)?
        );
        if let Some(t) = task {
            active(db, p, key)?;
            emit(db, p, "linked", t, &format!("已关联发现 · {title} · {key}"))?;
            emit(db, p, "linked", key, &format!("{title} · 已关联原卡 {t}"))?;
        } else {
            emit(db, p, "dismiss", key, &format!("已忽略提案 · {title}"))?;
        }
    }
    db.execute("update finding set task_id=?1,status=case when finding_id=?2 then iif(?1 is null,'ignored','linked') else iif(?1 is null,'ignored_source','attached') end where project_id=?3 and (finding_id=?2 or (fingerprint=?2 and status='merged'))",params![task,f,p])?;
    db.execute("update proposal_state set state='dismissed' where state='open' and proposal_id in (select proposal_id from proposal join finding using(project_id,finding_id) where project_id=?1 and fingerprint=?2 and status in ('attached','ignored_source'))",params![p,f])?;
    Ok(())
}

pub fn recur(db: &Db, p: &str, b: &V) -> Result<String> {
    let t = field(b, "id", 64)?;
    let delivery = field(b, "delivery", 64)?;
    let version = field(b, "version", 128)?;
    let proposal = field(b, "proposal", 64)?;
    let root:String=db.query_row("select f.finding_id from current_delivery d join finding f using(project_id,task_id) join proposal q using(project_id,finding_id)
    where d.project_id=?1 and d.task_id=?2 and d.delivery_id=?3 and f.status='linked' and q.proposal_id=?4 and q.consumed_at is not null",params![p,t,delivery,proposal],|r|r.get(0)).optional()?.ok_or("原卡交付或提案已变化")?;
    let text = format!("模拟复发 · 版本 {version} · 交付 {delivery} · 仅记录，待核实");
    if let Some(old)=db.query_row("select finding_id from finding where project_id=? and fingerprint=? and status='recurrent' and impact=?",params![p,root,text],|r|r.get::<_,String>(0)).optional()?{
        return Ok(old)
    }
    let key = id();
    db.execute(
        "insert into finding values(?1,?2,null,null,?3,?4,?5,'recurrent')",
        params![key, p, root, t, text],
    )?;
    emit(db, p, "recurrence", t, &text)?;
    emit(db, p, "recurrence", proposal, &text)?;
    let attached=rows(db,"select json_object('key',q.proposal_id) from finding f join proposal q using(project_id,finding_id)
        where f.project_id=? and f.task_id=? and f.status='attached' and f.fingerprint=?
        and q.rowid=(select max(x.rowid) from proposal x where x.project_id=f.project_id and x.finding_id=f.finding_id)",params![p,t,root])?;
    for source in attached.as_array().unwrap() {
        emit(db, p, "recurrence", field(source, "key", 64)?, &text)?;
    }
    Ok(key)
}

// 撤销或过期只移除该目标的待处理来源。主来源失效时保留其他 Bot 的证据。
pub fn expire(db: &Db, p: &str, goal: &str, at: i64) -> Result<()> {
    let root:Option<(String,String,String)>=db.query_row("select f.finding_id,f.fingerprint,f.status from finding f join proposal q using(project_id,finding_id) join goal g on g.project_id=q.project_id and g.goal_id=q.goal_id and g.revision=q.goal_rev
 where f.project_id=?1 and q.goal_id=?2 and (g.state<>'confirmed' or g.expires_at<=?3) and f.status in ('merged','open','deferred')",params![p,goal,at],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).optional()?;
    let Some((f, fp, state)) = root else {
        return Ok(());
    };
    db.execute(
        "update finding set status='expired' where finding_id=?",
        [&f],
    )?;
    db.execute("update proposal_state set state='dismissed' where proposal_id in (select proposal_id from proposal where finding_id=?)",[&f])?;
    if let Some(next)=db.query_row("select finding_id from finding where project_id=?1 and fingerprint=?2 and status='merged' order by rowid limit 1",params![p,f],|r|r.get::<_,String>(0)).optional()?{
 db.execute("update finding set fingerprint=?1,status=?2 where finding_id=?3",params![fp,state,next])?;
 db.execute("update finding set fingerprint=?1 where project_id=?2 and fingerprint=?3 and status='merged'",params![next,p,f])?;
 }
    emit(
        db,
        p,
        "expired",
        goal,
        &format!("目标失效，撤回待处理来源 · {f}"),
    )
}

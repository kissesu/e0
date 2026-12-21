use super::*;
use board::emit;

pub const DAY: i64 = 86_400_000;
const WEEK: i64 = 7 * DAY;
const PROJECT_LIMIT: i64 = 16;
const WINDOW: i64 = 60_000;

struct Plan {
    id: String,
    window: String,
    project: String,
    goal: String,
    title: String,
    fixture: Option<String>,
    started: i64,
    due: i64,
    deadline: i64,
    spent: i64,
    limit: i64,
    cursor: i64,
    last: i64,
    context: String,
    revision: i64,
    prior_cards: Option<String>,
}

// 在看板写事务内每轮至多结算一个窗口。旧预览中尚未建计划的目标也从确认时间起算。
pub fn observe(db: &Db, at: i64) -> Result<()> {
    db.execute("insert into schedule
        select g.goal_id,'1',g.bot_id,g.project_id,g.goal_id,g.revision,'goal',a.created,
        a.created+7*?1,a.created+30*?1,6,0,'pending',l.bot_ctl_ref
        from goal g join live_bot_context l using(project_id,bot_id,scope_rev)
        join readable_project p using(project_id)
        join activity a on a.project=g.project_id and a.subject=g.goal_id and a.kind='goal'
        where g.state='confirmed' and (g.expires_at is null or g.expires_at>?2)
        and (select paused from control where project_id=g.project_id order by control_rev desc limit 1)=0
        and not exists(select 1 from schedule where plan_id=g.goal_id)
        order by a.created limit 1",params![DAY,at])?;
    let mut expire=db.prepare_cached("update schedule set state='expired'
        where state='pending' and plan_id=goal_id and (deadline<=?1 or not exists(
        select 1 from goal g where g.project_id=schedule.project_id and g.goal_id=schedule.goal_id
        and g.revision=schedule.goal_rev and g.state='confirmed' and (g.expires_at is null or g.expires_at>?1)))
        returning project_id,goal_id")?;
    let expired = expire
        .query_map([at], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for (p, g) in expired {
        emit(db, &p, "research", &g, "计划或目标已失效，停止复查")?;
    }
    let mut stmt=db.prepare_cached("select s.plan_id,s.window_id,s.project_id,s.goal_id,x.label,x.fixture,
        first.earliest,s.due,s.deadline,s.spent,s.max_count,
        coalesce(json_extract(r.controls,'$.cursor'),0),coalesce(json_extract(r.controls,'$.at'),first.earliest),l.bot_ctl_ref,g.revision,
        json_extract(r.controls,'$.cards')
        from schedule s join schedule first on first.plan_id=s.plan_id and first.window_id='1'
        join goal g on g.project_id=s.project_id and g.goal_id=s.goal_id and g.revision=s.goal_rev and g.bot_id=s.bot_id
        join project_goal x on x.project=g.project_id and x.goal_id=g.goal_id and x.revision=g.revision
        join live_bot_context l on l.project_id=g.project_id and l.bot_id=g.bot_id and l.scope_rev=g.scope_rev
        join readable_project p on p.project_id=s.project_id
        left join research r on r.plan_id=s.plan_id and r.window_id=cast(s.spent as text)
        where s.plan_id=s.goal_id and s.state='pending' and s.earliest<=?1 and s.deadline>?1
        and (select paused from control where project_id=s.project_id order by control_rev desc limit 1)=0
        and (s.spent=0 or s.due<=?1 or (?1-first.earliest)/?2 >
            (json_extract(r.controls,'$.at')-first.earliest)/?2
            or exists(select 1 from activity a where a.project=s.project_id
              and a.seq>json_extract(r.controls,'$.cursor')
              and a.kind in ('goal','reviewGoal','remember','pending','ready','delivered','failed','blocked','cleanup')))
        order by s.due,s.plan_id")?;
    let plans = stmt.query_map([at, WEEK], |r| {
        Ok(Plan {
            id: r.get(0)?,
            window: r.get(1)?,
            project: r.get(2)?,
            goal: r.get(3)?,
            title: r.get(4)?,
            fixture: r.get(5)?,
            started: r.get(6)?,
            due: r.get(7)?,
            deadline: r.get(8)?,
            spent: r.get(9)?,
            limit: r.get(10)?,
            cursor: r.get(11)?,
            last: r.get(12)?,
            context: r.get(13)?,
            revision: r.get(14)?,
            prior_cards: r.get(15)?,
        })
    })?;
    for plan in plans {
        if check(db, &plan?, at)? {
            break;
        }
    }
    Ok(())
}

fn check(db: &Db, s: &Plan, at: i64) -> Result<bool> {
    let p = &s.project;
    let g = &s.goal;
    let mut reasons = Vec::new();
    let mut signals=db.prepare_cached("select reason,max(seq) from (
        select a.seq,case
        when a.subject=?2 and a.kind='goal' then '目标变化'
        when a.subject=?2 and a.kind='reviewGoal' then '用户请求'
        when a.kind='remember' and exists(select 1 from current_memory m where m.scope=?1 and m.memory_id=a.subject) then '知识变化'
        when exists(select 1 from task t join revision r using(project_id,task_id)
          where t.project_id=?1 and t.task_id=a.subject and t.head_rev=r.revision
          and (r.goal_id=?2 or r.title=?3 or t.task_id in (
            select json_extract(value,'$.id') from json_each(?5)))) then '任务事件' end reason
        from activity a where a.project=?1 and a.seq>?4 and a.kind in ('goal','reviewGoal','remember','pending','ready','delivered','failed','blocked','cleanup')
        and a.seq>=(select min(seq) from activity where project=?1 and subject=?2 and kind='goal')
    ) where reason is not null group by reason")?;
    for row in signals.query_map(params![p, g, s.title, s.cursor, s.prior_cards], |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))
    })? {
        reasons.push(row?);
    }
    // 每周固定巡检与上次复查约定独立，离线跨过多个周期只补一次。
    if (at - s.started) / WEEK > (s.last - s.started) / WEEK {
        reasons.push(("定时".into(), at));
    }
    if at >= s.due {
        reasons.push(("到期复查".into(), s.due));
    }
    if reasons.is_empty() {
        return Ok(false);
    }
    let cursor: i64 = db.query_row("select max(seq) from activity where project=?", [p], |r| {
        r.get(0)
    })?;
    let (cost,unknown):(i64,bool)=db.query_row("select coalesce(sum(cost),0),count(*)<>count(cost) or exists(
        select 1 from schedule s left join research r using(plan_id,window_id)
        left join usage prior on prior.project_id=s.project_id
          and prior.plan_id=s.plan_id and prior.window_id=s.window_id
          and prior.provider='local-study' and prior.charge_key=json_array(s.plan_id,s.window_id)
        where s.project_id=?1 and s.plan_id=s.goal_id and s.state in ('done','finished')
        and (r.cost is null or prior.cost is null))
        from usage u
        where project_id=?1 and plan_id is not null and (cost is null or not exists(
        select 1 from wake w where w.plan_id=u.plan_id and w.window_id=u.window_id and w.observed_at<=?2))",
        params![p,at-30*DAY],|r|Ok((r.get(0)?,r.get(1)?)))?;
    let stop = if unknown {
        Some(("unknown", "费用未知，先对账"))
    } else if cost >= PROJECT_LIMIT || s.spent >= s.limit {
        Some(("budget", "预算耗尽"))
    } else {
        None
    };
    let names = reasons
        .iter()
        .map(|(name, _)| name.as_str())
        .collect::<Vec<_>>()
        .join("、");
    let (state, result) = stop.unwrap_or(("done", "已核对"));
    db.execute("update schedule set state=?3,trigger_kind=?4,bot_ctl_ref=?5,spent=spent+?6 where plan_id=?1 and window_id=?2",
        params![s.id,s.window,state,names,s.context,stop.is_none()])?;
    for (reason, source) in reasons {
        db.execute(
            "insert into wake values(?1,?2,?3,?3,?4,?5,?6)",
            params![s.id, s.window, reason, source.to_string(), at, result],
        )?;
    }
    if stop.is_some() {
        emit(
            db,
            p,
            "research",
            g,
            &format!("{} · {names} · {result}，停止研究", s.title),
        )?;
        return Ok(true);
    }
    let cards=rows(db,"select json_object('id',t.task_id,'rev',t.head_rev,'status',t.status,'delivery',v.delivery_id,'acceptance',trim(r.acceptance)<>'')
        from task t join revision r using(project_id,task_id) left join current_delivery v using(project_id,task_id,head_rev) where t.project_id=?1 and t.head_rev=r.revision
        and (r.goal_id=?2 or r.title=?3) order by (r.goal_id=?2) desc,t.display_no limit 2",params![p,g,s.title])?;
    let target = cards[0]["id"].as_str();
    let gap = if !cards[1].is_null() {
        "多张卡匹配，先核对重复或冲突的验收条件"
    } else if target.is_none() {
        "已确认目标还没有关联任务"
    } else if !cards[0]["delivery"].is_null() {
        "当前修订已有交付凭证，核对原卡验收证据后再决定"
    } else if cards[0]["status"] == "delivered" {
        "缺少当前修订的交付凭证，暂缓认定兑现"
    } else if cards[0]["acceptance"] != 1 {
        "原卡未交付，优先补充验收条件"
    } else {
        "原卡尚未交付，优先核验原卡"
    };
    let mut controls = json!({"cursor":cursor,"at":at,"cards":cards,"rule":"目标与当前修订 v1"});
    let advice = if let Some(raw) = &s.fixture {
        let original: V = serde_json::from_str(raw)?;
        let mut layout = original.clone();
        let before = workspace::overlap(raw)?;
        layout["lineY"] = json!(90);
        let after = workspace::overlap(&layout.to_string())?;
        controls["layout"] = json!({"source":"内置布局 v1","original":original,"candidate":layout,"overlap":[before,after]});
        if before && !after && original["lineY"] == 40 {
            "内置布局 v1 同卡片对照，40 穿过卡片，放弃原线位，建议试用 90，其他布局仍需复验"
        } else {
            "样例未证实改善，暂缓调整"
        }
    } else if target.is_none() {
        "建议先建草案核对验收条件，缺少实现证据，暂缓执行"
    } else {
        "建议补充原卡，另建卡有重复风险"
    };
    let verdict = format!("{gap}。{advice}。");
    db.execute(
        "insert into research values(?1,?2,?3,?4,1,?5)",
        params![id(), s.id, s.window, controls.to_string(), verdict],
    )?;
    db.execute(
        "insert into usage values(?1,?2,?3,null,?4,?5,json_array(?4,?5),'local-study',1,1)",
        params![id(), p, target, s.id, s.window],
    )?;
    if target.is_none() {
        propose(db, s, &verdict)?
    }
    let due = if at >= s.due { at + WEEK } else { s.due };
    let left = (PROJECT_LIMIT - cost - 1).min(s.limit - s.spent - 1);
    let next = if left > 0 && at + WINDOW < s.deadline {
        db.execute("insert into schedule select plan_id,cast(spent+1 as text),bot_id,project_id,goal_id,goal_rev,'monitor',?3,?4,deadline,max_count,spent,'pending',bot_ctl_ref
          from schedule where plan_id=?1 and window_id=?2",params![s.id,s.window,at+WINDOW,due.clamp(at+WINDOW,s.deadline)])?;
        if due < s.deadline {
            format!("变化时或 {} 小时后复查交付", (due - at + 3599999) / 3600000)
        } else {
            "期限内有变化再查".into()
        }
    } else {
        db.execute(
            "update schedule set state='finished' where plan_id=? and window_id=?",
            params![s.id, s.window],
        )?;
        "已停止".into()
    };
    emit(
        db,
        p,
        "research",
        target.unwrap_or(g),
        &format!(
            "{} · {names} · {verdict}本地演练用量 1，剩余 {left}。{next}，可暂停 Bot。",
            s.title
        ),
    )?;
    Ok(true)
}

fn propose(db: &Db, s: &Plan, impact: &str) -> Result<()> {
    if db.query_row(
        "select exists(select 1 from proposal where project_id=? and goal_id=?)",
        params![s.project, s.goal],
        |r| r.get::<_, bool>(0),
    )? {
        return Ok(());
    }
    let f = id();
    let key = id();
    db.execute("insert into finding select ?1,project_id,bot_id,null,?2,null,?3,'open' from goal where goal_id=?4 and project_id=?5 and revision=?6",params![f,hash(&s.goal),impact,s.goal,s.project,s.revision])?;
    db.execute("insert into proposal(proposal_id,project_id,finding_id,bot_id,scope_rev,goal_id,goal_rev)
        select ?1,project_id,?2,bot_id,scope_rev,goal_id,revision from goal where project_id=?3 and goal_id=?4 and revision=?5",params![key,f,s.project,s.goal,s.revision])?;
    db.execute(
        "insert into proposal_state values(?1,?2,'open')",
        params![key, s.title],
    )?;
    emit(
        db,
        &s.project,
        "proposal",
        &key,
        &format!("发现目标缺口 · {}", s.title),
    )
}

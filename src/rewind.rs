use super::*;

// 只写结构字段。活动正文可能包含已遗忘的内容，禁止从 summary 或当前卡片回填。
pub fn capture(
    db: &Db,
    p: &str,
    kind: &str,
    id: &str,
    turn: Option<&str>,
) -> Result<Option<String>> {
    if matches!(kind, "internal" | "delta" | "tool") {
        return Ok(None);
    }
    if kind == "project" && p == id {
        return Ok(db
            .query_row(
                "select json_object('net',nonce) from readable_project where project_id=?",
                [p],
                |r| r.get(0),
            )
            .optional()?);
    }
    let mut stmt=db.prepare_cached("select json_object('net',v.nonce,'action',?4,'id',t.task_id,'number',t.display_no,'rev',t.head_rev,
 'stage',g.stage,'status',t.status,'delivery',(select delivery_id from current_delivery where project_id=?1 and task_id=?2),
 'deps',(select json_group_array(prerequisite_id) from dependency where project_id=?1 and task_id=?2),
 'bots',(select json_group_array(bot_id) from bot_role where project_id=?1 and task_id=?2 and revision=t.head_rev and state='active'),
 'session',coalesce(s.session_id,(select x.session_id from operation o join attempt a using(attempt_id)
 join session x using(project_id,attempt_id,binding_id) join model z using(binding_id)
 where o.project=?1 and a.project_id=?1 and o.task=?2 and a.task_id=?2 and a.revision=t.head_rev
 and o.stage not in ('failed','done') and z.role='executor' limit 1)),'turn',u.turn_id,'state',u.state,'bill',m.turn_id,'tokens',m.total,'cost',m.estimate_usd_micro)
 from task t join readable_project v using(project_id) join progress g on g.task_id=t.task_id and g.project=t.project_id
 left join turn u on u.turn_id=?3 and u.project_id=?1
 left join session s using(project_id,session_id)
 left join model l on l.binding_id=s.binding_id
 left join model_meter m on m.turn_id=u.turn_id and l.role<>'simulation'
 where t.project_id=?1 and t.task_id=?2")?;
    Ok(stmt
        .query_row(params![p, id, turn, kind], |r| r.get(0))
        .optional()?)
}

// 只沿当前授权的可见事件读取。游标与看板确认游标分开，不能用于推进回执。
const SOURCE: &str = " from event e join board_event b on b.project=e.scope_id and b.seq=e.seq
 join activity a using(project,seq)
 where e.instance_id=(select instance_id from root) and e.scope_kind='project' and e.scope_id=?1
 and case when json_valid(e.payload_ref) then e.payload_ref->>'$.net' end=?2 ";
pub fn read(db: &Db, p: &str, b: &V) -> Result<V> {
    let nonce: String = db.query_row(
        "select nonce from readable_project where project_id=?",
        [p],
        |r| r.get(0),
    )?;
    let locate = |name: &str| -> Result<i64> {
        let key = field(b, name, 64)?;
        Ok(db
            .query_row(
                &format!("select e.seq {SOURCE} and event_id=?3"),
                params![p, nonce, key],
                |r| r.get(0),
            )
            .optional()?
            .ok_or("历史定位已失效")?)
    };
    if b.get("at").is_none() {
        let before = if b.get("before").is_some() {
            locate("before")?
        } else {
            i64::MAX
        };
        let until = b["until"].as_i64().unwrap_or(i64::MAX);
        let mut events = rows(
            db,
            &format!(
                "select json_object('key',event_id,'time',a.created,'kind',coalesce(e.payload_ref->>'$.action',a.kind),'rev',e.payload_ref->>'$.rev','id',e.payload_ref->>'$.id','number',e.payload_ref->>'$.number','stage',e.payload_ref->>'$.stage','state',e.payload_ref->>'$.state') {SOURCE} and e.seq<?3 and a.created<?4 order by e.seq desc limit 41"
            ),
            params![p, nonce, before, until],
        )?;
        let list = events.as_array_mut().ok_or("事件无效")?;
        let more = list.len() > 40;
        list.truncate(40);
        return Ok(json!({"events":events,"more":more}));
    }
    let at = locate("at")?;
    // 按事件序号确定当时已经收到的账目，同毫秒的后续事件也不能提前计入。
    let after = b["after"].as_i64().unwrap_or(0);
    let mut data=rows(db,&format!("with past as materialized (
 select e.seq,e.entity id,e.payload_ref j {SOURCE} and e.seq<=?3 and e.payload_ref->>'$.id'=e.entity and e.payload_ref->>'$.number'>?4),
 latest as (select id,max(seq) seq from past group by id),
 bills as (select distinct id,j->>'$.bill' bill,j->>'$.tokens' tokens,j->>'$.cost' cost from past where j->>'$.bill' is not null),
 totals as (select id,count(*) calls,count(tokens) known,count(cost) priced,sum(tokens) tokens,sum(cost) cost from bills group by id)
 select json_object('id',id,'number',j->>'$.number','rev',j->>'$.rev','stage',j->>'$.stage','status',j->>'$.status',
 'delivery',j->>'$.delivery','deps',json(j->'$.deps'),'bots',json(j->'$.bots'),'session',j->>'$.session','turn',j->>'$.turn',
 'tokens',tokens,'cost',cost,'calls',coalesce(calls,0),'known',known,'priced',priced)
 from latest join past using(id,seq) left join totals using(id) order by j->>'$.number' limit 257"),params![p,nonce,at,after])?;
    let list = data.as_array_mut().ok_or("历史任务无效")?;
    let more = list.len() > 256;
    list.truncate(256);
    Ok(json!({"rows":data,"more":more}))
}

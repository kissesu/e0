use super::*;
use board::{control, state};
pub mod execution;
pub mod review;
pub const RULES: &str = "仅新建样例仓库内的 layout.json，禁止任意指令和真实项目写入";
#[derive(Debug, Clone)]
pub struct Job {
    cancelled: std::sync::Arc<std::sync::atomic::AtomicBool>,
    pub repository: Option<V>,
    pub a: String,
    pub writer: String,
    pub creation: String,
    boot: i64,
    identity: String,
    group: String,
    pub(super) p: String,
    t: String,
    pub stage: String,
    risk: bool,
    needs_owner: bool,
    c: String,
    pub base: String,
    pub head: String,
}
impl Job {
    pub fn completion_key(&self) -> String {
        completion_key(
            self,
            &self.writer,
            &self.group,
            &self.identity,
            std::process::id().into(),
        )
    }
    pub fn ensure_active(&self) -> Result<()> {
        if self.cancelled.load(std::sync::atomic::Ordering::Acquire) {
            return Err("本次操作已被暂停，未继续写入".into());
        }
        Ok(())
    }
    pub fn pause(&self, p: &str, attempt: Option<&str>) {
        if self.p == p && attempt.is_none_or(|a| a == self.a) {
            self.cancelled
                .store(true, std::sync::atomic::Ordering::Release);
        }
    }
}
fn completion_key(j: &Job, writer: &str, group: &str, identity: &str, pid: i64) -> String {
    hash(json!([j.a, j.c, j.creation, j.head, writer, group, identity, pid]).to_string())
}
#[derive(Clone)]
pub(super) enum Failure {
    Prerequisite(String),
    Known(String),
    // 执行未完成，进程已确认全部退出，工作树可继续使用。
    Stopped(String),
    Unknown(String),
}
pub(super) type Output = std::result::Result<V, Failure>;
pub(super) type Worker = (Job, thread::JoinHandle<Output>);
fn jobs(db: &Db) -> Result<Vec<Job>> {
    load_jobs(db, None)
}
fn load_jobs(db: &Db, isolated: Option<&str>) -> Result<Vec<Job>> {
    let mut s=db.prepare("select o.attempt_id,o.project,o.task,o.stage,o.protected,coalesce(o.candidate,''),coalesce(c.base_ref,(select base_ref from workspace where workspace_id=o.attempt_id and o.stage='executing'),''),coalesce(c.head_ref,''),coalesce((select creation_id from workspace where workspace_id=o.attempt_id),''),(select max(epoch) from instance),
        o.protected or o.stage in ('tested','merge','accept','verify','cleanup') and c.policy_id='ordinary' or exists(select 1 from review where review_id=o.attempt_id and verdict='owner'),
        case when not exists(select 1 from exercise e where e.project=o.project and e.task_id=o.task)
        then json_object('path',i.target,'key',p.repo_key,'base',i.expected_state) end
        from operation o join project p on p.project_id=o.project
        left join intent i on i.intent_id='repo-'||o.project and i.action='bindRepository' and i.outcome='done'
        left join candidate c on c.candidate_id=o.candidate where (?1 is null and o.stage not in ('done','failed','held','isolated'))
        or (o.attempt_id=?1 and o.stage='isolated') order by o.rowid")?;
    let jobs = s
        .query_map([isolated], |r| {
            Ok(Job {
                repository: r
                    .get::<_, Option<String>>(11)?
                    .map(|raw| serde_json::from_str(&raw).unwrap_or(V::Null)),
                cancelled: Default::default(),
                a: r.get(0)?,
                p: r.get(1)?,
                t: r.get(2)?,
                stage: r.get(3)?,
                risk: r.get(4)?,
                needs_owner: r.get(10)?,
                c: r.get(5)?,
                base: r.get(6)?,
                head: r.get(7)?,
                creation: r.get(8)?,
                boot: r.get(9)?,
                writer: String::new(),
                identity: String::new(),
                group: String::new(),
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(jobs)
}
fn next(db: &Db, j: &Job, stage: &str, text: &str) -> Result<()> {
    if db.execute(
        "update operation set stage=?1 where attempt_id=?2 and stage=?3",
        params![stage, j.a, j.stage],
    )? != 1
    {
        return Err("执行阶段已变化".into());
    }
    state(db, &j.p, &j.t, stage, text)
}
fn close(db: &Db, j: &Job) -> Result<()> {
    db.execute(
        "update lease set revoked_at=?1 where attempt_id=?2 and revoked_at is null",
        params![now(), j.a],
    )?;
    db.execute(
        "update attempt set state='closed' where attempt_id=?",
        [&j.a],
    )?;
    db.execute("delete from reservation where attempt_id=?1 and not exists(select 1 from delivery where delivery_id=?1)", [&j.a])?;
    Ok(())
}
// 归属不明时保留预留和目录，禁止重开、重派或回收。
fn isolate(db: &Db, j: &Job, why: &str) -> Result<()> {
    // 尚未领取时直接封存交接。已领取的回合由写者或重启恢复登记结果。
    if j.stage=="executing" && let Some(m)=db.query_row("select turn_id from session join turn using(session_id) join intent on target=turn_id where attempt_id=? and action='sendFixture' and outcome='pending' and turn.state='sending'",[&j.a],|r|r.get::<_,String>(0)).optional()?{
 session::unknown(db,&m)?;
 }
    db.execute(
        "update lease set revoked_at=? where attempt_id=? and revoked_at is null",
        params![now(), j.a],
    )?;
    db.execute(
        "update attempt set state='isolated' where attempt_id=? and state<>'closed'",
        [&j.a],
    )?;
    db.execute(
        "update workspace set state='isolated' where attempt_id=? and state<>'released'",
        [&j.a],
    )?;
    db.execute("update intent set outcome='unknown' where action='test' and target=? and outcome='pending'",[&j.c])?;
    db.execute("update intent set outcome='unknown' where outcome='pending' and (intent_id=?1 or intent_id='setup-'||?1 or (action='verify' and target=?2))",params![j.a,j.c])?;
    db.execute("update task set status='blocked' where project_id=? and task_id=? and status in ('running','merging')",params![j.p,j.t])?;
    next(
        db,
        j,
        "isolated",
        &format!("已隔离，保留现场。请人工核对进程、工作区和主线 · {why}"),
    )
}

// 演练写者是本机服务中的线程，每次派发单独登记，不能凭 PID 接管。
fn idle(db: &Db, j: &Job) -> Result<bool> {
    Ok(db.query_row(
        "select not exists(select 1 from process where attempt_id=?1 and state<>'exited')
        and not exists(select 1 from intent where outcome='unknown' and (intent_id=?1 or intent_id='setup-'||?1 or (action='verify' and target=?2)))",
        params![j.a,j.c],
        |r| r.get(0),
    )?)
}
fn register(db: &Db, j: &mut Job, owner: &str) -> Result<()> {
    if !idle(db, j)? {
        return Err("旧写者尚未退出".into());
    }
    j.writer = id();
    j.identity = format!("{}:{}:{}", j.stage, j.boot, hash(owner));
    j.group = unsafe { libc::getpgrp() }.to_string();
    db.execute(
        "insert into process values(?1,?2,?3,?4,?5,?6,'running')",
        params![j.writer, j.p, j.a, j.group, std::process::id(), j.identity],
    )?;
    Ok(())
}
fn current(db: &Db, j: &Job) -> Result<bool> {
    Ok(jobs(db)?.iter().any(|k| {
        k.a == j.a
            && k.p == j.p
            && k.t == j.t
            && k.boot == j.boot
            && k.stage == j.stage
            && k.risk == j.risk
            && k.needs_owner == j.needs_owner
            && k.c == j.c
            && k.head == j.head
            && k.base == j.base
            && k.creation == j.creation
            && k.repository == j.repository
    }))
}
fn finish(db: &Db, j: &Job, result: Output, build: &str) -> Result<()> {
    let state = if matches!(result, Err(Failure::Unknown(_))) {
        "unknown"
    } else {
        "exited"
    };
    let changed = db.execute(
        "update process set state=?1 where process_id=?2 and project_id=?3 and attempt_id=?4
         and group_id=?5 and state='running' and os_pid=?6 and start_identity=?7
         and (select max(epoch) from instance)=?8",
        params![
            state,
            j.writer,
            j.p,
            j.a,
            j.group,
            std::process::id(),
            j.identity,
            j.boot
        ],
    )?;
    if changed != 1 {
        // 旧回执不能碰新写者。当前派发记录消失时，也不能把它当作未执行。
        if current(db, j)?
            && idle(db, j)?
            && !db.query_row(
                "select exists(select 1 from process where process_id=?)",
                [&j.writer],
                |r| r.get::<_, bool>(0),
            )?
        {
            return isolate(db, j, "派发记录缺失");
        }
        return Ok(());
    }
    if !current(db, j)? {
        if let Some(live) = jobs(db)?
            .into_iter()
            .find(|k| k.a == j.a && k.stage == j.stage)
        {
            return isolate(db, &live, "派发后候选或工作区发生变化");
        }
        return Ok(());
    }
    let mut completed = j.clone();
    completed.writer.clear();
    let j = &completed;
    if state == "exited" && !idle(db, j)? {
        return isolate(db, j, "写者归属已变化");
    }
    match result {
        Ok(v) => apply(db, j, &v, build),
        Err(Failure::Prerequisite(e)) => stop(db, j, &e),
        Err(Failure::Unknown(e)) => isolate(db, j, &e),
        Err(Failure::Stopped(e)) => resumable(db, j, &e),
        Err(Failure::Known(e)) if matches!(j.stage.as_str(), "merge" | "prepare") => {
            isolate(db, j, &e)
        }
        Err(Failure::Known(e)) if matches!(j.stage.as_str(), "review" | "test") => {
            apply(db, j, &json!({"error":e}), build)
        }
        Err(Failure::Known(e)) => stop(db, j, &e),
    }
}
// 执行中断但没有遗留进程。工作树和候选基线不变，可在原卡继续执行。
fn resumable(db: &Db, j: &Job, why: &str) -> Result<()> {
    if j.stage != "executing" || j.repository.is_none() {
        return isolate(db, j, why);
    }
    next(
        db,
        j,
        "workspace",
        &format!("执行已停止，工作树已保留，可继续执行 · {why}"),
    )
}
fn stop(db: &Db, j: &Job, why: &str) -> Result<()> {
    if j.stage == "executing" && j.repository.is_some() && idle(db, j)? {
        session::withdraw(db, &j.a, why)?;
        return resumable(db, j, why);
    }
    if matches!(j.stage.as_str(), "workspace" | "executing" | "candidate") || !idle(db, j)? {
        return isolate(db, j, why);
    }
    if j.stage == "checking" {
        db.execute("update [grant] set revoked_at=? where target=(select binding_id from review where review_id=?) and revoked_at is null",params![now(),j.a])?;
    }
    if matches!(j.stage.as_str(), "review" | "checking") {
        db.execute(
            "update review set verdict='incomplete' where review_id=? and verdict='running'",
            [&j.a],
        )?;
    }
    if matches!(j.stage.as_str(), "test" | "textTest") {
        db.execute("update intent set outcome='failed' where action='test' and target=? and outcome='pending'",[&j.c])?;
    }
    if j.stage == "verify" {
        db.execute("update intent set outcome='failed' where action='verify' and target=?1 and outcome='pending'",[&j.c])?;
        return next(
            db,
            j,
            "accept",
            &format!("尚未签收 · {why}。核对并恢复原主线后可重试"),
        );
    }
    if j.stage == "cleanup" {
        return next(db, j, "held", &format!("交付已保留 · 回收待核对 · {why}"));
    }
    if j.stage == "merge" {
        db.execute(
            "update intent set outcome='failed' where intent_id=? and outcome='pending'",
            [&j.a],
        )?;
    }
    if j.stage == "prepare" {
        db.execute(
            "update intent set outcome='failed' where intent_id=? and outcome='pending'",
            [format!("setup-{}", j.a)],
        )?;
    }
    retire(db, j, why)
}
// 仅用于写者已退出的尝试。撤销许可和租约并释放预留，工作树与候选留存，可重开。
fn retire(db: &Db, j: &Job, why: &str) -> Result<()> {
    db.execute(
        "update decision set revoked_at=? where attempt_id=? and revoked_at is null",
        params![now(), j.a],
    )?;
    close(db, j)?;
    db.execute(
        "update task set status='failed' where project_id=?1 and task_id=?2",
        params![j.p, j.t],
    )?;
    next(db, j, "failed", why)
}
pub fn invalidate(db: &Db, p: &str, root: &str) -> Result<()> {
    // 在重开事务中冻结所有下游，阻止旧候选在新的前置交付后复用。
    let mut q=db.prepare("with recursive downstream(id) as (
        select task_id from dependency where project_id=?1 and prerequisite_id=?2
        union select d.task_id from dependency d join downstream s on d.prerequisite_id=s.id where d.project_id=?1)
        select t.task_id,t.status,g.stage from downstream s join task t on t.task_id=s.id
        join progress g on g.task_id=t.task_id where t.project_id=?1")?;
    let impacted = q
        .query_map(params![p, root], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    if impacted.iter().any(|(_, state, stage)| {
        state == "merging" || matches!(stage.as_str(), "held" | "cleanup" | "isolated")
    }) {
        return Err("后继正合入、等待签收或回收，请先在原卡处理".into());
    }
    // 仅撤销由重开任务及其后继签发的证据，保留汇合点其他独立前置。
    let mut revoke = db.prepare("update dependency set evidence_id=null,checked_rev=null,status='open' where project_id=? and prerequisite_id=?")?;
    revoke.execute(params![p, root])?;
    let active = jobs(db)?;
    for (t, status, _) in impacted {
        revoke.execute(params![p, t])?;
        if status == "running" {
            let job = active
                .iter()
                .find(|j| j.p == p && j.t == t)
                .ok_or("后继执行归属不明，已保留现场")?;
            stop(
                db,
                job,
                "前置任务已重开，本次候选失效。请核对后重新打开修订",
            )?;
        } else if status == "delivered" {
            db.execute(
                "update task set status='blocked' where project_id=? and task_id=?",
                params![p, t],
            )?;
            state(
                db,
                p,
                &t,
                "blocked",
                "前置任务已重开，原交付证据保留。请重新打开修订后验证",
            )?;
        }
    }
    Ok(())
}
fn system_receipt(db: &Db, p: &str, t: &str) -> Result<String> {
    let r = id();
    db.execute(
        "insert into request select ?1,instance_id,?2,'local',?3,?1,null,'exercise','{}' from root",
        params![r, p, t],
    )?;
    Ok(r)
}
// 同一卡片、范围和验收条件共享首次尝试及两次返工，改标题或重开不重置。
const REPAIR_LIMIT: &str = "(select count(*) from attempt a
 join operation o using(attempt_id)
 join revision r using(project_id,task_id,revision)
 join revision h on h.project_id=t.project_id and h.task_id=t.task_id and h.revision=t.head_rev
 where a.project_id=t.project_id and a.task_id=t.task_id and o.stage='failed'
 and r.scope=h.scope and r.acceptance=h.acceptance)>=3";
pub(super) const REPAIR_STOP: &str =
    "同一范围与验收条件已失败三次，停止返工。请核对证据，修改任务范围或验收条件后再列为待办";
pub(super) fn repair_exhausted(db: &Db, p: &str, t: &str) -> Result<bool> {
    Ok(db.query_row(
        &format!("select exists(select 1 from task t where t.project_id=? and t.task_id=? and {REPAIR_LIMIT})"),
        params![p,t],|r|r.get(0))?)
}
const AVAILABLE:&str="select t.project_id,t.task_id,t.head_rev,coalesce(e.protected,0) from task t left join exercise e on t.task_id=e.task_id and t.project_id=e.project join control k using(project_id)
where k.control_rev=(select max(control_rev) from control where project_id=t.project_id) and k.paused=0 and t.status='ready'
and (with recursive required(id) as (
 select prerequisite_id from dependency where project_id=t.project_id and task_id=t.task_id
 union select d.prerequisite_id from dependency d join required r on r.id=d.task_id
 where d.project_id=t.project_id limit 33)
 select count(*)<=32 and count(*)=count(v.delivery_id) from required r
 left join current_delivery v on v.project_id=t.project_id and v.task_id=r.id)
and not exists(select 1 from operation where task=t.task_id and stage not in ('failed','done','held'))";
const MIB: i64 = 1024 * 1024;
pub(super) const FLOOR: i64 = 256 * MIB;
pub(super) const COST: i64 = 16 * MIB;
const PROJECT: i64 = 2 * COST;
const GLOBAL: i64 = 4 * COST;
const LANES: usize = 2;
const LEASE: i64 = 1_800_000;

fn reserved(db: &Db, p: &str) -> Result<(i64, i64)> {
    Ok(db.query_row("select coalesce(sum(bytes),0),coalesce(sum(bytes) filter(where project_id=?),0) from reservation", [p],|r|Ok((r.get(0)?,r.get(1)?)))?)
}
pub(super) fn capacity(db: &Db, p: &str, free: Option<i64>, pending: bool) -> Result<String> {
    let (all, local) = reserved(db, p)?;
    let Some(free) = free else {
        return Ok("卷空间未知，暂停派发".into());
    };
    let reason = if pending {
        " · 回执待落库，暂停推进"
    } else if free < FLOOR {
        " · 空间不足，暂停推进"
    } else if free.saturating_sub(all) < FLOOR + COST {
        " · 空间不足，暂停新增"
    } else if local > PROJECT - COST || all > GLOBAL - COST {
        " · 预留已满"
    } else {
        ""
    };
    Ok(format!(
        "卷可用 {} MiB · 预留 本项目 {}/32 全局 {}/64 MiB{reason}",
        free / MIB,
        local / MIB,
        all / MIB
    ))
}
fn claim(db: &Db, target: Option<(&str, &str)>, free: i64) -> Result<()> {
    claim_kind(db, target, free, false)
}
fn claim_kind(db: &Db, target: Option<(&str, &str)>, free: i64, ordinary: bool) -> Result<()> {
    let (all, local) = reserved(db, target.map_or("", |v| v.0))?;
    if free.saturating_sub(all) < FLOOR + COST || all > GLOBAL - COST || local > PROJECT - COST {
        if target.is_none() {
            return Ok(());
        }
        return Err("可用磁盘或预留额度不足，核对占用后重试".into());
    }
    let room = PROJECT - COST;
    let query = format!(
        "{AVAILABLE} and (e.task_id is null)=?3 and not {REPAIR_LIMIT} and (select coalesce(sum(bytes),0) from reservation where project_id=t.project_id)<={room} and ((?1 is null and k.pilot_enabled=1) or (t.project_id=?1 and t.task_id=?2)) order by t.priority desc,t.rowid limit 1"
    );
    let hit = db
        .query_row(
            &query,
            params![target.map(|v| v.0), target.map(|v| v.1), ordinary],
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, i64>(2)?,
                    r.get::<_, bool>(3)?,
                ))
            },
        )
        .optional()?;
    let Some((p, t, rev, risk)) = hit else {
        if let Some((p, t)) = target {
            if ordinary {
                return Err("请核对普通任务、项目暂停、前置签收和返工上限".into());
            }
            if repair_exhausted(db, p, t)? {
                return Err(REPAIR_STOP.into());
            }
            return Err(
                "仅可启动无阻塞依赖的待办演练，请核对项目暂停、前置交付与基线（最多 32 项）".into(),
            );
        }
        return Ok(());
    };
    let scope = if ordinary {
        execution::brief(db, &p, &t, rev, &V::Null)?;
        let repo = workspace::repository::binding(db, &p)?.ok_or("缺少仓库绑定")?;
        hash(repo.to_string())
    } else {
        "layout".to_owned()
    };
    db.execute("update dependency as d set status='verified',evidence_id=v.delivery_id,checked_rev=v.head_rev
        from current_delivery v where d.project_id=? and d.task_id=? and v.project_id=d.project_id and v.task_id=d.prerequisite_id",params![p,t])?;
    policy::require(db)?;
    let a = id();
    let ctl = control(db, &p)?.0;
    let receipt = system_receipt(db, &p, &t)?;
    let expires = now() + LEASE;
    db.execute(
        "insert into intent values(?1,?2,'prepare',?3,'ready','pending')",
        params![format!("setup-{a}"), receipt, t],
    )?;
    db.execute(
        "insert into attempt values(?1,?2,?3,?4,?5,1,'fixture',null,'running',?6)",
        params![
            a,
            p,
            t,
            rev,
            ctl,
            if target.is_some() { "manual" } else { "auto" }
        ],
    )?;
    db.execute(
        "insert into reservation values(?1,?2,?1,'preview',?3,?5,?4)",
        params![a, format!("setup-{a}"), p, expires, COST],
    )?;
    db.execute(
        "insert into lease values(?1,?2,?1,1,?4,?5,?3,null)",
        params![
            a,
            p,
            expires,
            if ordinary { "repository" } else { "fixture" },
            scope
        ],
    )?;
    db.execute(
        "insert into operation values(?1,?2,?3,null,'prepare',null,?4)",
        params![a, p, t, risk],
    )?;
    db.execute("update task set status='running' where task_id=?1", [&t])?;
    if ordinary {
        return state(db, &p, &t, "prepare", "正在核对仓库、基线与独占工作树");
    }
    // 本机执行器接收新尝试与返工回执同事务提交。未派发时仍为待发送。
    let accepted = db.execute(
        "insert into intent select ?1,?2,'reworkReceived',expected_state,?3,'done'
        from intent where action='rework' and target=?4 and outcome='pending'",
        params![format!("received-{a}"), receipt, a, t],
    )?;
    if accepted == 1 {
        db.execute("update intent set outcome='done' where action='rework' and target=? and outcome='pending'",[&t])?;
        return state(
            db,
            &p,
            &t,
            "prepare",
            "返工中 · 本机执行器已接收新尝试，正在复验前置",
        );
    }
    state(db, &p, &t, "prepare", "正在复验前置并准备隔离演练")
}
fn use_decision(db: &Db, j: &Job, action: &str, r: &str) -> Result<()> {
    let digest = hash(format!("{}:{}:{}:{}", j.base, j.head, j.c, action));
    policy::require(db)?;
    let d = if action == "accept" {
        format!("accept-{r}")
    } else {
        format!("{action}-{}", j.a)
    };
    db.execute(
        "insert into decision values(?1,'local',?2,?3,?4,?5,?6,?7,null,1,?8,1,null)",
        params![
            d,
            j.p,
            action,
            digest,
            j.c,
            j.a,
            control(db, &j.p)?.0,
            now() + 60000
        ],
    )?;
    db.execute(
        "insert into decision_use values(?1,1,?2,?3,?4,?5,?6,?7)",
        params![d, r, j.p, action, j.c, digest, now()],
    )?;
    Ok(())
}
// 回收时执行租约已经关闭，使用单独的、绑定交付与回收请求的短期许可。
fn cleanup_permit(db: &Db, p: &str, a: &str, receipt: &str) -> Result<()> {
    policy::require(db)?;
    let d = format!("cleanup-{receipt}");
    let digest = hash(json!([p, a, "cleanup"]).to_string());
    db.execute(
        "insert into decision values(?1,'local',?2,'cleanup',?3,null,null,?4,null,null,?5,1,null)",
        params![d, p, digest, control(db, p)?.0, now() + 60000],
    )?;
    db.execute(
        "insert into decision_use values(?1,1,?2,?3,'cleanup',null,?4,?5)",
        params![d, receipt, p, digest, now()],
    )?;
    Ok(())
}

// 每轮只沿硬依赖向上去重，超出预算时拒绝使用不完整的结果。
pub(super) fn prerequisites(db: &Db, j: &Job) -> Result<Vec<(String, String)>> {
    let mut q=db.prepare("with recursive upstream(id) as (
        select ?2 union select d.prerequisite_id from dependency d join upstream u on u.id=d.task_id
        where d.project_id=?1 limit 34)
        select distinct v.delivery_id,v.actual_ref from upstream u join dependency d on d.task_id=u.id and d.project_id=?1
        left join current_delivery v on v.project_id=d.project_id and v.task_id=d.prerequisite_id
        and d.evidence_id=v.delivery_id and d.checked_rev=v.head_rev and d.status='verified' limit 33")?;
    let mut refs = Vec::new();
    let mut rows = q.query(params![j.p, j.t])?;
    while let Some(row) = rows.next()? {
        if refs.len() >= 32 {
            return Err("前置复验超过 32 项，请拆分任务".into());
        }
        let a = row
            .get::<_, Option<String>>(0)?
            .ok_or("前置交付或基线已失效，请核对后重开")?;
        refs.push((a, row.get(1)?));
    }
    Ok(refs)
}

fn permits_effect(db: &Db, j: &Job, action: &str) -> Result<bool> {
    if !policy::intact(db)? || control(db, &j.p)?.2 {
        return Ok(false);
    }
    let owned:bool=db.query_row("select (select max(epoch) from instance)=?1
    and (?5='cleanup' or exists(select 1 from reservation where attempt_id=?2 and project_id=?4
        and reservation_id=?2 and intent_id='setup-'||?2 and volume='preview' and bytes=?13))
    and not exists(select 1 from process where attempt_id=?2 and state<>'exited' and process_id<>?3)
    and (?3='' or exists(select 1 from process where process_id=?3 and attempt_id=?2 and project_id=?4 and state='running' and group_id=?11 and os_pid=?6 and start_identity=?7))
    and (?5='prepare' or exists(select 1 from workspace where workspace_id=?2 and attempt_id=?2 and project_id=?4 and path_key=?2 and repo_key=coalesce(?14,?2) and creation_id=?8 and base_ref=?9 and state='active'))
    and (?5<>'prepare' or exists(select 1 from intent where intent_id='setup-'||?2 and action='prepare' and target=?12 and outcome='pending'))
    and (?5<>'merge' or exists(select 1 from intent where intent_id=?2 and action='merge' and target=?10 and expected_state=?9 and outcome='pending'))",
    params![j.boot,j.a,j.writer,j.p,j.stage,std::process::id(),j.identity,j.creation,j.base,j.c,j.group,j.t,COST,j.repository.as_ref().and_then(|b|b["key"].as_str())],|r|r.get(0))?;
    if !owned {
        return Ok(false);
    }
    if let Some(b) = &j.repository {
        if matches!(j.stage.as_str(), "merge" | "verify" | "cleanup") {
            if !review::delivery_allowed(db, j, b)? {
                return Ok(false);
            }
            if j.stage == "cleanup" {
                return cleanup_allowed(db, j);
            }
            return Ok(prerequisites(db, j).is_ok()
                && owner_permitted(
                    db,
                    j,
                    if action == "verify" { "accept" } else { action },
                    &j.stage,
                )?);
        }
        if !matches!(
            action,
            "prepare" | "executing" | "candidate" | "checking" | "textTest"
        ) || j.stage != action
            || j.risk
            || prerequisites(db, j).is_err()
        {
            return Ok(false);
        }
        if action == "executing" && !execution::authorized(db, j)? {
            return Ok(false);
        }
        return Ok(db.query_row("select exists(select 1 from operation o join attempt a using(attempt_id)
        join lease l using(attempt_id,project_id,writer_epoch) join task t using(project_id,task_id)
        join project p using(project_id) join intent i on i.intent_id='repo-'||p.project_id
        where o.attempt_id=?1 and o.project=?2 and o.task=?3 and o.stage=?10 and ((?10 in ('prepare','executing') and o.candidate is null) or (?10 in ('candidate','checking','textTest') and o.candidate=?11))
        and a.project_id=?2 and a.task_id=?3 and t.head_rev=a.revision and t.status='running'
        and a.state='running' and a.mode='manual' and a.control_rev=?4 and a.writer_epoch=1
        and l.lease_id=?1 and l.holder='repository' and l.scope=?9 and p.repo_key=?5
        and i.action='bindRepository' and i.target=?6 and i.expected_state=?7 and i.outcome='done'
        and l.revoked_at is null and l.expires_at>?8 and not exists(select 1 from exercise where task_id=?3))",
        params![j.a,j.p,j.t,control(db,&j.p)?.0,field(b,"key",64)?,field(b,"path",1024)?,field(b,"base",64)?,now(),hash(b.to_string()),action,j.c],|r|r.get(0))?);
    }
    let live:bool=db.query_row("select exists(select 1 from operation o
        join attempt a on a.attempt_id=o.attempt_id and a.project_id=o.project and a.task_id=o.task
        join task t using(project_id,task_id) join exercise e on e.task_id=o.task and e.project=o.project
        where o.attempt_id=?1 and o.project=?2 and o.task=?3 and o.stage=?4 and o.protected=?5
        and e.protected=o.protected and t.head_rev=a.revision and a.writer_epoch=1 and a.binding_id='fixture'
        and ((?4='prepare' and o.candidate is null) or exists(select 1 from candidate c
            where c.candidate_id=o.candidate and c.candidate_id=?6 and c.attempt_id=?1 and c.project_id=?2
            and c.base_ref=?7 and c.head_ref=?8 and c.scope='layout.json' and c.protected=?5
            and c.policy_id='preview' and c.policy_rev=1 and c.writer_epoch=1))
        and (?4<>'test' or exists(select 1 from review r where r.review_id=?1 and r.candidate_id=?6
            and r.covered=1 and (r.verdict='owner' or (r.verdict='pass' and ?5=0))))
        and (?4 not in ('merge','verify') or exists(select 1 from tested_layout x
            where x.project_id=?2 and x.candidate_id=?6 and x.test_id=?1 and x.ref=?7))
        and ((?4='cleanup' and a.state='closed' and exists(select 1 from delivery where delivery_id=?1 and candidate_id=?6))
        or (?4<>'cleanup' and a.state in ('running','merging') and exists(select 1 from lease l
            where l.attempt_id=?1 and l.lease_id=?1 and l.writer_epoch=1 and l.holder='fixture' and l.scope='layout'
            and l.revoked_at is null and l.expires_at>?9))))",
        params![j.a,j.p,j.t,j.stage,j.risk,j.c,j.base,j.head,now()],|r|r.get(0))?;
    if !live {
        return Ok(false);
    }
    let action = if action == "verify" { "accept" } else { action };
    if action == "cleanup" {
        return cleanup_allowed(db, j);
    }
    if prerequisites(db, j).is_err() {
        return Ok(false);
    }
    if !matches!(action, "prepare" | "review" | "test" | "merge" | "accept") {
        return Ok(false);
    }
    if !j.needs_owner || matches!(action, "prepare" | "review") {
        return Ok(true);
    }
    owner_permitted(db, j, action, &j.stage)
}
fn cleanup_allowed(db: &Db, j: &Job) -> Result<bool> {
    Ok(db.query_row("select exists(select 1 from decision d join decision_use u using(decision_id)
            where d.decision_id=(select decision_id from decision where project_id=? and action='cleanup'
                and target_digest=? order by rowid desc limit 1)
            and d.actor_id='local' and d.revoked_at is null and d.expiry>? and d.control_rev=?)",
            params![j.p,hash(json!([j.p,j.a,"cleanup"]).to_string()),now(),control(db,&j.p)?.0],|r|r.get(0))?)
}
fn owner_permitted(db: &Db, j: &Job, action: &str, stage: &str) -> Result<bool> {
    let digest = hash(format!("{}:{}:{}:{}", j.base, j.head, j.c, action));
    Ok(db.query_row("select exists(select 1 from decision d join decision_use u using(decision_id)
        where d.project_id=?1 and d.attempt_id=?2 and d.candidate_id=?3 and d.action=?4
        and d.target_digest=?5 and d.actor_id='local' and d.writer_epoch=1 and d.revoked_at is null and d.expiry>?6
        and exists(select 1 from intent i where i.receipt_id=u.receipt_id and i.target=?3
            and i.action=case when ?4='test' then 'test' when ?7='verify' then 'verify' else 'merge' end
            and i.outcome='pending' and (?4<>'test' or i.expected_state=?8))
        and not exists(select 1 from control k where k.project_id=d.project_id and k.control_rev>d.control_rev and k.paused=1))",
        params![j.p,j.a,j.c,action,digest,now(),stage,j.head],|r|r.get(0))?)
}
impl Job {
    pub fn check(&self, db: &Db) -> Result<()> {
        self.ensure_active()?;
        let tx = db.unchecked_transaction()?;
        if !permits_effect(&tx, self, &self.stage)? {
            return Err("保护策略、候选、授权或租约已失效，保留现场".into());
        }
        tx.commit()?;
        self.ensure_active()
    }
}
fn merge_intent(db: &Db, j: &Job, r: &str) -> Result<()> {
    db.execute(
        "insert into intent values(?1,?2,'merge',?3,?4,'pending')",
        params![j.a, r, j.c, j.base],
    )?;
    db.execute(
        "update attempt set state='merging' where attempt_id=?",
        [&j.a],
    )?;
    db.execute("update task set status='merging' where task_id=?", [&j.t])?;
    next(db, j, "merge", "测试通过，正在核对主线并快进")
}
// 合入事实已成立，补签收只核对主线，不再写候选。等待签收不限时，由本人这次确认
// 将未撤销的租约和预留续到当前控制代次。已撤销的租约不能复活。
fn renew_acceptance(db: &Db, j: &Job) -> Result<()> {
    let until = now() + LEASE;
    let renewed = db.execute(
        "update lease set expires_at=max(expires_at,?1) where attempt_id=?2 and project_id=?3 and revoked_at is null
         and exists(select 1 from merge_fact where candidate_id=?4 and project_id=?3 and actual_ref=?5)",
        params![until, j.a, j.p, j.c, j.head],
    )?;
    if renewed != 1
        || db.execute(
            "update reservation set expires_at=max(expires_at,?1) where attempt_id=?2 and project_id=?3",
            params![until, j.a, j.p],
        )? != 1
    {
        return Err("合入事实、租约或预留已失效，请核对交付证据".into());
    }
    db.execute(
        "update attempt set control_rev=? where attempt_id=? and state='merging'",
        params![control(db, &j.p)?.0, j.a],
    )?;
    Ok(())
}
pub fn command(db: &Db, p: &str, cmd: &str, b: &V, receipt: &str, free: i64) -> Result<()> {
    let t = field(b, "id", 60)?;
    if cmd == "prepareTask" {
        return claim_kind(db, Some((p, t)), free, true);
    }
    if cmd == "run" {
        return claim(db, Some((p, t)), free);
    }
    if cmd == "retryCleanup" {
        let a = field(b, "attempt", 64)?;
        let n = db.execute("update operation set stage='cleanup' where project=?1 and task=?2 and attempt_id=?3 and stage='held' and exists(select 1 from delivery where delivery_id=?3 and project_id=?1)",params![p,t,a])?;
        if n != 1 {
            return Err("回收记录已变化".into());
        }
        cleanup_permit(db, p, a, receipt)?;
        return state(db, p, t, "cleanup", "已交付，正在重新核对工作树");
    }
    let j = jobs(db)?
        .into_iter()
        .find(|j| j.p == p && j.t == t && b["attempt"] == j.a)
        .ok_or("本次执行已变化")?;
    if j.stage == "tested"
        && matches!(cmd, "approve" | "mergeOnly")
        && db
            .prepare(
                "select 1 from operation where project=? and stage in ('merge','accept','verify')",
            )?
            .exists([p])?
    {
        return Err("请先完成项目内待签收的合入".into());
    }
    if matches!(j.stage.as_str(), "workspace" | "candidate") {
        if cmd != "cancel" {
            return Err("工作树已保留，等待受管执行".into());
        }
        // 这两个阶段没有在途写者。租约到期或控制代次变化后不能继续，须能结束并重开。
        if b["candidate"].as_str().unwrap_or("") != j.c {
            return Err("候选已变化，请刷新后重试".into());
        }
        if !idle(db, &j)? {
            return isolate(db, &j, "取消时写者退出未确认");
        }
        return retire(
            db,
            &j,
            "已取消，工作树与候选保留。可重开修订，再用新工作树准备",
        );
    }
    if cmd == "cancel" && j.stage == "executing" && j.repository.is_some() {
        if idle(db, &j)? {
            return stop(db, &j, "本人在派发前停止，未发送");
        }
        // 写者收到停止信号后结束全部执行进程，再登记停止并交还工作树。
        return state(db, p, t, "executing", "正在停止，等待执行进程全部退出");
    }
    if cmd == "cancel" && !matches!(j.stage.as_str(), "merge" | "cleanup" | "accept" | "verify") {
        return stop(db, &j, "已取消本次演练，现场保留");
    }
    if b["candidate"] != j.c || control(db, p)?.2 {
        return Err("候选已变化或项目已暂停".into());
    }
    match (cmd, j.stage.as_str()) {
        ("reject", "permit" | "approve" | "tested") => {
            db.execute(
                "insert into intent values(?1,?2,'reject',?3,?4,'done')",
                params![id(), receipt, j.c, j.stage],
            )?;
            stop(db, &j, "本人已退回，原许可失效。可重开修订返工")
        }
        ("permit", "permit") => {
            use_decision(db, &j, "test", receipt)?;
            db.execute(
                "insert into intent values(?1,?2,'test',?3,?4,'pending')",
                params![id(), receipt, j.c, j.head],
            )?;
            next(
                db,
                &j,
                if j.repository.is_some() {
                    "textTest"
                } else {
                    "test"
                },
                "已单独允许测试，尚未批准合入",
            )
        }
        ("mergeOnly", "approve" | "tested") => {
            use_decision(db, &j, "merge", receipt)?;
            merge_intent(db, &j, receipt)
        }
        ("accept", "accept") => {
            renew_acceptance(db, &j)?;
            use_decision(db, &j, "accept", receipt)?;
            db.execute(
                "insert into intent values(?1,?2,'verify',?3,?4,'pending')",
                params![id(), receipt, j.c, control(db, p)?.0.to_string()],
            )?;
            next(db, &j, "verify", "签收前正在核对主线与原交付证据")
        }
        ("approve", "approve" | "tested") => {
            use_decision(db, &j, "merge", receipt)?;
            use_decision(db, &j, "accept", receipt)?;
            merge_intent(db, &j, receipt)
        }
        _ => Err("操作与当前阶段不符".into()),
    }
}
fn apply(db: &Db, j: &Job, r: &V, build: &str) -> Result<()> {
    let (p, t, a, c) = (&j.p, &j.t, &j.a, &j.c);
    if !j.writer.is_empty() || !current(db, j)? {
        return Ok(());
    }
    if matches!(j.stage.as_str(), "cleanup" | "verify" | "merge") && r["head"] != j.head {
        return isolate(db, j, "主线回执不符");
    }
    if j.ensure_active().is_err() || !permits_effect(db, j, &j.stage)? {
        if j.stage == "executing" {
            return resumable(db, j, "回合已结束，登记候选前停止或许可失效");
        }
        if j.repository.is_some() || matches!(j.stage.as_str(), "merge" | "cleanup") {
            return isolate(db, j, "回执归属或许可已变化");
        }
        return stop(db, j, "策略或许可已失效，未采纳迟到结果");
    }
    match j.stage.as_str() {
        "executing" => execution::complete(db, j, r),
        "prepare" => {
            if let Some(b) = &j.repository {
                if r["base"] != b["base"] || r["repo"] != b["key"] {
                    return isolate(db, j, "工作树回执不符");
                }
                db.execute(
                    "update intent set outcome='done' where intent_id=?",
                    [format!("setup-{a}")],
                )?;
                db.execute(
                    "insert into workspace values(?1,?2,?3,?1,?1,?4,?5,'active')",
                    params![
                        a,
                        p,
                        field(b, "key", 64)?,
                        field(b, "base", 64)?,
                        field(r, "creation", 64)?
                    ],
                )?;
                return next(db, j, "workspace", "独占工作树已就绪，未启动模型");
            }
            let cid = id();
            let base = field(r, "base", 64)?;
            let head = field(r, "head", 64)?;
            db.execute(
                "update intent set outcome='done' where intent_id=?",
                [format!("setup-{a}")],
            )?;
            db.execute(
                "insert into workspace values(?1,?2,?1,?1,?1,?3,?4,'active')",
                params![a, p, base, r["creation"].as_str().unwrap_or(a)],
            )?;
            db.execute(
                "insert into candidate values(?1,?2,?3,1,?4,?5,'preview',1,'layout.json',?6)",
                params![cid, p, a, base, head, j.risk],
            )?;
            db.execute(
                "update operation set candidate=?1 where attempt_id=?2",
                params![cid, a],
            )?;
            db.execute(
                "insert into review values(?1,?2,?3,'audit','checks',null,0,'running',1)",
                params![a, p, cid],
            )?;
            next(db, j, "review", "已提交候选，正在独立检查文件范围")
        }
        "review" => {
            let verdict = match r["verdict"].as_str() {
                Some(v @ ("pass" | "reject" | "owner"))
                    if r["error"].is_null()
                        && r["files"] == 1
                        && r["head"] == j.head
                        && r["base"] == j.base =>
                {
                    if v == "pass" && j.risk {
                        "owner"
                    } else {
                        v
                    }
                }
                _ => "incomplete",
            };
            let issue = match verdict {
                "reject" => Some("差异超出演练范围，拒绝合入，请重开修订返工"),
                "incomplete" => Some("复核缺证，请核对环境后重开修订补证"),
                "owner" => Some("模拟保护，需本人判断合入与签收"),
                _ => None,
            };
            if let Some(reason) = issue {
                db.execute(
                    "insert into review_issue values(?1,1,'layout.json',?2,?3,null)",
                    params![a, reason, r.to_string()],
                )?;
            }
            if verdict == "incomplete" {
                db.execute(
                    "update review set verdict='incomplete' where review_id=?",
                    [a],
                )?;
            } else {
                db.execute(
                    "insert into review_step values(?1,1,?2,?3)",
                    params![a, j.head, now()],
                )?;
                db.execute("update review set model_proof='本地规则演练',covered=1,verdict=?1 where review_id=?2",params![verdict,a])?;
            }
            match verdict {
                "owner" => next(
                    db,
                    j,
                    "permit",
                    "复核完成 1/1 · 需本人处理，单独允许测试不会批准合入",
                ),
                "pass" => next(db, j, "test", "复核完成 1/1 · 正在比较遮挡前后坐标"),
                _ => stop(db, j, issue.unwrap_or("复核未通过")),
            }
        }
        "test" => {
            let (baseline, result, reason) = if !r["error"].is_null()
                || r["base"] != j.base
                || r["head"] != j.head
                || !r["before"].is_boolean()
                || !r["after"].is_boolean()
            {
                (
                    "unknown",
                    "blocked",
                    "测试环境或回执异常，等待环境恢复后重开修订重跑",
                )
            } else if r["before"] == false {
                (
                    "failed",
                    "blocked",
                    "原基线未复现遮挡，请核对基线后重开修订",
                )
            } else if r["after"] == true {
                (
                    "reproduced",
                    "fail",
                    "候选仍有遮挡，测试失败，请重开修订返工",
                )
            } else {
                ("reproduced", "pass", "")
            };
            db.execute(
                "insert into blob values(?1,?2,'audit',?3,?4,'fixture',1)",
                params![a, p, hash(r.to_string()), r.to_string().len()],
            )?;
            db.execute(
                "update operation set result=?1 where attempt_id=?2",
                params![r.to_string(), a],
            )?;
            db.execute(
                "insert into baseline values(?1,?2,'layout',?3,?4,?1)",
                params![a, p, j.base, baseline],
            )?;
            db.execute(
                "insert into test values(?1,?2,?3,?1,?1,?4,?5,?1)",
                params![a, p, c, j.needs_owner.then(|| format!("test-{a}")), result],
            )?;
            db.execute("update intent set outcome=? where action='test' and target=? and outcome='pending'",params![if result=="pass" {"done"}else{"failed"},c])?;
            if result != "pass" {
                return stop(db, j, reason);
            }
            if j.needs_owner {
                next(
                    db,
                    j,
                    "approve",
                    "测试通过 · 本人意见仍待处理，需另行决定合入与签收",
                )
            } else {
                merge_intent(db, j, &system_receipt(db, p, t)?)
            }
        }
        "merge" => {
            let receipt: String = db.query_row(
                "select receipt_id from intent where intent_id=?",
                [a],
                |r| r.get(0),
            )?;
            let accept = permits_effect(db, j, "accept")?;
            db.execute("update intent set outcome='done' where intent_id=?", [a])?;
            db.execute(
                "insert into merge_fact values(?1,?2,?3,?4,?5,?6)",
                params![
                    c,
                    p,
                    a,
                    j.head,
                    now(),
                    j.needs_owner.then(|| format!("merge-{a}"))
                ],
            )?;
            if !accept {
                return next(
                    db,
                    j,
                    "accept",
                    "候选已合入，尚未签收。后继任务仍在等待，签收后再回收。",
                );
            }
            deliver(db, j, r, build, &receipt)
        }
        "verify" => {
            let (receipt,rev):(String,String)=db.query_row("select receipt_id,expected_state from intent where action='verify' and target=? and outcome='pending'",[c],|r|Ok((r.get(0)?,r.get(1)?)))?;
            let (current, _, paused) = control(db, p)?;
            if paused || rev != current.to_string() {
                return stop(db, j, "控制状态已变化");
            }
            db.execute(
                "update intent set outcome='done' where receipt_id=?1 and action='verify'",
                [&receipt],
            )?;
            deliver(db, j, r, build, &receipt)
        }
        "cleanup" => {
            db.execute("delete from reservation where attempt_id=?", [a])?;
            let delta = r["delta"]
                .as_i64()
                .map_or_else(|| "未知".into(), |n| format!("{n:+} 字节"));
            db.execute(
                "update workspace set state='released' where workspace_id=?",
                [a],
            )?;
            next(
                db,
                j,
                "done",
                &format!(
                    "{} · 已回收工作树 · 卷可用变化 {delta} · {}",
                    if j.repository.is_some() {
                        "文本任务交付通过"
                    } else {
                        "布局演练通过"
                    },
                    j.head.chars().take(10).collect::<String>()
                ),
            )
        }
        _ => Err("未知阶段".into()),
    }
}
// 重启可能再次中断在已确认写者退出、尚未登记之间。仍须匹配同一份完成凭证。
fn merge_writer(db: &Db, j: &Job) -> Result<Option<(String, String)>> {
    Ok(db
        .query_row(
            "select process_id,group_id,start_identity,os_pid from process
        where project_id=? and attempt_id=? and start_identity like 'merge:%'
        and state in ('running','exited') order by rowid desc limit 1",
            params![j.p, j.a],
            |r| {
                let writer: String = r.get(0)?;
                let key = completion_key(
                    j,
                    &writer,
                    &r.get::<_, String>(1)?,
                    &r.get::<_, String>(2)?,
                    r.get(3)?,
                );
                Ok((writer, key))
            },
        )
        .optional()?)
}
impl App {
    pub fn inspect_evidence(&self, p: &str, t: &str) -> Result<V> {
        let mut records = evidence(&self.db, p, t)?;
        for record in records.as_array_mut().ok_or("演练证据格式错误")? {
            if record["mergeState"] != "unknown" {
                continue;
            }
            let Some(j) = load_jobs(&self.db, Some(field(record, "attempt", 64)?))?.pop() else {
                continue;
            };
            let matched = merge_writer(&self.db, &j)?
                .is_some_and(|(_, key)| workspace::completed(&self.root, &j, &key));
            record["proofMatched"] = json!(matched);
            record["mainline"] = json!(workspace::inspect_mainline(&self.root, &j));
        }
        Ok(records)
    }
    pub fn recover_jobs(&mut self) -> Result<()> {
        for j in jobs(&self.db)? {
            let tx = self.db.transaction()?;
            if j.stage == "merge" {
                let prior = merge_writer(&tx, &j)?;
                // 意图已提交但尚无派发记录，不能重放快进或把未执行当作失联。
                if prior.is_none() && idle(&tx,&j)? && !tx.query_row("select exists(select 1 from process where attempt_id=? and start_identity like 'merge:%')",[&j.a],|r|r.get::<_,bool>(0))? {
                    stop(&tx,&j,"快进前服务中断，未派发合入，请重开修订重新验证")?;
                    tx.commit()?;
                    continue;
                }
                if let Some((writer, key)) = prior
                    && workspace::completed(&self.root, &j, &key)
                {
                    tx.execute(
                        "update process set state='exited' where process_id=?",
                        [writer],
                    )?;
                } else {
                    isolate(&tx, &j, "缺少本轮合入完成凭证")?;
                    tx.commit()?;
                    continue;
                }
            }
            // 执行进程可能比服务活得久。按本次尝试的标记全部结束后，才登记旧写者退出。
            if j.stage == "executing" && j.repository.is_some() && guard::clear(&j.a).is_ok() {
                tx.execute(
                    "update process set state='exited' where attempt_id=? and state='running' and start_identity like 'executing:%'",
                    [&j.a],
                )?;
            }
            if !idle(&tx, &j)? {
                isolate(&tx, &j, "旧写者退出未确认")?;
                tx.commit()?;
                continue;
            }
            if j.stage == "executing" && j.repository.is_some() {
                resumable(&tx, &j, "e0 服务曾中断，上次的执行进程已全部结束")?;
                tx.commit()?;
                continue;
            }
            tx.commit()?;
            if j.stage == "merge" {
                let result = workspace::run(&self.root, &j, true);
                let tx = self.db.transaction()?;
                match result {
                    Ok(v) => apply(&tx, &j, &v, &self.build)?,
                    Err(e) => isolate(&tx, &j, &e.to_string())?,
                }
                tx.commit()?;
            } else if matches!(j.stage.as_str(), "verify" | "cleanup") {
                let tx = self.db.transaction()?;
                stop(&tx, &j, "服务重启，请重新核对")?;
                tx.commit()?;
            } else if !matches!(
                j.stage.as_str(),
                "permit" | "approve" | "accept" | "workspace" | "candidate" | "tested"
            ) {
                let tx = self.db.transaction()?;
                stop(&tx, &j, "服务已重启，保留未交付工作区，可重开")?;
                tx.commit()?;
            }
        }
        Ok(())
    }
    // 回执留到事务提交成功。磁盘恢复只重试登记，不能再次执行副作用。
    fn settle(&mut self) -> Result<()> {
        if let Some((j, result)) = &self.unsettled {
            let tx = self.db.transaction()?;
            // 线程返回和登记之间可能发生接管。每次重试登记都重新核对本轮写者。
            let result = match result {
                Ok(_)
                    if j.repository.is_some()
                        && matches!(j.stage.as_str(), "merge" | "verify")
                        && (!merge_writer(&tx, j)?
                            .is_some_and(|(_, key)| workspace::completed(&self.root, j, &key))
                            || workspace::inspect_mainline(&self.root, j) != "指向候选") =>
                {
                    Err(Failure::Unknown("登记前主线或完成凭证变化".into()))
                }
                Ok(v)
                    if j.stage == "executing"
                        && (v["writer"] != j.writer
                            || workspace::managed::verify_writer(
                                &self.root.join(&j.a),
                                &j.a,
                                &j.writer,
                            )
                            .is_err()) =>
                {
                    Err(Failure::Unknown("候选登记前写者归属已变化".into()))
                }
                _ => result.clone(),
            };
            finish(&tx, j, result, &self.build)?;
            tx.commit()?;
            self.unsettled = None;
        }
        Ok(())
    }
    pub fn tick(&mut self) -> Result<()> {
        self.tick_with(|root, run| {
            if run.stage == "executing" {
                return execution::run(&root, &run).map_err(|e| {
                    if e.is::<workspace::managed::Stopped>() {
                        Failure::Stopped(e.to_string())
                    } else {
                        Failure::Unknown(e.to_string())
                    }
                });
            }
            workspace::run(&root, &run, false).map_err(|e| {
                if e.is::<workspace::Prerequisite>() {
                    Failure::Prerequisite(e.to_string())
                } else if e.is::<workspace::Uncertain>() {
                    Failure::Unknown(e.to_string())
                } else {
                    Failure::Known(e.to_string())
                }
            })
        })
    }

    fn tick_with(&mut self, execute: fn(PathBuf, Job) -> Output) -> Result<()> {
        self.settle()?;
        while let Some(i) = self.workers.iter().position(|(_, h)| h.is_finished()) {
            let (j, h) = self.workers.swap_remove(i);
            self.unsettled = Some((
                j,
                h.join()
                    .unwrap_or_else(|_| Err(Failure::Unknown("执行线程退出".into()))),
            ));
            self.settle()?;
        }
        let free = workspace::free(&self.root)?;
        if free < FLOOR {
            return Ok(());
        }
        for _ in self.workers.len()..LANES {
            let tx = self.db.transaction()?;
            let mut selected = None;
            for j in jobs(&tx)? {
                if self.workers.iter().any(|(w, _)| w.a == j.a) {
                    continue;
                }
                if !idle(&tx, &j)? {
                    isolate(&tx, &j, "发现未退出的写者")?;
                    continue;
                }
                if j.repository.is_some() && matches!(j.stage.as_str(), "checking" | "textTest") {
                    review::advance(&tx, &self.root, &j)?;
                    continue;
                }
                // 待签收的候选已在主线上，租约到期不能改记失败，只能由本人补签收。
                if matches!(
                    j.stage.as_str(),
                    "workspace" | "candidate" | "tested" | "accept"
                ) {
                    continue;
                }
                let paused = control(&tx, &j.p)?.2;
                if j.stage == "merge" {
                    let valid = permits_effect(&tx, &j, "merge")?;
                    if !valid || paused {
                        stop(&tx, &j, "合入条件已变化，未启动快进，请重新打开修订")?;
                        continue;
                    }
                }
                if j.stage == "test" && j.needs_owner && !permits_effect(&tx, &j, "test")? {
                    stop(&tx, &j, "原测试许可已过期、撤销或被暂停，需重开修订")?;
                    continue;
                }
                if paused {
                    continue;
                }
                if !matches!(j.stage.as_str(), "cleanup" | "merge" | "verify") {
                    let live:bool=tx.query_row("select exists(select 1 from lease where attempt_id=?1 and revoked_at is null and expires_at>?2)",params![j.a,now()],|r|r.get(0))?;
                    if !live {
                        stop(&tx, &j, "租约已过期，保留现场")?;
                        continue;
                    }
                    if matches!(j.stage.as_str(), "permit" | "approve") {
                        continue;
                    }
                }
                if j.stage == "executing" && !execution::authorized(&tx, &j)? {
                    stop(&tx, &j, "执行来源或授权失效，未派发")?;
                    continue;
                }
                selected = Some(j);
                break;
            }
            if selected.is_none() && tx.query_row(
                "select exists(select 1 from control c where pilot_enabled=1 and paused=0
                 and control_rev=(select max(control_rev) from control where project_id=c.project_id))",
                [], |r|r.get::<_,bool>(0))?{
                claim(&tx,None,free)?;
            }
            if let Some(j) = selected.as_mut() {
                register(&tx, j, &self.owner)?;
            }
            tx.commit()?;
            if let Some(j) = selected {
                let root = self.root.clone();
                let run = j.clone();
                self.workers
                    .push((j, thread::spawn(move || execute(root, run))))
            }
        }
        // 研究结算失败不能回滚已经登记的执行动作。
        let tx = self.db.transaction()?;
        research::observe(&tx, now())?;
        tx.commit()?;
        Ok(())
    }
}

fn report_delivery(db: &Db, p: &str, t: &str, a: &str, build: &str, fixture: bool) -> Result<()> {
    let (observation, result, label) = if fixture {
        ("布局样例已复验", "pass", "样例复验通过")
    } else {
        (
            "普通文本已交付，生效版本效果待验证",
            "pending",
            "普通文本已交付",
        )
    };
    db.execute("insert into verification select ?1||':'||finding_id,?2,finding_id,?1,?3,?5,?6 from finding where project_id=?2 and task_id=?4 and status in ('linked','attached')",params![a,p,build,t,observation,result])?;
    let sources = rows(
        db,
        "select json_object('key',q.proposal_id,'title',s.title) from verification v join proposal q using(project_id,finding_id) join proposal_state s using(proposal_id) where v.project_id=?1 and v.delivery_id=?2 and q.rowid=(select max(x.rowid) from proposal x where x.project_id=q.project_id and x.finding_id=q.finding_id)",
        params![p, a],
    )?;
    for source in sources.as_array().unwrap() {
        let key = field(source, "key", 64)?;
        let text = format!(
            "{} · {label} · 生效版本效果待验证 · 交付 {a} · 原提案 {key}",
            field(source, "title", 512)?
        );
        board::emit(db, p, "verified", key, &text)?;
        board::emit(db, p, "verified", t, &text)?;
    }
    Ok(())
}

fn deliver(db: &Db, j: &Job, r: &V, build: &str, receipt: &str) -> Result<()> {
    let (p, t, a, c) = (&j.p, &j.t, &j.a, &j.c);
    db.execute(
        "insert into delivery values(?1,?2,?3,?4,?1,?5,?6)",
        params![
            a,
            p,
            c,
            j.head,
            j.needs_owner.then(|| format!("accept-{receipt}")),
            receipt
        ],
    )?;
    if j.repository.is_some() && db.execute("update intent set expected_state=? where intent_id='repo-'||? and expected_state=? and outcome='done'",params![j.head,p,j.base])?!=1{return Err("项目基线已变化".into())}
    db.execute("update task set status='delivered' where task_id=?", [t])?;
    db.execute(
        "update dependency set status='verified',evidence_id=?1,checked_rev=(select head_rev from task where task_id=?2) where prerequisite_id=?2",
        params![a, t],
    )?;
    report_delivery(db, p, t, a, build, j.repository.is_none())?;
    cleanup_permit(db, p, a, receipt)?;
    close(db, j)?;
    next(
        db,
        j,
        "cleanup",
        if r["recovered"] == true {
            "已核对现有主线并补登记，正在回收"
        } else {
            "交付已登记，正在检查工作树归属"
        },
    )
}

// 交付历史独立于即时动态的显示上限及工作树的存续。
pub fn evidence(db: &Db, p: &str, t: &str) -> Result<V> {
    rows(db, "select json_object('revision',a.revision,'mode',a.mode,'stage',o.stage,
      'base',c.base_ref,'head',c.head_ref,'scope',c.scope,'review',r.verdict,
      'vision',(select summary from activity where project=a.project_id and subject=c.candidate_id and kind='vision' order by seq desc limit 1),
      'textEvidence',case when c.policy_id='ordinary' and x.result is not null then json(o.result) end,
      'reviewProof',case when c.policy_id='ordinary' then json(r.model_proof) end,
      'issue',(select case when c.policy_id='ordinary' then evidence_ref else severity end from review_issue where review_id=r.review_id and ordinal=1),
      'rejected',(select receipt_id from intent where target=c.candidate_id and action='reject'),
      'rework',(select outcome from intent where intent_id='rework-'||a.attempt_id),
      'received',(select receipt_id from intent where action='reworkReceived' and target=a.attempt_id),
      'mergeState',(select outcome from intent where intent_id=a.attempt_id and action='merge'),
      'attempt',a.attempt_id,'candidate',c.candidate_id,
      'tested',x.result,'layout',case when a.binding_id='fixture' then json(o.result) end,
      'execution',(select json_object('provider',b.provider,'requested',b.requested,'actual',b.actual,'state',u.state,
       'writer',(select process_id from process where attempt_id=a.attempt_id and start_identity like 'executing:%' order by rowid desc limit 1))
       from session s join model b using(binding_id) join turn u using(session_id) where s.attempt_id=a.attempt_id and b.binding_id=a.binding_id and b.role='executor'),'merged',m.actual_ref,'delivery',d.delivery_id,
      'released',w.state='released','verification',v.observation,
      'effect',case when d.delivery_id is not null then coalesce(
        (select '隔离布局回看通过 · '||build_id from signal
         where signal_id='layout:'||d.delivery_id and project_id=d.project_id and kind='fixture-layout-pass'),
        '生效版本效果待验证') end,
      'actions',(select json_group_array(u.action) from decision_use u where u.candidate_id=c.candidate_id))
      from operation o join attempt a using(attempt_id)
      left join candidate c on c.candidate_id=o.candidate
      left join review r using(candidate_id)
      left join test x using(candidate_id)
      left join merge_fact m using(candidate_id)
      left join delivery d using(candidate_id)
      left join verification v on v.verification_id=(select min(verification_id) from verification where delivery_id=d.delivery_id)
      left join workspace w using(attempt_id)
      where o.project=?1 and o.task=?2 order by o.rowid desc limit 24",params![p,t])
}

#[cfg(test)]
mod confirmation_tests {
    use super::*;

    mod w1_tests {
        include!("w1_tests.rs");
    }
    mod j1_tests {
        include!("j1_tests.rs");
    }

    struct Temp(PathBuf);
    impl Drop for Temp {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).unwrap();
        }
    }

    #[test]
    fn queued_question_and_forget_require_confirmation_without_starting_workers() -> Result<()> {
        let root = Temp(test_dir().join(format!("e0-test-{}", id())));
        fs::create_dir(&root.0)?;
        let mut app = App::open(root.0.clone())?;
        let p = app.call(
            &json!({"project":"global","cmd":"project","body":{"name":"演练"},"request":id()}),
        )?["id"]
            .clone();
        let command =
            |cmd: &str, body: V| json!({"project":p,"cmd":cmd,"body":body,"request":id()});
        let confirm = |app: &mut App, mut v: V| -> Result<V> {
            assert!(app.call(&v).is_err());
            v["preview"] = json!(app.owner);
            let ticket = app.call(&v)?["ticket"].clone();
            v.as_object_mut().unwrap().remove("preview");
            v["ticket"] = ticket;
            let result = app.call(&v)?;
            assert!(app.call(&v).is_err());
            v.as_object_mut().unwrap().remove("ticket");
            v["preview"] = json!(app.owner);
            assert_eq!(app.call(&v)?["cached"], result);
            Ok(result)
        };
        let task = app.call(&command("create", json!({"title":"本地排队"})))?["id"].clone();
        let message = confirm(
            &mut app,
            command(
                "ask",
                json!({"id":task,"rev":1,"question":"合成问题","provider":"claude","model":"fixture"}),
            ),
        )?;
        confirm(
            &mut app,
            command(
                "reviseQuestion",
                json!({"id":message["id"],"messageRev":1,"question":"修改问题"}),
            ),
        )?;
        assert!(app.runner.is_none());
        app.call(&command("remember", json!({"text":"合成偏好"})))?;
        let view = app.call(&command("read", json!({})))?;
        confirm(
            &mut app,
            command("forget", json!({"id":view["memories"][0]["id"]})),
        )?;
        Ok(())
    }

    fn fixture() -> Result<(Temp, App, Job)> {
        let root = Temp(test_dir().join(format!("e0-test-{}", id())));
        fs::create_dir(&root.0)?;
        let mut app = App::open(root.0.clone())?;
        let p = app.call(
            &json!({"project":"global","cmd":"project","body":{"name":"演练"},"request":id()}),
        )?["id"]
            .clone();
        let cmd = |cmd: &str, body: V| json!({"project":p,"cmd":cmd,"body":body,"request":id()});
        let t =
            app.call(&cmd("create", json!({"title":"写者核对","exercise":true})))?["id"].clone();
        app.call(&cmd("ready", json!({"id":t,"rev":1})))?;
        app.call(&cmd("run", json!({"id":t})))?;
        let j = jobs(&app.db)?.remove(0);
        Ok((root, app, j))
    }

    #[test]
    fn orphan_blocks_writer() -> Result<()> {
        let (_root, app, j) = fixture()?;
        app.db.execute(
            "insert into process values('old',?1,?2,'old-group',42,'other-start','running')",
            params![j.p, j.a],
        )?;
        assert!(j.check(&app.db).is_err());
        Ok(())
    }

    fn dispatch(app: &App) -> Result<Job> {
        let mut j = jobs(&app.db)?.remove(0);
        register(&app.db, &mut j, &app.owner)?;
        Ok(j)
    }
    fn execute(app: &mut App, stage: &str) -> Result<Job> {
        let j = dispatch(app)?;
        assert_eq!(j.stage, stage);
        let v = workspace::run(&app.root, &j, false)?;
        let tx = app.db.transaction()?;
        finish(&tx, &j, Ok(v), &app.build)?;
        tx.commit()?;
        Ok(j)
    }
    fn count(db: &Db, query: &str) -> i64 {
        db.query_row(query, [], |r| r.get(0)).unwrap()
    }
    #[test]
    fn stale_receipt_and_unknown_prepare_are_fenced() -> Result<()> {
        let (root, app, mut old) = fixture()?;
        register(&app.db, &mut old, &app.owner)?;
        app.db.execute("update process set state='exited'", [])?;
        let current = dispatch(&app)?;
        assert!(old.check(&app.db).is_err());
        finish(
            &app.db,
            &old,
            Ok(json!({"base":"old","head":"old"})),
            &app.build,
        )?;
        current.check(&app.db)?;
        assert_eq!(count(&app.db, "select count(*) from candidate"), 0);
        drop(app);
        let app = App::open(root.0.clone())?;
        assert!(jobs(&app.db)?.is_empty());
        assert_eq!(
            count(
                &app.db,
                "select count(*) from attempt where state='isolated'"
            ),
            1
        );
        assert_eq!(
            count(
                &app.db,
                "select count(*) from intent where outcome='unknown'"
            ),
            1
        );
        assert_eq!(count(&app.db, "select count(*) from reservation"), 1);
        assert!(current.check(&app.db).is_err());
        Ok(())
    }

    #[test]
    fn restart_checks_writer_before_recording_merge() -> Result<()> {
        for (valid, already_exited) in [(false, false), (true, false), (true, true)] {
            let (root, mut app, _) = fixture()?;
            for stage in ["prepare", "review", "test"] {
                execute(&mut app, stage)?;
            }
            let j = dispatch(&app)?;
            let result = workspace::run(&app.root, &j, false)?;
            let dir = root.0.join(&j.a);
            if !valid {
                fs::write(dir.join("completed"), "old")?;
            }
            if already_exited {
                app.db.execute(
                    "update process set state='exited' where process_id=?",
                    [&j.writer],
                )?;
            }
            drop(app);
            let mut app = App::open(root.0.clone())?;
            finish(&app.db, &j, Ok(result), &app.build)?;
            assert_eq!(
                count(&app.db, "select count(*) from merge_fact"),
                i64::from(valid)
            );
            assert_eq!(
                count(&app.db, "select count(*) from delivery"),
                i64::from(valid)
            );
            assert!(dir.join("worker").is_dir());
            if valid {
                execute(&mut app, "cleanup")?;
                assert!(!dir.join("worker").exists());
            } else {
                assert_eq!(
                    count(
                        &app.db,
                        "select count(*) from intent where outcome='unknown'"
                    ),
                    1
                );
                assert_eq!(
                    count(
                        &app.db,
                        "select count(*) from workspace where state='isolated'"
                    ),
                    1
                );
                let audit = app.inspect_evidence(&j.p, &j.t)?;
                assert_eq!(audit[0]["proofMatched"], false);
                assert_eq!(audit[0]["mainline"], "指向候选");
                app.tick()?;
                assert!(app.workers.is_empty());
            }
        }
        Ok(())
    }

    #[test]
    fn replaced_owner_isolated_before_review() -> Result<()> {
        let (root, mut app, j) = fixture()?;
        execute(&mut app, "prepare")?;
        let dir = root.0.join(&j.a);
        fs::rename(dir.join("owner"), dir.join("original"))?;
        fs::write(dir.join("owner"), &j.a)?;
        app.tick()?;
        while app.workers.iter().any(|(_, h)| !h.is_finished()) {
            thread::sleep(Duration::from_millis(5));
        }
        app.tick()?;
        assert!(app.workers.is_empty());
        assert_eq!(
            count(
                &app.db,
                "select count(*) from workspace where state='isolated'"
            ),
            1
        );
        assert!(dir.join("worker").is_dir());
        Ok(())
    }

    #[test]
    fn orphan_prevents_cleanup_after_delivery() -> Result<()> {
        let (root, mut app, j) = fixture()?;
        for stage in ["prepare", "review", "test", "merge"] {
            execute(&mut app, stage)?;
        }
        // 用管道控制的本地夹具模拟旧写者，重启后仍能向原目录迟到写入。
        use std::os::unix::process::CommandExt;
        use std::process::{Command, Stdio};
        let late = root.0.join(&j.a).join("late");
        let mut child = Command::new("/bin/cat")
            .env_clear()
            .process_group(0)
            .stdin(Stdio::piped())
            .stdout(fs::File::create_new(&late)?)
            .spawn()?;
        app.db.execute(
            "insert into process values('old',?1,?2,?3,?4,'other-start','unknown')",
            params![j.p, j.a, child.id().to_string(), child.id()],
        )?;
        drop(app);
        let mut app = App::open(root.0.clone())?;
        app.tick()?;
        child.stdin.take().unwrap().write_all(b"late")?;
        assert!(child.wait()?.success());
        assert_eq!(fs::read(late)?, b"late");
        assert!(app.workers.is_empty());
        assert_eq!(count(&app.db, "select count(*) from delivery"), 1);
        assert_eq!(
            count(
                &app.db,
                "select count(*) from workspace where state='isolated'"
            ),
            1
        );
        assert!(root.0.join(&j.a).join("worker").is_dir());
        Ok(())
    }

    #[test]
    fn missing_policy_blocks_dispatch_and_late_fixture_writes() -> Result<()> {
        let root = Temp(test_dir().join(format!("e0-test-{}", id())));
        fs::create_dir(&root.0)?;
        let mut app = App::open(root.0.clone())?;
        let p = app.call(
            &json!({"project":"global","cmd":"project","body":{"name":"演练"},"request":id()}),
        )?["id"]
            .clone();
        let cmd = |cmd: &str, body: V| json!({"project":p,"cmd":cmd,"body":body,"request":id()});
        let t =
            app.call(&cmd("create", json!({"title":"策略检查","exercise":true})))?["id"].clone();
        app.call(&cmd("ready", json!({"id":t,"rev":1})))?;
        app.db.execute("delete from policy", [])?;
        assert!(app.call(&cmd("run", json!({"id":t}))).is_err());
        assert!(jobs(&app.db)?.is_empty());
        app.db.execute(
            "insert into policy values('preview',1,'built-in','仅演练仓库',?1,1)",
            [hash(RULES)],
        )?;
        app.call(&cmd("run", json!({"id":t})))?;
        let j = jobs(&app.db)?.remove(0);
        j.check(&app.db)?;
        app.db
            .execute("update policy set integrity='invalid'", [])?;
        assert!(j.check(&app.db).is_err());
        apply(
            &app.db,
            &j,
            &json!({"base":"base","head":"head","files":1,"verdict":"pass","before":true,"after":false}),
            &app.build,
        )?;
        assert!(jobs(&app.db)?.is_empty());
        assert!(!root.0.join(&j.a).exists());
        Ok(())
    }

    #[test]
    fn protected_candidate_requires_fresh_single_use_confirmation() -> Result<()> {
        let root = Temp(test_dir().join(format!("e0-test-{}", id())));
        fs::create_dir(&root.0)?;
        let mut app = App::open(root.0.clone())?;
        let p = app.call(
            &json!({"project":"global","cmd":"project","body":{"name":"演练"},"request":id()}),
        )?["id"]
            .clone();
        let command =
            |cmd: &str, body: V| json!({"project":p,"cmd":cmd,"body":body,"request":id()});
        let task = app.call(&command(
            "create",
            json!({"title":"合成候选","exercise":true,"protected":true}),
        ))?["id"]
            .clone();
        app.call(&command("ready", json!({"id":task,"rev":1})))?;
        app.call(&command("run", json!({"id":task})))?;
        // 只模拟工作线程返回值，绝不启动调度器或访问工作树。
        let advance = |app: &App| {
            apply(
                &app.db,
                &jobs(&app.db)?[0],
                &json!({"base":"base","head":"head","files":1,"verdict":"pass","before":true,"after":false}),
                &app.build,
            )
        };
        advance(&app)?;
        advance(&app)?;
        let j = jobs(&app.db)?.remove(0);
        let body = json!({"id":task,"attempt":j.a,"candidate":j.c,"rev":1});
        let mut preview = command("permit", body.clone());
        preview["preview"] = json!(app.owner);
        assert_eq!(
            app.call(&preview)?["permitMessage"],
            "仅允许测试当前样例候选，不授权合入"
        );
        let mut permit = command("permit", body.clone());
        permit["body"]["confirmed"] = json!(true);
        assert!(app.call(&permit).is_err());
        permit["preview"] = json!("forged");
        assert!(app.call(&permit).is_err());
        let authorize = |app: &mut App, mut request: V| -> Result<V> {
            request["preview"] = json!(app.owner);
            let response = app.call(&request)?;
            assert!(response["detail"].as_str().unwrap().contains(&j.c));
            request.as_object_mut().unwrap().remove("preview");
            request["ticket"] = response["ticket"].clone();
            Ok(request)
        };
        let mut swapped = authorize(&mut app, command("permit", body.clone()))?;
        swapped["body"]["candidate"] = json!("other");
        assert!(app.call(&swapped).is_err());
        swapped["body"] = body.clone();
        assert!(app.call(&swapped).is_err());
        let mut changed_task = authorize(&mut app, command("permit", body.clone()))?;
        changed_task["body"]["id"] = json!(id());
        assert!(app.call(&changed_task).is_err());
        let mut changed_request = authorize(&mut app, command("permit", body.clone()))?;
        changed_request["request"] = json!(id());
        assert!(app.call(&changed_request).is_err());
        let stale = authorize(&mut app, command("permit", body.clone()))?;
        app.call(&command("pause", json!({"enabled":true,"rev":1})))?;
        let mut resume = command("pause", json!({"enabled":false,"rev":2}));
        resume["preview"] = json!(app.owner);
        let ticket = app.call(&resume)?["ticket"].clone();
        resume.as_object_mut().unwrap().remove("preview");
        resume["ticket"] = ticket;
        app.call(&resume)?;
        assert!(app.call(&stale).is_err());
        let permit = authorize(&mut app, command("permit", body.clone()))?;
        app.call(&permit)?;
        assert!(app.call(&permit).is_err());
        advance(&app)?;
        let mut changed = authorize(&mut app, command("approve", body.clone()))?;
        changed["cmd"] = json!("mergeOnly");
        assert!(app.call(&changed).is_err());
        let approved = authorize(&mut app, command("approve", body.clone()))?;
        app.call(&approved)?;
        assert!(app.call(&approved).is_err());
        assert_eq!(jobs(&app.db)?[0].stage, "merge");
        let job = jobs(&app.db)?.remove(0);
        let reader = Db::open_with_flags(
            root.0.join("business.db"),
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
        )?;
        job.check(&reader)?;
        for sql in [
            "update policy set enabled=0",
            "update policy set source='other'",
            "update policy set protected_scope='all'",
            "update lease set expires_at=0",
            "update operation set stage='failed'",
            "update operation set protected=0",
        ] {
            app.db.execute(sql, [])?;
            assert!(job.check(&reader).is_err(), "{sql}");
            app.db.execute_batch("update policy set enabled=1,source='built-in',protected_scope='仅演练仓库'; update lease set expires_at=9223372036854775807; update operation set stage='merge',protected=1;")?;
        }
        let cancelled = jobs(&app.db)?.remove(0);
        cancelled.pause(&job.p, Some(&job.a));
        assert!(cancelled.check(&reader).is_err());
        for sql in [
            "update lease set revoked_at=1",
            "update decision set revoked_at=1 where action='merge'",
        ] {
            let tx = app.db.transaction()?;
            tx.execute(sql, [])?;
            assert!(!permits_effect(&tx, &job, "merge")?);
            tx.rollback()?;
        }
        app.db
            .execute("update decision set revoked_at=1 where action='accept'", [])?;
        advance(&app)?;
        assert_eq!(jobs(&app.db)?[0].stage, "accept");
        let verify = authorize(&mut app, command("accept", body.clone()))?;
        app.call(&verify)?;
        let verifying = jobs(&app.db)?.remove(0);
        verifying.check(&reader)?;
        stop(&app.db, &verifying, "模拟核验失败")?;
        assert!(verifying.check(&reader).is_err());
        let retry = authorize(&mut app, command("accept", body))?;
        app.call(&retry)?;
        advance(&app)?;
        let cleanup = jobs(&app.db)?.remove(0);
        assert_eq!(cleanup.stage, "cleanup");
        cleanup.check(&reader)?;
        app.db.execute(
            "update decision set revoked_at=1 where action='cleanup'",
            [],
        )?;
        assert!(cleanup.check(&reader).is_err());
        Ok(())
    }

    fn dependency_scenario(test: impl FnOnce(&mut App, &str) -> Result<()>) -> Result<()> {
        let root = Temp(
            env::temp_dir()
                .canonicalize()?
                .join(format!("e0-d2-{}", id())),
        );
        fs::create_dir(&root.0)?;
        let mut app = App::open(root.0.clone())?;
        let p = call(&mut app, "global", "project", json!({"name":"隔离图"}))?;
        test(&mut app, p["id"].as_str().unwrap())
    }

    fn call(app: &mut App, p: &str, cmd: &str, body: V) -> Result<V> {
        app.call(&json!({"project":p,"cmd":cmd,"body":body,"request":id()}))
    }

    fn f1_candidate(app: &mut App, p: &str) -> Result<V> {
        candidate_with_head(app, p, "head")
    }
    fn candidate_with_head(app: &mut App, p: &str, head: &str) -> Result<V> {
        let t = ready(app, p, json!([]))?;
        call(app, p, "run", json!({"id":t}))?;
        apply(
            &app.db,
            &jobs(&app.db)?[0],
            &json!({"base":"base","head":head}),
            &app.build,
        )?;
        Ok(t)
    }
    #[test]
    fn f1_missing_or_rejected_review_blocks_test() -> Result<()> {
        for (v, expected) in [
            (json!({}), "incomplete"),
            (
                json!({"base":"base","head":"head","files":1,"verdict":"reject"}),
                "reject",
            ),
        ] {
            dependency_scenario(|app, p| {
                f1_candidate(app, p)?;
                apply(&app.db, &jobs(&app.db)?[0], &v, &app.build)?;
                assert_eq!(
                    app.db
                        .query_row("select verdict from review", [], |r| r.get::<_, String>(0))?,
                    expected
                );
                assert!(jobs(&app.db)?.is_empty());
                Ok(())
            })?;
        }
        Ok(())
    }
    fn window_grant(app: &mut App, p: &str, target: &V) -> Result<V> {
        let mut v =
            json!({"project":p,"cmd":"vision","body":target,"request":id(),"preview":app.owner});
        let ticket = app.call(&v)?["ticket"].clone();
        v.as_object_mut().unwrap().remove("preview");
        v["ticket"] = ticket;
        v["window"] = json!(7);
        app.call(&v)
    }
    fn window_frame(g: V) -> V {
        json!({"grant":g["grant"],"window":7,"time":now(),"stamp":"区域","upperCovered":true,"lowerCovered":false})
    }
    #[test]
    fn w9_new_card_vision_feed() -> Result<()> {
        dependency_scenario(|app, p| {
            let task = call(app, p, "create", json!({"title":"隔离观察"}))?;
            let view = call(app, p, "read", json!({"after":null}))?;
            let card = &view["tasks"][0];
            assert_eq!(card["id"], task["id"]);
            let target = json!({"id":card["id"],"rev":card["rev"],"attempt":card["attempt"],
                "candidate":card["candidate"],"delivery":card["delivery"]});
            let frame = window_frame(window_grant(app, p, &target)?);
            let receipt = call(app, p, "visionFrame", frame.clone())?;
            assert!(call(app, p, "visionFrame", frame).is_err());
            let summary = field(&receipt, "summary", 512)?;
            assert!(
                summary.starts_with(
                    "隔离样例画面 · 上线遮挡 · 下线正常 · 修订 1 · 候选 无 · 窗口 7 · "
                )
            );
            for after in [view["cursor"].clone(), V::Null] {
                let page = call(app, p, "read", json!({"after":after}))?;
                let mut events = page["feed"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .filter(|x| x["type"] == "vision");
                let event = events.next().expect("应能读取画面动态");
                assert_eq!(event["target"], task["id"]);
                assert_eq!(event["text"], summary);
                assert!(events.next().is_none());
            }
            Ok(())
        })
    }

    #[test]
    fn w7_window() -> Result<()> {
        dependency_scenario(|app, p| {
            let t = f1_candidate(app, p)?;
            let j = jobs(&app.db)?.remove(0);
            let target = json!({"id":t,"rev":1,"attempt":j.a,"candidate":j.c,"delivery":null});
            assert!(call(app, p, "vision", target.clone()).is_err());
            let grant = |app: &mut App| window_grant(app, p, &target);
            let frame = window_frame;
            let mut wrong = frame(grant(app)?);
            wrong["window"] = json!(8);
            assert!(call(app, p, "visionFrame", wrong).is_err());
            let mut old = frame(grant(app)?);
            old["time"] = json!(now() - 60000);
            assert!(call(app, p, "visionFrame", old).is_err());
            let stopped = frame(grant(app)?);
            call(app, p, "visionStop", json!({"grant":stopped["grant"]}))?;
            assert!(call(app, p, "visionFrame", stopped).is_err());
            let valid = frame(grant(app)?);
            call(app, p, "visionFrame", valid.clone())?;
            assert!(call(app, p, "visionFrame", valid).is_err());
            let record = evidence(&app.db, p, t.as_str().unwrap())?;
            assert!(record[0]["vision"].as_str().unwrap().contains("下线正常"));
            assert_eq!(jobs(&app.db)?[0].stage, "review");
            let late = frame(grant(app)?);
            apply(
                &app.db,
                &j,
                &json!({"base":"base","head":"head","files":1,"verdict":"pass"}),
                &app.build,
            )?;
            assert!(call(app, p, "visionFrame", late).is_err());
            let paused = frame(grant(app)?);
            call(app, p, "pause", json!({"rev":1,"enabled":true}))?;
            assert!(call(app, p, "visionFrame", paused).is_err());
            assert!(grant(app).is_err());
            Ok(())
        })
    }

    #[test]
    fn p4_repair_limit_and_late_review() -> Result<()> {
        dependency_scenario(|app, p| {
            let t = f1_candidate(app, p)?;
            let first = jobs(&app.db)?.remove(0);
            let pass = json!({"base":"base","head":"head","files":1,"verdict":"pass"});
            for rev in 1..=3 {
                let review = jobs(&app.db)?.remove(0);
                assert_eq!(review.stage, "review");
                let target = json!({"id":t,"rev":rev,"attempt":review.a,"candidate":review.c,"delivery":null});
                let frame = window_frame(window_grant(app, p, &target)?);
                call(app, p, "visionFrame", frame)?;
                if rev > 1 {
                    assert_ne!(first.c, review.c);
                    apply(&app.db, &first, &pass, &app.build)?;
                    assert_eq!(jobs(&app.db)?[0].stage, "review");
                }
                apply(&app.db, &review, &pass, &app.build)?;
                let test = jobs(&app.db)?.remove(0);
                apply(
                    &app.db,
                    &test,
                    &json!({"base":"base","head":"head","before":true,"after":true}),
                    &app.build,
                )?;
                f1_confirm(app, p, "reopen", json!({"id":t,"rev":rev}))?;
                let run = call(app, p, "run", json!({"id":t}));
                if rev == 3 {
                    assert!(run.unwrap_err().to_string().contains("停止返工"));
                } else {
                    run?;
                    apply(&app.db, &jobs(&app.db)?[0], &pass, &app.build)?;
                }
            }
            assert_eq!(
                count(&app.db, "select count(*) from review where verdict='pass'"),
                3
            );
            assert_eq!(count(&app.db, "select count(*) from delivery"), 0);
            call(app, p, "edit", json!({"id":t,"rev":4,"title":"只改名"}))?;
            call(app, p, "ready", json!({"id":t,"rev":5}))?;
            assert!(call(app, p, "run", json!({"id":t})).is_err());
            call(
                app,
                p,
                "edit",
                json!({"id":t,"rev":5,"title":"补验","acceptance":"检查完整连线"}),
            )?;
            call(app, p, "ready", json!({"id":t,"rev":6}))?;
            call(app, p, "pause", json!({"rev":1,"enabled":true}))?;
            assert!(call(app, p, "run", json!({"id":t})).is_err());
            apply(&app.db, &first, &pass, &app.build)?;
            assert!(jobs(&app.db)?.is_empty());
            f1_confirm(app, p, "pause", json!({"rev":2,"enabled":false}))?;
            call(app, p, "run", json!({"id":t}))?;
            assert_eq!(jobs(&app.db)?[0].stage, "prepare");
            Ok(())
        })
    }

    #[test]
    fn f1_failed_test_never_merges() -> Result<()> {
        dependency_scenario(|app, p| {
            let t = f1_candidate(app, p)?;
            let child = ready(app, p, json!([t]))?;
            for v in [
                json!({"base":"base","head":"head","files":1,"verdict":"pass"}),
                json!({"base":"base","head":"head","before":true,"after":true}),
            ] {
                apply(&app.db, &jobs(&app.db)?[0], &v, &app.build)?;
            }
            assert_eq!(
                count(&app.db, "select count(*) from test where result='fail'"),
                1
            );
            assert_eq!(
                count(&app.db, "select count(*) from intent where action='merge'"),
                0
            );
            assert!(call(app, p, "run", json!({"id":child})).is_err());
            Ok(())
        })
    }

    fn f1_confirm(app: &mut App, p: &str, cmd: &str, body: V) -> Result<V> {
        let mut v = json!({"project":p,"cmd":cmd,"body":body,"request":id(),"preview":app.owner});
        let ticket = app.call(&v)?["ticket"].clone();
        v.as_object_mut().unwrap().remove("preview");
        v["ticket"] = ticket;
        app.call(&v)
    }

    #[test]
    fn f1_owner_reject_rework_and_fresh_approval() -> Result<()> {
        dependency_scenario(|app, p| {
            let t = f1_candidate(app, p)?;
            let child = ready(app, p, json!([t]))?;
            let review = json!({"base":"base","head":"head","files":1,"verdict":"owner"});
            let passed = json!({"base":"base","head":"head","before":true,"after":false});
            let old = jobs(&app.db)?.remove(0);
            let b = json!({"id":t,"attempt":old.a,"candidate":old.c});
            apply(&app.db, &old, &review, &app.build)?;
            f1_confirm(app, p, "permit", b.clone())?;
            {
                let tx = app.db.transaction()?;
                tx.execute("update intent set outcome='failed' where action='test'", [])?;
                assert!(!permits_effect(&tx, &jobs(&tx)?[0], "test")?);
                tx.rollback()?;
            }
            apply(&app.db, &jobs(&app.db)?[0], &passed, &app.build)?;
            assert_eq!(jobs(&app.db)?[0].stage, "approve");
            assert_eq!(evidence(&app.db, p, &old.t)?[0]["review"], "owner");
            call(app, p, "reject", b.clone())?;
            assert_eq!(
                count(
                    &app.db,
                    "select count(*) from decision where revoked_at is null"
                ),
                0
            );
            f1_confirm(app, p, "reopen", json!({"id":t,"rev":1}))?;
            assert_eq!(evidence(&app.db, p, &old.t)?[0]["rework"], "pending");
            call(app, p, "run", json!({"id":t}))?;
            assert!(evidence(&app.db, p, &old.t)?[1]["received"].is_string());
            apply(&app.db, &jobs(&app.db)?[0], &review, &app.build)?;
            let new = jobs(&app.db)?.remove(0);
            assert_ne!(old.c, new.c);
            apply(&app.db, &new, &review, &app.build)?;
            assert!(f1_confirm(app, p, "permit", b).is_err());
            let fresh = json!({"id":t,"attempt":new.a,"candidate":new.c});
            f1_confirm(app, p, "permit", fresh.clone())?;
            apply(&app.db, &jobs(&app.db)?[0], &passed, &app.build)?;
            f1_confirm(app, p, "mergeOnly", fresh.clone())?;
            let merge = jobs(&app.db)?.remove(0);
            apply(&app.db, &merge, &passed, &app.build)?;
            assert!(call(app, p, "run", json!({"id":child})).is_err());
            f1_confirm(app, p, "accept", fresh)?;
            apply(&app.db, &jobs(&app.db)?[0], &passed, &app.build)?;
            apply(&app.db, &merge, &passed, &app.build)?;
            assert_eq!(count(&app.db, "select count(*) from delivery"), 1);
            call(app, p, "run", json!({"id":child}))?;
            Ok(())
        })
    }
    #[test]
    fn f1_merge_interruption_before_and_after_dispatch() -> Result<()> {
        for dispatched in [false, true] {
            dependency_scenario(|app, p| {
                f1_candidate(app, p)?;
                for _ in 0..2 {
                    apply(
                        &app.db,
                        &jobs(&app.db)?[0],
                        &json!({"base":"base","head":"head","files":1,"verdict":"pass","before":true,"after":false}),
                        &app.build,
                    )?;
                }
                if dispatched {
                    dispatch(app)?;
                }
                app.recover_jobs()?;
                app.recover_jobs()?;
                if dispatched {
                    let task: String = app
                        .db
                        .query_row("select task from operation", [], |r| r.get(0))?;
                    let audit = call(app, p, "evidence", json!({"id":task}))?;
                    assert_eq!(audit[0]["proofMatched"], false);
                    assert_eq!(audit[0]["mainline"], "无法核对");
                }
                assert_eq!(count(&app.db, "select count(*) from delivery"), 0);
                assert_eq!(
                    app.db
                        .query_row("select stage from operation", [], |r| r.get::<_, String>(0))?,
                    if dispatched { "isolated" } else { "failed" }
                );
                Ok(())
            })?;
        }
        Ok(())
    }
    #[test]
    fn f1_baseline_and_environment_blocked() -> Result<()> {
        for (r, expected) in [
            (
                json!({"base":"base","head":"head","before":false,"after":false}),
                "failed",
            ),
            (json!({"error":"环境不可用"}), "unknown"),
            (
                json!({"base":"base","head":"changed","before":true,"after":false}),
                "unknown",
            ),
        ] {
            dependency_scenario(|app, p| {
                f1_candidate(app, p)?;
                apply(
                    &app.db,
                    &jobs(&app.db)?[0],
                    &json!({"base":"base","head":"head","files":1,"verdict":"pass"}),
                    &app.build,
                )?;
                apply(&app.db, &jobs(&app.db)?[0], &r, &app.build)?;
                assert_eq!(
                    app.db
                        .query_row("select result from baseline", [], |r| r.get::<_, String>(0))?,
                    expected
                );
                assert_eq!(
                    count(&app.db, "select count(*) from test where result='blocked'"),
                    1
                );
                assert!(jobs(&app.db)?.is_empty());
                Ok(())
            })?;
        }
        Ok(())
    }

    #[test]
    fn grouping_is_independent_and_acyclic() -> Result<()> {
        dependency_scenario(|app, p| {
            let a = call(app, p, "create", json!({"title":"父"}))?["id"].clone();
            let b = call(
                app,
                p,
                "create",
                json!({"title":"子","parent":a,"exercise":true}),
            )?["id"]
                .clone();
            assert!(
                call(
                    app,
                    p,
                    "edit",
                    json!({"title":"父","id":a,"rev":1,"parent":b})
                )
                .is_err()
            );
            call(
                app,
                p,
                "edit",
                json!({"title":"父","id":a,"rev":1,"deps":[b]}),
            )?;
            assert!(
                call(
                    app,
                    p,
                    "edit",
                    json!({"title":"子","id":b,"rev":1,"deps":[a]})
                )
                .is_err()
            );
            assert!(call(app, p, "create", json!({"title":"缺失","deps":[id()]})).is_err());
            let snapshot = call(app, p, "read", json!({}))?;
            let child = snapshot["tasks"]
                .as_array()
                .unwrap()
                .iter()
                .find(|t| t["id"] == b)
                .unwrap();
            assert_eq!(child["parent"], a);
            assert_eq!(child["deps"], json!([]));
            assert!(
                call(
                    app,
                    p,
                    "create",
                    json!({"title":"缺失父任务","parent":id()})
                )
                .is_err()
            );
            call(app, p, "ready", json!({"id":b,"rev":1}))?;
            call(app, p, "run", json!({"id":b}))?;
            Ok(())
        })
    }

    fn ready(app: &mut App, p: &str, deps: V) -> Result<V> {
        let t = call(
            app,
            p,
            "create",
            json!({"title":"隔离演练","exercise":true,"deps":deps}),
        )?["id"]
            .clone();
        call(app, p, "ready", json!({"id":t,"rev":1}))?;
        Ok(t)
    }
    #[test]
    fn p3_delivery_and_recurrence() -> Result<()> {
        dependency_scenario(|app, p| {
            call(app, p, "bot", json!({"enabled":true}))?;
            let domain = call(app, p, "domain", json!({"name":"界面","purpose":"布局"}))?;
            for (name, bot) in [
                ("样例", json!("general")),
                ("交叉核对", domain["id"].clone()),
            ] {
                call(app, p, "goal", json!({"text":name,"layout":true,"bot":bot}))?;
            }
            for _ in 0..2 {
                let tx = app.db.transaction()?;
                research::observe(&tx, now())?;
                tx.commit()?;
            }
            let view = call(app, p, "read", json!({}))?;
            let key = &view["proposals"][0]["id"];
            let t = call(app, p, "adopt", json!({"id":key,"exercise":true}))?["id"].clone();
            call(app, p, "ready", json!({"id":t,"rev":1}))?;
            let delivery = simulate(app, p, &t)?;
            // 借合成交付凭证单独核对普通文本回写，不运行 Git。
            app.db
                .execute_batch("savepoint ordinary_report;delete from verification")?;
            report_delivery(
                &app.db,
                p,
                t.as_str().unwrap(),
                &delivery,
                &app.build,
                false,
            )?;
            assert_eq!(
                count(
                    &app.db,
                    "select count(*) from verification where result='pending'"
                ),
                2
            );
            app.db
                .execute_batch("rollback to ordinary_report; release ordinary_report")?;
            let target =
                json!({"id":t,"rev":1,"attempt":null,"candidate":null,"delivery":delivery});
            let frame = window_frame(window_grant(app, p, &target)?);
            call(app, p, "visionFrame", frame)?;
            let before = evidence(&app.db, p, t.as_str().unwrap())?;
            assert!(before[0]["vision"].as_str().unwrap().contains("上线遮挡"));
            assert_eq!(
                count(
                    &app.db,
                    "select count(*) from activity where kind='vision' and subject in (select proposal_id from proposal)"
                ),
                2
            );
            assert_eq!(before.as_array().unwrap().len(), 1);
            assert_eq!(before[0]["verification"], "布局样例已复验");
            assert_eq!(before[0]["effect"], "生效版本效果待验证");
            assert_eq!(count(&app.db, "select count(*) from verification"), 2);
            let view = call(app, p, "read", json!({}))?;
            assert_eq!(view["tasks"][0]["discoveries"].as_array().unwrap().len(), 2);
            assert_eq!(view["tasks"][0]["delivery"], delivery);
            for source in view["tasks"][0]["discoveries"].as_array().unwrap() {
                assert_eq!(source["vision"], before[0]["vision"]);
            }
            for source in [key, &t] {
                assert!(
                    view["feed"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .any(|e| e["target"] == *source && e["type"] == "verified")
                );
            }
            assert!(
                call(
                    app,
                    p,
                    "recurrence",
                    json!({"id":t,"proposal":key,"delivery":"旧交付","version":"v2"})
                )
                .is_err()
            );
            for version in ["v2", "v2", "v3"] {
                call(
                    app,
                    p,
                    "recurrence",
                    json!({"id":t,"proposal":key,"delivery":delivery,"version":version}),
                )?;
            }
            assert_eq!(
                count(
                    &app.db,
                    "select count(*) from finding where status='recurrent'"
                ),
                2
            );
            assert_eq!(count(&app.db, "select count(*) from attempt"), 1);
            assert_eq!(
                count(
                    &app.db,
                    "select count(*) from task where status='delivered'"
                ),
                1
            );
            let refreshed = call(app, p, "read", json!({}))?;
            for source in refreshed["tasks"][0]["discoveries"].as_array().unwrap() {
                assert_eq!(source["recurrences"].as_array().unwrap().len(), 2);
                assert_eq!(
                    refreshed["feed"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .filter(|e| e["type"] == "recurrence" && e["target"] == source["id"])
                        .count(),
                    2
                );
            }
            assert_eq!(evidence(&app.db, p, t.as_str().unwrap())?, before);
            Ok(())
        })
    }
    // 只提交模拟阶段回执，不启动写者或 Git。
    fn simulate(app: &mut App, p: &str, t: &V) -> Result<String> {
        call(app, p, "run", json!({"id":t}))?;
        let attempt = jobs(&app.db)?.remove(0).a;
        for stage in ["prepare", "review", "test", "merge", "cleanup"] {
            let j = jobs(&app.db)?.remove(0);
            assert_eq!(j.stage, stage);
            apply(
                &app.db,
                &j,
                &json!({"base":"base","head":"0123456789abcdef","files":1,"verdict":"pass","before":true,"after":false}),
                &app.build,
            )?;
        }
        Ok(attempt)
    }

    #[test]
    fn n3_late_dependency_survives_restart() -> Result<()> {
        let dir = Temp(test_dir().join(format!("e0-n3-{}", id())));
        fs::create_dir(&dir.0)?;
        let mut app = App::open(dir.0.clone())?;
        let project = call(&mut app, "global", "project", json!({"name":"隔离追溯"}))?;
        let p = project["id"].as_str().unwrap();
        let a = ready(&mut app, p, json!([]))?;
        let proof = simulate(&mut app, p, &a)?;
        let b = ready(&mut app, p, json!([a]))?;
        drop(app);
        let mut app = App::open(dir.0.clone())?;
        let verified = |db: &Db| {
            db.query_row(
            "select count(*) from dependency where project_id=? and task_id=? and prerequisite_id=?
             and status='verified' and evidence_id=? and checked_rev=1",
            params![p,b.as_str(),a.as_str(),proof],|row|row.get::<_,i64>(0))
        };
        assert_eq!(verified(&app.db)?, 1);
        f1_confirm(&mut app, p, "reopen", json!({"id":a,"rev":1}))?;
        drop(app);
        let mut app = App::open(dir.0.clone())?;
        assert_eq!(verified(&app.db)?, 0);
        assert_eq!(
            evidence(&app.db, p, a.as_str().unwrap())?[0]["delivery"],
            proof
        );
        assert!(call(&mut app, p, "run", json!({"id":b})).is_err());
        Ok(())
    }

    #[test]
    fn n3_reopen_preserves_independent_proof() -> Result<()> {
        dependency_scenario(|app, p| {
            let a = ready(app, p, json!([]))?;
            let b = ready(app, p, json!([]))?;
            let c = ready(app, p, json!([a, b]))?;
            let d = ready(app, p, json!([c]))?;
            let old = simulate(app, p, &a)?;
            let other = simulate(app, p, &b)?;
            simulate(app, p, &c)?;
            let before = call(app, p, "read", json!({}))?;
            f1_confirm(app, p, "reopen", json!({"id":a,"rev":1}))?;
            let proof = |db: &Db, id: &V| {
                db.query_row("select evidence_id,checked_rev from dependency where project_id=? and task_id=? and prerequisite_id=?",params![p,c.as_str(),id.as_str()],|r|Ok((r.get::<_,Option<String>>(0)?,r.get::<_,Option<i64>>(1)?)))
            };
            assert_eq!(proof(&app.db, &b)?, (Some(other), Some(1)));
            assert_eq!(proof(&app.db, &a)?, (None, None));
            assert_eq!(
                count(
                    &app.db,
                    "select count(*) from dependency where status='verified'"
                ),
                1
            );
            let after = call(app, p, "read", json!({}))?;
            let task = |view: &V, id: &V| {
                view["tasks"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|t| t["id"] == *id)
                    .unwrap()
                    .clone()
            };
            assert_eq!(task(&before, &a)["delivery"], old);
            assert!(task(&after, &a)["delivery"].is_null());
            assert_eq!(task(&after, &c)["status"], "blocked");
            assert!(task(&after, &c)["delivery"].is_null());
            let new = simulate(app, p, &a)?;
            assert_ne!(old, new);
            assert_eq!(proof(&app.db, &a)?, (Some(new), Some(2)));
            assert!(call(app, p, "run", json!({"id":d})).is_err());
            Ok(())
        })
    }

    #[test]
    fn delivered_status_alone_never_releases_successor() -> Result<()> {
        dependency_scenario(|app, p| {
            let a = ready(app, p, json!([]))?;
            let proof = simulate(app, p, &a)?;
            let b = ready(app, p, json!([a]))?;
            simulate(app, p, &b)?;
            let c = ready(app, p, json!([b]))?;
            let d = ready(app, p, json!([a]))?;
            app.db.execute(
                "update baseline set result='failed' where check_id=?",
                [&proof],
            )?;
            for t in [&c, &d] {
                assert!(call(app, p, "run", json!({"id":t})).is_err());
            }
            let unrelated = ready(app, p, json!([]))?;
            simulate(app, p, &unrelated)?;
            assert_eq!(
                evidence(&app.db, p, a.as_str().unwrap())?[0]["delivery"],
                proof
            );
            app.db.execute(
                "update baseline set result='reproduced' where check_id=?",
                [&proof],
            )?;
            call(app, p, "run", json!({"id":c}))?;
            let job = jobs(&app.db)?.remove(0);
            assert_eq!(prerequisites(&app.db, &job)?.len(), 2);
            app.db.execute(
                "update baseline set ref='changed' where check_id=?",
                [&proof],
            )?;
            assert!(!permits_effect(&app.db, &job, "prepare")?);
            Ok(())
        })
    }

    #[test]
    fn baseline_change_before_merge_fences_candidate() -> Result<()> {
        dependency_scenario(|app, p| {
            let task = ready(app, p, json!([]))?;
            call(app, p, "run", json!({"id":task}))?;
            for _ in 0..3 {
                apply(
                    &app.db,
                    &jobs(&app.db)?[0],
                    &json!({"base":"base","head":"head","files":1,"verdict":"pass","before":true,"after":false}),
                    &app.build,
                )?;
            }
            let j = jobs(&app.db)?.remove(0);
            assert_eq!(j.stage, "merge");
            assert!(permits_effect(&app.db, &j, "merge")?);
            app.db.execute("update baseline set ref='changed'", [])?;
            assert!(!permits_effect(&app.db, &j, "merge")?);
            // 模拟已到达的旧合入回执，禁止补登记。
            apply(&app.db, &j, &json!({"head":"head"}), &app.build)?;
            assert_eq!(count(&app.db, "select count(*) from delivery"), 0);
            assert_eq!(
                count(
                    &app.db,
                    "select count(*) from operation where stage='isolated'"
                ),
                1
            );
            Ok(())
        })
    }

    #[test]
    fn dependency_budget_never_truncates_to_success() -> Result<()> {
        dependency_scenario(|app, p| {
            let mut deps = json!([]);
            for _ in 0..33 {
                let task = ready(app, p, deps)?;
                simulate(app, p, &task)?;
                deps = json!([task]);
            }
            let next = ready(app, p, deps)?;
            assert!(call(app, p, "run", json!({"id":next})).is_err());
            assert!(jobs(&app.db)?.is_empty());
            Ok(())
        })
    }

    #[test]
    fn g1_reserve_before_dispatch() -> Result<()> {
        dependency_scenario(|app, p| {
            let t = ready(app, p, json!([]))?;
            let tx = app.db.transaction()?;
            assert!(claim(&tx, Some((p, t.as_str().unwrap())), 256 * 1024 * 1024).is_err());
            assert_eq!(count(&tx, "select count(*) from reservation"), 0);
            claim(&tx, Some((p, t.as_str().unwrap())), FLOOR + COST)?;
            let j = jobs(&tx)?.remove(0);
            tx.commit()?;
            j.check(&app.db)?;
            app.db.execute("delete from reservation", [])?;
            assert!(j.check(&app.db).is_err());
            Ok(())
        })
    }

    fn g1_to_cleanup(app: &App, a: &str) -> Result<Job> {
        for stage in ["prepare", "review", "test", "merge"] {
            let j = jobs(&app.db)?.into_iter().find(|j| j.a == a).unwrap();
            assert_eq!(j.stage, stage);
            apply(
                &app.db,
                &j,
                &json!({"base":"base","head":"0123456789abcdef","files":1,"verdict":"pass","before":true,"after":false}),
                &app.build,
            )?;
        }
        Ok(jobs(&app.db)?.into_iter().find(|j| j.a == a).unwrap())
    }

    #[test]
    fn g1_batches_and_return() -> Result<()> {
        dependency_scenario(|app, p| {
            for _ in 0..3 {
                for _ in 0..2 {
                    let t = ready(app, p, json!([]))?;
                    call(app, p, "run", json!({"id":t}))?;
                }
                let t = ready(app, p, json!([]))?;
                assert!(call(app, p, "run", json!({"id":t})).is_err());
                assert_eq!(reserved(&app.db, p)?, (PROJECT, PROJECT));
                for job in jobs(&app.db)? {
                    let j = g1_to_cleanup(app, &job.a)?;
                    assert_eq!(j.stage, "cleanup");
                    stop(&app.db, &j, "用户持有")?;
                    assert!(reserved(&app.db, p)?.1 >= COST);
                    f1_confirm(app, p, "retryCleanup", json!({"id":j.t,"attempt":j.a}))?;
                    apply(
                        &app.db,
                        &j,
                        &json!({"head":j.head,"delta":-100}),
                        &app.build,
                    )?;
                }
                assert_eq!(reserved(&app.db, p)?, (0, 0));
            }
            assert_eq!(count(&app.db, "select count(*) from delivery"), 6);
            Ok(())
        })
    }
    #[test]
    fn g1_full_retries_receipt_only() -> Result<()> {
        let (_root, mut app, job) = fixture()?;
        g1_to_cleanup(&app, &job.a)?;
        let j = dispatch(&app)?;
        app.unsettled = Some((j.clone(), Ok(json!({"head":j.head,"delta":100}))));
        app.db.execute_batch("create table pressure(data blob);
            create temp trigger fill before update on main.workspace begin insert into pressure values(zeroblob(1048576)); end;
            pragma max_page_count=1;")?;
        let error = app.settle().unwrap_err();
        assert_eq!(
            error
                .downcast_ref::<rusqlite::Error>()
                .and_then(|e| e.sqlite_error_code()),
            Some(rusqlite::ErrorCode::DiskFull)
        );
        assert!(app.unsettled.is_some());
        let snapshot = call(&mut app, &j.p, "read", json!({}))?;
        let idle = call(&mut app, &j.p, "read", json!({"after":snapshot["cursor"]}))?;
        assert_eq!(idle["unchanged"], true);
        assert!(idle["capacity"].as_str().unwrap().contains("回执待落库"));
        assert_eq!(reserved(&app.db, &j.p)?.1, COST);
        assert_eq!(jobs(&app.db)?[0].stage, "cleanup");
        assert_eq!(
            count(
                &app.db,
                "select count(*) from process where state='running'"
            ),
            1
        );
        app.db
            .execute_batch("pragma max_page_count=100000; drop trigger fill;")?;
        app.settle()?;
        app.settle()?;
        let resumed = call(&mut app, &j.p, "read", json!({"after":idle["cursor"]}))?;
        assert!(!resumed["capacity"].as_str().unwrap().contains("回执待落库"));
        assert_eq!(count(&app.db, "select count(*) from delivery"), 1);
        assert_eq!(
            count(&app.db, "select count(*) from operation where stage='done'"),
            1
        );
        assert_eq!(reserved(&app.db, &j.p)?.1, 0);
        Ok(())
    }

    #[test]
    fn i2_latency() -> Result<()> {
        use std::time::Instant;
        fn delayed(_: PathBuf, _: Job) -> Output {
            thread::sleep(Duration::from_secs(20));
            Err(Failure::Prerequisite("模拟慢核验结束".into()))
        }
        let mut baseline = [[0.; 2]; 4];
        for loaded in [false, true] {
            dependency_scenario(|app, p| {
                for i in 0..98 {
                    call(app, p, "create", json!({"title":format!("样例 {i}")}))?;
                }
                let t = ready(app, p, json!([]))?;
                ready(app, p, json!([]))?;
                call(app, p, "run", json!({"id":t}))?;
                if loaded {
                    app.tick_with(delayed)?;
                    assert_eq!(app.workers.len(), 1);
                }
                let mut samples = [const { Vec::new() }; 4];
                let (updates, stream) = mpsc::sync_channel(1);
                let mut sent = count(&app.db, "select max(rowid) from activity");
                let mut grant = 0;
                for round in 0..25 {
                    let start = Instant::now();
                    let view = call(app, p, "read", json!({}))?;
                    assert_eq!(view["tasks"].as_array().unwrap().len(), 100);
                    samples[0].push(start.elapsed().as_secs_f64() * 1000.);
                    let (tx, rx) = mpsc::channel();
                    let output = "输出".repeat(500);
                    let batch = app.db.transaction()?;
                    for n in 0..if loaded { 80 } else { 1 } {
                        board::emit(
                            &batch,
                            p,
                            if n % 4 == 0 { "tool" } else { "delta" },
                            "同一工具",
                            &output,
                        )?;
                    }
                    thread::scope(|scope| {
                        for n in 0..5 {
                            let tx = tx.clone();
                            scope.spawn(move || {
                                let v=if n==0 {
                                    json!({"cmd":"pilot","project":p,"request":id(),"body":{"enabled":false,"rev":1}})
                                }else{
                                    json!({"cmd":"note","project":p,"request":id(),"body":{"text":format!("讨论 {round}-{n}")}})
                                };
                                tx.send((Instant::now(),v)).unwrap()
                            });
                        }
                    });
                    batch.commit()?;
                    let full = board::FULL_READS.get();
                    let git = workspace::GIT_CALLS.get();
                    let push = Instant::now();
                    assert!(board::notify(&app.db, &updates, &mut sent, &mut grant)?);
                    assert!(stream.try_recv()?.contains(p));
                    let page = call(app, p, "read", json!({"after":view["cursor"]}))?;
                    samples[3].push(push.elapsed().as_secs_f64() * 1000.);
                    assert_eq!(board::FULL_READS.get(), full);
                    assert_eq!(workspace::GIT_CALLS.get(), git);
                    assert_eq!(page["partial"], true);
                    assert_eq!(
                        page["feed"].as_array().unwrap().len(),
                        if loaded { 80 } else { 1 }
                    );
                    let mut pending = std::collections::VecDeque::new();
                    for index in 0..5 {
                        let (at, v) = next_request(&rx, &mut pending, Duration::ZERO).unwrap();
                        assert_eq!(v["cmd"] == "pilot", index == 0);
                        app.call(&v)?;
                        let elapsed = at.elapsed();
                        if index == 0 {
                            assert!(!control(&app.db, p)?.1);
                            assert!(elapsed < Duration::from_secs(1));
                        }
                        samples[if index == 0 { 1 } else { 2 }].push(elapsed.as_secs_f64() * 1000.);
                    }
                    if loaded {
                        assert!(!app.workers[0].1.is_finished());
                        app.tick_with(delayed)?;
                    }
                    assert_eq!(count(&app.db, "select count(*) from attempt"), 1);
                }
                if loaded {
                    while !app.workers[0].1.is_finished() {
                        thread::sleep(Duration::from_millis(10))
                    }
                    app.tick_with(delayed)?;
                    assert!(app.workers.is_empty());
                    assert_eq!(count(&app.db, "select count(*) from attempt"), 1);
                }
                for (i, values) in samples.iter_mut().enumerate() {
                    values.sort_by(f64::total_cmp);
                    for (j, q) in [50, 95].into_iter().enumerate() {
                        let ms = values[(values.len() * q).div_ceil(100) - 1];
                        if !loaded {
                            baseline[i][j] = ms;
                        }
                        println!(
                            "{} {} P{q} {ms:.2} 毫秒，差值 {:+.2}",
                            if loaded { "负载" } else { "基线" },
                            ["首屏数据", "停派", "提交", "推送补读"][i],
                            ms - baseline[i][j]
                        );
                    }
                }
                Ok(())
            })?;
        }
        Ok(())
    }

    #[test]
    fn g1_parallel_pause_and_global_limit() -> Result<()> {
        dependency_scenario(|app, p| {
            let other = call(app, "global", "project", json!({"name":"乙"}))?;
            let q = other["id"].as_str().unwrap();
            for project in [p, q] {
                for _ in 0..2 {
                    let t = ready(app, project, json!([]))?;
                    call(app, project, "run", json!({"id":t}))?;
                }
            }
            let third = call(app, "global", "project", json!({"name":"丙"}))?;
            let r = third["id"].as_str().unwrap();
            let t = ready(app, r, json!([]))?;
            assert!(call(app, r, "run", json!({"id":t})).is_err());
            assert_eq!(reserved(&app.db, r)?, (GLOBAL, 0));
            fn receipt(_: PathBuf, j: Job) -> Output {
                Ok(
                    json!({"base":"base","head":if j.head.is_empty(){"0123456789abcdef"}else{&j.head},"files":1,"verdict":"pass","before":true,"after":false}),
                )
            }
            call(app, p, "pause", json!({"rev":1,"enabled":true}))?;
            for batch in 1..=2 {
                for _ in 0..6 {
                    app.tick_with(receipt)?;
                    assert!(app.workers.len() <= LANES);
                    for (_, h) in &app.workers {
                        while !h.is_finished() {
                            thread::yield_now()
                        }
                    }
                }
                assert_eq!(count(&app.db, "select count(*) from delivery"), 2 * batch);
                if batch == 1 {
                    assert_eq!(count(&app.db, "select count(*) from process"), 10);
                    assert_eq!(reserved(&app.db, p)?, (PROJECT, PROJECT));
                    f1_confirm(app, p, "pause", json!({"rev":2,"enabled":false}))?;
                }
            }
            assert_eq!(reserved(&app.db, p)?, (0, 0));
            Ok(())
        })
    }

    #[test]
    fn g1_restart_before_cleanup_requires_return() -> Result<()> {
        let (root, app, job) = fixture()?;
        let j = g1_to_cleanup(&app, &job.a)?;
        drop(app);
        let mut app = App::open(root.0.clone())?;
        assert_eq!(reserved(&app.db, &j.p)?.1, COST);
        assert!(jobs(&app.db)?.is_empty());
        let body = json!({"id":j.t,"attempt":j.a});
        f1_confirm(&mut app, &j.p, "retryCleanup", body.clone())?;
        assert!(f1_confirm(&mut app, &j.p, "retryCleanup", body).is_err());
        let current = jobs(&app.db)?.remove(0);
        apply(&app.db, &current, &json!({"head":current.head}), &app.build)?;
        assert_eq!(reserved(&app.db, &j.p)?.1, 0);
        assert_eq!(count(&app.db, "select count(*) from delivery"), 1);
        Ok(())
    }
}

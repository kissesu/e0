use super::*;
use board::{control, state};
pub mod check;
pub mod execution;
pub mod review;
#[derive(Debug, Clone)]
pub struct Job {
    cancelled: std::sync::Arc<std::sync::atomic::AtomicBool>,
    pub repository: V,
    pub a: String,
    pub writer: String,
    pub creation: String,
    boot: i64,
    identity: String,
    group: String,
    pub(super) p: String,
    t: String,
    pub stage: String,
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
            if self.stage == "prepare" {
                return Err(workspace::managed::Stopped("准备已停止，未开始检出".into()).into());
            }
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
    let mut s=db.prepare("select o.attempt_id,o.project,o.task,o.stage,coalesce(o.candidate,''),coalesce(c.base_ref,(select base_ref from workspace where workspace_id=o.attempt_id and o.stage='executing'),''),coalesce(c.head_ref,''),coalesce((select creation_id from workspace where workspace_id=o.attempt_id),''),(select max(epoch) from instance),
        json_object('path',i.target,'key',p.repo_key,'base',i.expected_state)
        from operation o join project p on p.project_id=o.project
        join lease l on l.attempt_id=o.attempt_id and l.holder='repository'
        left join intent i on i.intent_id='repo-'||o.project and i.action='bindRepository' and i.outcome='done'
        left join candidate c on c.candidate_id=o.candidate where (?1 is null and o.stage not in ('done','failed','held','isolated'))
        or (o.attempt_id=?1 and o.stage='isolated') order by o.rowid")?;
    let jobs = s
        .query_map([isolated], |r| {
            Ok(Job {
                repository: serde_json::from_str(&r.get::<_, String>(9)?).unwrap_or_default(),
                cancelled: Default::default(),
                a: r.get(0)?,
                p: r.get(1)?,
                t: r.get(2)?,
                stage: r.get(3)?,
                c: r.get(4)?,
                base: r.get(5)?,
                head: r.get(6)?,
                creation: r.get(7)?,
                boot: r.get(8)?,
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
// 停下的原因随尝试保存，供页面分流。已有文本检查的尝试保留证据，按技术失败显示。
fn mark(db: &Db, j: &Job, cause: &str) -> Result<()> {
    db.execute(
        "update operation set result=json_object('cause',?1) where attempt_id=?2
         and not exists(select 1 from test where candidate_id=operation.candidate)",
        params![cause, j.a],
    )?;
    Ok(())
}
fn cause(j: &Job, why: &str) -> &'static str {
    if j.ensure_active().is_err() {
        cause::OWNER
    } else {
        cause::of(why)
    }
}
// 归属不明时保留预留和目录，禁止重开、重派或回收。
fn isolate(db: &Db, j: &Job, why: &str) -> Result<()> {
    // 尚未领取时直接封存交接。已领取的回合由写者或重启恢复登记结果。
    if j.stage=="executing" && let Some(m)=db.query_row("select turn_id from session join turn using(session_id) join intent on target=turn_id where attempt_id=? and action='handoff' and outcome='pending' and turn.state='sending'",[&j.a],|r|r.get::<_,String>(0)).optional()?{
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
    db.execute("update intent set outcome='unknown' where outcome='pending' and (intent_id=?1 or intent_id='setup-'||?1)",[&j.a])?;
    db.execute("update task set status='blocked' where project_id=? and task_id=? and status in ('running','merging')",params![j.p,j.t])?;
    // 归属不明必须核对，本人停止引起的也不例外。
    mark(db, j, cause::of(why))?;
    next(
        db,
        j,
        "isolated",
        &format!("已隔离，保留现场。请人工核对进程、工作区和主线 · {why}"),
    )
}

// 写者由本机服务中的线程领取，每次派发单独登记，不能凭 PID 接管。
fn idle(db: &Db, j: &Job) -> Result<bool> {
    Ok(db.query_row(
        "select not exists(select 1 from process where attempt_id=?1 and state<>'exited')
        and not exists(select 1 from intent where outcome='unknown' and (intent_id=?1 or intent_id='setup-'||?1))",
        [&j.a],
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
        Err(Failure::Stopped(e)) if j.stage == "prepare" => stop(db, j, &e),
        Err(Failure::Stopped(e)) => resumable(db, j, &e),
        Err(Failure::Known(e)) if matches!(j.stage.as_str(), "merge" | "prepare") => {
            isolate(db, j, &e)
        }
        Err(Failure::Known(e)) => stop(db, j, &e),
    }
}
// 执行中断但没有遗留进程。工作树和候选基线不变，可在原卡继续执行。
fn resumable(db: &Db, j: &Job, why: &str) -> Result<()> {
    if j.stage != "executing" {
        return isolate(db, j, why);
    }
    // 停在领取之前的交接没有发出，一并收回。
    session::withdraw(db, &j.a, why)?;
    mark(db, j, cause(j, why))?;
    next(
        db,
        j,
        "workspace",
        &format!("执行已停止，工作树已保留，可继续执行 · {why}"),
    )
}
fn stop(db: &Db, j: &Job, why: &str) -> Result<()> {
    if j.stage == "executing" && idle(db, j)? {
        return resumable(db, j, why);
    }
    if matches!(j.stage.as_str(), "workspace" | "executing" | "candidate") || !idle(db, j)? {
        return isolate(db, j, why);
    }
    if j.stage == "checking" {
        db.execute("update [grant] set revoked_at=? where target=(select binding_id from review where review_id=?) and revoked_at is null",params![now(),j.a])?;
        db.execute(
            "update review set verdict='incomplete' where review_id=? and verdict='running'",
            [&j.a],
        )?;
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
const RESTORED: &str =
    "数据已从备份恢复，备份不含工作树。原工作树留在原数据目录，请重开修订后重新执行";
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
    mark(db, j, cause(j, why))?;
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
        return Err("后继正合入或回收，请先在原卡处理".into());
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
        "insert into request select ?1,instance_id,?2,'local',?3,?1,null,'system','{}' from root",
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
const AVAILABLE:&str="select t.head_rev from task t join control k using(project_id)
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
// 磁盘不足时新任务不会派发，须由本人清理空间。
pub(super) fn shortage(db: &Db, free: Option<i64>) -> Result<bool> {
    let all = reserved(db, "")?.0;
    Ok(free.is_some_and(|free| free.saturating_sub(all) < FLOOR + COST))
}
// 只由本人对某张卡启动。后续写入都在独占工作树中进行。
fn claim(db: &Db, p: &str, b: &V, free: i64) -> Result<()> {
    let t = field(b, "id", 60)?;
    let (all, local) = reserved(db, p)?;
    if free.saturating_sub(all) < FLOOR + COST {
        return Err("可用磁盘空间不足，请清理后重试".into());
    }
    if all > GLOBAL - COST || local > PROJECT - COST {
        return Err(
            "保留工作树的任务已满（每个项目 2 项，全部项目 4 项）。请先完成或取消其中一项，再重试"
                .into(),
        );
    }
    if repair_exhausted(db, p, t)? {
        return Err(REPAIR_STOP.into());
    }
    let rev: i64 = db
        .query_row(
            &format!("{AVAILABLE} and t.project_id=?1 and t.task_id=?2"),
            params![p, t],
            |r| r.get(0),
        )
        .optional()?
        .ok_or("仅可准备无阻塞依赖的待办，请核对项目暂停、前置交付与基线（最多 32 项）")?;
    execution::brief(db, p, t, rev, &V::Null)?;
    let repo = workspace::repository::binding(db, p)?.ok_or("缺少仓库绑定")?;
    db.execute("update dependency as d set status='verified',evidence_id=v.delivery_id,checked_rev=v.head_rev
        from current_delivery v where d.project_id=? and d.task_id=? and v.project_id=d.project_id and v.task_id=d.prerequisite_id",params![p,t])?;
    policy::require(db)?;
    // 选了开始执行时，模型在建工作树之前核对，就绪后不再等第二次点击。
    let start = if b["execute"] == true {
        let choice = execution::choice(db, p, b)?;
        Some(json!({"start":{"provider":choice.0,"model":choice.1}}).to_string())
    } else {
        None
    };
    let a = id();
    let receipt = system_receipt(db, p, t)?;
    let expires = now() + LEASE;
    db.execute(
        "insert into intent values(?1,?2,'prepare',?3,'ready','pending')",
        params![format!("setup-{a}"), receipt, t],
    )?;
    db.execute(
        "insert into attempt values(?1,?2,?3,?4,?5,1,'unassigned',null,'running','manual')",
        params![a, p, t, rev, control(db, p)?.0],
    )?;
    db.execute(
        "insert into reservation values(?1,?2,?1,'preview',?3,?5,?4)",
        params![a, format!("setup-{a}"), p, expires, COST],
    )?;
    db.execute(
        "insert into lease values(?1,?2,?1,1,'repository',?4,?3,null)",
        params![a, p, expires, hash(repo.to_string())],
    )?;
    db.execute(
        "insert into operation values(?1,?2,?3,null,'prepare',?4,0)",
        params![a, p, t, start],
    )?;
    db.execute("update task set status='running' where task_id=?1", [t])?;
    state(db, p, t, "prepare", "正在核对仓库、基线与独占工作树")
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

fn permits_effect(db: &Db, j: &Job) -> Result<bool> {
    permitted(db, j, false)
}
// 已停止的准备只能登记检出回执，不能用旧的控制代次继续写入或启动模型。
fn permitted(db: &Db, j: &Job, settling_prepare: bool) -> Result<bool> {
    if !policy::intact(db)? || (!settling_prepare && control(db, &j.p)?.1) {
        return Ok(false);
    }
    let b = &j.repository;
    let owned:bool=db.query_row("select (select max(epoch) from instance)=?1
    and (?5='cleanup' or exists(select 1 from reservation where attempt_id=?2 and project_id=?4
        and reservation_id=?2 and intent_id='setup-'||?2 and volume='preview' and bytes=?13))
    and not exists(select 1 from process where attempt_id=?2 and state<>'exited' and process_id<>?3)
    and (?3='' or exists(select 1 from process where process_id=?3 and attempt_id=?2 and project_id=?4 and state='running' and group_id=?11 and os_pid=?6 and start_identity=?7))
    and (?5='prepare' or exists(select 1 from workspace where workspace_id=?2 and attempt_id=?2 and project_id=?4 and path_key=?2 and repo_key=?14 and creation_id=?8 and base_ref=?9 and state='active'))
    and (?5<>'prepare' or exists(select 1 from intent where intent_id='setup-'||?2 and action='prepare' and target=?12 and outcome='pending'))
    and (?5<>'merge' or exists(select 1 from intent where intent_id=?2 and action='merge' and target=?10 and expected_state=?9 and outcome='pending'))",
    params![j.boot,j.a,j.writer,j.p,j.stage,std::process::id(),j.identity,j.creation,j.base,j.c,j.group,j.t,COST,b["key"].as_str()],|r|r.get(0))?;
    if !owned {
        return Ok(false);
    }
    match j.stage.as_str() {
        "cleanup" => return Ok(review::delivery_allowed(db, j)? && cleanup_allowed(db, j)?),
        "merge" => return Ok(review::delivery_allowed(db, j)? && prerequisites(db, j).is_ok()),
        "prepare" | "candidate" | "checking" => {}
        "executing" if execution::authorized(db, j)? => {}
        _ => return Ok(false),
    }
    if prerequisites(db, j).is_err() {
        return Ok(false);
    }
    Ok(db.query_row("select exists(select 1 from operation o join attempt a using(attempt_id)
        join lease l using(attempt_id,project_id,writer_epoch) join task t using(project_id,task_id)
        join project p using(project_id) join intent i on i.intent_id='repo-'||p.project_id
        where o.attempt_id=?1 and o.project=?2 and o.task=?3 and o.stage=?10 and ((?10 in ('prepare','executing') and o.candidate is null) or (?10 in ('candidate','checking') and o.candidate=?11))
        and a.project_id=?2 and a.task_id=?3 and t.head_rev=a.revision and t.status='running'
        and a.state='running' and a.mode='manual' and (a.control_rev=?4 or (?12 and ?10='prepare')) and a.writer_epoch=1
        and l.lease_id=?1 and l.holder='repository' and l.scope=?9 and p.repo_key=?5
        and i.action='bindRepository' and i.target=?6 and i.expected_state=?7 and i.outcome='done'
        and l.revoked_at is null and l.expires_at>?8)",
        params![j.a,j.p,j.t,control(db,&j.p)?.0,field(b,"key",64)?,field(b,"path",1024)?,field(b,"base",64)?,now(),hash(b.to_string()),j.stage,j.c,settling_prepare],|r|r.get(0))?)
}
fn cleanup_allowed(db: &Db, j: &Job) -> Result<bool> {
    Ok(db.query_row("select exists(select 1 from decision d join decision_use u using(decision_id)
            where d.decision_id=(select decision_id from decision where project_id=? and action='cleanup'
                and target_digest=? order by rowid desc limit 1)
            and d.actor_id='local' and d.revoked_at is null and d.expiry>? and d.control_rev=?)",
            params![j.p,hash(json!([j.p,j.a,"cleanup"]).to_string()),now(),control(db,&j.p)?.0],|r|r.get(0))?)
}
impl Job {
    pub fn check(&self, db: &Db) -> Result<()> {
        self.ensure_active()?;
        let tx = db.unchecked_transaction()?;
        if !permits_effect(&tx, self)? {
            self.ensure_active()?;
            return Err("保护策略、候选、授权或租约已失效，保留现场".into());
        }
        tx.commit()?;
        self.ensure_active()
    }
}
fn merge_intent(db: &Db, j: &Job) -> Result<()> {
    let r = system_receipt(db, &j.p, &j.t)?;
    db.execute(
        "insert into intent values(?1,?2,'merge',?3,?4,'pending')",
        params![j.a, r, j.c, j.base],
    )?;
    db.execute(
        "update attempt set state='merging' where attempt_id=?",
        [&j.a],
    )?;
    db.execute("update task set status='merging' where task_id=?", [&j.t])?;
    next(db, j, "merge", "复核与文本检查通过，正在核对主线并快进")
}
pub fn command(db: &Db, p: &str, cmd: &str, b: &V, receipt: &str, free: i64) -> Result<()> {
    let t = field(b, "id", 60)?;
    if cmd == "prepareTask" {
        return claim(db, p, b, free);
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
    if cmd != "cancel" {
        return Err("操作与当前阶段不符".into());
    }
    // 之后登记的停止原因都是本人取消。
    j.pause(p, None);
    match j.stage.as_str() {
        // git worktree add 可能还在运行。保留写者、意图和预留，待原线程退出并核实回执。
        "prepare" if db.query_row(
            "select exists(select 1 from process where attempt_id=? and state='running' and start_identity like 'prepare:%')",
            [&j.a],
            |r| r.get::<_, bool>(0),
        )? => {
            mark(db, &j, cause::OWNER)?;
            state(db, p, t, "prepare", "正在取消准备，等待工作树写入结束")
        }
        // 这两个阶段没有在途写者。租约到期或控制代次变化后不能继续，须能结束并重开。
        "workspace" | "candidate" => {
            if b["candidate"].as_str().unwrap_or("") != j.c {
                return Err("候选已变化，请刷新后重试".into());
            }
            if !idle(db, &j)? {
                return isolate(db, &j, "取消时写者退出未确认");
            }
            retire(
                db,
                &j,
                "已取消，工作树与候选保留。可重开修订，再用新工作树准备",
            )
        }
        "executing" if idle(db, &j)? => stop(db, &j, "本人在派发前停止，未发送"),
        // 写者收到停止信号后结束全部执行进程，再登记停止并交还工作树。
        "executing" => state(db, p, t, "executing", "正在停止，等待执行进程全部退出"),
        "merge" | "cleanup" => Err("正在合入或回收，不能取消".into()),
        _ => stop(db, &j, "已取消本次执行，现场保留"),
    }
}
fn apply(db: &Db, j: &Job, r: &V, build: &str) -> Result<()> {
    let (p, a, c) = (&j.p, &j.a, &j.c);
    if !j.writer.is_empty() || !current(db, j)? {
        return Ok(());
    }
    if matches!(j.stage.as_str(), "cleanup" | "merge") && r["head"] != j.head {
        return isolate(db, j, "主线回执不符");
    }
    let stopped = j.ensure_active().is_err();
    let settling_prepare = stopped && j.stage == "prepare";
    if (stopped && !settling_prepare) || !permitted(db, j, settling_prepare)? {
        if j.stage == "executing" {
            return resumable(db, j, "回合已结束，登记候选前停止或许可失效");
        }
        return isolate(db, j, "回执归属或许可已变化");
    }
    match j.stage.as_str() {
        "executing" => execution::complete(db, j, r),
        "prepare" => {
            let b = &j.repository;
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
            if settling_prepare {
                let cancelled: bool = db.query_row(
                    "select json_extract(result,'$.cause') is ? from operation where attempt_id=?",
                    params![cause::OWNER, a],
                    |r| r.get(0),
                )?;
                if cancelled {
                    return retire(db, j, "已取消本次准备，工作树已保留，可重开修订");
                }
                db.execute("update operation set result=null where attempt_id=?", [a])?;
                return next(
                    db,
                    j,
                    "workspace",
                    "准备期间项目曾暂停，工作树已就绪，可手动执行或取消",
                );
            }
            next(
                db,
                j,
                "workspace",
                if starting(db, a)? {
                    "独占工作树已就绪，正在开始执行"
                } else {
                    "独占工作树已就绪，未启动模型"
                },
            )
        }
        "merge" => {
            db.execute("update intent set outcome='done' where intent_id=?", [a])?;
            db.execute(
                "insert into merge_fact values(?1,?2,?3,?4,?5,null)",
                params![c, p, a, j.head, now()],
            )?;
            deliver(db, j, r, build)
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
                    "任务已交付 · 已回收工作树 · 卷可用变化 {delta} · {}",
                    j.head.chars().take(10).collect::<String>()
                ),
            )
        }
        _ => Err("未知阶段".into()),
    }
}
fn starting(db: &Db, a: &str) -> Result<bool> {
    Ok(db
        .prepare("select 1 from operation where attempt_id=? and case when json_valid(result) then json_extract(result,'$.start') end is not null")?
        .exists([a])?)
}
// 旧版布局样例和分步许可已经移除。启动时结清停在这些阶段的尝试，目录和历史记录保留。
fn retire_legacy(db: &Db) -> Result<()> {
    let rows = rows(
        db,
        "select json_array(o.attempt_id,o.project,o.task,coalesce(o.candidate,''),l.holder,
          exists(select 1 from delivery where delivery_id=o.attempt_id),
          exists(select 1 from merge_fact where intent_id=o.attempt_id))
         from operation o join lease l using(attempt_id)
         where o.stage not in ('done','failed') and (l.holder='fixture'
          or o.stage in ('permit','textTest','tested','approve','accept','verify'))",
        [],
    )?;
    for row in rows.as_array().ok_or("旧执行记录无效")? {
        let text = |i: usize| row[i].as_str().ok_or("旧执行记录无效");
        let (a, p, t) = (text(0)?, text(1)?, text(2)?);
        let sample = text(4)? == "fixture";
        // 样例只写自己的隔离目录。普通候选已合入却没有登记交付时，主线需要核对。
        let (stage, status, attempt, why) = match (sample, row[5] == 1, row[6] == 1) {
            (true, true, _) => (
                "done",
                "",
                "closed",
                "旧版布局样例已交付。该流程已移除，记录与目录保留",
            ),
            (true, false, _) => (
                "failed",
                "failed",
                "closed",
                "旧版布局样例未完成。该流程已移除，记录与目录保留，可重开为普通任务",
            ),
            (false, _, true) => (
                "isolated",
                "blocked",
                "isolated",
                "旧版候选已合入，但没有登记交付。请核对主线，现场保留",
            ),
            _ => (
                "failed",
                "failed",
                "closed",
                "旧版分步许可已移除，候选保留。可重开修订，由新流程复核后自动交付",
            ),
        };
        db.execute(
            "update intent set outcome='failed' where outcome='pending' and (intent_id in (?1,'setup-'||?1) or action in ('test','verify') and target=?2)",
            params![a, text(3)?],
        )?;
        for table in ["decision", "lease"] {
            db.execute(
                &format!(
                    "update {table} set revoked_at=? where attempt_id=? and revoked_at is null"
                ),
                params![now(), a],
            )?;
        }
        db.execute(
            "update attempt set state=? where attempt_id=? and state<>'closed'",
            [attempt, a],
        )?;
        if stage != "isolated" {
            db.execute("delete from reservation where attempt_id=?", [a])?;
        }
        db.execute(
            "update operation set stage=? where attempt_id=?",
            [stage, a],
        )?;
        // 已重开的卡片保留当前状态，只结清旧尝试。
        let current = if stage == "done" {
            db.prepare(
                "select 1 from task where project_id=? and task_id=? and status='delivered'",
            )?
            .exists([p, t])?
        } else {
            db.execute(
                "update task set status=? where project_id=? and task_id=? and status in ('running','merging','blocked')",
                [status, p, t],
            )? == 1
        };
        if current {
            state(db, p, t, stage, why)?;
        }
    }
    Ok(())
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
        for record in records.as_array_mut().ok_or("执行证据格式错误")? {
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
        // 当前数据来自备份时，未完成的尝试没有工作树可用。
        let restored = backup::relink(&self.root)?;
        let tx = self.db.transaction()?;
        retire_legacy(&tx)?;
        // 服务重启后不自动开始执行，工作树留在原卡，由本人继续。
        tx.execute("update operation set result=null where stage='workspace' and case when json_valid(result) then json_extract(result,'$.start') end is not null",[])?;
        tx.commit()?;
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
            if j.stage == "executing" && guard::clear(&j.a).is_ok() {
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
            if j.stage == "executing" {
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
            } else if j.stage == "cleanup" {
                let tx = self.db.transaction()?;
                stop(&tx, &j, "服务重启，请重新核对")?;
                tx.commit()?;
            } else if !matches!(j.stage.as_str(), "workspace" | "candidate") {
                let tx = self.db.transaction()?;
                stop(&tx, &j, "服务已重启，保留未交付工作区，可重开")?;
                tx.commit()?;
            }
        }
        if restored {
            for j in jobs(&self.db)? {
                let worker = self.root.join(&j.a).join("worker");
                let tx = self.db.transaction()?;
                if matches!(j.stage.as_str(), "workspace" | "candidate")
                    && !worker.is_dir()
                    && idle(&tx, &j)?
                {
                    retire(&tx, &j, RESTORED)?;
                    tx.commit()?;
                }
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
                Ok(v)
                    if j.stage == "prepare"
                        && j.ensure_active().is_err()
                        && !workspace::repository::prepared(&self.root, j, v) =>
                {
                    Err(Failure::Unknown("准备停止后工作树归属已变化".into()))
                }
                Ok(_)
                    if j.stage == "merge"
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
    // 没有派发也就没有写者，工作树保持原状。原因留在原卡，核对后可直接重试。
    pub fn refuse(&mut self, p: &str, attempt: &str, why: &str) -> Result<()> {
        let tx = self.db.transaction()?;
        if let Some(j) = jobs(&tx)?
            .into_iter()
            .find(|j| j.p == p && j.a == attempt && j.stage == "workspace")
        {
            mark(&tx, &j, cause::of(why))?;
            state(&tx, p, &j.t, "workspace", &format!("执行未开始 · {why}"))?;
        }
        tx.commit()?;
        Ok(())
    }
    // 点击开始执行时工作树还没有建好。就绪后按当时的选择继续，核对与直接提交相同。
    fn launch(&mut self) -> Result<()> {
        let waiting = rows(
            &self.db,
            "select json_object('project',o.project,'body',json_object('id',o.task,'rev',a.revision,'attempt',o.attempt_id,
              'provider',json_extract(o.result,'$.start.provider'),'model',json_extract(o.result,'$.start.model')))
             from operation o join attempt a using(attempt_id) where o.stage='workspace'
             and case when json_valid(o.result) then json_extract(o.result,'$.start') end is not null order by o.rowid",
            [],
        )?;
        for v in waiting.as_array().ok_or("待执行记录无效")? {
            let p = field(v, "project", 64)?;
            let a = field(&v["body"], "attempt", 64)?;
            self.db.execute(
                "update operation set result=null where attempt_id=? and stage='workspace'",
                [a],
            )?;
            // 准备期间暂停的项目不派发，恢复后由本人继续。
            if control(&self.db, p)?.1 {
                continue;
            }
            let request = json!({"cmd":"executeTask","project":p,"body":v["body"],"request":id(),"owner":self.owner});
            if let Err(e) = self.call(&request)
                && !guard::blocked(&e.to_string())
            {
                self.refuse(p, a, &e.to_string())?;
            }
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
                if e.is::<workspace::managed::Stopped>() {
                    Failure::Stopped(e.to_string())
                } else if e.is::<workspace::Prerequisite>() {
                    Failure::Prerequisite(e.to_string())
                } else if e.is::<workspace::Uncertain>() {
                    Failure::Unknown(e.to_string())
                } else {
                    Failure::Known(e.to_string())
                }
            })
        })
    }

    fn join_worker(&mut self, index: usize) -> Result<()> {
        let (j, h) = self.workers.swap_remove(index);
        self.unsettled = Some((
            j,
            h.join()
                .unwrap_or_else(|_| Err(Failure::Unknown("执行线程退出".into()))),
        ));
        self.settle()
    }
    // 窗口退出时只收尾已派发的准备，不触发新派发。到期仍无回执则留给重启隔离。
    pub fn settle_preparations(&mut self) -> Result<()> {
        if let Some((j, _)) = &self.unsettled {
            if j.stage != "prepare" {
                return Ok(());
            }
            self.settle()?;
        }
        if !self.workers.iter().any(|(j, _)| j.stage == "prepare") {
            return Ok(());
        }
        // 先结束分析和讨论，通知并行执行停止，不让它们在等待 Git 时继续派发。
        self.runner = None;
        self.talks.clear();
        for (j, _) in &self.workers {
            if j.stage != "prepare" {
                j.pause(&j.p, None);
            }
        }
        let deadline =
            std::time::Instant::now() + workspace::repository::LONG + workspace::GROUP_EXIT;
        while self.workers.iter().any(|(j, _)| j.stage == "prepare") {
            if let Some(i) = self
                .workers
                .iter()
                .position(|(j, h)| j.stage == "prepare" && h.is_finished())
            {
                self.join_worker(i)?;
            } else if std::time::Instant::now() >= deadline {
                return Err("等待准备写者退出超时，保留现场".into());
            } else {
                thread::sleep(Duration::from_millis(10));
            }
        }
        Ok(())
    }

    fn tick_with(&mut self, execute: fn(PathBuf, Job) -> Output) -> Result<()> {
        self.settle()?;
        while let Some(i) = self.workers.iter().position(|(_, h)| h.is_finished()) {
            self.join_worker(i)?;
        }
        let free = workspace::free(&self.root)?;
        if free < FLOOR {
            return Ok(());
        }
        self.launch()?;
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
                if j.stage == "checking" {
                    review::advance(&tx, &self.root, &j)?;
                    continue;
                }
                if matches!(j.stage.as_str(), "workspace" | "candidate") {
                    continue;
                }
                let paused = control(&tx, &j.p)?.1;
                if j.stage == "merge" {
                    let valid = permits_effect(&tx, &j)?;
                    if !valid || paused {
                        stop(&tx, &j, "合入条件已变化，未启动快进，请重新打开修订")?;
                        continue;
                    }
                }
                if paused {
                    continue;
                }
                if !matches!(j.stage.as_str(), "cleanup" | "merge") {
                    let live:bool=tx.query_row("select exists(select 1 from lease where attempt_id=?1 and revoked_at is null and expires_at>?2)",params![j.a,now()],|r|r.get(0))?;
                    if !live {
                        stop(&tx, &j, "租约已过期，保留现场")?;
                        continue;
                    }
                }
                // 排队期间暂停过或基线已变化时尚未写入，直接结束并允许重开。
                if j.stage == "prepare" && !permits_effect(&tx, &j)? {
                    stop(&tx, &j, "准备条件已变化，未创建工作树，请重新打开修订")?;
                    continue;
                }
                if j.stage == "executing" && free < FLOOR + COST {
                    stop(&tx, &j, workspace::SPACE)?;
                    continue;
                }
                if j.stage == "executing" && !execution::authorized(&tx, &j)? {
                    stop(&tx, &j, "执行来源或授权失效，未派发")?;
                    continue;
                }
                selected = Some(j);
                break;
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

fn report_delivery(db: &Db, p: &str, t: &str, a: &str, build: &str) -> Result<()> {
    db.execute("insert into verification select ?1||':'||finding_id,?2,finding_id,?1,?3,'已交付，生效版本效果待验证','pending' from finding where project_id=?2 and task_id=?4 and status in ('linked','attached')",params![a,p,build,t])?;
    let sources = rows(
        db,
        "select json_object('key',q.proposal_id,'title',s.title) from verification v join proposal q using(project_id,finding_id) join proposal_state s using(proposal_id) where v.project_id=?1 and v.delivery_id=?2 and q.rowid=(select max(x.rowid) from proposal x where x.project_id=q.project_id and x.finding_id=q.finding_id)",
        params![p, a],
    )?;
    for source in sources.as_array().unwrap() {
        let key = field(source, "key", 64)?;
        let text = format!(
            "{} · 已交付 · 生效版本效果待验证 · 交付 {a} · 原提案 {key}",
            field(source, "title", 512)?
        );
        board::emit(db, p, "verified", key, &text)?;
        board::emit(db, p, "verified", t, &text)?;
    }
    Ok(())
}

fn deliver(db: &Db, j: &Job, r: &V, build: &str) -> Result<()> {
    let (p, t, a, c) = (&j.p, &j.t, &j.a, &j.c);
    let receipt: String = db.query_row(
        "select receipt_id from intent where intent_id=?",
        [a],
        |r| r.get(0),
    )?;
    db.execute(
        "insert into delivery values(?1,?2,?3,?4,?1,null,?5)",
        params![a, p, c, j.head, receipt],
    )?;
    if db.execute("update intent set expected_state=? where intent_id='repo-'||? and expected_state=? and outcome='done'",params![j.head,p,j.base])?!=1{return Err("项目基线已变化".into())}
    db.execute("update task set status='delivered' where task_id=?", [t])?;
    db.execute(
        "update dependency set status='verified',evidence_id=?1,checked_rev=(select head_rev from task where task_id=?2) where prerequisite_id=?2",
        params![a, t],
    )?;
    report_delivery(db, p, t, a, build)?;
    cleanup_permit(db, p, a, &receipt)?;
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
      'textEvidence',case when c.policy_id='ordinary' and x.result is not null then json(o.result) end,
      'reviewProof',case when c.policy_id='ordinary' then json(r.model_proof) end,
      'issue',(select case when c.policy_id='ordinary' then evidence_ref else severity end from review_issue where review_id=r.review_id and ordinal=1),
      'rework',(select outcome from intent where intent_id='rework-'||a.attempt_id),
      'received',(select receipt_id from intent where action='reworkReceived' and target=a.attempt_id),
      'mergeState',(select outcome from intent where intent_id=a.attempt_id and action='merge'),
      'attempt',a.attempt_id,'candidate',c.candidate_id,
      'tested',x.result,
      'execution',(select json_object('provider',b.provider,'requested',b.requested,'actual',b.actual,'state',u.state,
       'writer',(select process_id from process where attempt_id=a.attempt_id and start_identity like 'executing:%' order by rowid desc limit 1),
       'session',(select json_extract(k.content_ref,'$.thread') from chunk k where k.turn_id=u.turn_id and k.stream_id='facts' and json_extract(k.content_ref,'$.thread') is not null order by k.seq limit 1),
       'usage',(select json_object('input',input,'cached',cached,'created',created,'output',output,'total',total,'usd',estimate_usd_micro) from model_meter y where y.turn_id=u.turn_id))
       from session s join model b using(binding_id) join turn u using(session_id) where s.attempt_id=a.attempt_id and b.binding_id=a.binding_id and b.role='executor'),'merged',m.actual_ref,'delivery',d.delivery_id,
      'released',w.state='released','verification',v.observation,
      -- 旧版布局样例只标明来源，不再展示测试与签收明细。
      'legacy',json(case when exists(select 1 from lease where attempt_id=a.attempt_id and holder='fixture') then 'true' else 'false' end))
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
    fn queued_question_and_forget_submit_once_without_starting_workers() -> Result<()> {
        let root = Temp(test_dir().join(format!("e0-test-{}", id())));
        fs::create_dir(&root.0)?;
        let mut app = App::open(root.0.clone())?;
        let p = app.call(
            &json!({"project":"global","cmd":"project","body":{"name":"排队提交"},"request":id()}),
        )?["id"]
            .clone();
        let command =
            |cmd: &str, body: V| json!({"project":p,"cmd":cmd,"body":body,"request":id()});
        let submit = |app: &mut App, mut v: V| -> Result<V> {
            assert_eq!(app.call(&v).unwrap_err().to_string(), confirmation::SOURCE);
            v["owner"] = json!(app.owner);
            let result = app.call(&v)?;
            // 连点使用同一请求号，只取回原结果。换掉来源凭证后连原结果也取不到。
            assert_eq!(app.call(&v)?, result);
            v["owner"] = json!("forged");
            assert_eq!(app.call(&v).unwrap_err().to_string(), confirmation::SOURCE);
            Ok(result)
        };
        let task = app.call(&command("create", json!({"title":"本地排队"})))?["id"].clone();
        let message = submit(
            &mut app,
            command(
                "ask",
                json!({"id":task,"rev":1,"question":"合成问题","provider":"claude","model":"fixture"}),
            ),
        )?;
        submit(
            &mut app,
            command(
                "reviseQuestion",
                json!({"id":message["id"],"messageRev":1,"question":"修改问题"}),
            ),
        )?;
        assert!(app.runner.is_none());
        app.call(&command("remember", json!({"text":"合成偏好"})))?;
        let view = app.call(&command("read", json!({})))?;
        submit(
            &mut app,
            command("forget", json!({"id":view["memories"][0]["id"]})),
        )?;
        Ok(())
    }

    fn call(app: &mut App, p: &str, cmd: &str, body: V) -> Result<V> {
        app.call(&json!({"project":p,"cmd":cmd,"body":body,"request":id()}))
    }
    fn submit(app: &mut App, p: &str, cmd: &str, body: V) -> Result<V> {
        app.call(&json!({"project":p,"cmd":cmd,"body":body,"request":id(),"owner":app.owner}))
    }
    fn repository() -> Result<Temp> {
        let dir = Temp(
            env::temp_dir()
                .canonicalize()?
                .join(format!("e0-w1-{}", id())),
        );
        fs::create_dir(&dir.0)?;
        workspace::git(&dir.0, &["init", "-b", "main"])?;
        fs::write(dir.0.join("task.txt"), "普通文件")?;
        workspace::git(&dir.0, &["add", "task.txt"])?;
        workspace::git(&dir.0, &["commit", "-m", "测试基线"])?;
        Ok(dir)
    }
    fn scenario(test: impl FnOnce(&mut App, &str) -> Result<()>) -> Result<()> {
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
    fn bound(test: impl FnOnce(&mut App, &str) -> Result<()>) -> Result<()> {
        scenario(|app, p| {
            let repo = repository()?;
            submit(app, p, "bindRepository", json!({"path":repo.0}))?;
            test(app, p)
        })
    }
    fn ready(app: &mut App, p: &str, deps: V) -> Result<V> {
        let t = call(
            app,
            p,
            "create",
            json!({"title":"修改说明文件","scope":"task.txt","deps":deps}),
        )?["id"]
            .clone();
        call(app, p, "ready", json!({"id":t,"rev":1}))?;
        Ok(t)
    }
    fn prepare(app: &mut App, p: &str, t: &V) -> Result<()> {
        let rev: i64 = app.db.query_row(
            "select head_rev from task where task_id=?",
            [t.as_str()],
            |r| r.get(0),
        )?;
        submit(app, p, "prepareTask", json!({"id":t,"rev":rev})).map(drop)
    }
    // 真实 Git 工作树由 fixture 和 execute 使用。其余用例只登记写者回执，核对状态流转。
    fn fixture() -> Result<(Temp, Temp, App, Job)> {
        let root = Temp(test_dir().join(format!("e0-test-{}", id())));
        fs::create_dir(&root.0)?;
        let repo = repository()?;
        let mut app = App::open(root.0.clone())?;
        let project = call(&mut app, "global", "project", json!({"name":"写者核对"}))?;
        let p = field(&project, "id", 64)?;
        submit(&mut app, p, "bindRepository", json!({"path":repo.0}))?;
        let t = ready(&mut app, p, json!([]))?;
        prepare(&mut app, p, &t)?;
        let j = jobs(&app.db)?.remove(0);
        Ok((root, repo, app, j))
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
    fn job(app: &App, a: &str) -> Result<Job> {
        Ok(jobs(&app.db)?
            .into_iter()
            .find(|j| j.a == a)
            .ok_or("执行已结束")?)
    }
    fn receipt(j: &Job) -> V {
        match j.stage.as_str() {
            "prepare" => {
                json!({"base":j.repository["base"],"repo":j.repository["key"],"creation":"synthetic"})
            }
            _ => json!({"head":j.head,"delta":-32}),
        }
    }
    fn step(app: &App, a: &str, stage: &str) -> Result<()> {
        let j = job(app, a)?;
        assert_eq!(j.stage, stage);
        apply(&app.db, &j, &receipt(&j), &app.build)
    }
    fn candidate(app: &App, a: &str, head: &str) -> Result<Job> {
        let j = job(app, a)?;
        assert_eq!(j.stage, "workspace");
        let c = id();
        app.db.execute(
            "insert into candidate values(?1,?2,?3,1,?4,?5,'ordinary',1,'task.txt',0)",
            params![c, j.p, j.a, field(&j.repository, "base", 64)?, head],
        )?;
        app.db.execute(
            "update operation set candidate=? where attempt_id=?",
            params![c, j.a],
        )?;
        next(&app.db, &j, "candidate", "已生成候选，等待独立复核")?;
        job(app, a)
    }
    fn revision(app: &App, a: &str) -> Result<i64> {
        Ok(app.db.query_row(
            "select revision from attempt where attempt_id=?",
            [a],
            |r| r.get(0),
        )?)
    }
    fn checking(app: &App, a: &str) -> Result<(Job, String)> {
        let j = job(app, a)?;
        let plan = json!({"id":j.t,"rev":revision(app, a)?,"provider":"claude","model":"reviewer","question":"独立复核"});
        let receipt: String = app.db.query_row(
            "select receipt_id from request where scope=? and target='prepareTask' order by rowid desc limit 1",
            [&j.p],
            |r| r.get(0),
        )?;
        let sent = review::enqueue(&app.db, &j, &plan, &receipt)?;
        Ok((job(app, a)?, field(&sent, "id", 64)?.to_owned()))
    }
    const GOOD: &str = "diff --git a/task.txt b/task.txt\n@@ -1 +1,2 @@\n 普通文件\n+补充说明\n";
    const TRAILING: &str =
        "diff --git a/task.txt b/task.txt\n@@ -1 +1,2 @@\n 普通文件\n+补充说明  \n";
    // 复核结论经供应商事件和正式登记函数写入，只省去真实差异与模型进程。
    fn reviewed(app: &App, a: &str, verdict: &str, changes: &str) -> Result<Job> {
        let (j, key) = checking(app, a)?;
        for sql in [
            "update analysis_run set status='sending' where id=?",
            "update turn set state='sending' where turn_id=?",
            "update message set delivery_state='sending' where message_id=?",
        ] {
            app.db.execute(sql, [&key])?;
        }
        for event in [
            json!({"kind":"accepted","model":"reviewer","turn":"复核回合"}),
            json!({"kind":"final","text":"复核结论"}),
        ] {
            analysis::ingest(&app.db, &key, &event)?;
        }
        let proof = json!({"candidate":j.c,"base":j.base,"head":j.head,"file":"task.txt","revision":revision(app, a)?,
            "policy":["ordinary",1,hash(execution::RULE)]});
        let binding = hash(proof.to_string());
        let model =
            json!({"turn":"复核回合","binding":binding,"model":"reviewer","provider":"claude"});
        review::settle(
            &app.db,
            &j,
            &json!({"binding":binding,"changes":changes,"proof":proof}),
            &key,
            &model.to_string(),
            verdict,
            "已逐行核对差异",
        )?;
        Ok(j)
    }
    // 只登记回执走到待合入，不创建工作树。
    fn to_merge(app: &App, a: &str) -> Result<Job> {
        step(app, a, "prepare")?;
        candidate(app, a, &hash(id()))?;
        reviewed(app, a, "pass", GOOD)?;
        let j = job(app, a)?;
        assert_eq!(j.stage, "merge");
        Ok(j)
    }
    fn to_cleanup(app: &App, a: &str) -> Result<Job> {
        to_merge(app, a)?;
        step(app, a, "merge")?;
        let j = job(app, a)?;
        assert_eq!(j.stage, "cleanup");
        Ok(j)
    }
    fn delivered(app: &mut App, p: &str, t: &V) -> Result<String> {
        prepare(app, p, t)?;
        let a = jobs(&app.db)?
            .into_iter()
            .find(|j| j.p == p && *t == j.t)
            .ok_or("缺执行")?
            .a;
        to_cleanup(app, &a)?;
        step(app, &a, "cleanup")?;
        Ok(a)
    }
    // 真实工作树里形成一份候选并通过复核，停在待合入。
    fn real_merge(app: &mut App) -> Result<Job> {
        let j = execute(app, "prepare")?;
        let worker = app.root.join(&j.a).join("worker");
        fs::write(worker.join("task.txt"), "普通文件\n补充说明\n")?;
        workspace::git(&worker, &["commit", "-am", "候选"])?;
        let head = workspace::git(&worker, &["rev-parse", "HEAD"])?;
        candidate(app, &j.a, &head)?;
        reviewed(app, &j.a, "pass", GOOD)?;
        job(app, &j.a)
    }

    #[test]
    fn orphan_blocks_writer() -> Result<()> {
        let (_root, _repo, app, j) = fixture()?;
        j.check(&app.db)?;
        app.db.execute(
            "insert into process values('old',?1,?2,'old-group',42,'other-start','running')",
            params![j.p, j.a],
        )?;
        assert!(j.check(&app.db).is_err());
        Ok(())
    }

    #[test]
    fn stale_receipt_and_unknown_prepare_are_fenced() -> Result<()> {
        let (root, _repo, app, mut old) = fixture()?;
        register(&app.db, &mut old, &app.owner)?;
        app.db.execute("update process set state='exited'", [])?;
        let current = dispatch(&app)?;
        assert!(old.check(&app.db).is_err());
        finish(&app.db, &old, Ok(receipt(&old)), &app.build)?;
        current.check(&app.db)?;
        assert_eq!(count(&app.db, "select count(*) from workspace"), 0);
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

    fn cancel_preparation(app: &mut App, j: &Job) -> Result<()> {
        call(
            app,
            &j.p,
            "cancel",
            json!({"id":j.t,"rev":1,"attempt":j.a,"candidate":null}),
        )?;
        Ok(())
    }

    #[test]
    fn prepare_cancel_releases_only_after_writer_exit() -> Result<()> {
        let (root, repo, mut app, first) = fixture()?;
        let p = &first.p;
        let head = workspace::git(&repo.0, &["rev-parse", "HEAD"])?;
        for checkout in [false, true] {
            if checkout {
                let t = ready(&mut app, p, json!([]))?;
                prepare(&mut app, p, &t)?;
            }
            app.tick()?;
            let j = app.workers[0].0.clone();
            let worker = root.0.join(&j.a).join("worker");
            if checkout {
                // 控制服务登记回执的时机，无需猜测 git worktree add 的耗时。
                while !worker.exists() && !app.workers[0].1.is_finished() {
                    thread::sleep(Duration::from_millis(5));
                }
                assert!(worker.is_dir());
            }
            cancel_preparation(&mut app, &j)?;
            assert_eq!(reserved(&app.db, p)?.1, COST);
            assert_eq!(job(&app, &j.a)?.stage, "prepare");
            while !app.workers[0].1.is_finished() {
                thread::sleep(Duration::from_millis(5));
            }
            app.tick()?;
            assert_eq!(reserved(&app.db, p)?.1, 0);
            assert!(jobs(&app.db)?.is_empty());
            if checkout {
                assert_eq!(fs::read_to_string(worker.join("task.txt"))?, "普通文件");
            }
        }
        assert_eq!(
            count(&app.db, "select count(*) from attempt where state='closed'"),
            2
        );
        assert_eq!(
            count(&app.db, "select count(*) from process where state='exited'"),
            2
        );
        let third = ready(&mut app, p, json!([]))?;
        prepare(&mut app, p, &third)?;
        app.tick()?;
        let j = app.workers[0].0.clone();
        app.settle_preparations()?;
        drop(app);
        let mut app = App::open(root.0.clone())?;
        assert_eq!(job(&app, &j.a)?.stage, "workspace");
        cancel_preparation(&mut app, &j)?;
        assert_eq!(reserved(&app.db, p)?.1, 0);
        assert_eq!(workspace::git(&repo.0, &["rev-parse", "HEAD"])?, head);
        Ok(())
    }

    #[test]
    fn prepare_cancel_waits_for_slow_receipt_on_exit() -> Result<()> {
        let (root, _repo, mut app, _) = fixture()?;
        let j = dispatch(&app)?;
        let receipt = workspace::run(&root.0, &j, false)?;
        let (send, receive) = std::sync::mpsc::channel();
        let writer = thread::spawn(move || {
            receive.recv().unwrap();
            // 模拟较慢的检出，退出后两秒内没有回执，不代表写者已失联。
            thread::sleep(Duration::from_millis(2150));
            Ok(receipt)
        });
        app.workers.push((j.clone(), writer));
        cancel_preparation(&mut app, &j)?;
        send.send(())?;
        app.settle_preparations()?;
        assert!(app.workers.is_empty());
        drop(app);
        let app = App::open(root.0.clone())?;
        assert_eq!(reserved(&app.db, &j.p)?.1, 0);
        assert_eq!(
            count(&app.db, "select count(*) from process where state='exited'"),
            1
        );
        assert!(root.0.join(&j.a).join("worker/task.txt").exists());
        Ok(())
    }

    #[test]
    fn prepare_pause_preserves_verified_workspace_without_launch() -> Result<()> {
        let (_root, _repo, mut app, _) = fixture()?;
        let j = dispatch(&app)?;
        app.db.execute("update operation set result=json_object('start',json_object('provider','codex','model','fixture'))", [])?;
        let v = workspace::run(&app.root, &j, false)?;
        app.unsettled = Some((j.clone(), Ok(v)));
        call(&mut app, &j.p, "pause", json!({"rev":1,"enabled":true}))?;
        submit(&mut app, &j.p, "pause", json!({"rev":2,"enabled":false}))?;
        app.settle()?;
        assert_eq!(job(&app, &j.a)?.stage, "workspace");
        assert!(!starting(&app.db, &j.a)?);
        assert_eq!(reserved(&app.db, &j.p)?.1, COST);
        cancel_preparation(&mut app, &j)?;
        assert_eq!(reserved(&app.db, &j.p)?.1, 0);
        Ok(())
    }

    #[test]
    fn prepare_cancel_keeps_unknown_workspace_isolated() -> Result<()> {
        let (root, _repo, mut app, _) = fixture()?;
        let j = dispatch(&app)?;
        let v = workspace::run(&app.root, &j, false)?;
        app.unsettled = Some((j.clone(), Ok(v)));
        cancel_preparation(&mut app, &j)?;
        fs::write(root.0.join(&j.a).join("owner"), "其他尝试")?;
        app.settle()?;
        drop(app);
        let app = App::open(root.0.clone())?;
        assert_eq!(
            count(
                &app.db,
                "select count(*) from attempt where state='isolated'"
            ),
            1
        );
        assert_eq!(reserved(&app.db, &j.p)?.1, COST);
        Ok(())
    }

    #[test]
    fn restart_checks_writer_before_recording_merge() -> Result<()> {
        for (valid, already_exited) in [(false, false), (true, false), (true, true)] {
            let (root, repo, mut app, _) = fixture()?;
            real_merge(&mut app)?;
            let j = dispatch(&app)?;
            assert_eq!(j.stage, "merge");
            let result = workspace::run(&app.root, &j, false)?;
            assert_eq!(workspace::git(&repo.0, &["rev-parse", "HEAD"])?, j.head);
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
    fn replaced_owner_never_reaches_mainline() -> Result<()> {
        let (root, repo, mut app, _) = fixture()?;
        let j = real_merge(&mut app)?;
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
                "select count(*) from operation where stage='failed'"
            ),
            1
        );
        assert_eq!(count(&app.db, "select count(*) from delivery"), 0);
        assert_eq!(workspace::git(&repo.0, &["rev-parse", "HEAD"])?, j.base);
        assert!(dir.join("worker").is_dir());
        Ok(())
    }

    #[test]
    fn orphan_prevents_cleanup_after_delivery() -> Result<()> {
        let (root, _repo, mut app, j) = fixture()?;
        real_merge(&mut app)?;
        execute(&mut app, "merge")?;
        // 用管道控制的本地进程代替旧写者，重启后仍能向原目录迟到写入。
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
    fn missing_policy_blocks_dispatch_and_late_receipts() -> Result<()> {
        bound(|app, p| {
            let t = ready(app, p, json!([]))?;
            app.db.execute("update policy set enabled=0", [])?;
            assert!(prepare(app, p, &t).is_err());
            assert!(jobs(&app.db)?.is_empty());
            app.db.execute("update policy set enabled=1", [])?;
            prepare(app, p, &t)?;
            let j = jobs(&app.db)?.remove(0);
            j.check(&app.db)?;
            app.db
                .execute("update policy set integrity='invalid'", [])?;
            assert!(j.check(&app.db).is_err());
            apply(&app.db, &j, &receipt(&j), &app.build)?;
            assert!(jobs(&app.db)?.is_empty());
            assert_eq!(count(&app.db, "select count(*) from workspace"), 0);
            assert!(!app.root.join(&j.a).exists());
            Ok(())
        })
    }

    #[test]
    fn submission_checks_source_target_and_runs_once() -> Result<()> {
        bound(|app, p| {
            let t = ready(app, p, json!([]))?;
            let other = ready(app, p, json!([]))?;
            let body = json!({"id":t,"rev":1});
            let command = || json!({"project":p,"cmd":"prepareTask","body":body,"request":id()});
            // 没有来源凭证、凭证伪造或只带旧式票据的请求都不执行。
            for (key, value) in [
                ("", V::Null),
                ("owner", json!("forged")),
                ("ticket", json!(id())),
            ] {
                let mut forged = command();
                if !key.is_empty() {
                    forged[key] = value;
                }
                assert_eq!(
                    app.call(&forged).unwrap_err().to_string(),
                    confirmation::SOURCE
                );
            }
            // 任务只属于本项目，其他项目带着有效凭证也不能执行。
            let q = call(app, "global", "project", json!({"name":"另一项目"}))?;
            assert!(submit(app, field(&q, "id", 64)?, "prepareTask", body.clone()).is_err());
            let request = |app: &App| {
                let mut request = command();
                request["owner"] = json!(app.owner);
                request
            };
            // 暂停期间不执行。恢复后按当前状态重新核对。
            let paused = request(app);
            call(app, p, "pause", json!({"enabled":true,"rev":1}))?;
            assert!(app.call(&paused).is_err());
            let error = submit(app, p, "pause", json!({"enabled":false,"rev":1})).unwrap_err();
            assert!(error.to_string().contains("请刷新"), "{error}");
            submit(app, p, "pause", json!({"enabled":false,"rev":2}))?;
            // 修订变化后，旧页面的点击只得到刷新提示。
            call(
                app,
                p,
                "edit",
                json!({"id":t,"rev":1,"title":"改过的说明","scope":"task.txt"}),
            )?;
            call(app, p, "ready", json!({"id":t,"rev":2}))?;
            for cmd in ["prepareTask", "reopen", "executeTask", "ask"] {
                let mut stale = body.clone();
                stale["attempt"] = json!("a");
                let error = submit(app, p, cmd, stale).unwrap_err().to_string();
                assert!(error.contains("请刷新"), "{cmd} · {error}");
            }
            assert_eq!(count(&app.db, "select count(*) from attempt"), 0);
            let mut valid = request(app);
            valid["body"]["rev"] = json!(2);
            let result = app.call(&valid)?;
            // 同一请求号重复提交取回原结果，换了目标则拒绝。新请求号遇到已开始的任务也不再执行。
            assert_eq!(app.call(&valid)?, result);
            let mut swapped = valid.clone();
            swapped["body"]["id"] = other.clone();
            assert_eq!(
                app.call(&swapped).unwrap_err().to_string(),
                "同一请求内容已改变"
            );
            valid["request"] = json!(id());
            assert!(app.call(&valid).is_err());
            assert_eq!(count(&app.db, "select count(*) from attempt"), 1);
            Ok(())
        })
    }

    #[test]
    fn dispatch_waits_for_busy_writer() -> Result<()> {
        bound(|app, p| {
            let t = ready(app, p, json!([]))?;
            prepare(app, p, &t)?;
            let writer = busy_writer(&app.root)?;
            app.tick_with(|_, _| Err(Failure::Known("不写入工作树".into())))?;
            assert_eq!(app.workers.len(), 1);
            writer.join().unwrap();
            Ok(())
        })
    }

    #[test]
    fn changed_records_stop_merge_and_cleanup() -> Result<()> {
        bound(|app, p| {
            let t = ready(app, p, json!([]))?;
            prepare(app, p, &t)?;
            let a = jobs(&app.db)?.remove(0).a;
            let merge = to_merge(app, &a)?;
            let reader = Db::open_with_flags(
                app.root.join("business.db"),
                rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
            )?;
            reader.execute_batch(include_str!("../schema/delivery.sql"))?;
            merge.check(&reader)?;
            for sql in [
                "update policy set enabled=0",
                "update policy set source='other'",
                "update policy set protected_scope='all'",
                "update lease set expires_at=0",
                "update lease set revoked_at=1",
                "update reservation set expires_at=0",
                "update operation set stage='failed'",
                "update operation set result='{}'",
                "update workspace set creation_id='other'",
                "update baseline set ref='changed'",
            ] {
                app.db.execute_batch("savepoint changed")?;
                app.db.execute(sql, [])?;
                assert!(!permits_effect(&app.db, &merge)?, "{sql}");
                app.db
                    .execute_batch("rollback to changed; release changed")?;
            }
            merge.check(&reader)?;
            let cancelled = job(app, &a)?;
            cancelled.pause(p, Some(&a));
            assert!(cancelled.check(&reader).is_err());
            step(app, &a, "merge")?;
            assert!(merge.check(&reader).is_err());
            let cleanup = job(app, &a)?;
            cleanup.check(&reader)?;
            app.db.execute(
                "update decision set revoked_at=1 where action='cleanup'",
                [],
            )?;
            assert!(cleanup.check(&reader).is_err());
            Ok(())
        })
    }

    #[test]
    fn missing_or_rejected_review_never_merges() -> Result<()> {
        for expected in ["incomplete", "reject"] {
            bound(|app, p| {
                let t = ready(app, p, json!([]))?;
                let child = ready(app, p, json!([t]))?;
                prepare(app, p, &t)?;
                let a = jobs(&app.db)?.remove(0).a;
                step(app, &a, "prepare")?;
                candidate(app, &a, "head")?;
                if expected == "reject" {
                    reviewed(app, &a, "reject", GOOD)?;
                } else {
                    let (j, key) = checking(app, &a)?;
                    review::advance(&app.db, &app.root, &j)?;
                    assert_eq!(job(app, &a)?.stage, "checking");
                    call(app, p, "interrupt", json!({"id":key}))?;
                    review::advance(&app.db, &app.root, &j)?;
                }
                assert_eq!(
                    app.db
                        .query_row("select verdict from review", [], |r| r.get::<_, String>(0))?,
                    expected
                );
                assert!(jobs(&app.db)?.is_empty());
                assert_eq!(count(&app.db, "select count(*) from test"), 0);
                assert_eq!(
                    count(&app.db, "select count(*) from intent where action='merge'"),
                    0
                );
                assert!(prepare(app, p, &child).is_err());
                // 重开后返工要求随卡保留，等下一次执行接收。
                submit(app, p, "reopen", json!({"id":t,"rev":1}))?;
                assert_eq!(
                    evidence(&app.db, p, t.as_str().unwrap())?[0]["rework"],
                    "pending"
                );
                assert_ne!(delivered(app, p, &t)?, a);
                prepare(app, p, &child)
            })?;
        }
        Ok(())
    }

    #[test]
    fn p4_repair_limit_and_late_receipts() -> Result<()> {
        bound(|app, p| {
            let t = ready(app, p, json!([]))?;
            prepare(app, p, &t)?;
            let first = jobs(&app.db)?.remove(0);
            for rev in 1..=3 {
                let j = jobs(&app.db)?.remove(0);
                step(app, &j.a, "prepare")?;
                candidate(app, &j.a, "head")?;
                if rev > 1 {
                    assert_ne!(first.a, j.a);
                    apply(&app.db, &first, &receipt(&first), &app.build)?;
                    assert_eq!(job(app, &j.a)?.stage, "candidate");
                }
                reviewed(app, &j.a, "pass", TRAILING)?;
                submit(app, p, "reopen", json!({"id":t,"rev":rev}))?;
                let run = prepare(app, p, &t);
                if rev == 3 {
                    assert!(run.unwrap_err().to_string().contains("停止返工"));
                } else {
                    run?;
                }
            }
            assert_eq!(
                count(&app.db, "select count(*) from review where verdict='pass'"),
                3
            );
            assert_eq!(count(&app.db, "select count(*) from delivery"), 0);
            let rename = json!({"id":t,"rev":4,"title":"只改名","scope":"task.txt"});
            call(app, p, "edit", rename)?;
            call(app, p, "ready", json!({"id":t,"rev":5}))?;
            assert!(prepare(app, p, &t).is_err());
            let revise = json!({"id":t,"rev":5,"title":"补验","scope":"task.txt","acceptance":"检查完整段落"});
            call(app, p, "edit", revise)?;
            call(app, p, "ready", json!({"id":t,"rev":6}))?;
            call(app, p, "pause", json!({"rev":1,"enabled":true}))?;
            assert!(prepare(app, p, &t).is_err());
            apply(&app.db, &first, &receipt(&first), &app.build)?;
            assert!(jobs(&app.db)?.is_empty());
            submit(app, p, "pause", json!({"rev":2,"enabled":false}))?;
            prepare(app, p, &t)?;
            assert_eq!(jobs(&app.db)?[0].stage, "prepare");
            Ok(())
        })
    }

    #[test]
    fn f1_failed_test_never_merges() -> Result<()> {
        bound(|app, p| {
            let t = ready(app, p, json!([]))?;
            let child = ready(app, p, json!([t]))?;
            prepare(app, p, &t)?;
            let a = jobs(&app.db)?.remove(0).a;
            step(app, &a, "prepare")?;
            candidate(app, &a, "head")?;
            reviewed(app, &a, "pass", TRAILING)?;
            assert!(jobs(&app.db)?.is_empty());
            assert_eq!(
                count(&app.db, "select count(*) from test where result='fail'"),
                1
            );
            assert_eq!(
                count(&app.db, "select count(*) from intent where action='merge'"),
                0
            );
            assert!(prepare(app, p, &child).is_err());
            Ok(())
        })
    }

    #[test]
    fn f1_merge_interruption_before_and_after_dispatch() -> Result<()> {
        for dispatched in [false, true] {
            bound(|app, p| {
                let t = ready(app, p, json!([]))?;
                prepare(app, p, &t)?;
                let a = jobs(&app.db)?.remove(0).a;
                to_merge(app, &a)?;
                if dispatched {
                    dispatch(app)?;
                }
                app.recover_jobs()?;
                app.recover_jobs()?;
                if dispatched {
                    let audit = call(app, p, "evidence", json!({"id":t}))?;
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
    fn grouping_is_independent_and_acyclic() -> Result<()> {
        bound(|app, p| {
            let a = call(app, p, "create", json!({"title":"父"}))?["id"].clone();
            let b = call(app, p, "create", json!({"title":"子","parent":a}))?["id"].clone();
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
            prepare(app, p, &b)
        })
    }

    #[test]
    fn p3_delivery_reports_to_sources() -> Result<()> {
        bound(|app, p| {
            call(app, p, "bot", json!({"enabled":true}))?;
            let domain = call(app, p, "domain", json!({"name":"文档","purpose":"说明"}))?;
            for bot in [json!("general"), domain["id"].clone()] {
                call(app, p, "goal", json!({"text":"补充说明","bot":bot}))?;
                let tx = app.db.transaction()?;
                research::observe(&tx, now())?;
                tx.commit()?;
            }
            let view = call(app, p, "read", json!({}))?;
            let key = &view["proposals"][0]["id"];
            let t = call(app, p, "adopt", json!({"id":key}))?["id"].clone();
            let edit = json!({"id":t,"rev":1,"title":"补充说明","scope":"task.txt"});
            call(app, p, "edit", edit)?;
            call(app, p, "ready", json!({"id":t,"rev":2}))?;
            let delivery = delivered(app, p, &t)?;
            let proof = evidence(&app.db, p, t.as_str().unwrap())?;
            assert_eq!(proof.as_array().unwrap().len(), 1);
            assert_eq!(proof[0]["verification"], "已交付，生效版本效果待验证");
            assert_eq!(proof[0]["legacy"], false);
            assert_eq!(
                count(
                    &app.db,
                    "select count(*) from verification where result='pending'"
                ),
                2
            );
            let view = call(app, p, "read", json!({}))?;
            assert_eq!(view["tasks"][0]["discoveries"].as_array().unwrap().len(), 2);
            assert_eq!(view["tasks"][0]["delivery"], delivery);
            for source in [key, &t] {
                assert!(
                    view["feed"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .any(|e| e["target"] == *source && e["type"] == "verified")
                );
            }
            assert_eq!(count(&app.db, "select count(*) from attempt"), 1);
            Ok(())
        })
    }

    #[test]
    fn n3_late_dependency_survives_restart() -> Result<()> {
        let (dir, _repo, mut app, job) = fixture()?;
        let p = job.p.as_str();
        let a = json!(job.t);
        to_cleanup(&app, &job.a)?;
        step(&app, &job.a, "cleanup")?;
        let b = ready(&mut app, p, json!([a]))?;
        drop(app);
        let mut app = App::open(dir.0.clone())?;
        let verified = |db: &Db| {
            db.query_row(
            "select count(*) from dependency where project_id=? and task_id=? and prerequisite_id=?
             and status='verified' and evidence_id=? and checked_rev=1",
            params![p,b.as_str(),job.t,job.a],|row|row.get::<_,i64>(0))
        };
        assert_eq!(verified(&app.db)?, 1);
        submit(&mut app, p, "reopen", json!({"id":a,"rev":1}))?;
        drop(app);
        let mut app = App::open(dir.0.clone())?;
        assert_eq!(verified(&app.db)?, 0);
        assert_eq!(evidence(&app.db, p, &job.t)?[0]["delivery"], job.a);
        assert!(prepare(&mut app, p, &b).is_err());
        Ok(())
    }

    #[test]
    fn n3_reopen_preserves_independent_proof() -> Result<()> {
        bound(|app, p| {
            let a = ready(app, p, json!([]))?;
            let b = ready(app, p, json!([]))?;
            let c = ready(app, p, json!([a, b]))?;
            let d = ready(app, p, json!([c]))?;
            let old = delivered(app, p, &a)?;
            let other = delivered(app, p, &b)?;
            delivered(app, p, &c)?;
            let before = call(app, p, "read", json!({}))?;
            submit(app, p, "reopen", json!({"id":a,"rev":1}))?;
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
            let new = delivered(app, p, &a)?;
            assert_ne!(old, new);
            assert_eq!(proof(&app.db, &a)?, (Some(new), Some(2)));
            assert!(prepare(app, p, &d).is_err());
            Ok(())
        })
    }

    #[test]
    fn delivered_status_alone_never_releases_successor() -> Result<()> {
        bound(|app, p| {
            let a = ready(app, p, json!([]))?;
            let proof = delivered(app, p, &a)?;
            let b = ready(app, p, json!([a]))?;
            delivered(app, p, &b)?;
            let c = ready(app, p, json!([b]))?;
            let d = ready(app, p, json!([a]))?;
            app.db.execute(
                "update baseline set result='failed' where check_id=?",
                [&proof],
            )?;
            for t in [&c, &d] {
                assert!(prepare(app, p, t).is_err());
            }
            let unrelated = ready(app, p, json!([]))?;
            delivered(app, p, &unrelated)?;
            assert_eq!(
                evidence(&app.db, p, a.as_str().unwrap())?[0]["delivery"],
                proof
            );
            app.db.execute(
                "update baseline set result='verified' where check_id=?",
                [&proof],
            )?;
            prepare(app, p, &c)?;
            let job = jobs(&app.db)?.remove(0);
            assert_eq!(prerequisites(&app.db, &job)?.len(), 2);
            assert!(permits_effect(&app.db, &job)?);
            app.db.execute(
                "update baseline set ref='changed' where check_id=?",
                [&proof],
            )?;
            assert!(!permits_effect(&app.db, &job)?);
            Ok(())
        })
    }

    #[test]
    fn baseline_change_before_merge_fences_candidate() -> Result<()> {
        bound(|app, p| {
            let task = ready(app, p, json!([]))?;
            prepare(app, p, &task)?;
            let a = jobs(&app.db)?.remove(0).a;
            let j = to_merge(app, &a)?;
            assert!(permits_effect(&app.db, &j)?);
            app.db.execute("update baseline set ref='changed'", [])?;
            assert!(!permits_effect(&app.db, &j)?);
            // 旧合入回执此时到达，禁止补登记。
            apply(&app.db, &j, &receipt(&j), &app.build)?;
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
        bound(|app, p| {
            let mut deps = json!([]);
            for _ in 0..33 {
                let task = ready(app, p, deps)?;
                delivered(app, p, &task)?;
                deps = json!([task]);
            }
            let next = ready(app, p, deps)?;
            assert!(prepare(app, p, &next).is_err());
            assert!(jobs(&app.db)?.is_empty());
            Ok(())
        })
    }

    #[test]
    fn g1_reserve_before_dispatch() -> Result<()> {
        bound(|app, p| {
            let t = ready(app, p, json!([]))?;
            let tx = app.db.transaction()?;
            assert!(claim(&tx, p, &json!({"id":t}), 256 * 1024 * 1024).is_err());
            assert_eq!(count(&tx, "select count(*) from reservation"), 0);
            claim(&tx, p, &json!({"id":t}), FLOOR + COST)?;
            let j = jobs(&tx)?.remove(0);
            tx.commit()?;
            j.check(&app.db)?;
            app.db.execute("delete from reservation", [])?;
            assert!(j.check(&app.db).is_err());
            Ok(())
        })
    }

    #[test]
    fn g1_batches_and_return() -> Result<()> {
        bound(|app, p| {
            for _ in 0..3 {
                for _ in 0..2 {
                    let t = ready(app, p, json!([]))?;
                    prepare(app, p, &t)?;
                }
                let t = ready(app, p, json!([]))?;
                assert!(prepare(app, p, &t).is_err());
                assert_eq!(reserved(&app.db, p)?, (PROJECT, PROJECT));
                let j = to_cleanup(app, &jobs(&app.db)?[0].a)?;
                stop(&app.db, &j, "用户持有")?;
                assert_eq!(reserved(&app.db, p)?.1, PROJECT);
                let body = json!({"id":j.t,"attempt":j.a});
                let forged = call(app, p, "retryCleanup", body.clone()).unwrap_err();
                assert_eq!(forged.to_string(), confirmation::SOURCE);
                submit(app, p, "retryCleanup", body)?;
                step(app, &j.a, "cleanup")?;
                // 主线已前移，同批另一项的旧基线失效，不能继续占用预留。
                app.tick()?;
                assert!(jobs(&app.db)?.is_empty() && app.workers.is_empty());
                assert_eq!(reserved(&app.db, p)?, (0, 0));
            }
            assert_eq!(count(&app.db, "select count(*) from delivery"), 3);
            Ok(())
        })
    }
    #[test]
    fn g1_full_retries_receipt_only() -> Result<()> {
        let (_root, _repo, mut app, job) = fixture()?;
        to_cleanup(&app, &job.a)?;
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
            Err(Failure::Prerequisite("慢核验结束".into()))
        }
        let mut baseline = [[0.; 2]; 4];
        for loaded in [false, true] {
            bound(|app, p| {
                let other = call(app, "global", "project", json!({"name":"停派"}))?;
                let q = other["id"].as_str().unwrap();
                for i in 0..98 {
                    call(app, p, "create", json!({"title":format!("任务 {i}")}))?;
                }
                let t = ready(app, p, json!([]))?;
                ready(app, p, json!([]))?;
                prepare(app, p, &t)?;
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
                                    json!({"cmd":"pause","project":q,"request":id(),"body":{"enabled":true,"rev":round + 1}})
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
                        assert_eq!(v["cmd"] == "pause", index == 0);
                        app.call(&v)?;
                        let elapsed = at.elapsed();
                        if index == 0 {
                            assert!(control(&app.db, q)?.1);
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

    fn drain(app: &mut App, execute: fn(PathBuf, Job) -> Output) -> Result<()> {
        for _ in 0..6 {
            app.tick_with(execute)?;
            assert!(app.workers.len() <= LANES);
            for (_, h) in &app.workers {
                while !h.is_finished() {
                    thread::yield_now()
                }
            }
        }
        assert!(app.workers.is_empty());
        Ok(())
    }

    #[test]
    fn g1_parallel_pause_and_global_limit() -> Result<()> {
        fn reply(_: PathBuf, j: Job) -> Output {
            Ok(receipt(&j))
        }
        bound(|app, p| {
            let (repo, spare) = (repository()?, repository()?);
            let other = call(app, "global", "project", json!({"name":"乙"}))?;
            let q = other["id"].as_str().unwrap();
            submit(app, q, "bindRepository", json!({"path":repo.0}))?;
            for project in [p, q] {
                for _ in 0..2 {
                    let t = ready(app, project, json!([]))?;
                    prepare(app, project, &t)?;
                }
            }
            let third = call(app, "global", "project", json!({"name":"丙"}))?;
            let r = third["id"].as_str().unwrap();
            submit(app, r, "bindRepository", json!({"path":spare.0}))?;
            let t = ready(app, r, json!([]))?;
            assert!(prepare(app, r, &t).is_err());
            assert_eq!(reserved(&app.db, r)?, (GLOBAL, 0));
            let stages = |app: &App, project: &str| -> Result<Vec<String>> {
                Ok(jobs(&app.db)?
                    .into_iter()
                    .filter(|j| j.p == project)
                    .map(|j| j.stage)
                    .collect())
            };
            // 暂停的项目没有派发，另一项目照常完成准备和交付。
            call(app, p, "pause", json!({"rev":1,"enabled":true}))?;
            drain(app, reply)?;
            assert_eq!(stages(app, p)?, ["prepare", "prepare"]);
            assert_eq!(stages(app, q)?, ["workspace", "workspace"]);
            assert_eq!(count(&app.db, "select count(*) from process"), 2);
            let a = jobs(&app.db)?.pop().ok_or("缺执行")?.a;
            candidate(app, &a, "head")?;
            reviewed(app, &a, "pass", GOOD)?;
            // 合入须有工作树里的完成凭证，真实路径由重启用例核对。
            step(app, &a, "merge")?;
            drain(app, reply)?;
            assert_eq!(
                count(&app.db, "select count(*) from operation where stage='done'"),
                1
            );
            assert_eq!(reserved(&app.db, p)?, (PROJECT + COST, PROJECT));
            // 恢复后控制代次已变化，尚未写入的准备直接结束，可以重开。
            submit(app, p, "pause", json!({"rev":2,"enabled":false}))?;
            drain(app, reply)?;
            assert!(stages(app, p)?.is_empty());
            assert_eq!(reserved(&app.db, p)?, (COST, 0));
            assert_eq!(
                count(
                    &app.db,
                    "select count(*) from attempt where state='isolated'"
                ),
                0
            );
            prepare(app, r, &t)
        })
    }

    #[test]
    fn g1_restart_before_cleanup_requires_return() -> Result<()> {
        let (root, _repo, app, job) = fixture()?;
        let j = to_cleanup(&app, &job.a)?;
        drop(app);
        let mut app = App::open(root.0.clone())?;
        assert_eq!(reserved(&app.db, &j.p)?.1, COST);
        assert!(jobs(&app.db)?.is_empty());
        let body = json!({"id":j.t,"attempt":j.a});
        submit(&mut app, &j.p, "retryCleanup", body.clone())?;
        assert!(submit(&mut app, &j.p, "retryCleanup", body).is_err());
        step(&app, &j.a, "cleanup")?;
        assert_eq!(reserved(&app.db, &j.p)?.1, 0);
        assert_eq!(count(&app.db, "select count(*) from delivery"), 1);
        Ok(())
    }

    // 旧版布局样例的执行记录，字段取自旧版领取和登记时写入的内容。
    fn legacy_sample(app: &App, p: &str, t: &str, stage: &str, delivered: bool) -> Result<String> {
        let db = &app.db;
        let a = id();
        let c = id();
        let r = system_receipt(db, p, t)?;
        db.execute_batch(
            "insert or ignore into policy values('preview',1,'built-in','仅演练仓库','old',1);
             insert or ignore into model values('fixture','executor','fixture','fixture','fixture',null);
             insert or ignore into model values('fixture-review','review','fixture','fixture','fixture',null);
             insert or ignore into actor select 'audit',instance_id,'fixture','review','fixture',null from root;",
        )?;
        db.execute("insert into exercise values(?,?,0)", [t, p])?;
        db.execute(
            "insert into intent values('setup-'||?1,?2,'prepare',?3,'ready',?4)",
            params![
                a,
                r,
                t,
                if stage == "prepare" {
                    "pending"
                } else {
                    "done"
                }
            ],
        )?;
        let (attempt, status) = match stage {
            "isolated" => ("isolated", "blocked"),
            _ if delivered => ("closed", "delivered"),
            _ => ("running", "running"),
        };
        db.execute("update task set status='ready' where task_id=?", [t])?;
        db.execute(
            "insert into attempt values(?1,?2,?3,1,1,1,'fixture',null,'running','manual')",
            params![a, p, t],
        )?;
        db.execute(
            "insert into reservation values(?1,'setup-'||?1,?1,'preview',?2,?3,?4)",
            params![a, p, COST, now() + LEASE],
        )?;
        db.execute(
            "insert into lease values(?1,?2,?1,1,'fixture','layout.json',?3,null)",
            params![a, p, now() + LEASE],
        )?;
        let made = stage != "prepare";
        if made {
            db.execute("insert into candidate values(?1,?2,?3,1,'base','head','preview',1,'layout.json',0)",params![c,p,a])?;
        }
        db.execute(
            "insert into operation values(?1,?2,?3,?4,?5,null,0)",
            params![a, p, t, made.then_some(&c), stage],
        )?;
        state(db, p, t, stage, "旧版记录")?;
        if delivered {
            for sql in [
                "insert into blob values(?1,?2,'local','old',1,'test',1)",
                "insert into baseline values(?1,?2,'layout','base','reproduced',?1)",
            ] {
                db.execute(sql, params![a, p])?;
            }
            for sql in [
                "insert into review values(?1,?2,?3,'audit','fixture-review',null,0,'running',1)",
                "insert into review_step select ?1,1,candidate_id,0 from candidate where project_id=?2 and candidate_id=?3",
                "update review set covered=1,model_proof='fixture',verdict='pass' where review_id=?1 and project_id=?2 and candidate_id=?3",
                "insert into test values(?1,?2,?3,?1,?1,null,'pass',?1)",
            ] {
                db.execute(sql, params![a, p, c])?;
            }
            db.execute(
                "insert into intent values(?1,?2,'merge',?3,'base','done')",
                params![a, r, c],
            )?;
            db.execute(
                "insert into merge_fact values(?1,?2,?3,'head',?4,null)",
                params![c, p, a, now()],
            )?;
            db.execute(
                "insert into delivery values(?1,?2,?3,'head',?1,null,?4)",
                params![a, p, c, r],
            )?;
            db.execute(
                "update lease set revoked_at=? where attempt_id=?",
                params![now(), a],
            )?;
        }
        db.execute(
            "update attempt set state=? where attempt_id=?",
            [attempt, &a],
        )?;
        db.execute("update task set status=? where task_id=?", [status, t])?;
        Ok(a)
    }

    #[test]
    fn legacy_samples_are_retired_without_touching_cards() -> Result<()> {
        let (root, _repo, mut app, current) = fixture()?;
        let p = current.p.clone();
        let mut old = Vec::new();
        for (stage, done) in [
            ("prepare", false),
            ("review", false),
            ("approve", false),
            ("isolated", false),
            ("held", true),
        ] {
            let title = json!({"title":format!("旧卡 {stage}"),"acceptance":"原验收"});
            let task = call(&mut app, &p, "create", title)?;
            let t = field(&task, "id", 64)?.to_owned();
            let a = legacy_sample(&app, &p, &t, stage, done)?;
            fs::create_dir(root.0.join(&a))?;
            old.push((t, a, done));
        }
        call(&mut app, &p, "note", json!({"text":"保留的讨论"}))?;
        let draft = json!({"mode":"note","text":"保留的草稿","rev":0});
        call(&mut app, &p, "saveDraft", draft)?;
        let before = call(&mut app, &p, "read", json!({}))?;
        let notes = |view: &V| {
            view["feed"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|e| e["type"] == "note")
                .cloned()
                .collect::<Vec<_>>()
        };
        assert_eq!(notes(&before).len(), 1);
        assert_eq!(reserved(&app.db, &p)?.0, 6 * COST);
        // 普通任务停在旧版分步许可。
        app.db.execute(
            "update operation set stage='permit' where attempt_id=?",
            [&current.a],
        )?;
        policy::earlier(&app.db)?;
        drop(app);
        let mut app = App::open(root.0.clone())?;
        let after = call(&mut app, &p, "read", json!({}))?;
        assert_eq!(notes(&after), notes(&before));
        assert_eq!(
            call(&mut app, &p, "draft", json!({"mode":"note"}))?["text"],
            "保留的草稿"
        );
        let cards = after["tasks"].as_array().unwrap();
        assert_eq!(cards.len(), 6);
        for (new, old) in cards.iter().zip(before["tasks"].as_array().unwrap()) {
            for name in ["id", "n", "rev", "title", "scope", "acceptance", "deps"] {
                assert_eq!(new[name], old[name], "{name}");
            }
        }
        assert!(jobs(&app.db)?.is_empty());
        assert_eq!(reserved(&app.db, &p)?, (0, 0));
        for (t, a, done) in &old {
            let card = cards.iter().find(|c| c["id"] == *t).unwrap();
            let proof = evidence(&app.db, &p, t)?;
            assert_eq!(proof[0]["attempt"], *a);
            assert_eq!(proof[0]["legacy"], true);
            assert!(root.0.join(a).is_dir());
            assert!(field(card, "detail", 512)?.contains("旧版布局样例"));
            let state = if *done {
                ("done", "delivered")
            } else {
                ("failed", "failed")
            };
            assert_eq!(
                (&card["stage"], &card["status"]),
                (&json!(state.0), &json!(state.1))
            );
            assert_eq!(card["delivery"], if *done { json!(a) } else { V::Null });
        }
        let card = cards.iter().find(|c| c["id"] == current.t).unwrap();
        assert_eq!(card["stage"], "failed");
        assert!(field(card, "detail", 512)?.contains("分步许可已移除"));
        // 再次启动不重复登记。
        let total = count(&app.db, "select count(*) from activity");
        drop(app);
        let mut app = App::open(root.0.clone())?;
        assert_eq!(count(&app.db, "select count(*) from activity"), total);
        // 结清后可重开，由普通任务流程重新交付。
        let task = json!(old[1].0);
        submit(&mut app, &p, "reopen", json!({"id":task,"rev":1}))?;
        let delivery = delivered(&mut app, &p, &task)?;
        let proof = evidence(&app.db, &p, &old[1].0)?;
        assert_eq!(proof[0]["delivery"], delivery);
        assert_eq!(proof[0]["legacy"], false);
        assert_eq!(proof[1]["legacy"], true);
        Ok(())
    }

    #[test]
    fn legacy_merged_candidate_and_rules_upgrade() -> Result<()> {
        for prior in execution::PRIOR {
            let (root, _repo, app, job) = fixture()?;
            let j = to_merge(&app, &job.a)?;
            app.db
                .execute("update intent set outcome='done' where intent_id=?", [&j.a])?;
            app.db.execute(
                "insert into merge_fact values(?1,?2,?3,?4,?5,null)",
                params![j.c, j.p, j.a, j.head, now()],
            )?;
            app.db.execute("update operation set stage='accept'", [])?;
            app.db
                .execute("update policy set integrity=?", [hash(prior)])?;
            assert!(policy::require(&app.db).is_err());
            drop(app);
            let app = App::open(root.0.clone())?;
            policy::require(&app.db)?;
            // 已合入却没有登记交付时不补造证据，保留现场等待核对。
            assert_eq!(
                app.db.query_row(
                    "select o.stage||'/'||t.status||'/'||a.state from operation o join task t on t.task_id=o.task join attempt a using(attempt_id)",
                    [],
                    |r| r.get::<_, String>(0)
                )?,
                "isolated/blocked/isolated"
            );
            assert_eq!(count(&app.db, "select count(*) from delivery"), 0);
            assert_eq!(reserved(&app.db, &j.p)?.1, COST);
        }
        Ok(())
    }
}

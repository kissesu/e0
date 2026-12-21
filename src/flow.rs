use super::*;
use board::{control, state};
pub const RULES: &str = "仅新建样例仓库内的 layout.json，禁止任意指令和真实项目写入";
#[derive(Debug, Clone)]
pub struct Job {
    cancelled: std::sync::Arc<std::sync::atomic::AtomicBool>,
    pub a: String,
    p: String,
    t: String,
    pub stage: String,
    risk: bool,
    c: String,
    pub base: String,
    pub head: String,
}
impl Job {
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
pub type Worker = (Job, thread::JoinHandle<std::result::Result<V, String>>);
fn jobs(db: &Db) -> Result<Vec<Job>> {
    let mut s=db.prepare("select o.attempt_id,o.project,o.task,o.stage,o.protected,coalesce(o.candidate,''),coalesce(c.base_ref,''),coalesce(c.head_ref,'') from operation o left join candidate c on c.candidate_id=o.candidate where o.stage not in ('done','failed','held') order by o.rowid")?;
    Ok(s.query_map([], |r| {
        Ok(Job {
            cancelled: Default::default(),
            a: r.get(0)?,
            p: r.get(1)?,
            t: r.get(2)?,
            stage: r.get(3)?,
            risk: r.get(4)?,
            c: r.get(5)?,
            base: r.get(6)?,
            head: r.get(7)?,
        })
    })?
    .collect::<rusqlite::Result<_>>()?)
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
    db.execute("delete from reservation where attempt_id=?", [&j.a])?;
    Ok(())
}
fn stop(db: &Db, j: &Job, why: &str) -> Result<()> {
    if j.stage == "verify" {
        db.execute("update intent set outcome='failed' where action='verify' and target=?1 and outcome='pending'",[&j.c])?;
        return next(
            db,
            j,
            "accept",
            &format!("尚未签收 · {why}。核对并恢复原样例主线后可重试"),
        );
    }
    if j.stage == "cleanup" {
        return next(db, j, "held", &format!("交付已保留 · 回收待核对 · {why}"));
    }
    if j.stage == "merge" {
        db.execute(
            "update intent set outcome='unknown' where intent_id=?",
            [&j.a],
        )?;
    }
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
    if impacted
        .iter()
        .any(|(_, state, stage)| state == "merging" || matches!(stage.as_str(), "held" | "cleanup"))
    {
        return Err("后继正合入、等待签收或回收，请先在原卡处理".into());
    }
    let active = jobs(db)?;
    for (t, status, _) in impacted {
        db.execute("update dependency set evidence_id=null,checked_rev=null,status='open' where project_id=? and task_id=?",params![p,t])?;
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
const AVAILABLE:&str="select t.project_id,t.task_id,t.head_rev,e.protected from task t join exercise e on t.task_id=e.task_id and t.project_id=e.project join control k using(project_id)
where k.control_rev=(select max(control_rev) from control where project_id=t.project_id) and k.paused=0 and t.status='ready'
and not exists(select 1 from dependency d join task parent on parent.project_id=d.project_id and parent.task_id=d.prerequisite_id where d.task_id=t.task_id and parent.status<>'delivered')
and not exists(select 1 from operation where task=t.task_id and stage not in ('failed','done','held'))";
fn claim(db: &Db, target: Option<(&str, &str)>, free: i64) -> Result<()> {
    let query = format!(
        "{AVAILABLE} and ((?1 is null and k.pilot_enabled=1) or (t.project_id=?1 and t.task_id=?2)) order by t.priority desc,t.rowid limit 1"
    );
    let hit = db
        .query_row(
            &query,
            params![target.map(|v| v.0), target.map(|v| v.1)],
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
        if target.is_some() {
            return Err("仅可启动无阻塞依赖的待办演练，请核对项目暂停与依赖".into());
        }
        return Ok(());
    };
    let reserved: i64 =
        db.query_row("select coalesce(sum(bytes),0) from reservation", [], |r| {
            r.get(0)
        })?;
    if free - reserved < 256 * 1024 * 1024 {
        return Err("可用磁盘不足，已停止派发".into());
    }
    if !db.query_row("select exists(select 1 from policy where policy_id='preview' and revision=1 and integrity=?1 and enabled=1)",[hash(RULES)],|r|r.get::<_,bool>(0))?{return Err("演练保护规则不完整".into())}
    let a = id();
    let ctl = control(db, &p)?.0;
    let receipt = system_receipt(db, &p, &t)?;
    let expires = now() + 1_800_000;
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
        "insert into reservation values(?1,?2,?1,'preview',?3,16777216,?4)",
        params![a, format!("setup-{a}"), p, expires],
    )?;
    db.execute(
        "insert into lease values(?1,?2,?1,1,'fixture','layout',?3,null)",
        params![a, p, expires],
    )?;
    db.execute(
        "insert into operation values(?1,?2,?3,null,'prepare',null,?4)",
        params![a, p, t, risk],
    )?;
    db.execute("update task set status='running' where task_id=?1", [&t])?;
    state(db, &p, &t, "prepare", "正在创建隔离工作树 · 本地布局演练")
}
fn use_decision(db: &Db, j: &Job, action: &str, r: &str) -> Result<()> {
    let digest = hash(format!("{}:{}:{}:{}", j.base, j.head, j.c, action));
    let d = format!("{action}-{}", j.a);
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
// 检查从授权到副作用之间的完整暂停历史，立即恢复也不能复活原许可。
fn permits_effect(db: &Db, j: &Job, action: &str) -> Result<bool> {
    Ok(db.query_row(
        "select exists(select 1 from lease where attempt_id=?1 and revoked_at is null and expires_at>?2)
         and exists(select 1 from policy where policy_id='preview' and revision=1 and integrity=?3 and enabled=1)
         and (?4=0 or exists(
           select 1 from decision d join decision_use u using(decision_id)
           where d.candidate_id=?5 and d.attempt_id=?1 and d.action=?6 and d.revoked_at is null and d.expiry>?2
           and not exists(select 1 from control k where k.project_id=d.project_id
                and k.control_rev>d.control_rev and k.paused=1)))",
        params![j.a,now(),hash(RULES),j.risk,j.c,action],|r|r.get(0))?)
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
    next(db, j, "merge", "测试通过，正在核对样例主线并快进")
}
pub fn command(db: &Db, p: &str, cmd: &str, b: &V, receipt: &str, free: i64) -> Result<()> {
    let t = field(b, "id", 60)?;
    if cmd == "run" {
        return claim(db, Some((p, t)), free);
    }
    if cmd == "retryCleanup" {
        let a = field(b, "attempt", 64)?;
        let n = db.execute("update operation set stage='cleanup' where project=?1 and task=?2 and attempt_id=?3 and stage='held' and exists(select 1 from delivery where delivery_id=?3 and project_id=?1)",params![p,t,a])?;
        if n != 1 {
            return Err("回收记录已变化".into());
        }
        return state(db, p, t, "cleanup", "已交付，正在重新核对工作树");
    }
    let j = jobs(db)?
        .into_iter()
        .find(|j| j.p == p && j.t == t && b["attempt"] == j.a)
        .ok_or("本次执行已变化")?;
    if cmd == "cancel" && !matches!(j.stage.as_str(), "merge" | "cleanup" | "accept" | "verify") {
        return stop(db, &j, "已取消本次演练，现场保留");
    }
    if b["candidate"] != j.c || control(db, p)?.2 {
        return Err("候选已变化或项目已暂停".into());
    }
    match (cmd, j.stage.as_str()) {
        ("reject", "permit" | "approve") => stop(db, &j, "已退回，可重新打开修订"),
        ("permit", "permit") => {
            use_decision(db, &j, "test", receipt)?;
            next(db, &j, "test", "已单独允许测试，尚未批准合入")
        }
        ("mergeOnly", "approve") => {
            use_decision(db, &j, "merge", receipt)?;
            merge_intent(db, &j, receipt)
        }
        ("accept", "accept") => {
            db.execute(
                "insert into intent values(?1,?2,'verify',?3,?4,'pending')",
                params![id(), receipt, j.c, control(db, p)?.0.to_string()],
            )?;
            next(db, &j, "verify", "签收前正在核对样例主线与原交付证据")
        }
        ("approve", "approve") => {
            use_decision(db, &j, "merge", receipt)?;
            use_decision(db, &j, "accept", receipt)?;
            merge_intent(db, &j, receipt)
        }
        _ => Err("操作与当前阶段不符".into()),
    }
}
fn apply(db: &Db, j: &Job, r: &V, build: &str) -> Result<()> {
    let (p, t, a, c) = (&j.p, &j.t, &j.a, &j.c);
    match j.stage.as_str() {
        "prepare" => {
            let cid = id();
            let base = field(r, "base", 64)?;
            let head = field(r, "head", 64)?;
            db.execute(
                "update intent set outcome='done' where intent_id=?",
                [format!("setup-{a}")],
            )?;
            db.execute(
                "insert into workspace values(?1,?2,?1,?1,?1,?3,?1,'active')",
                params![a, p, base],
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
            db.execute(
                "insert into review_step values(?1,1,?2,?3)",
                params![a, j.head, now()],
            )?;
            if j.risk {
                db.execute(
                    "insert into review_issue values(?1,1,'layout.json','模拟保护','fixture',null)",
                    [a],
                )?;
            }
            db.execute("update review set model_proof='本地规则演练',covered=1,verdict=?1 where review_id=?2",params![if j.risk{"owner"}else{"pass"},a])?;
            if j.risk {
                next(db, j, "permit", "复核完成 1/1 · 保护样例需单独允许测试")
            } else {
                next(db, j, "test", "复核完成 1/1 · 正在比较遮挡前后坐标")
            }
        }
        "test" => {
            db.execute(
                "insert into blob values(?1,?2,'audit',?3,?4,'fixture',1)",
                params![a, p, hash(r.to_string()), r.to_string().len()],
            )?;
            db.execute(
                "update operation set result=?1 where attempt_id=?2",
                params![r.to_string(), a],
            )?;
            db.execute(
                "insert into baseline values(?1,?2,'layout',?3,'reproduced',?1)",
                params![a, p, j.base],
            )?;
            db.execute(
                "insert into test values(?1,?2,?3,?1,?1,?4,'pass',?1)",
                params![a, p, c, j.risk.then(|| format!("test-{a}"))],
            )?;
            if j.risk {
                next(db, j, "approve", "测试通过 · 仅等待批准样例合入与签收")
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
            db.execute("update intent set outcome='done' where intent_id=?", [a])?;
            db.execute(
                "insert into merge_fact values(?1,?2,?3,?4,?5,?6)",
                params![c, p, a, j.head, now(), j.risk.then(|| format!("merge-{a}"))],
            )?;
            if j.risk && !db.query_row("select exists(select 1 from decision_use where action='accept' and candidate_id=?1 and receipt_id=?2)",params![c,receipt],|r|r.get::<_,bool>(0))? {
                return next(db,j,"accept","样例已合入，尚未签收。后继任务仍在等待，签收后再回收。");
            }
            deliver(db, j, r, build, &receipt)
        }
        "verify" => {
            let (receipt,rev):(String,String)=db.query_row("select receipt_id,expected_state from intent where action='verify' and target=? and outcome='pending'",[c],|r|Ok((r.get(0)?,r.get(1)?)))?;
            let (current, _, paused) = control(db, p)?;
            if paused || rev != current.to_string() {
                return stop(db, j, "控制状态已变化");
            }
            // 只为这次主动签收续期，原候选和原写者必须仍一致。
            let n=db.execute("update lease set expires_at=?1 where attempt_id=?2 and revoked_at is null and writer_epoch=1",params![now()+60000,a])?;
            if n != 1 {
                return stop(db, j, "写者已交还");
            }
            use_decision(db, j, "accept", &receipt)?;
            db.execute(
                "update intent set outcome='done' where receipt_id=?1 and action='verify'",
                [&receipt],
            )?;
            deliver(db, j, r, build, &receipt)
        }
        "cleanup" => {
            db.execute(
                "update workspace set state='released' where workspace_id=?",
                [a],
            )?;
            next(
                db,
                j,
                "done",
                &format!("布局演练通过 · 已回收工作树 · {}", &j.head[..10]),
            )
        }
        _ => Err("未知阶段".into()),
    }
}
impl App {
    pub fn recover_jobs(&mut self) -> Result<()> {
        for j in jobs(&self.db)? {
            if j.stage == "verify" {
                let tx = self.db.transaction()?;
                stop(&tx, &j, "服务重启，未完成核对")?;
                tx.commit()?;
            } else if j.stage == "cleanup" && control(&self.db, &j.p)?.2 {
                continue;
            } else if matches!(j.stage.as_str(), "merge" | "cleanup") {
                let result = workspace::run(&self.root, &j, true);
                let tx = self.db.transaction()?;
                match result {
                    Ok(v) => apply(&tx, &j, &v, &self.build)?,
                    Err(e) => stop(&tx, &j, &e.to_string())?,
                }
                tx.commit()?;
            } else if !matches!(j.stage.as_str(), "permit" | "approve" | "accept") {
                let tx = self.db.transaction()?;
                stop(&tx, &j, "服务已重启，保留未交付工作区，可重开")?;
                tx.commit()?;
            }
        }
        Ok(())
    }
    pub fn tick(&mut self) -> Result<()> {
        if self.worker.as_ref().is_some_and(|(_, h)| h.is_finished()) {
            let (j, h) = self.worker.take().unwrap();
            let result = h.join().unwrap_or_else(|_| Err("执行线程退出".into()));
            let tx = self.db.transaction()?;
            if jobs(&tx)?.iter().any(|k| k.a == j.a && k.stage == j.stage) {
                match result {
                    Ok(v) => apply(&tx, &j, &v, &self.build)?,
                    Err(e) => stop(&tx, &j, &e)?,
                }
            }
            tx.commit()?;
        }
        let tx = self.db.transaction()?;
        board::observe(&tx)?;
        if self.worker.is_none() {
            let mut selected = None;
            for j in jobs(&tx)? {
                let paused = control(&tx, &j.p)?.2;
                if j.stage == "merge" {
                    let valid = permits_effect(&tx, &j, "merge")?;
                    if !valid || paused {
                        stop(&tx, &j, "合入条件已变化，未启动快进，请重新打开修订")?;
                        continue;
                    }
                }
                if j.stage == "test" && j.risk && !permits_effect(&tx, &j, "test")? {
                    stop(&tx, &j, "原测试许可已过期、撤销或被暂停，需重开修订")?;
                    continue;
                }
                if paused || j.stage == "accept" {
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
                selected = Some(j);
                break;
            }
            if selected.is_none() && tx.query_row("select exists(select 1 from control c where pilot_enabled=1 and paused=0 and control_rev=(select max(control_rev) from control where project_id=c.project_id))",[],|r|r.get::<_,bool>(0))?{
 claim(&tx,None,workspace::free(&self.root)?)?;
 }
            tx.commit()?;
            if let Some(j) = selected {
                let root = self.root.clone();
                let run = j.clone();
                self.worker = Some((
                    j,
                    thread::spawn(move || {
                        workspace::run(&root, &run, false).map_err(|e| e.to_string())
                    }),
                ))
            }
        } else {
            tx.commit()?
        }
        Ok(())
    }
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
            j.risk.then(|| format!("accept-{a}")),
            receipt
        ],
    )?;
    db.execute("update task set status='delivered' where task_id=?", [t])?;
    db.execute(
        "update dependency set status='verified',evidence_id=?1 where prerequisite_id=?2",
        params![a, t],
    )?;
    db.execute("insert into verification select ?1,?2,finding_id,?1,?3,'布局样例已复验','pass' from finding where task_id=?4",params![a,p,build,t])?;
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
      'tested',x.result,'layout',json(o.result),'merged',m.actual_ref,'delivery',d.delivery_id,
      'released',w.state='released','verification',v.observation,
      'actions',(select json_group_array(u.action) from decision_use u where u.candidate_id=c.candidate_id))
      from operation o join attempt a using(attempt_id)
      left join candidate c on c.candidate_id=o.candidate
      left join review r using(candidate_id)
      left join test x using(candidate_id)
      left join merge_fact m using(candidate_id)
      left join delivery d using(candidate_id)
      left join verification v using(delivery_id)
      left join workspace w using(attempt_id)
      where o.project=?1 and o.task=?2 order by o.rowid desc limit 24",params![p,t])
}

#[cfg(test)]
mod confirmation_tests {
    use super::*;

    struct Temp(PathBuf);
    impl Drop for Temp {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).unwrap();
        }
    }

    #[test]
    fn queued_question_and_forget_require_confirmation_without_starting_workers() -> Result<()> {
        let root = Temp(env::temp_dir().join(format!("rota-v2-test-{}", id())));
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

    #[test]
    fn protected_candidate_requires_fresh_single_use_confirmation() -> Result<()> {
        let root = Temp(env::temp_dir().join(format!("rota-v2-test-{}", id())));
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
                &json!({"base":"base","head":"head"}),
                &app.build,
            )
        };
        advance(&app)?;
        advance(&app)?;
        let j = jobs(&app.db)?.remove(0);
        let body = json!({"id":task,"attempt":j.a,"candidate":j.c,"rev":1});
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
        let approved = authorize(&mut app, command("approve", body))?;
        app.call(&approved)?;
        assert!(app.call(&approved).is_err());
        assert_eq!(jobs(&app.db)?[0].stage, "merge");
        Ok(())
    }
}

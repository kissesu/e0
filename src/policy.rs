// 两个供应商共用同一个只读文字通道。模型和工具名称本身不授予权限。
use super::*;
pub mod redact;

pub fn intact(db: &Db) -> Result<bool> {
    Ok(db.query_row(
        "select exists(select 1 from policy where policy_id='ordinary' and revision=1
        and source='built-in' and protected_scope='临时文本' and enabled=1 and integrity=?1)
        and exists(select 1 from actor where actor_id='local' and channel='desktop' and origin='owner' and verified_at is not null)
        and not exists(select 1 from policy where policy_id='ordinary' and revision<>1)",
        [hash(flow::execution::RULE)],
        |r| r.get(0),
    )?)
}

// 只装过演练策略的早期实例沿用的内置规则。这条记录保留，只用来判断能否补写现行策略。
const EARLIER: &str = "仅新建样例仓库内的 layout.json，禁止任意指令和真实项目写入";

// 打开实例时换成现行内置规则。停用、来源不同或摘要未知的记录保持原样，由 require 拒绝。
pub fn settle(db: &Db) -> Result<()> {
    for prior in flow::execution::PRIOR {
        db.execute(
            "update policy set integrity=? where policy_id='ordinary' and revision=1 and source='built-in' and enabled=1 and integrity=?",
            [flow::execution::RULE, prior].map(hash),
        )?;
    }
    db.execute(
        "insert into policy select 'ordinary',1,'built-in','临时文本',?1,1 where not exists(select 1 from policy where policy_id='ordinary')
        and exists(select 1 from policy where policy_id='preview' and revision=1 and source='built-in'
            and protected_scope='仅演练仓库' and enabled=1 and integrity=?2)
        and not exists(select 1 from policy where policy_id='preview' and revision<>1)",
        [flow::execution::RULE, EARLIER].map(hash),
    )?;
    Ok(())
}
// 还原早期实例的策略记录。
#[cfg(test)]
pub fn earlier(db: &Db) -> Result<()> {
    db.execute("delete from policy where policy_id<>'preview'", [])?;
    db.execute(
        "insert into policy values('preview',1,'built-in','仅演练仓库',?,1)
        on conflict do update set integrity=excluded.integrity",
        [hash(EARLIER)],
    )?;
    Ok(())
}

pub fn require(db: &Db) -> Result<()> {
    if !intact(db)? {
        return Err("保护策略缺失、停用或版本不符，请核对内置策略后重试".into());
    }
    Ok(())
}

fn target(db: &Db, key: &str) -> Result<(String, String, String)> {
    db.query_row(
        "select a.project,coalesce(a.task_id,a.project),a.revision,m.revision,b.provider,b.requested,a.question,q.request_id,m.receipt_id
        from analysis_run a join model b on b.binding_id=a.id
        join session s on s.binding_id=b.binding_id and s.session_id=a.id and s.project_id=a.project
            and s.controller='local' and s.recipient=b.provider and b.role='analysis'
        join message m on m.message_id=a.id and m.project_id=a.project and m.turn_id=a.id
        join request q on q.receipt_id=m.receipt_id and q.scope=a.project and q.actor_id='local'
        left join task t on t.task_id=a.task_id and t.project_id=a.project and t.head_rev=a.revision
        where a.id=? and (t.task_id is not null or (a.task_id is null and a.revision=0 and q.target='ask'))
            and b.provider in ('claude','codex') and m.recall_mode='skip'",
        [key],
        |r| {
            let p: String = r.get(0)?;
            let rev: i64 = r.get(3)?;
            let digest = hash(
                json!([
                    "analysis",
                    key,
                    p,
                    r.get::<_, String>(1)?,
                    r.get::<_, i64>(2)?,
                    rev,
                    r.get::<_, String>(4)?,
                    r.get::<_, String>(5)?,
                    r.get::<_, String>(6)?,
                    r.get::<_, String>(7)?,
                    r.get::<_, String>(8)?
                ])
                .to_string(),
            );
            Ok((p, format!("{key}:{rev}"), digest))
        },
    )
    .optional()?
    .ok_or_else(|| "任务修订或模型范围已变化，请取回问题重新核对".into())
}

pub fn authorize(db: &Db, key: &str, receipt: &str) -> Result<()> {
    require(db)?;
    let (p, d, digest) = target(db, key)?;
    let expiry = now() + 180_000;
    db.execute(
        "insert into decision values(?1,'local',?2,'analysis',?3,null,null,?4,null,null,?5,1,null)",
        params![d, p, digest, board::control(db, &p)?.0, expiry],
    )?;
    db.execute("insert into [grant] values(?1,'local',?2,'actor','local',null,null,?3,'analysis',?4,'text',?5,null)",
        params![receipt,p,d,key,expiry])?;
    Ok(())
}

pub fn revoke(db: &Db, key: &str) -> Result<()> {
    db.execute("update [grant] set revoked_at=? where target=? and action='analysis' and revoked_at is null",params![now(),key])?;
    Ok(())
}

// 仅排队转发送时消费一次。启动、交接和收录输出时必须仍是同一份获准正文。
pub fn check(db: &Db, key: &str, stage: &str, expected: Option<&str>) -> Result<String> {
    require(db)?;
    let (p, d, digest) = target(db, key)?;
    let receipt:Option<String>=db.query_row("select g.grant_id from decision d
        join [grant] g using(project_id,decision_id) join request q on q.receipt_id=g.grant_id
        join analysis_run a on a.id=g.target and a.project=g.project_id
        join control c on c.project_id=d.project_id and c.control_rev=d.control_rev
        where d.decision_id=?1 and d.project_id=?2 and d.target_digest=?3 and d.action='analysis'
        and d.actor_id='local' and d.revoked_at is null and d.expiry>?4 and d.uses=1
        and g.actor_id='local' and g.subject_kind='actor' and g.subject_actor='local'
        and g.target=?5 and g.action=d.action and g.scope='text' and g.revoked_at is null and g.expires_at>?4
        and q.scope=d.project_id and q.actor_id='local' and (q.target in ('ask','reviseQuestion') or (q.target='reviewTask' and exists(select 1 from review r join operation o on o.attempt_id=r.review_id and o.candidate=r.candidate_id join lease l using(attempt_id) where r.binding_id=a.id and r.verdict='running' and o.stage='checking' and l.revoked_at is null and l.expires_at>?4)))
        and a.status=?6 and c.paused=0 and c.control_rev=(select max(control_rev) from control where project_id=?2)
        and (?6='queued' or exists(select 1 from decision_use u where u.decision_id=?1 and u.receipt_id=g.grant_id))",
        params![d,p,digest,now(),key,stage],|r|r.get(0)).optional()?;
    let receipt = receipt.ok_or("许可已撤销、到期或控制状态改变，请核对后取回问题")?;
    if stage == "queued" && expected.is_none() {
        db.execute(
            "insert into decision_use values(?1,1,?2,?3,'analysis',null,?4,?5)",
            params![d, receipt, p, digest, now()],
        )?;
    } else if expected != Some(&digest) || !matches!(stage, "sending" | "accepted" | "waiting") {
        return Err("问题或许可已变化".into());
    }
    Ok(digest)
}

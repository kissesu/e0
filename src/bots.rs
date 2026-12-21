use super::*;
use board::emit;

pub fn list(db: &Db, p: &str) -> Result<V> {
    let mut bots=rows(db,
        "select json_object('id',b.bot_id,'name',b.name,'purpose',r.purpose,
          'active',l.bot_ctl_ref is not null,'context',c.bot_ctl_ref,'bound',x.scope_rev is not null,
          'model',m.requested,'provider',m.provider)
         from bot b join bot_revision r on r.bot_id=b.bot_id and r.revision=b.head_rev
         left join bot_project x on x.bot_id=b.bot_id and x.project_id=?1 and x.state='active'
         left join live_bot_context l on l.project_id=x.project_id and l.bot_id=x.bot_id and l.scope_rev=x.scope_rev
         left join bot_context c on c.project_id=x.project_id and c.bot_id=x.bot_id and c.scope_rev=x.scope_rev
           and c.control_rev=(select max(control_rev) from bot_control where project_id=x.project_id and bot_id=x.bot_id and scope_rev=x.scope_rev)
         left join model m on m.binding_id=json_array(?1,b.bot_id,x.scope_rev) and m.role='planner'
         where b.state='enabled' order by b.created_at",[p])?;
    for bot in bots.as_array_mut().ok_or("Bot 列表格式错误")? {
        bot["skill"] = json!(match bot["context"].as_str() {
            Some(ctx) => allowed(db, p, ctx)?,
            None => false,
        });
    }
    Ok(bots)
}

fn allowed(db: &Db, p: &str, ctx: &str) -> Result<bool> {
    Ok(db.prepare("select 1 from live_bot_context l
        join [grant] g using(project_id,bot_id,scope_rev)
        join decision d using(project_id,decision_id,bot_ctl_ref)
        join skill s on s.skill_id='acceptance' and s.version=1 and s.enabled=1 and s.required_scope=g.scope
        where l.project_id=?1 and l.bot_ctl_ref=?2 and g.action='check' and g.target='acceptance:1'
        and d.action='grant' and d.target_digest=g.grant_id and g.revoked_at is null and d.revoked_at is null
        and g.expires_at>?3 and d.expiry>?3")?.exists(params![p,ctx,now()])?)
}

pub fn command(db: &Db, p: &str, cmd: &str, b: &V) -> Result<()> {
    let bot = field(b, "bot", 64)?;
    let ctx = field(b, "context", 64)?;
    // 本人可在暂停期间交还责任，不借此恢复 Bot。
    let release = cmd == "role" && b["role"] == "none";
    let (scope,revision,name):(i64,i64,String)=db.query_row(
        "select scope_rev,bot_rev,name from bot_context c join bot_project using(project_id,bot_id,scope_rev)
         join bot using(bot_id) where project_id=?1 and bot_id=?2 and bot_ctl_ref=?3
         and (exists(select 1 from live_bot_context where bot_ctl_ref=?3) or
              (?4 and c.control_rev=(select max(control_rev) from bot_control where project_id=?1 and bot_id=?2 and scope_rev=c.scope_rev)))",
        params![p,bot,ctx,release],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).optional()?.ok_or("Bot 绑定已变化或暂停")?;
    match cmd {
        "botModel" => {
            let (provider, model) = analysis::selection(b)?;
            db.execute("insert into model values(json_array(?1,?2,?3),'planner',?4,null,?5,null)
                on conflict(binding_id) do update set requested=excluded.requested,provider=excluded.provider",
                params![p,bot,scope,model,provider])?;
            emit(
                db,
                p,
                "bot",
                bot,
                &format!("{name} · 规划模型设置为 {provider} / {model}，未调用"),
            )
        }
        "skill" => {
            let enable = b["enabled"].as_bool().ok_or("开关无效")?;
            db.execute("update [grant] set revoked_at=?4 where project_id=?1 and bot_id=?2 and scope_rev=?3
                and action='check' and target='acceptance:1' and revoked_at is null",params![p,bot,scope,now()])?;
            if enable {
                db.execute("insert or ignore into skill values('acceptance',1,'检查验收条件是否填写','task.acceptance',1)",[])?;
                let grant = id();
                let decision = id();
                let expiry = now() + 86_400_000;
                db.execute("insert into decision(decision_id,actor_id,project_id,action,target_digest,bot_ctl_ref,expiry,uses)
                    values(?1,'local',?2,'grant',?3,?4,?5,1)",params![decision,p,grant,ctx,expiry])?;
                db.execute("insert into [grant] values(?1,'local',?2,'bot',null,?3,?4,?5,'check','acceptance:1','task.acceptance',?6,null)",
                    params![grant,p,bot,scope,decision,expiry])?;
                if !allowed(db, p, ctx)? {
                    return Err("技能不可用".into());
                }
            }
            let state = if enable {
                "已授权 24 小时"
            } else {
                "已撤销"
            };
            emit(
                db,
                p,
                "bot",
                bot,
                &format!("{name} · 验收条件检查 v1 {state}"),
            )
        }
        _ => {
            let t = field(b, "id", 64)?;
            let rev = b["rev"].as_i64().ok_or("缺少任务修订")?;
            if cmd == "checkAcceptance" && !allowed(db, p, ctx)? {
                return Err("未授权验收检查".into());
            }
            let acceptance: String = db
                .query_row(
                    "select acceptance from task join revision using(project_id,task_id)
                where project_id=?1 and task_id=?2 and revision=head_rev and head_rev=?3",
                    params![p, t, rev],
                    |r| r.get(0),
                )
                .optional()?
                .ok_or("任务修订已变化")?;
            if cmd == "checkAcceptance" {
                let result = if acceptance.trim().is_empty() {
                    "尚未填写"
                } else {
                    "已填写，内容待人工核对"
                };
                return emit(
                    db,
                    p,
                    "check",
                    t,
                    &format!("{name} · 本地检查 v1 · 第 {rev} 版验收条件{result}"),
                );
            }
            let role = field(b, "role", 10)?;
            let label = match role {
                "lead" => "主责",
                "assist" => "协作",
                "none" => "解除责任",
                _ => return Err("责任类型无效".into()),
            };
            db.execute("update bot_role set state='ended' where project_id=?1 and task_id=?2 and revision=?3
                and state='active' and (bot_id=?4 or (role='lead' and ?5='lead'))",params![p,t,rev,bot,role])?;
            if role != "none" {
                db.execute("insert into bot_role select ?1,?2,?3,?4,coalesce(max(role_rev),0)+1,?5,?6,?7,'active'
                    from bot_role where project_id=?1 and task_id=?2 and revision=?3 and bot_id=?4",
                    params![p,t,rev,bot,revision,scope,role])?;
            }
            emit(db, p, "role", t, &format!("第 {rev} 版 · {name} · {label}"))
        }
    }
}

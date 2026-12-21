use super::*;
pub fn emit(db: &Db, p: &str, kind: &str, subject: &str, text: &str) -> Result<()> {
    let seq: i64 = db.query_row(
        "select coalesce(max(seq),0)+1 from activity where project=?",
        [p],
        |r| r.get(0),
    )?;
    db.execute("insert into event select instance_id,'project',?1,?2,epoch,?3,?2,?4,null,null from instance order by epoch desc limit 1",params![p,seq,subject,kind])?;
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
    db.execute("insert into progress values(?1,?2,?3,?4,?5) on conflict(task_id) do update set stage=excluded.stage,detail=excluded.detail,changed=excluded.changed",params![t,p,stage,text,now()])?;
    emit(db, p, stage, t, text)
}
pub fn control(db: &Db, p: &str) -> Result<(i64, bool, bool)> {
    Ok(db.query_row("select control_rev,pilot_enabled,paused from control where project_id=? order by control_rev desc limit 1",[p],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?)))?)
}
pub fn snapshot(db: &Db, p: &str, b: &V) -> Result<V> {
    let cursor: i64 = db.query_row(
        "select coalesce(max(seq),0) from activity where project=?",
        [p],
        |r| r.get(0),
    )?;
    let since = b["after"].as_i64().unwrap_or(-1);
    if since == cursor {
        return Ok(json!({"cursor":cursor,"unchanged":true}));
    }
    let start = if since < 0 || since > cursor || cursor - since > 100 {
        0
    } else {
        since
    };
    let feed = rows(
        db,
        "select json_object('id',seq,'type',kind,'target',subject,'text',summary,'time',created) from activity where project=?1 and seq>?2 order by seq desc limit 100",
        params![p, start],
    )?;
    if start > 0
        && feed.as_array().is_some_and(|items| {
            items
                .iter()
                .all(|x| matches!(x["type"].as_str(), Some("delta" | "analysis" | "note")))
        })
    {
        return Ok(json!({"project":p,"cursor":cursor,"feed":feed,"partial":true}));
    }
    let (rev, pilot, paused) = control(db, p)?;
    let tasks = rows(
        db,
        "select json_object('id',t.task_id,'n',display_no,'rev',head_rev,'title',title,'scope',scope,'acceptance',acceptance,'priority',priority,'status',status,'stage',stage,'detail',detail,'changed',changed,'bot',source_id,'parent',(select parent_id from task_group where task_id=t.task_id and project_id=t.project_id),'deps',(select json_group_array(prerequisite_id) from dependency d where d.project_id=t.project_id and d.task_id=t.task_id),'attempt',(select attempt_id from operation o where o.task=t.task_id and stage not in ('failed','done') limit 1),'exercise',(select protected from exercise e where e.task_id=t.task_id),'candidate',(select candidate from operation o where o.task=t.task_id and o.stage not in ('done','failed') limit 1)) from task t join revision r using(project_id,task_id) join progress g on g.task_id=t.task_id where t.project_id=?1 and head_rev=revision and (?2=0 or exists(select 1 from activity x where x.project=?1 and x.seq>?2 and x.subject=t.task_id)) order by priority desc,display_no",
        params![p, start],
    )?;
    let proposals = rows(
        db,
        "select json_object('id',p.proposal_id,'title',s.title,'goal',g.label,'sample',json(g.fixture),'reason',f.impact,'bot',(select name from bot where bot_id=p.bot_id)) from proposal p join proposal_state s using(proposal_id) join finding f using(finding_id) join project_goal g on g.goal_id=p.goal_id where p.project_id=? and s.state='open'",
        [p],
    )?;
    let goals = rows(
        db,
        "select json_object('id',goal_id,'name',label) from project_goal where project=?",
        [p],
    )?;
    let bots = rows(
        db,
        "select json_object('id',b.bot_id,'name',b.name,'active',exists(select 1 from live_bot_context l where l.bot_id=b.bot_id and l.project_id=?1),'bound',exists(select 1 from bot_project x where x.bot_id=b.bot_id and x.project_id=?1)) from bot b where b.state='enabled' order by b.created_at",
        [p],
    )?;
    let bot = db.query_row(
        "select exists(select 1 from live_bot_context where project_id=? and bot_id='general')",
        [p],
        |r| r.get::<_, bool>(0),
    )?;
    let memories = rows(
        db,
        "select json_object('id',m.memory_id,'text',content) from preferences m join current_memory using(memory_id) where project=? order by created desc",
        [p],
    )?;
    let profile:String=db.query_row("select json_object('provider',provider,'model',model,'rev',revision) from profile where project=?",[p],|r|r.get(0))?;
    let profile: V = serde_json::from_str(&profile)?;
    Ok(
        json!({"profile":profile,"project":p,"reset":start==0,"cursor":cursor,"feed":feed,"tasks":tasks,"proposals":proposals,"goals":goals,"bot":bot,"bots":bots,"memories":memories,"rev":rev,"pilot":pilot,"paused":paused}),
    )
}
pub fn draft(db: &Db, p: &str, cmd: &str, b: &V) -> Result<V> {
    let mode = field(b, "mode", 48)?;
    if !["task", "note", "goal", "remember"].contains(&mode)
        && mode
            .strip_prefix("ask-")
            .is_none_or(|k| uuid::Uuid::parse_str(k).is_err())
    {
        return Err("输入模式无效".into());
    }
    let (text,rev)=db.query_row("select text,revision from draft where project_id=?1 and mode=?2 and owner_id='local' and target_id='board'",params![p,mode],|r|Ok((r.get::<_,String>(0)?,r.get::<_,i64>(1)?))).optional()?.unwrap_or_default();
    if cmd == "draft" {
        return Ok(json!({"text":text,"rev":rev}));
    }
    if b["rev"] != rev {
        return Err("另一窗口已更改草稿".into());
    }
    let s = b["text"]
        .as_str()
        .filter(|s| s.len() <= 32000)
        .ok_or("草稿过长")?;
    db.execute("insert into draft values('local',?1,?2,'board',?3,'[]',?4,?5) on conflict do update set text=excluded.text,revision=excluded.revision,updated_at=excluded.updated_at",params![p,mode,s,rev+1,now()])?;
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
                "insert into dependency values(?,?,?,null,'open',null)",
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
    if b["exercise"] == true {
        db.execute(
            "insert into exercise values(?1,?2,?3)",
            params![t, p, b["protected"] == true],
        )?;
    }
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
            emit(db, &key, "project", &key, "项目已建立，自动驾驶已关闭")?;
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
                &format!("任务分析默认使用 {provider} · {model}，已排队的消息保持原模型"),
            )?;
        }
        "reviseQuestion" => analysis::revise(db, p, b, receipt)?,
        "ask" => result = analysis::enqueue(db, p, b, receipt)?,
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
            state(db, p, t, "pending", "修订已保存，确认后可列为待办")?;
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
            state(db, p, t, "ready", "已列为待办，派发前将核对依赖")?;
        }
        "note" => {
            let note = id();
            let text = field(b, "text", 4096)?;
            db.execute(
                "insert into note values(?1,?2,?3,?4)",
                params![note, p, text, now()],
            )?;
            emit(db, p, "note", &note, text)?;
        }
        "pilot" | "pause" => {
            let (rev, mut pilot, mut paused) = control(db, p)?;
            let flag = b["enabled"].as_bool().ok_or("开关无效")?;
            if (cmd != "pilot" || flag) && b["rev"] != rev {
                return Err("控制状态已变化".into());
            }
            if cmd == "pilot" {
                pilot = flag
            } else {
                paused = flag
            }
            db.execute(
                "insert into control values(?1,?2,?3,?4,'local')",
                params![p, rev + 1, pilot, paused],
            )?;
            emit(
                db,
                p,
                "control",
                p,
                if paused {
                    "项目已暂停，停止新派发"
                } else if pilot {
                    "自动驾驶已开启 · 仅隔离演练"
                } else {
                    "已停派，执行中的任务单独处理"
                },
            )?;
        }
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
            let fixture = if b["layout"] == true {
                Some(workspace::inspect_fixture()?.to_string())
            } else {
                None
            };
            let g = id();
            if db.query_row(
                "select exists(select 1 from project_goal where project=?1 and label=?2)",
                params![p, title],
                |r| r.get::<_, bool>(0),
            )? {
                return Err("项目已跟踪这个目标".into());
            }
            db.execute(
                "insert into goal values(?1,?2,1,?4,1,?3,'local',null,'confirmed')",
                params![p, g, receipt, bot],
            )?;
            db.execute(
                "insert into project_goal values(?1,?2,1,?3,?4)",
                params![p, g, title, fixture],
            )?;
            emit(db, p, "goal", &g, &format!("已确认目标 · {title}"))?;
        }
        "adopt" | "dismiss" => {
            let key = field(b, "id", 64)?;
            let (title,goal,finding):(String,String,String)=db.query_row("select s.title,p.goal_id,p.finding_id from proposal p join proposal_state s using(proposal_id) where p.project_id=?1 and p.proposal_id=?2 and s.state='open'",params![p,key],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?)))?;
            if cmd == "adopt" {
                if control(db,p)?.2 || !db.query_row("select exists(select 1 from proposal q join live_bot_context l using(project_id,bot_id,scope_rev) join goal g using(project_id,goal_id,bot_id) where q.proposal_id=?1 and q.project_id=?2 and g.revision=q.goal_rev and g.state='confirmed')",params![key,p],|r|r.get::<_,bool>(0))?{
                    return Err("项目、目标或 Bot 已暂停，请恢复后重新核对".into());
                }
                if db.query_row("select exists(select 1 from task t join revision r using(project_id,task_id) where t.project_id=?1 and t.head_rev=r.revision and (r.title=?2 or r.goal_id=?3))",params![p,title,goal],|r|r.get::<_,bool>(0))?{
                    return Err("已有同名任务或关联任务，可忽略旧提案".into());
                }
                let d = id();
                db.execute("insert into decision(decision_id,actor_id,project_id,action,target_digest,expiry,uses) values(?1,'local',?2,'adopt',?3,?4,1)",params![d,p,key,now()+60000])?;
                db.execute(
                    "insert into decision_use values(?1,1,?2,?3,'adopt',null,?4,?5)",
                    params![d, receipt, p, key, now()],
                )?;
                let t = create(
                    db,
                    p,
                    &json!({"title":title,"acceptance":"按原目标复查","exercise":b["exercise"],"protected":b["protected"]}),
                    Some(key),
                    Some(&goal),
                )?;
                db.execute("update proposal set adopter='local',task_id=?1,decision_id=?2,consumed_at=?3 where proposal_id=?4",params![t,d,now(),key])?;
                db.execute(
                    "update finding set task_id=?1,status='linked' where finding_id=?2",
                    params![t, finding],
                )?;
                result["id"] = json!(t);
            } else {
                emit(db, p, "dismiss", key, "已忽略提案")?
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
        "remember" => memory::remember(db, p, field(b, "text", 1024)?)?,
        "forget" => emit(db, p, "forget", p, "偏好已遗忘，后续不再引用")?,
        "run" | "mergeOnly" | "retryCleanup" | "accept" | "cancel" | "permit" | "approve"
        | "reject" => flow::command(db, p, cmd, b, receipt, free)?,
        _ => return Err("不支持此命令".into()),
    }
    Ok(result)
}
pub fn observe(db: &Db) -> Result<()> {
    let goal:Option<(String,String,String,String,String)>=db.query_row("select g.project,g.goal_id,g.label,l.bot_id,b.name from project_goal g join goal y on g.goal_id=y.goal_id and g.project=y.project_id and g.revision=y.revision and y.state='confirmed' join live_bot_context l on l.project_id=g.project and l.bot_id=y.bot_id and l.scope_rev=y.scope_rev join bot b on b.bot_id=l.bot_id join control c on c.project_id=g.project where c.paused=0 and c.control_rev=(select max(control_rev) from control where project_id=g.project) and not exists(select 1 from proposal where goal_id=g.goal_id) and not exists(select 1 from revision r join task t using(project_id,task_id) where r.project_id=g.project and r.revision=t.head_rev and (title=g.label or r.goal_id=g.goal_id)) limit 1",[],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?))).optional()?;
    if let Some((p, g, title, bot, name)) = goal {
        let f = id();
        let sampled: bool = db.query_row(
            "select fixture is not null from project_goal where goal_id=?",
            [&g],
            |r| r.get(0),
        )?;
        let impact = if sampled {
            "内置样例的连线纵坐标为 40，穿过卡片的 20 至 80 区域。仅核对样例，不采集其他窗口。"
        } else {
            "已确认目标还没有关联任务"
        };
        let key = id();
        db.execute(
            "insert into finding values(?1,?2,?4,null,?3,null,?5,'open')",
            params![f, p, hash(&g), bot, impact],
        )?;
        db.execute("insert into proposal(proposal_id,project_id,finding_id,bot_id,scope_rev,goal_id,goal_rev) values(?1,?2,?3,?5,1,?4,1)",params![key,p,f,g,bot])?;
        db.execute(
            "insert into proposal_state values(?1,?2,'open')",
            params![key, title],
        )?;
        emit(
            db,
            &p,
            "proposal",
            &key,
            &format!("{name} 发现目标缺口 · {title}"),
        )?;
    }
    Ok(())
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

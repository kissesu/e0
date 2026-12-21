use super::*;

// 跨项目只输出固定版本的方法，不接受自由文本、来源标识或统计。
const METHOD: &str = "先用反例复现，再验证修复并保留回归用例";

pub fn rebuild(db: &Db, p: Option<&str>) -> Result<()> {
    db.execute("delete from memory_term where ?1 is null or scope=?1", [p])?;
    db.execute(
        "update memory_index set state='building' where ?1 is null or scope=?1",
        [p],
    )?;
    db.execute("insert into memory_index
      select k.scope,(select coalesce(max(generation),0)+1 from memory_index where scope=k.scope),coalesce(max(s.source_seq),0),coalesce(max(s.source_seq),0),k.policy_rev,'current',null
      from readable_partition k join readable_project g on g.project_id=k.scope
      left join current_source s on s.scope=k.scope
      where k.recall=1 and (?1 is null or k.scope=?1) group by k.scope",[p])?;
    db.execute(
        "delete from memory_index where state<>'current' and (?1 is null or scope=?1)",
        [p],
    )?;
    db.execute("insert into memory_term select s.scope,i.generation,s.kind,s.source_id,s.source_rev,1
      from current_source s join memory_index i using(scope)
      where (?1 is null or s.scope=?1) and s.actor_id='local' and s.author_kind='owner'
      and s.visibility='private' and s.proof='explicit' and s.target_ref=s.source_id and s.source_rev=1
      and (s.kind='note' or (s.kind='manual' and exists(select 1 from current_memory m where m.scope=s.scope and m.memory_id=s.source_id)))",[p])?;
    Ok(())
}

fn context(db: &Db, p: &str) -> Result<(String, i64)> {
    Ok(db.query_row("select g.nonce,k.policy_rev from readable_project g join readable_partition k on k.scope=g.project_id where k.scope=? and k.capture=1 and k.recall=1",[p],|r|Ok((r.get(0)?,r.get(1)?)))?)
}

fn organize(db: &Db, p: &str) -> Result<usize> {
    let (access, policy) = context(db, p)?;
    if board::control(db, p)?.2 {
        return Err("项目已暂停".into());
    }
    // 未索引的增量直接核对实时来源，旧索引不能授予读取权限。
    let candidates=rows(db,"select json_object('id',s.source_id,'text',n.content,'digest',s.digest)
      from current_source s join note n on n.note_id=s.source_id and n.project=s.scope
      left join memory_index i on i.scope=s.scope and i.state='current'
      left join memory_term t on t.scope=s.scope and t.source_id=s.source_id and t.source_rev=s.source_rev and t.term='note' and t.generation=i.generation
      where s.scope=? and s.kind='note' and s.actor_id='local' and s.author_kind='owner' and s.proof='explicit'
      and s.visibility='private' and s.target_ref=s.source_id and s.source_rev=1
      and (instr(n.content,'失败') or instr(n.content,'返工') or instr(n.content,'纠正'))
      and not exists(select 1 from [forget] f where f.scope=s.scope and f.target_ref='lesson:'||s.source_id)
      and not exists(select 1 from lesson l where l.project=s.scope and l.source=s.source_id)
      order by t.term is null,s.source_seq limit 100",[p])?;
    let mut count = 0;
    for c in candidates.as_array().unwrap() {
        let text = c["text"].as_str().unwrap();
        if memory::validate(text).is_ok() && hash(text) == c["digest"] {
            count += db.execute(
                "insert into lesson values(?,?,?,1,?,?,null)",
                params![c["id"].as_str(), p, c["id"].as_str(), access, policy],
            )?;
        }
    }
    Ok(count)
}

pub fn tick(db: &Db) -> Result<()> {
    let projects = rows(
        db,
        "select json_quote(a.project) from lesson_schedule a join readable_project g on g.project_id=a.project and g.nonce=a.access join readable_partition k on k.scope=a.project and k.policy_rev=a.policy where k.capture=1 and k.recall=1",
        [],
    )?;
    for project in projects.as_array().unwrap() {
        let p = project.as_str().unwrap();
        if !board::control(db, p)?.2 {
            let tx = db.unchecked_transaction()?;
            if organize(&tx, p)? > 0 {
                board::emit(&tx, p, "lesson", p, "有新的待核实经验")?;
            }
            tx.commit()?;
        }
    }
    Ok(())
}

pub fn list(db: &Db, p: &str) -> Result<V> {
    let mut local=rows(db,"select json_object('id',l.id,'source',l.source,'text',l.content,'digest',l.digest,'verified',l.verified,
        'head',coalesce(l.head,l.id),'domain',case when l.head is null then 'general' else m.bot_id end,
        'exports',(select json_group_array(json_object('id',e.id,'target',g.display_name)) from lesson_export e
        join readable_project g on g.project_id=e.target where e.lesson=l.id and not exists
        (select 1 from [forget] where scope=l.project and target_ref='lesson:'||e.id)))
        from live_lesson l left join live_move m on m.id=l.head and m.project_id=l.project where l.project=? order by l.verified is not null,l.id",[p])?;
    local.as_array_mut().unwrap().retain(|x| {
        let text = x["text"].as_str().unwrap();
        hash(text) == x["digest"] && memory::validate(text).is_ok()
    });
    let shared=db.prepare("select 1 from lesson_export e join live_lesson l on l.id=e.lesson
        join readable_project g on g.project_id=e.target and g.nonce=e.access
        join readable_partition k on k.scope=e.target and k.policy_rev=e.policy and k.recall=1
        where e.moves=(select count(*) from lesson_move where lesson=l.id) and e.head=coalesce(l.head,l.id) and (l.head is null or exists(select 1 from live_move where id=l.head and project_id=l.project)) and e.target=? and l.project<>e.target and l.verified is not null and e.method=? and e.expires>?
        and not exists(select 1 from [forget] where scope=l.project and target_ref='lesson:'||e.id)")?.exists(params![p,METHOD,now()])?;
    let scheduled=db.prepare("select 1 from lesson_schedule a join readable_project g on g.project_id=a.project and g.nonce=a.access join readable_partition k on k.scope=a.project and k.policy_rev=a.policy where a.project=?")?.exists([p])?;
    let behind=db.prepare("select 1 from current_source s join readable_project g on g.project_id=s.scope
        where s.scope=? and s.kind='note' and not exists(select 1 from memory_index i join memory_term t using(scope,generation)
        where i.scope=s.scope and i.state='current' and t.source_id=s.source_id and t.source_rev=s.source_rev and t.term='note')")?.exists([p])?;
    Ok(
        json!({"behind":behind,"local":local,"shared":shared.then_some(METHOD),"scheduled":scheduled}),
    )
}

fn binding(db: &Db, p: &str, bot: &str) -> Result<(String, String)> {
    Ok(db.query_row("select c.bot_ctl_ref,json_array(b.name,b.head_rev,r.purpose,c.scope_rev,c.control_rev)
        from live_bot_context c join bot b using(bot_id) join bot_revision r on r.bot_id=b.bot_id and r.revision=b.head_rev
        where c.project_id=? and c.bot_id=? and not exists(select 1 from [forget] where scope=c.project_id and target_ref='context:'||c.bot_ctl_ref)",params![p,bot],|r|Ok((r.get(0)?,r.get(1)?)))?)
}

fn endpoints(db: &Db, p: &str, b: &V) -> Result<(String, String, String)> {
    let source: String = db.query_row(
        "select case when l.head is null then 'general' else m.bot_id end
        from live_lesson l left join live_move m on m.id=l.head and m.project_id=l.project
        where l.project=? and l.id=? and coalesce(l.head,l.id)=? and l.verified is not null",
        params![p, field(b, "id", 64)?, field(b, "head", 64)?],
        |r| r.get(0),
    )?;
    let target = field(b, "target", 64)?;
    if (source == "general") == (target == "general") {
        return Err("拆合目标无效".into());
    }
    let (origin, from) = binding(db, p, &source)?;
    let (destination, to) = binding(db, p, target)?;
    let preview = format!(
        "来源与目标（名称、版本、职责、授权代次、控制代次）\n{from} → {to}\n仅调整本项经验归属，不迁移授权、技能、预算、目标、任务、计划或会话"
    );
    Ok((origin, destination, preview))
}

pub fn detail(db: &Db, p: &str, b: &V) -> Result<String> {
    let key = field(b, "id", 64)?;
    let view = list(db, p)?;
    let item = view["local"]
        .as_array()
        .unwrap()
        .iter()
        .find(|x| x["id"] == key && x["head"] == b["head"])
        .ok_or("经验已失效，请刷新")?;
    let verified = !item["verified"].is_null();
    let op = field(b, "op", 16)?;
    let version:String=db.query_row("select json_array((select count(*) from lesson_move where lesson=?1),(select count(*) from lesson_export where lesson=?1),(select count(*) from [forget] where scope=?2))",params![key,p],|r|r.get(0))?;
    let mut out = format!(
        "来源 {} · {:?}\n{} · 当前领域 {} · 版本 {} · 本项目修订 {version}",
        item["source"],
        item["text"].as_str().unwrap(),
        if verified { "已核实" } else { "候选" },
        item["domain"],
        item["head"]
    );
    if !matches!(op, "withdraw" | "undo" | "unshare") {
        context(db, p)?;
    }
    match op {
        "verify" if !verified => out += "\n核实本项目经验",
        "withdraw" => out += "\n撤回此项及所有分享，保留原讨论",
        "undo" if item["head"] != key => {
            let prior:String=db.query_row("select case when m.previous=m.lesson then '通用' else b.name end
             from lesson_move m left join live_move a on a.id=m.previous and a.project_id=? left join bot b on b.bot_id=a.bot_id where m.id=?",params![p,item["head"].as_str()],|r|r.get(0))?;
            out += &format!("\n仅撤回当前映射，恢复到 {prior:?}");
        }
        "move" if verified => out += &format!("\n{}", endpoints(db, p, b)?.2),
        "share" if verified && !item["domain"].is_null() => {
            let target = field(b, "target", 80)?;
            if target == p {
                return Err("目标无效".into());
            }
            let (access, rev) = context(db, target)?;
            if db.prepare("select 1 from lesson_export e where lesson=?1 and target=?2 and access=?3 and policy=?4 and expires>?5 and head=?6
              and moves=(select count(*) from lesson_move where lesson=?1)
              and not exists(select 1 from [forget] where scope=?7 and target_ref='lesson:'||e.id)")?.exists(params![key,target,access,rev,now(),item["head"].as_str(),p])?{
                return Err("此版本已分享至目标项目".into());
            }
            let name: String = db.query_row(
                "select display_name from readable_project where project_id=?",
                [target],
                |r| r.get(0),
            )?;
            out += &format!(
                "\n请核对反例与适用范围。仅分享方法「{METHOD}」至 {name:?}（{target}），30 天有效，授权 {} / {rev}",
                hash(access)
            );
        }
        "unshare" => {
            let export = item["exports"]
                .as_array()
                .unwrap()
                .iter()
                .find(|e| e["id"] == b["target"])
                .ok_or("分享已失效")?;
            out += &format!("\n撤回对 {} 的分享 {}", export["target"], export["id"]);
        }
        _ => return Err("操作不可用".into()),
    }
    Ok(out)
}

pub fn change(db: &Db, p: &str, b: &V) -> Result<()> {
    match field(b, "op", 16)? {
        "verify" => {
            db.execute(
                "update lesson set verified=? where project=? and id=? and verified is null",
                params![now(), p, field(b, "id", 64)?],
            )?;
        }
        "move" => {
            let (origin, destination, _) = endpoints(db, p, b)?;
            db.execute(
                "insert into lesson_move values(?,?,?,?,?)",
                params![
                    id(),
                    field(b, "id", 64)?,
                    field(b, "head", 64)?,
                    origin,
                    destination
                ],
            )?;
        }
        "share" => {
            let target = field(b, "target", 80)?;
            let (access, rev) = context(db, target)?;
            db.execute(
                "insert into lesson_export values(?,?,?,?,?,?,?,?,(select count(*) from lesson_move where lesson=?2))",
                params![
                    id(),
                    field(b, "id", 64)?,
                    target,
                    access,
                    rev,
                    METHOD,
                    now() + 30 * 86400000,
                    field(b, "head", 64)?
                ],
            )?;
        }
        "withdraw" | "undo" | "unshare" => {}
        _ => return Err("操作不可用".into()),
    }
    board::emit(db, p, "lesson", p, "项目经验已更新")
}

pub fn maintain(db: &Db, p: &str, b: &V) -> Result<()> {
    match field(b, "op", 16)? {
        "rebuild" => rebuild(db, Some(p))?,
        "organize" => {
            organize(db, p)?;
        }
        "start" => {
            let (access, rev) = context(db, p)?;
            db.execute(
                "insert or replace into lesson_schedule values(?,?,?)",
                params![p, access, rev],
            )?;
        }
        "stop" => {}
        _ => return Err("维护操作无效".into()),
    }
    Ok(())
}

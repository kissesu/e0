use super::*;

const SEED: [(&str, &str, &str, &str); 7] = [
    ("co-1", "co", "协调者", ""),
    ("re-1", "re", "研究者", ""),
    ("en-1", "en", "工程师", ""),
    ("ve-1", "ve", "验证者", ""),
    ("ch-1", "ch", "协调者的检查者", "co-1"),
    ("ch-2", "ch", "研究者的检查者", "re-1"),
    ("ch-3", "ch", "工程师的检查者", "en-1"),
];

pub fn init(db: &Connection, root: &Path) -> Result<()> {
    db.execute_batch(include_str!("schema.sql"))?;
    db.execute_batch(include_str!("board.sql"))?;
    db.execute_batch(include_str!("ability.sql"))?;
    let workspace = root.join("work").join(CORE);
    std::fs::create_dir_all(&workspace)?;
    let created = db.execute(
        "INSERT OR IGNORE INTO groups(id,name,goal_id,kind,creator,status,mission,workspace,created_at)
         VALUES('core','核心群','','core','human','active','直接与人类协作，组织和交付各项工作',?,?)",
        params![workspace.to_string_lossy(), now()],
    )?;
    if created == 1 {
        event(
            db,
            "group.created",
            "",
            "",
            json!({"group_id":CORE,"name":"核心群","creator":"human","workspace":workspace}),
        )?;
        for (member, role, name, checks) in SEED {
            insert(db, CORE, member, role, name, checks)?;
            event(
                db,
                "member.added",
                "",
                member,
                json!({"by":"human","role":role,"name":name,"checks":checks}),
            )?;
        }
    }
    let service = crate::problems::COLLECTOR;
    if db.execute("INSERT OR IGNORE INTO groups(id,name,goal_id,kind,creator,status,mission,workspace,created_at)
        VALUES(?,'问题收集群','','service','core','active','按固定信号去重、聚类和排序，证据足够时在「改进 e0」立项',?,?)",
        params![service,root.join("work").join(service).to_string_lossy(),now()])?==1 {
        event(db,"group.created","","host",json!({"group_id":service,"kind":"service","creator":"core"}))?;
        insert(db,service,"problems-co","co","问题协调者","")?;
        insert(db,service,"problems-re","re","信号分析员","")?;
        for member in ["","problems-co","problems-re"]{
            if !member.is_empty(){event(db,"member.added","",member,json!({"group_id":service,"by":"host"}))?;}
            config::seed_service(db,root,service,member)?;
        }
    }
    config::ensure_default(db, root, CORE, "")?;
    let mut stmt =
        db.prepare("SELECT id FROM members WHERE group_id='core' AND status!='disabled'")?;
    for m in stmt.query_map([], |r| r.get::<_, String>(0))? {
        config::ensure_default(db, root, CORE, &m?)?;
    }
    Ok(())
}

pub(super) fn seed_group(db: &Connection, root: &Path, group: &str, a: &Actor) -> Result<()> {
    config::establish(db, root, a, group, "")?;
    for (key, role, name, checks) in SEED {
        let member = format!("{group}-{key}");
        let checks = if checks.is_empty() {
            String::new()
        } else {
            format!("{group}-{checks}")
        };
        insert(db, group, &member, role, name, &checks)?;
        config::establish(db, root, a, group, &member)?;
        a.record(db,"member.added",json!({"group_id":group,"id":member,"name":name,"role":role,"checks":checks,"by":a.member}))?;
    }
    Ok(())
}

fn insert(
    db: &Connection,
    group: &str,
    member: &str,
    role: &str,
    name: &str,
    checks: &str,
) -> Result<()> {
    db.execute("INSERT INTO members(id,group_id,role,name,status,checks,created_at) VALUES(?,?,?,?,'active',?,?)",
        params![member,group,role,name,checks,now()])?;
    Ok(())
}

pub(super) fn available(db: &Connection, a: &Actor, member: &str, roles: &[&str]) -> Result<()> {
    let role: String = db
        .query_row(
            "SELECT role FROM members WHERE id=? AND group_id=? AND status='active'",
            params![member, a.group],
            |r| r.get(0),
        )
        .context("成员不属于本群或当前不可接手")?;
    ensure!(roles.contains(&role.as_str()), "该角色不接手这类工作");
    config::frozen(db, a, member)?;
    Ok(())
}

fn create(
    db: &Connection,
    root: &Path,
    a: &Actor,
    role: &str,
    name: &str,
    checks: &str,
) -> Result<String> {
    let n: i64 = db.query_row(
        "SELECT COUNT(*)+1 FROM members WHERE group_id=? AND role=?",
        params![a.group, role],
        |r| r.get(0),
    )?;
    let prefix = if a.group == CORE {
        String::new()
    } else {
        format!("{}-", a.group)
    };
    let member = format!("{prefix}{role}-{n}");
    ensure!(
        !name.chars().any(char::is_control),
        "成员名称只能包含单行文字"
    );
    insert(db, &a.group, &member, role, name, checks)?;
    config::establish(db, root, a, &a.group, &member)?;
    config::capture_created(db, root, a, &member)?;
    a.record(
        db,
        "member.added",
        json!({"id":member,"name":name,"role":role,"checks":checks}),
    )?;
    Ok(member)
}

pub(super) fn add(db: &Connection, root: &Path, a: &Actor, args: &Value) -> Result<Value> {
    let role = field(args, "role");
    let checks = field(args, "checks");
    let title = match role {
        "co" if a.group == CORE && !a.goal.is_empty() => "协调者",
        "re" => "研究者",
        "en" => "工程师",
        "ve" => "验证者",
        "ch" => {
            available(db, a, checks, &["co", "re", "en"])?;
            ensure!(!db.query_row("SELECT EXISTS(SELECT 1 FROM members WHERE group_id=? AND checks=? AND status<>'disabled')",
                params![a.group,checks],|r|r.get::<_,bool>(0))?,"该成员已有检查者");
            "检查者"
        }
        _ => bail!("不能创建该角色"),
    };
    ensure!(
        role == "ch" || checks.is_empty(),
        "仅检查者需要指定跟进对象"
    );
    let name = args["name"].as_str().unwrap_or(title);
    let member = create(db, root, a, role, name, checks)?;
    let mut result = json!({"id":member,"name":name,"role":role});
    if role == "co" {
        crate::goals::assign(db, &a.goal, &member, &a.member)?;
    }
    if matches!(role, "re" | "en" | "co") {
        let checker = create(db, root, a, "ch", &format!("{name}的检查者"), &member)?;
        result["checker"] = checker.into();
    }
    db.execute("UPDATE groups SET rev=rev+1 WHERE id=?", [&a.group])?;
    Ok(result)
}

pub(super) fn change(db: &Connection, a: &Actor, args: &Value) -> Result<Value> {
    let member = field(args, "member");
    let next = field(args, "status");
    let (role, prior): (String, String) = db
        .query_row(
            "SELECT role,status FROM members WHERE id=? AND group_id=?",
            params![member, a.group],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .context("未找到该群成员")?;
    ensure!(role != "co" && a.member != member, "不能停用本群协调者");
    ensure!(prior != "disabled", "成员已停用，接替者须从新会话开始");
    if prior != next {
        db.execute(
            "UPDATE members SET status=?,rev=rev+1 WHERE id=?",
            params![next, member],
        )?;
        a.record(
            db,
            "member.state",
            json!({"id":member,"previous":prior,"status":next,"reason":args["reason"]}),
        )?;
        if next == "disabled" {
            crate::queue::retire_member(db, member)?;
        }
        if next == "disabled"
            && let Some(checker) = db
                .query_row(
                    "SELECT id FROM members WHERE group_id=? AND checks=? AND status<>'disabled'",
                    params![a.group, member],
                    |r| r.get::<_, String>(0),
                )
                .optional()?
        {
            db.execute(
                "UPDATE members SET status='disabled',rev=rev+1 WHERE id=?",
                [&checker],
            )?;
            a.record(
                db,
                "member.state",
                json!({"id":checker,"status":"disabled","reason":"跟进对象已停用","checks":member}),
            )?;
            crate::queue::retire_member(db, &checker)?;
        }
        db.execute("UPDATE groups SET rev=rev+1 WHERE id=?", [&a.group])?;
    }
    Ok(json!({"id":member,"status":next}))
}

pub(super) fn service(db: &Connection, root: &Path, a: &Actor, args: &Value) -> Result<Value> {
    ensure!(
        args.as_object().is_some_and(|m| m.len() == 2) && args["signal"].is_string(),
        "服务群只接受预设的单一信号类型，不接收原文或授权"
    );
    let code = field(args, "signal");
    let group = id("G");
    let member = format!("{group}-re");
    db.execute(
        "INSERT INTO groups(id,name,goal_id,kind,creator,status,mission,workspace,scope,created_at)
        VALUES(?,?,'','service',?,'active','登记同类问题回执',?,?,?)",
        params![
            group,
            format!("{code} 信号服务"),
            a.group,
            root.join("work").join(&group).to_string_lossy(),
            json!({"signal":code}).to_string(),
            now()
        ],
    )?;
    insert(db, &group, &member, "re", "信号分析员", "")?;
    config::establish(db, root, a, &group, "")?;
    config::establish(db, root, a, &group, &member)?;
    a.record(
        db,
        "group.created",
        json!({"group_id":group,"goal_id":"","kind":"service","signal":code,"creator":a.group}),
    )?;
    a.record(
        db,
        "member.added",
        json!({"group_id":group,"goal_id":"","id":member,"role":"re"}),
    )?;
    Ok(json!({"id":group,"group_id":group,"kind":"service","stage":"ready"}))
}

use super::*;
use std::collections::BTreeSet;

pub(super) fn item(db: &Connection, key: &str) -> Result<Value> {
    let mut row = one(
        db,
        "SELECT a.*,v.path,v.status,v.member_id author
        FROM abilities a JOIN artifacts v ON v.id=a.artifact AND v.task_id=a.origin_task
        AND v.hash=a.hash AND v.project_id=a.project_id WHERE a.id=?",
        [key],
    )
    .context("能力不可用")?;
    row["details"] = serde_json::from_str(field(&row, "details"))?;
    Ok(row)
}

pub(super) fn owner(db: &Connection, a: &Actor, row: &Value) -> Result<()> {
    ensure!(
        row["project_id"] == a.project && (row["group_id"] == a.group || a.group == CORE),
        "本群无权变更该能力"
    );
    for key in ["origin_task", "task_id"] {
        board::check_transfer(db, field(row, key), field(row, "group_id"), &a.group)?;
    }
    Ok(())
}

fn unrestricted(db: &Connection, row: &Value) -> Result<bool> {
    let project = field(row, "project_id");
    Ok(row["visibility"] == "project"
        && !board::source_restricted(db, field(row, "origin_task"), project)?
        && !board::source_restricted(db, field(row, "task_id"), project)?)
}

pub(super) fn available(db: &Connection, row: &Value, project: &str, group: &str) -> Result<()> {
    if row["project_id"] == project {
        for key in ["origin_task", "task_id"] {
            board::check_transfer(db, field(row, key), field(row, "group_id"), group)?;
        }
    } else {
        ensure!(
            unrestricted(db, row)?
                && db.query_row(
                    "SELECT EXISTS(SELECT 1 FROM public_abilities WHERE id=?)",
                    [field(row, "id")],
                    |r| r.get::<_, bool>(0)
                )?,
            "本项目未获准使用该能力修订"
        );
    }
    if row["details"]["network"] == true {
        ensure!(
            organization::effective_grant(db, project, group)?["network"] == true,
            "当前授权不含所需的联网能力"
        );
    }
    Ok(())
}

pub(super) fn load(db: &Connection, root: &Path, a: &Actor, key: &str) -> Result<Value> {
    ensure!(db.query_row("SELECT EXISTS(SELECT 1 FROM ability_bindings WHERE task_id=? AND ability_id=? AND ability_id<>'')",
        params![a.task,key],|r|r.get::<_,bool>(0))?,"本项工作未绑定这份能力修订");
    let row = item(db, key)?;
    available(db, &row, &a.project, &a.group)?;
    ensure!(row["status"] == "已验证", "这份修订的证据已失效");
    proof::stable(root, &row)?;
    Ok(row)
}

pub(super) fn catalog(db: &Connection, root: &Path, a: &Actor) -> Result<Vec<Value>> {
    let mut visible = vec![];
    for entry in query(
        db,
        "SELECT ability_id FROM ability_bindings WHERE task_id=? AND ability_id<>'' ORDER BY ability_id",
        [&a.task],
    )? {
        // 单项撤权、目录失效只撤回那项能力，不阻塞其他工作。
        if let Ok(row) = load(db, root, a, field(&entry, "ability_id")) {
            visible.push(row);
        }
    }
    Ok(visible)
}

pub fn ability_paths(db: &Connection, root: &Path, job: &str) -> Result<Vec<PathBuf>> {
    let a = Actor::resolve(db, job)?;
    let mut paths = BTreeSet::new();
    for row in catalog(db, root, &a)? {
        paths.insert(
            Path::new(field(&row, "path"))
                .parent()
                .context("能力缺少成果目录")?
                .to_owned(),
        );
    }
    Ok(paths.into_iter().collect())
}

// 使用发布清单确定默认修订，同一在途工作继承已选修订。授权只会进一步限制可用范围。
// 仅新工作允许从同一能力过去的已验证修订中回退，不会从另一项改进补入工具。
pub fn bind_abilities(db: &Connection, task: &str) -> Result<()> {
    let defaults = crate::versions::bound(db, task)?;
    if defaults.is_empty()
        || db.query_row(
            "SELECT EXISTS(SELECT 1 FROM ability_bindings WHERE task_id=?)",
            [task],
            |r| r.get::<_, bool>(0),
        )?
    {
        return Ok(());
    }
    let root = Path::new(db.path().context("没有数据目录")?)
        .parent()
        .context("未找到能力目录")?;
    let current = one(
        db,
        "SELECT project_id,group_id FROM tasks WHERE id=?",
        [task],
    )?;
    let project = field(&current, "project_id");
    let group = field(&current, "group_id");
    let mut loaded = vec![];
    for default in defaults {
        let ancestor = db
            .query_row(
                "WITH RECURSIVE chain(id,depth) AS (
            SELECT parent_id,0 FROM tasks WHERE id=?1 UNION ALL
            SELECT t.parent_id,c.depth+1 FROM chain c JOIN tasks t ON t.id=c.id)
            SELECT b.ability_id FROM chain c JOIN ability_bindings b ON b.task_id=c.id
            WHERE b.default_id=?2 ORDER BY c.depth LIMIT 1",
                params![task, default],
                |r| r.get::<_, String>(0),
            )
            .optional()?;
        let mut choices = vec![ancestor.clone().unwrap_or_else(|| default.clone())];
        if ancestor.is_none() {
            let older = query(
                db,
                "SELECT v.id FROM abilities v JOIN abilities d ON v.family=d.family
                WHERE d.id=? AND v.rev<d.rev AND 'active'=(SELECT state FROM ability_selections
                    WHERE ability_id=v.id ORDER BY seq DESC LIMIT 1)
                ORDER BY v.rev DESC",
                [&default],
            )?;
            choices.extend(older.iter().map(|v| field(v, "id").to_owned()));
        }
        let mut attached = String::new();
        let mut reason = String::new();
        for key in choices {
            if key.is_empty() {
                reason = "上游工作未绑定该能力".into();
                break;
            }
            let checked = item(db, &key).and_then(|row| {
                available(db, &row, project, group)?;
                ensure!(row["status"] == "已验证", "修订已有未解决的反例或证据不足");
                proof::stable(root, &row)
            });
            match checked {
                Ok(_) => {
                    attached = key;
                    break;
                }
                Err(err) if reason.is_empty() => reason = err.to_string(),
                Err(_) => {}
            }
        }
        db.execute(
            "INSERT INTO ability_bindings(task_id,default_id,ability_id,reason) VALUES(?,?,?,?)",
            params![task, default, attached, reason],
        )?;
        if !attached.is_empty() {
            loaded.push(attached);
        }
    }
    event(
        db,
        "capability.bound",
        task,
        "host",
        json!({"abilities":loaded}),
    )?;
    Ok(())
}

pub(super) fn share(db: &Connection, root: &Path, a: &Actor, args: &Value) -> Result<Value> {
    let key = field(args, "id");
    let item = item(db, key)?;
    owner(db, a, &item)?;
    let enabled = args["enabled"] != false;
    let prior = query(
        db,
        "SELECT d.state,d.id FROM ability_sharing s LEFT JOIN decisions d
        ON d.id=s.decision_id WHERE s.ability_id=? ORDER BY s.seq DESC LIMIT 1",
        [key],
    )?
    .pop()
    .unwrap_or(Value::Null);
    let decision = if enabled {
        ensure!(
            !matches!(field(&prior, "state"), "approved" | "pending"),
            "这份修订已经公开或仍待决定"
        );
        ensure!(unrestricted(db, &item)?, "受限来源不得跨项目公开");
        ensure!(item["status"] == "已验证", "只能公开仍有独立证据的修订");
        let file = proof::stable(root, &item)?;
        let name = field(&item, "name");
        let rev = item["rev"].as_i64().context("缺少能力修订")?;
        let spec = &item["details"];
        let description = field(spec, "limits");
        let network = if spec["network"] == true {
            "需要联网"
        } else {
            "不要求联网"
        };
        let request = json!({"kind":"proposal","title":format!("跨项目公开「{name}」第 {rev} 版"),
            "text":format!("允许其他项目只读使用「{name}」第 {rev} 版。原始对话和其他材料保留在本项目。"),
            "basis":args["reason"],"share_ability":{"id":key,"hash":item["hash"]},
            "changes":[{"label":"公开范围","before":"当前项目","after":"其他项目可使用这一修订"},
            {"label":"工具文件","before":"仅本项目可读","after":file.file_name().and_then(|s|s.to_str()).context("缺少文件名")?},
            {"label":"运行条件","before":"","after":format!("{} · {} · {network}",field(spec,"runner"),field(spec,"requirements"))},
            {"label":"输入和输出","before":"","after":format!("{} → {}",field(spec,"input"),field(spec,"output"))},
            {"label":"适用范围","before":"","after":spec["scope"]},
            {"label":"局限","before":"","after":description}]});
        let decision = crate::control::propose(db, &a.task, &a.member, request)?;
        a.record(
            db,
            "human.requested",
            json!({"id":decision,"kind":"proposal"}),
        )?;
        decision
    } else {
        if prior["state"] == "pending" {
            db.execute(
                "UPDATE decisions SET state='withdrawn',rev=rev+1,answer='已撤回'
                WHERE id=? AND state='pending'",
                [field(&prior, "id")],
            )?;
            a.record(
                db,
                "decision.resolved",
                json!({"decision_id":prior["id"],"state":"withdrawn"}),
            )?;
        }
        String::new()
    };
    let event = a.record(
        db,
        "capability.sharing",
        json!({"id":key,"decision_id":decision,"reason":args["reason"],
        "state":if enabled{"pending"}else{"revoked"}}),
    )?;
    db.execute(
        "INSERT INTO ability_sharing(ability_id,decision_id,event_id) VALUES(?,?,?)",
        params![key, decision, event],
    )?;
    if !enabled && prior["state"] == "approved" {
        // 旧回合可能已把原件挂入沙箱。提交新范围和使这些回合失效在同一事务完成。
        let tasks=query(db,"SELECT DISTINCT t.id FROM ability_bindings b JOIN tasks t ON t.id=b.task_id
            JOIN jobs j ON j.task_id=t.id LEFT JOIN projects p ON p.id=t.project_id
            WHERE b.ability_id=? AND t.project_id<>? AND j.rev=t.rev AND j.kind<>'watch'
              AND j.state IN ('claimed','running') AND NOT (j.kind='human' AND coalesce(p.state,'')='paused')",
            params![key,a.project])?;
        for task in tasks {
            crate::control::invalidate_by(
                db,
                field(&task, "id"),
                "跨项目共享已撤销，不再读取或调用该修订。",
                "",
                &a.member,
            )?;
        }
    }
    Ok(
        json!({"id":key,"decision_id":decision,"state":if enabled{"pending"}else{"revoked"},"event":event}),
    )
}

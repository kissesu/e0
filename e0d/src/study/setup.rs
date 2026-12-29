use super::*;
use crate::{environment, ipc::Owner};
use base64::{Engine, engine::general_purpose::STANDARD};
use std::{collections::BTreeSet, io::Write};

fn roster(db: &Connection, root: &Path, configs: &[Value]) -> Result<()> {
    // 被测副本不带入人工编辑的草稿和配置历史。只还原冻结时在岗的成员。
    db.execute(
        "UPDATE members SET status='disabled' WHERE group_id='core'",
        [],
    )?;
    for config in configs {
        let member = field(config, "member_id");
        let base = root.join("groups/core");
        let path = if member.is_empty() {
            base.join("GROUP.md")
        } else {
            ensure!(
                member
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'),
                "成员编号无效"
            );
            db.execute(
                "INSERT INTO members(id,group_id,role,name,status,checks,created_at)
                VALUES(?,'core',?,?,'active',?,?)
                ON CONFLICT(id) DO UPDATE SET name=excluded.name,role=excluded.role,
                checks=excluded.checks,status='active'",
                params![
                    member,
                    required(config, "role")?,
                    required(config, "name")?,
                    field(config, "checks"),
                    now()
                ],
            )?;
            base.join("members").join(member).join("AGENT.md")
        };
        fs::create_dir_all(path.parent().context("缺少配置目录")?)?;
        fs::write(&path, required(config, "text")?)?;
        let check = ensemble::read_config(db, root, member)?;
        ensure!(
            check["rev"] == config["rev"] && check["error"].is_null(),
            "配置装载核对失败"
        );
    }
    Ok(())
}

fn install(db: &Connection, root: &Path, frozen: &Value, disabled: &str) -> Result<Vec<Value>> {
    let goal = field(frozen, "goal_id");
    let now = now();
    if !goal.is_empty() {
        db.execute(
            "INSERT INTO goals(id,name,goal,grant_json,origin_id,created_at,updated_at)
            SELECT ?,'独立任务','',default_grant,'',?,? FROM settings",
            params![goal, now, now],
        )?;
    }
    // 本地装载本身是一项宿主操作，外键只指向这次装载。没有收件、派发或模型回合。
    let task = id("LOAD");
    db.execute("INSERT INTO tasks(id,flow_id,goal_id,group_id,member_id,source,title,created_at,
        updated_at,origin,snapshot,cleaned) VALUES(?,?,?,'core','host','','装载冻结材料',?,?,'study','',1)",
        params![task,id("F"),goal,now,now])?;
    let mut installed = vec![];
    let mut excluded = disabled.is_empty();
    for item in frozen["abilities"].as_array().context("缺少能力清单")? {
        let key = required(item, "id")?;
        if key == disabled {
            excluded = true;
            continue;
        }
        ensure!(
            item["details"]["network"] != true,
            "能力依赖联网，当前试验不具备该条件"
        );
        let file = required(item, "filename")?;
        ensure!(
            Path::new(file).file_name().and_then(|s| s.to_str()) == Some(file),
            "能力入口无效"
        );
        let bytes = STANDARD.decode(required(item, "content_base64")?)?;
        let hash = required(item, "hash")?;
        ensure!(sha(&bytes) == hash, "能力字节与冻结摘要不一致");
        let artifact = id("AR");
        let path = root.join("artifacts").join(&artifact).join(file);
        fs::create_dir_all(path.parent().context("能力文件缺少目录")?)?;
        let mut out = fs::File::create_new(&path)?;
        out.write_all(&bytes)?;
        out.sync_all()?;
        ensure!(environment::digest(&path)? == hash, "能力装载后摘要不符");
        let verification = required(item, "verification_digest")?;
        db.execute("INSERT INTO artifacts(id,goal_id,task_id,member_id,name,path,hash,created_at,status,evidence)
            VALUES(?,?,?,'host',?,?,?,?,'已验证',?)",params![artifact,goal,task,file,path.to_str(),hash,now,verification])?;
        let family = required(item, "family")?;
        db.execute("INSERT INTO abilities(id,family,rev,name,goal_id,group_id,task_id,member_id,origin_task,
            artifact,hash,verification,details,visibility,created_at)
            VALUES(?,?,?,?,?,'core',?,'host',?,?,?,?,?,'restricted',?)",params![key,family,
                item["rev"].as_i64(),required(item,"name")?,goal,task,task,artifact,hash,verification,
                item["details"].to_string(),now])?;
        let proof = json!({"id":key,"hash":hash,"verification_digest":verification});
        let selection = event(db, "study.ability", &task, "host", proof.clone())?;
        db.execute("INSERT INTO ability_selections(id,family,ability_id,state,reason,task_id,member_id,created_at)
            VALUES(?,?,?,'active','冻结材料',?,'host',?)",params![selection,family,key,task,now])?;
        installed.push(proof);
    }
    ensure!(excluded, "待移除的修订不在本次能力清单中");
    for fact in frozen["knowledge"].as_array().context("缺少知识清单")? {
        let key = id("MEM");
        let hash = digest(fact)?;
        db.execute(
            "INSERT INTO goal_memory(id,goal_id,group_id,member_id,task_id,topic,text,scope,
            groups,verification,verdict,evidence,created_at)
            VALUES(?,?,'core','host',?,?,?,?,'[\"core\"]',?,?,?,?)",
            params![
                key,
                goal,
                task,
                required(fact, "topic")?,
                required(fact, "text")?,
                field(fact, "scope"),
                hash,
                field(fact, "verdict"),
                json!({"digest":hash}).to_string(),
                now
            ],
        )?;
        event(
            db,
            "study.memory",
            &task,
            "host",
            json!({"id":key,"digest":hash}),
        )?;
    }
    crate::queue::finish_task(
        db,
        &task,
        crate::queue::TaskState::Done,
        "已装载冻结材料",
        "host",
        json!({}),
    )?;
    Ok(installed)
}

pub(super) fn prepare(root: &Path, input: &Value) -> Result<Value> {
    let frozen = &input["frozen"];
    let model = required(input, "model")?;
    let effort = required(input, "effort")?;
    let identity = input["identity"].as_str().filter(|s| !s.is_empty());
    let disabled = field(input, "disabled_ability");
    let mut protected = BTreeSet::new();
    for entry in input["protected_roots"]
        .as_array()
        .context("缺少隔离目录")?
    {
        let dir = Path::new(entry.as_str().context("隔离目录无效")?);
        ensure!(
            dir.is_absolute() && dir.is_dir(),
            "隔离目录须为已有绝对路径"
        );
        let path = dir.canonicalize()?;
        ensure!(path.parent().is_some(), "不能以文件系统根作为隔离目录");
        protected.insert(path);
    }
    let protected: Vec<_> = protected.into_iter().collect();
    freeze::verify(frozen, &protected)?;
    let parent = root.parent().context("实验目录无效")?.canonicalize()?;
    ensure!(
        parent.parent().is_some() && protected.iter().any(|p| parent.starts_with(p)),
        "隔离清单须包含本次实验的公共父目录"
    );
    if root.try_exists()? {
        ensure!(
            root.symlink_metadata()?.is_dir() && fs::read_dir(root)?.next().is_none(),
            "只可装载到全新空目录"
        );
    } else {
        fs::create_dir(root)?;
    }
    let owner = Owner::acquire(root)?;
    let root = &owner.root;
    let marker = root.join("study.json");
    fs::File::create_new(&marker)?;
    let store = Store::create(root)?;
    let workspace = environment::work(root, "core");
    let result=store.write(|db|{
        ensemble::init(db,root)?;
        roster(db,root,frozen["configs"].as_array().context("缺少成员配置")?)?;
        db.execute("UPDATE settings SET provider='codex',model=?,effort=?",params![model,effort])?;
        let installed=install(db,root,frozen,disabled)?;
        let abilities=ensemble::active_abilities(db)?;
        let mut policy=json!({"format":1,"dataset":store.dataset,"protected_roots":protected,
            "model":model,"effort":effort,"identity":identity,"network":false,
            "roots":[],"ephemeral":true,"abilities":abilities,"workspace":workspace,
            "goal_id":frozen["goal_id"],"digest":frozen["digest"],"release_id":frozen["release_id"],
            "source_build":frozen["build"],"config_hash":frozen["config_hash"],"knowledge_hash":frozen["knowledge_hash"],
            "revisions":frozen["configs"].as_array().unwrap().iter().map(|c|json!({"member_id":c["member_id"],"rev":c["rev"]})).collect::<Vec<_>>(),
            "installed":installed,"disabled_ability":disabled});
        policy["policy_hash"]=digest(&policy)?.into();
        let mut evidence=policy.clone();
        evidence.as_object_mut().unwrap().remove("protected_roots");
        let receipt=event(db,"study.loaded","","host",evidence.clone())?;
        db.execute_batch("CREATE TABLE study_policy(id INTEGER PRIMARY KEY CHECK(id=1),data TEXT NOT NULL);")?;
        db.execute("INSERT INTO study_policy VALUES(1,?)",[policy.to_string()])?;
        evidence["event_id"]=json!(receipt);
        Ok(evidence)
    })?;
    fs::write(
        &marker,
        serde_json::to_vec(&json!({"dataset":store.dataset,"policy_hash":result["policy_hash"]}))?,
    )?;
    Ok(result)
}

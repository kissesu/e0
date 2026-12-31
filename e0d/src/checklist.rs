//! 清单归原始委托。成员只能领取工作，检查、交付和回收由宿主凭回执记账。
use crate::{control, db::*, environment, queue};
use anyhow::{Context, Result, ensure};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};
use std::{fs, path::Path};
use tempfile::TempDir;

fn add(
    db: &Connection,
    task: &str,
    section: &str,
    kind: &str,
    title: &str,
    reason: &str,
) -> Result<String> {
    let key = id("WI");
    db.execute("INSERT INTO work_items(id,list_id,section,kind,title,reason,created_at) VALUES(?,?,?,?,?,?,?)",
        params![key,task,section,kind,title,reason,now()])?;
    Ok(key)
}

pub(crate) fn receive(db: &Connection, task: &str) -> Result<()> {
    if db.execute(
        "INSERT OR IGNORE INTO work_lists(task_id,flow_id,source,created_at)
        SELECT id,flow_id,source,created_at FROM tasks WHERE id=?",
        [task],
    )? == 1
    {
        add(
            db,
            task,
            "deliver",
            "reply",
            "回复 e0",
            "正式回复的消息编号",
        )?;
    } else {
        db.execute(
            "UPDATE work_lists SET source=(SELECT source FROM tasks WHERE id=?1) WHERE task_id=?1",
            [task],
        )?;
        db.execute(
            "UPDATE work_items SET proof='',completed_at=NULL WHERE list_id=? AND kind='reply'",
            [task],
        )?;
    }
    Ok(())
}

pub(crate) fn reply(db: &Connection, task: &str, source: &str, message: &str) -> Result<()> {
    db.execute("UPDATE work_items SET proof=?1,completed_at=?2 WHERE kind='reply' AND completed_at IS NULL
        AND list_id=(SELECT task_id FROM work_lists WHERE task_id=?3 AND source=?4 AND mode<>'planning')",
        params![message,now(),task,source])?;
    Ok(())
}

pub(crate) fn require_work(db: &Connection, message: &str) -> Result<Value> {
    let row = one(db,"SELECT t.id,t.source,t.goal_id,t.state,m.reply_to FROM messages m JOIN tasks t ON t.id=m.task_id
        JOIN messages h ON h.id=m.reply_to AND h.role='human'
        WHERE m.id=? AND m.role='core' AND m.kind='answer' AND m.group_id='core'", [message])
        .context("请选择一条正式回复")?;
    let task = field(&row, "id");
    ensure!(
        row["reply_to"] == row["source"],
        "这件事已收到新的要求，请查看最新回复"
    );
    if let Some(list) = query(
        db,
        "SELECT task_id,mode FROM work_lists WHERE task_id=?",
        [task],
    )?
    .pop()
        && list["mode"] != "question"
    {
        return Ok(list);
    }
    ensure!(row["state"] == "done", "请在当前问答结束后开始工作");
    receive(db, task)?;
    db.execute(
        "UPDATE work_lists SET mode='planning' WHERE task_id=?",
        [task],
    )?;
    let owner = crate::goals::coordinator(db, field(&row, "goal_id"))?;
    db.execute("UPDATE tasks SET state='queued',rev=rev+1,cleaned=0,member_id=?,worktree='',progress='待拆分清单',updated_at=? WHERE id=?",
        params![owner,now(),task])?;
    let job = enqueue(
        db,
        task,
        &owner,
        "work_plan",
        "e0 指定这件事要动手处理。请按原话调用 e0_work_start 拆分清单，再按清单项委派。",
    )?;
    event(
        db,
        "work.requested",
        task,
        "human",
        json!({"message_id":message,"job_id":job}),
    )?;
    Ok(json!({"task_id":task,"mode":"planning"}))
}

fn source(db: &Connection, task: &str, args: &Value) -> Result<(String, i64)> {
    let row = one(
        db,
        "SELECT t.goal_id,l.mode FROM tasks t JOIN work_lists l ON l.task_id=t.id
        WHERE t.id=? AND t.group_id='core' AND t.state IN ('running','queued')",
        [task],
    )
    .context("只能从原始委托开始工作")?;
    ensure!(
        matches!(field(&row, "mode"), "question" | "planning"),
        "这件事已有清单，请按已有清单派活"
    );
    let goal = field(&row, "goal_id");
    let project = required(args, "project")?;
    if project == "e0-self" || goal == "e0-self" {
        ensure!(
            matches!(goal, "" | "e0-self"),
            "不能跨目标使用改进 e0 的源码"
        );
        let (path, rev): (String, i64) = db
            .query_row(
                "SELECT json_extract(s.body,'$.directory'),s.rev FROM approval_policy s
            JOIN goals g ON g.id='e0-self' AND g.state='active' WHERE s.kind='source'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .context("改进 e0 目标不可用")?;
        ensure!(!path.is_empty(), "请先为改进 e0 指定源码目录");
        return Ok((path, rev));
    }
    if project == "资料" {
        ensure!(args["fix"] != true, "修复问题必须指定源码项目");
        return Ok((String::new(), 0));
    }
    let grant = control::grants(db, goal)?;
    ensure!(
        Path::new(project).is_absolute()
            && grant["roots"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .any(|root| Path::new(project).starts_with(root)),
        "项目不在目标的已授权目录内"
    );
    Ok((project.to_owned(), 0))
}

// 在写事务外准备。只有登记、操作回执和外层事务一起提交后才交出目录所有权。
pub(crate) struct Start {
    pub dir: TempDir,
    project: String,
    source_rev: i64,
    base: String,
    space: String,
}

impl Start {
    pub(crate) fn prepare(root: &Path, project: String, source_rev: i64) -> Result<Self> {
        let trees = root.join("trees");
        environment::managed(root, &trees)?;
        fs::create_dir_all(&trees)?;
        let dir = tempfile::Builder::new()
            .prefix("W-")
            .rand_bytes(16)
            .tempdir_in(&trees)?;
        let space = dir.path().file_name().unwrap().to_str().unwrap().to_owned();
        let repo = dir.path().join("repo");
        if project.is_empty() {
            environment::init(&repo)?;
        } else {
            let checked = control::check_scope(root, &json!({"roots":[project]}))?;
            ensure!(checked["roots"][0] == project, "项目目录已改变位置");
            let original = Path::new(&project);
            ensure!(
                environment::git(original, &["rev-parse", "--show-toplevel"])? == project,
                "请指定项目仓库根目录"
            );
            // 只读取获准项目的 main，不改原仓库的分支、索引、工作树或未提交文件。
            environment::git(
                dir.path(),
                &[
                    "clone",
                    "--quiet",
                    "--local",
                    "--no-hardlinks",
                    "--no-checkout",
                    "--single-branch",
                    "--no-tags",
                    "--branch",
                    "main",
                    "--",
                    &project,
                    "repo",
                ],
            )?;
        }
        let base = environment::git(
            &repo,
            &["rev-parse", "--verify", "refs/heads/main^{commit}"],
        )?;
        environment::git(
            &repo,
            &[
                "worktree",
                "add",
                "-q",
                "-b",
                &format!("e0/{space}"),
                "../work",
                &base,
            ],
        )?;
        tempfile::NamedTempFile::new_in(dir.path().join("work"))?.close()?;
        Ok(Self {
            dir,
            project,
            source_rev,
            base,
            space,
        })
    }

    pub(crate) fn register(
        &self,
        db: &Connection,
        task: &str,
        member: &str,
        args: &Value,
    ) -> Result<Value> {
        let (project, rev) = source(db, task, args)?;
        ensure!(
            project == self.project && rev == self.source_rev,
            "项目授权已变化"
        );
        let items = args["items"]
            .as_array()
            .filter(|v| !v.is_empty())
            .context("请至少拆出一项工作")?;
        let mode = if project.is_empty() {
            "material"
        } else if args["fix"] == true {
            "fix"
        } else {
            "code"
        };
        if rev > 0 {
            db.execute("UPDATE tasks SET goal_id='e0-self',goal_rev=(SELECT goal_rev FROM goals WHERE id='e0-self') WHERE id=? AND goal_id=''",[task])?;
        }
        let label = if rev > 0 {
            "e0-self"
        } else {
            field(args, "project")
        };
        db.execute(
            "UPDATE work_lists SET mode=?,project=?,base=?,space=? WHERE task_id=?",
            params![mode, label, self.base, self.space, task],
        )?;
        db.execute(
            "UPDATE tasks SET worktree=? WHERE id=?",
            params![self.space, task],
        )?;
        let mut assigned = Vec::new();
        for item in items {
            let title = item.as_str().context("工作项缺少名称")?;
            let key = add(db, task, "do", "work", title, "协调者拆分")?;
            assigned.push(json!({"item_id":key,"title":title,"base":self.base}));
        }
        add(db, task, "check", "environment", "环境检查", "每件都查")?;
        if mode == "fix" {
            add(db, task, "check", "reproduce", "复现用例", "修问题要查")?;
        }
        add(
            db,
            task,
            "check",
            "independent",
            "独立验证",
            "独立核对交回的成果",
        )?;
        add(db, task, "deliver", "commit", "候选提交", "工作树的提交号")?;
        add(
            db,
            task,
            "deliver",
            "checks",
            "宿主检查结果",
            "全部检查的通过凭证",
        )?;
        if rev > 0 {
            add(
                db,
                task,
                "deliver",
                "rollout",
                "合并并换版",
                "改进 e0 需要核对实际运行版本",
            )?;
        }
        resource(db, task, "tree", "工作树", &self.space)?;
        resource(db, task, "branch", "分支", &format!("e0/{}", self.space))?;
        let result = json!({"id":task,"project":label,"base":self.base,"worktree":self.dir.path().join("work"),
            "branch":format!("e0/{}",self.space),"items":assigned});
        let ready = event(db, "work.started", task, member, result.clone())?;
        complete(db, task, "environment", &ready)?;
        for entry in query(db,"SELECT e.data,e.attempt_id,e.member_id FROM events e JOIN jobs j ON j.attempt_id=e.attempt_id
            WHERE e.task_id=? AND e.kind='work.resources' AND j.state='running'", [task])? {
            opened(db,task,field(&entry,"attempt_id"),field(&entry,"member_id"),&parsed(field(&entry,"data")))?;
        }
        Ok(result)
    }
}

pub(crate) fn prepare(db: &Connection, task: &str, args: &Value) -> Result<(String, i64)> {
    ensure!(
        args["items"].as_array().is_some_and(|v| !v.is_empty()),
        "请至少拆出一项工作"
    );
    source(db, task, args)
}

pub(crate) fn resource(
    db: &Connection,
    task: &str,
    kind: &str,
    title: &str,
    key: &str,
) -> Result<()> {
    db.execute("INSERT OR IGNORE INTO work_items(id,list_id,section,kind,title,resource,target_task,created_at)
        SELECT ?,l.task_id,'clean',?,?,?,t.id,? FROM work_lists l JOIN tasks t ON t.flow_id=l.flow_id
        WHERE t.id=? AND l.mode NOT IN ('question','planning')",
        params![id("WI"),kind,title,key,now(),task])?;
    Ok(())
}

pub(crate) fn pending(db: &Connection, task: &str) -> Result<bool> {
    Ok(db.query_row(
        "SELECT EXISTS(SELECT 1 FROM work_items WHERE list_id=? AND completed_at IS NULL)",
        [task],
        |r| r.get(0),
    )?)
}

pub(crate) fn view(db: &Connection, task: &str) -> Result<Value> {
    let mut list = one(
        db,
        "SELECT l.*,t.state,t.group_id,t.goal_id FROM work_lists l JOIN tasks t ON t.id=l.task_id
        WHERE l.flow_id=(SELECT flow_id FROM tasks WHERE id=?)",
        [task],
    )?;
    list["files"] = parsed(field(&list, "files"));
    let mut groups = Vec::new();
    for (section, title) in [
        ("do", "做什么"),
        ("check", "验什么"),
        ("deliver", "交什么"),
        ("clean", "收什么"),
    ] {
        let items = query(
            db,
            "SELECT * FROM work_items WHERE list_id=? AND section=? ORDER BY rowid",
            params![field(&list, "task_id"), section],
        )?;
        let done = items.iter().filter(|v| v["completed_at"].is_i64()).count();
        groups.push(
            json!({"id":section,"title":title,"done":done,"total":items.len(),"items":items}),
        );
    }
    list["groups"] = json!(groups);
    Ok(list)
}

pub(crate) fn available(db: &Connection, task: &str, args: &Value) -> Result<()> {
    let key = required(args, "item_id")?;
    let row = one(db,"SELECT i.owner,i.reserved_group,l.task_id FROM work_items i JOIN work_lists l ON l.task_id=i.list_id
        JOIN tasks t ON t.id=l.task_id JOIN tasks a ON a.flow_id=t.flow_id
        WHERE i.id=? AND a.id=? AND i.section='do' AND t.state IN ('queued','running','waiting')
          AND l.mode IN ('material','code','fix') AND (a.id=t.id OR EXISTS(
            SELECT 1 FROM work_items w WHERE w.list_id=l.task_id AND w.target_task=a.id AND w.section='do'))",
        params![key,task]).context("请先开始工作，再使用这件事进行中的清单项编号")?;
    ensure!(field(&row, "owner").is_empty(), "这一项已有负责人");
    let group = field(args, "group");
    ensure!(
        field(&row, "reserved_group").is_empty() || row["reserved_group"] == group,
        "这一项已为其他临时群保留"
    );
    if !group.is_empty() {
        ensure!(
            !db.query_row(
                "SELECT EXISTS(SELECT 1 FROM work_items WHERE reserved_group=? AND list_id<>?)",
                params![group, field(&row, "task_id")],
                |r| r.get::<_, bool>(0)
            )?,
            "临时群属于另一件事"
        );
    }
    Ok(())
}

pub(crate) fn reserve(db: &Connection, item: &str, group: &str) -> Result<()> {
    db.execute(
        "UPDATE work_items SET reserved_group=? WHERE id=?",
        params![group, item],
    )?;
    Ok(())
}

pub(crate) fn assign(db: &Connection, item: &str, job: &str, owner: &str) -> Result<()> {
    let target: String =
        db.query_row("SELECT task_id FROM jobs WHERE id=?", [job], |r| r.get(0))?;
    ensure!(db.execute("UPDATE work_items SET owner=?,job_id=?,target_task=? WHERE id=? AND owner='' AND section='do'",
        params![owner,job,target,item])?==1,"这一项已有负责人");
    db.execute("UPDATE tasks SET worktree=(SELECT l.space FROM work_lists l JOIN work_items i ON i.list_id=l.task_id WHERE i.id=?) WHERE id=?",
        params![item,target])?;
    event(
        db,
        "work.assigned",
        &target,
        "host",
        json!({"item_id":item,"owner":owner,"job_id":job}),
    )?;
    Ok(())
}

// 委派、等待和结束原回合一起提交。客户端即使在收到工具响应前断开，也不会重派。
pub(crate) fn yield_turn(db: &Connection, job: &str, attempt: &str) -> Result<()> {
    ensure!(queue::returned(db, job, attempt, "")?, "委派回合已失效");
    db.execute(
        "INSERT INTO member_receipts(job_id,publish) VALUES(?,0)",
        [job],
    )?;
    queue::delivered(db, job, attempt)?;
    Ok(())
}

pub(crate) fn context(db: &Connection, task: &str, job: &str) -> Result<String> {
    let Some(row) = query(db,"SELECT l.task_id,l.project,l.base,l.candidate,l.mode FROM work_lists l
        JOIN tasks t ON t.flow_id=l.flow_id WHERE t.id=? AND (t.id=l.task_id OR t.worktree=l.space AND l.space<>'')",[task])?.pop()
        else {return Ok(String::new())};
    if row["mode"] == "question" || row["mode"] == "planning" {
        return Ok("\n问答直接正式回复。要动手先调用 e0_work_start，改 e0 必须指定 e0-self。临时群和委派都要带 item_id，委派成功本回合立即结束。".into());
    }
    let items = query(
        db,
        "SELECT id item_id,title,owner,proof FROM work_items WHERE list_id=?1
        AND section='do' AND (list_id=?2 OR target_task=?2 OR job_id=?3) ORDER BY rowid",
        params![field(&row, "task_id"), task, job],
    )?;
    Ok(format!(
        "\n宿主清单，按未分配的 item_id 派活，派出后由宿主在交回时唤醒。只能在分配的工作树动手。\n{row}\n{}",
        json!(items)
    ))
}

pub(crate) fn member_returned(db: &Connection, job: &str, attempt: &str) -> Result<()> {
    let Some(row) = query(
        db,
        "SELECT i.id,i.list_id,i.owner,j.result,j.kind,l.candidate,h.sender
        FROM work_items i JOIN jobs j ON j.id=i.job_id JOIN work_lists l ON l.task_id=i.list_id
        LEFT JOIN handoffs h ON h.target_job=j.id AND h.kind='delegate'
        WHERE i.job_id=? AND i.completed_at IS NULL AND j.kind IN ('delegate','autonomous')",
        [job],
    )?
    .pop() else {
        return Ok(());
    };
    let task = field(&row, "list_id");
    let proof = event(
        db,
        "work.returned",
        task,
        field(&row, "owner"),
        json!({"item_id":row["id"],"attempt_id":attempt,"job_id":job,"candidate":row["candidate"]}),
    )?;
    db.execute(
        "UPDATE work_items SET proof=?,completed_at=? WHERE job_id=?",
        params![proof, now(), job],
    )?;
    let owner = match row["sender"].as_str() {
        Some(sender) => sender.to_owned(),
        None => crate::goals::owner(db, task)?,
    };
    let prompt = format!(
        "清单项 {} 已交回，凭证 {}，候选 {}。核对后继续未完成的清单，正式回复 e0。\n{}",
        field(&row, "id"),
        proof,
        field(&row, "candidate"),
        field(&row, "result")
    );
    enqueue(db, task, &owner, "work_result", &prompt)?;
    Ok(())
}

pub(crate) fn group_returned(
    db: &Connection,
    target: &str,
    state: &str,
    proof: &str,
    job: &str,
) -> Result<()> {
    let Some(row) = query(
        db,
        "SELECT i.id,l.candidate FROM work_items i JOIN work_lists l ON i.list_id=l.task_id
        WHERE i.target_task=? AND i.section='do' AND i.completed_at IS NULL",
        [target],
    )?
    .pop() else {
        return Ok(());
    };
    if state == "done" {
        db.execute(
            "UPDATE work_items SET proof=?,completed_at=? WHERE id=?",
            params![proof, now(), field(&row, "id")],
        )?;
    }
    let detail = format!(
        "\n清单项 {}，交回状态 {state}，凭证 {proof}，候选 {}。",
        field(&row, "id"),
        field(&row, "candidate")
    );
    db.execute(
        "UPDATE jobs SET prompt=prompt||? WHERE id=? AND state='waiting'",
        params![detail, job],
    )?;
    Ok(())
}

fn complete(db: &Connection, task: &str, kind: &str, proof: &str) -> Result<()> {
    db.execute(
        "UPDATE work_items SET proof=?,completed_at=? WHERE list_id=? AND kind=?",
        params![proof, now(), task, kind],
    )?;
    Ok(())
}

fn checks(db: &Connection, task: &str) -> Result<()> {
    let proof: Option<String> = db
        .query_row(
            "SELECT json_group_array(proof) FROM work_items WHERE list_id=?
        AND section='check' HAVING count(*)>0 AND count(*)=count(completed_at)",
            [task],
            |r| r.get(0),
        )
        .optional()?;
    if let Some(proof) = proof {
        complete(db, task, "checks", &proof)?;
    }
    Ok(())
}

pub(crate) fn verified(db: &Connection, task: &str, entry: &str, result: &Value) -> Result<()> {
    let Some(list) = db
        .query_row(
            "SELECT l.task_id FROM work_lists l JOIN tasks t ON l.space=t.worktree
        WHERE t.id=? AND l.space<>'' AND l.flow_id=t.flow_id",
            [task],
            |r| r.get::<_, String>(0),
        )
        .optional()?
    else {
        return Ok(());
    };
    if result["verdict"] == "supported" && result["stale"] == false {
        complete(db, &list, "independent", entry)?;
        checks(db, &list)?;
    } else {
        db.execute("UPDATE work_items SET proof='',completed_at=NULL WHERE list_id=? AND kind IN ('checks','independent')",[list])?;
    }
    Ok(())
}

// 原生客户端退出后才固定提交。只统计与这次 main 基线的实际差异。
pub(crate) fn candidate(store: &Store, claim: &Value) -> Result<()> {
    let job = field(claim, "job_id");
    let attempt = field(claim, "attempt_id");
    let Some(row)=store.read(|db| Ok(query(db,"SELECT l.* FROM work_lists l JOIN work_items i ON l.task_id=i.list_id
        JOIN jobs j ON j.id=i.job_id WHERE j.id=? AND j.attempt_id=? AND j.state='running' AND i.completed_at IS NULL",
        params![job,attempt])?.pop()))? else {return Ok(())};
    let list = field(&row, "task_id");
    let space = field(&row, "space");
    let dir = store.root.join("trees").join(space);
    environment::managed(&store.root, &dir)?;
    let repo = dir.join("repo");
    let work = dir.join("work");
    let lock = fs::File::open(&repo)?;
    lock.lock()?;
    environment::check_tree(&repo, &work, &format!("e0/{space}"))?;
    let commit = environment::commit(&work, &format!("交回清单项 {}", field(claim, "work_item")))?;
    let base = field(&row, "base");
    let files = environment::git_bytes(
        &work,
        &[
            "diff",
            "--no-ext-diff",
            "--no-textconv",
            "--name-only",
            "-z",
            base,
            &commit,
            "--",
        ],
    )?;
    let changed: Vec<_> = std::str::from_utf8(&files)?
        .split_terminator('\0')
        .collect();
    let tree = environment::git(&work, &["rev-parse", "HEAD^{tree}"])?;
    let inspection = environment::diff_check(&work, base, &commit)?;
    store.receipt(|db| {
        if !queue::current(db,job,attempt)? {return Ok(())}
        let receipt=event(db,"work.candidate",list,"host",json!({"item_id":claim["work_item"],"attempt_id":attempt,
            "commit":commit,"base":base,"tree":tree,"files":changed,"diff_check":inspection}))?;
        db.execute("UPDATE work_lists SET candidate=?,files=? WHERE task_id=?",
            params![commit,json!(changed).to_string(),list])?;
        if row["candidate"]!=commit {
            db.execute("UPDATE work_items SET proof='',completed_at=NULL WHERE list_id=? AND kind IN ('commit','checks','diff','independent')",[list])?;
        }
        if !changed.is_empty() || row["mode"]=="material" {
            complete(db,list,"commit",&commit)?;
        }
        if !changed.is_empty() {
            if !db.query_row("SELECT EXISTS(SELECT 1 FROM work_items WHERE list_id=? AND kind='diff')",[list],|r|r.get::<_,bool>(0))? {
                add(db,list,"check","diff","检查提交差异","候选实际改动了文件")?;
            }
            if inspection {
                complete(db,list,"diff",&receipt)?;
            }
        }
        checks(db,list)
    })
}

pub(crate) fn opened(
    db: &Connection,
    task: &str,
    attempt: &str,
    member: &str,
    data: &Value,
) -> Result<()> {
    resource(db, task, "draft", "草稿目录", &format!("{task}/{member}"))?;
    resource(
        db,
        task,
        "temporary",
        "临时目录",
        required(data, "temporary")?,
    )?;
    resource(
        db,
        task,
        "process",
        "后台进程",
        &format!("{attempt}/{}", data["pid"]),
    )?;
    Ok(())
}

pub(crate) fn cleanup(store: &Store, active: &[String]) -> Result<bool> {
    let rows=store.read(|db|query(db,"SELECT l.*,t.state FROM work_lists l JOIN tasks t ON l.task_id=t.id
        WHERE l.space<>'' AND (t.state IN ('stopped','failed') OR
            t.state='waiting' AND NOT EXISTS(SELECT 1 FROM work_items WHERE list_id=l.task_id AND section<>'clean' AND completed_at IS NULL))
        AND EXISTS(SELECT 1 FROM work_items WHERE list_id=l.task_id AND section='clean' AND completed_at IS NULL)
        AND NOT EXISTS(SELECT 1 FROM tasks x JOIN jobs j ON j.task_id=x.id WHERE x.flow_id=l.flow_id
           AND j.state IN ('queued','running','claimed','waiting'))",[]))?;
    let mut changed = false;
    for row in rows {
        let task = field(&row, "task_id");
        let owners = store.read(|db| {
            query(
                db,
                "SELECT id,group_id FROM tasks WHERE flow_id=?",
                [field(&row, "flow_id")],
            )
        })?;
        if owners
            .iter()
            .any(|o| active.iter().any(|id| o["id"] == *id))
        {
            continue;
        }
        let resources = store.read(|db| {
            query(
                db,
                "SELECT * FROM work_items WHERE list_id=? AND section='clean'
            AND completed_at IS NULL ORDER BY rowid DESC",
                [task],
            )
        })?;
        for resource in resources {
            let kind = field(&resource, "kind");
            let key = field(&resource, "resource");
            match kind {
                "draft" => {
                    let path = store.root.join("drafts").join(key);
                    environment::managed(&store.root, &path)?;
                    if path.exists() {
                        fs::remove_dir_all(path)?;
                    }
                }
                "temporary" => {
                    if Path::new(key).try_exists()? {
                        crate::kernel::sandbox::recover(&store.root)?;
                        ensure!(!Path::new(key).try_exists()?, "命令临时目录仍在使用");
                    }
                }
                "process" => {
                    let owner = owners
                        .iter()
                        .find(|o| o["id"] == resource["target_task"])
                        .context("找不到进程归属")?;
                    crate::native::verify_released(&store.root, field(owner, "group_id"))?;
                }
                "tree" | "branch" => {
                    let dir = store.root.join("trees").join(field(&row, "space"));
                    environment::managed(&store.root, &dir)?;
                    if dir.exists() {
                        fs::remove_dir_all(dir)?;
                    }
                }
                _ => anyhow::bail!("未知清理项 {kind}"),
            }
            store.receipt(|db|{
                let proof=event(db,"work.cleaned",task,"host",json!({"item_id":resource["id"],"kind":kind,"resource":key}))?;
                db.execute("UPDATE work_items SET proof=?,completed_at=? WHERE id=? AND completed_at IS NULL",
                    params![proof,now(),field(&resource,"id")])?;
                if !pending(db,task)? {
                    queue::settle(db,task,"")?;
                }
                Ok(())
            })?;
            changed = true;
        }
    }
    Ok(changed)
}

#[cfg(test)]
mod tests;

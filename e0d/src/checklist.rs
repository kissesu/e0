//! 清单归原始委托。成员只能领取工作，检查、交付和回收由宿主凭回执记账。
use crate::{control, db::*, environment, queue};
use anyhow::{Context, Result, ensure};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};
use std::{fs, path::Path};
use tempfile::TempDir;

pub(crate) mod check;
pub(crate) mod ledger;
pub(crate) mod preflight;
pub(crate) mod review;
mod rules;
pub(crate) use rules::edit;

pub(crate) fn add(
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

pub(crate) fn create(db: &Connection, task: &str) -> Result<bool> {
    Ok(db.execute(
        "INSERT OR IGNORE INTO work_lists(task_id,flow_id,source,created_at)
        SELECT id,flow_id,source,created_at FROM tasks WHERE id=?",
        [task],
    )? == 1)
}

pub(crate) fn receive(db: &Connection, task: &str) -> Result<()> {
    if create(db, task)? {
        add(
            db,
            task,
            "deliver",
            "reply",
            "正式回复",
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

pub(crate) fn reply(
    db: &Connection,
    task: &str,
    source: &str,
    message: &str,
    kind: &str,
) -> Result<()> {
    // 问答有时只发一张待决定卡。动手工作仍须另发正式回复。
    db.execute("UPDATE work_items SET proof=?1,completed_at=?2 WHERE kind='reply' AND completed_at IS NULL
        AND list_id=(SELECT task_id FROM work_lists WHERE task_id=?3 AND source=?4 AND mode<>'planning'
          AND (mode='question' OR ?5='answer'))",
        params![message,now(),task,source,kind])?;
    Ok(())
}

pub(crate) fn revise(db: &Connection, task: &str) -> Result<()> {
    let Some(list) = query(db, "SELECT * FROM work_lists WHERE task_id=?", [task])?.pop() else {
        return Ok(());
    };
    if retiring(db, task)? {
        ensure!(!db.query_row("SELECT EXISTS(SELECT 1 FROM work_items WHERE list_id=? AND section='clean' AND completed_at IS NULL)",[task],|r|r.get::<_,bool>(0))?,
            "正收回上一版的资源，请稍后重开");
        event(db, "work.reopened", task, "host", view(db, task)?)?;
        preflight::clear(db, task)?;
        db.execute(
            "DELETE FROM work_turns WHERE item_id IN (SELECT id FROM work_items WHERE list_id=?)",
            [task],
        )?;
        db.execute(
            "DELETE FROM work_items WHERE list_id=? AND kind<>'reply'",
            [task],
        )?;
        db.execute("UPDATE work_lists SET mode='planning',space='',base='',project='',candidate='',files='[]' WHERE task_id=?",[task])?;
        db.execute("UPDATE tasks SET worktree='' WHERE id=?", [task])?;
    } else if !field(&list, "space").is_empty() {
        db.execute("UPDATE work_blocks SET pending='' WHERE list_id=?", [task])?;
        // 整个目标换修订时每个活跃群都会单独重新判断。已接手的群保留归属，过期移交没有执行权。
        let goal_changed = db.query_row(
            "SELECT EXISTS(SELECT 1 FROM tasks t JOIN goals g ON t.goal_id=g.id
            WHERE t.id=? AND t.goal_rev<>g.goal_rev)",
            [task],
            |r| r.get::<_, bool>(0),
        )?;
        for child in query(db,"SELECT DISTINCT target_task FROM work_items WHERE list_id=?1 AND section='do'
            AND target_task NOT IN ('',?1) AND NOT (?2 AND EXISTS(SELECT 1 FROM group_delegations d
                WHERE d.target_job=work_items.job_id AND d.mode='delegate' AND d.state IN ('claimed','progress') AND d.returned_at IS NULL))",params![task,goal_changed])? {
            control::stop_by(db,field(&child,"target_task"),"上游工作依据已变化","host")?;
        }
        db.execute("UPDATE work_items SET owner='',target_task='',job_id='',proof='',completed_at=NULL WHERE list_id=?1 AND section='do'
            AND (target_task=?1 OR NOT EXISTS(SELECT 1 FROM tasks t WHERE t.id=work_items.target_task AND t.state IN ('running','queued','waiting')))",[task])?;
        db.execute(
            "DELETE FROM work_turns WHERE item_id IN (SELECT id FROM work_items
            WHERE list_id=? AND section='do' AND owner='')",
            [task],
        )?;
    }
    invalidate_candidate(db, task)
}

// 问答入口和实际执行共用同一范围。建项目标的原话与答复决策不属于普通问答。
pub(crate) const ORDINARY_QUESTION: &str = "t.origin='human' AND h.role='human' AND h.task_id=t.id
    AND h.group_id='core' AND h.intent<>'team_error'
    AND NOT EXISTS(SELECT 1 FROM decisions d WHERE d.message_id=h.reply_to)
    AND (t.goal_id='' OR EXISTS(SELECT 1 FROM goals g WHERE g.id=t.goal_id
        AND g.state='active' AND g.origin_id<>h.id))";

pub(crate) const ANSWER_CORRECTION: &str =
    "SELECT c.id FROM events c JOIN events d ON d.id=c.corrects AND d.task_id=c.task_id
    WHERE c.task_id=m.task_id AND c.kind='result.correction'
      AND json_extract(c.data,'$.category')='team_error'
      AND ((d.kind='message.delivered' AND json_extract(d.data,'$.message_id')=m.id)
         OR EXISTS (SELECT 1 FROM artifacts a WHERE a.task_id=c.task_id AND a.message_id=m.id
                    AND a.id=json_extract(c.data,'$.artifact')))
    ORDER BY c.seq DESC LIMIT 1";

pub(crate) fn require_work(db: &Connection, message: &str) -> Result<Value> {
    let row = one(db,&format!("SELECT t.id,t.source,t.goal_id,t.state,m.reply_to FROM messages m JOIN tasks t ON t.id=m.task_id
        JOIN messages h ON h.id=m.reply_to AND h.goal_id=m.goal_id
        WHERE m.id=? AND m.role='core' AND m.kind='answer' AND m.group_id='core'
          AND t.group_id='core' AND t.public=0 AND {ORDINARY_QUESTION}
          AND NOT EXISTS({ANSWER_CORRECTION})
          AND NOT EXISTS(SELECT 1 FROM messages c WHERE c.reply_to=m.id AND c.role='human' AND c.intent='team_error')"), [message])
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
        &format!(
            "{}指定这件事要动手处理。请按原话调用 e0_work_start 拆分清单，再按清单项委派。",
            person(db)?
        ),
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

pub(crate) fn granted(db: &Connection, goal: &str, project: &str) -> Result<bool> {
    let grant = control::grants(db, goal)?;
    Ok(Path::new(project).is_absolute()
        && grant["roots"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .any(|root| Path::new(project).starts_with(root)))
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
    let self_source = db
        .query_row(
            "SELECT json_extract(body,'$.directory')=? FROM approval_policy WHERE kind='source'",
            [project],
            |r| r.get::<_, Option<bool>>(0),
        )
        .optional()?
        .flatten()
        == Some(true);
    if project == "e0-self" || goal == "e0-self" || self_source && goal.is_empty() {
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
    ensure!(granted(db, goal, project)?, "项目不在目标的已授权目录内");
    Ok((project.to_owned(), 0))
}

// 在写事务外准备。只有登记、操作回执和外层事务一起提交后才交出目录所有权。
pub(crate) struct Start {
    pub dir: TempDir,
    _lease: fs::File,
    project: String,
    source_rev: i64,
    blocked: Option<&'static str>,
    base: String,
    space: String,
}

impl Start {
    pub(crate) fn prepare(store: &Store, project: String, source_rev: i64) -> Result<Self> {
        Self::from_main(store, project, source_rev, |project, dir| {
            // 只读取获准项目的 main，不改原仓库的分支、索引、工作树或未提交文件。
            environment::git(
                dir,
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
                    project,
                    "repo",
                ],
            )?;
            environment::git(
                &dir.join("repo"),
                &["rev-parse", "--verify", "refs/heads/main^{commit}"],
            )
        })
    }

    pub(crate) fn from_main(
        store: &Store,
        project: String,
        source_rev: i64,
        main: impl FnOnce(&str, &Path) -> Result<String>,
    ) -> Result<Self> {
        let root = &store.root;
        let trees = root.join("trees");
        environment::managed(root, &trees)?;
        fs::create_dir_all(&trees)?;
        let dir = tempfile::Builder::new()
            .prefix("W-")
            .rand_bytes(16)
            .tempdir_in(&trees)?;
        let space = dir.path().file_name().unwrap().to_str().unwrap().to_owned();
        let lease = fs::File::open(dir.path())?;
        lease.try_lock()?;
        fs::write(dir.path().join(".owner"), &store.dataset)?;
        let repo = dir.path().join("repo");
        let base = if project.is_empty() {
            environment::init(&repo)?;
            environment::git(&repo, &["rev-parse", "HEAD"])?
        } else {
            let checked = control::check_scope(root, &json!({"roots":[project]}))?;
            ensure!(checked["roots"][0] == project, "项目目录已改变位置");
            let original = Path::new(&project);
            ensure!(
                environment::git(original, &["rev-parse", "--show-toplevel"])? == project,
                "请指定项目仓库根目录"
            );
            main(&project, dir.path())?
        };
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
        let blocked = preflight::probe(
            store,
            dir.path().join("work/desktop/package.json").is_file(),
        );
        Ok(Self {
            blocked,
            dir,
            _lease: lease,
            project,
            source_rev,
            base,
            space,
        })
    }

    pub(crate) fn revert(&self, merge: &str, title: &str) -> Result<Candidate> {
        let dir = self.dir.path();
        let work = dir.join("work");
        environment::git(&work, &["revert", "--no-commit", "-m", "1", merge])?;
        environment::git(
            &work,
            &[
                "commit",
                "-q",
                "-m",
                &format!("{title}\n\n撤销合并 {merge}"),
            ],
        )?;
        let commit = environment::git(&work, &["rev-parse", "HEAD"])?;
        Candidate::inspect(
            dir,
            &self.space,
            &self.base,
            commit,
            self.blocked,
            |_, _| Ok(None),
        )
    }

    pub(crate) fn register(
        &self,
        db: &Connection,
        task: &str,
        member: &str,
        args: &Value,
    ) -> Result<Value> {
        let automatic = member == "host";
        if automatic {
            create(db, task)?;
        }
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
            let reason = if automatic {
                "宿主立项"
            } else {
                "协调者拆分"
            };
            let key = add(db, task, "do", "work", title, reason)?;
            assigned.push(json!({"item_id":key,"title":title,"base":self.base}));
        }
        add(db, task, "check", "environment", "环境检查", "每件都查")?;
        if mode == "fix" {
            add(
                db,
                task,
                "check",
                "reproduce",
                "复现用例",
                "改代码都要，修复前失败且修复后通过",
            )?;
        }
        add(
            db,
            task,
            "check",
            "independent",
            "独立验证",
            if mode == "material" {
                "独立核对交回的成果"
            } else {
                "改代码都要"
            },
        )?;
        rules::apply(db, task, mode, &[])?;
        if !automatic {
            add(db, task, "deliver", "commit", "候选提交", "工作树的提交号")?;
            add(
                db,
                task,
                "deliver",
                "checks",
                "宿主检查结果",
                "全部检查的通过凭证",
            )?;
        }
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
        let mut result = json!({"id":task,"project":label,"base":self.base,"source_rev":rev,"worktree":self.dir.path().join("work"),
            "branch":format!("e0/{}",self.space),"items":assigned});
        let ready = event(db, "work.started", task, member, result.clone())?;
        if let Some(code) = self.blocked {
            preflight::block(db, task, code)?;
            if !automatic {
                enqueue(
                    db,
                    task,
                    member,
                    "work_resume",
                    "环境已恢复，继续分派原清单中未完成的工作。",
                )?;
            }
            result["end_turn"] = true.into();
            result["blocked"] = preflight::action(code).into();
        } else {
            complete(db, task, "environment", &ready)?;
        }
        if automatic {
            return Ok(result);
        }
        resource(db, task, "draft", "草稿目录", &format!("{task}/{member}"))?;
        for entry in query(db,"SELECT e.data,e.attempt_id,e.member_id FROM events e JOIN jobs j ON j.attempt_id=e.attempt_id
            WHERE e.task_id=? AND e.kind='work.resources' AND j.state='running'", [task])? {
            opened(db,task,field(&entry,"attempt_id"),field(&entry,"member_id"),&parsed(field(&entry,"data")))?;
        }
        Ok(result)
    }
}

// 建仓期间宿主中断，事务没有接管的目录只凭本库标记和空闲租约回收。
pub(crate) fn recover(store: &Store) -> Result<()> {
    let trees = store.root.join("trees");
    environment::managed(&store.root, &trees)?;
    if !trees.try_exists()? {
        return Ok(());
    }
    for entry in fs::read_dir(trees)? {
        let entry = entry?;
        let name = entry.file_name();
        let Some(space) = name.to_str().filter(|name| name.starts_with("W-")) else {
            continue;
        };
        let dir = entry.path();
        let marker = dir.join(".owner");
        if !entry.file_type()?.is_dir()
            || !marker.symlink_metadata().is_ok_and(|m| m.is_file())
            || fs::read(&marker)? != store.dataset.as_bytes()
        {
            continue;
        }
        let lease = fs::File::open(&dir)?;
        match lease.try_lock() {
            Err(fs::TryLockError::WouldBlock) => continue,
            Err(error) => return Err(error.into()),
            Ok(()) => {}
        }
        if !store.read(|db| {
            Ok(db.query_row(
                "SELECT EXISTS(SELECT 1 FROM work_lists WHERE space=?)",
                [space],
                |r| r.get::<_, bool>(0),
            )?)
        })? {
            fs::remove_dir_all(dir)?;
        }
    }
    Ok(())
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
        "SELECT l.*,t.rev,t.state,t.group_id,t.goal_id FROM work_lists l JOIN tasks t ON t.id=l.task_id
        WHERE l.flow_id=(SELECT flow_id FROM tasks WHERE id=?)",
        [task],
    )?;
    list["files"] = parsed(field(&list, "files"));
    if let Some(row) = query(
        db,
        "SELECT code,reason,issue FROM work_blocks WHERE list_id=?",
        [field(&list, "task_id")],
    )?
    .pop()
    {
        list["blocked"] = row;
    }
    let mut groups = Vec::new();
    for (section, title) in [
        ("do", "做什么"),
        ("check", "验什么"),
        ("deliver", "交什么"),
        ("clean", "收什么"),
    ] {
        let mut items = query(
            db,
            "SELECT i.*,EXISTS(SELECT 1 FROM work_rules r WHERE i.kind='custom' AND r.id=i.resource AND r.origin=i.list_id) new_rule
             FROM work_items i WHERE list_id=? AND section=? ORDER BY i.rowid",
            params![field(&list, "task_id"), section],
        )?;
        if let Some(reply) = items.iter_mut().find(|i| i["kind"] == "reply") {
            reply["title"] = format!("回复 {}", person(db)?).into();
        }
        let done = items.iter().filter(|v| v["completed_at"].is_i64()).count();
        groups.push(
            json!({"id":section,"title":title,"done":done,"total":items.len(),"items":items}),
        );
    }
    if let Some(state) = query(
        db,
        "SELECT stage,merged,suite FROM work_merges WHERE list_id=?",
        [field(&list, "task_id")],
    )?
    .pop()
    {
        list["merge"] = state;
    }
    if rules::editable(&list) {
        list["rule"] = rules::preview(db, &list)?;
    }
    list["groups"] = json!(groups);
    list["ledger"] = ledger::entry(db, field(&list, "task_id"))?;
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
                "SELECT EXISTS(SELECT 1 FROM work_items WHERE reserved_group=? AND
                   (list_id<>? OR (id<>? AND owner='')))",
                params![group, field(&row, "task_id"), key],
                |r| r.get::<_, bool>(0)
            )?,
            "临时群须先接手本次为它预留的清单项"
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

pub(crate) fn assign(
    db: &Connection,
    item: &str,
    job: &str,
    owner: &str,
    source: &str,
) -> Result<()> {
    let target: String =
        db.query_row("SELECT task_id FROM jobs WHERE id=?", [job], |r| r.get(0))?;
    ensure!(db.execute("UPDATE work_items SET owner=?,job_id=?,target_task=? WHERE id=? AND owner='' AND section='do'",
        params![owner,job,target,item])?==1,"这一项已有负责人");
    db.execute(
        "INSERT INTO work_turns(job_id,item_id,source_job) VALUES(?,?,?)",
        params![job, item, source],
    )?;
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

pub(crate) fn resume_owner(db: &Connection, prior: &str, next: &str) -> Result<()> {
    db.execute("INSERT INTO work_turns(job_id,item_id,source_job)
        SELECT j.id,w.item_id,w.source_job FROM work_turns w JOIN work_items i ON i.id=w.item_id
        JOIN jobs j ON j.id=?1 JOIN jobs p ON p.id=w.job_id AND p.task_id=j.task_id AND p.member_id=j.member_id
        WHERE w.job_id=?2 AND i.target_task=j.task_id AND i.completed_at IS NULL",params![next,prior])?;
    Ok(())
}

// 授权收窄会撤回当前回合。仅当前仍由同一收件人负责的委派可以接续。
pub(crate) fn reconsider(db: &Connection, task: &str, next: &str) -> Result<()> {
    if let Some(row) = query(
        db,
        "SELECT i.job_id FROM work_items i JOIN jobs j ON j.id=?2
        JOIN group_delegations d ON d.target_task=i.target_task AND d.target_job=i.job_id
        WHERE i.target_task=?1 AND i.completed_at IS NULL AND d.returned_at IS NULL
          AND d.recipient=j.member_id AND i.owner=d.to_group AND d.state<>'pending'",
        params![task, next],
    )?
    .pop()
    {
        resume_owner(db, field(&row, "job_id"), next)?;
    }
    for row in query(
        db,
        "SELECT d.id,d.sender,j.prompt,t.rev FROM group_delegations d
        JOIN work_items i ON i.job_id=d.target_job JOIN jobs j ON j.id=d.return_job
        JOIN tasks t ON t.id=d.source_task WHERE d.source_task=? AND d.mode='delegate'
          AND d.returned_at IS NULL AND j.state='stopped' AND i.completed_at IS NULL",
        [task],
    )? {
        let wait = enqueue(
            db,
            task,
            field(&row, "sender"),
            "group_result",
            field(&row, "prompt"),
        )?;
        db.execute("UPDATE jobs SET state='waiting' WHERE id=?", [&wait])?;
        db.execute(
            "UPDATE group_delegations SET source_rev=?,return_job=?,source_job=? WHERE id=?",
            params![row["rev"].as_i64(), wait, next, field(&row, "id")],
        )?;
    }
    Ok(())
}

// 委派、等待和结束原回合一起提交。客户端即使在收到工具响应前断开，也不会重派。
pub(crate) fn yield_turn(db: &Connection, job: &str, attempt: &str) -> Result<()> {
    if let Some(row) = query(
        db,
        "SELECT j.task_id,b.reason FROM jobs j JOIN tasks t ON j.task_id=t.id
        JOIN work_lists l ON l.flow_id=t.flow_id JOIN work_blocks b ON b.list_id=l.task_id
        WHERE j.id=? AND j.attempt_id=? AND b.pending<>''",
        params![job, attempt],
    )?
    .pop()
    {
        return queue::requeue(
            db,
            job,
            attempt,
            field(&row, "task_id"),
            field(&row, "reason"),
            None,
        );
    }
    ensure!(queue::returned(db, job, attempt, "")?, "委派回合已失效");
    db.execute(
        "INSERT INTO member_receipts(job_id,publish) VALUES(?,0)",
        [job],
    )?;
    queue::delivered(db, job, attempt)?;
    Ok(())
}

pub(crate) fn context(db: &Connection, task: &str, job: &str) -> Result<String> {
    let Some(row) = query(db,"SELECT l.task_id,l.project,l.base,l.candidate,l.mode,t.origin FROM work_lists l
        JOIN tasks t ON t.flow_id=l.flow_id WHERE t.id=? AND (t.id=l.task_id OR t.worktree=l.space AND l.space<>'')",[task])?.pop()
        else {return Ok(String::new())};
    if row["mode"] == "question" || row["mode"] == "planning" {
        return Ok("\n问答直接正式回复。要动手先调用 e0_work_start，改 e0 必须指定 e0-self。临时群和委派都要带 item_id，委派成功本回合立即结束。".into());
    }
    let items = query(
        db,
        "SELECT id item_id,title,owner,proof FROM work_items WHERE list_id=?1
        AND section='do' AND (list_id=?2 OR target_task=?2 OR job_id=?3 OR owner='') ORDER BY rowid",
        params![field(&row, "task_id"), task, job],
    )?;
    let checks = query(
        db,
        "SELECT id item_id,kind,title,reason,resource,proof FROM work_items WHERE list_id=? AND section='check'
        AND (kind='host' OR completed_at IS NULL) ORDER BY rowid",
        [field(&row, "task_id")],
    )?;
    let extra = if checks.iter().any(|i| i["kind"] == "custom") {
        "清单中 kind 为 custom 的每一项都要由独立验证者实测，在 e0_verification_submit 的 checks 数组逐项填写 item_id 与 observed（摘录本次成功工具的原始输出）。"
    } else {
        ""
    };
    let fix = if row["mode"] == "fix" {
        "这是修复任务。先写复现用例，再改实现。用 e0_check 的 reproduce 提交目标和完整用例名，由宿主用同一用例核对基线失败、候选通过。"
    } else {
        ""
    };
    if row["origin"] == "improvement" && row["mode"] == "code" {
        return Ok(format!(
            "\n宿主已生成撤销提交。只读核对本版候选，无需正式回复。全量只在合并队列运行。{extra}\n{row}\n{}\n待验项和宿主凭证\n{}",
            json!(items),
            json!(checks)
        ));
    }
    if row["origin"] == "improvement" {
        return Ok(format!(
            "\n宿主已立项。工程师只在分配的工作树修复，交回后由宿主安排独立验证，无需正式回复。{fix}全量只在合并队列运行。{extra}\n{row}\n{}\n待验项和宿主凭证\n{}",
            json!(items),
            json!(checks)
        ));
    }
    Ok(format!(
        "\n宿主清单，按未分配的 item_id 派活，派出后由宿主在交回时唤醒。只能在分配的工作树动手。{fix}\n{row}\n{}\n待验项及宿主检查凭证，可用相同参数调用 e0_check 读取或补验。规则指定的检查由宿主执行，全量只在合并队列运行。协调者在最终交回后同轮发起所需的补充检查和 e0_verify_request，资料任务请留下正式答复。全部通过时宿主直接交付，不再唤醒。{extra}\n{}",
        json!(items),
        json!(checks)
    ))
}

pub(crate) fn member_returned(db: &Connection, job: &str, attempt: &str) -> Result<()> {
    let Some(row) = query(db,
        "SELECT i.id,i.list_id,i.owner,j.result,l.candidate,w.source_job,s.task_id,s.member_id
         FROM work_turns w JOIN work_items i ON w.item_id=i.id JOIN jobs j ON j.id=w.job_id
         JOIN jobs s ON s.id=w.source_job JOIN tasks parent ON parent.id=s.task_id AND parent.rev=s.rev
         JOIN work_lists l ON l.task_id=i.list_id
         WHERE w.job_id=? AND i.target_task=j.task_id AND i.completed_at IS NULL AND i.owner=j.member_id
         AND parent.state IN ('running','queued','waiting')
         AND (j.kind='work_fix' OR NOT EXISTS(SELECT 1 FROM handoffs h WHERE h.source_job=j.id AND h.kind IN ('check','verify')))
         AND NOT EXISTS(SELECT 1 FROM work_turns n JOIN jobs b ON b.id=n.job_id
             WHERE n.item_id=i.id AND b.state IN ('queued','claimed','running','waiting'))",
        [job])?.pop() else {return Ok(())};
    let proof = event(
        db,
        "work.returned",
        field(&row, "list_id"),
        field(&row, "owner"),
        json!({"item_id":row["id"],"attempt_id":attempt,"job_id":job,"candidate":row["candidate"]}),
    )?;
    db.execute(
        "UPDATE work_items SET proof=?,completed_at=? WHERE id=?",
        params![proof, now(), field(&row, "id")],
    )?;
    if row["source_job"] == job {
        return Ok(());
    }
    let prompt = format!(
        "清单项 {} 已交回，凭证 {}，候选 {}。核对后继续未完成的清单。最后一项交回后请求独立验证，本回合留下正式答复，宿主待同版复核齐全再交付。\n{}",
        field(&row, "id"),
        proof,
        field(&row, "candidate"),
        field(&row, "result")
    );
    let next = enqueue(
        db,
        field(&row, "task_id"),
        field(&row, "member_id"),
        "work_result",
        &prompt,
    )?;
    resume_owner(db, field(&row, "source_job"), &next)?;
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
        "SELECT i.id,l.candidate,d.source_job FROM work_items i JOIN work_lists l ON i.list_id=l.task_id
        JOIN group_delegations d ON d.target_task=i.target_task AND d.target_job=i.job_id
        WHERE i.target_task=? AND d.return_job=? AND i.section='do' AND i.completed_at IS NULL",
        params![target,job],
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
    resume_owner(db, field(&row, "source_job"), job)?;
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

pub(crate) fn complete(db: &Connection, task: &str, kind: &str, proof: &str) -> Result<()> {
    db.execute(
        "UPDATE work_items SET proof=?,completed_at=? WHERE list_id=? AND kind=?",
        params![proof, now(), task, kind],
    )?;
    Ok(())
}

pub(crate) fn checks(db: &Connection, task: &str) -> Result<()> {
    let proof: Option<String> = db
        .query_row(
            "SELECT json_object('commit',l.candidate,'rev',t.rev,'receipts',json_group_array(i.proof),
              'tree_hash',(SELECT json_extract(e.data,'$.tree_hash') FROM events e WHERE e.kind='work.candidate'
                 AND e.task_id=l.task_id AND json_extract(e.data,'$.space')=l.space ORDER BY e.seq DESC LIMIT 1))
             FROM work_items i JOIN work_lists l ON i.list_id=l.task_id JOIN tasks t ON t.id=l.task_id
             WHERE i.list_id=? AND i.section='check' HAVING count(*)>0 AND count(*)=count(i.completed_at)",
            [task],
            |r| r.get(0),
        )
        .optional()?;
    if let Some(proof) = proof {
        complete(db, task, "checks", &proof)?;
    }
    Ok(())
}

fn invalidate_candidate(db: &Connection, task: &str) -> Result<()> {
    review::discard(db, task)?;
    crate::kernel::merge::withdraw(db, task)?;
    db.execute(
        "UPDATE work_items SET proof='',completed_at=NULL WHERE list_id=? AND
        (section='check' AND kind<>'environment' OR section='deliver')",
        [task],
    )?;
    Ok(())
}

// 包含基线历史，原仓库后来移走也能单独取出交付提交。临时包与工作树同寿命。
fn package(dir: &Path, space: &str, commit: &str) -> Result<Value> {
    let name = format!("{commit}.bundle");
    let file = dir.join(&name);
    let path = file.to_str().context("候选路径无效")?;
    let repo = dir.join("repo");
    let branch = format!("refs/heads/e0/{space}");
    environment::git(&repo, &["bundle", "create", "-q", path, &branch])?;
    ensure!(
        environment::git(&repo, &["bundle", "list-heads", path])? == format!("{commit} {branch}"),
        "保存期间候选已变化"
    );
    fs::File::open(&file)?.sync_all()?;
    fs::File::open(dir)?.sync_all()?;
    Ok(json!({"file":name,"sha256":environment::digest(&file)?}))
}

fn register_package(db: &Connection, task: &str, info: &Value) -> Result<()> {
    let file = required(info, "file")?;
    db.execute("UPDATE work_items SET kind='backup',title='旧备份' WHERE list_id=? AND kind='package' AND resource<>? AND completed_at IS NULL",
        params![task,file])?;
    resource(db, task, "package", "候选包", file)
}

// 原生客户端退出后才固定提交。只统计与这次 main 基线的实际差异。
pub(crate) fn candidate(store: &Store, claim: &Value) -> Result<()> {
    let job = field(claim, "job_id");
    let attempt = field(claim, "attempt_id");
    let Some(row)=store.read(|db| Ok(query(db,"SELECT l.* FROM work_lists l JOIN work_items i ON l.task_id=i.list_id
        JOIN jobs j ON j.task_id=i.target_task AND j.id=? WHERE i.id=? AND j.attempt_id=? AND j.state='running'",
        params![job,field(claim,"work_item"),attempt])?.pop()))? else {return Ok(())};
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
    let blocked = preflight::probe(store, work.join("desktop/package.json").is_file());
    let candidate = Candidate::inspect(
        &dir,
        space,
        field(&row, "base"),
        commit,
        blocked,
        |hash, tree| store.read(|db| check::diff(db, list, hash, tree)),
    )?;
    store.receipt(|db| {
        if queue::current(db, job, attempt)? {
            candidate.record(db, list, field(claim, "work_item"), attempt)?;
        }
        Ok(())
    })
}

// 宿主生成的撤销提交和成员交回走相同的差异检查、打包和清单登记。
pub(crate) struct Candidate {
    space: String,
    base: String,
    commit: String,
    changed: Vec<String>,
    tree: String,
    hash: String,
    blocked: Option<&'static str>,
    reused: bool,
    inspection: bool,
    pack: Value,
}

impl Candidate {
    fn inspect(
        dir: &Path,
        space: &str,
        base: &str,
        commit: String,
        blocked: Option<&'static str>,
        cached: impl FnOnce(&str, &str) -> Result<Option<bool>>,
    ) -> Result<Self> {
        let work = dir.join("work");
        let files = environment::git_bytes(
            &work,
            &[
                "diff",
                "--no-ext-diff",
                "--no-textconv",
                "--no-renames",
                "--name-only",
                "-z",
                base,
                &commit,
                "--",
            ],
        )?;
        let changed: Vec<_> = std::str::from_utf8(&files)?
            .split_terminator('\0')
            .map(str::to_owned)
            .collect();
        let tree = environment::git(&work, &["rev-parse", "HEAD^{tree}"])?;
        let hash = environment::tree_hash(&work)?;
        let cached = cached(&hash, &tree)?;
        let inspection = match cached {
            Some(passed) => passed,
            None => environment::diff_check(&work, base, &commit)?,
        };
        let pack = if commit != base {
            package(dir, space, &commit)?
        } else {
            Value::Null
        };
        Ok(Self {
            space: space.into(),
            base: base.into(),
            commit,
            changed,
            tree,
            hash,
            blocked,
            reused: cached.is_some(),
            inspection,
            pack,
        })
    }

    fn record(&self, db: &Connection, list: &str, item: &str, attempt: &str) -> Result<String> {
        let Self {
            space,
            base,
            commit,
            changed,
            tree,
            hash,
            blocked,
            reused,
            inspection,
            pack,
        } = self;
        let inspection = *inspection;
        let previous=one(db,"SELECT l.candidate,l.mode,t.rev,(SELECT data FROM events e
            WHERE e.kind='work.candidate' AND e.task_id=l.task_id AND json_extract(e.data,'$.space')=l.space ORDER BY seq DESC LIMIT 1) proof
            FROM work_lists l JOIN tasks t ON t.id=l.task_id
            WHERE l.task_id=? AND l.space=?",params![list,space])?;
        let receipt = event(
            db,
            "work.candidate",
            list,
            "host",
            json!({"space":space,"item_id":item,"attempt_id":attempt,
            "environment":blocked.is_none(),"diff_reused":reused,
            "rev":previous["rev"],"commit":commit,"base":base,"tree":tree,"tree_hash":hash,"files":changed,"diff_check":inspection,"package":pack}),
        )?;
        db.execute(
            "UPDATE work_lists SET candidate=?,files=? WHERE task_id=?",
            params![commit, json!(changed).to_string(), list],
        )?;
        check::save_diff(db, list, hash, tree, &receipt, inspection)?;
        if !pack.is_null() {
            register_package(db, list, pack)?;
        }
        let prior = parsed(field(&previous, "proof"));
        if previous["candidate"] != *commit
            || prior["tree_hash"] != *hash
            || prior["rev"] != previous["rev"]
        {
            invalidate_candidate(db, list)?;
            if previous["mode"] != "material" {
                rules::generate(
                    db,
                    list,
                    &changed.iter().map(String::as_str).collect::<Vec<_>>(),
                )?;
            }
            check::restore(db, list, hash)?;
        }
        if let Some(code) = blocked {
            preflight::block(db, list, code)?;
        } else if !db.query_row(
            "SELECT EXISTS(SELECT 1 FROM work_blocks WHERE list_id=?)",
            [list],
            |r| r.get::<_, bool>(0),
        )? {
            complete(db, list, "environment", &receipt)?;
        }
        if !changed.is_empty() || previous["mode"] == "material" {
            complete(db, list, "commit", commit)?;
        }
        if !changed.is_empty() {
            if !db.query_row(
                "SELECT EXISTS(SELECT 1 FROM work_items WHERE list_id=? AND kind='diff')",
                [list],
                |r| r.get::<_, bool>(0),
            )? {
                add(
                    db,
                    list,
                    "check",
                    "diff",
                    "检查提交差异",
                    "候选实际改动了文件",
                )?;
            }
            if inspection {
                complete(db, list, "diff", &receipt)?;
            }
        }
        checks(db, list)?;
        Ok(receipt)
    }

    pub(crate) fn hand_back(&self, db: &Connection, list: &str, item: &str) -> Result<&str> {
        let receipt = self.record(db, list, item, "")?;
        db.execute(
            "UPDATE work_items SET owner='host',proof=?,completed_at=? WHERE id=?",
            params![receipt, now(), item],
        )?;
        Ok(&self.hash)
    }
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

const READY: &str = "SELECT l.*,t.state,t.rev FROM work_lists l JOIN tasks t ON t.id=l.task_id
    WHERE l.space<>'' AND (t.state IN ('stopped','failed') OR
        t.state='waiting' AND NOT EXISTS(SELECT 1 FROM work_items WHERE list_id=l.task_id AND section<>'clean' AND completed_at IS NULL)
        AND (t.origin='improvement' OR EXISTS(SELECT 1 FROM work_items i JOIN messages m ON m.id=i.proof JOIN outbox o ON o.message_id=m.id
            WHERE i.list_id=l.task_id AND i.kind='reply' AND m.task_id=l.task_id AND m.reply_to=l.source
            AND m.kind='answer' AND m.role='core' AND o.kind='answer' AND o.receiver='human'))
        AND (l.mode='material' OR EXISTS(SELECT 1 FROM work_merges q WHERE q.list_id=l.task_id AND q.rev=t.rev
            AND q.candidate=l.candidate AND q.space=l.space AND q.stage IN ('merged','released'))))
    AND EXISTS(SELECT 1 FROM work_items WHERE list_id=l.task_id AND section='clean' AND completed_at IS NULL)
    AND NOT EXISTS(SELECT 1 FROM tasks x JOIN jobs j ON j.task_id=x.id WHERE x.flow_id=l.flow_id
       AND j.state IN ('queued','running','claimed','waiting'))";

pub(crate) fn retiring(db: &Connection, task: &str) -> Result<bool> {
    Ok(db.query_row(
        "SELECT EXISTS(SELECT 1 FROM work_lists l JOIN events e ON e.task_id=l.task_id
        WHERE l.task_id=? AND e.kind='work.retiring' AND json_extract(e.data,'$.space')=l.space)",
        [task],
        |r| r.get(0),
    )?)
}

// 所有权交给归档后才能删除独立仓库。回收中断后按持久回执逐项接着做。
fn preserve(store: &Store, row: &Value, dir: &Path) -> Result<bool> {
    let task = field(row, "task_id");
    let space = field(row, "space");
    if let Some(entry) = store.read(|db| {
        Ok(query(
            db,
            "SELECT data FROM events WHERE task_id=? AND kind='work.retiring'
        AND json_extract(data,'$.space')=? ORDER BY seq DESC LIMIT 1",
            params![task, space],
        )?
        .pop())
    })? {
        // 上次可能在写完归档回执后中断。恢复删除前仍需有可用的交付原件。
        let proof = parsed(field(&entry, "data"));
        if proof["commit"] != row["base"] {
            let archive = store
                .root
                .join("artifacts")
                .join(task)
                .join(required(&proof["package"], "file")?);
            environment::managed(&store.root, &archive)?;
            ensure!(
                environment::digest(&archive)? == proof["package"]["sha256"],
                "交付归档已改变，保留现场"
            );
        }
        return Ok(true);
    }
    let repo = dir.join("repo");
    let work = dir.join("work");
    let lock = fs::File::open(&repo)?;
    lock.lock()?;
    environment::check_tree(&repo, &work, &format!("e0/{space}"))?;
    let received = store.read(|db| {
        Ok(query(
            db,
            "SELECT data FROM events WHERE task_id=? AND kind='work.candidate'
        AND json_extract(data,'$.space')=? ORDER BY seq DESC LIMIT 1",
            params![task, space],
        )?
        .pop()
        .map(|r| parsed(field(&r, "data")))
        .unwrap_or(Value::Null))
    })?;
    let stopped = row["state"] != "waiting";
    let commit = if stopped {
        environment::commit(&work, "保留停止前尚未交回的工作")?
    } else {
        let head = environment::git(&work, &["rev-parse", "HEAD"])?;
        if head != row["candidate"] || received["tree_hash"] != environment::tree_hash(&work)? {
            store.receipt(|db| {
                if !current_list(db, row)? {
                    return Ok(());
                }
                invalidate_candidate(db, task)?;
                event(
                    db,
                    "work.changed",
                    task,
                    "host",
                    json!({"commit":head,"previous":row["candidate"]}),
                )?;
                Ok(())
            })?;
            return Ok(false);
        }
        head
    };
    let mut proof = json!({"space":space,"commit":commit,"base":row["base"]});
    if commit != row["base"] {
        let pack = if received["commit"] == commit && received["package"].is_object() {
            received["package"].clone()
        } else {
            package(dir, space, &commit)?
        };
        let file = required(&pack, "file")?;
        ensure!(file == format!("{commit}.bundle"), "候选包与提交不符");
        let source = dir.join(file);
        ensure!(
            environment::digest(&source)? == pack["sha256"],
            "候选包已改变，保留工作树"
        );
        let archive = store.root.join("artifacts").join(task);
        environment::managed(&store.root, &archive)?;
        fs::create_dir_all(&archive)?;
        let dest = archive.join(file);
        if dest.try_exists()? {
            ensure!(
                environment::digest(&dest)? == pack["sha256"],
                "交付归档已有不同内容"
            );
        } else {
            fs::hard_link(&source, &dest)?;
        }
        fs::File::open(&archive)?.sync_all()?;
        proof["package"] = pack;
        proof["archive"] = json!(dest);
        proof["reason"] = json!(if stopped {
            "保留停止前的工作进度"
        } else {
            "保留本次交付的候选原件"
        });
    }
    store.receipt(|db| {
        if !current_list(db, row)? {
            return Ok(false);
        }
        if proof["package"].is_object() {
            register_package(db, task, &proof["package"])?;
        }
        event(db, "work.retiring", task, "host", proof.clone())?;
        Ok(true)
    })
}

fn current_list(db: &Connection, row: &Value) -> Result<bool> {
    Ok(query(
        db,
        &format!("{READY} AND l.task_id=?"),
        [field(row, "task_id")],
    )?
    .last()
        == Some(row))
}

pub(crate) fn cleanup(store: &Store, active: &[String]) -> Result<bool> {
    let rows = store.read(|db| query(db, READY, []))?;
    if rows.is_empty() {
        return Ok(false);
    }
    let trees = store.root.join("trees");
    environment::managed(&store.root, &trees)?;
    let lock = fs::File::open(&trees)?;
    match lock.try_lock() {
        Err(fs::TryLockError::WouldBlock) => return Ok(false),
        Err(error) => return Err(error.into()),
        Ok(()) => {}
    }
    let mut changed = false;
    let mut failures = Vec::new();
    for row in rows {
        match cleanup_list(store, &trees, &row, active) {
            Ok(done) => changed |= done,
            Err(error) => failures.push(format!("{} 回收中断。{error:#}", field(&row, "task_id"))),
        }
    }
    ensure!(failures.is_empty(), "{}", failures.join("。"));
    Ok(changed)
}

fn cleanup_list(store: &Store, trees: &Path, row: &Value, active: &[String]) -> Result<bool> {
    let mut changed = false;
    let task = field(row, "task_id");
    let owners = store.read(|db| {
        query(
            db,
            "SELECT id,group_id FROM tasks WHERE flow_id=?",
            [field(row, "flow_id")],
        )
    })?;
    if owners
        .iter()
        .any(|owner| active.iter().any(|id| owner["id"] == *id))
        || !store.read(|db| current_list(db, row))?
    {
        return Ok(false);
    }
    let dir = trees.join(field(row, "space"));
    environment::managed(&store.root, &dir)?;
    let processes=store.read(|db|query(db,"SELECT t.group_id,json_extract(e.data,'$.ledger') ledger
            FROM work_items i JOIN tasks t ON t.id=i.target_task JOIN events e ON e.task_id=t.id
            AND e.kind='work.resources' AND e.attempt_id=substr(i.resource,1,instr(i.resource,'/')-1)
            WHERE i.list_id=? AND i.kind='process' AND i.completed_at IS NULL",[task]))?;
    for process in processes {
        if let Some(id) = process["ledger"].as_str() {
            crate::native::release_client(&store.root, field(&process, "group_id"), id)?;
        } else {
            crate::native::verify_released(&store.root, field(&process, "group_id"))?;
        }
    }
    if !preserve(store, row, &dir)? {
        return Ok(false);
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
                if path.try_exists()? {
                    fs::remove_dir_all(path)?;
                }
            }
            "temporary" => {
                if !crate::kernel::sandbox::release(&store.root, Path::new(key))? {
                    break;
                }
            }
            "process" => {}
            "package" | "backup" => {
                let file = dir.join(key);
                environment::managed(&dir, &file)?;
                if file.try_exists()? {
                    fs::remove_file(file)?;
                }
            }
            "tree" | "branch" => {
                if dir.try_exists()? {
                    fs::remove_dir_all(&dir)?;
                }
            }
            _ => anyhow::bail!("未知清理项 {kind}"),
        }
        store.receipt(|db| {
            let proof = event(
                db,
                "work.cleaned",
                task,
                "host",
                json!({"item_id":resource["id"],"kind":kind,"resource":key}),
            )?;
            db.execute(
                "UPDATE work_items SET proof=?,completed_at=? WHERE id=? AND completed_at IS NULL",
                params![proof, now(), field(&resource, "id")],
            )?;
            if !pending(db, task)? {
                queue::settle(db, task, "")?;
            }
            Ok(())
        })?;
        changed = true;
    }
    Ok(changed)
}

#[cfg(test)]
mod tests;

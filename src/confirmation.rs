use super::*;
use std::{collections::HashMap, time::Instant};

#[derive(Default)]
pub struct Pending(HashMap<String, (Instant, String, Option<String>)>);

pub fn required(cmd: &str, b: &V) -> bool {
    match cmd {
        "vision" | "reviewTask" | "executeTask" | "bindRepository" | "unbindRepository"
        | "prepareTask" => true,
        "pilot" => b["enabled"] == true,
        "pause" => b["enabled"] == false,
        "permit" | "approve" | "mergeOnly" | "accept" | "retryCleanup" | "reopen" | "forget"
        | "lesson" | "correct" | "ask" | "reviseQuestion" => true,
        _ => false,
    }
}

// 由单写者从当前业务记录生成，页面不能指定展示文本或控制代次。
fn detail(db: &Db, root: &Path, p: &str, cmd: &str, b: &V) -> Result<String> {
    let (rev, _, paused) = board::control(db, p)?;
    let name: String = db.query_row(
        "select display_name from project where project_id=?",
        [p],
        |r| r.get(0),
    )?;
    let mut out = format!("项目 {name:?}（{p}）\n控制代次 {rev}");
    if matches!(cmd, "pilot" | "pause") {
        if b["rev"] != rev {
            return Err("控制状态已变化".into());
        }
        return Ok(out);
    }
    if cmd == "dispatchMessage" {
        let (task, model, prompt, provider) = analysis::direct::content(db, root, p, b)?;
        return Ok(format!(
            "{out}\n任务 {task} · {provider} / {model} · 只读直发\n{prompt}"
        ));
    }
    if cmd == "bindRepository" {
        if paused {
            return Err("项目已暂停，恢复后再绑定仓库".into());
        }
        if let Some(old) = workspace::repository::binding(db, p)? {
            workspace::repository::idle(db, p)?;
            out += &format!("\n原仓库 {:?}", field(&old, "path", 1024)?);
        }
        workspace::repository::available(db, p, field(b, "key", 64)?)?;
        return Ok(format!(
            "{out}\n仓库 {:?}\n分支 {:?}\n基线 {}",
            field(b, "path", 1024)?,
            field(b, "branch", 1024)?,
            field(b, "base", 64)?
        ));
    }
    if cmd == "unbindRepository" {
        let old = workspace::repository::binding(db, p)?.ok_or("项目未绑定仓库")?;
        workspace::repository::idle(db, p)?;
        return Ok(format!(
            "{out}\n解除仓库 {:?}\n基线 {}",
            field(&old, "path", 1024)?,
            field(&old, "base", 64)?
        ));
    }
    if cmd == "lesson" {
        return Ok(format!("{out}\n{}", experience::detail(db, p, b)?));
    }
    let key = field(b, "id", 64)?;
    if matches!(cmd, "forget" | "correct") {
        return Ok(format!("{out}\n{}", memory::detail(db, p, cmd, b)?));
    }
    let task = if cmd == "reviseQuestion" {
        let (task,provider,model):(String,String,String)=db.query_row("select coalesce(task_id,project),provider,requested from analysis_run join model on binding_id=id where project=? and id=? and status='queued'",params![p,key],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?)))?;
        out += &format!("\n消息 {key} · {provider} / {model}");
        task
    } else {
        key.to_owned()
    };
    if task == p && matches!(cmd, "ask" | "reviseQuestion") {
        if paused || (cmd == "ask" && b["rev"] != 0) {
            return Err("项目已暂停或提问范围已变化".into());
        }
        if cmd == "ask" {
            let (provider, model) = analysis::selection(b)?;
            out += &format!("\n{provider} / {model}");
        }
        return Ok(format!(
            "{out}\n项目提问 · 只发送本轮文字，不附带项目文件或历史记录\n问题 {:?}",
            field(b, "question", 6000)?
        ));
    }
    let (title,head,stage):(String,i64,String)=db.query_row("select title,head_rev,stage from task t join revision r using(project_id,task_id) join progress g on g.task_id=t.task_id where t.project_id=? and t.task_id=? and head_rev=revision",params![p,task],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?)))?;
    if cmd != "reviseQuestion" && !b["rev"].is_null() && b["rev"] != head {
        return Err("任务修订已变化".into());
    }
    out += &format!("\n任务 {title:?}（{task}）修订 {head} · {stage}");
    if cmd == "vision" {
        return Ok(format!("{out}\n{}", vision::detail(db, p, b)?));
    }
    if cmd == "reviewTask" {
        let plan = flow::review::plan(db, root, p, b)?;
        return Ok(format!(
            "{out}\n独立复核 · {} / {}\n发送以下正文及完整差异\n{}",
            plan["provider"],
            plan["model"],
            field(&plan, "question", flow::review::LIMIT)?
        ));
    }
    if cmd == "executeTask" {
        let plan = flow::execution::plan(db, root, p, b)?;
        return Ok(format!(
            "{out}\n执行尝试 {} · {} / {}\n基线 {}\n范围 {}。只禁止改动 macOS 系统文件和配置，其余操作不再逐项询问。发送以下正文\n{}",
            b["attempt"],
            plan["provider"],
            plan["model"],
            plan["base"],
            if plan["scope"] == "" {
                "未填写".into()
            } else {
                plan["scope"].to_string()
            },
            plan["prompt"]
        ));
    }
    if cmd == "prepareTask" {
        if !workspace::repository::isolated(root)? {
            return Err("普通窗口尚不能准备工作树".into());
        }
        let repo = workspace::repository::binding(db, p)?.ok_or("请先绑定仓库")?;
        if paused || b["rev"] != head || stage != "ready" {
            return Err("任务未就绪或已暂停".into());
        }
        return Ok(format!(
            "{out}\n仓库 {:?}\n基线 {}",
            field(&repo, "path", 1024)?,
            field(&repo, "base", 64)?
        ));
    }
    if cmd == "ask" {
        let (provider, model) = analysis::selection(b)?;
        out += &format!("\n{provider} / {model}");
    }
    if matches!(cmd, "ask" | "reviseQuestion") {
        out += &format!("\n问题 {:?}", field(b, "question", 6000)?);
    } else if cmd != "reopen" {
        let attempt = field(b, "attempt", 64)?;
        let ordinary=db.prepare("select 1 from candidate where attempt_id=? and project_id=? and policy_id='ordinary'")?.exists(params![attempt,p])?;
        let expected = match cmd {
            "mergeOnly" | "approve" if ordinary => "tested",
            "mergeOnly" => "approve",
            "retryCleanup" => "held",
            _ => cmd,
        };
        let candidate:String=db.query_row("select coalesce(candidate,'') from operation where project=? and task=? and attempt_id=? and stage=?",params![p,task,attempt,expected],|r|r.get(0))?;
        if paused
            || (cmd != "retryCleanup" || !b["candidate"].is_null()) && b["candidate"] != candidate
        {
            return Err("候选已变化或项目已暂停".into());
        }
        out += &format!("\n执行 {attempt}\n候选 {candidate}");
        if ordinary && matches!(cmd, "mergeOnly" | "approve" | "accept" | "retryCleanup") {
            let repo = workspace::repository::binding(db, p)?.ok_or("缺少仓库")?;
            let refs:String=db.query_row("select c.base_ref||' → '||c.head_ref||char(10)||i.evidence_ref from candidate c join review r using(candidate_id) join review_issue i using(review_id) where c.candidate_id=? and i.ordinal=1",[&candidate],|r|r.get(0))?;
            out += &format!(
                "\n临时仓库 {:?} · main\n{refs:?}",
                field(&repo, "path", 1024)?
            );
        }
        if cmd=="permit" && let Some(detail)=db.query_row("select c.base_ref||' → '||c.head_ref||char(10)||m.provider||' / '||m.actual||char(10)||i.evidence_ref from candidate c join review r using(candidate_id) join review_issue i using(review_id) join model m using(binding_id) where c.candidate_id=? and c.policy_id='ordinary' and r.verdict='owner' and r.covered=1",[candidate],|r|r.get::<_,String>(0)).optional()?{
            out+=&format!("\n仅允许文本测试，保留本人意见\n{detail:?}");
        }
    }
    Ok(out)
}

impl Pending {
    pub fn cli_identity(&self, request: &V) -> Option<&str> {
        self.0.get(request["ticket"].as_str()?)?.2.as_deref()
    }

    pub fn check(
        &mut self,
        db: &Db,
        root: &Path,
        v: &V,
        preview: bool,
        pin: Option<&str>,
    ) -> Result<Option<V>> {
        let p = field(v, "project", 80)?;
        let cmd = field(v, "cmd", 32)?;
        let b = &v["body"];
        self.0
            .retain(|_, (start, _, _)| start.elapsed() < Duration::from_secs(60));
        let prior = if preview {
            None
        } else {
            let ticket = field(v, "ticket", 64).map_err(|_| "需要主进程确认")?;
            Some(self.0.remove(ticket).ok_or("确认已失效或已消费")?)
        };
        let repository = if cmd == "bindRepository" {
            policy::require(db)?;
            Some(workspace::repository::inspect(
                root,
                field(b, "path", 1024)?,
            )?)
        } else {
            None
        };
        let b = repository.as_ref().unwrap_or(b);
        let mut detail = detail(db, root, p, cmd, b)?;
        if let Some(account) = pin.and_then(|v| v.strip_prefix("cli:")) {
            detail += &format!("\n本机 Codex CLI · ChatGPT · 账号标识 {:.12}", account);
        }
        let permit_message = if matches!(cmd,"mergeOnly"|"approve"|"accept"|"retryCleanup") && db.prepare("select 1 from candidate where attempt_id=? and project_id=? and policy_id='ordinary'")?.exists(params![b["attempt"].as_str(),p])?{
            Some(match cmd{
                "mergeOnly"=>"仅快进临时仓库 main，后继仍需等待签收",
                "approve"=>"快进临时仓库 main 并签收，随后检查回收",
                "accept"=>"核对临时仓库 main 并签收，解除后继等待并检查回收",
                _=>"重新检查并回收当前任务的临时工作树",
            })
        } else if cmd == "permit" {
            let policy: String = db.query_row(
                "select policy_id from candidate where candidate_id=?",
                [field(b, "candidate", 64)?],
                |r| r.get(0),
            )?;
            Some(match policy.as_str() {
                "preview" => "仅允许测试当前样例候选，不授权合入",
                "ordinary" => "仅允许测试当前候选，不授权合入",
                _ => return Err("未知候选策略".into()),
            })
        } else {
            None
        };
        let digest =
            hash(json!([p, cmd, b, v["request"], detail, permit_message, pin]).to_string());
        if let Some((_, original, account)) = prior {
            if account.as_deref() != pin {
                if pin.is_some_and(|v| v.starts_with("claude:")) {
                    return Err(accounts::claude::LOGIN.into());
                }
                return Err(accounts::dispatch::LOGIN.into());
            }
            if original != digest {
                return Err("确认目标已改变".into());
            }
            // 改动数量随时可能变化，只在登记时统计一次，不参与目标核对。
            let Some(mut target) = repository else {
                return Ok(None);
            };
            let notes = workspace::repository::survey(field(&target, "path", 1024)?)?;
            for name in ["changes", "ignored", "notes", "checked"] {
                target[name] = notes[name].clone();
            }
            return Ok(Some(target));
        }
        if self.0.len() >= 64 {
            return Err("待确认请求过多，请稍后重试".into());
        }
        let ticket = id();
        self.0.insert(
            ticket.clone(),
            (Instant::now(), digest, pin.map(str::to_owned)),
        );
        Ok(Some(
            json!({"ticket":ticket,"detail":detail,"permitMessage":permit_message}),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expired_ticket_is_removed_before_use() {
        let db = Db::open_in_memory().unwrap();
        let mut pending = Pending::default();
        pending.0.insert(
            "old".into(),
            (
                Instant::now() - Duration::from_secs(61),
                String::new(),
                None,
            ),
        );
        let request = json!({"cmd":"approve","project":"p","ticket":"old"});
        assert_eq!(
            pending
                .check(&db, Path::new("."), &request, false, None)
                .unwrap_err()
                .to_string(),
            "确认已失效或已消费"
        );
        assert!(pending.0.is_empty());
    }
}

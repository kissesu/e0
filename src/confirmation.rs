use super::*;
use std::{collections::HashMap, time::Instant};

#[derive(Default)]
pub struct Pending(HashMap<String, (Instant, String)>);

pub fn required(cmd: &str, b: &V) -> bool {
    match cmd {
        "pilot" => b["enabled"] == true,
        "pause" => b["enabled"] == false,
        "permit" | "approve" | "mergeOnly" | "accept" | "retryCleanup" | "reopen" | "forget"
        | "ask" | "reviseQuestion" => true,
        _ => false,
    }
}

// 由单写者从当前业务记录生成，页面不能指定展示文本或控制代次。
fn detail(db: &Db, p: &str, cmd: &str, b: &V) -> Result<String> {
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
    let key = field(b, "id", 64)?;
    if cmd == "forget" {
        let content: String = db.query_row(
            "select content from preferences where project=? and memory_id=?",
            params![p, key],
            |r| r.get(0),
        )?;
        return Ok(format!("{out}\n偏好 {key} {content:?}"));
    }
    let task = if cmd == "reviseQuestion" {
        let (task,provider,model):(String,String,String)=db.query_row("select task_id,provider,requested from analysis_run join model on binding_id=id where project=? and id=? and status='queued'",params![p,key],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?)))?;
        out += &format!("\n消息 {key} · {provider} / {model}");
        task
    } else {
        key.to_owned()
    };
    let (title,head,stage):(String,i64,String)=db.query_row("select title,head_rev,stage from task t join revision r using(project_id,task_id) join progress g on g.task_id=t.task_id where t.project_id=? and t.task_id=? and head_rev=revision",params![p,task],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?)))?;
    if cmd != "reviseQuestion" && !b["rev"].is_null() && b["rev"] != head {
        return Err("任务修订已变化".into());
    }
    out += &format!("\n任务 {title:?}（{task}）修订 {head} · {stage}");
    if cmd == "ask" {
        let (provider, model) = analysis::selection(b)?;
        out += &format!("\n{provider} / {model}");
    }
    if matches!(cmd, "ask" | "reviseQuestion") {
        out += &format!("\n问题 {:?}", field(b, "question", 6000)?);
    } else if cmd != "reopen" {
        let attempt = field(b, "attempt", 64)?;
        let expected = match cmd {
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
    }
    Ok(out)
}

impl Pending {
    pub fn check(&mut self, db: &Db, v: &V, preview: bool) -> Result<Option<V>> {
        let p = field(v, "project", 80)?;
        let cmd = field(v, "cmd", 32)?;
        let b = &v["body"];
        self.0
            .retain(|_, (start, _)| start.elapsed() < Duration::from_secs(60));
        let prior = if preview {
            None
        } else {
            let ticket = field(v, "ticket", 64).map_err(|_| "需要主进程确认")?;
            Some(self.0.remove(ticket).ok_or("确认已失效或已消费")?)
        };
        let detail = detail(db, p, cmd, b)?;
        let digest = hash(json!([p, cmd, b, v["request"], detail]).to_string());
        if let Some((_, original)) = prior {
            if original != digest {
                return Err("确认目标已改变".into());
            }
            return Ok(None);
        }
        if self.0.len() >= 64 {
            return Err("待确认请求过多，请稍后重试".into());
        }
        let ticket = id();
        self.0.insert(ticket.clone(), (Instant::now(), digest));
        Ok(Some(json!({"ticket":ticket,"detail":detail})))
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
            (Instant::now() - Duration::from_secs(61), String::new()),
        );
        let request = json!({"cmd":"approve","project":"p","ticket":"old"});
        assert_eq!(
            pending.check(&db, &request, false).unwrap_err().to_string(),
            "确认已失效或已消费"
        );
        assert!(pending.0.is_empty());
    }
}

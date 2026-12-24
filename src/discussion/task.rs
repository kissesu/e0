// 讨论转为任务。点击即生成待办，「开始做」随后准备工作树并交给执行器，不另设确认。
use super::*;

const SCOPE: usize = 4096;
const FULL: usize = 40000;
const MORE: &str = "\n（正文较长，执行时附上完整讨论）";

fn cut(text: &str, max: usize) -> &str {
    let mut end = max.min(text.len());
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}
// 上次转为任务之后的全部要求，加上本条回复的结论。
struct Brief {
    title: String,
    asked: String,
    answer: String,
    attached: String,
}
fn brief(db: &Db, root: Option<&Path>, p: &str, message: &str) -> Result<Brief> {
    let (chat, seq, answer): (String, i64, String) = db
        .query_row(
            "select discussion,seq,m.text from discussion_message m join discussion d on d.id=m.discussion
             where project=? and message_id=? and json_extract(detail,'$.role')='assistant' and running=0",
            params![p, message],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?
        .ok_or("只能转换已结束的回复。旧文件中尚未导入的回复，请继续讨论一轮后再转换")?;
    let since: i64 = db.query_row(
        "select coalesce(max(seq),-9223372036854775808) from discussion_message join discussion_task using(message_id)
         where discussion=? and seq<?",
        params![chat, seq],
        |r| r.get(0),
    )?;
    let users = db
        .prepare(
            "select text,detail from discussion_message where discussion=? and seq>? and seq<?
             and json_extract(detail,'$.role')='user' order by seq",
        )?
        .query_map(params![chat, since, seq], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<Vec<(String, String)>>>()?;
    let mut out = Brief {
        title: String::new(),
        asked: String::new(),
        answer,
        attached: String::new(),
    };
    for (text, detail) in &users {
        if !text.trim().is_empty() {
            out.asked.push_str(&format!("- {}\n", text.trim()));
        }
        let detail: V = serde_json::from_str(detail)?;
        for a in detail["attachments"].as_array().into_iter().flatten() {
            let (name, file) = (a["name"].as_str(), a["file"].as_str());
            if let (Some(root), Some(name), Some(file)) = (root, name, file) {
                let path = dir(root, p).join(file);
                out.attached
                    .push_str(&format!("- {name}: {}\n", path.display()));
            }
        }
    }
    let last = users.last().map_or("", |(text, _)| text.as_str());
    out.title = [last, &out.answer]
        .iter()
        .flat_map(|t| t.lines())
        .map(|l| l.trim().trim_start_matches(['#', '-', '*', ' ']))
        .find(|l| !l.is_empty())
        .map(|l| clip(l, 60))
        .unwrap_or_default();
    Ok(out)
}
fn scope(b: &Brief) -> String {
    let attached = if b.attached.is_empty() {
        String::new()
    } else {
        format!("\n附件：\n{}", b.attached)
    };
    let full = format!(
        "用户要求：\n{}讨论结论：\n{}{attached}",
        b.asked,
        b.answer.trim()
    );
    if full.len() <= SCOPE {
        return full;
    }
    let short = format!(
        "用户要求：\n{}\n讨论结论：\n{}",
        cut(&b.asked, 1200).trim_end(),
        cut(b.answer.trim(), 1800).trim_end()
    );
    let room = SCOPE.saturating_sub(short.len() + MORE.len());
    format!("{short}{}{MORE}", cut(&attached, room))
}
// 范围放不下的讨论，在执行正文中补齐。
pub fn source(db: &Db, p: &str, t: &str, scope: &str) -> Result<Option<String>> {
    if !scope.ends_with(MORE) {
        return Ok(None);
    }
    let message: Option<String> = db
        .query_row(
            "select message_id from discussion_task where project=? and task_id=?",
            [p, t],
            |r| r.get(0),
        )
        .optional()?;
    let Some(message) = message else {
        return Ok(None);
    };
    let b = brief(db, None, p, &message)?;
    let text = format!("用户要求：\n{}讨论结论：\n{}", b.asked, b.answer.trim());
    Ok(Some(cut(&text, FULL).to_owned()))
}

pub fn convert(db: &Db, root: &Path, p: &str, b: &V, receipt: &str) -> Result<V> {
    let message = field(b, "id", 80)?;
    let start = b["start"] == true;
    let known: Option<String> = db
        .query_row(
            "select task_id from discussion_task where project=? and message_id=?",
            [p, message],
            |r| r.get(0),
        )
        .optional()?;
    let key = match known {
        Some(key) => key,
        None => {
            let text = brief(db, Some(root), p, message)?;
            if text.answer.trim().is_empty() {
                return Err("这条回复没有正文，请先继续讨论".into());
            }
            let body = json!({"title":text.title,"scope":scope(&text),"acceptance":""});
            let made = board::command(db, p, "create", &body, receipt, 0)?;
            let key = field(&made, "id", 64)?.to_owned();
            let chat = current(db, p)?.ok_or("讨论已变化，请刷新后重试")?;
            db.execute(
                "insert into discussion_task values(?1,?2,?3,?4,?5,0)",
                params![key, p, message, chat.provider, chat.model],
            )?;
            key
        }
    };
    let (n, rev, stage): (i64, i64, String) = db.query_row(
        "select display_no,head_rev,stage from task t join progress g using(task_id) where t.project_id=? and task_id=?",
        [p, &key],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )?;
    if stage == "pending" {
        board::command(db, p, "ready", &json!({"id":key,"rev":rev}), receipt, 0)?;
    } else if start && stage != "ready" {
        return Err("任务已经开始或结束，请在任务中查看".into());
    }
    if start {
        db.execute("update discussion_task set start=1 where task_id=?", [&key])?;
    }
    Ok(json!({"id":key,"n":n,"start":start}))
}

impl App {
    // 与界面点击相同的核对和登记，只是由本机服务直接完成两步。
    pub(super) fn proceed(&mut self, p: &str, cmd: &str, body: V) -> Result<V> {
        let mut v = json!({"project":p,"cmd":cmd,"body":body,"request":id(),"preview":self.owner});
        let ticket = self.call(&v)?["ticket"].take();
        v.as_object_mut().ok_or("请求无效")?.remove("preview");
        v["ticket"] = ticket;
        self.call(&v)
    }
    // 准备工作树，就绪后交给执行器。任何一步不满足都停在原处并写明原因。
    pub fn advance(&mut self) -> Result<Option<String>> {
        let list = rows(
            &self.db,
            "select json_object('id',t.task_id,'project',x.project,'rev',head_rev,'stage',stage,'status',status,
              'provider',x.provider,'model',x.model,'own',exists(select 1 from profile where project=x.project and provider is not null),
              'attempt',(select attempt_id from operation o where o.task=t.task_id and o.stage='workspace'))
             from discussion_task x join task t on t.project_id=x.project and t.task_id=x.task_id
             join progress g on g.task_id=t.task_id where x.start=1",
            [],
        )?;
        let mut stopped = None;
        for t in list.as_array().into_iter().flatten() {
            let (p, key) = (field(t, "project", 80)?, field(t, "id", 64)?);
            let stage = t["stage"].as_str().unwrap_or_default();
            let result = match stage {
                "prepare" => continue,
                "ready" => match self.proceed(p, "prepareTask", json!({"id":key,"rev":t["rev"]})) {
                    Ok(_) => continue,
                    Err(e) => Err(e),
                },
                "workspace" => {
                    let mut body = json!({"id":key,"rev":t["rev"],"attempt":t["attempt"]});
                    if t["own"] == 0 {
                        body["provider"] = t["provider"].clone();
                        body["model"] = t["model"].clone();
                    }
                    self.proceed(p, "executeTask", body).map(drop)
                }
                _ => Ok(()),
            };
            let tx = self.db.transaction()?;
            tx.execute("update discussion_task set start=0 where task_id=?", [key])?;
            if let Err(e) = result {
                let why = e.to_string();
                board::state(&tx, p, key, stage, &format!("未能自动开始执行 · {why}"))?;
                stopped = Some(why);
            }
            tx.commit()?;
            self.told.insert(p.to_owned());
        }
        Ok(stopped)
    }
}

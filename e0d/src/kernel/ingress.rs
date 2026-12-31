pub use crate::db::new_task;
use crate::{control, db::*};
use anyhow::{Context, Result, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use rusqlite::{Connection, params};
use serde_json::{Value, json};

const MEDIA_LIMIT: usize = 32 * 1024 * 1024;
pub fn stage(db: &Connection, p: &Value) -> Result<Value> {
    let name = required(p, "name")?;
    ensure!(
        name.chars().count() <= 255 && !name.contains(['/', '\\', '\0']),
        "媒体名称无效"
    );
    let media_type = required(p, "type")?;
    let data = STANDARD
        .decode(required(p, "data")?)
        .context("无法读取媒体原件")?;
    ensure!(
        !data.is_empty() && data.len() <= MEDIA_LIMIT,
        "每条消息的媒体总计不得超过 32 MiB"
    );
    let size = data.len();
    let supported = match media_type {
        // 结构化附件只作原件保存，和录屏一样不把内容拼进模型输入。
        "application/json" => {
            std::str::from_utf8(&data).is_ok()
                && serde_json::from_slice::<serde::de::IgnoredAny>(&data).is_ok()
        }
        "image/png" => data.starts_with(b"\x89PNG\r\n\x1a\n"),
        "image/jpeg" => data.starts_with(&[0xff, 0xd8, 0xff]),
        "image/gif" => data.starts_with(b"GIF87a") || data.starts_with(b"GIF89a"),
        "image/webp" => data.starts_with(b"RIFF") && data.get(8..12) == Some(b"WEBP"),
        "audio/mpeg" | "audio/mp3" => {
            data.starts_with(b"ID3")
                || data
                    .get(0..2)
                    .is_some_and(|s| s[0] == 0xff && s[1] & 0xe0 == 0xe0)
        }
        "audio/wav" | "audio/x-wav" => {
            data.starts_with(b"RIFF") && data.get(8..12) == Some(b"WAVE")
        }
        "audio/flac" => data.starts_with(b"fLaC"),
        "audio/ogg" => data.starts_with(b"OggS"),
        "video/webm" | "audio/webm" => data.starts_with(&[0x1a, 0x45, 0xdf, 0xa3]),
        "video/quicktime" | "video/mp4" | "audio/mp4" | "audio/x-m4a" => {
            matches!(data.get(4..8), Some(b"ftyp" | b"moov" | b"mdat" | b"wide"))
        }
        _ => false,
    };
    ensure!(supported, "媒体格式与原件不符或暂不支持");
    let key = id("ATT");
    let hash = sha(&data);
    db.execute(
        "INSERT INTO media(id,name,type,size,hash,data,created_at) VALUES(?,?,?,?,?,?,?)",
        params![key, name, media_type, size, hash, data, now()],
    )?;
    if let Some(owner) = p["window_id"].as_str().filter(|s| !s.is_empty()) {
        db.execute(
            "INSERT INTO media_uploads(id,window_id) VALUES(?,?)",
            params![key, owner],
        )?;
    }
    Ok(json!({"id":key,"name":name,"type":media_type,"size":size,"hash":hash,"status":"已保存"}))
}

// 窗口销毁时只回收它的暂存。桌面独占启动、还未创建新窗口时回收上次异常退出的暂存。
pub fn release_uploads(db: &Connection, owner: Option<&str>) -> Result<usize> {
    Ok(db.execute(
        "DELETE FROM media WHERE message_id='' AND id IN
        (SELECT id FROM media_uploads WHERE ?1 IS NULL OR window_id=?1)",
        [owner],
    )?)
}

pub fn media(db: &Connection, key: &str) -> Result<Value> {
    let (name, ty, bytes, hash): (String, String, Vec<u8>, String) = db.query_row(
        "SELECT name,type,data,hash FROM media WHERE id=?",
        [key],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
    )?;
    ensure!(sha(&bytes) == hash, "媒体原件与摘要不符");
    Ok(json!({"name":name,"type":ty,"data":STANDARD.encode(bytes)}))
}

// 目标临时名称和任务标题都有长度限制，须在截断前读取完整对象。
// 只取可作标题的文字，不把原始字段、标识或任意数值带到卡片上。
fn structured_goal_title(text: &str) -> Option<String> {
    fn caption(value: &Value) -> Option<&str> {
        match value {
            Value::String(s) => s
                .trim()
                .lines()
                .next()
                .filter(|line| !line.starts_with(['{', '['])),
            Value::Array(rows) => rows.iter().find_map(caption),
            Value::Object(fields) => [
                "title",
                "标题",
                "goal",
                "目标",
                "summary",
                "摘要",
                "conclusion",
                "结论",
                "text",
                "内容",
                "name",
                "名称",
            ]
            .iter()
            .find_map(|key| fields.get(*key).and_then(caption)),
            _ => None,
        }
    }
    let text = text.trim();
    let body = text
        .strip_prefix("```json")
        .or_else(|| text.strip_prefix("```"))
        .and_then(|rest| rest.strip_suffix("```"))
        .unwrap_or(text)
        .trim();
    if !body.starts_with(['{', '[']) {
        return None;
    }
    let value = serde_json::from_str::<Value>(body).ok()?;
    Some(caption(&value).unwrap_or("新目标").to_owned())
}

pub fn send(db: &Connection, p: &Value) -> Result<Value> {
    let mut goal = field(p, "goal_id");
    let text = field(p, "text");
    let items = p["media"].as_array().cloned().unwrap_or_default();
    ensure!(
        !text.trim().is_empty() || !items.is_empty(),
        "请填写消息或添加媒体"
    );
    ensure!(items.len() <= 6, "每条消息最多 6 件媒体");
    let reply = field(p, "reply_to");
    let task_ref = field(p, "task_id");
    if !reply.is_empty() {
        ensure!(
            db.query_row(
                "SELECT EXISTS(SELECT 1 FROM messages WHERE id=? AND goal_id=? AND group_id='core')",
                params![reply, goal],
                |r| r.get::<_, bool>(0)
            )?,
            "找不到原消息"
        );
    }
    let msg = id("M");
    let created;
    let mut needs_name = false;
    let mut goal_title = None;
    if let Some(spec) = p.get("new_goal") {
        ensure!(
            goal.is_empty()
                && task_ref.is_empty()
                && reply.is_empty()
                && !text.trim().is_empty()
                && p.get("grant").is_none()
                && p.get("references").is_none()
                && p.get("reference").is_none()
                && p.get("media").is_none_or(Value::is_array)
                && matches!(field(p, "intent"), "" | "work")
                && spec
                    .as_object()
                    .is_some_and(|o| o.keys().all(|k| k == "name"))
                && spec.get("name").is_none_or(Value::is_string),
            "请填写新目标，不要附加其他任务或授权"
        );
        let given = field(spec, "name").trim();
        needs_name = given.is_empty();
        goal_title = structured_goal_title(text);
        let name = if needs_name {
            goal_title
                .as_deref()
                .unwrap_or(text)
                .trim()
                .lines()
                .next()
                .unwrap_or_default()
                .chars()
                .take(28)
                .collect()
        } else {
            given.to_owned()
        };
        created = control::register_goal(db, &name, text, &msg, "work", "human")?;
        goal = &created;
    }
    let mut bytes = 0usize;
    let mut attachments = Vec::new();
    for (pos, item) in items.iter().enumerate() {
        let media = item.as_str().context("附件引用无效")?;
        let a = one(
            db,
            "SELECT id,size,name,type,hash FROM media WHERE id=? AND message_id=''",
            [media],
        )?;
        bytes += a["size"].as_u64().unwrap_or_default() as usize;
        ensure!(bytes <= MEDIA_LIMIT, "每条消息的媒体总计不得超过 32 MiB");
        db.execute(
            "UPDATE media SET message_id=?,position=? WHERE id=?",
            params![msg, pos, media],
        )?;
        attachments.push(a)
    }
    let intent = if p.get("new_goal").is_some() {
        "work"
    } else {
        field(p, "intent")
    };
    let reference = field(p, "reference");
    let mut correcting = false;
    if !task_ref.is_empty() {
        let t = one(
            db,
            "SELECT t.state,coalesce(m.goal_id,t.goal_id) goal_id,t.origin FROM tasks t LEFT JOIN messages m ON m.id=t.source
                WHERE t.id=? AND t.group_id='core' AND t.public=0 AND t.origin NOT IN ('group','board')",
            [task_ref],
        )
        .context("只能接续直接委托给核心群的工作")?;
        ensure!(field(&t, "goal_id") == goal, "任务和当前对话不属于同一目标");
        // 引用关注时人类表达独立受理，不能把只读复核改派成普通工作。
        correcting = t["origin"] != "watch"
            && !crate::checklist::retiring(db, task_ref)?
            && matches!(field(&t, "state"), "queued" | "running" | "waiting");
    }
    let title = if text.trim().is_empty() {
        attachments
            .iter()
            .map(|a| field(a, "name"))
            .collect::<Vec<_>>()
            .join("、")
    } else {
        goal_title.unwrap_or_else(|| text.into())
    };
    let task = if correcting {
        ensure!(goal.is_empty() || db.query_row("SELECT EXISTS(SELECT 1 FROM goals WHERE id=? AND state NOT IN ('terminated','done'))", [goal], |row| row.get::<_,bool>(0))?, "目标已结束或不存在");
        task_ref.to_string()
    } else {
        new_task(db, goal, "human", &msg, &title)?
    };
    let at = now();
    db.execute(
        "INSERT INTO messages(id,at,goal_id,task_id,role,text,kind,reply_to,reference,intent)
        VALUES(?,?,?,?,'human',?,'human',?,?,?)",
        params![msg, at, goal, task, text, reply, reference, intent],
    )?;
    let references = crate::references::attach(db, &msg, p)?;
    let accepted = event(
        db,
        "message.received",
        &task,
        "human",
        json!({"message_id":msg,"sha256":sha(text),"media":attachments,
        "reference":reference,"references":references,"reply_to":reply,"task_ref":task_ref,"intent":intent,"request_id":field(p,"request_id")}),
    )?;
    if p.get("new_goal").is_some() {
        control::record_goal(db, goal, &task, "human", needs_name)?;
    }
    if !reply.is_empty() && intent != "team_error" {
        let n=db.execute("UPDATE decisions SET answer=?,rev=rev+1,state='answered' WHERE message_id=? AND kind='question' AND state='pending'",params![redact(text),reply])?;
        if n > 0 {
            event(
                db,
                "decision.answered",
                &task,
                "human",
                json!({"message_id":msg,"reply_to":reply}),
            )?;
        }
    }
    if !task_ref.is_empty() {
        crate::ensemble::human_input(db, task_ref, &msg, intent)?;
    }
    if correcting {
        control::invalidate(db, &task, text, &msg)?;
    } else {
        let prompt = if task_ref.is_empty() {
            text.to_string()
        } else {
            format!("关联工作 {task_ref}\n{text}")
        };
        enqueue(
            db,
            &task,
            &crate::goals::owner(db, &task)?,
            "human",
            &prompt,
        )?;
    }
    crate::checklist::receive(db, &task)?;
    let mut result = json!({"message_id":msg,"task_id":task,"receipt":accepted,"status":"已收件"});
    if p.get("new_goal").is_some() {
        result["goal_id"] = json!(goal)
    }
    Ok(result)
}

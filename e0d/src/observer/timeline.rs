//! 同一条记录按流程、任务、群和动作归集。列表只给摘要，点开才取原件。
use super::*;
use rusqlite::{params_from_iter, types::Value as Arg};

pub(super) struct Filter {
    pub clause: String,
    pub args: Vec<Arg>,
    pub joins: &'static str,
}

impl Filter {
    pub(super) fn new(input: &Value) -> Result<Self> {
        let mut terms = vec!["1"];
        let mut args = Vec::new();
        let mut add = |predicate, value: Option<&str>| {
            if let Some(v) = value {
                terms.push(predicate);
                args.push(Arg::Text(v.to_owned()));
            }
        };
        add("t.goal_id=?", input["goal_id"].as_str());
        add("t.group_id=?", optional(input, "group_id"));
        add("t.task_id=?", optional(input, "task_id"));
        add("t.attempt_id=?", optional(input, "attempt_id"));
        add("t.member_id=?", optional(input, "member_id"));
        add("t.kind=?", optional(input, "event_kind"));
        add("t.category=?", optional(input, "category"));
        add("t.id=?", optional(input, "event_id"));
        if let Some(kind) = optional(input, "object_type") {
            let key = match kind {
                "group" => "t.group_id=?",
                "flow" => "t.flow_id=?",
                "task" => "t.task_id=?",
                "action" => "t.action_id=?",
                _ => bail!("未知的日志对象"),
            };
            add(key, Some(required(input, "object_id")?));
        }
        if input["recent"] == true {
            terms.push("t.category IS NOT NULL");
        }
        if input["group_changes"] == true {
            terms.push("t.kind IN ('group.created','group.released','group.merged','group.handoff','group.reorganized','task.delegated','task.accepted','task.handoff','task.transferred','task.returned')");
        }
        let mut joins = "";
        if input["communication"] == true {
            terms.push("t.message_id IN (SELECT id FROM host.messages WHERE group_id='core' AND role IN ('human','core'))
              AND t.kind IN ('message.received','message.delivered','personal.message')");
        }
        for (column, key) in [("t.at>=?", "from"), ("t.at<=?", "to")] {
            if let Some(v) = input[key].as_i64() {
                terms.push(column);
                args.push(Arg::Integer(v));
            }
        }
        if let Some(term) = optional(input, "query") {
            joins = " LEFT JOIN host.events h ON h.seq=t.seq AND h.id=t.id
                LEFT JOIN host.messages m ON m.id=t.message_id AND m.group_id='core'
                LEFT JOIN host.group_messages gm ON h.kind='group.message' AND gm.id=json_extract(h.data,'$.message_id') AND gm.goal_id=t.goal_id
                LEFT JOIN host.handoffs ht ON h.kind='group.message' AND ht.id=json_extract(h.data,'$.message_id') AND ht.goal_id=t.goal_id
                LEFT JOIN host.board_posts bp ON h.kind='board.posted' AND bp.id=h.post_id AND bp.goal_id=t.goal_id";
            terms.push("instr(lower(t.id||' '||t.kind||' '||t.action_id||' '||t.group_id||' '||t.task_id||' '||t.flow_id||' '||
                t.member_id||' '||coalesce(t.category,'')||' '||coalesce(m.text,'')||' '||coalesce(gm.text,'')||' '||coalesce(bp.text,'')||' '||
                CASE WHEN json_valid(ht.text) THEN coalesce(json_extract(ht.text,'$.text'),'') ELSE '' END||' '||
                CASE WHEN h.kind IN ('plan.submitted','result.submitted','result.correction','repair.submitted','verification.submitted','group.message')
                     THEN h.data WHEN h.kind='receipt' AND json_extract(h.data,'$.item.type') IN ('commandExecution','webSearch','fileChange','mcpToolCall')
                       AND instr(lower(h.data),'notes.md')=0 AND instr(lower(h.data),'mcp__e0')=0 THEN h.data ELSE '' END
               ),lower(?))>0");
            args.push(Arg::Text(term.to_owned()));
        }
        Ok(Self {
            clause: terms.join(" AND "),
            args,
            joins,
        })
    }
}

fn description(kind: &str, data: &Value) -> (&'static str, &'static str, &'static str) {
    let host = "宿主消息";
    let action = "操作回执";
    let resource = "资源记录";
    let version = "版本记录";
    match kind {
        "receipt" => {
            let item = &data["item"];
            let title = match field(item, "type") {
                "commandExecution" => "运行命令",
                "fileChange" => "改动文件",
                "mcpToolCall" => "调用工具",
                "webSearch" => "检索资料",
                "dynamicToolCall" => "交接工作",
                "reasoning" => "推理摘要",
                _ => "工具活动",
            };
            let status = if data["late"] == true {
                "结果未知"
            } else if data["stage"] == "started" {
                "已发出"
            } else if item["status"] == "declined" || item["status"] == "denied" {
                "权限拒绝"
            } else if item["status"] == "inProgress"
                || item["interrupted"] == true
                || !field(item, "backgroundTaskId").is_empty()
            {
                "结果未知"
            } else if item["status"] == "failed"
                || item["success"] == false
                || item["isError"] == true
                || item["exitCode"].as_i64().is_some_and(|v| v != 0)
                || item["result"]["isError"] == true
            {
                "确认失败"
            } else if crate::ensemble::receipt_success(data)
                || (matches!(field(item, "type"), "fileChange" | "dynamicToolCall")
                    && item["status"] == "completed"
                    && item["error"].is_null())
            {
                "确认成功"
            } else if item["type"] == "commandExecution" {
                "结果未知"
            } else if data["stage"] == "completed" {
                "收到回执"
            } else {
                "结果未知"
            };
            (title, action, status)
        }
        "verification.submitted" => (
            "提交复测",
            action,
            match field(data, "verdict") {
                "supported" => "确认成功",
                "contradicted" => "验证失败",
                _ => "结果未知",
            },
        ),
        "turn.intent" => ("发出回合请求", action, "准备调用"),
        "accepted" => ("宿主已接收", action, "已发出"),
        "turn.returned" => ("收到回复", action, "收到回执"),
        "turn.held" => ("成员已暂停，答复待交付", action, "收到回执"),
        "turn.unknown" => ("核对回合结果", action, "结果未知"),
        "turn.late" => ("迟到回执", action, "收到回执"),
        "turn.interrupted" => ("中断回合", action, "已取消"),
        "job.failed" => ("工作失败", action, "确认失败"),
        "job.unassigned" => ("工作未派发", action, "确认失败"),
        "task.failed" => ("任务失败", action, "确认失败"),
        "task.unknown" => ("任务结果未知", host, "结果未知"),
        "task.stopped" => ("停止任务", host, "已取消"),
        "task.claimed" => ("接手任务", host, "已接手"),
        "task.completed" => ("任务完成", host, "已完成"),
        "task.created" | "task.opened" => ("创建任务", host, "待接手"),
        "task.reopened" => ("重开任务", host, "待接手"),
        "task.waiting" => ("等待资源", resource, "等待资源"),
        "usage" => ("模型用量", resource, ""),
        "limits" => ("额度更新", resource, ""),
        "resources.cleaned" => ("清理工作环境", resource, ""),
        "member.cleaned" => ("清理成员资料", resource, ""),
        "worktree.merged" => ("工作副本已合并", version, ""),
        "worktree.diff" => ("留存工作副本差异", version, ""),
        "worktree.checkpoint" => ("记录工作副本进度", version, ""),
        "worktree.integration" => ("工作副本整合", version, ""),
        "artifact.created" => ("形成成果", version, "形成候选"),
        "config.snapshot" => ("固定配置版本", version, ""),
        "config.saved" => ("保存配置", version, ""),
        "config.member" => ("固定新增成员配置", version, ""),
        "model.selected" => ("选择模型与思考深度", version, ""),
        "message.received" => ("收到{{称呼}}的消息", host, ""),
        "message.delivered" | "personal.message" if data["role"] == "human" => {
            ("{{称呼}}的消息", host, "")
        }
        "message.delivered" | "personal.message" => ("送达消息", host, ""),
        "human.linked" => ("{{称呼}}补充了任务要求", host, ""),
        "personal.inbox" => ("原型收件", host, ""),
        "personal.run" => ("原型执行记录", host, ""),
        "personal.imported" => ("导入原型记录", host, ""),
        "job.queued" => ("安排工作", host, ""),
        "job.recovered" => ("恢复待领取的工作", host, ""),
        "member.added" => ("增加成员", host, ""),
        "member.state" => ("调整成员状态", host, ""),
        "member.operation" => ("群内协作", host, ""),
        "member.context" => ("成员已读取交接", host, ""),
        "member.handoff" => (
            match field(data, "kind") {
                "delegate" => "委派任务",
                "check" => "送交检查",
                "feedback" => "交回反馈",
                "verify" => "请求复核",
                "correction" => "交回反例",
                "result" => "交回成果",
                _ => "成员交接",
            },
            host,
            "",
        ),
        "group.created" => ("建立协作群", host, ""),
        "group.message" => ("群间消息", host, ""),
        "group.prepared" => ("工作环境已就绪", host, ""),
        "group.closing" => ("安排解散", host, ""),
        "group.delivered" => ("交还成果", host, ""),
        "group.retained" => ("留存成果与依据", host, ""),
        "group.releasing" | "group.cleanup_started" => ("回收群资源", host, ""),
        "group.released" => ("释放群并核对清理", host, ""),
        "problem.rejected" => ("拒收问题信号", host, ""),
        "problem.blocked" => ("环境阻塞", host, ""),
        "problem.opened" => ("问题立项", host, ""),
        "problem.report" => ("收到问题信号", host, ""),
        "group.failure" | "group.io_failed" => ("群内工作受阻", host, "确认失败"),
        "task.handoff" => ("提出任务交接", host, ""),
        "task.transferred" => ("完成任务交接", host, ""),
        "task.delegated" => ("跨群委派", host, ""),
        "task.progress" => ("同步进展", host, ""),
        "task.accepted" => ("接手委派", host, ""),
        "task.returned" => ("回传委派结果", host, ""),
        "board.posted" => ("发布帖子", host, ""),
        "board.claimed" => ("接手公开工作", host, ""),
        "board.read" => ("读取帖子", host, ""),
        "board.result" => ("回复结果", host, ""),
        "board.withdrawn" => ("撤销接手登记", host, ""),
        "memory.written" => ("写入目标记忆", host, ""),
        "memory.read" => ("读取目标记忆", host, ""),
        "goal.grant" => ("调整目标授权", host, ""),
        "goal.created" => ("建立目标", host, ""),
        "goal.understood" => ("记录目标理解", host, ""),
        "decision.requested" | "human.requested" => ("提出问题或提议", host, ""),
        "decision.answered" => ("{{称呼}}回答了问题", host, ""),
        "decision.resolved" => ("{{称呼}}作出决定", host, ""),
        "basis.invalidated" => ("原依据发生变化", host, ""),
        "basis.reconsidered" => ("重新判断", host, ""),
        "basis.received" => ("收到新依据", host, ""),
        "verification.requested" => ("请求独立复核", host, "复核中"),
        "review.returned" => ("交回检查记录", host, ""),
        "result.submitted" => ("提交完成声明", host, ""),
        "plan.submitted" => ("提交计划", host, ""),
        "result.correction" => (
            match field(data, "category") {
                "clarification" => "澄清原要求",
                "new_requirement" => "新增要求",
                _ => "纠正原结论",
            },
            host,
            "",
        ),
        "repair.submitted" => ("提交修复", host, ""),
        "correction.propagated" => ("通知受影响的工作", host, ""),
        "correction.verified" => ("通过修复复测", action, "确认成功"),
        "verification.unavailable" => ("缺少独立核对", host, "证据不足"),
        "record.read" => ("读取记录", host, ""),
        "timer.due" => ("提醒到期", host, ""),
        "watch.changed" => ("关注对象有变化", host, ""),
        "follow.created" => ("安排跟进", host, ""),
        "watch.checked" => ("检查关注对象", host, ""),
        "watch.stale" => ("关注依据已过期", host, ""),
        "session.rebuilt" => ("重建成员会话", host, ""),
        "session.missing" => ("成员会话不可续接", host, ""),
        "session" => ("建立成员会话", host, ""),
        "identity" => ("核对账号身份", host, ""),
        _ if kind.starts_with("goal.") => ("目标变更", host, ""),
        "version.loaded" => ("宿主完成握手", version, ""),
        "version.desktop" => ("桌面已加载", version, ""),
        "version.adopted" => ("采用版本", version, ""),
        "version.failed" => ("版本核对失败", version, "确认失败"),
        "capability.registered" => ("登记能力修订", version, ""),
        "capability.search" => ("检索能力", host, ""),
        "capability.selected" => ("选用能力", host, ""),
        "capability.called" => ("调用能力", action, "收到回执"),
        "capability.unconfirmed" => ("调用尚未核对", action, "未知"),
        "capability.version" => ("变更能力", version, ""),
        "capability.evidence" => ("核对使用结果", host, ""),
        _ if kind.starts_with("capability.") => ("能力变更", version, ""),
        _ if kind.starts_with("version.") => ("版本变更", version, ""),
        _ if kind.starts_with("follow.") => ("跟进变更", host, ""),
        _ => ("宿主记录", host, ""),
    }
}

// 只保留允许展示的证据。原生账号、会话、笔记、其他成员的私信检索结果不跨过观察端。
fn sanitize(value: &mut Value) {
    match value {
        Value::Object(map) => {
            map.retain(|key, _| {
                !matches!(
                    key.to_ascii_lowercase().replace(['-', '_'], "").as_str(),
                    "identity"
                        | "account"
                        | "session"
                        | "sessionid"
                        | "thread"
                        | "threadid"
                        | "transcript"
                        | "encryptedcontent"
                        | "notes"
                        | "credentials"
                        | "password"
                        | "auth"
                        | "token"
                        | "accesstoken"
                        | "refreshtoken"
                        | "apikey"
                        | "authorization"
                )
            });
            for v in map.values_mut() {
                sanitize(v);
            }
        }
        Value::Array(a) => a.iter_mut().for_each(sanitize),
        _ => (),
    }
}
fn public_data(kind: &str, data: &str) -> Value {
    let mut body = parsed(data);
    if let Some(fields) = body.as_object_mut() {
        for (old, new) in [
            ("project_id", "goal_id"),
            ("project_rev", "goal_rev"),
            ("project", "goal"),
        ] {
            if let Some(value) = fields.remove(old) {
                fields.entry(new).or_insert(value);
            }
        }
    }
    if matches!(
        kind,
        "identity" | "session" | "session.missing" | "session.rebuilt" | "notes.failed"
    ) || (kind == "member.handoff" && body["kind"] == "message")
    {
        return Value::Null;
    }
    if kind == "receipt" {
        let item = &body["item"];
        if matches!(field(item, "type"), "dynamicToolCall" | "reasoning")
            || field(item, "server").starts_with("e0")
            || field(item, "tool").starts_with("mcp__e0")
            || data.to_ascii_lowercase().contains("notes.md")
        {
            return json!({"stage":body["stage"],"item":{"type":item["type"],"status":item["status"]}});
        }
    }
    sanitize(&mut body);
    clean(body)
}
pub(super) fn message(db: &Connection, id: &str) -> Result<Option<Value>> {
    if id.is_empty() {
        return Ok(None);
    }
    let mut record = rows(
        db,
        "SELECT id,text,role,at,goal_id FROM host.messages
        WHERE id=? AND group_id='core' AND role IN ('human','core','host')",
        [id],
    )?
    .pop();
    if let Some(m) = &mut record {
        m["text"] = redact(field(m, "text")).into();
    }
    Ok(record)
}

const SHAPE:&str="t.id,t.seq,t.kind,t.at,t.goal_id,t.task_id,t.flow_id,t.group_id,t.member_id,t.attempt_id,t.action_id,t.category,t.message_id,
    coalesce(e.hash,'') hash,coalesce(e.cause,'') cause,coalesce(e.corrects,'') corrects,
    e.build,e.data,e.prev_hash,e.read_of,e.post_id";
const SOURCE: &str = " FROM timeline t LEFT JOIN host.events e ON e.seq=t.seq AND e.id=t.id ";

fn decorate(mut row: Value, name: &str) -> Value {
    let Some(raw) = row.as_object_mut().unwrap().remove("data") else {
        row["title"] = "内容未知".into();
        row["source"] = "宿主未留存".into();
        row["status"] = "结果未知".into();
        return row;
    };
    let kind = field(&row, "kind");
    let data = public_data(kind, raw.as_str().unwrap_or_default());
    let (title, source, status) = description(kind, &data);
    let item = &data["item"];
    let parts = [
        field(&data, "text"),
        field(&data, "title"),
        field(&data, "reason"),
        field(&data, "name"),
        field(&data, "diagnosis"),
        field(&data, "evidence"),
        field(item, "command"),
        field(item, "query"),
        field(item, "tool"),
        field(&data, "operation"),
        field(&data, "message_id"),
        field(&data, "artifact_id"),
        field(&data, "id"),
    ];
    if matches!(kind, "turn.intent" | "goal.grant") && data["grant"]["roots"].is_array() {
        let count = data["grant"]["roots"].as_array().unwrap().len();
        let label = crate::native::Runtimes::read(&data["grant"])
            .map(|r| r.label())
            .unwrap_or("未知");
        row["summary"] = json!(format!("额外可写目录 {count} 个 · 运行环境 {label}"));
    } else if let Some(summary) = parts.into_iter().find(|s| !s.is_empty()) {
        row["summary"] = summary.chars().take(180).collect::<String>().into();
    }
    row["title"] = title.replace("{{称呼}}", name).into();
    row["source"] = source.into();
    if !status.is_empty() && row["member_id"] != "human" {
        row["status"] = status.into();
    }
    row
}

fn notes(db: &Connection, ids: &[&str]) -> Result<Vec<Value>> {
    rows(
        db,
        "SELECT id,event_id,kind,text,at,(SELECT coalesce((SELECT name FROM host.human_profile WHERE id=1),'e0')) author FROM archive.notes
       WHERE event_id IN (SELECT value FROM json_each(?)) ORDER BY seq",
        [json!(ids).to_string()],
    )
}
pub(super) fn events(db: &Connection, input: &Value) -> Result<Value> {
    let mut filter = Filter::new(input)?;
    let size = page_size(input)?;
    let total: i64 = db.query_row(
        &format!(
            "SELECT count(*) FROM timeline t {} WHERE {}",
            filter.joins, filter.clause
        ),
        params_from_iter(&filter.args),
        |r| r.get(0),
    )?;
    let mut order = "DESC";
    if let Some(before) = input["before"].as_i64() {
        filter.clause.push_str(" AND t.seq<?");
        filter.args.push(Arg::Integer(before));
    }
    if let Some(after) = input["after"].as_i64() {
        filter.clause.push_str(" AND t.seq>?");
        filter.args.push(Arg::Integer(after));
        order = "ASC";
    }
    let mut list = rows(
        db,
        &format!(
            "SELECT {SHAPE} {SOURCE} {} WHERE {} ORDER BY t.seq {order} LIMIT {}",
            filter.joins,
            filter.clause,
            size + 1
        ),
        params_from_iter(&filter.args),
    )?;
    let more = list.len() > size as usize;
    list.truncate(size as usize);
    let name = crate::db::person(db)?;
    let mut list = list
        .into_iter()
        .map(|row| decorate(row, &name))
        .collect::<Vec<_>>();
    let ids = list.iter().map(|e| field(e, "id")).collect::<Vec<_>>();
    let annotations = notes(db, &ids)?;
    if input["communication"] == true {
        for event in &mut list {
            if let Some(m) = message(db, field(event, "message_id"))? {
                event["summary"] = field(&m, "text")
                    .chars()
                    .take(180)
                    .collect::<String>()
                    .into();
            }
        }
    }
    Ok(
        json!({"events":list,"total":total,"has_more":more,"annotations":annotations,
        "next":list.last().map(|e|&e["seq"])}),
    )
}

pub(super) fn detail(db: &Connection, input: &Value) -> Result<Value> {
    let id = required(input, "event_id")?;
    let row = one(db, &format!("SELECT {SHAPE} {SOURCE} WHERE t.id=?"), [id])?;
    let mut raw = row.clone();
    if let Some(data) = raw.get("data") {
        raw["data"] = public_data(field(&row, "kind"), data.as_str().unwrap_or_default());
        for key in ["category", "message_id"] {
            raw.as_object_mut().unwrap().remove(key);
        }
    } else {
        raw = Value::Null;
    }
    let name = crate::db::person(db)?;
    let mut out =
        json!({"event":decorate(row.clone(),&name),"raw":raw,"annotations":notes(db,&[id])?});
    if let Some(m) = message(db, field(&row, "message_id"))? {
        out["message"] = m;
    }
    if let Some(hash) = db
        .query_row(
            "SELECT hash FROM archive.proofs WHERE seq=? AND id=?",
            params![row["seq"].as_i64(), id],
            |r| r.get::<_, String>(0),
        )
        .optional()?
    {
        out["independent_hash"] = hash.into();
    }
    if !field(&row, "action_id").is_empty() {
        let related = rows(
            db,
            &format!(
                "SELECT {SHAPE} {SOURCE} WHERE t.task_id=? AND t.attempt_id=? AND t.action_id=? ORDER BY t.seq"
            ),
            params![
                field(&row, "task_id"),
                field(&row, "attempt_id"),
                field(&row, "action_id")
            ],
        )?;
        out["related"] = related
            .into_iter()
            .map(|row| decorate(row, &name))
            .collect::<Vec<_>>()
            .into();
    }
    Ok(out)
}

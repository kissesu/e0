//! 人类只读浏览群与消息板。既不调用成员检索工具，也不新增读取回执。
use super::*;

pub(super) fn group(db: &Connection, input: &Value) -> Result<Value> {
    let mut changes = json!({"category":"组织","group_changes":true,"limit":input["limit"].as_i64().unwrap_or(200)});
    for key in ["goal_id", "from", "to", "before"] {
        if !input[key].is_null() {
            changes[key] = input[key].clone();
        }
    }
    let history = timeline::events(db, &changes)?;
    let mut detail = json!({"events":history["events"],"has_more":history["has_more"]});
    if let Some(id) = optional(input, "group_id") {
        let mut query = input.clone();
        query.as_object_mut().unwrap().remove("after");
        query.as_object_mut().unwrap().remove("visible_goals");
        let snapshot = network::read(db, &query)?;
        let target = snapshot["groups"]
            .as_array()
            .unwrap()
            .iter()
            .find(|g| g["id"] == id)
            .context("未找到当前范围内的群")?;
        let facts = one(
            db,
            "SELECT name,creator,workspace,mission,exit_when AS condition,temporary,created_at,rev,status,json_extract(scope,'$.board_read') board_read,json_extract(scope,'$.board_write') board_write
           FROM host.groups WHERE id=?",
            [id],
        )?;
        detail["group"] = target.clone();
        for key in [
            "temporary",
            "created_at",
            "rev",
            "status",
            "board_read",
            "board_write",
        ] {
            detail[key] = facts[key].clone();
        }
        detail["lifecycle"] = rows(
            db,
            "SELECT stage,steward,reason,updated_at FROM host.group_lifecycle WHERE group_id=?",
            [id],
        )?
        .pop()
        .unwrap_or_default();
        detail["phases"]=rows(db,"SELECT id,kind,at,json_extract(data,'$.verified') verified,json_extract(data,'$.bytes') bytes,
          json_extract(data,'$.members') members,json_extract(data,'$.tracked_processes_remaining') remaining,
          json_extract(data,'$.directories') directories,json_extract(data,'$.tools') tools
          FROM host.events WHERE kind IN ('group.delivered','group.retained','group.cleanup_started','group.released')
          AND coalesce(json_extract(data,'$.group_id'),group_id)=? ORDER BY seq",[id])?.into();
        for row in detail["phases"].as_array_mut().unwrap() {
            for k in ["directories", "tools"] {
                row[k] = parsed(field(row, k));
            }
        }
        detail["model"] = rows(
            db,
            "SELECT provider,model,effort,id task_id,created_at FROM host.tasks
            WHERE group_id=? AND model<>'' ORDER BY rowid DESC LIMIT 1",
            [id],
        )?
        .pop()
        .unwrap_or_default();
        detail["sessions"] = rows(
            db,
            "SELECT s.member_id,s.goal_id,s.provider,s.compact,s.updated_at FROM host.sessions s
            JOIN host.members m ON s.member_id=m.id WHERE m.group_id=? ORDER BY s.updated_at DESC",
            [id],
        )?
        .into();
        for k in ["creator", "workspace", "mission", "condition"] {
            if !field(&facts, k).is_empty() {
                detail[k] = redact(field(&facts, k)).into();
            }
        }
    }
    Ok(clean(detail))
}

fn references(raw: &Value) -> Vec<&str> {
    raw.as_array()
        .into_iter()
        .flatten()
        .filter_map(|item| item.as_str().or_else(|| item["id"].as_str()))
        .filter(|s| !s.is_empty())
        .collect()
}

pub(super) fn edge(db: &Connection, input: &Value) -> Result<Value> {
    let a = required(input, "source")?;
    let b = required(input, "target")?;
    ensure!(a != b, "请指定两个不同的通信对象");
    if a == "human" || b == "human" {
        ensure!(a == "core" || b == "core", "只有核心群可以直接对话");
    }
    let limit = page_size(input)?;
    let goal = input["goal_id"].as_str();
    let from = input["from"].as_i64();
    let to = input["to"].as_i64();
    let before = input["before"].as_i64();
    // 人类与核心群的实际对话单独取，避免把宿主提醒计入群间通信。
    let select = if a == "human" || b == "human" {
        "SELECT m.id,m.seq,m.at,m.goal_id,
          CASE WHEN m.role='human' THEN 'human' ELSE 'core' END source,
          CASE WHEN m.role='human' THEN 'core' ELSE 'human' END target,
          '对话' kind,m.text,m.task_id,m.reply_to,'' post_id,
          (SELECT id FROM timeline WHERE message_id=m.id ORDER BY seq LIMIT 1) event_id,
          (SELECT json_group_array(object_id) FROM host.message_links WHERE message_id=m.id) refs
          FROM host.messages m WHERE m.group_id='core' AND m.role IN ('human','core')
          AND (?1 IS NULL OR m.goal_id=?1) AND (?2 IS NULL OR m.at>=?2) AND (?3 IS NULL OR m.at<=?3)
          AND (?4='core' OR ?5='core')"
    } else {
        "SELECT coalesce(m.id,nullif(json_extract(e.data,'$.message_id'),''),t.id) id,t.seq,t.at,t.goal_id,
          t.sender source,t.recipient target,
          CASE coalesce(m.kind,json_extract(e.data,'$.kind')) WHEN 'direct' THEN '直接消息'
            WHEN 'board' THEN '消息板' WHEN 'reply' THEN '回复' WHEN 'delegate' THEN '委派'
            WHEN 'request' THEN CASE json_extract(e.data,'$.mode') WHEN 'transfer' THEN '移交'
              WHEN 'split' THEN '拆分' WHEN 'merge' THEN '合并' ELSE '委派' END
            WHEN 'claimed' THEN '已接手' WHEN 'blocked' THEN '遇到阻碍' WHEN 'group_retention' THEN '成果交接'
            WHEN 'result' THEN '结果回传' WHEN 'progress' THEN '进展' WHEN 'handoff' THEN '交接'
            ELSE '群间消息' END kind,
          coalesce(nullif(m.text,''),p.text,CASE WHEN json_valid(h.text) THEN json_extract(h.text,'$.text') END,
             json_extract(e.data,'$.text'),'') text,t.task_id,
          coalesce(m.reply_to,json_extract(e.data,'$.reply_to'),'') reply_to,
          coalesce(m.post_id,e.post_id,'') post_id,t.id event_id,
          coalesce(p.refs,json_extract(e.data,'$.artifacts'),json_extract(e.data,'$.materials'),'[]') refs
          FROM timeline t LEFT JOIN host.events e ON e.seq=t.seq AND e.id=t.id
          LEFT JOIN host.group_messages m ON m.id=json_extract(e.data,'$.message_id') AND m.goal_id=t.goal_id
          LEFT JOIN host.handoffs h ON h.id=json_extract(e.data,'$.message_id') AND h.goal_id=t.goal_id
          LEFT JOIN host.board_posts p ON p.id=m.post_id AND p.goal_id=t.goal_id
          WHERE t.kind='group.message' AND (?1 IS NULL OR t.goal_id=?1) AND (?2 IS NULL OR t.at>=?2)
          AND (?3 IS NULL OR t.at<=?3) AND ((t.sender=?4 AND t.recipient=?5) OR (t.sender=?5 AND t.recipient=?4))"
    };
    let total: i64 = db.query_row(
        &format!("SELECT count(*) FROM ({select})"),
        params![goal, from, to, a, b],
        |r| r.get(0),
    )?;
    let mut list = rows(
        db,
        &format!("SELECT * FROM ({select}) WHERE ?6 IS NULL OR seq<?6 ORDER BY seq DESC LIMIT ?7"),
        params![goal, from, to, a, b, before, limit + 1],
    )?;
    let more = list.len() > limit as usize;
    list.truncate(limit as usize);
    for item in &mut list {
        let refs = parsed(field(item, "refs"));
        item.as_object_mut().unwrap().remove("refs");
        item["references"] = json!(references(&refs));
        item["text"] = redact(field(item, "text")).into();
    }
    Ok(json!({"total":total,"has_more":more,"messages":list}))
}

const POST:&str="SELECT p.rowid AS position,p.id,p.goal_id,p.group_id,p.member_id,p.created_at at,
    CASE p.type WHEN 'discovery' THEN '发现' WHEN 'help' THEN '求助'
      WHEN 'work' THEN '待接手的工作' WHEN 'result' THEN '成果分享' END kind,
    p.text,p.groups audience,p.refs,p.root_post,p.task_id,p.public_task public_task_id,p.reply_to,p.corrects,
    CASE WHEN p.source_id<>p.id THEN p.source_id ELSE '' END origin,p.artifact,p.verification,
    (SELECT e.id FROM host.events e WHERE e.kind='board.posted' AND e.post_id=p.id ORDER BY seq LIMIT 1) event_id,
    (SELECT count(*) FROM host.board_posts r WHERE r.root_post=p.root_post AND r.id<>p.id) reply_count,
    (SELECT count(*) FROM host.events e WHERE e.kind='board.read' AND e.read_of=p.id) read_count,
    CASE b.state WHEN 'pending' THEN '待接手' WHEN 'claimed' THEN '已接手'
         WHEN 'result' THEN '有结果' WHEN 'verified' THEN '已验证' END status
    FROM host.board_posts p LEFT JOIN host.board_public b ON b.post_id=p.root_post";

fn post(mut data: Value, full: bool) -> Value {
    let raw = parsed(field(&data, "refs"));
    let mut refs = references(&raw);
    for k in ["artifact", "verification"] {
        let id = field(&data, k);
        if !id.is_empty() && !refs.contains(&id) {
            refs.push(id)
        }
    }
    let refs = json!(refs);
    data.as_object_mut().unwrap().remove("refs");
    data["references"] = refs;
    data["audience"] = parsed(field(&data, "audience"));
    let text = redact(field(&data, "text"));
    data["text"] = if full {
        text
    } else {
        text.chars().take(230).collect()
    }
    .into();
    data
}

pub(super) fn board(db: &Connection, input: &Value) -> Result<Value> {
    let goal = required(input, "goal_id")?;
    ensure!(
        db.query_row(
            "SELECT EXISTS(SELECT 1 FROM host.goals WHERE id=?)",
            [goal],
            |r| r.get::<_, bool>(0)
        )?,
        "找不到消息板所属目标"
    );
    if let Some(id) = optional(input, "post_id") {
        let selected = one(
            db,
            &format!("{POST} WHERE p.id=?1 AND p.goal_id=?2"),
            params![id, goal],
        )
        .context("帖子不在这个目标内")?;
        let thread = field(&selected, "root_post");
        let replies = rows(
            db,
            &format!("{POST} WHERE p.goal_id=?1 AND p.root_post=?2 AND p.id<>?3 ORDER BY p.rowid"),
            params![goal, thread, id],
        )?
        .into_iter()
        .map(|row| post(row, true))
        .collect::<Vec<_>>();
        let mut data = json!({"posts":[],"total":1,"has_more":false,"replies":replies,"claims":[],"reads":[],"verifications":[]});
        let events=rows(db,
            "SELECT e.id,e.id event_id,e.at,e.kind,e.group_id,e.member_id,e.post_id,e.task_id,e.attempt_id,
                json_extract(e.data,'$.verification') verification,json_extract(e.data,'$.reply_id') reply_id,
                json_extract(e.data,'$.task') claimed_task,json_extract(e.data,'$.artifact') artifact,
                json_extract(e.data,'$.state') state
             FROM host.events e WHERE e.goal_id=?1 AND e.kind IN ('board.read','board.claimed','board.withdrawn','board.result')
              AND (e.post_id=?2 OR e.post_id IN (SELECT id FROM host.board_posts WHERE root_post=?2 AND goal_id=?1))
              ORDER BY e.seq",params![goal,thread])?;
        for mut e in events {
            let (list, status) = match field(&e, "kind") {
                "board.read" => ("reads", "已读取"),
                "board.claimed" => ("claims", "已接手"),
                "board.withdrawn" => ("claims", "已撤销"),
                "board.result" if e["state"] == "verified" => ("verifications", "已验证"),
                "board.result" => ("verifications", "有结果"),
                _ => continue,
            };
            if e["claimed_task"].is_string() {
                e["task_id"] = e["claimed_task"].clone();
            }
            e["status"] = status.into();
            e["references"] = json!(
                ["reply_id", "artifact", "verification"]
                    .into_iter()
                    .map(|k| field(&e, k))
                    .filter(|id| !id.is_empty())
                    .collect::<Vec<_>>()
            );
            data[list].as_array_mut().unwrap().push(e);
        }
        data["calls"]=rows(db,&format!("{} SELECT event_id id,event_id,at,group_id,member_id,task_id,post_id,ability_id FROM confirmed
            WHERE post_id=?1 AND goal_id=?2 ORDER BY seq DESC",abilities::CONFIRMED),params![id,goal])?.into();
        data["post"] = post(selected, true);
        return Ok(data);
    }
    let filter="p.goal_id=?1 AND (p.id=p.root_post OR ?8) AND
      (?3 IS NULL OR p.created_at>=?3) AND (?4 IS NULL OR p.created_at<=?4)
      AND (?5 IS NULL OR (?5='other' AND (p.type<>'work' OR p.id<>p.root_post)) OR
         (?5='reply' AND p.id<>p.root_post) OR (p.id=p.root_post AND p.type=?5)) AND (?6 IS NULL OR EXISTS (
        SELECT 1 FROM host.board_public b WHERE b.post_id=p.id AND b.state=?6))
      AND (?7 IS NULL OR p.group_id=?7 OR EXISTS (
        SELECT 1 FROM host.board_claims c WHERE c.public_task=p.public_task AND c.group_id=?7))
      AND
      (?2 IS NULL OR instr(lower(p.id||' '||p.text||' '||p.group_id||' '||p.member_id||' '||p.refs||' '||p.public_task),lower(?2))>0
       OR EXISTS(SELECT 1 FROM host.board_posts r WHERE r.root_post=p.id AND instr(lower(r.id||' '||r.text||' '||r.refs),lower(?2))>0))";
    let term = optional(input, "query");
    let from = input["from"].as_i64();
    let to = input["to"].as_i64();
    let full = input["include_replies"] == true;
    let kind = optional(input, "post_type");
    let status = optional(input, "board_status");
    let group = optional(input, "group_id");
    let limit = page_size(input)?;
    let before = input["before"].as_i64();
    let total: i64 = db.query_row(
        &format!("SELECT count(*) FROM host.board_posts p WHERE {filter}"),
        params![goal, term, from, to, kind, status, group, full],
        |r| r.get(0),
    )?;
    let mut list = rows(
        db,
        &format!(
            "{POST} WHERE {filter} AND (?9 IS NULL OR p.rowid<?9)
      ORDER BY p.rowid DESC LIMIT ?10"
        ),
        params![
            goal,
            term,
            from,
            to,
            kind,
            status,
            group,
            full,
            before,
            limit + 1
        ],
    )?;
    let more = list.len() > limit as usize;
    list.truncate(limit as usize);
    let next = list.last().and_then(|r| r["position"].as_i64());
    let posts = list
        .into_iter()
        .map(|row| post(row, false))
        .collect::<Vec<_>>();
    let mut data = json!({"posts":posts,"next":next,"has_more":more,"total":total});
    if full {
        let calls = rows(
            db,
            &format!(
                "{} SELECT post_id,count(*) n FROM confirmed WHERE goal_id=?1 AND post_id IS NOT NULL GROUP BY post_id",
                abilities::CONFIRMED
            ),
            [goal],
        )?;
        for p in data["posts"].as_array_mut().unwrap() {
            p["call_count"] = calls
                .iter()
                .find(|r| r["post_id"] == p["id"])
                .map(|r| r["n"].clone())
                .unwrap_or(json!(0));
        }
        data["counts"] = rows(
            db,
            &format!(
                "SELECT CASE WHEN p.id=p.root_post THEN p.type ELSE 'reply' END category,count(*) n
            FROM host.board_posts p WHERE {filter} GROUP BY 1"
            ),
            params![
                goal,
                term,
                from,
                to,
                None::<String>,
                None::<String>,
                group,
                full
            ],
        )?
        .into();
    }
    Ok(data)
}

// 搜索只返回定位信息与脱敏摘要。展开帖子仍经过对应目标的查询。
pub(super) fn lookup(db: &Connection, input: &Value) -> Result<Value> {
    let term = required(input, "query")?;
    let limit = page_size(input)?;
    let before = input["before"].as_i64();
    let from = input["from"].as_i64();
    let to = input["to"].as_i64();
    let matches = "WITH records AS (
      SELECT t.seq,t.id,t.at,t.goal_id,t.sender source,t.recipient target,t.group_id,
         CASE WHEN t.kind='board.posted' THEN p.id END post_id,
         CASE WHEN t.kind='group.message' THEN coalesce(nullif(m.text,''),p.text,
             CASE WHEN json_valid(h.text) THEN json_extract(h.text,'$.text') END,json_extract(e.data,'$.text')) ELSE p.text END text,
         CASE WHEN t.kind='group.message' THEN coalesce(m.id,nullif(json_extract(e.data,'$.message_id'),''),t.id) END message_id
      FROM timeline t JOIN host.events e ON e.seq=t.seq AND e.id=t.id
      LEFT JOIN host.group_messages m ON m.id=json_extract(e.data,'$.message_id') AND m.goal_id=t.goal_id
      LEFT JOIN host.handoffs h ON h.id=json_extract(e.data,'$.message_id') AND h.goal_id=t.goal_id
      LEFT JOIN host.board_posts p ON p.id=coalesce(m.post_id,nullif(e.post_id,'')) AND p.goal_id=t.goal_id
      WHERE t.kind IN ('board.posted','group.message')
        AND (?2 IS NULL OR t.at>=?2) AND (?3 IS NULL OR t.at<=?3)),
      matches AS (SELECT * FROM records WHERE instr(lower(id||' '||coalesce(post_id,'')||' '||group_id||' '||
        coalesce(message_id,'')||' '||coalesce(text,'')),lower(?1))>0)";
    // 和日志使用相同的匹配条件。在游标之前统计两路交集，避免仅按当前页去重导致总数随翻页跳动。
    let filter = timeline::Filter::new(input)?;
    let args = [term.to_owned().into(), from.into(), to.into()];
    let counts = one(
        db,
        &format!(
            "{matches} SELECT count(*) total,count(*) FILTER (WHERE {}) overlap
            FROM matches x JOIN timeline t ON t.seq=x.seq {}",
            filter.clause, filter.joins
        ),
        rusqlite::params_from_iter(args.into_iter().chain(filter.args)),
    )?;
    let mut found = rows(
        db,
        &format!(
            "{matches} SELECT * FROM matches WHERE (?4 IS NULL OR seq<?4) ORDER BY seq DESC LIMIT ?5"
        ),
        params![term, from, to, before, limit + 1],
    )?;
    let more = found.len() > limit as usize;
    found.truncate(limit as usize);
    for row in &mut found {
        row["text"] = redact(field(row, "text"))
            .chars()
            .take(160)
            .collect::<String>()
            .into();
    }
    Ok(json!({"found":found,"has_more":more,"total":counts["total"],"overlap":counts["overlap"]}))
}

//! 与作用域无关的原生会话、笔记、草稿和推理摘要从不进入可检索关系。
use super::*;

// 搜索与读取共用授权边界。原生工具回执只返回允许的工具条目，
// 排除协作工具本身，以免经另一成员的检索结果再次取得私信。
const VISIBLE: &str = "
WITH visible(kind,id,at,task_id,author,text,details) AS (
  SELECT 'message',m.id,m.at,m.task_id,m.member_id,m.text,
         json_object('role',m.role,'reply_to',m.reply_to,'goal_id',m.goal_id,
                     'card',json(m.card),'reference',m.reference,
                     'references',(SELECT json_group_array(l.object_id ORDER BY l.position) FROM message_links l WHERE l.message_id=m.id),
                     'decision',(SELECT json_object('id',d.id,'status',d.state,'answer',d.answer)
                                 FROM decisions d WHERE d.message_id=m.id),
                     'media',(SELECT json_group_array(json_object('id',b.id,'name',b.name,'type',b.type,'size',b.size,'hash',b.hash))
                              FROM media b WHERE b.message_id=m.id))
  FROM messages m WHERE ?1='core' AND m.group_id=?1 AND (m.goal_id=?5 OR EXISTS(SELECT 1 FROM tasks t WHERE t.id=m.task_id AND t.goal_id=?5 AND m.goal_id='')) AND m.role IN ('core','human','host')
      AND (?3='' OR ?3='message') AND (?4='' OR m.id=?4)
  UNION ALL
  SELECT 'message',m.id,m.created_at,m.task_id,m.member_id,m.text,
         json_object('from_group',m.from_group,'to_group',m.to_group,'reply_to',m.reply_to,'goal_id',m.goal_id)
  FROM group_messages m WHERE m.goal_id=?5 AND m.kind='direct' AND (m.member_id=?2 OR EXISTS(
     SELECT 1 FROM jobs j WHERE j.id=m.read_by AND j.member_id=?2))
     AND (?3='' OR ?3='message') AND (?4='' OR m.id=?4)
  UNION ALL
  SELECT 'handoff',h.id,h.created_at,h.task_id,h.sender,h.text,
         json_object('recipient',h.recipient,'kind',h.kind)
  -- 跨群委派入队不等于收件。目标回合核对当前权限并登记读取后才可从历史检索。
  FROM handoffs h WHERE h.goal_id=?5 AND (h.sender=?2 OR (h.recipient=?2 AND (h.kind<>'request' OR h.read_by<>'')))
      AND (?3='' OR ?3='handoff') AND (?4='' OR h.id=?4)
      AND (h.kind<>'group_retention' OR (h.goal_id=?5 AND EXISTS(
          SELECT 1 FROM group_lifecycle l WHERE l.group_id=h.sender AND l.steward=?1 AND l.stage='released')))
  UNION ALL
  SELECT 'receipt',e.id,e.at,e.task_id,e.member_id,json_extract(e.data,'$.item'),
         json_object('stage',json_extract(e.data,'$.stage'),'action_id',e.action_id,'attempt_id',e.attempt_id)
  FROM events e WHERE e.goal_id=?5 AND e.kind='receipt'
      AND (?3='' OR ?3='receipt') AND (?4='' OR e.id=?4)
      AND EXISTS(SELECT 1 FROM jobs j WHERE j.task_id=e.task_id AND j.member_id=?2
                 AND (j.attempt_id<>'' OR j.state IN ('claimed','running','done')))
      AND json_extract(e.data,'$.item.type') IN ('commandExecution','fileChange','mcpToolCall','webSearch','dynamicToolCall','tool_use','tool_result')
      AND (e.member_id=?2 OR (instr(lower(e.data),'notes.md')=0 AND instr(e.data,'/drafts/')=0))
      AND lower(coalesce(json_extract(e.data,'$.item.tool'),json_extract(e.data,'$.item.name'),'')) NOT LIKE 'e0%'
      AND lower(coalesce(json_extract(e.data,'$.item.tool'),json_extract(e.data,'$.item.name'),'')) NOT GLOB 'mcp__e0*'
      AND lower(coalesce(json_extract(e.data,'$.item.server'),'')) NOT LIKE 'e0%'
)";

pub(super) fn search(db: &Connection, a: &Actor, args: &Value) -> Result<Value> {
    let offset = args["before"].as_i64().unwrap_or(0);
    let mut records = query(
        db,
        &format!(
            "{VISIBLE}
        SELECT kind,id,at,task_id,author,substr(text,1,180) AS snippet FROM visible
        WHERE instr(lower(text),lower(?6))>0 OR instr(lower(details),lower(?6))>0
        ORDER BY at DESC,id DESC LIMIT 26 OFFSET ?7"
        ),
        params![
            a.group,
            a.member,
            field(args, "kind"),
            "",
            a.goal,
            field(args, "query"),
            offset
        ],
    )?;
    let mut result = json!({});
    if records.len() > 25 {
        records.truncate(25);
        result["before"] = (offset + 25).into();
    }
    result["records"] = records.into();
    Ok(result)
}

pub(super) fn read(db: &Connection, a: &Actor, args: &Value) -> Result<Value> {
    let key = field(args, "id");
    let kind = field(args, "kind");
    let mut record = one(
        db,
        &format!("{VISIBLE} SELECT * FROM visible"),
        params![a.group, a.member, kind, key, a.goal],
    )
    .context("记录不存在或超出当前成员的读取范围")?;
    record["details"] = parsed(field(&record, "details"));
    if kind == "receipt" {
        record["item"] = parsed(field(&record, "text"));
        record
            .as_object_mut()
            .context("无效的工具回执")?
            .remove("text");
    }
    a.record(db, "record.read", json!({"read_of":key,"kind":kind}))?;
    Ok(record)
}

// 图片必须在这一次尝试中随输入提交。仅有元数据或其他成员、其他回合的交付记录均无效。
pub(super) fn image_result(db: &Connection, a: &Actor, args: &Value) -> Result<Value> {
    let key = field(args, "media_id");
    let text = field(args, "result").trim();
    ensure!(
        !text.is_empty() && text.chars().count() <= 2000,
        "分析结果须为 1 至 2000 个字"
    );
    let source = db
        .query_row(
            "SELECT e.id FROM events e JOIN media b ON b.id=? AND b.type LIKE 'image/%'
        JOIN tasks t ON t.id=e.task_id AND b.message_id=t.source
        WHERE e.attempt_id=? AND e.task_id=? AND e.member_id=? AND e.kind='accepted'
        AND EXISTS(SELECT 1 FROM json_each(e.data,'$.media_ids') WHERE value=b.id)
        ORDER BY e.seq DESC LIMIT 1",
            params![key, a.attempt, a.task, a.member],
            |r| r.get::<_, String>(0),
        )
        .optional()?
        .context("本次尝试没有这件原图的交付回执")?;
    let receipt = a.record(
        db,
        "media.analyzed",
        json!({"media_id":key,"delivery":source,"sha256":hash(text)}),
    )?;
    let saved = db.execute(
        "INSERT OR IGNORE INTO media_results VALUES(?,?,?,?,?,?)",
        params![receipt, key, a.attempt, a.member, now(), text],
    )?;
    ensure!(saved == 1, "本次尝试已经登记过这件图片的分析结果");
    Ok(json!({"id":receipt}))
}

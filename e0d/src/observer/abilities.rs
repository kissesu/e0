//! 用原件号、任务、核对号和命令回执把事实连起来。观察者打开页面不算成员阅读。
use super::*;

// O5 和 O6 复用同一口径。选择、命令、内容核对须来自同一任务、同一尝试及同一修订。
pub(super) const CONFIRMED:&str="WITH confirmed AS (
    SELECT c.ability_id,e.id event_id,e.seq,e.at,e.group_id,e.member_id,e.task_id,e.goal_id,
        json_extract(s.data,'$.choice') choice,r.release_id version,
        CASE WHEN discovery.kind='board.read' THEN discovery.post_id END post_id
    FROM host.ability_calls c JOIN host.abilities a ON a.id=c.ability_id
      JOIN host.events e ON e.id=c.receipt AND e.attempt_id=c.attempt_id AND e.kind='receipt'
      JOIN host.events s ON s.id=c.selection AND s.task_id=e.task_id AND s.attempt_id=c.attempt_id
        AND s.kind='capability.selected' AND s.seq<e.seq AND json_extract(s.data,'$.hash')=a.hash
      JOIN host.task_releases r ON r.task_id=e.task_id
      LEFT JOIN host.events discovery ON discovery.id=c.discovery AND discovery.task_id=c.task_id
    WHERE c.state='completed' AND json_extract(e.data,'$.stage')='completed' AND e.task_id=c.task_id
      AND e.group_id=c.group_id AND e.member_id=c.member_id AND coalesce(json_extract(e.data,'$.late'),0)=0
      AND EXISTS(SELECT 1 FROM host.events done WHERE done.attempt_id=c.attempt_id AND done.kind='capability.called'
          AND json_extract(done.data,'$.receipt')=e.id AND json_extract(done.data,'$.hash')=a.hash
          AND json_extract(done.data,'$.state')='completed' AND json_extract(done.data,'$.call')=c.id)
)";

pub(super) fn read(db: &Connection, input: &Value) -> Result<Value> {
    let specified_by = format!("登记时注明由{}指定", crate::db::person(db)?);
    let goal = input["goal_id"].as_str();
    let list=rows(db,"SELECT a.id,a.family,a.name,a.goal_id,a.task_id,a.origin_task,a.artifact,
        a.verification,a.details,a.hash,a.member_id,
        (SELECT CASE WHEN s.state='active'
            AND EXISTS(SELECT 1 FROM host.ability_selections n WHERE n.family=a.family AND n.seq>s.seq)
            THEN 'retained' ELSE s.state END FROM host.ability_selections s WHERE s.ability_id=a.id
            ORDER BY s.seq DESC LIMIT 1) state
        FROM host.abilities a WHERE ?1 IS NULL OR a.goal_id=?1 OR EXISTS(
            SELECT 1 FROM host.ability_calls c WHERE c.ability_id=a.id AND c.goal_id=?1 AND c.receipt<>'')
        ORDER BY a.created_at DESC,a.rowid DESC",[goal])?;
    let mut data = Vec::with_capacity(list.len());
    for ability in list {
        let id = field(&ability, "id");
        let meta = parsed(field(&ability, "details"));
        let mut steps = steps(db, &ability)?;
        if let Some(scope) = goal {
            // 原件、修订和分享按真实来源保留，使用方的阅读和调用只计所选范围。
            steps.retain(|s| !matches!(field(s, "kind"), "call" | "read") || s["goal_id"] == scope);
        }
        let mut claims = Vec::new();
        for issue in rows(db,"SELECT c.state,c.receipt,c.created_at FROM host.ability_calls c
             WHERE c.ability_id=? AND c.state IN ('failed','unknown') AND c.receipt<>'' AND (?2 IS NULL OR c.goal_id=?2) ORDER BY c.created_at",params![id,goal])?{
            claims.push(json!({"title":"调用未通过核对","status":if issue["state"]=="failed"{"确认失败"}else{"未知"},
              "text":"保留原始命令回执，未计入成功调用","event_id":issue["receipt"]}));
        }
        let mut calls = 0;
        let mut specified = 0;
        let mut unknown = 0;
        for step in &mut steps {
            match field(step, "kind") {
                "call" => {
                    calls += 1;
                    match field(step, "choice") {
                        "human" => specified += 1,
                        _ => unknown += 1,
                    }
                }
                "gap" => step["text"] = json!(field(&meta, "gap")),
                "proposal" => {
                    let attribution = match field(&meta, "origin") {
                        "human" => specified_by.as_str(),
                        "team" => "登记时注明由团队提出",
                        _ => "发起来源未知",
                    };
                    step["text"] = json!(format!("登记「{}」", field(&ability, "name")));
                    claims.push(json!({"title":"登记来源","text":attribution,"event_id":step["event_id"],
                        "status":if field(&meta,"origin")=="unknown"||field(&meta,"origin").is_empty(){"未知"}else{"部分支持"}}));
                }
                "verify" => {
                    claims.push(
                        json!({"title":"通过原问题与正常行为复测","text":step["text"],
                        "status":"有据","event_id":step["event_id"]}),
                    );
                }
                _ => {}
            }
            step.as_object_mut().unwrap().remove("choice");
        }
        let status = match field(&ability, "state") {
            "deprecated" => "已弃用",
            "retained" => "保留对照",
            "disabled" => "已暂停",
            _ if calls > 0 => "贡献未明",
            "active" => "接入工作",
            _ => "原例验证",
        };
        let mut row = json!({"id":id,"name":ability["name"],"family":ability["family"],"status":status,
            "summary":field(&meta,"scope"),"goal_id":ability["goal_id"],"task_id":ability["task_id"],
            "events":steps,"claims":claims});
        if unknown == 0 && calls > 0 {
            row["human_calls"] = json!(specified)
        }
        data.push(row)
    }
    Ok(clean(json!({"abilities":data})))
}

fn steps(db: &Connection, a: &Value) -> Result<Vec<Value>> {
    let args = params![
        field(a, "id"),
        field(a, "artifact"),
        field(a, "verification"),
        field(a, "origin_task"),
        field(a, "hash")
    ];
    // 单独读原始证据。分享的是该版本的原件时，即使先于入目录也保留真实时间。
    let mut data=rows(db,"WITH
        proof AS (SELECT * FROM host.events WHERE id=?3 AND kind='verification.submitted' AND task_id=?4
            AND json_extract(data,'$.verdict')='supported' AND json_extract(data,'$.stale')=0
            AND json_extract(data,'$.candidate.id')=?2 AND json_extract(data,'$.candidate.hash')=?5),
        registered AS (SELECT id FROM host.events WHERE kind='capability.registered' AND json_extract(data,'$.id')=?1),
        posts AS (SELECT b.id FROM host.board_posts b WHERE b.artifact=?2 OR EXISTS(
            SELECT 1 FROM json_each(b.refs) r WHERE json_extract(r.value,'$.id') IN (?1,?2))),
        items(event_id,kind,text,status) AS (
            SELECT coalesce(nullif(json_extract(p.data,'$.correction'),''),r.id),'gap','',NULL
              FROM registered r LEFT JOIN proof p ON 1
            UNION ALL SELECT id,'proposal','',NULL FROM registered
            UNION ALL SELECT id,'build',json_extract(data,'$.name'),NULL FROM host.events
              WHERE task_id=?4 AND kind='artifact.created' AND json_extract(data,'$.artifact_id')=?2
              AND json_extract(data,'$.sha256')=?5
            UNION ALL SELECT id,'verify',coalesce(json_extract(data,'$.observed'),json_extract(data,'$.evidence')),
              '验证通过' FROM proof
            UNION ALL SELECT s.id,CASE WHEN state='disabled' THEN 'disable' WHEN state='deprecated' THEN 'retire'
                WHEN EXISTS(SELECT 1 FROM host.ability_selections prev WHERE prev.ability_id=?1 AND prev.seq<s.seq)
                    THEN 'restore' ELSE 'adopt' END,s.reason,
                  CASE state WHEN 'disabled' THEN '已暂停' WHEN 'deprecated' THEN '已弃用' ELSE '后续默认使用' END
                  FROM host.ability_selections s WHERE s.ability_id=?1
            UNION ALL SELECT id,'share','在消息板分享成果',NULL FROM host.events WHERE kind='board.posted' AND post_id IN posts
            UNION ALL SELECT id,'read','已读成果说明',NULL FROM host.events WHERE kind='board.read' AND post_id IN posts
        )
        SELECT e.id event_id,e.at,e.group_id,e.member_id,e.task_id,e.goal_id,nullif(e.post_id,'') post_id,
          i.kind,i.text,i.status,c.release_id version
        FROM items i JOIN host.events e ON i.event_id=e.id LEFT JOIN host.release_choices c ON c.cause=e.id AND i.kind IN ('adopt','restore','retire','disable')
        ORDER BY e.seq",args)?;
    let sql=format!("{CONFIRMED} SELECT event_id,at,group_id,member_id,task_id,goal_id,
        'call' kind,'调用完成' text,choice,version,post_id FROM confirmed WHERE ability_id=? ORDER BY seq");
    let calls = rows(db, &sql, [field(a, "id")])?;
    data.extend(calls);
    data.sort_by_key(|step| step["at"].as_i64().unwrap_or_default());
    Ok(data)
}

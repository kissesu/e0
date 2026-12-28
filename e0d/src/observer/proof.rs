//! 独立留存按批次核对，逐条重算事件正文和归属字段的摘要，不把宿主给出的哈希当作内容本身。
use super::*;
pub(super) fn digest(db: &Connection, first: i64, last: i64) -> Result<String> {
    let items:String=db.query_row("SELECT coalesce(group_concat(entry,''),'') FROM
       (SELECT seq||':'||id||':'||hash||char(10) entry FROM archive.proofs WHERE seq BETWEEN ? AND ? ORDER BY seq)",
        params![first,last],|r|r.get(0))?;
    Ok(sha(items))
}

// 正文是数据库中实际保存的字段。重新序列化时仅排除提交顺序和摘要本身。
fn recompute(row: &rusqlite::Row<'_>) -> Result<String> {
    let mut record = json!({"at":row.get::<_,i64>("at")?});
    for key in [
        "id",
        "kind",
        "goal_id",
        "flow_id",
        "task_id",
        "group_id",
        "member_id",
        "action_id",
        "attempt_id",
        "cause",
        "build",
        "corrects",
        "post_id",
        "read_of",
        "prev_hash",
    ] {
        record[key] = row.get::<_, String>(key)?.into();
    }
    record["data"] = serde_json::from_str(&row.get::<_, String>("data")?)?;
    let digest = sha(serde_json::to_vec(&record)?);
    if digest != row.get::<_, String>("hash")? {
        // 老事件的签名原文使用原字段名，绝不修改存量事件。
        let id = record.as_object_mut().unwrap().remove("goal_id").unwrap();
        record["project_id"] = id;
        return Ok(sha(serde_json::to_vec(&record)?));
    }
    Ok(digest)
}

pub(super) fn verify(db: &Connection, input: &Value) -> Result<Value> {
    let filter = timeline::Filter::new(input)?;
    let mut statement = db.prepare(&format!(
        "SELECT e.*,p.id independent_id,p.hash independent_hash,p.batch,
        a.first,a.last,a.digest,t.id timeline_id
        FROM timeline t LEFT JOIN host.events e ON e.seq=t.seq
        LEFT JOIN archive.proofs p ON p.seq=t.seq LEFT JOIN archive.batches a ON a.first=p.batch
        {} WHERE {} ORDER BY t.seq",
        filter.joins, filter.clause
    ))?;
    let mut records = statement.query(rusqlite::params_from_iter(filter.args))?;
    let (mut matched, mut different, mut missing, mut unverified) = (0_i64, 0_i64, 0_i64, 0_i64);
    let mut last_batch = None;
    let mut intact = false;
    while let Some(record) = records.next()? {
        let Some(id) = record.get::<_, Option<String>>("id")? else {
            missing += 1;
            continue;
        };
        let Some(first) = record.get::<_, Option<i64>>("first")? else {
            unverified += 1;
            continue;
        };
        if last_batch != Some(first) {
            last_batch = Some(first);
            intact =
                digest(db, first, record.get("last")?)? == record.get::<_, String>("digest")?;
        }
        if !intact {
            unverified += 1;
            continue;
        }
        let expected: String = record.get("independent_hash")?;
        if id == record.get::<_, String>("independent_id")?
            && id == record.get::<_, String>("timeline_id")?
            && expected == record.get::<_, String>("hash")?
            && recompute(record).is_ok_and(|v| v == expected)
        {
            matched += 1;
        } else {
            different += 1;
        }
    }
    Ok(
        json!({"checked_at":now(),"matched":matched,"different":different,"missing":missing,"unverified":unverified}),
    )
}

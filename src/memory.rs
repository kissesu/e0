use super::*;
pub fn initialize(db: &Db, p: &str) -> Result<()> {
    db.execute(
        "insert into memory_partition select ?1,instance_id,?1,null,null,null from root",
        [p],
    )?;
    db.execute(
        "insert into memory_policy values(?1,1,1,1,null,0,'local')",
        [p],
    )?;
    db.execute("insert into capture_span values(?1,1,null,1,1)", [p])?;
    Ok(())
}
pub fn remember(db: &Db, p: &str, text: &str) -> Result<()> {
    let m = id();
    let seq: i64 = db.query_row(
        "select 1+coalesce(max(source_seq),0) from memory_source where scope=?",
        [p],
        |r| r.get(0),
    )?;
    db.execute(
        "insert into blob values(?1,?2,'local',?3,?4,'preference',1)",
        params![m, p, hash(text), text.len()],
    )?;
    db.execute("insert into memory_source values(?1,?2,1,'manual','owner','local',null,'explicit',?2,null,'all',?3,'private','valid',1,?4)",params![p,m,hash(text),seq])?;
    db.execute("insert into memory values(?1,1,'preference','手动偏好',?1,'local',100,null,null,'pending',null)",[&m])?;
    db.execute(
        "insert into memory_scope values(?1,1,1,?2,'brief',null,null,'active')",
        params![m, p],
    )?;
    db.execute(
        "insert into memory_link values(?1,?2,1,1,?2,1,'support',1)",
        params![p, m],
    )?;
    db.execute(
        "insert into preferences values(?1,?2,?3,?4)",
        params![m, p, text, now()],
    )?;
    db.execute("update memory set state='active' where memory_id=?", [&m])?;
    board::emit(db, p, "remember", &m, "已记住一条项目偏好")
}
pub fn recover(db: &mut Db, privacy: &Db, instance: &str) -> Result<()> {
    db.execute("update memory_gate set state='isolated'", [])?;
    let (lineage, applied): (String, i64) = db.query_row(
        "select lineage,applied_epoch from memory_gate where instance_id=?",
        [instance],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    let independent: String = privacy.query_row(
        "select lineage from privacy_root where instance_id=?",
        [instance],
        |r| r.get(0),
    )?;
    if independent != lineage {
        return Err("隐私记录世代不匹配".into());
    }
    let tx = db.transaction()?;
    tx.execute("update memory_gate set state='checking'", [])?;
    let mut high = 0;
    let mut st=privacy.prepare("select e.epoch,e.digest,l.scope,l.target_ref,l.receipt_id,l.requested_at,l.source_seq,(select count(*) from privacy_log where epoch=e.epoch) from privacy_epoch e left join privacy_log l on l.epoch=e.epoch and l.target_kind='memory' order by e.epoch")?;
    let mut items = st.query([])?;
    while let Some(row) = items.next()? {
        let (epoch, digest, p, m, r, at, seq, count): (
            i64,
            String,
            String,
            String,
            String,
            i64,
            i64,
            i64,
        ) = (
            row.get(0)?,
            row.get(1)?,
            row.get(2)?,
            row.get(3)?,
            row.get(4)?,
            row.get(5)?,
            row.get(6)?,
            row.get(7)?,
        );
        high += 1;
        let valid=privacy.query_row("select count(*) from privacy_log where epoch=?1 and scope=?2 and target_ref=?3 and receipt_id=?4 and requested_at=?5 and source_seq=?6 and item_id=target_kind",params![epoch,p,m,r,at,seq],|r|r.get::<_,i64>(0))?;
        if epoch != high
            || count != 2
            || valid != 2
            || digest != hash(json!([instance, epoch, p, m, r, at, seq]).to_string())
        {
            return Err("隐私记录不完整，已保持隔离".into());
        }
        if epoch <= applied {
            continue;
        }
        for kind in ["source", "memory"] {
            tx.execute("insert into \"forget\" values(?1,?2,?3,?4,?3,?5,null,'local',?6,'hidden',?7,null,?8)",params![instance,epoch,kind,p,m,at,r,seq])?;
        }
        tx.execute(
            "delete from preferences where memory_id=?1 and project=?2",
            params![m, p],
        )?;
    }
    if high < applied {
        return Err("隐私记录已回退，保持隔离".into());
    }
    tx.execute(
        "update memory_gate set state='rebuilding',applied_epoch=?1",
        [high],
    )?;
    tx.execute("update memory_gate set state='ready'", [])?;
    tx.commit()?;
    Ok(())
}
pub fn forget(db: &mut Db, privacy: &Db, instance: &str, p: &str, b: &V, r: &str) -> Result<()> {
    let m = field(b, "id", 64)?;
    if privacy.query_row("select exists(select 1 from privacy_log where receipt_id=?1 and scope=?2 and target_ref=?3)",params![r,p,m],|r|r.get::<_,bool>(0))?{return recover(db,privacy,instance)}
    let seq:i64=db.query_row("select source_seq from memory_source join preferences on memory_id=source_id and project=scope where scope=?1 and source_id=?2",params![p,m],|r|r.get(0))?;
    let e: i64 = privacy.query_row(
        "select coalesce(max(epoch),0)+1 from privacy_epoch",
        [],
        |r| r.get(0),
    )?;
    let at = now();
    db.execute("update memory_gate set state='isolated'", [])?;
    let tx = privacy.unchecked_transaction()?;
    tx.execute("insert into privacy_epoch select instance_id,?1,lineage,?2,'recorded',?3 from privacy_root",params![e,hash(json!([instance,e,p,m,r,at,seq]).to_string()),at])?;
    for kind in ["source", "memory"] {
        tx.execute(
            "insert into privacy_log values(?1,?2,?3,?4,?3,?5,null,null,?6,?7,'local',?8,'deny')",
            params![instance, e, kind, p, m, seq, r, at],
        )?;
    }
    tx.commit()?;
    recover(db, privacy, instance)
}

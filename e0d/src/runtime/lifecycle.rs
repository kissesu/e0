//! 群的生效与释放。文件和原生会话操作既不占用业务写事务，也不占用调度线程。
use super::*;
use crate::environment::{managed, regular, work};
use anyhow::Context;
use std::os::unix::fs::MetadataExt;
use std::path::Path;

fn key(id: &str) -> Result<&str> {
    ensure!(
        !id.is_empty()
            && id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'),
        "资源标识无效"
    );
    Ok(id)
}

// 只计本目录下的常规文件，不沿着原生客户端的链接去计算或删除用户文件。
fn bytes(path: &Path) -> std::io::Result<u64> {
    let info = path.symlink_metadata()?;
    if info.is_file() {
        return Ok(info.len());
    }
    if !info.is_dir() {
        return Ok(0);
    }
    fs::read_dir(path)?.try_fold(0, |total, file| Ok(total + bytes(&file?.path())?))
}

impl Runtime {
    pub(super) fn maintain_groups(self: &Arc<Self>) -> Result<()> {
        if self.store.read(|db| {
            Ok(db.query_row(
                "SELECT EXISTS(SELECT 1 FROM group_lifecycle WHERE stage='closing')
                 OR EXISTS(SELECT 1 FROM group_delegations d JOIN tasks t ON t.id=d.target_task
                       WHERE d.returned_at IS NULL AND t.state IN ('done','failed','stopped','unknown'))",
                [],
                |r| r.get::<_, bool>(0),
            )?)
        })? {
            let changed = self.store.write(|db| {
                let start = db.total_changes();
                ensemble::settle(db)?;
                Ok(db.total_changes() > start)
            })?;
            if changed {
                self.notify()
            }
        }
        if self.stopping.load(Ordering::Acquire) || self.group_io.load(Ordering::Acquire) {
            return Ok(());
        }
        let pending=self.store.read(|db|query(db,"SELECT l.*,g.project_id FROM group_lifecycle l
            JOIN groups g ON l.group_id=g.id WHERE l.stage IN ('preparing','releasing') AND g.status='paused'
              AND g.id<>'core' ORDER BY l.updated_at",[]))?;
        if pending.is_empty() {
            return Ok(());
        }
        self.group_io.store(true, Ordering::Release);
        let host = self.clone();
        thread::spawn(move || {
            let mut changed = false;
            for row in pending {
                if host.stopping.load(Ordering::Acquire) {
                    break;
                }
                let result = if row["stage"] == "preparing" {
                    host.prepare_group(&row)
                } else {
                    host.release_group(&row)
                };
                match result {
                    Ok(done) => changed |= done,
                    Err(err) => {
                        let issue = redact(&err.to_string());
                        if let Err(log)=host.store.write(|db|{
                            let group=field(&row,"group_id");
                            let prior:Option<String>=db.query_row("SELECT json_extract(data,'$.reason') FROM events
                                WHERE group_id=? AND kind='group.io_failed' ORDER BY seq DESC LIMIT 1",[group],|r|r.get(0)).optional()?;
                            if prior.as_deref()!=Some(&issue){
                                event(db,"group.io_failed",field(&row,"task_id"),"host",json!({"stage":row["stage"],"group_id":group,"reason":issue}))?;
                            }
                            Ok(())
                        }) {log_error("记录群资源处理失败",&log)}
                    }
                }
            }
            host.group_io.store(false, Ordering::Release);
            if changed {
                host.notify()
            }
        });
        Ok(())
    }

    fn prepare_group(&self, row: &Value) -> Result<bool> {
        let group = key(field(row, "group_id"))?;
        let root = &self.store.root;
        let dir = work(root, group);
        managed(root, &dir)?;
        environment::init(&dir)?;
        self.store.write(|db|{
            if !db.query_row("SELECT EXISTS(SELECT 1 FROM group_lifecycle WHERE group_id=? AND stage='preparing')",[group],|r|r.get::<_,bool>(0))?{
                return Ok(false)
            }
            ensemble::prepared(db,root,group)?;
            Ok(true)
        })
    }

    // 只处理稳定存储中属于该群的原件。重复接续时已有文件也必须与已交付版本相同。
    fn retain_tools(&self, row: &Value) -> Result<Vec<Value>> {
        let root = &self.store.root;
        let owner = key(required(row, "steward")?)?;
        let group = required(row, "group_id")?;
        ensure!(owner != group, "工具接收方不能是待释放群");
        let retained: Vec<Value> = serde_json::from_str(required(row, "retention")?)?;
        let mut tools = vec![];
        for item in retained {
            let id = key(required(&item, "artifact")?)?;
            let data = self.store.read(|db| {
                one(
                    db,
                    "SELECT a.path,a.hash FROM artifacts a JOIN tasks t ON t.id=a.task_id
                WHERE a.id=? AND t.group_id=? AND a.project_id=?",
                    params![id, group, field(row, "project_id")],
                )
            })?;
            let source = Path::new(required(&data, "path")?);
            let hash = required(&data, "hash")?;
            managed(root, source)?;
            ensure!(
                source.parent() == Some(root.join("artifacts").join(id).as_path())
                    && environment::digest(source)? == hash
                    && hash == required(&item, "hash")?,
                "交付材料发生变化"
            );
            if item["tool"] != true {
                continue;
            }
            let folder = work(root, owner).join("tools").join(id);
            managed(root, &folder)?;
            ensure!(
                work(root, owner).join(".git").is_dir(),
                "工具接收群的环境尚未就绪"
            );
            fs::create_dir_all(&folder)?;
            let dest = folder.join(source.file_name().context("缺少工具名称")?);
            managed(root, &dest)?;
            if !dest.try_exists()? {
                let mut file = tempfile::NamedTempFile::new_in(&folder)?;
                std::io::copy(&mut regular(source)?, &mut file)?;
                file.as_file().sync_all()?;
                ensure!(
                    environment::digest(file.path())? == hash,
                    "移交内容与原件不符"
                );
                file.persist_noclobber(&dest)?;
            }
            ensure!(
                environment::digest(&dest)? == hash,
                "接收群中有不同内容的同名文件"
            );
            tools.push(json!({"artifact":id,"path":dest,"hash":hash}));
        }
        Ok(tools)
    }

    fn release_group(&self, row: &Value) -> Result<bool> {
        let root = &self.store.root;
        let group = key(required(row, "group_id")?)?;
        ensure!(group != "core", "核心群不能解散");
        let task = field(row, "task_id");
        let (members,tasks,started)=self.store.read(|db|Ok((
            query(db,"SELECT id,status,EXISTS(SELECT 1 FROM events e WHERE kind='member.cleaned' AND e.member_id=m.id) cleaned
                FROM members m WHERE group_id=?",[group])?,
            query(db,"SELECT id,cleaned,state FROM tasks WHERE group_id=? AND public=0",[group])?,
            query(db,"SELECT data FROM events WHERE kind='group.cleanup_started' AND group_id=? ORDER BY seq DESC LIMIT 1",[group])?.pop()
        )))?;
        if tasks.iter().any(|t| t["cleaned"] != 1)
            || members.iter().any(|m| m["status"] != "disabled")
            || self
                .active
                .lock()
                .unwrap()
                .values()
                .any(|r| members.iter().any(|m| m["id"] == r.member))
        {
            return Ok(false);
        }
        for item in &tasks {
            let id = key(required(item, "id")?)?;
            ensure!(
                !root.join("trees").join(id).try_exists()?
                    && !root.join("drafts").join(id).try_exists()?,
                "仍有工作树或草稿未回收"
            );
        }
        let tools = self.retain_tools(row)?;
        let paths = ["work", "notes", "native/codex", "native/claude", "groups"]
            .map(|sub| root.join(sub).join(group));
        for path in &paths {
            managed(root, path)?
        }
        let plan = if let Some(record) = started {
            parsed(field(&record, "data"))
        } else {
            let mut dirs = vec![];
            let mut total = 0;
            for path in &paths {
                if path.try_exists()? {
                    total += bytes(path)?;
                    dirs.push(path.clone());
                }
            }
            let plan = json!({"group_id":group,"project_id":row["project_id"],"directories":dirs,
                "bytes":total,"tools":tools,"steward":row["steward"],"members":members.len(),"tasks":tasks.len()});
            self.store
                .write(|db| event(db, "group.cleanup_started", task, "host", plan.clone()))?;
            plan
        };
        native::verify_released(root, group)?;
        for m in &members {
            if m["cleaned"] == 0 {
                self.remove_member(group, key(required(m, "id")?)?)?
            }
        }
        for path in &paths {
            if path.try_exists()? {
                managed(root, path)?;
                fs::remove_dir_all(path)?;
            }
            ensure!(!path.try_exists()?, "仍有群资源未清除");
        }
        native::verify_released(root, group)?;
        self.store.write(|db|{
            ensure!(db.query_row("SELECT NOT EXISTS(SELECT 1 FROM sessions s JOIN members m ON m.id=s.member_id WHERE m.group_id=?1)
                AND NOT EXISTS(SELECT 1 FROM tasks t JOIN jobs j ON t.id=j.task_id WHERE t.group_id=?1 AND j.state IN ('running','claimed','queued','waiting'))
                AND NOT EXISTS(SELECT 1 FROM board_claims WHERE group_id=?1 AND active=1)",[group],|r|r.get::<_,bool>(0))?,"仍有群登记未释放");
            let n=db.execute("UPDATE group_lifecycle SET stage='released',updated_at=? WHERE group_id=? AND stage='releasing'",params![now(),group])?;
            ensure!(n==1,"释放状态已改变");
            db.execute("UPDATE groups SET status='released',rev=rev+1 WHERE id=?",[group])?;
            let mut result=plan;
            result["verified"]=json!(true);
            result["tracked_processes_remaining"]=json!(0);
            event(db,"group.released",task,"host",result)?;
            Ok(true)
        })
    }
}

// 委派双方只取得显式交接的稳定原件。公开工作的尝试还必须有本群的有效登记。
// 材料准备完成只能证明已交接，不能算作成员阅读或复现。
pub(super) fn materials(
    store: &Store,
    task: &Value,
    readable: &mut Vec<PathBuf>,
) -> Result<Vec<Value>> {
    let project = field(task, "project_id");
    if project.is_empty() {
        return Ok(vec![]);
    }
    let group = field(task, "group_id");
    let key_id = field(task, "id");
    let mut inputs=store.read(|db|{
        let mut inputs=query(db,
            "WITH transferred AS (
               SELECT d.materials entries,d.id source FROM group_delegations d
                 WHERE d.target_task=?1 AND d.to_group=?2 AND d.project_id=?3
                   AND (d.returned_at IS NULL OR (d.mode IN ('transfer','split','merge') AND d.state='claimed'))
               UNION ALL
               SELECT d.artifacts,d.id FROM group_delegations d
                 WHERE d.source_task=?1 AND d.from_group=?2 AND d.project_id=?3
                   AND d.source_rev=?4 AND d.mode='delegate' AND d.returned_at IS NOT NULL AND d.state='done'
            )
            SELECT a.id,a.name,a.hash,a.path,a.status,d.source,json_extract(j.value,'$.hash') expected
             FROM transferred d,json_each(d.entries) j JOIN artifacts a ON a.id=json_extract(j.value,'$.id')
             WHERE a.project_id=?3",
             params![key_id,group,project,task["rev"].as_i64()])?;
        // 解散时交付给创建群的原件，只挂到同一项目内实际收件人的回合。
        inputs.extend(query(db,
            "SELECT a.id,a.name,a.hash,a.path,a.status,h.id source,json_extract(j.value,'$.hash') expected
             FROM handoffs h JOIN group_lifecycle l ON l.group_id=h.sender AND l.stage='released'
             JOIN json_each(l.retention) j JOIN artifacts a ON a.id=json_extract(j.value,'$.artifact')
             JOIN tasks t ON t.id=a.task_id AND t.group_id=l.group_id
             WHERE h.kind='group_retention' AND l.steward=?1 AND h.project_id=?2 AND a.project_id=?2
               AND h.recipient=?3 AND h.read_by IN ('',?4)",
            params![group,project,field(task,"worker"),field(task,"job_id")])?);
        if !field(task,"post_id").is_empty() && ensemble::scope(db,project,group)?["board_read"]==true{
            inputs.extend(query(db,
                "SELECT a.id,a.name,a.hash,a.path,a.status,p.id source,a.hash expected
                 FROM board_claims c JOIN board_public b ON b.public_task=c.public_task
                 JOIN board_posts p ON p.id=b.post_id JOIN json_each(p.refs) j
                 JOIN artifacts a ON a.id=json_extract(j.value,'$.id') AND a.project_id=p.project_id
                 WHERE c.active=1 AND c.task_id=?1 AND p.id=?2 AND c.group_id=?3 AND p.project_id=?4
                   AND json_extract(j.value,'$.kind')='artifact' AND (p.group_id=?3 OR
                   json_array_length(p.groups)=0 OR ?3 IN (SELECT value FROM json_each(p.groups)))",
                params![key_id,field(task,"post_id"),group,project])?);
        }
        inputs.extend(ensemble::reply_materials(db,task)?);
        for record in &inputs {
            let origin=one(db,"SELECT t.id,t.group_id FROM artifacts a JOIN tasks t ON t.id=a.task_id
                WHERE a.id=? AND t.project_id=?",params![field(record,"id"),project])?;
            ensemble::check_transfer(db,field(&origin,"id"),field(&origin,"group_id"),group)?;
        }
        Ok(inputs)
    })?;
    for row in &inputs {
        let id = key(required(row, "id")?)?;
        let folder = store.root.join("artifacts").join(id);
        let path = Path::new(required(row, "path")?);
        managed(&store.root, path)?;
        ensure!(
            path.parent() == Some(&folder)
                && fs::read_dir(&folder)?.count() == 1
                && path.symlink_metadata()?.nlink() == 1
                && row["hash"] == row["expected"]
                && environment::digest(path)? == required(row, "hash")?,
            "移交的材料与登记内容不符"
        );
        if !readable.contains(&folder) {
            readable.push(folder)
        }
    }
    // 同一件原件可沿多次交接到达。每条登记都须核对，核对后只展示一次。
    let mut seen = std::collections::HashSet::new();
    inputs.retain(|row| seen.insert(field(row, "id").to_owned()));
    Ok(inputs)
}

#[cfg(test)]
mod tests;

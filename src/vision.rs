use super::*;
use std::time::Instant;

pub struct Grant {
    key: String,
    project: String,
    target: V,
    binding: String,
    started: Instant,
    issued: i64,
    window: u64,
}

fn sources(db: &Db, p: &str, t: &str) -> Result<V> {
    rows(db,"select json_object('id',q.proposal_id) from finding f join proposal q using(project_id,finding_id)
      join proposal_state s using(proposal_id)
      where f.project_id=? and f.task_id=? and f.status in ('linked','attached')
      and (s.state='accepted' or (f.status='attached' and q.rowid=(select max(x.rowid) from proposal x where x.project_id=f.project_id and x.finding_id=f.finding_id)))
      order by q.proposal_id",params![p,t])
}

pub fn detail(db: &Db, p: &str, b: &V) -> Result<String> {
    let t = field(b, "id", 64)?;
    let (control, _, paused) = board::control(db, p)?;
    if paused {
        return Err("项目已暂停".into());
    }
    let targets=rows(db,"select json_object('id',t.task_id,'rev',t.head_rev,'attempt',o.attempt_id,'candidate',o.candidate,'delivery',d.delivery_id)
      from task t left join operation o on o.project=t.project_id and o.task=t.task_id and o.stage not in ('done','failed')
      left join current_delivery d using(project_id,task_id) where t.project_id=? and t.task_id=?",params![p,t])?;
    if targets[0] != *b {
        return Err("画面验证目标已变化".into());
    }
    let seq: i64 = db.query_row(
        "select coalesce(max(seq),0) from activity where project=? and subject=?",
        params![p, t],
        |r| r.get(0),
    )?;
    let linked = sources(db, p, t)?;
    let count = linked.as_array().ok_or("发现记录无效")?.len();
    let digest = hash(linked.to_string());
    Ok(format!(
        "仅采集新建隔离样例窗口的连线区域一次。失焦、接管或关闭即停止。仅记录观察，不代表项目实测。\n控制 {control} · 动态 {seq} · 候选 {} · 交付 {}\n关联发现 {count} 项 · 来源摘要 {digest}",
        b["candidate"], b["delivery"]
    ))
}

impl App {
    pub fn vision(&mut self, p: &str, cmd: &str, b: &V, window: &V) -> Result<V> {
        if cmd == "vision" {
            let key = id();
            self.vision = Some(Grant {
                key: key.clone(),
                project: p.into(),
                target: b.clone(),
                binding: detail(&self.db, p, b)?,
                started: Instant::now(),
                issued: now(),
                window: window.as_u64().filter(|w| *w > 0).ok_or("缺少隔离窗口")?,
            });
            return Ok(json!({"grant":key}));
        }
        if !self
            .vision
            .as_ref()
            .is_some_and(|g| g.project == p && b["grant"] == g.key)
        {
            return Err("窗口授权无效".into());
        }
        let g = self.vision.take().ok_or("窗口授权已撤销")?;
        if cmd == "visionStop" {
            return Ok(V::Null);
        }
        let tx = self.db.transaction()?;
        let time = b["time"].as_i64().ok_or("缺少画面时间")?;
        let current = now();
        if b["window"] != g.window
            || g.started.elapsed() > Duration::from_secs(10)
            || time < g.issued
            || time > current
            || current - time > 2000
            || detail(&tx, p, &g.target)? != g.binding
        {
            return Err("画面或授权已失效".into());
        }
        let window = g.window;
        let stamp = hash(field(b, "stamp", 1024)?);
        let line = |key: &str| match b[key].as_bool() {
            Some(true) => Ok("遮挡"),
            Some(false) => Ok("正常"),
            None => Err("缺少连线读数"),
        };
        let t = field(&g.target, "id", 64)?;
        let candidate: Option<String> = tx
            .query_row(
                "select candidate_id from delivery where project_id=? and delivery_id=?",
                params![p, g.target["delivery"].as_str()],
                |r| r.get(0),
            )
            .optional()?;
        let candidate = g.target["candidate"].as_str().or(candidate.as_deref());
        let summary = format!(
            "隔离样例画面 · 上线{} · 下线{} · 修订 {} · 候选 {} · 窗口 {window} · {time} · 区域 {stamp} · 不替代项目验收",
            line("upperCovered")?,
            line("lowerCovered")?,
            g.target["rev"],
            candidate.unwrap_or("无")
        );
        board::emit(&tx, p, "vision", t, &summary)?;
        if let Some(c) = candidate {
            board::emit(&tx, p, "vision", c, &summary)?;
        }
        let sources = sources(&tx, p, t)?;
        for source in sources.as_array().unwrap() {
            board::emit(&tx, p, "vision", field(source, "id", 64)?, &summary)?;
        }
        tx.commit()?;
        Ok(json!({"summary":summary}))
    }
}

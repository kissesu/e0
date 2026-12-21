use super::*;

// 目录只收录已有消费端的设置。数值上限受本机约束，布尔值按开关处理。
struct Spec {
    key: &'static str,
    label: &'static str,
    initial: i64,
    min: i64,
    max: i64,
    capped: bool,
}
const fn item(
    key: &'static str,
    label: &'static str,
    initial: i64,
    min: i64,
    max: i64,
    capped: bool,
) -> Spec {
    Spec {
        key,
        label,
        initial,
        min,
        max,
        capped,
    }
}
const SPECS: &[Spec] = &[
    item("reduceMotion", "减少连线动效", 0, 0, 1, false),
    item("studyLimit", "研究 · 近 30 天演练单位上限", 16, 0, 16, true),
    item(
        "studyInterval",
        "研究 · 排期间隔（秒）",
        60,
        60,
        86400,
        false,
    ),
    item("warmEnabled", "启用保温演练", 0, 0, 1, false),
    item("warmMinutes", "保温时长（分钟）", 30, 15, 120, true),
    item("warmLead", "在缓存过期前（秒）", 30, 5, 120, false),
    item("warmCount", "每次开启最多演练次数", 3, 0, 20, true),
    item("warmTokens", "项目演练 Token 上限", 1000, 0, 1000000, true),
    item(
        "warmCost",
        "演练估价上限（微美元）",
        10000,
        0,
        1000000,
        true,
    ),
    item("warmBattery", "低电量暂停", 1, 0, 1, false),
    item("warmBackoff", "失败后退避（秒）", 60, 30, 3600, false),
    item("warmProvider", "演练提供方", 0, 0, 2, false),
];
fn revision(db: &Db, p: &str) -> Result<i64> {
    Ok(db.query_row(
        "select coalesce(max(seq),0) from setting_change where project is null or project=?",
        [p],
        |r| r.get(0),
    )?)
}
fn resolve(db: &Db, p: &str, s: &Spec) -> Result<V> {
    let mut query = db.prepare_cached(
        "select value from setting_change where project is ? and name=? order by seq desc limit 1",
    )?;
    let mut last = |project: Option<&str>| -> rusqlite::Result<Option<i64>> {
        Ok(query
            .query_row(params![project, s.key], |r| r.get(0))
            .optional()?
            .flatten())
    };
    let local = last(None)?;
    let custom = last(Some(p))?;
    let mut v = custom.or(local).unwrap_or(s.initial);
    let mut source = if custom.is_some() {
        "本项目"
    } else if local.is_some() {
        "本机"
    } else {
        "内置"
    };
    if s.capped && local.is_some_and(|cap| v > cap) {
        v = local.unwrap();
        source = "本机上限"
    }
    Ok(
        json!({"key":s.key,"label":s.label,"default":s.initial,"min":s.min,"max":s.max,"local":local,"project":custom,"value":v,"source":source}),
    )
}
pub fn value(db: &Db, p: &str, key: &str) -> Result<i64> {
    let spec = SPECS.iter().find(|s| s.key == key).ok_or("未知设置")?;
    Ok(resolve(db, p, spec)?["value"].as_i64().ok_or("无效配置")?)
}
fn effective(db: &Db, p: &str) -> Result<V> {
    let mut values = json!({});
    for s in SPECS {
        values[s.key] = json!(value(db, p, s.key)?);
    }
    Ok(values)
}
pub fn snapshot(db: &Db, p: &str, turn: &str) -> Result<()> {
    db.execute(
        "insert into run_settings values(?,?,?)",
        params![turn, revision(db, p)?, effective(db, p)?.to_string()],
    )?;
    capture_bots(db, p, turn)
}

// 入队时固定责任切面。受管会话在同一事务绑定尝试后再采集一次。
pub fn capture_bots(db: &Db, p: &str, turn: &str) -> Result<()> {
    db.execute(
        "with target as (
 select coalesce(a.task_id,r.task_id) task,coalesce(a.revision,r.revision) rev
 from turn t join session s using(project_id,session_id)
 left join attempt a using(project_id,attempt_id)
 left join analysis_run r on r.project=t.project_id and r.id=t.turn_id
 where t.project_id=?1 and t.turn_id=?2
 ), owners as (
 select b.bot_id from target join bot_role b on b.project_id=?1 and b.task_id=task
 and b.revision=rev and b.state='active'
 union
 select q.bot_id from target join finding f on f.project_id=?1 and f.task_id=task
 join proposal q using(project_id,finding_id)
 where f.status in ('linked','attached')
 and q.rowid=(select max(x.rowid) from proposal x where x.project_id=?1 and x.finding_id=f.finding_id)
 )
 update run_settings set effective=json_set(effective,'$.meterBots',
 (select json_group_array(bot_id) from owners)) where turn_id=?2",
        params![p, turn],
    )?;
    Ok(())
}

// 每个回合只出现一次。只在按 Bot 分组时展开已去重的归属。
const METERED: &str = "with metered as (
 select u.*,t.ordinal,s.session_id,s.attempt_id,m.provider,m.role,m.actual,
 coalesce(a.task_id,r.task_id) task,
 (select json_group_array(value) from (
 select s.bot_id value where s.bot_id is not null
 union select value from json_each(k.effective,'$.meterBots'))) bots
 from model_meter u join turn t using(turn_id)
 join session s using(project_id,session_id) join model m using(binding_id)
 left join attempt a using(project_id,attempt_id)
 left join analysis_run r on r.project=t.project_id and r.id=t.turn_id
 left join run_settings k on k.turn_id=t.turn_id
 where t.project_id=?1 and u.observed>=?2 and u.observed<?3 and m.role<>'simulation'
)";
const COUNTS: &str = "'known',count(total),'calls',count(*),'tokens',sum(total),'cost',sum(estimate_usd_micro),'priced',count(estimate_usd_micro)";

pub fn read(db: &Db, p: &str, body: &V) -> Result<V> {
    let from = body
        .get("from")
        .map(|v| v.as_i64().filter(|x| *x >= 0).ok_or("开始时间无效"))
        .transpose()?
        .unwrap_or(0);
    let until = body
        .get("until")
        .map(|v| v.as_i64().filter(|x| *x > from).ok_or("截止时间无效"))
        .transpose()?
        .unwrap_or(i64::MAX);
    let items = SPECS
        .iter()
        .map(|s| resolve(db, p, s))
        .collect::<Result<Vec<_>>>()?;
    let query = |sql: &str| rows(db, &format!("{METERED} {sql}"), params![p, from, until]);
    let summary = query(&format!(
        "select json_object('provider',provider,'role',role,'model',actual,{COUNTS}) from metered group by provider,role,actual order by sum(total) desc"
    ))?;
    let group = |key: &str, join: &str| {
        query(&format!(
            "select json_object('id',{key},{COUNTS}) from metered {join} where {key} is not null group by {key} order by sum(total) desc,{key}"
        ))
    };
    let mut by_task = group("task", "")?;
    let mut sample = json!({});
    for item in &items {
        sample[item["key"].as_str().ok_or("设置不存在")?] = item["value"].clone();
    }
    let scenario = match body.get("scenario") {
        None => "idle",
        Some(V::String(s))
            if matches!(
                s.as_str(),
                "idle"
                    | "battery"
                    | "message"
                    | "revoked"
                    | "unknown"
                    | "failed"
                    | "duplicate"
                    | "tool"
                    | "costUnknown"
            ) =>
        {
            s.as_str()
        }
        _ => return Err("未知演练场景".into()),
    };
    let preview = warm_preview(&sample, scenario, board::control(db, p)?.2);
    let mut view =
        json!({"revision":revision(db,p)?,"items":items,"usage":summary,"preview":preview});
    if body["meter"] == true {
        view["projectUsage"] =
            query(&format!("select json_object({COUNTS}) from metered"))?[0].take();
        view["bySession"] = group("session_id", "")?;
        view["byBot"] = group("b.value", "join json_each(bots) b")?;
    } else {
        // 保持旧设置接口的任务行结构。
        for row in by_task.as_array_mut().unwrap() {
            row.as_object_mut().unwrap().remove("priced");
        }
    }
    view["byTask"] = by_task;
    if let Some(trace) = body.get("trace") {
        let condition = match trace.as_str() {
            Some("task") => "task=?4",
            Some("session") => "session_id=?4",
            Some("bot") => "exists(select 1 from json_each(bots) where value=?4)",
            Some("project") => "?4=?1",
            _ => return Err("用量视角无效".into()),
        };
        let before = body["before"].as_i64();
        let last = body["last"].as_str();
        view["turns"]=rows(db,&format!("{METERED} select json_object('id',turn_id,'session',session_id,'ordinal',ordinal,'task',task,'attempt',attempt_id,'bots',json(bots),'observed',observed,'role',role,'provider',provider,'model',actual,'tokens',total,'cost',estimate_usd_micro,'input',input,'output',output,'cached',cached,'created',created)
 from metered where {condition} and (?5 is null or (observed,turn_id)<(?5,?6)) order by observed desc,turn_id desc limit 40"),params![p,from,until,field(body,"target",80)?,before,last])?;
    }
    Ok(view)
}
pub fn write(db: &Db, p: &str, b: &V, receipt: &str) -> Result<V> {
    if b["revision"] != revision(db, p)? {
        return Err("设置已变化，请重新读取".into());
    }
    let scope = match b["scope"].as_str() {
        Some("local") => None,
        Some("project") => Some(p),
        _ => return Err("设置范围无效".into()),
    };
    let s = SPECS.iter().find(|s| b["key"] == s.key).ok_or("未知设置")?;
    let v = match b.get("value").ok_or("缺少设置值")? {
        V::Null => None,
        v => {
            let n = v.as_i64().ok_or("需要整数")?;
            if !(s.min..=s.max).contains(&n)
                || s.key == "warmMinutes" && !matches!(n, 15 | 30 | 60 | 120)
            {
                return Err("设置值超出范围".into());
            }
            Some(n)
        }
    };
    db.execute(
        "insert into setting_change(project,name,value,changed,source) values(?,?,?,?,?)",
        params![scope, s.key, v, now(), receipt],
    )?;
    board::emit(
        db,
        p,
        "settings",
        p,
        &format!(
            "已更新{}设置 · {}",
            if scope.is_some() { "项目" } else { "本机" },
            s.label
        ),
    )?;
    Ok(json!({"revision":revision(db,p)?}))
}

// 纯本地时钟和合成缓存凭据。没有创建模型请求或任务的能力。
#[derive(Default)]
struct Window {
    now: i64,
    expires: i64,
    count: i64,
    tokens: i64,
    cost: i64,
    failed_at: Option<i64>,
    busy: bool,
    paused: bool,
    revoked: bool,
    battery: bool,
    used: bool,
    proof: bool,
    tool: bool,
    unpriced: bool,
}
fn gate(v: &V, w: &Window) -> &'static str {
    let n = |key: &str| v[key].as_i64().unwrap_or(0);
    if n("warmEnabled") != 1 {
        return "已关闭";
    }
    if w.revoked || w.paused {
        return "已停止";
    }
    if w.tool {
        return "拒绝工具请求，已终止";
    }
    if w.unpriced {
        return "缺少估价，禁止消耗";
    }
    if w.busy {
        return "优先处理用户消息或任务";
    }
    if w.battery && n("warmBattery") == 1 {
        return "低电量暂停";
    }
    if !w.proof || w.now >= w.expires {
        return "缓存凭据缺失或过期";
    }
    if w.now >= 60 * n("warmMinutes") || w.count >= n("warmCount") {
        return "已到时长或次数上限";
    }
    if w.used {
        return "当前窗口已经处理";
    }
    if w.failed_at.is_some_and(|at| w.now - at < n("warmBackoff")) {
        return "失败退避中";
    }
    if w.tokens + 100 > n("warmTokens") || w.cost + 1000 > n("warmCost") {
        return "剩余额度不足";
    }
    if w.expires - w.now > n("warmLead") {
        return "尚未到期";
    }
    "可演练"
}
fn warm_preview(v: &V, scenario: &str, paused: bool) -> V {
    let mut w = Window {
        expires: 300,
        proof: scenario != "unknown",
        paused,
        battery: scenario == "battery",
        busy: scenario == "message",
        revoked: scenario == "revoked",
        used: scenario == "duplicate",
        tool: scenario == "tool",
        unpriced: scenario == "costUnknown",
        failed_at: (scenario == "failed").then_some(180),
        ..Default::default()
    };
    let mut times = Vec::new();
    loop {
        w.now = (w.expires - v["warmLead"].as_i64().unwrap_or(0))
            .min(60 * v["warmMinutes"].as_i64().unwrap_or(0));
        if let Some(failed) = w.failed_at {
            w.now = w.now.max(failed);
        }
        let status = gate(v, &w);
        if status != "可演练" {
            return json!({"status":status,"seconds":times,"tokens":w.tokens,"cost":w.cost,"provider":match v["warmProvider"].as_i64(){Some(1)=>"Claude",Some(2)=>"Codex",_=>"跟随模型"}});
        }
        w.failed_at = None;
        times.push(w.now);
        w.count += 1;
        w.tokens += 100;
        w.cost += 1000;
        w.expires = w.now + 300;
    }
}

// 同一调用仅在终稿落库一次。Codex 缓存读已含在输入，Claude 分开上报。
pub fn meter(db: &Db, turn: &str, u: &V) -> Result<()> {
    let provider:String=db.query_row("select provider from turn join session using(project_id,session_id) join model using(binding_id) where turn_id=?",[turn],|r|r.get(0))?;
    let (input, cached, created, output, total, cost) = normalize(&provider, u);
    let inserted = db.execute(
        "insert into model_meter values(?,?,?,?,?,?,?,?) on conflict(turn_id) do nothing",
        params![turn, now(), input, cached, created, output, total, cost],
    )?;
    if inserted==0 && !db.prepare("select 1 from model_meter where turn_id=? and (input,cached,created,output,total,estimate_usd_micro) is (?,?,?,?,?,?)")?.exists(params![turn,input,cached,created,output,total,cost])?{
        return Err("同一回合的用量回执冲突".into());
    }
    Ok(())
}
type Number = Option<i64>;
pub(crate) fn normalize(provider: &str, u: &V) -> (Number, Number, Number, Number, Number, Number) {
    let n = |k: &str| {
        u[k].as_i64()
            .filter(|x| (0..=1_000_000_000_000).contains(x))
    };
    if provider == "claude" {
        let (a, b, c, d) = (
            n("input_tokens"),
            n("cache_read_input_tokens"),
            n("cache_creation_input_tokens"),
            n("output_tokens"),
        );
        let total = [a, b, c, d].into_iter().sum::<Option<i64>>();
        (a, b, c, d, total, n("usdMicro"))
    } else if provider == "codex" {
        let (a, b, d) = (n("inputTokens"), n("cachedInputTokens"), n("outputTokens"));
        let sum = a.zip(d).map(|(x, y)| x + y);
        let total = if b.zip(a).is_some_and(|(b, a)| b > a)
            || sum.zip(n("totalTokens")).is_some_and(|(x, y)| x != y)
        {
            None
        } else {
            n("totalTokens").or(sum)
        };
        (a, b, None, d, total, None)
    } else {
        (None, None, None, None, None, None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn counts() {
        let claude = json!({"input_tokens":5,"output_tokens":7,"cache_read_input_tokens":11,"cache_creation_input_tokens":13,"usdMicro":42});
        let codex =
            json!({"inputTokens":40,"cachedInputTokens":10,"outputTokens":6,"totalTokens":46});
        assert_eq!(normalize("claude", &claude).4, Some(36));
        assert_eq!(normalize("claude", &claude).5, Some(42));
        assert_eq!(normalize("codex", &codex).4, Some(46));
        assert_eq!(
            normalize("codex", &json!({"inputTokens":0,"outputTokens":0})).4,
            Some(0)
        );
        assert_eq!(
            normalize(
                "codex",
                &json!({"inputTokens":1,"cachedInputTokens":2,"totalTokens":3})
            )
            .4,
            None
        );
        for p in ["claude", "codex"] {
            assert_eq!(normalize(p, &V::Null).4, None)
        }
    }
    #[test]
    fn no_work_during_warming() {
        let mut v = json!({});
        for s in SPECS {
            v[s.key] = json!(s.initial)
        }
        assert_eq!(warm_preview(&v, "idle", false)["status"], "已关闭");
        v["warmEnabled"] = json!(1);
        assert_eq!(
            warm_preview(&v, "idle", false)["seconds"],
            json!([270, 540, 810])
        );
        for case in [
            "battery",
            "message",
            "revoked",
            "unknown",
            "duplicate",
            "tool",
            "costUnknown",
        ] {
            assert_eq!(warm_preview(&v, case, false)["tokens"], 0);
        }
        assert_eq!(warm_preview(&v, "idle", true)["tokens"], 0);
        v["warmBackoff"] = json!(120);
        assert_eq!(warm_preview(&v, "failed", false)["status"], "失败退避中");
        let mut w = Window {
            now: 275,
            expires: 300,
            proof: true,
            ..Default::default()
        };
        assert_eq!(gate(&v, &w), "可演练");
        for state in [
            Window { busy: true, ..w },
            Window { revoked: true, ..w },
            Window { paused: true, ..w },
            Window { battery: true, ..w },
            Window { used: true, ..w },
            Window {
                failed_at: Some(271),
                ..w
            },
            Window { proof: false, ..w },
            Window { now: 300, ..w },
            Window { cost: 9999, ..w },
        ] {
            assert_ne!(gate(&v, &state), "可演练")
        }
        w.tokens = 901;
        assert_eq!(gate(&v, &w), "剩余额度不足");
    }
}

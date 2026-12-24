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
    item("studyLimit", "研究 · 近 30 天次数上限", 16, 0, 16, true),
    item(
        "studyInterval",
        "研究 · 排期间隔（秒）",
        60,
        60,
        86400,
        false,
    ),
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
    let mut view = json!({"revision":revision(db,p)?,"items":items,"usage":summary});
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
    // 旧讨论账本没有供应商和模型，单独列出并标明来源文件。
    let imported = rows(
        db,
        "select json_object('source',source,'calls',count(*),'tokens',sum(input+output),'cost',cast(round(sum(cost)*1e6) as integer))
         from discussion_usage where project=?1 and observed>=?2 and observed<?3 group by source",
        params![p, from, until],
    )?;
    if imported[0].is_object() {
        view["imported"] = imported;
    }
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
            if !(s.min..=s.max).contains(&n) {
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
}

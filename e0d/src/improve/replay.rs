//! 只保留登记过的调用形状和成败。复跑使用新的样本，信号和验证群都不接收原消息。
use super::*;
use regex::Regex;
use std::sync::LazyLock;

pub(crate) fn observe_reminder(
    db: &Connection,
    task: &str,
    line: &str,
    spec: Option<&Value>,
) -> Result<()> {
    static FORM: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
        r"(?s)^(每)?\s*[1-9][0-9]{0,5}\s*(?:秒钟?|分钟|小时|天)(?:后)?\s*([，,]?)\s*提醒我[：:，,\s]*[^：:，,\s]").unwrap()
    });
    static DAILY: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
        r"(?s)^每天\s*(?:[01]?[0-9]|2[0-3])[:：][0-5][0-9]\s*[，,]?\s*提醒我[：:，,\s]*[^：:，,\s]").unwrap()
    });
    let recipe = if let Some(parts) = FORM.captures(line) {
        if !parts[2].is_empty() {
            "reminder.comma"
        } else if parts.get(1).is_some() {
            "reminder.repeat"
        } else {
            "reminder.interval"
        }
    } else if DAILY.is_match(line) {
        "reminder.daily"
    } else {
        return Ok(());
    };
    let ok = spec.is_some();
    let receipt = event(
        db,
        "local.reminder",
        task,
        "host",
        json!({"recipe":recipe,"matched":ok}),
    )?;
    if !ok {
        crate::problems::collect(db, "regression", &receipt, 1, recipe)?;
    }
    Ok(())
}

fn example(recipe: &str) -> Result<(&'static str, i64, i64)> {
    Ok(match recipe {
        "reminder.comma" => ("3 分钟后，提醒我核对清单", 180000, 0),
        "reminder.interval" => ("2 小时后提醒我核对清单", 7200000, 0),
        "reminder.repeat" => ("每 7 分钟提醒我核对清单", 420000, 420000),
        "reminder.daily" => ("每天 09:45 提醒我核对清单", 0, 0),
        _ => bail!("未登记的本机提醒样本"),
    })
}

// 独立进程只接受固定类型，不接受路径、命令、原始材料或可写业务库。
pub fn sample(recipe: &str) -> Result<Value> {
    let (text, delay, _) = example(recipe)?;
    let scratch = tempfile::tempdir()?;
    let store = Store::create(scratch.path())?;
    store.write(|db|{
        let incoming=ingress::send(db,&json!({"text":text}))?;
        let started=now();
        let handled=crate::follow::local(db,required(&incoming,"task_id")?,text,Path::new(""))?.is_some();
        let mut follows=query(db,"SELECT kind,text,period,due_at,clock FROM follows",[])?;
        let count=follows.len();
        let f=follows.pop().unwrap_or(Value::Null);
        let due=f["due_at"].as_i64().unwrap_or_default();
        let time=if delay==0 {f["clock"]=="09:45"&&due>started}else{(started+delay..=now()+delay).contains(&due)};
        Ok(json!({"handled":handled,"count":count,"kind":f["kind"],"period":f["period"],"text":f["text"],"time":time}))
    })
}

pub(super) fn expected(recipe: &str) -> Result<Value> {
    let (_, _, period) = example(recipe)?;
    Ok(
        json!({"handled":true,"count":1,"kind":"reminder","period":period,"text":"核对清单","time":true}),
    )
}
pub(super) fn history(db: &Connection, step: &str) -> Result<Vec<Value>> {
    query(
        db,
        "SELECT id, json_extract(data,'$.recipe') recipe FROM events
        WHERE kind='local.reminder' AND json_extract(data,'$.matched')=1
        AND json_extract(data,'$.recipe')<>? ORDER BY seq DESC LIMIT 8",
        [step],
    )
}

pub(super) fn prompt(row: &Value) -> String {
    let step = field(row, "reproduce");
    let example=example(step).map(|(line,_,_)| {
        let detail=if step=="reminder.comma" {"时间与提醒我之间有中文或半角逗号。"}else{""};
        format!("本机提醒解析未接手。脱敏复现输入「{line}」。{detail}目标是离线创建一条正确的提醒。保持正文、间隔、已有写法和周期行为。入口 e0d/src/follow/parse.rs。")
    }).unwrap_or_else(|_|format!("按复现类型 {step} 和已登记的离线用例定位。若没有可确认的问题，保留源码。"));
    format!(
        "问题 {}，错误码 {}，同类信号 {} 次。{}\n仅修改群工作目录中的源码。不要改测试、依赖、构建脚本或审批机制。不要安装、访问其他目录或提交 Git。禁止联网。修复后仅简述修改，验证群将用独立命令复查。",
        field(row, "issue"),
        field(row, "code"),
        row["frequency"],
        example
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn existing_replay_has_the_scheduled_time_text_and_period() -> Result<()> {
        for recipe in [
            "reminder.interval",
            "reminder.repeat",
            "reminder.daily",
            "reminder.comma",
        ] {
            assert_eq!(sample(recipe)?, expected(recipe)?);
        }
        assert!(sample("任意原文").is_err());
        Ok(())
    }
}

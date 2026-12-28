//! 纯解析。创建、重复周期限制、授权及送达由调用方处理。
use super::daily;
use anyhow::Result;
use regex::Regex;
use serde_json::{Value, json};
use std::sync::LazyLock;

pub(super) fn reminder(line: &str, at: i64) -> Result<Option<Value>> {
    static TIMER: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r"(?s)^(每)?\s*([0-9]{1,8})\s*(秒钟?|分钟|小时|天)(?:后)?\s*(?:[，,]\s*)?提醒我[：:，,\s]*(.+)$",
        )
        .unwrap()
    });
    static CLOCK: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?s)^每天\s*([0-9]{1,2}[:：][0-9]{2})\s*(?:[，,]\s*)?提醒我[：:，,\s]*(.+)$")
            .unwrap()
    });
    let spec = if let Some(c) = TIMER.captures(line) {
        let factor = match &c[3] {
            "分钟" => 60,
            "小时" => 3600,
            "天" => 86400,
            _ => 1,
        };
        let delay = c[2].parse::<i64>()? * factor * 1000;
        json!({"kind":"reminder","text":c[4].trim(),"due_at":at+delay,"repeat":c.get(1).map(|_|delay)})
    } else if let Some(c) = CLOCK.captures(line) {
        json!({"kind":"reminder","text":c[2].trim(),"due_at":daily(&c[1].replace('：',":"),at)?,"repeat":"daily"})
    } else {
        return Ok(None);
    };
    Ok(Some(spec))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn separator_preserves_repeat_and_body() -> Result<()> {
        for sep in ["", "，", ",", "  , "] {
            let spec = reminder(&format!("每7分钟{sep}提醒我喝水，休息"), 0)?.unwrap();
            assert_eq!(spec["due_at"], 420000);
            assert_eq!(spec["repeat"], 420000);
            assert_eq!(spec["text"], "喝水，休息");
            let daily = reminder(&format!("每天 09：45{sep}提醒我复查"), 0)?.unwrap();
            assert_eq!(daily["repeat"], "daily");
            assert_eq!(daily["text"], "复查");
        }
        assert!(reminder("3 分钟后，提醒我", 0)?.is_none());
        Ok(())
    }
}

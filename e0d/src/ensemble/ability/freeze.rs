//! 只向实验副本交付工作确实有权使用的修订，不输出旧任务、例题和复核内容。
use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};
use std::{collections::BTreeSet, io::Read};

pub(crate) fn freeze_abilities(
    db: &Connection,
    root: &Path,
    task: &str,
    project: &str,
    defaults: &[String],
) -> Result<Vec<Value>> {
    let mut result = vec![];
    let mut families = BTreeSet::new();
    for default in defaults {
        let key: String = db
            .query_row(
                "SELECT ability_id FROM ability_bindings WHERE task_id=? AND default_id=?",
                params![task, default],
                |r| r.get(0),
            )
            .context("来源任务缺少能力装载依据")?;
        if key.is_empty() {
            continue;
        }
        let row = access::item(db, &key)?;
        access::available(db, &row, project, CORE)?;
        let proof =
            proof::verification(db, field(&row, "verification"), field(&row, "origin_task"))?;
        ensure!(
            row["status"] == "已验证"
                && proof["data"]["verdict"] == "supported"
                && proof["data"]["candidate"]["id"] == row["artifact"]
                && proof["data"]["candidate"]["hash"] == row["hash"],
            "能力缺少当前有效的复核"
        );
        ensure!(
            families.insert(field(&row, "family").to_owned()),
            "来源版本含重复的能力系列"
        );
        let path = proof::stable(root, &row)?;
        let mut bytes = Vec::new();
        crate::environment::regular(&path)?.read_to_end(&mut bytes)?;
        ensure!(hash(&bytes) == row["hash"], "读取时能力文件已变化");
        // 只保留检索本来就可见的说明。details 还包括原先例子和验证命令。
        let mut details = usage::summary(&row);
        for key in ["id", "family", "name", "rev"] {
            details.as_object_mut().unwrap().remove(key);
        }
        let file = path
            .file_name()
            .and_then(|s| s.to_str())
            .context("入口名称无效")?;
        let source = std::str::from_utf8(&bytes).context("冻结的脚本不是 UTF-8 文本")?;
        ensure!(redact(source) == source, "能力含有需要保护的资料");
        let item = json!({"id":row["id"],"family":row["family"],"rev":row["rev"],"name":row["name"],
            "hash":row["hash"],"filename":file,"details":details,"origin":row["details"]["origin"].as_str().unwrap_or("unknown"),
            "verification_digest":hash(proof.to_string()),"content_base64":STANDARD.encode(bytes)});
        result.push(item)
    }
    result.sort_by_key(|v| field(v, "id").to_owned());
    Ok(result)
}

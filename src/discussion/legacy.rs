// 旧版讨论保存在 chat 目录的 JSON 文件和 usage.jsonl。逐个文件导入并逐项核对，原文件始终保留。
use super::*;

pub const LEDGER: &str = "usage.jsonl";
// 旧账本缺失时从对话补建，与旧版的做法一致。
const REBUILT: &str = "chat/*.json";

// p.json 是当前对话，p.时间.json 是归档。
pub fn owner(file: &str) -> Option<(&str, Option<i64>)> {
    let stem = file.strip_suffix(".json")?;
    let (p, archived) = match stem.split_once('.') {
        Some((p, time)) if time.bytes().all(|b| b.is_ascii_digit()) => {
            (p, Some(time.parse().ok()?))
        }
        Some(_) => return None,
        None => (stem, None),
    };
    let valid = (1..=64).contains(&p.len())
        && p.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'));
    valid.then_some((p, archived))
}
fn sources(root: &Path) -> Result<Vec<String>> {
    let mut list = match fs::read_dir(root.join("chat")) {
        Ok(dir) => dir
            .map(|e| Ok(e?.file_name().to_string_lossy().into_owned()))
            .collect::<std::io::Result<Vec<_>>>()?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => vec![],
        Err(e) => return Err(e.into()),
    };
    list.retain(|file| owner(file).is_some());
    list.sort();
    Ok(list)
}
fn load(root: &Path, file: &str) -> Result<(V, String)> {
    let raw = read_file(&root.join("chat").join(file))?;
    let chat: V = serde_json::from_slice(&raw).map_err(|e| format!("文件不是完整的 JSON：{e}"))?;
    if !chat.is_object() {
        return Err("文件格式不符".into());
    }
    Ok((chat, hash(raw)))
}
fn list(chat: &V) -> Result<&[V]> {
    match &chat["messages"] {
        V::Null => Ok(&[]),
        V::Array(list) => Ok(list),
        _ => Err("消息列表格式不符".into()),
    }
}
// 讨论条数。还没有导入的旧文件按原文件计。
pub fn total(db: &Db, root: &Path) -> Result<i64> {
    let saved = db.table_exists(None, "discussion_message")?;
    let mut total = if saved {
        db.query_row("select count(*) from discussion_message", [], |r| r.get(0))?
    } else {
        0
    };
    for file in sources(root)? {
        let done = saved
            && db
                .prepare("select 1 from discussion_import where source=?")?
                .exists([&file])?;
        if !done && let Ok((chat, _)) = load(root, &file) {
            total += list(&chat).map_or(0, |list| list.len() as i64);
        }
    }
    Ok(total)
}
pub fn messages(root: &Path, file: &str) -> Result<Vec<V>> {
    let (chat, _) = load(root, file)?;
    Ok(list(&chat)?
        .iter()
        .filter(|m| m["id"].is_string() && m["text"].is_string())
        .cloned()
        .collect())
}

#[derive(PartialEq, Debug)]
pub struct Entry {
    pub project: String,
    pub time: i64,
    pub input: i64,
    pub output: i64,
    pub cost: f64,
}
// 导入时数值异常即失败，改从原文件读取时按零计，不影响其余记录。
fn entry(project: &str, time: &V, u: &V, strict: bool) -> Result<Entry> {
    let whole = |v: &V| match v {
        V::Null => Ok(0),
        v => v.as_i64().or((!strict).then_some(0)).ok_or("用量不是整数"),
    };
    Ok(Entry {
        project: project.to_owned(),
        time: whole(time)?,
        input: whole(&u["input"])?,
        output: whole(&u["output"])?,
        cost: match &u["cost"] {
            V::Null => 0.,
            v => v
                .as_f64()
                .or((!strict).then_some(0.))
                .ok_or("费用不是数字")?,
        },
    })
}
// 返回来源、内容摘要和逐条用量。无法解析的行旧版也不计入。
pub fn ledger(root: &Path, strict: bool) -> Result<(&'static str, Vec<Entry>, String)> {
    match read_file(&root.join("chat").join(LEDGER)) {
        Ok(raw) => {
            let entries = String::from_utf8_lossy(&raw)
                .split('\n')
                .filter_map(|line| serde_json::from_str::<V>(line).ok())
                .map(|e| {
                    let p = e["project"].as_str().unwrap_or_default();
                    entry(p, &e["time"], &e, strict)
                })
                .collect::<Result<_>>()?;
            Ok((LEDGER, entries, hash(raw)))
        }
        Err(e)
            if e.downcast_ref::<std::io::Error>()
                .is_some_and(|e| e.kind() == std::io::ErrorKind::NotFound) =>
        {
            let mut entries = Vec::new();
            for file in sources(root)? {
                let Ok((chat, _)) = load(root, &file) else {
                    continue;
                };
                let (p, _) = owner(&file).ok_or("文件名无效")?;
                for m in list(&chat)?.iter().filter(|m| m["usage"].is_object()) {
                    entries.push(entry(p, &m["time"], &m["usage"], strict)?);
                }
            }
            Ok((REBUILT, entries, hash("")))
        }
        Err(e) => Err(e),
    }
}

// 当前对话未能导入时，后续消息写入同一来源的讨论，下次启动再把旧消息补在前面。
fn open(db: &Db, file: &str, chat: &V) -> Result<String> {
    if let Some(id) = db
        .query_row("select id from discussion where origin=?", [file], |r| {
            r.get(0)
        })
        .optional()?
    {
        return Ok(id);
    }
    let (p, archived) = owner(file).ok_or("文件名无效")?;
    let provider = chat["provider"].as_str().unwrap_or(DEFAULT.0);
    let model = chat["model"].as_str().unwrap_or(DEFAULT.1);
    let place = match chat["folder"].as_str().filter(|f| !f.is_empty()) {
        Some(folder) => Some(hash(folder)),
        None => chat["place"].as_str().map(str::to_owned),
    };
    if archived.is_none()
        && let Some(now) = current(db, p)?
    {
        db.execute(
            "update discussion set origin=?1 where id=?2 and origin is null",
            params![file, now.id],
        )?;
        return Ok(now.id);
    }
    let key = id();
    let created = chat["messages"][0]["time"].as_i64().or(archived);
    db.execute(
        "insert into discussion values(?1,?2,?3,?4,?5,?6,?7,?8)",
        params![
            key,
            p,
            provider,
            model,
            place,
            created.unwrap_or_else(now),
            archived,
            file
        ],
    )?;
    Ok(key)
}
fn chat(db: &Db, root: &Path, file: &str) -> Result<()> {
    let (data, digest) = load(root, file)?;
    let list = list(&data)?;
    let (p, _) = owner(file).ok_or("文件名无效")?;
    let key = open(db, file, &data)?;
    let known = db
        .prepare("select 1 from project where project_id=?")?
        .exists([p])?;
    let mut kept = 0;
    for (i, m) in list.iter().enumerate() {
        let (Some(id), Some(text)) = (m["id"].as_str(), m["text"].as_str()) else {
            return Err(format!("第 {} 条消息缺少标识或正文", i + 1).into());
        };
        let mut detail = m.clone();
        detail.as_object_mut().ok_or("消息格式不符")?.remove("text");
        db.execute(
            "insert into discussion_message values(?1,?2,?3,?4,?5,null,0)",
            params![
                key,
                i as i64 + 1 - list.len() as i64,
                id,
                text,
                detail.to_string()
            ],
        )?;
        for a in m["attachments"].as_array().into_iter().flatten() {
            let name = a["file"].as_str().ok_or("附件缺少文件名")?;
            if !file_name(name) {
                return Err("附件文件名无效".into());
            }
            // 旧版已丢失的附件仍保留记录，界面照旧标注丢失。
            let raw = match read_file(&dir(root, p).join(name)) {
                Ok(raw) => raw,
                Err(e)
                    if e.downcast_ref::<std::io::Error>()
                        .is_some_and(|e| e.kind() == std::io::ErrorKind::NotFound) =>
                {
                    continue;
                }
                Err(e) => return Err(format!("附件 {name} 无法读取：{e}").into()),
            };
            // 旧版归档中断时，归档和当前对话可能引用同一个附件。
            db.execute(
                "insert or ignore into blob values(?1,?2,?3,?4,?5,'attachment',1)",
                params![name, known.then_some(p), id, hash(&raw), raw.len()],
            )?;
            kept += 1;
        }
    }
    let fresh = !db
        .prepare("select 1 from discussion_message where discussion=? and seq>0")?
        .exists([&key])?;
    for provider in ["claude", "codex"] {
        if let Some(thread) = data["sessions"][provider].as_str().filter(|_| fresh) {
            db.execute(
                "insert or ignore into discussion_thread values(?1,?2,?3,null)",
                params![key, provider, thread],
            )?;
        }
    }
    // 提交前从库中重新读出，逐条与原文件比较。
    let saved = db
        .prepare(
            "select text,detail from discussion_message where discussion=? and seq<=0 order by seq",
        )?
        .query_map([&key], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<Vec<(String, String)>>>()?;
    let same = saved.len() == list.len()
        && saved.iter().zip(list).all(|((text, detail), m)| {
            serde_json::from_str::<V>(detail).is_ok_and(|mut d| {
                d["text"] = json!(text);
                d == *m
            })
        });
    if !same {
        return Err("写入后与原文件不一致".into());
    }
    db.execute(
        "insert into discussion_import values(?1,?2,?3,?4,?5)",
        params![file, digest, list.len(), kept, now()],
    )?;
    Ok(())
}
fn usage(db: &Db, root: &Path) -> Result<()> {
    let (source, entries, digest) = ledger(root, true)?;
    if entries.is_empty() && source != LEDGER {
        return Ok(());
    }
    db.execute(
        "insert into discussion_import values(?1,?2,?3,0,?4)",
        params![source, digest, entries.len(), now()],
    )?;
    for e in &entries {
        db.execute(
            "insert into discussion_usage(source,project,observed,input,output,cost) values(?1,?2,?3,?4,?5,?6)",
            params![source, e.project, e.time, e.input, e.output, e.cost],
        )?;
    }
    let saved = db
        .prepare("select project,observed,input,output,cost from discussion_usage order by seq")?
        .query_map([], |r| {
            Ok(Entry {
                project: r.get(0)?,
                time: r.get(1)?,
                input: r.get(2)?,
                output: r.get(3)?,
                cost: r.get(4)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    if saved != entries {
        return Err("用量写入后与原账本不一致".into());
    }
    Ok(())
}

// 未导入的当前对话。只给出供应商和模型，消息仍从原文件读取。
pub fn pending(root: &Path, failed: &Failed, p: &str) -> Option<Chat> {
    let file = format!("{p}.json");
    if !failed.contains_key(&file) {
        return None;
    }
    let data = load(root, &file).map(|v| v.0).unwrap_or_default();
    let known = data["provider"]
        .as_str()
        .filter(|v| ["claude", "codex"].contains(v));
    let model = data["model"].as_str().filter(|_| known.is_some());
    Some(Chat {
        id: String::new(),
        provider: known.unwrap_or(DEFAULT.0).to_owned(),
        model: model.unwrap_or(DEFAULT.1).to_owned(),
        place: None,
        origin: Some(file),
    })
}

// 磁盘或数据库出错时不阻止启动，全部旧文件留待下次导入。
pub fn import(db: &mut Db, root: &Path) -> Failed {
    let mut failed = Failed::new();
    if let Err(e) = each(db, root, &mut failed) {
        let why = e.to_string();
        eprintln!("旧讨论导入中断，继续使用原文件：{why}");
        let rest = sources(root).unwrap_or_default().into_iter();
        for file in rest.chain([LEDGER.to_owned()]) {
            let done = db
                .prepare("select 1 from discussion_import where source=?")
                .and_then(|mut st| st.exists([&file]));
            if !done.unwrap_or(false) {
                failed.entry(file).or_insert_with(|| why.clone());
            }
        }
    }
    failed
}
// 每个文件单独提交，一个失败不影响其他。已导入的不再重复。
fn each(db: &mut Db, root: &Path, failed: &mut Failed) -> Result<()> {
    for file in sources(root)? {
        let done = db
            .prepare("select 1 from discussion_import where source=?")?
            .exists([&file])?;
        if done {
            continue;
        }
        let tx = db.transaction()?;
        let result = chat(&tx, root, &file);
        match result {
            Ok(()) => tx.commit()?,
            Err(e) => {
                drop(tx);
                eprintln!("旧讨论未导入，继续使用原文件：{file} · {e}");
                failed.insert(file, e.to_string());
            }
        }
    }
    let done = db
        .prepare("select 1 from discussion_import where source in (?,?)")?
        .exists([LEDGER, REBUILT])?;
    if !done {
        let tx = db.transaction()?;
        let result = usage(&tx, root);
        match result {
            Ok(()) => tx.commit()?,
            Err(e) => {
                drop(tx);
                eprintln!("旧用量未导入，继续使用原文件：{e}");
                failed.insert(LEDGER.into(), e.to_string());
            }
        }
    }
    Ok(())
}

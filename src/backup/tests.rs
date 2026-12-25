use super::*;

// 数据目录和旁边的备份目录一起回收。
pub struct Temp(pub PathBuf);
impl Temp {
    pub fn new() -> Result<Self> {
        let dir = Self(test_dir().join(format!("e0-test-{}", id())));
        fs::DirBuilder::new().mode(0o700).create(&dir.0)?;
        Ok(dir)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        FREE.set(None);
        for dir in [&self.0, &store(&self.0)] {
            let _ = fs::remove_dir_all(dir);
        }
    }
}
fn call(app: &mut App, p: &str, cmd: &str, body: V) -> Result<V> {
    app.call(&json!({"project":p,"cmd":cmd,"body":body,"request":id(),"owner":app.owner}))
}
fn finished(mut read: impl FnMut() -> Result<V>) -> Result<V> {
    for _ in 0..3000 {
        let mut view = read()?;
        if view["running"].is_null() {
            return match view["last"]["error"].as_str() {
                Some(why) => Err(why.into()),
                None => Ok(view["last"]["data"].take()),
            };
        }
        thread::sleep(Duration::from_millis(10));
    }
    Err("操作没有结束".into())
}
fn run(app: &mut App, cmd: &str, body: V) -> Result<V> {
    call(app, "global", cmd, body)?;
    finished(|| call(app, "global", "backupProgress", json!({})))
}
// 与服务相同：先核对可以切换，再关闭数据库并交换目录。
fn change(mut app: App, name: &V) -> Result<App> {
    let root = app.root.clone();
    call(&mut app, "global", "switchRestore", json!({"name":name}))?;
    let name = app.leaving.take().ok_or("没有登记切换")?;
    app.leave(&name)?;
    App::open(root)
}
fn latest(app: &mut App) -> Result<V> {
    let view = call(app, "global", "backupStatus", json!({}))?;
    Ok(view["backups"][0]["name"].clone())
}
fn all(root: &Path) -> Result<V> {
    tables(&Source::pin(root)?.databases)
}

// 逐表比较恢复前后的全部内容，返回不一致的表。恢复本身只改动这几处，另行核对：
// 收回的技能授权和记忆开关行数不变，供应商会话清空，检索索引可以重建。
// 旧格式升级只补写 schema_history，其余已有的表必须完全相同。
pub fn differs(before: &V, after: &V, version: i64) -> Vec<String> {
    let mut out = vec![];
    for (file, list) in before.as_object().unwrap() {
        for (table, content) in list.as_object().unwrap() {
            let next = &after[file][table];
            let same = match table.as_str() {
                "grant" | "memory_gate" => next[0] == content[0],
                "discussion_thread" => next[0] == 0,
                "memory_index" | "memory_term" => next.is_array(),
                "schema_history" if version < storage::VERSION => next.is_array(),
                _ => next == content,
            };
            if !same {
                out.push(format!("{file} {table}"));
            }
        }
    }
    out
}

// 服务在运行时用只读连接取一致的副本。没有运行时持有目录锁直接复制，原目录不产生任何新文件。
fn replica(live: &Path, to: &Path) -> Result<()> {
    if let Ok(_lock) = lock(live) {
        let list: Vec<_> = DATABASES
            .iter()
            .flat_map(|name| [name.to_string(), format!("{name}-wal")])
            .collect();
        let digests = || -> Vec<_> { list.iter().map(|name| sum(&live.join(name)).ok()).collect() };
        let before = digests();
        for name in &list {
            copy_file(&live.join(name), &to.join(name))?;
        }
        assert!(before == digests(), "复制期间原数据库有变化");
    } else {
        for (name, db) in DATABASES.iter().zip(&Source::pin(live)?.databases) {
            copy_database(db, &to.join(name), "wal")?;
        }
    }
    for file in files(live)? {
        copy_file(&live.join(&file), &to.join(&file))?;
    }
    Ok(())
}
// 各项目首张卡全部修订的原文摘要，E0-001 在其中。
fn first(root: &Path) -> Result<Vec<String>> {
    let db = read_only(&root.join(DATABASES[0]))?;
    let mut st = db.prepare(
        "select json_array(r.title,r.scope,r.acceptance) from task t join revision r using(project_id,task_id)
        where t.display_no=1 order by t.task_id,r.revision",
    )?;
    let found = st.query_map([], |r| Ok(hash(r.get::<_, String>(0)?)))?;
    Ok(found.collect::<rusqlite::Result<_>>()?)
}
fn attached(root: &Path) -> Result<Vec<(String, (u64, String))>> {
    files(root)?
        .into_iter()
        .map(|file| Ok((file.clone(), sum(&root.join(file))?)))
        .collect()
}

// 取只读副本，在副本上备份、恢复、切换并逐项核对。日常数据验收与常规回归共用，失败时只给出表名，不输出内容。
pub fn restores_identically(live: &Path) -> Result<String> {
    let copy = Temp::new()?;
    replica(live, &copy.0)?;
    let source = Source::pin(&copy.0)?;
    let before = tables(&source.databases)?;
    let totals = counts(&source.databases[0], &source.databases[2], &copy.0)?;
    let (titles, attachments) = (first(&copy.0)?, attached(&copy.0)?);
    assert!(!titles.is_empty(), "数据中没有首张卡");
    let saved = keep(&source, "manual")?;
    drop(source);
    assert!(saved["tables"] == before, "备份与副本不一致");
    assert_eq!(saved["counts"], totals);
    let from = store(&copy.0).join(field(&saved, "name", 64)?);
    let ready = prepare(&copy.0, &from)?;
    assert_eq!(ready["isolated"], false, "遗忘记录没有接续");
    assert_eq!(ready["unverified"], false, "没有核对业务库登记的进度");
    switch(&copy.0, field(&ready, "name", 64)?)?;

    let restored = Source::pin(&copy.0)?;
    // 旧格式会在新目录中升级，除 differs 列明的几处外，每张表仍比较全部内容。
    let version = saved["schema"]["business"].as_i64().ok_or("缺少格式")?;
    let changed = differs(&before, &tables(&restored.databases)?, version);
    assert!(changed.is_empty(), "格式 {version} 内容不一致：{changed:?}");
    let after = counts(&restored.databases[0], &restored.databases[2], &copy.0)?;
    assert_eq!(after, totals);
    assert!(first(&copy.0)? == titles, "首张卡的原文不一致");
    assert!(attached(&copy.0)? == attachments, "讨论文件不一致");
    let checked: usize = DATABASES
        .iter()
        .map(|name| before[*name].as_object().map_or(0, |list| list.len()))
        .sum();
    let now = storage::VERSION;
    Ok(format!(
        "原格式 {version}，恢复后格式 {now} · 核对 {checked} 张表 · {totals}"
    ))
}

const TITLE: &str = "E0-001 原文 · \"引号\" 𝄞\n第二行";
// 日常数据的各个部分：两个项目、依赖、草稿、讨论和附件、记忆、交付凭证，另有不应进入备份的登录文件。
fn daily(root: &Path) -> Result<(App, [String; 2])> {
    let mut app = App::open(root.to_owned())?;
    let mut projects = vec![];
    for name in ["甲", "乙"] {
        let made = call(&mut app, "global", "project", json!({"name":name}))?;
        projects.push(field(&made, "id", 64)?.to_owned());
    }
    let projects: [String; 2] = projects.try_into().map_err(|_| "项目数量不符")?;
    for p in &projects {
        let body = json!({"title":TITLE,"scope":"范围原文","acceptance":"验收原文"});
        let first = call(&mut app, p, "create", body)?;
        let body = json!({"title":"后继","deps":[first["id"]]});
        call(&mut app, p, "create", body)?;
        call(&mut app, p, "remember", json!({"text":"保留的偏好"}))?;
        call(&mut app, p, "note", json!({"text":"保留的原话"}))?;
        let body = json!({"mode":"task","text":"没写完的草稿","rev":0});
        call(&mut app, p, "saveDraft", body)?;
    }
    drop(app);
    let p = &projects[0];
    let chat = root.join("chat");
    fs::create_dir_all(chat.join(p))?;
    fs::write(chat.join(p).join("a1.png"), [137, 80, 78, 71])?;
    fs::write(
        chat.join(format!("{p}.json")),
        json!({"provider":"claude","model":"claude-opus-5-5","sessions":{"claude":"供应商会话"},"messages":[
            {"id":"u1","role":"user","text":"看图","time":1,
             "attachments":[{"id":"a1","name":"图.png","type":"image/png","file":"a1.png","size":4}]},
            {"id":"r1","role":"assistant","text":"讨论回复原文","time":2}]})
        .to_string(),
    )?;
    let attempt = root.join(id());
    fs::create_dir(&attempt)?;
    fs::write(attempt.join("proof"), "交付凭证")?;
    fs::write(root.join(format!("part-{}", id())), "已发送的正文")?;
    fs::create_dir(root.join("codex-account"))?;
    fs::create_dir(root.join("chat-home"))?;
    for file in ["codex-account/auth.json", "chat-home/auth.json"] {
        fs::write(root.join(file), "登录凭据哨兵")?;
    }
    Ok((App::open(root.to_owned())?, projects))
}
// 窗口能读到的内容。
fn view(app: &mut App, projects: &[String]) -> Result<V> {
    let mut out = vec![];
    for p in projects {
        let board = call(app, p, "read", json!({}))?;
        out.push(json!({
            "tasks": board["tasks"],
            "repository": board["repository"],
            "memories": call(app, p, "memorySearch", json!({"kind":"manual"}))?
                .as_array().unwrap().iter().map(|m| m["text"].clone()).collect::<Vec<_>>(),
            "notes": call(app, p, "memorySearch", json!({"kind":"note"}))?
                .as_array().unwrap().iter().map(|m| m["text"].clone()).collect::<Vec<_>>(),
            "draft": call(app, p, "draft", json!({"mode":"task"}))?["text"],
            "messages": call(app, p, "discussion", json!({}))?["messages"],
        }));
    }
    Ok(V::Array(out))
}
fn entries(dir: &Path) -> Result<Vec<PathBuf>> {
    let (mut found, mut dirs) = (vec![], vec![dir.to_owned()]);
    while let Some(dir) = dirs.pop() {
        for name in names(&dir)? {
            let path = dir.join(name);
            if path.is_dir() {
                dirs.push(path.clone());
            }
            found.push(path);
        }
    }
    Ok(found)
}
fn contains(file: &Path, text: &str) -> Result<bool> {
    let raw = fs::read(file)?;
    Ok(raw.windows(text.len()).any(|w| w == text.as_bytes()))
}

// 验收 1 和 5：备份、导出、恢复后逐项一致，原目录保留，文件仅本人可读且不含登录凭据。
#[test]
fn backup_restores_every_item_and_keeps_the_original() -> Result<()> {
    let root = Temp::new()?;
    let (mut app, projects) = daily(&root.0)?;
    let before = view(&mut app, &projects)?;
    let saved = run(&mut app, "createBackup", json!({}))?;
    assert_eq!(
        saved["counts"],
        json!({"projects":2,"tasks":4,"dependencies":2,"drafts":2,"messages":2})
    );
    assert_eq!(saved["lost"], 0);
    let target = Temp::new()?;
    let exported = run(&mut app, "exportBackup", json!({"path":target.0}))?;
    let exported = PathBuf::from(field(&exported, "path", 1024)?);
    assert_eq!(exported.parent(), Some(target.0.as_path()));
    let refused = run(&mut app, "exportBackup", json!({"path":store(&root.0)})).unwrap_err();
    assert!(refused.to_string().contains("以外的位置"), "{refused}");

    for dir in [store(&root.0), exported.clone()] {
        assert_eq!(dir.metadata()?.permissions().mode() & 0o777, 0o700);
        let found = entries(&dir)?;
        for path in &found {
            let mode = path.symlink_metadata()?.permissions().mode() & 0o777;
            assert_eq!(mode, if path.is_dir() { 0o700 } else { 0o600 }, "{path:?}");
            assert!(
                path.is_dir() || !contains(path, "登录凭据哨兵")?,
                "{path:?}"
            );
        }
        assert!(found.iter().any(|p| p.ends_with("proof")));
        assert!(found.iter().any(|p| p.ends_with("a1.png")));
        let text = |p: &PathBuf| p.to_string_lossy().contains("/part-");
        assert!(found.iter().any(text));
    }

    // 备份之后的改动只留在原数据中。
    let body = json!({"title":"备份之后"});
    call(&mut app, &projects[0], "create", body)?;
    let changed = view(&mut app, &projects)?;
    drop(app);
    let original = all(&root.0)?;
    let mut app = App::open(root.0.clone())?;
    for source in [json!({"name":saved["name"]}), json!({"path":exported})] {
        let ready = run(&mut app, "prepareRestore", source)?;
        assert_eq!(ready["isolated"], false, "{ready}");
        assert_eq!(ready["unverified"], false, "{ready}");
        assert_eq!(ready["source"]["counts"], saved["counts"]);
        let body = load(&store(&root.0).join(field(&saved, "name", 64)?))?;
        let next = all(&store(&root.0).join(field(&ready, "name", 64)?))?;
        assert_eq!(differs(&body["tables"], &next, storage::VERSION), [""; 0]);
        // 选择之前，当前数据没有变化。
        assert_eq!(view(&mut app, &projects)?, changed);
    }
    let status = call(&mut app, "global", "backupStatus", json!({}))?;
    // 第二次恢复替换了没有切换的那一份。
    assert_eq!(data_dirs(&root.0)?.len(), 1);
    assert_eq!(status["kept"], json!([]));
    fs::write(root.0.join("codex-identity"), "账号摘要")?;
    let mut app = change(app, &status["prepared"]["name"])?;
    assert_eq!(view(&mut app, &projects)?, before);
    assert_eq!(before[0]["tasks"][0]["title"], TITLE);
    assert_eq!(
        fs::read_to_string(root.0.join("codex-identity"))?,
        "账号摘要"
    );
    assert!(!root.0.join("codex-account/auth.json").exists());

    let status = call(&mut app, "global", "backupStatus", json!({}))?;
    assert_eq!(status["prepared"], V::Null);
    assert_eq!(
        status["restored"]["source"]["name"],
        exported.file_name().unwrap().to_str().unwrap()
    );
    // 切换前自动保存的那份排在最前，内容含备份之后的改动。
    assert_eq!(status["backups"][0]["reason"], "switch");
    assert_eq!(status["backups"][0]["counts"]["tasks"], 5);
    let kept = PathBuf::from(status["kept"][0].as_str().unwrap());
    assert!(kept.join("codex-account/auth.json").exists());
    let body = load(&store(&root.0).join(status["backups"][0]["name"].as_str().unwrap()))?;
    assert_eq!(all(&kept)?, body["tables"]);
    // 重新打开只追加本次启动记录，任务、依赖、讨论和草稿与切换前完全相同。
    for (file, table) in [
        ("business.db", "task"),
        ("business.db", "revision"),
        ("business.db", "dependency"),
        ("business.db", "discussion_message"),
        ("drafts.db", "draft"),
    ] {
        assert_eq!(
            body["tables"][file][table], original[file][table],
            "{table}"
        );
    }

    // 服务正在使用数据时，日常数据验收改从只读连接取副本。
    restores_identically(&root.0)?;

    // 从切换前的备份可以回到原来的内容。
    let ready = run(
        &mut app,
        "prepareRestore",
        json!({"name":status["backups"][0]["name"]}),
    )?;
    let mut app = change(app, &ready["name"])?;
    assert_eq!(view(&mut app, &projects)?, changed);
    Ok(())
}

// 对一份备份或数据库动的手脚。
type Damage<'a> = &'a dyn Fn(&Path) -> Result<()>;
// 验收 3：任何一项不满足都拒绝，当前数据和已有备份保持不变。
#[test]
fn unusable_backups_and_full_disks_change_nothing() -> Result<()> {
    let root = Temp::new()?;
    let (app, _) = daily(&root.0)?;
    drop(app);
    let source = Source::pin(&root.0)?;
    let saved = keep(&source, "manual")?;
    drop(source);
    let good = store(&root.0).join(field(&saved, "name", 64)?);
    let before = all(&root.0)?;
    let listing = || -> Result<Vec<String>> {
        let mut list = names(&store(&root.0))?;
        list.sort();
        Ok(list)
    };
    let kept = listing()?;
    let unchanged = || -> Result<()> {
        assert_eq!(all(&root.0)?, before);
        assert_eq!(listing()?, kept);
        Ok(())
    };

    FREE.set(Some(4096));
    assert_eq!(prepare(&root.0, &good).unwrap_err().to_string(), SPACE);
    let full = keep(&Source::pin(&root.0)?, "manual").unwrap_err();
    assert_eq!(full.to_string(), SPACE);
    FREE.set(None);
    unchanged()?;

    let copy = Temp::new()?;
    let spoil = |edit: Damage| -> Result<String> {
        let dir = copy.0.join(id());
        for path in entries(&good)? {
            let to = dir.join(path.strip_prefix(&good)?);
            if path.is_file() {
                fs::create_dir_all(to.parent().unwrap())?;
                fs::copy(path, to)?;
            }
        }
        edit(&dir)?;
        Ok(prepare(&root.0, &dir).unwrap_err().to_string())
    };
    // 重新计算摘要，模拟由其他版本写出、本身完整的清单。
    let rewrite = |dir: &Path, edit: &dyn Fn(&mut V)| -> Result<()> {
        let mut manifest = read_json(&dir.join(MANIFEST))?;
        edit(&mut manifest);
        manifest["digest"] = json!(hash(manifest["body"].to_string()));
        write_json(&dir.join(MANIFEST), &manifest)
    };
    let database = |dir: &Path| dir.join("business.db");
    let cases: [(&str, Damage); 9] = [
        ("与清单不符", &|dir| {
            let mut raw = fs::read(database(dir))?;
            let middle = raw.len() / 2;
            raw[middle] ^= 1;
            Ok(fs::write(database(dir), raw)?)
        }),
        ("与清单不符", &|dir| {
            let raw = fs::read(database(dir))?;
            Ok(fs::write(database(dir), &raw[..raw.len() / 2])?)
        }),
        ("缺少", &|dir| Ok(fs::remove_file(dir.join("drafts.db"))?)),
        ("不是普通文件", &|dir| {
            fs::remove_file(dir.join("privacy.db"))?;
            let live = root.0.join("privacy.db");
            Ok(std::os::unix::fs::symlink(live, dir.join("privacy.db"))?)
        }),
        ("清单与摘要不符", &|dir| {
            let raw = fs::read_to_string(dir.join(MANIFEST))?;
            Ok(fs::write(
                dir.join(MANIFEST),
                raw.replace("\"tasks\":4", "\"tasks\":3"),
            )?)
        }),
        ("内容或数量与清单不符", &|dir| {
            rewrite(dir, &|m| m["body"]["counts"]["tasks"] = json!(3))
        }),
        ("路径无效", &|dir| {
            rewrite(dir, &|m| m["body"]["files"][3]["path"] = json!("../越界"))
        }),
        (NEWER, &|dir| {
            rewrite(dir, &|m| {
                m["body"]["schema"]["business"] = json!(storage::VERSION + 1);
            })
        }),
        (NEWER, &|dir| rewrite(dir, &|m| m["format"] = json!(2))),
    ];
    for (reason, edit) in cases {
        let error = spoil(edit)?;
        assert!(error.contains(reason), "应为 {reason}，实为 {error}");
        unchanged()?;
    }
    let error = prepare(&root.0, &copy.0).unwrap_err().to_string();
    assert!(error.contains("不是 e0 备份"), "{error}");

    // 恢复好之后，切换前磁盘写不进去或目录被动过，仍然留在原数据。
    let ready = prepare(&root.0, &good)?;
    let name = field(&ready, "name", 64)?;
    let next = store(&root.0).join(name);
    fs::set_permissions(&next, fs::Permissions::from_mode(0o500))?;
    let refused = switch(&root.0, name);
    fs::set_permissions(&next, fs::Permissions::from_mode(0o700))?;
    assert!(refused.is_err());
    assert_eq!(all(&root.0)?, before);
    assert!(switch(&root.0, "data-不存在").is_err());
    assert!(switch(&root.0, "../越界").is_err());
    FREE.set(Some(4096));
    let app = App::open(root.0.clone())?;
    let error = app.leave(name).unwrap_err().to_string();
    assert_eq!(error, SPACE);
    FREE.set(None);
    settle(&root.0, Err(error.into()));
    assert!(origin(&root.0).is_none());
    assert_eq!(status(&root.0)?["failed"]["error"], SPACE);
    Ok(())
}

// 验收 4：备份之后的遗忘、关闭和撤权在恢复后仍然有效，准备好才发生的也一样。
#[test]
fn forgotten_items_never_return_from_an_older_backup() -> Result<()> {
    let root = Temp::new()?;
    let (mut app, projects) = daily(&root.0)?;
    let [p, q] = &projects;
    let found =
        |app: &mut App, p: &str, kind: &str| call(app, p, "memorySearch", json!({"kind":kind}));
    let bots = call(&mut app, p, "bot", json!({"enabled":true}));
    assert!(bots.is_ok(), "{bots:?}");
    let context = call(&mut app, p, "read", json!({}))?["bots"][0]["context"].clone();
    let skill = json!({"bot":"general","context":context,"enabled":true});
    call(&mut app, p, "skill", skill)?;
    let live = "select count(*) from [grant] where revoked_at is null";
    let count = |app: &App| app.db.query_row(live, [], |r| r.get::<_, i64>(0));
    assert_eq!(count(&app)?, 1);
    run(&mut app, "createBackup", json!({}))?;
    let backup = latest(&mut app)?;

    let old = found(&mut app, p, "manual")?[0]["id"].clone();
    call(&mut app, p, "forget", json!({"kind":"manual","id":old}))?;
    let body = json!({"setting":"recall","enabled":false,"rev":1});
    call(&mut app, q, "memoryPolicy", body)?;
    let ready = run(&mut app, "prepareRestore", json!({"name":backup}))?;
    // 恢复目录已经准备好，切换之前又遗忘一条。
    let raw = found(&mut app, p, "note")?[0]["id"].clone();
    call(&mut app, p, "forget", json!({"kind":"note","id":raw}))?;
    let mut app = change(app, &ready["name"])?;
    for _ in 0..2 {
        assert_eq!(found(&mut app, p, "manual")?, json!([]));
        assert_eq!(found(&mut app, p, "note")?, json!([]));
        assert_eq!(found(&mut app, q, "manual")?, json!([]));
        let board = call(&mut app, q, "read", json!({}))?;
        assert_eq!(board["memoryPolicy"]["recall"], 0);
        assert_eq!(count(&app)?, 0);
        drop(app);
        app = App::open(root.0.clone())?;
    }
    // 没有遗忘的内容仍在，也能继续记录。
    let body = json!({"setting":"recall","enabled":true,"rev":2});
    call(&mut app, q, "memoryPolicy", body)?;
    assert_eq!(found(&mut app, q, "manual")?[0]["text"], "保留的偏好");
    call(&mut app, p, "remember", json!({"text":"恢复后新记的"}))?;
    // 供应商会话可能走到了备份之后，不续接。
    let threads = "select count(*) from discussion_thread";
    let threads: i64 = app.db.query_row(threads, [], |r| r.get(0))?;
    assert_eq!(threads, 0);
    Ok(())
}

// 没有对应的遗忘记录时，记忆一直隔离，其余数据照常可用。再次备份和恢复也不会解除。
#[test]
fn missing_privacy_records_keep_memory_isolated() -> Result<()> {
    let root = Temp::new()?;
    let (mut app, projects) = daily(&root.0)?;
    run(&mut app, "createBackup", json!({}))?;
    let key = call(
        &mut app,
        &projects[0],
        "memorySearch",
        json!({"kind":"manual"}),
    )?;
    let key = json!({"kind":"manual","id":key[0]["id"]});
    call(&mut app, &projects[0], "forget", key)?;
    let backup = store(&root.0).join(field(&json!({"v":latest(&mut app)?}), "v", 64)?);
    drop(app);

    // 损坏、缺失、回退到旧记录，以及另一台电脑上的新实例。遗忘之后没有再备份。
    let older = fs::read(backup.join("privacy.db"))?;
    let other = Temp::new()?;
    drop(App::open(other.0.clone())?);
    let cases: [(&str, Damage); 5] = [
        ("缺失或无法读取", &|file| {
            Ok(fs::write(file, "损坏")?)
        }),
        ("缺失或无法读取", &|file| Ok(fs::remove_file(file)?)),
        ("已回退", &|file| Ok(fs::write(file, &older)?)),
        ("没有这份备份所属", &|file| {
            Ok(fs::copy(other.0.join("privacy.db"), file).map(drop)?)
        }),
        // 遗忘之后另有一份备份，同样能证明隐私库被回退过。放在最后，前面几项不能依赖它。
        ("不完整", &|file| {
            keep(&Source::pin(&root.0)?, "manual")?;
            Ok(fs::write(file, &older)?)
        }),
    ];
    let file = root.0.join("privacy.db");
    let intact = fs::read(&file)?;
    for (reason, damage) in cases {
        damage(&file)?;
        let ready = prepare(&root.0, &backup)?;
        assert_eq!(ready["isolated"], true);
        assert!(ready["why"].as_str().unwrap().contains(reason), "{ready}");
        fs::write(&file, &intact)?;
    }

    let ready = prepare(&other.0, &backup)?;
    switch(&other.0, field(&ready, "name", 64)?)?;
    let mut app = App::open(other.0.clone())?;
    for _ in 0..2 {
        for p in &projects {
            for kind in ["manual", "note"] {
                let found = call(&mut app, p, "memorySearch", json!({"kind":kind}))?;
                assert_eq!(found, json!([]));
            }
            let board = call(&mut app, p, "read", json!({}))?;
            assert_eq!(board["memoryPolicy"]["isolated"], true);
            assert_eq!(board["memories"], json!([]));
            assert_eq!(board["tasks"][0]["title"], TITLE);
            for (cmd, body) in [
                ("remember", json!({"text":"新偏好"})),
                (
                    "memoryPolicy",
                    json!({"setting":"recall","enabled":true,"rev":0}),
                ),
            ] {
                let error = call(&mut app, p, cmd, body).unwrap_err().to_string();
                assert!(error.contains("隔离"), "{cmd} {error}");
            }
            // 讨论、建卡和暂停不受影响，新的原话不收录。
            call(&mut app, p, "note", json!({"text":"隔离期间的讨论"}))?;
            call(&mut app, p, "create", json!({"title":"隔离期间的任务"}))?;
        }
        call(&mut app, "global", "project", json!({"name":"新项目"}))?;
        run(&mut app, "createBackup", json!({}))?;
        let name = latest(&mut app)?;
        let ready = run(&mut app, "prepareRestore", json!({"name":name}))?;
        assert_eq!(ready["isolated"], true);
        app = change(app, &ready["name"])?;
    }
    Ok(())
}

// 遗忘后没有再备份，隐私库被换回旧版本，服务因此打不开。从旧备份恢复时须保持隔离，遗忘的内容不复现。
#[test]
fn rolled_back_privacy_records_keep_memory_isolated() -> Result<()> {
    // 旧版本可能来自整盘备份中的原文件，也可能从 e0 的备份目录拷回，后者的日志模式不同。
    for (copied, reason) in [(false, "已回退"), (true, "日志模式不匹配")] {
        rolled_back(copied, reason)?;
    }
    Ok(())
}
fn rolled_back(copied: bool, reason: &str) -> Result<()> {
    let root = Temp::new()?;
    let (mut app, projects) = daily(&root.0)?;
    let p = &projects[0];
    let saved = run(&mut app, "createBackup", json!({}))?;
    let backup = store(&root.0).join(field(&saved, "name", 64)?);
    drop(app);
    let file = root.0.join("privacy.db");
    let older = fs::read(if copied {
        backup.join("privacy.db")
    } else {
        file.clone()
    })?;
    let mut app = App::open(root.0.clone())?;
    let key = call(&mut app, p, "memorySearch", json!({"kind":"manual"}))?[0]["id"].clone();
    call(&mut app, p, "forget", json!({"kind":"manual","id":key}))?;
    drop(app);
    let intact = fs::read(&file)?;

    // 准备时记录完整，切换前才被回退，同样不切换。
    let ready = prepare(&root.0, &backup)?;
    assert_eq!(ready["isolated"], false);
    fs::write(&file, &older)?;
    let refused = switch(&root.0, field(&ready, "name", 64)?).unwrap_err();
    assert!(refused.to_string().contains("没有切换"), "{refused}");
    // 准备时能核对、切换前业务库读不出来，也要重新恢复。
    fs::write(&file, &intact)?;
    let business = fs::read(root.0.join("business.db"))?;
    fs::write(root.0.join("business.db"), "损坏的业务库")?;
    let refused = switch(&root.0, field(&ready, "name", 64)?).unwrap_err();
    assert!(refused.to_string().contains("业务库无法读取"), "{refused}");
    fs::write(root.0.join("business.db"), business)?;
    fs::write(&file, &older)?;

    let why = App::open(root.0.clone()).err().ok_or("应当打不开")?;
    assert!(why.to_string().contains(reason), "{why}");
    assert_eq!(backups(&root.0)?.len(), 1);
    let mut vault = Vault::new(&root.0, Some(why.to_string()));
    vault.call("prepareRestore", &json!({"name":saved["name"]}))?;
    let ready = finished(|| Ok(vault.call("backupProgress", &json!({}))?.0))?;
    assert_eq!(ready["isolated"], true, "{ready}");
    assert!(ready["why"].as_str().unwrap().contains("已回退"), "{ready}");
    let body = json!({"name":ready["name"]});
    assert!(vault.call("switchRestore", &body)?.1);
    switch(&root.0, field(&ready, "name", 64)?)?;
    let mut app = App::open(root.0.clone())?;
    for _ in 0..2 {
        let found = call(&mut app, p, "memorySearch", json!({"kind":"manual"}))?;
        assert_eq!(found, json!([]));
        let board = call(&mut app, p, "read", json!({}))?;
        assert_eq!(board["memories"], json!([]));
        assert_eq!(board["memoryPolicy"]["isolated"], true);
        assert_eq!(board["tasks"][0]["title"], TITLE);
        drop(app);
        app = App::open(root.0.clone())?;
    }
    Ok(())
}

// 自身进程以子进程方式运行，按环境变量在指定步骤被强制结束。
#[test]
fn killed_process() -> Result<()> {
    let Some(root) = env::var_os("E0_HALT_ROOT").map(PathBuf::from) else {
        return Ok(());
    };
    match env::var("E0_HALT_DATA") {
        Ok(name) => switch(&root, &name),
        Err(_) => match env::var_os("E0_HALT_FROM") {
            Some(from) => prepare(&root, Path::new(&from)).map(drop),
            None => App::open(root).map(drop),
        },
    }
}
fn kill(step: &str, root: &Path, args: &[(&str, &str)]) -> Result<()> {
    use std::os::unix::process::ExitStatusExt;
    let done = std::process::Command::new(env::current_exe()?)
        .args(["--exact", "backup::tests::killed_process"])
        .env("E0_HALT", step)
        .env("E0_HALT_ROOT", root)
        .envs(args.iter().copied())
        .output()?;
    let text = String::from_utf8_lossy(&done.stderr);
    assert_eq!(done.status.signal(), Some(libc::SIGKILL), "{step} {text}");
    Ok(())
}
fn installed(root: &Path) -> Result<i64> {
    storage::version(&read_only(&root.join("business.db"))?)
}

// 验收 2：升级中途强制结束，重开后要么仍是旧版本要么已经完整升级，恢复点始终可用。
#[test]
fn upgrade_survives_being_killed_at_every_step() -> Result<()> {
    // 升级会先在内存中演练一遍，最后两步须在恢复点写好之后才算。每个旧格式都在提交前中断一次，
    // 最早和最近的格式另外核对其余各步。
    for version in 2..storage::VERSION {
        let ends = [2, storage::VERSION - 1].contains(&version);
        let others = ["snapshot", "recoverable", "recoverable upgraded"];
        let steps = others.into_iter().filter(|_| ends);
        for step in steps.chain(["recoverable upgrade"]) {
            let root = Temp::new()?;
            let (mut app, projects) = daily(&root.0)?;
            let before = view(&mut app, &projects)?;
            storage::fixture(&app.db, version)?;
            drop(app);
            let old = all(&root.0)?;
            kill(step, &root.0, &[])?;
            // 结束后先看磁盘上的版本，不能停在中间。
            let left = installed(&root.0)?;
            assert_eq!(
                left,
                if step.ends_with("upgraded") {
                    storage::VERSION
                } else {
                    version
                }
            );
            if left == version {
                assert_eq!(all(&root.0)?, old, "格式 {version} · {step}");
            }
            let mut app = App::open(root.0.clone())?;
            // 讨论从原文件重新导入，内容相同。
            assert_eq!(
                view(&mut app, &projects)?,
                before,
                "格式 {version} · {step}"
            );
            drop(app);
            // 反复中断只留一份恢复点，没有写到一半的目录。
            let list = backups(&root.0)?;
            assert_eq!(list.len(), 1, "格式 {version} · {step}");
            assert_eq!(names(&store(&root.0))?.len(), 1);
            let body = inspect(&store(&root.0).join(&list[0].name))?;
            assert_eq!(body["reason"], "upgrade");
            assert_eq!(body["schema"]["business"], version);
            assert_eq!(body["tables"], old);
            assert_eq!(body["counts"]["messages"], 2, "格式 {version}");
            // 旧版本的恢复点可以直接恢复，在新目录中升级。
            let ready = prepare(&root.0, &store(&root.0).join(&list[0].name))?;
            switch(&root.0, field(&ready, "name", 64)?)?;
            assert_eq!(installed(&root.0)?, storage::VERSION);
            assert_eq!(view(&mut App::open(root.0.clone())?, &projects)?, before);
        }
    }
    Ok(())
}
// 旧格式的备份恢复并升级后，除迁移登记外每张已有的表内容不变，含排队中的提问。改动一处就能查出。
#[test]
fn older_formats_restore_with_every_table_unchanged() -> Result<()> {
    for version in 2..storage::VERSION {
        let root = Temp::new()?;
        let (mut app, projects) = daily(&root.0)?;
        let p = &projects[0];
        let task = call(&mut app, p, "read", json!({}))?["tasks"][0]["id"].clone();
        let body = json!({"id":task,"rev":1,"question":"排队中的提问","provider":"claude","model":"fixture"});
        call(&mut app, p, "ask", body)?;
        storage::fixture(&app.db, version)?;
        drop(app);
        let old = all(&root.0)?;
        assert_eq!(old["business.db"]["analysis_run"][0], 1, "格式 {version}");
        let saved = keep(&Source::pin(&root.0)?, "manual")?;
        assert_eq!(saved["schema"]["business"], version);
        // 日常数据验收用的同一套步骤，原目录不变。
        let done = restores_identically(&root.0)?;
        assert!(done.starts_with(&format!("原格式 {version}，")), "{done}");
        assert_eq!(all(&root.0)?, old);
        let ready = prepare(&root.0, &store(&root.0).join(field(&saved, "name", 64)?))?;
        let next = store(&root.0).join(field(&ready, "name", 64)?);
        assert_eq!(installed(&next)?, storage::VERSION);
        assert_eq!(
            differs(&old, &all(&next)?, version),
            [""; 0],
            "格式 {version}"
        );
        let drafts = Db::open(next.join("drafts.db"))?;
        drafts.execute(
            "update draft set text='被改动',revision=revision+1 where project_id=?",
            [p],
        )?;
        assert_eq!(differs(&old, &all(&next)?, version), ["drafts.db draft"]);
    }
    Ok(())
}
#[test]
fn restore_survives_being_killed_at_every_step() -> Result<()> {
    let root = Temp::new()?;
    let (mut app, projects) = daily(&root.0)?;
    let before = view(&mut app, &projects)?;
    run(&mut app, "createBackup", json!({}))?;
    let name = latest(&mut app)?;
    let from = store(&root.0).join(name.as_str().unwrap());
    call(
        &mut app,
        &projects[0],
        "create",
        json!({"title":"备份之后"}),
    )?;
    let changed = view(&mut app, &projects)?;
    drop(app);
    kill(
        "prepare",
        &root.0,
        &[("E0_HALT_FROM", from.to_str().unwrap())],
    )?;
    let open = || -> Result<V> { view(&mut App::open(root.0.clone())?, &projects) };
    assert_eq!(open()?, changed);
    assert_eq!(status(&root.0)?["prepared"], V::Null);

    let ready = prepare(&root.0, &from)?;
    assert!(
        !names(&store(&root.0))?
            .iter()
            .any(|n| n.starts_with(PARTIAL))
    );
    let name = field(&ready, "name", 64)?;
    // 交换之前结束，仍是原数据，准备好的目录可以继续使用。
    kill("switch", &root.0, &[("E0_HALT_DATA", name)])?;
    assert_eq!(open()?, changed);
    assert_eq!(status(&root.0)?["prepared"]["name"], name);
    kill("switched", &root.0, &[("E0_HALT_DATA", name)])?;
    assert_eq!(open()?, before);
    let view = status(&root.0)?;
    assert_eq!(view["prepared"], V::Null);
    assert_eq!(view["restored"]["name"], name);
    assert_eq!(view["kept"][0], json!(store(&root.0).join(name)));
    Ok(())
}

// 份数和总容量都有上限，最新一份始终保留。损坏的如实列出，不影响其他备份。
#[test]
fn retention_is_bounded_and_damage_is_listed() -> Result<()> {
    let root = Temp::new()?;
    drop(App::open(root.0.clone())?);
    for _ in 0..KEEP + 2 {
        keep(&Source::pin(&root.0)?, "manual")?;
    }
    let list = backups(&root.0)?;
    assert_eq!(list.len(), KEEP);
    assert!(list.is_sorted_by(|a, b| a.created >= b.created));
    let each = list[0].bytes;
    prune(&root.0, KEEP, each * 3)?;
    let kept = backups(&root.0)?;
    let names = |list: &[Kept]| list.iter().map(|b| b.name.clone()).collect::<Vec<_>>();
    assert_eq!(names(&kept), names(&list[..3]));
    prune(&root.0, KEEP, 1)?;
    assert_eq!(names(&backups(&root.0)?), names(&list[..1]));
    fs::write(store(&root.0).join(&list[0].name).join(MANIFEST), "半截")?;
    keep(&Source::pin(&root.0)?, "manual")?;
    let view = status(&root.0)?;
    assert_eq!(view["backups"].as_array().unwrap().len(), 2);
    let error = view["backups"][1]["error"].as_str().unwrap();
    assert!(error.contains("损坏"), "{error}");
    assert!(view["backups"][0]["error"].is_null());
    Ok(())
}

// 附件丢失或被改动时如实计数，其余内容照常备份。链接不跟随。
#[test]
fn lost_attachments_and_links_are_reported() -> Result<()> {
    let root = Temp::new()?;
    let (app, projects) = daily(&root.0)?;
    let chat = root.0.join("chat").join(&projects[0]);
    fs::write(chat.join("a1.png"), "已被改动")?;
    let outside = root.0.join("codex-account/auth.json");
    std::os::unix::fs::symlink(outside, chat.join("link.txt"))?;
    let saved = keep(&Source::pin(&root.0)?, "manual")?;
    assert_eq!(saved["lost"], 1);
    let dir = store(&root.0).join(field(&saved, "name", 64)?);
    assert!(
        !dir.join("chat")
            .join(&projects[0])
            .join("link.txt")
            .exists()
    );
    drop(app);
    Ok(())
}

// 只接受主进程持有的凭证，一次只做一项，放弃后不能再切换。
#[test]
fn requests_need_the_window_and_an_idle_service() -> Result<()> {
    let root = Temp::new()?;
    let (mut app, _) = daily(&root.0)?;
    for cmd in COMMANDS {
        let request = json!({"project":"global","cmd":cmd,"body":{},"request":id()});
        let error = app.call(&request).unwrap_err().to_string();
        assert_eq!(error, confirmation::SOURCE, "{cmd}");
    }
    let saved = run(&mut app, "createBackup", json!({}))?;
    for body in [
        json!({"name":"../越界"}),
        json!({"name":"backup-不存在"}),
        json!({"path":root.0.join("不存在")}),
    ] {
        assert!(call(&mut app, "global", "prepareRestore", body).is_err());
    }
    let ready = run(&mut app, "prepareRestore", json!({"name":saved["name"]}))?;
    let body = json!({"name":ready["name"]});
    call(&mut app, "global", "createBackup", json!({}))?;
    let busy = call(&mut app, "global", "switchRestore", body.clone()).unwrap_err();
    assert!(busy.to_string().contains("还没有结束"), "{busy}");
    finished(|| call(&mut app, "global", "backupProgress", json!({})))?;
    assert!(app.leaving.is_none());
    call(&mut app, "global", "discardRestore", json!({}))?;
    assert!(call(&mut app, "global", "switchRestore", body).is_err());
    assert!(data_dirs(&root.0)?.is_empty());
    Ok(())
}

// 当前数据损坏到打不开时，仍可列出备份、恢复并切换，损坏的原目录保留。
#[test]
fn broken_data_can_still_be_restored() -> Result<()> {
    let root = Temp::new()?;
    let (mut app, projects) = daily(&root.0)?;
    let before = view(&mut app, &projects)?;
    let saved = run(&mut app, "createBackup", json!({}))?;
    drop(app);
    fs::write(root.0.join("business.db"), "损坏的业务库")?;
    let why = App::open(root.0.clone()).err().ok_or("应当打不开")?;
    let mut vault = Vault::new(&root.0, Some(why.to_string()));
    let (status, _) = vault.call("backupStatus", &json!({}))?;
    assert_eq!(status["broken"], why.to_string());
    assert_eq!(status["backups"][0]["name"], saved["name"]);
    for cmd in ["createBackup", "exportBackup"] {
        let error = vault.call(cmd, &json!({"path":"/"})).unwrap_err();
        assert!(error.to_string().contains("无法打开"), "{error}");
    }
    vault.call("prepareRestore", &json!({"name":saved["name"]}))?;
    let ready = finished(|| Ok(vault.call("backupProgress", &json!({}))?.0))?;
    // 隐私库完好，遗忘记录照常重放。业务库读不出来，少了一项核对，须如实说明。
    assert_eq!(ready["isolated"], false);
    assert_eq!(ready["unverified"], true);
    let body = json!({"name":ready["name"]});
    assert!(vault.call("switchRestore", &body)?.1);
    switch(&root.0, field(&ready, "name", 64)?)?;
    assert_eq!(view(&mut App::open(root.0.clone())?, &projects)?, before);
    let kept = store(&root.0).join(field(&ready, "name", 64)?);
    assert_eq!(
        fs::read_to_string(kept.join("business.db"))?,
        "损坏的业务库"
    );
    Ok(())
}

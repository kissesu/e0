//! 只在新建的测试目录内生成可重放输入，实际调用宿主和监控接口，不启动任何模型。
use anyhow::{Context, Result, ensure};
use e0d::{
    db::{self, Store, event, now, one, query, required, sha},
    ensemble, ingress, observer, queue,
};
use rusqlite::{Connection, params};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    env, fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, AtomicU64, Ordering},
    thread,
    time::{Duration, Instant},
};

fn ms(start: Instant) -> f64 {
    start.elapsed().as_secs_f64() * 1000.
}
fn stats(mut values: Vec<f64>) -> Value {
    if values.is_empty() {
        return Value::Null;
    }
    values.sort_by(f64::total_cmp);
    let percentile = |p: usize| values[(values.len() * p).div_ceil(100) - 1];
    json!({"样本":values.len(),"中位":percentile(50),"P95":percentile(95),"最大":percentile(100)})
}
fn store(root: &Path) -> Result<Store> {
    let store = Store::create(root)?;
    store.write(|db| ensemble::init(db, &store.root))?;
    Ok(store)
}
fn cursor(s: &Store) -> Result<u64> {
    s.read(|db| Ok(db.query_row("SELECT coalesce(max(seq),0) FROM events", [], |r| r.get(0))?))
}
fn observed(reply: &Value) -> Result<u64> {
    reply["cursor"].as_u64().context("缺少实际已读位置")
}
fn read_batch(s: &Store, limit: u64) -> Result<Value> {
    observer::query(s, &json!({"scope":"monitor","kind":"events","limit":limit}))
}
fn folder_bytes(path: &Path) -> Result<u64> {
    let mut size = 0;
    for f in fs::read_dir(path)? {
        let f = f?;
        if f.file_type()?.is_file() {
            size += f.metadata()?.len()
        }
    }
    Ok(size)
}

// 清除由测试运行产生的路径和随机主键，同时保留各标识间的引用关系和重复次数。
fn normalize(value: &mut Value, root: &str, ids: &mut BTreeMap<String, String>) {
    match value {
        Value::String(s) => {
            if let Some(tail) = s.strip_prefix(root) {
                *s = format!("测试目录{tail}");
            } else if let Some((kind, id)) = s.rsplit_once('-')
                && id.len() == 16
                && id.bytes().all(|b| b.is_ascii_hexdigit())
            {
                let alias = format!("{}-{}", kind, ids.len());
                *s = ids.entry(s.clone()).or_insert(alias).clone();
            }
        }
        Value::Array(a) => {
            for v in a {
                normalize(v, root, ids)
            }
        }
        Value::Object(o) => {
            for v in o.values_mut() {
                normalize(v, root, ids)
            }
        }
        _ => {}
    }
}
fn business(s: &Store) -> Result<Value> {
    s.read(|db|{
        let mut events=query(db,"SELECT seq,id,kind,goal_id,flow_id,task_id,group_id,member_id,action_id,
            attempt_id,cause,corrects,post_id,read_of,data FROM events ORDER BY seq",[])?;
        for row in &mut events {row["data"]=serde_json::from_str(required(row,"data")?)?;}
        let tools=query(db,"SELECT job_id,call_id,fingerprint,response FROM member_calls ORDER BY rowid",[])?;
        let messages=query(db,"SELECT id,task_id,group_id,member_id,role,kind,text,reply_to FROM messages ORDER BY seq",[])?;
        let mut result=json!({"events":events,"tools":tools,"messages":messages});
        normalize(&mut result,&s.root.to_string_lossy(),&mut BTreeMap::new());
        Ok(result)
    })
}

const NOTE: &str = "仅限监控端的检索词";
const ROUNDS: usize = 36;

fn measured<T>(
    s: &Store,
    times: &mut Vec<f64>,
    op: impl FnOnce(&Connection) -> Result<T>,
) -> Result<T> {
    let started = Instant::now();
    let output = s.write(op)?;
    times.push(ms(started));
    Ok(output)
}

fn work(s: &Store, i: usize, times: &mut Vec<f64>) -> Result<u64> {
    let input = json!({"request_id":format!("load-{i}"),"goal_id":"","media":[],"text":format!("核对第 {i} 项记录")});
    let inbox = measured(s, times, |db| {
        db::once(db, "message.send", &input, || ingress::send(db, &input))
    })?;
    let task = required(&inbox, "task_id")?;
    let claim = measured(s, times, |db| {
        let job: String =
            db.query_row("SELECT id FROM jobs WHERE task_id=?", [task], |r| r.get(0))?;
        ensemble::capture(db, &s.root, task)?;
        queue::claim(db, &job, false)
    })?;
    let job = required(&claim, "job_id")?;
    let attempt = required(&claim, "attempt_id")?;
    measured(s, times, |db| queue::begin(db, job, attempt))?;
    let result = measured(s, times, |db| {
        ensemble::call(
            db,
            &s.root,
            job,
            &format!("检索-{i}"),
            "e0_record_search",
            &json!({"query":NOTE}),
        )
    })?;
    ensure!(result["records"] == json!([]), "监控标注进入了业务输入");
    let answer = format!("第 {i} 项检索完毕");
    measured(s, times, |db| {
        ensure!(
            queue::returned(db, job, attempt, &answer)?,
            "返回结果未提交"
        );
        Ok(())
    })?;
    measured(s, times, |db| {
        db::message(db, task, "co-1", "answer", &answer, json!({}))?;
        ensure!(queue::delivered(db, job, attempt)?, "交付失败");
        Ok(db.query_row("SELECT max(seq) FROM events", [], |row| row.get(0))?)
    })
}

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Off,
    Concurrent,
    Slow,
    Disconnected,
    Damaged,
}
impl Mode {
    fn label(self) -> &'static str {
        match self {
            Self::Off => "关闭",
            Self::Concurrent => "并读",
            Self::Slow => "限速",
            Self::Disconnected => "断线",
            Self::Damaged => "索引损坏",
        }
    }
}

fn check_events(s: &Store, head: u64) -> Result<usize> {
    // 逐页核对每个序号、主键和原始摘要，游标相等不能证明中间没有漏读。
    let raw = s.read(|db| query(db, "SELECT seq,id,hash FROM events ORDER BY seq DESC", []))?;
    let mut request = json!({"scope":"monitor","kind":"events","limit":47});
    let mut seen = 0usize;
    loop {
        let page = observer::query(s, &request)?;
        ensure!(
            observed(&page)? == head && page["backlog"] == 0,
            "核对期间索引落后"
        );
        let rows = page["events"].as_array().context("缺少监控记录列表")?;
        for row in rows {
            let expected = raw.get(seen).context("监控重复了记录")?;
            for key in ["seq", "id", "hash"] {
                ensure!(
                    row[key] == expected[key],
                    "第 {seen} 项的 {key} 与宿主不一致"
                );
            }
            seen += 1;
        }
        if page["has_more"] != true {
            break;
        }
        request["before"] = rows.last().context("监控空页仍有后续数据")?["seq"].clone();
    }
    ensure!(seen == raw.len(), "未补齐的记录有 {} 条", raw.len() - seen);
    Ok(seen)
}

fn replay(mode: Mode) -> Result<(Value, Value)> {
    let dir = tempfile::tempdir()?;
    let s = store(dir.path())?;
    let initial = cursor(&s)?;
    let index = s.root.join("observer");
    let mut note = None;
    if mode != Mode::Off {
        let page = read_batch(&s, 1)?;
        ensure!(observed(&page)? == initial, "初始快照未同步");
        let target = required(&page["events"][0], "id")?;
        observer::annotate(
            &s,
            &json!({"request_id":"note-once","event_id":target,"kind":"note","text":NOTE}),
        )?;
        note = Some(target.to_owned());
    }
    if mode == Mode::Damaged {
        let file = index.join("index.sqlite");
        ensure!(file.is_file(), "缺少独立索引文件");
        fs::write(file, b"invalid sqlite test fixture")?;
    }
    let head = AtomicU64::new(initial);
    let last = AtomicU64::new(if mode == Mode::Off { 0 } else { initial });
    let peak = AtomicU64::new(0);
    let done = AtomicBool::new(false);
    let disconnected_at = now();
    let mut writes = vec![];
    let (elapsed, reads) = thread::scope(|scope| -> Result<_> {
        let monitor = scope.spawn(|| -> Result<Vec<f64>> {
            let mut samples = vec![];
            if matches!(mode, Mode::Concurrent | Mode::Slow) {
                let slow = mode == Mode::Slow;
                while !done.load(Ordering::Acquire) {
                    let start = Instant::now();
                    let page = read_batch(&s, if slow { 1 } else { 64 })?;
                    let pos = observed(&page)?;
                    last.store(pos, Ordering::Release);
                    peak.fetch_max(
                        head.load(Ordering::Acquire).saturating_sub(pos),
                        Ordering::AcqRel,
                    );
                    samples.push(ms(start));
                    thread::sleep(Duration::from_millis(if slow { 35 } else { 1 }));
                }
            }
            Ok(samples)
        });
        let started = Instant::now();
        let result = (|| -> Result<()> {
            for n in 0..ROUNDS {
                let new = work(&s, n, &mut writes)?;
                head.store(new, Ordering::Release);
                peak.fetch_max(
                    new.saturating_sub(last.load(Ordering::Acquire)),
                    Ordering::AcqRel,
                );
            }
            Ok(())
        })();
        let elapsed = ms(started);
        done.store(true, Ordering::Release);
        let reads = monitor.join().expect("独立读取器意外终止")?;
        result?;
        Ok((elapsed, reads))
    })?;
    let expected = head.load(Ordering::Acquire);
    let before = last.load(Ordering::Acquire);
    let clean = business(&s)?;
    ensure!(
        clean["tools"].as_array().unwrap().len() == ROUNDS,
        "监控改变了工具调用次数"
    );
    if mode == Mode::Off {
        ensure!(!index.exists(), "监控关闭时写入了独立索引");
    }
    let start = Instant::now();
    let mut batches = 0;
    let mut page = if mode == Mode::Disconnected {
        observer::subscribe(
            &s,
            &json!({"scope":"monitor","dataset":s.dataset,
            "cursor":before,"disconnected_since":disconnected_at}),
        )?
    } else {
        read_batch(&s, 1)?
    };
    while observed(&page)? < expected {
        ensure!(start.elapsed() < Duration::from_secs(45), "监控补读超时");
        batches += 1;
        page = read_batch(&s, 1)?;
    }
    let catchup = ms(start);
    ensure!(
        observed(&page)? == expected && page["backlog"] == 0,
        "未完成补读"
    );
    if mode == Mode::Disconnected {
        ensure!(
            page["gaps"]
                .as_array()
                .is_some_and(|gaps| gaps.iter().any(|gap| gap["from_seq"] == before + 1
                    && gap["to_seq"] == expected
                    && gap["recovered"] == expected - before
                    && gap["unknown"] == 0)),
            "断点区间和真正补读的范围不符"
        );
    }
    if matches!(mode, Mode::Concurrent | Mode::Slow) {
        ensure!(!reads.is_empty(), "并行读取器没有取得任何样本");
    }
    let checked = check_events(&s, expected)?;
    if let Some(event_id) = note {
        let detail = observer::query(&s, &json!({"kind":"detail","event_id":event_id}))?;
        ensure!(
            detail["annotations"]
                .as_array()
                .is_some_and(|a| a.iter().any(|n| n["text"] == NOTE)),
            "独立标注未保留"
        );
    }
    let verify = observer::query(&s, &json!({"kind":"verify"}))?;
    ensure!(
        verify["different"] == 0
            && verify["missing"] == 0
            && verify["unverified"] == 0
            && verify["matched"] == checked,
        "监控校验不一致"
    );
    ensure!(clean == business(&s)?, "监控或补读改写了业务记录");
    let report = json!({"模式":mode.label(),"任务":ROUNDS,"核对事件":checked,"工具调用":ROUNDS,
        "写入总毫秒":elapsed,"写事务毫秒":stats(writes),"并发查询毫秒":stats(reads),
        "积压峰值":peak.load(Ordering::Acquire),"结束时未读":expected-before,
        "首次读取及补读毫秒":catchup,"补读请求":batches+1,"结束积压":page["backlog"],
        "核对通过":verify["matched"],"无法核对":verify["unverified"],"断点":page["gaps"],
        "监控目录字节":folder_bytes(&index)?,"业务摘要":sha(serde_json::to_vec(&clean)?)});
    Ok((clean, report))
}

#[test]
#[ignore = "执行多种真实 SQLite 负载并单列观测开销"]
fn compare_observer_modes() -> Result<()> {
    // 在计时前读取运行版本摘要，避免首轮独自承担二进制哈希。
    db::build();
    let mut baseline = None;
    let mut original_ms = 0.;
    for mode in [
        Mode::Off,
        Mode::Concurrent,
        Mode::Slow,
        Mode::Disconnected,
        Mode::Damaged,
    ] {
        let (records, mut report) = replay(mode)?;
        let millis = report["写入总毫秒"].as_f64().unwrap();
        if let Some(original) = &baseline {
            ensure!(
                original == &records,
                "{}模式改变了事件、工具或交付顺序",
                mode.label()
            );
        } else {
            baseline = Some(records);
            original_ms = millis;
        }
        report["相对关闭写入差值毫秒"] = json!(millis - original_ms);
        println!("监控测量 {report}");
    }
    Ok(())
}

// Electron 只读这个独立数据集。每个连线计数都有对应的群间消息事件，不预写聚合表。
fn group(i: usize) -> String {
    if i == 0 {
        "core".into()
    } else {
        format!("G-{i:04}")
    }
}
fn seed_network(s: &Store, n: usize) -> Result<Value> {
    let (length, copies) = match n {
        16 => (512, 1),
        128 => (4096, 2),
        1007 => (32768, 3),
        _ => anyhow::bail!("未定义的测试规模"),
    };
    let start = Instant::now();
    // 总群数包含预设服务群，其两名成员不接收工作目标的原始材料。
    let n = n - 1;
    let long = "测".repeat(length / 3);
    let goal = "P-load";
    let born = now();
    s.write(|db|{
        db.execute("INSERT INTO goals(id,name,state,goal,grant_json,origin_id,created_at,updated_at)
          VALUES(?1,'独立图形负载','active','测量观测开销',(SELECT default_grant FROM settings WHERE id=1),'initial',?2,?2)",params![goal,born])?;
        event(db,"goal.created","","co-1",json!({"goal_id":goal,"name":"独立图形负载"}))?;
        for i in 0..n{
            let g=group(i);
            if i>0{
                let title=format!("测量群 {i}");
                db.execute("INSERT INTO groups(id,name,goal_id,creator,status,mission,workspace,created_at)
                    VALUES(?,?,?,'co-1','active','测量网络','',?)",
                    params![g,title,goal,born])?;
                event(db,"group.created","","co-1",json!({"group_id":g,"name":title,"creator":"core","goal_id":goal}))?;
                for (j,role) in ["co","re","en","ve","ch","ch","ch"].into_iter().enumerate(){
                    let checked=if j>=4{format!("{g}-{}",j-4)}else{String::new()};
                    let member=format!("{g}-{j}");
                    db.execute("INSERT INTO members(id,group_id,role,name,status,checks,created_at)
                        VALUES(?,?,?,?,'active',?,?)",params![member,g,role,member,checked,born])?;
                }
            }
            let t=format!("work-{i}");
            let member=if i==0{"co-1".to_string()}else{format!("{g}-0")};
            let state=if i%5==4{"done"}else{"running"};
            db.execute("INSERT INTO tasks(id,flow_id,goal_id,group_id,member_id,source,title,state,goal_rev,created_at,updated_at,origin,snapshot,cleaned)
              VALUES(?1,?1,?2,?3,?4,'initial','核对记录',?5,1,?6,?6,'team',?1,1)",params![t,goal,g,member,state,born])?;
            event(db,"task.created",&t,&member,json!({"title":"核对记录"}))?;
        }
        db.execute("INSERT INTO messages(id,at,goal_id,task_id,role,text,kind) VALUES('initial',?,?,'work-0','human','检查进度','human')",
            params![born,goal])?;
        event(db,"message.received","work-0","human",json!({"message_id":"initial"}))?;
        Ok(())
    })?;
    for first in (0..n).step_by(32) {
        s.write(|db|{
            for i in first..(first+32).min(n){
                let sender=if i==0{"co-1".to_string()}else{format!("{}-0",group(i))};
                let task=format!("work-{i}");
                for offset in 1..=4{
                    for turn in 0..copies{
                        let body=if offset==1&&turn==0{long.as_str()}else{"收到记录"};
                        event(db,"group.message",&task,&sender,json!({
                            "from_group":group(i),"to_group":group((i+offset)%n),
                            "goal_id":goal,"message_id":format!("m-{i}-{offset}-{turn}"),"text":body
                        }))?;
                    }
                }
            }
            Ok(())
        })?;
    }
    let count=s.read(|db|one(db,"SELECT count(*) AS messages, max(length(cast(json_extract(data,'$.text') AS BLOB))) AS longest,
        sum(length(cast(json_extract(data,'$.text') AS BLOB))) AS body_bytes,
        (SELECT count(*) FROM groups) AS groups,(SELECT count(*) FROM members) AS members
        FROM events WHERE kind='group.message'",[]))?;
    ensure!(
        count["groups"] == n + 1
            && count["members"] == 7 * n + 2
            && count["messages"] == 4 * n * copies,
        "负载夹具缺少记录"
    );
    Ok(
        json!({"groups":n+1,"members":n*7+2,"frames":3,"pairs":4*n,"longMessages":n,"longBytes":count["longest"],
        "groupMessages":count["messages"],"humanMessages":1,"bodyBytes":count["body_bytes"],
        "databaseBytes":fs::metadata(s.root.join("e0.sqlite"))?.len(),"cursor":cursor(s)?,"prepareMs":ms(start)}),
    )
}

#[test]
#[ignore = "由 desktop/scripts/measure-network.mjs 在空白临时目录中调用"]
fn network_fixture() -> Result<()> {
    let Some(value) = env::var_os("E0_NETWORK_TEMP") else {
        return Ok(());
    };
    let temp = PathBuf::from(value).canonicalize()?;
    let tmp = Path::new("/tmp").canonicalize()?;
    ensure!(
        temp.parent() == Some(tmp.as_path())
            && temp
                .file_name()
                .and_then(|v| v.to_str())
                .is_some_and(|v| v.starts_with("e0-network-")),
        "测量目录必须是新建的临时目录"
    );
    let key = env::var("E0_NETWORK_KEY")?;
    ensure!(
        !key.is_empty() && fs::read_to_string(temp.join(".fixture"))? == key,
        "不属于当前测量的目录"
    );
    let target = temp.join("data");
    fs::create_dir(&target)?;
    let s = store(&target)?;
    let n = env::var("E0_NETWORK_SIZE")?.parse()?;
    println!("图形负载 {}", seed_network(&s, n)?);
    Ok(())
}

// 隔离安装只接受内置声明式布局。沿用实例独占锁，布局和日志在同一次替换中生效。
use super::*;

fn layout(version: usize) -> V {
    let actions = if version == 3 {
        ["签收", "查看"]
    } else {
        ["查看", "签收"]
    };
    json!({"version":version,"actions":actions,"spacing":match version {1=>1,4=>5,_=>3}})
}

const STEPS: [(&str, &str, &str); 6] = [
    ("trial2", "试用进化版 2", "发现 2 · 样例卡 2 · 调整按钮间距"),
    (
        "accept2",
        "按模拟授权晋级 2",
        "样例卡 2 · 间距复核通过，稳定版升至 2",
    ),
    (
        "trial3",
        "试用进化版 3",
        "发现 3 · 样例卡 3 · 交换按钮，超出间距授权",
    ),
    ("reject3", "拒绝换位", "样例卡 3 · 本人拒绝，保留稳定版 2"),
    ("trial4", "试用进化版 4", "发现 4 · 样例卡 4 · 升级故障演练"),
    (
        "fail4",
        "模拟健康检查失败",
        "样例卡 4 · 观察超时，已回退至稳定版 2，停止晋级",
    ),
];

// 固定夹具提供候选和探针读数。晋级与故障演练经过同一范围校验和观察流程。
fn advance(current: &mut V, action: &str) -> Result<()> {
    match action {
        "trial2" => current["trial"] = layout(2),
        "trial3" => current["trial"] = layout(3),
        "trial4" => current["trial"] = layout(4),
        "reject3" => current["trial"] = V::Null,
        "accept2" | "fail4" => {
            let (approved, latency_ms) = if action == "accept2" {
                (2, 110)
            } else {
                (4, 180)
            };
            let candidate = &current["trial"];
            if candidate["actions"] != current["stable"]["actions"]
                || candidate != &layout(approved)
            {
                return Err("超出模拟授权范围".into());
            }
            let candidate = current["trial"].take();
            let checkpoint = std::mem::replace(&mut current["stable"], candidate);
            if latency_ms > 150 {
                current["stable"] = checkpoint;
            }
        }
        _ => return Err("未知安装动作".into()),
    }
    Ok(())
}

fn baseline() -> V {
    json!({"stable":layout(1),"trial":null})
}

fn record(current: &V, message: &str, at: i64) -> V {
    json!({"message":message,"at":at,"stable":current["stable"]["version"],"digest":hash(current["stable"].to_string())})
}

fn rehearsal(root: &Path, body: &V) -> Result<V> {
    let path = root.join("layout-install.json");
    let mut state = match path.symlink_metadata() {
        Ok(m) if m.is_file() && m.nlink() == 1 && m.len() < 16384 => {
            serde_json::from_slice(&fs::read(&path)?)?
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            json!({"channels":baseline(),"history":[]})
        }
        _ => return Err("测试安装文件异常".into()),
    };
    let history = state["history"].as_array().ok_or("更新日志异常")?;
    let mut step = history.len();
    let mut replay = baseline();
    for (i, entry) in history.iter().enumerate() {
        let &(action, _, message) = STEPS.get(i).ok_or("更新日志越界")?;
        advance(&mut replay, action)?;
        let at = entry["at"].as_i64().ok_or("更新时间异常")?;
        if entry != &record(&replay, message, at) {
            return Err("更新日志摘要不匹配".into());
        }
    }
    if state["channels"] != replay {
        return Err("布局或更新记录不匹配，停止切换".into());
    }
    if body != &json!({}) {
        let &(action, _, message) = STEPS.get(step).ok_or("演练已停止")?;
        if body != &json!({"action":action}) {
            return Err("未授权或过期的切换".into());
        }
        let current = &mut state["channels"];
        advance(current, action)?;
        step += 1;
        let entry = record(current, message, now());
        state["history"]
            .as_array_mut()
            .ok_or("更新日志异常")?
            .push(entry);
        let tmp = root.join(id());
        let file = fs::File::create_new(&tmp)?;
        let save = || -> Result<()> {
            serde_json::to_writer(&file, &state)?;
            file.sync_all()?;
            fs::rename(&tmp, &path)?;
            Ok(())
        };
        if let Err(e) = save() {
            let _ = fs::remove_file(tmp);
            return Err(e);
        }
    }
    state["next"] = json!(
        STEPS
            .get(step)
            .map(|(action, label, _)| json!({"action":action,"label":label}))
    );
    state["digest"] = json!(hash(state["channels"]["stable"].to_string()));
    Ok(state)
}

pub fn inspect(app: &App, body: &V, isolated: bool) -> Result<V> {
    let lab = if isolated {
        rehearsal(&app.root, body)?
    } else if body == &json!({}) {
        V::Null
    } else {
        return Err("仅限隔离测试安装".into());
    };
    let bridge = provider::claude_runtime()
        .ok()
        .and_then(|(_, file)| fs::read(file).ok())
        .filter(|data| !data.is_empty());
    let sdk_version = bridge
        .as_ref()
        .and_then(|data| {
            std::str::from_utf8(data.split(|b| *b == b'\n').next()?)
                .ok()?
                .strip_prefix("// Claude Agent SDK ")
        })
        .filter(|v| v.len() < 48 && v.bytes().all(|b| b.is_ascii_digit() || b == b'.'));
    let sdk = bridge.as_ref().map(hash);
    let schema: i64 = app.db.query_row("pragma user_version", [], |r| r.get(0))?;
    Ok(
        json!({"service":env!("CARGO_PKG_VERSION"),"build":app.build,"schema":schema,"sdk":sdk,"sdkVersion":sdk_version,"lab":lab}),
    )
}

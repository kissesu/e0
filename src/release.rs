use super::*;

// 只报告正在运行的服务，不接受任何参数。安装由主进程核对安装包后完成。
pub fn inspect(app: &App, body: &V) -> Result<V> {
    if body != &json!({}) {
        return Err("版本查询不接受参数".into());
    }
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
        json!({"service":env!("CARGO_PKG_VERSION"),"build":app.build,"schema":schema,"sdk":sdk,"sdkVersion":sdk_version}),
    )
}

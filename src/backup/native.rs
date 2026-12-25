// 日常数据的备份与恢复验收。由 tests/native/run.cjs 在普通终端运行，只读取原数据，全部操作在临时副本上进行。
// 只比较数量和摘要，失败时也只给出表名，不输出任何内容。不启动服务，不接触执行进程。
use super::{tests::restores_identically, *};

#[test]
fn daily_data_survives_backup_and_restore() -> Result<()> {
    let live = PathBuf::from(env::var("HOME")?).join("Library/Application Support/e0-Preview");
    assert!(live.join(DATABASES[0]).is_file(), "没有日常数据，不能验收");
    eprintln!("日常数据恢复一致 · {}", restores_identically(&live)?);
    Ok(())
}

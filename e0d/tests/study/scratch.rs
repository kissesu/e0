//! 只有本次桌面进程按随机任务号新建、尚无数据目录的临时位置才能写入。
use anyhow::{Result, ensure};
use e0d::{db::Store, ensemble};
use std::{
    fs,
    path::{Path, PathBuf},
};

pub fn fresh() -> Result<Store> {
    let scratch = PathBuf::from(std::env::var("E0_HISTORY_DIR")?).canonicalize()?;
    ensure!(
        scratch.parent() == Some(Path::new("/tmp").canonicalize()?.as_path())
            && scratch
                .file_name()
                .is_some_and(|n| n.to_string_lossy().starts_with("e0-workspace-"))
            && fs::read_to_string(scratch.join(".history"))? == std::env::var("E0_HISTORY_KEY")?,
        "只允许本次新建的隔离库"
    );
    let root = scratch.join("data");
    fs::create_dir(&root)?;
    let store = Store::create(&root)?;
    store.write(|db| ensemble::init(db, &root))?;
    Ok(store)
}

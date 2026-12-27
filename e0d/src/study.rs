//! 实验设计者在启动任何被测实例之前只读冻结。每份副本只装载它需要的资料。
use crate::{db::*, ensemble};
use anyhow::{Context, Result, bail, ensure};
use rusqlite::{Connection, params};
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
};

mod freeze;
mod isolation;
mod setup;
pub(crate) use isolation::Isolation;

pub fn execute(mode: &str, root: &Path, input: &Value) -> Result<Value> {
    ensure!(root.is_absolute(), "研究目录须为绝对路径");
    match mode {
        "freeze" => freeze::read(root, input),
        "prepare" => setup::prepare(root, input),
        "identity" => isolation::identity(root),
        _ => bail!("未知研究操作"),
    }
}

fn digest(value: &Value) -> Result<String> {
    Ok(sha(serde_json::to_vec(value)?))
}

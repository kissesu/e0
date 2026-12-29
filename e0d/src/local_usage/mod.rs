//! 个人用量仅由宿主读取，不进入团队库、观测时间线或成员工具。
mod index;
mod parse;
mod scan;

use anyhow::Result;
use chrono::{Local, TimeZone, Timelike};
pub(crate) use index::read;
use sha2::{Digest, Sha256};
use std::{path::Path, sync::atomic::AtomicBool};

type Key = [u8; 16];

fn key(parts: &[&[u8]]) -> Key {
    let mut hash = Sha256::new();
    for part in parts {
        hash.update(part.len().to_le_bytes());
        hash.update(part);
    }
    hash.finalize()[..16].try_into().unwrap()
}

#[derive(Clone, Copy, Default)]
pub(crate) struct Counts {
    pub input: u64,
    pub cached: u64,
    pub output: u64,
}
impl Counts {
    fn new(input: u64, cached: u64, output: u64) -> Option<Self> {
        let total = input.checked_add(output)?;
        (cached <= input && (1..=i64::MAX as u64).contains(&total)).then_some(Self {
            input,
            cached,
            output,
        })
    }
    pub fn tokens(self) -> u64 {
        self.input + self.output
    }
}

struct Sample {
    id: Key,
    session: Option<Key>,
    signature: Option<Key>,
    at: i64,
    model: String,
    counts: Counts,
}
pub(crate) struct Summary {
    pub hour: i64,
    pub provider: String,
    pub model: String,
    pub requests: u64,
    pub counts: Counts,
}

#[derive(Default)]
pub(crate) struct Totals {
    pub hours: Vec<Summary>,
    pub older: Vec<Summary>,
    pub yesterday: Vec<Summary>,
    pub minutes: Vec<(usize, u64)>,
}

// 与回执共用本地整点算法，保留夏令时回拨时两个相同钟点的实际先后。
pub(crate) fn hour(time: i64) -> Option<i64> {
    let local = Local.timestamp_millis_opt(time).single()?;
    Some(time - i64::from(local.minute()) * 60_000 - time.rem_euclid(60_000))
}

pub(crate) fn run(
    root: &Path,
    home: &Path,
    stopping: &AtomicBool,
    publish: impl FnMut(),
) -> Result<()> {
    scan::run(root, home, stopping, publish)
}

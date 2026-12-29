//! 最近修改的文件先读。大文件分批提交，下一轮发现的新日志可插队，无需等待历史回填。
use super::{
    Key,
    index::{self, Progress},
    key,
};
use anyhow::{Result, ensure};
use rusqlite::Connection;
use std::{
    collections::HashMap,
    fs::{self, Metadata, OpenOptions},
    io::{BufRead, BufReader, Read, Seek, SeekFrom},
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::{Duration, Instant, SystemTime},
};

const POLL: Duration = Duration::from_millis(1500);
const BATCH: u64 = 4 * 1024 * 1024;
const MAX_LINE: u64 = 64 * 1024 * 1024;

#[derive(Clone, Copy, PartialEq)]
struct Stamp {
    id: Key,
    size: u64,
    modified: i64,
}
fn stamp(m: &Metadata, claude: bool, compressed: bool) -> Stamp {
    let created = m
        .created()
        .ok()
        .and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok())
        .map(|d| d.as_nanos())
        .unwrap_or_default();
    Stamp {
        id: key(&[
            &m.dev().to_le_bytes(),
            &m.ino().to_le_bytes(),
            &created.to_le_bytes(),
            &[claude as u8, compressed as u8],
        ]),
        size: m.len(),
        modified: m
            .mtime()
            .saturating_mul(1_000_000_000)
            .saturating_add(m.mtime_nsec()),
    }
}

struct Source {
    path: PathBuf,
    stamp: Stamp,
    claude: bool,
    compressed: bool,
}

fn directory(path: &Path) -> bool {
    path.symlink_metadata().is_ok_and(|m| m.is_dir())
}

fn collect(home: &Path, root: &Path, previous: &mut HashMap<PathBuf, Stamp>) -> Vec<Source> {
    let mut changed = Vec::new();
    let mut current = HashMap::new();
    let mut dirs = Vec::new();
    let codex = home.join(".codex");
    let claude = home.join(".claude");
    if directory(&codex) {
        dirs.push((codex.join("sessions"), false));
        dirs.push((codex.join("archived_sessions"), false));
    }
    if directory(&claude) {
        dirs.push((claude.join("projects"), true))
    }
    while let Some((dir, claude)) = dirs.pop() {
        if dir.starts_with(root) || !directory(&dir) {
            continue;
        }
        let Ok(entries) = fs::read_dir(dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if kind.is_dir() {
                dirs.push((entry.path(), claude));
                continue;
            }
            if !kind.is_file() {
                continue;
            }
            let name = entry.file_name();
            let Some(name) = name.to_str() else { continue };
            let compressed = !claude && name.ends_with(".jsonl.zst");
            if !claude && !name.starts_with("rollout-") || !compressed && !name.ends_with(".jsonl")
            {
                continue;
            }
            let Ok(meta) = entry.metadata() else { continue };
            if meta.nlink() != 1 || meta.len() == 0 {
                continue;
            }
            let stamp = stamp(&meta, claude, compressed);
            let path = entry.path();
            if previous.get(&path) != Some(&stamp) {
                changed.push(Source {
                    path: path.clone(),
                    stamp,
                    claude,
                    compressed,
                });
            }
            current.insert(path, stamp);
        }
    }
    *previous = current;
    changed.sort_unstable_by_key(|s| s.stamp.modified);
    changed
}

struct Reader {
    data: Box<dyn BufRead>,
    progress: Progress,
    fallback: Key,
}

impl Source {
    fn start(&self, db: &Connection) -> Result<Option<Reader>> {
        let Stamp { id, size, modified } = self.stamp;
        let Some(progress) = Progress::resume(db, id, size, modified)? else {
            return Ok(None);
        };
        #[cfg(target_os = "macos")]
        let flags = libc::O_NOFOLLOW_ANY;
        #[cfg(not(target_os = "macos"))]
        let flags = libc::O_NOFOLLOW;
        let mut file = OpenOptions::new()
            .read(true)
            .custom_flags(flags | libc::O_NONBLOCK)
            .open(&self.path)?;
        let m = file.metadata()?;
        ensure!(
            m.is_file()
                && m.nlink() == 1
                && stamp(&m, self.claude, self.compressed).id == id
                && m.len() >= size,
            "会话日志已经替换"
        );
        file.seek(SeekFrom::Start(progress.position))?;
        let slice = file.take(size - progress.position);
        let raw: Box<dyn Read> = if self.compressed {
            let mut decoder = zstd::stream::read::Decoder::new(slice)?;
            decoder.window_log_max(27)?;
            Box::new(decoder)
        } else {
            Box::new(slice)
        };
        let name = self.path.file_name().unwrap().to_string_lossy();
        let base = name.trim_end_matches(".zst").trim_end_matches(".jsonl");
        let session = base
            .get(base.len().saturating_sub(36)..)
            .filter(|s| uuid::Uuid::parse_str(s).is_ok())
            .unwrap_or(base);
        Ok(Some(Reader {
            data: Box::new(BufReader::with_capacity(128 * 1024, raw)),
            progress,
            fallback: if self.claude {
                let parent = self
                    .path
                    .parent()
                    .filter(|d| d.ends_with("subagents"))
                    .and_then(Path::parent)
                    .and_then(Path::file_name)
                    .and_then(|s| s.to_str());
                key(&[b"claude-session", parent.unwrap_or(base).as_bytes()])
            } else {
                key(&[session.as_bytes()])
            },
        }))
    }
}

impl Reader {
    fn batch(&mut self, source: &Source, root: &Path, db: &mut Connection) -> Result<(bool, bool)> {
        let mut bytes = 0;
        let mut samples = Vec::new();
        let mut line = Vec::new();
        let mut complete = false;
        let mut partial = false;
        while bytes < BATCH && samples.len() < 1024 {
            line.clear();
            let mut n = self
                .data
                .by_ref()
                .take(MAX_LINE)
                .read_until(b'\n', &mut line)? as u64;
            if n == 0 {
                complete = true;
                break;
            }
            let whole = line.last() == Some(&b'\n');
            if !whole && n == MAX_LINE {
                n += self.data.skip_until(b'\n')? as u64;
            } else {
                if !whole {
                    complete = true;
                    // 正在追加的一行留到下一次，不能从半段 JSON 恢复。
                    if serde_json::from_slice::<serde::de::IgnoredAny>(&line).is_err() {
                        partial = true;
                        break;
                    }
                }
                let sample = if source.claude {
                    self.progress.cursor.claude(&line, root, self.fallback)
                } else {
                    self.progress.cursor.codex(&line, self.fallback)
                };
                if let Some(sample) = sample {
                    samples.push(sample)
                }
            }
            bytes += n;
        }
        if !source.compressed {
            self.progress.position += bytes;
            complete |= self.progress.position == self.progress.size;
        } else if complete && !partial {
            // 压缩帧结束时一行仍未写完，保留上一处安全断点，避免落盘半行原文。
            self.progress.position = self.progress.size;
        }
        let changed = self
            .progress
            .commit(db, &samples, complete, source.compressed)?;
        Ok((complete, changed))
    }
}

struct Job {
    source: Source,
    reader: Option<Reader>,
}
impl Job {
    fn step(&mut self, root: &Path, db: &mut Connection) -> Result<(bool, bool)> {
        if self.reader.is_none() {
            self.reader = self.source.start(db)?
        }
        match &mut self.reader {
            None => Ok((true, false)),
            Some(reader) => reader.batch(&self.source, root, db),
        }
    }
}

pub(super) fn run(
    root: &Path,
    home: &Path,
    stopping: &AtomicBool,
    mut publish: impl FnMut(),
) -> Result<()> {
    let mut db = index::open(root)?;
    let mut previous = HashMap::new();
    let mut jobs = Vec::new();
    let mut next = Instant::now();
    let mut notify = next;
    let mut dirty = false;
    while !stopping.load(Ordering::Acquire) {
        if Instant::now() >= next {
            let changes = collect(home, root, &mut previous);
            jobs.extend(changes.into_iter().map(|source| Job {
                source,
                reader: None,
            }));
            next = Instant::now() + POLL;
        }
        if dirty && (jobs.is_empty() || Instant::now() >= notify) {
            publish();
            dirty = false;
            notify = Instant::now() + Duration::from_millis(700);
        }
        let Some(mut job) = jobs.pop() else {
            thread::park_timeout(next.saturating_duration_since(Instant::now()));
            continue;
        };
        if previous.get(&job.source.path) != Some(&job.source.stamp) {
            continue;
        }
        match job.step(root, &mut db) {
            Ok((complete, changed)) => {
                dirty |= changed;
                if !complete {
                    jobs.push(job)
                }
            }
            // 日志在压缩、迁移或写入中可能暂不可读。保留已提交的汇总，变化后重试。
            Err(_) => continue,
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;

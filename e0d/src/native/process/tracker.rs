use super::darwin::{Instance, Queue, children, inspect};
use crate::db::sha;
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{
    cmp::Reverse,
    collections::{HashMap, HashSet},
    fs::{self, File, OpenOptions, TryLockError},
    io::{BufRead, BufReader, ErrorKind, Write},
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    path::{Path, PathBuf},
    process::{Child, ChildStdin},
    sync::Arc,
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};
use uuid::Uuid;

#[derive(Serialize, Deserialize)]
struct Owner {
    group: String,
    member: String,
    provider: String,
    service: Instance,
    client: Instance,
}

#[derive(Serialize, Deserialize)]
struct Link {
    parent: Instance,
    child: Instance,
}

/// 同一实例持锁到进程退出核对完成。只追加内核身份证据，不记录命令、账号或工具输入。
struct Ledger {
    path: PathBuf,
    file: File,
    digest: String,
}

fn group_dir(root: &Path, group: &str) -> Result<PathBuf> {
    ensure!(
        Path::new(group).file_name().is_some_and(|v| v == group),
        "无效的进程所属群"
    );
    let dir = root.join("native/.processes").join(group);
    ensure!(
        dir.ancestors().take(3).all(|p| !p.is_symlink()),
        "进程登记目录不能经过链接"
    );
    Ok(dir)
}

impl Ledger {
    fn begin(
        home: Option<&Path>,
        provider: &str,
        service: Instance,
        client: Instance,
    ) -> Result<Option<Self>> {
        // 只有运行时传入的 native/<提供方>/<群>/<成员> 登记跨重启证据。
        // 查询账号和模型时没有工作所属群，只回收直接持有的客户端。
        let Some(home) = home else { return Ok(None) };
        let Some(group) = home.parent() else {
            return Ok(None);
        };
        let Some(store) = group.parent() else {
            return Ok(None);
        };
        if !store.ends_with(Path::new("native").join(provider)) {
            return Ok(None);
        }
        let root = store
            .ancestors()
            .nth(2)
            .context("无法定位原生进程的数据目录")?;
        let group = group
            .file_name()
            .and_then(|v| v.to_str())
            .context("无法定位原生进程的群")?;
        let member = home
            .file_name()
            .and_then(|v| v.to_str())
            .context("缺少原生进程的成员")?;
        let dir = group_dir(root, group)?;
        fs::create_dir_all(&dir)?;
        let path = dir.join(Uuid::new_v4().to_string());
        let file = OpenOptions::new()
            .create_new(true)
            .read(true)
            .append(true)
            .mode(0o600)
            .open(&path)?;
        file.try_lock()?;
        let mut ledger = Self {
            digest: path.file_name().unwrap().to_string_lossy().into(),
            path,
            file,
        };
        ledger.append(&Owner {
            group: group.into(),
            member: member.into(),
            provider: provider.into(),
            service,
            client,
        })?;
        Ok(Some(ledger))
    }

    fn append(&mut self, row: &impl Serialize) -> Result<()> {
        let bytes = serde_json::to_string(row)?;
        let digest = sha(format!("{}{bytes}", self.digest));
        self.file
            .write_all(format!("{digest} {bytes}\n").as_bytes())?;
        self.digest = digest;
        Ok(())
    }

    fn clear(self) -> Result<()> {
        let opened = self.file.metadata()?;
        let current = self.path.symlink_metadata()?;
        ensure!(
            current.is_file()
                && current.nlink() == 1
                && current.dev() == opened.dev()
                && current.ino() == opened.ino(),
            "登记文件已更换，保留现场待核对"
        );
        fs::remove_file(self.path)?;
        Ok(())
    }

    fn decode<T: DeserializeOwned>(&mut self, line: &str) -> Result<T> {
        let (digest, bytes) = line.split_once(' ').context("原生进程记录不完整")?;
        ensure!(
            digest == sha(format!("{}{bytes}", self.digest)),
            "原生进程记录校验不符"
        );
        self.digest = digest.into();
        Ok(serde_json::from_str(bytes)?)
    }

    fn resume(path: PathBuf, group: &str) -> Result<Option<Tree>> {
        let name = path
            .file_name()
            .and_then(|v| v.to_str())
            .context("缺少原生进程登记号")?;
        Uuid::parse_str(name).context("无法确认原生进程记录归属")?;
        let file = OpenOptions::new()
            .read(true)
            .append(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(&path)?;
        let meta = file.metadata()?;
        ensure!(
            meta.is_file()
                && meta.nlink() == 1
                && meta.uid() == unsafe { libc::geteuid() }
                && meta.mode() & 0o077 == 0,
            "进程登记文件不属于本机宿主"
        );
        match file.try_lock() {
            Err(TryLockError::WouldBlock) => return Ok(None),
            Err(e) => return Err(e.into()),
            Ok(()) => {}
        }
        let mut ledger = Self {
            digest: name.into(),
            path,
            file,
        };
        let mut lines = BufReader::new(ledger.file.try_clone()?).lines();
        let owner: Owner = ledger.decode(&lines.next().context("缺少客户端归属记录")??)?;
        ensure!(
            owner.group == group
                && !owner.member.is_empty()
                && matches!(owner.provider.as_str(), "codex" | "claude")
                && owner.service.valid()
                && owner.client.valid()
                && owner.client.born_us >= owner.service.born_us
                && owner.client.pid != owner.service.pid,
            "原生客户端归属不符"
        );
        let mut known = HashSet::from([owner.client]);
        for line in lines {
            let link: Link = ledger.decode(&line?)?;
            ensure!(
                known.contains(&link.parent)
                    && link.child.valid()
                    && link.child.born_us >= link.parent.born_us
                    && link.child.pid != link.parent.pid
                    && known.insert(link.child),
                "无法确认工具所属的原生进程"
            );
        }
        let mut active = HashMap::new();
        for key in known {
            if key.live()? {
                active.insert(key.pid, key);
            }
        }
        Ok(Some(Tree {
            active,
            ledger,
            incomplete: false,
        }))
    }
}

struct Tree {
    active: HashMap<i32, Instance>,
    ledger: Ledger,
    incomplete: bool,
}
impl Tree {
    fn scan(&mut self, mut pending: Vec<Instance>, queue: Option<&Queue>) -> Result<()> {
        while let Some(parent) = pending.pop() {
            if !parent.live()? {
                if self.active.get(&parent.pid) == Some(&parent) {
                    self.active.remove(&parent.pid);
                }
                continue;
            }
            for child in children(parent)? {
                if self.active.get(&child.pid) == Some(&child) {
                    continue;
                }
                self.active.insert(child.pid, child);
                if !self.incomplete {
                    // 落盘失败也继续从内核追踪本次已确认的父子关系。
                    self.incomplete = self.ledger.append(&Link { parent, child }).is_err();
                }
                if let Some(queue) = queue {
                    queue.watch(child)?;
                }
                pending.push(child);
            }
        }
        Ok(())
    }

    fn watch(&mut self, queue: &Queue) -> Result<()> {
        while let Some(pid) = queue.next()? {
            if let Some(&parent) = self.active.get(&pid) {
                self.scan(vec![parent], Some(queue))?;
            }
        }
        self.refresh()
    }

    fn refresh(&mut self) -> Result<()> {
        self.scan(self.active.values().copied().collect(), None)
    }

    fn release(mut self, tracking: Result<()>) -> Result<()> {
        self.refresh()?;
        for (sig, grace) in [(libc::SIGTERM, 100), (libc::SIGKILL, 450)] {
            if self.active.is_empty() {
                break;
            }
            let deadline = Instant::now() + Duration::from_millis(grace);
            let mut sent = HashSet::new();
            loop {
                let mut pending: Vec<_> = self.active.values().copied().collect();
                pending.sort_by_key(|p| Reverse(p.born_us));
                for key in pending {
                    if sent.insert(key) {
                        key.signal(sig)?;
                    }
                }
                thread::sleep(Duration::from_millis(10));
                self.refresh()?;
                if self.active.is_empty() || Instant::now() >= deadline {
                    break;
                }
            }
        }
        ensure!(self.active.is_empty(), "仍有已登记的原生工具未退出");
        // 跟踪异常时仍回收已经确证的工具，保留未决登记供释放或重启时再次核对。
        tracking?;
        ensure!(!self.incomplete, "原生工具归属未能完整写入，保留登记待核对");
        self.ledger.clear()
    }
}

pub(super) struct Watcher {
    pub id: String,
    queue: Arc<Queue>,
    worker: JoinHandle<(Tree, Result<()>)>,
}
impl Watcher {
    pub fn start(pid: u32, home: Option<&Path>, provider: &str) -> Result<Option<Self>> {
        let service = inspect(std::process::id() as i32)?
            .context("无法核对宿主进程")?
            .0;
        let (client, ppid) = inspect(i32::try_from(pid)?)?.context("原生客户端已退出")?;
        ensure!(
            client.valid() && ppid == service.pid && client.born_us >= service.born_us,
            "原生客户端身份不符"
        );
        let Some(ledger) = Ledger::begin(home, provider, service, client)? else {
            return Ok(None);
        };
        let id = ledger
            .path
            .file_name()
            .unwrap()
            .to_string_lossy()
            .into_owned();
        let queue = Arc::new(Queue::new()?);
        queue.watch(client)?;
        let mut tree = Tree {
            active: HashMap::from([(client.pid, client)]),
            ledger,
            incomplete: false,
        };
        tree.scan(vec![client], Some(&queue))?;
        let watch = queue.clone();
        let worker = thread::Builder::new()
            .name("原生工具归属".into())
            .spawn(move || {
                let result = tree.watch(&watch);
                (tree, result)
            })?;
        Ok(Some(Self { id, queue, worker }))
    }

    pub fn close(
        watcher: Option<Self>,
        child: &mut Child,
        input: Option<ChildStdin>,
    ) -> Result<()> {
        drop(input);
        // 留出与原接口相同的一秒落盘时间。在此期间继续接收工具派生事件。
        let mut wait = Ok(());
        for _ in 0..50 {
            match child.try_wait() {
                Ok(Some(_)) => break,
                Ok(None) => thread::sleep(Duration::from_millis(20)),
                Err(error) => {
                    wait = Err(error.into());
                    break;
                }
            }
        }
        let Some(watcher) = watcher else { return wait };
        watcher.queue.stop()?;
        let (tree, tracked) = watcher
            .worker
            .join()
            .map_err(|_| anyhow::anyhow!("进程跟踪线程意外结束"))?;
        tree.release(tracked.and(wait))
    }
}

fn settle(root: &Path, group: &str, strict: bool) -> Result<()> {
    let dir = group_dir(root, group)?;
    if !dir.try_exists()? {
        return Ok(());
    }
    for entry in fs::read_dir(&dir)? {
        let entry = entry?;
        ensure!(entry.file_type()?.is_file(), "无法确认群的进程登记文件");
        match Ledger::resume(entry.path(), group)? {
            None => ensure!(!strict, "本群还有正在运行的原生客户端"),
            Some(tree) => tree.release(Ok(()))?,
        }
    }
    match fs::remove_dir(dir) {
        Ok(()) => Ok(()),
        Err(error)
            if error.kind() == ErrorKind::NotFound
                || (!strict && error.kind() == ErrorKind::DirectoryNotEmpty) =>
        {
            Ok(())
        }
        Err(error) => Err(error.into()),
    }
}

pub fn verify_released(root: &Path, group: &str) -> Result<()> {
    settle(root, group, true)
}

// 清单只等待本回合登记的客户端。其他任务可以继续使用同一个群。
pub(crate) fn release_client(root: &Path, group: &str, id: &str) -> Result<()> {
    Uuid::parse_str(id).context("原生进程登记号无效")?;
    let path = group_dir(root, group)?.join(id);
    if path.try_exists()? {
        Ledger::resume(path, group)?
            .context("原生客户端仍在运行")?
            .release(Ok(()))?;
    }
    Ok(())
}

pub(in crate::native) fn recover(root: &Path) -> Result<()> {
    let dir = root.join("native/.processes");
    ensure!(
        !dir.is_symlink() && !root.join("native").is_symlink(),
        "进程登记目录不能经过链接"
    );
    if !dir.try_exists()? {
        return Ok(());
    }
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let Ok(group) = entry.file_name().into_string() else {
            eprintln!("进程所属群名称待核对");
            continue;
        };
        if let Err(error) = settle(root, &group, false) {
            // 保留原记录，释放该群时还会严格核对。其他群可以独立恢复。
            eprintln!(
                "群的原生进程待核对。{}",
                crate::db::redact(&error.to_string())
            );
        }
    }
    Ok(())
}

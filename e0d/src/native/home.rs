//! 每名成员独立保管原生会话。借用的登录、配置和工具只在官方客户端运行时链接。
use anyhow::{Context, Result, ensure};
use std::{
    env,
    fs::{self, File, OpenOptions, TryLockError},
    io::ErrorKind,
    os::unix::fs::{FileExt, MetadataExt, OpenOptionsExt, PermissionsExt, symlink},
    path::{Path, PathBuf},
};

const TEMP_PREFIX: &str = ".e0-codex-";
const AUTH: &[u8] = b"e0:borrowed-auth";
pub(crate) const TOOLS: &[&str] = &[
    "AGENTS.override.md",
    "AGENTS.md",
    "rules",
    "agents",
    "skills",
    "plugins",
];

/// 第一个目录为本回合使用的官方 Codex 身份。自定义与默认身份都应隔离。
pub(crate) fn sources() -> Result<Vec<PathBuf>> {
    let user = PathBuf::from(env::var_os("HOME").context("找不到用户目录")?);
    let mut paths = vec![];
    for (key, name) in [("CODEX_HOME", ".codex"), ("CLAUDE_CONFIG_DIR", ".claude")] {
        for path in env::var_os(key)
            .map(PathBuf::from)
            .into_iter()
            .chain([user.join(name)])
        {
            ensure!(path.is_absolute(), "原生客户端配置目录必须为绝对路径");
            let actual = path.canonicalize().unwrap_or(path);
            if !paths.contains(&actual) {
                paths.push(actual);
            }
        }
    }
    Ok(paths)
}

fn private_dir(path: &Path) -> Result<PathBuf> {
    let sources = sources()?;
    ensure!(
        path.is_absolute()
            && !sources
                .iter()
                .any(|p| path.starts_with(p) || p.starts_with(path)),
        "不能使用官方客户端的原始会话目录"
    );
    let anchor = path
        .ancestors()
        .find(|p| p.exists())
        .context("无法定位成员目录")?;
    ensure!(anchor.canonicalize()? == anchor, "成员目录不能经过链接");
    fs::create_dir_all(path)?;
    ensure!(path.canonicalize()? == path, "成员目录不能经过链接");
    Ok(sources[0].clone())
}

pub(super) fn temporary(home: &Path) -> Result<tempfile::TempDir> {
    // 与正式会话在同一个拒读根内，其他同时工作的成员不能读取临时客户端的状态。
    let group = home.parent().context("缺少临时会话所属群")?;
    private_dir(group)?;
    Ok(tempfile::Builder::new()
        .prefix(TEMP_PREFIX)
        .tempdir_in(group)?)
}

fn lock(dir: &Path, create: bool) -> Result<Option<File>> {
    let file = match OpenOptions::new()
        .read(true)
        .write(true)
        .create(create)
        .truncate(false)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(dir.join("e0.lock"))
    {
        Err(e) if !create && e.kind() == ErrorKind::NotFound => return Ok(None),
        other => other?,
    };
    let meta = file.metadata()?;
    ensure!(meta.is_file() && meta.nlink() == 1, "成员目录锁无效");
    match file.try_lock() {
        Ok(()) => Ok(Some(file)),
        Err(TryLockError::WouldBlock) => Ok(None),
        Err(e) => Err(e.into()),
    }
}

pub(super) struct Home {
    pub root: PathBuf,
    lock: File,
}

impl Home {
    pub fn attach(root: &Path, isolated: bool) -> Result<Self> {
        let source = private_dir(root)?;
        fs::set_permissions(root, fs::Permissions::from_mode(0o700))?;
        let lock = lock(root, true)?.context("成员会话正在使用中")?;
        let this = Self {
            root: root.to_owned(),
            lock,
        };
        this.clear()?;
        // 不复制凭据，不迁移用户在其他目标建立的信任记录。
        for name in TOOLS.iter().copied().chain(["config.toml", "auth.json"]) {
            if isolated && name != "auth.json" {
                // 试验的账号与工作上下文分开。个人指令、钩子、外部插件可能读取其他组及判据。
                continue;
            }
            let target = source.join(name);
            let dest = root.join(name);
            ensure!(
                !dest.try_exists()?,
                "成员运行目录已有非托管的 {name}，请先核对"
            );
            if target.try_exists()? {
                if name == "auth.json" {
                    // 客户端可能原子替换链接。异常退出后仅凭此标记清理已借用的副本。
                    this.lock.write_all_at(AUTH, 0)?;
                    this.lock.sync_data()?;
                }
                symlink(&target, &dest)?;
            }
        }
        Ok(this)
    }

    pub fn bind_executor(&self, config: &Path) -> Result<()> {
        symlink(config, self.root.join("environments.toml")).context("无法绑定本回合的命令执行器")
    }

    fn clear(&self) -> Result<()> {
        let config = self.root.join("environments.toml");
        if fs::read_link(&config).is_ok_and(|p| {
            p.ends_with("environments.toml")
                && p.parent().is_some_and(|dir| {
                    dir.parent() == Some(crate::kernel::sandbox::temporary_root())
                        && dir
                            .file_name()
                            .is_some_and(|v| v.as_encoded_bytes().starts_with(b"e0-command-"))
                })
        }) {
            fs::remove_file(config)?;
        }
        let mut marker = [0u8; AUTH.len()];
        let borrowed = self.lock.metadata()?.len() == AUTH.len() as u64 && {
            self.lock.read_exact_at(&mut marker, 0)?;
            marker == AUTH
        };
        for name in ["auth.json", "config.toml"]
            .into_iter()
            .chain(TOOLS.iter().copied())
        {
            let link = self.root.join(name);
            if link.is_symlink() || (borrowed && name == "auth.json" && link.is_file()) {
                fs::remove_file(link)?;
            }
        }
        if borrowed {
            self.lock.set_len(0)?;
        }
        Ok(())
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = self.clear();
    }
}

/// 后台拿到数据根的唯一写入权后调用。仅处理自己带锁的运行目录，保留成员会话。
pub fn recover(data: &Path) -> Result<()> {
    let native = data.join("native/codex");
    if !native.try_exists()? {
        return Ok(());
    }
    private_dir(&native)?;
    for group in fs::read_dir(native)? {
        let group = group?;
        if !group.file_type()?.is_dir() {
            continue;
        }
        for entry in fs::read_dir(group.path())? {
            let entry = entry?;
            if !entry.file_type()?.is_dir() {
                continue;
            }
            let root = entry.path();
            let Some(lock) = lock(&root, false)? else {
                continue;
            };
            if entry
                .file_name()
                .as_encoded_bytes()
                .starts_with(TEMP_PREFIX.as_bytes())
            {
                fs::remove_dir_all(&root)?;
            } else {
                Home { root, lock }.clear()?;
            }
        }
    }
    Ok(())
}

use crate::db::*;
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use std::{
    fs::{self, File, OpenOptions},
    io::{BufRead, BufReader, Read, Write},
    os::unix::{
        fs::{OpenOptionsExt, PermissionsExt},
        io::AsRawFd,
        net::{UnixListener, UnixStream},
    },
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::Duration,
};

const VERSION: u64 = 1;
const LIMIT: u64 = 48 * 1024 * 1024;
pub type Handler = Arc<dyn Fn(&str, &Value) -> Result<Value> + Send + Sync>;

/// 锁随实例存在。同一用户的后续连接还必须知道这次启动的握手标识。
pub struct Owner {
    pub root: PathBuf,
    _lock: File,
}
impl Owner {
    pub fn acquire(path: &Path) -> Result<Self> {
        fs::create_dir_all(path)?;
        let root = path.canonicalize()?;
        ensure!(
            root.parent().is_some()
                && std::env::var_os("HOME").is_none_or(|h| Path::new(&h) != root),
            "不能把根目录或主目录作为数据目录"
        );
        let lock = OpenOptions::new()
            .mode(0o600)
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .custom_flags(libc::O_NOFOLLOW)
            .open(root.join("owner.lock"))?;
        lock.try_lock().context("已有宿主持有该数据目录")?;
        fs::set_permissions(&root, fs::Permissions::from_mode(0o700))?;
        Ok(Self { root, _lock: lock })
    }
}
pub struct Server {
    _owner: Owner,
    listener: UnixListener,
    info: Value,
}
fn peer_allowed(stream: &UnixStream) -> bool {
    #[cfg(target_os = "macos")]
    unsafe {
        let (mut user, mut group) = (0, 0);
        libc::getpeereid(stream.as_raw_fd(), &mut user, &mut group) == 0 && user == libc::geteuid()
    }
    #[cfg(target_os = "linux")]
    unsafe {
        let mut peer: libc::ucred = std::mem::zeroed();
        let mut len = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
        libc::getsockopt(
            stream.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_PEERCRED,
            (&mut peer as *mut libc::ucred).cast(),
            &mut len,
        ) == 0
            && peer.uid == libc::geteuid()
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    false
}
#[cfg(target_os = "macos")]
fn desktop_peer(stream: &UnixStream) -> bool {
    let mut pid: libc::pid_t = 0;
    let mut len = std::mem::size_of_val(&pid) as libc::socklen_t;
    // SAFETY: 内核只向给定长度的 pid 缓冲区写入该本地连接的对端进程号。
    let result = unsafe {
        libc::getsockopt(
            stream.as_raw_fd(),
            libc::SOL_LOCAL,
            libc::LOCAL_PEERPID,
            (&mut pid as *mut libc::pid_t).cast(),
            &mut len,
        )
    };
    result == 0 && pid > 1 && crate::supervise::is_desktop(pid)
}
#[cfg(not(target_os = "macos"))]
fn desktop_peer(_: &UnixStream) -> bool {
    false
}

pub fn send(stream: &mut UnixStream, data: &Value) -> Result<()> {
    let mut bytes = serde_json::to_vec(data)?;
    bytes.push(b'\n');
    stream.write_all(&bytes)?;
    Ok(())
}
pub fn receive(reader: &mut BufReader<UnixStream>) -> Result<Option<Value>> {
    let mut bytes = vec![];
    let n = reader.take(LIMIT + 1).read_until(b'\n', &mut bytes)?;
    if n == 0 {
        return Ok(None);
    }
    ensure!(
        n as u64 <= LIMIT && bytes.last() == Some(&b'\n'),
        "本机消息无效或过大"
    );
    Ok(Some(serde_json::from_slice(&bytes)?))
}
fn handle(mut socket: UnixStream, info: &Value, request: Handler) -> Result<()> {
    ensure!(peer_allowed(&socket), "连接不属于当前用户");
    socket.set_nonblocking(false)?;
    socket.set_read_timeout(Some(Duration::from_secs(5)))?;
    socket.set_write_timeout(Some(Duration::from_secs(30)))?;
    let mut reader = BufReader::new(socket.try_clone()?);
    let first = receive(&mut reader)?.context("未握手")?;
    if first["method"] != "hello" || first["params"] != *info {
        send(
            &mut socket,
            &json!({"id":first["id"],"error":"实例、数据目录、协议或构建不匹配"}),
        )?;
        return Ok(());
    }
    send(&mut socket, &json!({"id":first["id"],"result":info}))?;
    socket.set_read_timeout(None)?;
    while let Some(r) = receive(&mut reader)? {
        let method = field(&r, "method");
        let result = if (matches!(method, "approval.key_start" | "approval.key_finish")
            || method.starts_with("phone."))
            && !desktop_peer(&socket)
        {
            Err(anyhow::anyhow!("登记和恢复密钥必须由本机桌面发起"))
        } else {
            request(method, &r["params"])
        };
        let reply = match result {
            Ok(value) => json!({"id":r["id"],"result":value}),
            Err(e) => json!({"id":r["id"],"error":redact(&e.to_string())}),
        };
        send(&mut socket, &reply)?;
        if method == "shutdown" {
            break;
        }
    }
    Ok(())
}
impl Server {
    pub fn bind(owner: Owner, store: &Store) -> Result<Self> {
        ensure!(owner.root == store.root, "数据目录不符");
        let root = &owner.root;
        let path = root.join("e0.sock");
        if path.symlink_metadata().is_ok() {
            use std::os::unix::fs::FileTypeExt;
            ensure!(
                path.symlink_metadata()?.file_type().is_socket(),
                "套接字路径已被占用"
            );
            fs::remove_file(&path)?;
        }
        let listener = UnixListener::bind(&path).context("无法监听本机套接字")?;
        fs::set_permissions(path, fs::Permissions::from_mode(0o600))?;
        listener.set_nonblocking(true)?;
        let info = json!({"version":VERSION,"directory":root,"dataset":store.dataset,"instance":id("D"),"build":build(),"pid":std::process::id()});
        let mut tmp = tempfile::NamedTempFile::new_in(root)?;
        serde_json::to_writer(&mut tmp, &info)?;
        tmp.as_file().sync_all()?;
        tmp.persist(root.join("instance.json"))?;
        Ok(Self {
            _owner: owner,
            listener,
            info,
        })
    }
    pub fn serve(&self, stopping: Arc<AtomicBool>, request: Handler) -> Result<()> {
        while !stopping.load(Ordering::Acquire) {
            match self.listener.accept() {
                Ok((socket, _)) => {
                    let request = request.clone();
                    let info = self.info.clone();
                    thread::spawn(move || {
                        if let Err(e) = handle(socket, &info, request) {
                            eprintln!("本机连接结束。{}", redact(&e.to_string()));
                        }
                    });
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(12))
                }
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(e.into()),
            }
        }
        Ok(())
    }
}
impl Drop for Server {
    fn drop(&mut self) {
        for name in ["instance.json", "e0.sock"] {
            let _ = fs::remove_file(self._owner.root.join(name));
        }
    }
}

pub fn request(root: &Path, method: &str, params: &Value) -> Result<Value> {
    let root = root.canonicalize()?;
    let info: Value = serde_json::from_slice(&fs::read(root.join("instance.json"))?)?;
    ensure!(
        info["version"] == VERSION
            && field(&info, "directory") == root.to_str().unwrap_or_default()
            && info["build"] == build(),
        "宿主与本机程序或数据目录不匹配"
    );
    let mut socket = UnixStream::connect(root.join("e0.sock"))?;
    let mut reader = BufReader::new(socket.try_clone()?);
    send(&mut socket, &json!({"id":1,"method":"hello","params":info}))?;
    ensure!(
        receive(&mut reader)?.context("没有握手应答")?["result"] == info,
        "握手失败"
    );
    send(
        &mut socket,
        &json!({"id":2,"method":method,"params":params}),
    )?;
    let reply = receive(&mut reader)?.context("没有收到本机应答")?;
    if let Some(e) = reply["error"].as_str() {
        bail!("{e}")
    }
    Ok(reply["result"].clone())
}

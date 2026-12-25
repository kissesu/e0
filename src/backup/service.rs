// 备份与恢复的请求入口。耗时的复制和校验在后台线程进行，不占用停止和暂停。
// 数据打不开时，服务只保留这一入口，供本人选择备份。
use super::*;

pub const COMMANDS: [&str; 7] = [
    "backupStatus",
    "backupProgress",
    "createBackup",
    "exportBackup",
    "prepareRestore",
    "discardRestore",
    "switchRestore",
];
const UNOPENED: &str = "本机数据无法打开，只能从备份恢复";

type Outcome = std::result::Result<V, String>;
pub struct Vault {
    root: PathBuf,
    job: Option<(&'static str, mpsc::Receiver<Outcome>)>,
    last: V,
    // 数据打不开时的原因。此时没有可供备份的当前数据。
    broken: Option<String>,
}
impl Vault {
    pub fn new(root: &Path, broken: Option<String>) -> Self {
        Self {
            root: root.to_owned(),
            job: None,
            last: V::Null,
            broken,
        }
    }
    fn start(
        &mut self,
        kind: &'static str,
        work: impl FnOnce() -> Result<V> + Send + 'static,
    ) -> V {
        let (done, result) = mpsc::channel();
        self.last = V::Null;
        self.job = Some((kind, result));
        thread::spawn(move || {
            let _ = done.send(work().map_err(|e| e.to_string()));
        });
        self.progress()
    }
    fn settle(&mut self) {
        let Some((kind, result)) = &self.job else {
            return;
        };
        let outcome = match result.try_recv() {
            Err(mpsc::TryRecvError::Empty) => return,
            Err(mpsc::TryRecvError::Disconnected) => Err("操作异常中断，原数据不变".into()),
            Ok(outcome) => outcome,
        };
        self.last = match outcome {
            Ok(data) => json!({"kind":kind,"data":data}),
            Err(error) => json!({"kind":kind,"error":error}),
        };
        self.job = None;
    }
    fn progress(&self) -> V {
        json!({"running":self.job.as_ref().map(|(kind, _)| kind),"last":self.last})
    }
    // 返回 true 表示可以切换，由调用者关闭数据库后执行。
    pub fn call(&mut self, cmd: &str, b: &V) -> Result<(V, bool)> {
        self.settle();
        if cmd == "backupProgress" {
            return Ok((self.progress(), false));
        }
        if cmd == "backupStatus" {
            let mut view = status(&self.root)?;
            view["broken"] = json!(self.broken);
            view["progress"] = self.progress();
            return Ok((view, false));
        }
        if self.job.is_some() {
            return Err("上一项备份或恢复还没有结束".into());
        }
        let source = || {
            if self.broken.is_some() {
                return Err(UNOPENED.into());
            }
            Source::pin(&self.root)
        };
        let view = match cmd {
            "createBackup" => {
                let source = source()?;
                self.start("create", move || Ok(summary(&keep(&source, "manual")?)))
            }
            "exportBackup" => {
                let to = PathBuf::from(field(b, "path", 1024)?);
                let source = source()?;
                self.start("export", move || export(&source, &to))
            }
            "prepareRestore" => {
                let from = match b["name"].as_str() {
                    Some(name) => {
                        let list = backups(&self.root)?;
                        let found = list.iter().find(|v| v.name == name).ok_or("备份已不在")?;
                        store(&self.root).join(&found.name)
                    }
                    None => Path::new(field(b, "path", 1024)?).canonicalize()?,
                };
                let root = self.root.clone();
                self.start("restore", move || prepare(&root, &from))
            }
            "discardRestore" => {
                discard(&self.root)?;
                V::Null
            }
            "switchRestore" => {
                let next = store(&self.root).join(field(b, "name", 64)?);
                if !data_dirs(&self.root)?.contains(&next) || prepared(&next).is_none() {
                    return Err("恢复的数据已不在，请重新恢复".into());
                }
                return Ok((V::Null, true));
            }
            _ => return Err("不支持此命令".into()),
        };
        Ok((view, false))
    }
}

// 数据打不开时的服务。只接受备份与恢复，不读写业务数据。
pub fn serve(root: PathBuf, why: String) -> Result<()> {
    let _lock = lock(&root)?;
    let socket = PathBuf::from(format!("/tmp/e0-{}.sock", id()));
    let listener = UnixListener::bind(&socket)?;
    let (token, owner) = (id() + &id(), id());
    let gone = socket.clone();
    thread::spawn(move || {
        let _ = std::io::stdin().read_line(&mut String::new());
        let _ = fs::remove_file(gone);
        std::process::exit(0);
    });
    let build = hash(fs::read(env::current_exe()?)?);
    println!(
        "{}",
        json!({"path":socket,"owner":owner,"token":token,"epoch":0,"version":1,"build":build})
    );
    let mut vault = Vault::new(&root, Some(why.clone()));
    for mut s in listener.incoming().flatten() {
        let _ = s.set_read_timeout(Some(Duration::from_secs(1)));
        let _ = s.set_write_timeout(Some(Duration::from_millis(200)));
        let Ok(v) = frame(&mut s) else { continue };
        if v["token"] != token || v["version"] != 1 || v["epoch"] != 0 {
            continue;
        }
        let cmd = v["cmd"].as_str().unwrap_or_default();
        let result = if !COMMANDS.contains(&cmd) {
            Err(format!("{UNOPENED} · {why}").into())
        } else if v["owner"] != owner {
            Err(confirmation::SOURCE.into())
        } else {
            vault.call(cmd, &v["body"])
        };
        let (reply, leave) = match result {
            Ok((data, leave)) => (json!({"ok":true,"data":data}), leave),
            Err(e) => (json!({"ok":false,"error":e.to_string()}), false),
        };
        let _ = writeln!(s, "{reply}");
        if leave {
            let name = field(&v["body"], "name", 64)?;
            settle(&root, switch(&root, name));
            break;
        }
    }
    fs::remove_file(socket)?;
    Ok(())
}

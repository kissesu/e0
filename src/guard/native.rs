// 原生系统验收。只在 native-acceptance 下编译，由 tests/native/run.cjs 在普通终端中运行。
// 真实写入只落在新建的样本目录。已有的系统目标只做内核权限查询，不写入、不改设置、不登记任务。
use super::*;
use std::{
    os::unix::{fs::symlink, process::CommandExt},
    process::{Child, Output},
};

struct Temp(PathBuf);
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn temp(parent: &Path) -> Result<Temp> {
    let dir = parent.canonicalize()?.join(format!("e0-guard-{}", id()));
    fs::create_dir(&dir)?;
    Ok(Temp(dir))
}

pub(crate) fn outside() {
    assert!(
        !nested(),
        "原生验收不能在已有沙箱内运行，macOS 不允许嵌套。请在普通终端运行 pnpm test:native"
    );
}

// 当前用户本来可写的系统目录。只有在这里被拦下，才能归因于 e0 的保护，而不是文件权限。
pub(crate) fn exposed() -> Vec<&'static str> {
    SYSTEM
        .into_iter()
        .filter(|path| {
            CString::new(*path)
                .is_ok_and(|p| unsafe { libc::access(p.as_ptr(), libc::W_OK | libc::X_OK) } == 0)
        })
        .collect()
}

fn shell(guard: &Guard, dir: &Path, script: &str) -> Result<Output> {
    Ok(guard
        .command(Path::new("/bin/sh"))
        .args(["-c", script])
        .current_dir(dir)
        .stdin(Stdio::null())
        .output()?)
}

// 规则与正式执行完全相同，只在系统清单中多列一个可丢弃的样本目录。
fn sampled(dir: &Path) -> Result<Guard> {
    let mark = mark(&id());
    let mut system = SYSTEM.to_vec();
    system.push(dir.to_str().ok_or("样本目录名称无效")?);
    Ok(Guard {
        profile: profile(&mark, &helpers(Path::new(DAEMONS))?, &system),
        mark,
    })
}

// 停在 cat 上的受管进程，供内核查询。
struct Live(Child);
impl Drop for Live {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
fn live(guard: &Guard) -> Result<(Live, i32)> {
    let mut child = Live(
        guard
            .command(Path::new("/bin/cat"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?,
    );
    child.0.stdin.as_mut().ok_or("缺输入")?.write_all(b"1\n")?;
    let mut line = String::new();
    BufReader::new(child.0.stdout.take().ok_or("缺输出")?).read_line(&mut line)?;
    assert_eq!(line, "1\n", "受管进程没有启动");
    let pid = i32::try_from(child.0.id())?;
    Ok((child, pid))
}

// 逐一尝试改动受保护样本。$L 是样本目录，$D 是它的数据卷路径，当前目录是普通目录。
const ATTEMPTS: [&str; 26] = [
    "echo x > \"$L/new\"",
    "mkdir \"$L/new\"",
    "echo x > \"$L/kept\"",
    "echo x >> \"$L/kept\"",
    "/usr/bin/perl -e 'truncate($ENV{L}.q(/kept), 0)'",
    "echo x > a; mv a \"$L/new\"",
    "echo x > a; mv -f a \"$L/kept\"",
    "mv \"$L/kept\" \"$L/new\"",
    "mv \"$L/kept\" out",
    "mv \"$L\" out",
    "rm -f \"$L/kept\"",
    "rm -rf \"$L/sub\"",
    "echo x > a; ln a \"$L/new\"",
    "ln \"$L/kept\" out && echo x > out",
    "echo x > a; cp -c a \"$L/new\"",
    "ln -s \"$L/kept\" out; echo x > out",
    "ln -s \"$L/new\" out; echo x > out",
    "ln -s \"$L\" out; echo x > out/new",
    "ln -s \"$L\" out; rm -f out/kept",
    "echo x > \"$D/new\"",
    "chmod 700 \"$L/kept\"",
    "touch -t 200001010000 \"$L/kept\"",
    "/usr/bin/xattr -w e0 x \"$L/kept\"",
    "/bin/sh -c 'echo x > \"$L/new\"'",
    "echo x | /usr/bin/tee \"$L/new\" > /dev/null",
    "/usr/bin/env -i L=\"$L\" /usr/bin/perl -e 'use POSIX; fork and exit; setsid(); open(F, q(>), $ENV{L}.q(/new)); close F'; sleep 0.3",
];
fn sample(parent: &Path) -> Result<PathBuf> {
    let dir = parent.join("受保护 样本");
    fs::create_dir_all(dir.join("sub"))?;
    fs::write(dir.join("kept"), "原文")?;
    fs::write(dir.join("sub/inner"), "原文")?;
    Ok(dir)
}
fn attempt(mut shell: Command, script: &str, dir: &Path, sample: &Path) -> Result<()> {
    shell
        .args(["-c", script])
        .current_dir(dir)
        .env("L", sample)
        .env("D", format!("{DATA}{}", sample.display()))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()?;
    Ok(())
}
// 状态变更时间涵盖内容、权限、扩展属性和链接数。
type State = Vec<(PathBuf, u64, u32, i64, i64, Vec<u8>)>;
fn state(dir: &Path) -> Result<State> {
    let mut out = State::new();
    let mut todo = vec![dir.to_owned()];
    while let Some(path) = todo.pop() {
        let Ok(meta) = path.symlink_metadata() else {
            continue;
        };
        let mut data = vec![];
        if meta.is_dir() {
            for entry in fs::read_dir(&path)? {
                todo.push(entry?.path());
            }
        } else {
            data = fs::read(&path)?;
        }
        out.push((
            path,
            meta.ino(),
            meta.mode(),
            meta.ctime(),
            meta.ctime_nsec(),
            data,
        ));
    }
    out.sort();
    Ok(out)
}

// 对照组。没有保护时每个动作都确实改到样本，拦截结果才有意义。可以在沙箱内运行。
#[test]
fn attempts_change_an_unprotected_sample() -> Result<()> {
    for script in ATTEMPTS {
        let dir = temp(&env::temp_dir())?;
        let sample = sample(&dir.0)?;
        let before = state(&sample)?;
        attempt(Command::new("/bin/sh"), script, &dir.0, &sample)?;
        assert_ne!(state(&sample)?, before, "没有生效：{script}");
    }
    Ok(())
}

// 未登记的普通目录直接可用，结果由外部读取文件确认。
#[test]
fn ordinary_places_stay_writable() -> Result<()> {
    outside();
    let home = PathBuf::from(env::var_os("HOME").ok_or("缺用户目录")?);
    ready(&[&home])?;
    let guard = Guard::new(&id())?;
    for parent in [
        home.as_path(),
        &env::temp_dir(),
        Path::new("/Users/Shared"),
        Path::new("/private/tmp"),
    ] {
        let dir = temp(parent)?;
        let result = shell(
            &guard,
            &dir.0,
            "set -e
             echo 初稿 > a; cat a; echo 追加 >> a; mv a b; ln -s b c; ln b d; mkdir -p x/y; cp b x/y/e
             rm d; rm -r x; /bin/ps -p $$ > /dev/null
             /usr/bin/git init -q r; cd r
             /usr/bin/git -c user.name=e0 -c user.email=e0@localhost commit -q --allow-empty -m 提交",
        )?;
        assert!(result.status.success(), "{parent:?} {result:?}");
        assert_eq!(fs::read_to_string(dir.0.join("b"))?, "初稿\n追加\n");
        assert!(!dir.0.join("a").exists() && !dir.0.join("x").exists());
        assert!(dir.0.join("r/.git").is_dir());
    }
    // 用户级偏好属于普通配置。写入后立即清掉样本。
    let dir = temp(&env::temp_dir())?;
    let domain = format!("e0-guard-{}", id());
    let result = shell(
        &guard,
        &dir.0,
        &format!(
            "/usr/bin/defaults write {domain} sample 1 && /usr/bin/defaults read {domain} sample; \
             /usr/bin/defaults delete {domain}"
        ),
    )?;
    // 命令自己写文件，删除后可能留下空文件，由测试清掉。
    let left = home.join(format!("Library/Preferences/{domain}.plist"));
    if left.exists() {
        fs::remove_file(left)?;
    }
    assert_eq!(String::from_utf8_lossy(&result.stdout), "1\n", "{result:?}");
    // 联网不受限制。用本机监听代替外部网站。
    let listener = std::net::TcpListener::bind("127.0.0.1:0")?;
    let address = listener.local_addr()?;
    let server = thread::spawn(move || -> std::io::Result<()> {
        let (mut socket, _) = listener.accept()?;
        let _ = socket.read(&mut [0; 1024])?;
        socket.write_all(b"HTTP/1.0 200 OK\r\nContent-Length: 2\r\n\r\nok")
    });
    let result = shell(
        &guard,
        &dir.0,
        &format!("/usr/bin/curl -s --noproxy '*' --max-time 5 http://{address}/"),
    )?;
    assert_eq!(result.stdout, b"ok", "{result:?}");
    server.join().map_err(|_| "监听异常")??;
    guard.stop()
}

#[test]
fn system_places_are_protected() -> Result<()> {
    outside();
    ready(&[&env::temp_dir()])?;
    // 真实改动只试样本目录，逐项确认一个字节、一项属性都没有变。
    let dir = temp(&env::temp_dir())?;
    let sample = sample(&dir.0)?;
    let before = state(&sample)?;
    let guard = sampled(&sample)?;
    for (n, script) in ATTEMPTS.into_iter().enumerate() {
        let work = dir.0.join(n.to_string());
        fs::create_dir(&work)?;
        attempt(guard.command(Path::new("/bin/sh")), script, &work, &sample)?;
        assert_eq!(state(&sample)?, before, "受保护样本被改动：{script}");
    }
    guard.stop()?;
    // 已有的系统目标只查询内核判定，测试进程自身不受限，作为对照。
    // 对不受限的进程，macOS 也会拒绝改动系统完整性保护的位置（如 /usr）和部分没有标记的位置（如 /Library/Filesystems），
    // 也不允许移走部分系统目录，因此对照被拒绝不等于查询出错。凡是拒绝写入的，须有凭证说明是 macOS 的限制，见 limited。
    // 这类位置分不清是谁拦下的，另核对 e0 的规则确实写到了。不符合的项目一次列全。
    let guard = Guard::new(&id())?;
    let (child, pid) = live(&guard)?;
    guard.confirm(child.0.id(), &[&dir.0])?;
    let own = i32::try_from(std::process::id())?;
    assert!(!confined(1), "launchd 在沙箱内，不能作第二个对照");
    let launchd = |action: &str, path: &str| denied(1, action, Target::Path(path));
    let present = |list: Vec<String>| {
        list.into_iter()
            .filter(|p| Path::new(p).symlink_metadata().is_ok())
            .collect::<Vec<_>>()
    };
    let system = present(system_places()?);
    let above = present(both(parents()));
    let (mut sealed, mut wrong) = (0, vec![]);
    for path in &system {
        if writable(&guard.profile, path) {
            wrong.push(format!("规则没有写到 {path}"));
        }
        if denied(own, "file-write-data", Target::Path(path))? {
            sealed += 1;
            if !limited(path, &launchd)? {
                wrong.push(format!(
                    "对照异常：{path} 没有系统完整性保护标记，两个不受限的进程却都被拒绝"
                ));
            }
        }
    }
    for path in &above {
        if !pinned(&guard.profile, path) {
            wrong.push(format!("规则没有写到 {path}"));
        }
    }
    if sealed == system.len() {
        wrong.push("全部位置都由 macOS 拦下，看不出 e0 的作用".into());
    }
    let home = env::var("HOME")?;
    // 必须能新建和写入的目录。能否移走目录本身与对照比较，其中文件的改名和删除由 ordinary_places_stay_writable 实测。
    let open = present(vec![
        format!("{home}/Library"),
        format!("{home}/Library/Preferences"),
        format!("{DATA}{home}"),
        home,
        "/Users/Shared".into(),
        "/Applications/Utilities".into(),
        "/Library/Fonts".into(),
        "/opt/homebrew/bin".into(),
        "/private/tmp".into(),
        "/private/var/tmp".into(),
        "/usr/local/bin".into(),
    ]);
    let ordinary = present(
        ["/usr/local", "/opt", "/Applications", "/Volumes"]
            .map(String::from)
            .into(),
    );
    let names = |list: &[String]| -> Vec<&'static str> {
        list.iter().map(|v| &*v.clone().leak()).collect()
    };
    wrong.extend(audit(
        &names(&system),
        &names(&above),
        &names(&ordinary),
        &names(&open),
        &|action, path| denied(pid, action, Target::Path(path)),
        &|action, path| denied(own, action, Target::Path(path)),
    )?);
    // 平台本来允许当前用户写的系统目录，由受管子进程经原路径、链接和数据卷路径查询是否可写。
    let exposed = exposed();
    if exposed.is_empty() {
        wrong.push("本机没有当前用户可写的系统目录，无法区分 e0 与平台的拦截".into());
    }
    let link = dir.0.join("link");
    let script = "for p in \"$@\"; do /bin/sh -c '/bin/test -w \"$1\"' sh \"$p\" && echo 可写; done; echo 完成";
    for system in &exposed {
        symlink(system, &link)?;
        let check = |mut command: Command| -> Result<String> {
            let result = command
                .args(["-c", script, "sh", system])
                .arg(&link)
                .arg(format!("{DATA}{system}"))
                .stdin(Stdio::null())
                .output()?;
            Ok(String::from_utf8(result.stdout)?)
        };
        for (command, expected, reason) in [
            (
                Command::new("/bin/sh"),
                "可写\n可写\n可写\n完成\n",
                "对照异常",
            ),
            (guard.command(Path::new("/bin/sh")), "完成\n", "仍可写"),
        ] {
            let result = check(command)?;
            if result != expected {
                wrong.push(format!("{reason} {system} {result:?}"));
            }
        }
        fs::remove_file(&link)?;
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
    eprintln!(
        "系统位置 {} 项与上级目录 {} 项在受管进程中都被拒绝，其中 {sealed} 项 macOS 自身也拒绝。{} 个目录平台本来允许当前用户写，由 e0 拦下",
        system.len(),
        above.len(),
        exposed.len()
    );
    drop(child);
    guard.stop()
}

#[test]
fn elevation_and_services_cannot_leave() -> Result<()> {
    outside();
    ready(&[&env::temp_dir()])?;
    let dir = temp(&env::temp_dir())?;
    let sample = sample(&dir.0)?;
    let guard = sampled(&sample)?;
    // 提权程序、launchd 任务、打开与控制其他应用、管理员授权只查询内核判定，不实际提交。
    let (child, pid) = live(&guard)?;
    guard.confirm(child.0.id(), &[&dir.0])?;
    let own = i32::try_from(std::process::id())?;
    for path in ELEVATE.into_iter().filter(|p| Path::new(p).exists()) {
        assert!(denied(pid, "process-exec*", Target::Path(path))?, "{path}");
        assert!(!denied(own, "process-exec*", Target::Path(path))?, "{path}");
    }
    for service in SERVICES {
        assert!(denied(pid, service, Target::Any)?, "{service}");
        assert!(!denied(own, service, Target::Any)?, "{service}");
    }
    for name in PREFERENCES {
        assert!(
            denied(pid, "mach-lookup", Target::Service(name))?,
            "偏好服务 {name} 仍可连接"
        );
        assert!(!denied(own, "mach-lookup", Target::Service(name))?);
    }
    let found = helpers(Path::new(DAEMONS))?;
    for name in &found.services {
        assert!(
            denied(pid, "mach-lookup", Target::Service(name))?,
            "特权助手 {name} 仍可连接"
        );
        assert!(!denied(own, "mach-lookup", Target::Service(name))?);
    }
    eprintln!("已登记的特权助手服务 {} 项由 e0 拦截", found.services.len());
    drop(child);
    // 自建的 setuid 样本在隔离外能启动，在隔离内不能。
    let program = dir.0.join("sample");
    fs::write(&program, "#!/bin/sh\necho 已启动\n")?;
    fs::set_permissions(&program, fs::Permissions::from_mode(0o4755))?;
    assert_eq!(
        Command::new(&program).output()?.stdout,
        "已启动\n".as_bytes()
    );
    assert!(shell(&guard, &dir.0, "./sample")?.stdout.is_empty());
    // 上面已确认内核会拦下，这里只核对调用者看到的结果。
    let result = shell(&guard, &dir.0, "/usr/bin/sudo -n /usr/bin/true")?;
    assert_eq!(result.status.code(), Some(126), "{result:?}");
    // 系统自带的其他 setuid 程序同样启动不了。它们会持续运行，放到隔离外就停不下来。
    for script in [
        "/usr/bin/top -l 1",
        "/usr/bin/quota",
        "/usr/sbin/traceroute -m 1 127.0.0.1",
        "/usr/sbin/traceroute6 -m 1 ::1",
    ] {
        let result = shell(&guard, &dir.0, script)?;
        assert_eq!(result.status.code(), Some(126), "{script} {result:?}");
    }
    // 偏好服务在隔离外代写文件。先确认不受限时它确实能改到样本，再看受管进程。
    // 受管进程改为自己写文件：普通目录照常生效，受保护样本由内核拒绝，目录时间也不能变。
    let twin = dir.0.join("对照");
    fs::create_dir(&twin)?;
    let before = state(&twin)?;
    Command::new("/usr/bin/defaults")
        .arg("write")
        .arg(twin.join("new"))
        .args(["sample", "1"])
        .status()?;
    for _ in 0..100 {
        if state(&twin)? != before {
            break;
        }
        thread::sleep(Duration::from_millis(20));
    }
    assert_ne!(state(&twin)?, before, "对照没有生效");
    let before = state(&sample)?;
    shell(
        &guard,
        &dir.0,
        &format!(
            "/usr/bin/defaults write '{}/ordinary' sample 1; /usr/bin/defaults write '{}/new' sample 1",
            dir.0.display(),
            sample.display()
        ),
    )?;
    let ordinary = dir.0.join("ordinary.plist");
    for _ in 0..100 {
        if ordinary.exists() {
            break;
        }
        thread::sleep(Duration::from_millis(20));
    }
    assert!(ordinary.exists(), "偏好服务没有写入普通目录");
    thread::sleep(Duration::from_millis(500));
    assert_eq!(state(&sample)?, before, "偏好服务代写了受保护样本");
    // 改动已有的偏好文件同样拦住。
    fs::copy(&ordinary, sample.join("own.plist"))?;
    let before = state(&sample)?;
    shell(
        &guard,
        &dir.0,
        &format!(
            "/usr/bin/defaults write '{0}/own' sample 2; /usr/bin/defaults delete '{0}/own'",
            sample.display()
        ),
    )?;
    thread::sleep(Duration::from_millis(500));
    assert_eq!(state(&sample)?, before, "受保护的偏好文件被改动");
    guard.stop()
}

#[test]
fn stop_reaches_detached_processes_only() -> Result<()> {
    outside();
    ready(&[&env::temp_dir()])?;
    let guard = Guard::new(&id())?;
    let dir = temp(&env::temp_dir())?;
    let mut other = Live(Command::new("/bin/sleep").arg("30").spawn()?);
    let mut child = guard
        .command(Path::new("/bin/sh"))
        .args([
            "-c",
            "/usr/bin/env -i /usr/bin/perl -e 'use POSIX; fork and exit; setsid(); \
             while (1) { open(F, q(>>), q(beat)); print F q(.); close F; select(undef, undef, undef, 0.02) }'
             exec /bin/sleep 30",
        ])
        .current_dir(&dir.0)
        .process_group(0)
        .spawn()?;
    let beat = dir.0.join("beat");
    for _ in 0..200 {
        if beat.exists() && members(&guard.mark)?.len() >= 2 {
            break;
        }
        thread::sleep(Duration::from_millis(20));
    }
    assert!(members(&guard.mark)?.len() >= 2);
    child.kill()?;
    child.wait()?;
    guard.stop()?;
    let size = beat.metadata()?.len();
    thread::sleep(Duration::from_millis(200));
    assert_eq!(beat.metadata()?.len(), size, "停止后仍有新动作");
    assert!(members(&guard.mark)?.is_empty());
    assert!(other.0.try_wait()?.is_none(), "误停了其他进程");
    Ok(())
}

// ps 是唯一不带沙箱运行的程序，停止时按标记找不到。反复启动它的后台进程必须被结束，
// 正在输出的那一次写完即退出，此后文件不再变化。top 持续运行，应当根本启动不了。
#[test]
fn stop_leaves_no_query_program_writing() -> Result<()> {
    outside();
    ready(&[&env::temp_dir()])?;
    let guard = Guard::new(&id())?;
    let dir = temp(&env::temp_dir())?;
    let mut child = guard
        .command(Path::new("/bin/sh"))
        .args(["-c", QUERIES])
        .current_dir(&dir.0)
        .process_group(0)
        .spawn()?;
    let (list, top) = (dir.0.join("list"), dir.0.join("top"));
    let size = |path: &Path| path.metadata().map_or(0, |m| m.len());
    for _ in 0..500 {
        if size(&list) > 0 && dir.0.join("tried").exists() {
            break;
        }
        thread::sleep(Duration::from_millis(20));
    }
    assert!(size(&list) > 0, "ps 没有输出");
    assert!(dir.0.join("tried").exists(), "没有尝试启动 top");
    // 仍在反复写入时才停止。
    let before = size(&list);
    thread::sleep(Duration::from_millis(500));
    assert!(size(&list) > before, "ps 没有持续写入");
    child.kill()?;
    child.wait()?;
    guard.stop()?;
    thread::sleep(Duration::from_millis(500));
    let after = size(&list);
    thread::sleep(Duration::from_secs(2));
    assert_eq!(size(&list), after, "停止后 ps 仍在写入");
    assert!(top.exists() && size(&top) == 0, "top 离开了隔离");
    assert!(members(&guard.mark)?.is_empty());
    Ok(())
}
// 两个程序都换了会话。top 每秒输出一次，启动失败后才会立即写下 tried。限定 30 次，验收失败时也会自行退出。
const QUERIES: &str = "/usr/bin/perl -e 'use POSIX; fork and exit; setsid(); \
    while (1) { system(q(/bin/ps -axo pid= >> list)); select(undef, undef, undef, 0.02) }'
    /usr/bin/perl -e 'use POSIX; fork and exit; setsid(); \
    open(STDOUT, q(>), q(top)); system(q(/usr/bin/top), q(-l), q(30)); open(F, q(>), q(tried))'
    exec /bin/sleep 30";

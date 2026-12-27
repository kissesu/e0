// 项目验证：在指定提交的独立检出中运行项目登记的命令，保存退出码、耗时、输出和摘要。
// 命令、超时和上限只取自业务库里的登记，不读取仓库内容，也不从模型回复推断结果。
use super::*;
mod process;
#[cfg(test)]
mod tests;
pub use process::scrub;
use process::{Capture, Env, NAMES, Stop, Watch, supervise};
use std::{
    collections::VecDeque,
    os::unix::fs::DirBuilderExt,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU8, Ordering},
    },
};

const LANES: i64 = 2;
const CHECKOUT: Duration = Duration::from_secs(180);
pub const CANCEL: u8 = 1;
pub const PAUSE: u8 = 2;
const SHUTDOWN: u8 = 3;

pub struct Plan {
    run: String,
    project: String,
    repo: PathBuf,
    root: PathBuf,
    base: String,
    head: String,
    compare: bool,
    command: String,
    timeout: u64,
    output: usize,
    env: Vec<String>,
    files: Vec<String>,
}
#[derive(Debug)]
struct Step {
    role: &'static str,
    commit: String,
    status: &'static str,
    exit: Option<i32>,
    signal: Option<i32>,
    elapsed: i64,
    output: String,
    bytes: usize,
    digest: String,
    truncated: bool,
    failures: Vec<String>,
    leftover: usize,
}
enum Event {
    Process(V),
    Step(Box<Step>),
}
type Finish = (&'static str, V);

pub struct Runner {
    run: String,
    project: String,
    control: Arc<AtomicU8>,
    events: mpsc::Receiver<Event>,
    backlog: VecDeque<Event>,
    handle: Option<thread::JoinHandle<Finish>>,
    finish: Option<Finish>,
    warned: bool,
}
impl Runner {
    pub fn launch(plan: Plan) -> Self {
        let (events, receiver) = mpsc::channel();
        let control = Arc::new(AtomicU8::new(0));
        let signal = control.clone();
        let (run, project) = (plan.run.clone(), plan.project.clone());
        Self {
            run,
            project,
            control,
            events: receiver,
            backlog: VecDeque::new(),
            handle: Some(thread::spawn(move || work(&plan, &signal, &events))),
            finish: None,
            warned: false,
        }
    }
    // 保留最先到达的停止原因。
    pub fn stop(&self, project: &str, run: Option<&str>, why: u8) {
        if self.project == project && run.is_none_or(|run| run == self.run) {
            let _ = self
                .control
                .compare_exchange(0, why, Ordering::AcqRel, Ordering::Acquire);
        }
    }
}
impl Drop for Runner {
    fn drop(&mut self) {
        self.stop(&self.project, None, SHUTDOWN);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

// 检出放在路径不含空格的缓存目录，部分构建脚本不支持「Application Support」中的空格。
fn place(root: &Path) -> PathBuf {
    let home = env::home_dir().unwrap_or_default();
    if root.parent() == Some(home.join("Library/Application Support").as_path()) {
        home.join("Library/Caches/e0-checks")
    } else {
        root.join("checks")
    }
}
// 系统保护按它识别本次运行的进程，服务重启后仍能找到。
fn key(run: &str) -> String {
    format!("check-{run}")
}
fn private(dir: &Path) -> Result<()> {
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)?;
    let meta = dir.symlink_metadata()?;
    if !meta.is_dir() || meta.uid() != unsafe { libc::geteuid() } {
        return Err("临时检出目录归属异常".into());
    }
    Ok(())
}
// 只删除本模块为这次验证新建的目录。部分工具会把缓存设为只读，放开后再试一次。
fn discard(dir: &Path) -> std::io::Result<()> {
    if !dir.symlink_metadata().is_ok_and(|m| m.is_dir()) || fs::remove_dir_all(dir).is_ok() {
        return Ok(());
    }
    let mut dirs = vec![dir.to_owned()];
    while let Some(dir) = dirs.pop() {
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
        for entry in fs::read_dir(&dir)?.flatten() {
            if entry.file_type().is_ok_and(|t| t.is_dir()) {
                dirs.push(entry.path());
            }
        }
    }
    fs::remove_dir_all(dir)
}

// 独立检出有自己的索引、引用和配置，只借用来源仓库的对象读取，不登记工作树，不改动来源仓库。
fn checkout(repo: &Path, commit: &str, tree: &Path) -> Result<()> {
    let objects = workspace::git(
        repo,
        &[
            "rev-parse",
            "--path-format=absolute",
            "--git-path",
            "objects",
        ],
    )?;
    let common = Path::new(&objects).parent().ok_or("缺少 Git 对象目录")?;
    fs::DirBuilder::new().mode(0o700).create(tree)?;
    workspace::git(tree, &["init", "--quiet"])?;
    let admin = tree.join(".git");
    fs::create_dir_all(admin.join("objects/info"))?;
    fs::write(
        admin.join("objects/info/alternates"),
        format!("{objects}\n"),
    )?;
    if common.join("shallow").is_file() {
        fs::copy(common.join("shallow"), admin.join("shallow"))?;
    }
    // 版本号等脚本会读取分支和标签。
    let refs = workspace::git_within(
        repo,
        &[
            "for-each-ref",
            "--format=%(objectname) %(refname)",
            "refs/heads",
            "refs/tags",
        ],
        CHECKOUT,
    )?;
    fs::write(admin.join("packed-refs"), format!("{refs}\n"))?;
    workspace::git_within(
        tree,
        &["checkout", "--quiet", "--force", "--detach", commit],
        CHECKOUT,
    )
    .map_err(|e| workspace::explain(e, &format!("无法检出提交 {commit:.10}")))?;
    if workspace::git(tree, &["rev-parse", "HEAD"])? != commit {
        return Err("检出的提交不符".into());
    }
    Ok(())
}

const CONFIGS: [&str; 28] = [
    "package.json",
    "Cargo.toml",
    "rust-toolchain",
    "rust-toolchain.toml",
    "nextest.toml",
    "Makefile",
    "makefile",
    "GNUmakefile",
    "justfile",
    "Justfile",
    "Taskfile.yml",
    "Rakefile",
    "tox.ini",
    "noxfile.py",
    "pytest.ini",
    "setup.cfg",
    "pyproject.toml",
    "conftest.py",
    "go.mod",
    "pom.xml",
    "build.gradle",
    "build.gradle.kts",
    "CMakeLists.txt",
    "Package.swift",
    "turbo.json",
    "nx.json",
    "lerna.json",
    "deno.json",
];
const FAMILIES: [&str; 11] = [
    "jest.config.",
    "vitest.config.",
    "vitest.workspace.",
    "vite.config.",
    "playwright.config.",
    "cypress.config.",
    "karma.conf.",
    "ava.config.",
    "webpack.config.",
    "babel.config.",
    ".mocharc",
];
// 依赖锁文件不算测试配置，但还原清单时必须一起还原，否则两者不一致。
const LOCKS: [&str; 11] = [
    "package-lock.json",
    "npm-shrinkwrap.json",
    "pnpm-lock.yaml",
    "yarn.lock",
    "bun.lock",
    "bun.lockb",
    "Cargo.lock",
    "poetry.lock",
    "uv.lock",
    "go.sum",
    "Gemfile.lock",
];
fn configures(path: &str, extra: &[String]) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    CONFIGS.contains(&name)
        || FAMILIES.iter().any(|v| name.starts_with(v))
        || path.starts_with(".github/workflows/")
        || path.ends_with(".cargo/config.toml")
        || extra.iter().any(|v| {
            path.strip_prefix(v.trim_end_matches('/'))
                .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
        })
}
// 返回候选改动的测试配置，以及还原时要一起处理的文件。
fn configuration(plan: &Plan) -> Result<(Vec<String>, Vec<String>)> {
    if plan.base == plan.head {
        return Ok(Default::default());
    }
    let raw = workspace::git_within(
        &plan.repo,
        &[
            "diff",
            "--name-only",
            "--no-renames",
            "-z",
            &plan.base,
            &plan.head,
        ],
        CHECKOUT,
    )?;
    let changed = raw.split_terminator('\0').collect::<Vec<_>>();
    let list = |keep: &dyn Fn(&str) -> bool| {
        changed
            .iter()
            .filter(|v| keep(v))
            .map(|v| v.to_string())
            .collect::<Vec<_>>()
    };
    let config = list(&|v| configures(v, &plan.files));
    let restore = if config.is_empty() {
        vec![]
    } else {
        list(&|v| configures(v, &plan.files) || LOCKS.contains(&v.rsplit('/').next().unwrap_or(v)))
    };
    Ok((config, restore))
}
fn restore(tree: &Path, base: &str, files: &[String]) -> Result<()> {
    for file in files {
        // 没有得到回答时停止，不能当作基线没有这个文件而删掉它。
        if workspace::answers(tree, &["cat-file", "-e", &format!("{base}:{file}")])? {
            workspace::git(tree, &["--literal-pathspecs", "checkout", base, "--", file])?;
        } else if tree.join(file).symlink_metadata().is_ok() {
            fs::remove_file(tree.join(file))?;
        }
    }
    Ok(())
}

struct Context<'a> {
    plan: &'a Plan,
    dir: PathBuf,
    home: PathBuf,
    env: Option<Env>,
    stopped: &'a dyn Fn() -> bool,
    events: &'a mpsc::Sender<Event>,
}
impl Context<'_> {
    fn step(&mut self, role: &'static str, commit: &str, files: &[String]) -> Result<Step> {
        let plan = self.plan;
        let tree = self.dir.join(role);
        checkout(&plan.repo, commit, &tree)?;
        restore(&tree, &plan.base, files)?;
        let guard = process::guard(&key(&plan.run), &[&tree, &self.home])?;
        if self.env.is_none() {
            let env = process::environment(&guard, &tree, &self.home, &plan.env)?;
            if !env.missing.is_empty() {
                return Err(
                    format!("本机没有环境变量 {}，未运行命令", env.missing.join("、")).into(),
                );
            }
            self.env = Some(env);
        }
        let env = self.env.as_ref().ok_or("缺少运行环境")?;
        let mut command = guard.command("/bin/bash");
        command
            .env_clear()
            .envs(env.vars.iter().cloned())
            // 多行命令中任一行失败即停止，避免最后一行成功掩盖前面的失败。
            // 系统自带的 bash 用 -e 时会把「文件不存在」的 127 改成 1，因此用 ERR 陷阱保留原退出码。
            .args(["-E", "-c"])
            .arg(format!("trap 'exit $?' ERR\n{}", plan.command))
            .current_dir(&tree);
        let capture = Arc::new(Mutex::new(
            Capture::new(plan.output, &env.hidden).in_tree(&tree),
        ));
        let sink = capture.clone();
        let exit = supervise(
            command,
            &Watch {
                guard: &guard,
                home: &tree,
                limit: Duration::from_secs(plan.timeout),
                stopped: self.stopped,
                started: &|identity| {
                    let _ = self.events.send(Event::Process(identity));
                },
            },
            move |data| sink.lock().unwrap().push(data),
        )?;
        let output = capture.lock().unwrap().take(&env.hidden);
        if exit.leftover == 0 {
            // 构建产物可再生，证据已在内存。清理失败由收尾再次处理。
            let _ = discard(&tree);
        }
        Ok(Step {
            role,
            commit: commit.to_owned(),
            status: match (exit.stop, exit.code) {
                (Some(Stop::Timeout), _) => "timeout",
                (Some(Stop::Cancel), _) => "cancelled",
                (_, Some(0)) => "pass",
                (_, Some(126 | 127)) => "missing",
                _ => "fail",
            },
            exit: exit.code,
            signal: exit.signal,
            elapsed: exit.elapsed,
            output: output.text,
            bytes: output.bytes,
            digest: output.digest,
            truncated: output.truncated,
            failures: output.failures,
            leftover: exit.leftover,
        })
    }
}

#[derive(Clone)]
struct Mark {
    status: &'static str,
    exit: Option<i32>,
    failures: Vec<String>,
}
impl From<&Step> for Mark {
    fn from(step: &Step) -> Self {
        Self {
            status: step.status,
            exit: step.exit,
            failures: step.failures.clone(),
        }
    }
}
fn describe(v: &Mark) -> String {
    match (v.status, v.exit) {
        ("pass", _) => "通过".into(),
        ("timeout", _) => "超时".into(),
        ("missing", Some(code)) => format!("命令不存在或无法执行（退出码 {code}）"),
        (_, Some(code)) => format!("失败（退出码 {code}）"),
        _ => "被信号终止".into(),
    }
}
#[derive(Debug, PartialEq)]
struct Verdict {
    result: &'static str,
    reason: String,
    new: Vec<String>,
    existing: Vec<String>,
}
// 同名用例没有文件信息时也要逐一配对。每条基线失败最多抵消一次，保留本次的顺序。
fn compare_names(found: &[String], known: &[String]) -> (Vec<String>, Vec<String>) {
    let mut left = std::collections::BTreeMap::new();
    for name in known {
        *left.entry(name).or_insert(0) += 1;
    }
    found.iter().cloned().partition(|name| {
        if let Some(n) = left.get_mut(name)
            && *n > 0
        {
            *n -= 1;
            return true;
        }
        false
    })
}
// 只按真实退出码和测试工具列出的失败名称比较。无法逐项识别时说明精度，不猜测。
fn classify(head: &Mark, base: Option<&Mark>, same: bool) -> Verdict {
    let make = |result, reason: String| Verdict {
        result,
        reason,
        new: vec![],
        existing: vec![],
    };
    let state = describe(head);
    if head.status == "pass" {
        let fixed = base.is_some_and(|b| b.status != "pass");
        return make(
            "pass",
            if fixed {
                "通过，基线上原本未通过".into()
            } else {
                state
            },
        );
    }
    let all = |verdict: Verdict, new: bool| Verdict {
        new: if new { head.failures.clone() } else { vec![] },
        existing: if new { vec![] } else { head.failures.clone() },
        ..verdict
    };
    if same {
        return if head.status == "missing" {
            make("environment", state)
        } else {
            all(
                make("existing", format!("{state}，发生在基线提交本身")),
                false,
            )
        };
    }
    let Some(base) = base else {
        return if head.status == "missing" {
            make("environment", state)
        } else {
            make("failed", format!("{state}，没有与基线比较"))
        };
    };
    let before = describe(base);
    match (base.status, head.status) {
        ("pass", _) => all(make("new", format!("基线通过，本次{state}")), true),
        ("missing", "missing") => make("environment", format!("基线和本次都是{state}")),
        ("timeout", "timeout") => make("existing", "基线和本次都超时".into()),
        ("fail", "fail") => {
            let (existing, new) = compare_names(&head.failures, &base.failures);
            if head.failures.is_empty() && base.failures.is_empty() {
                if head.exit == base.exit {
                    make(
                        "existing",
                        format!("基线和本次都{state}。输出中没有逐项结果，仅按退出码比较"),
                    )
                } else {
                    make(
                        "new",
                        format!("基线{before}，本次{state}，退出码不同，按新增失败处理"),
                    )
                }
            } else if head.failures.is_empty() || base.failures.is_empty() {
                Verdict {
                    new,
                    ..make(
                        "new",
                        format!("基线{before}，本次{state}，两次失败方式不同，按新增失败处理"),
                    )
                }
            } else if new.is_empty() && head.failures.len() >= NAMES {
                Verdict {
                    existing,
                    ..make(
                        "unknown",
                        format!(
                            "失败达到 {NAMES} 项的记录上限，其余没有逐项记录，无法确认是否有新增失败"
                        ),
                    )
                }
            } else if new.is_empty() {
                Verdict {
                    existing,
                    ..make(
                        "existing",
                        format!("{} 项失败在基线上已存在", head.failures.len()),
                    )
                }
            } else {
                let reason = format!("新增失败 {} 项，原有失败 {} 项", new.len(), existing.len());
                Verdict {
                    new,
                    existing,
                    ..make("new", reason)
                }
            }
        }
        ("fail", _) => all(make("new", format!("基线{before}，本次{state}")), true),
        _ => make(
            "unknown",
            format!("本次{state}，基线{before}，无法区分新增和原有失败"),
        ),
    }
}

// 候选改动测试配置时，原配置步骤也与基线比较。候选配置下没有报告的失败单独列出，不能被候选自己的结果盖住。
fn judge(plan: &Plan, steps: &[Step], config: &[String]) -> Finish {
    let mark = |role: &str| steps.iter().find(|s| s.role == role).map(Mark::from);
    let (base, original) = (mark("baseline"), mark("original"));
    let head = mark("candidate").expect("候选步骤已完成");
    let mut verdict = classify(&head, base.as_ref(), plan.base == plan.head);
    let mut hidden = Vec::new();
    if let Some(original) = original {
        let state = describe(&original);
        if original.status == "pass" {
            verdict.reason += "。候选改动了测试配置，用原配置再验通过";
        } else {
            let checked = classify(&original, base.as_ref(), false);
            hidden = compare_names(&original.failures, &head.failures).1;
            // 没有逐项名称时，两种配置结论不同同样说明候选配置下的结果不完整。
            let revealed = !hidden.is_empty()
                || checked.result != verdict.result
                    && !matches!(checked.result, "existing" | "environment");
            // 两种配置重复列出的同一次失败只保留一次，多出来的同名失败仍需交给复核。
            let fresh = compare_names(&hidden, &checked.new).0.len();
            verdict
                .new
                .extend(compare_names(&checked.new, &verdict.new).1);
            verdict
                .existing
                .extend(compare_names(&checked.existing, &verdict.existing).1);
            let extra = if fresh > 0 {
                format!("，其中 {fresh} 项新增失败只在原配置下出现")
            } else {
                String::new()
            };
            if verdict.result == "pass" {
                // 候选自带的配置不能证明通过，原配置下的失败交给独立复核判断。
                verdict.result = "review";
                verdict.reason = format!(
                    "候选改动了测试配置后通过，用原配置再验{state}{extra}，交独立复核判断测试是否被削弱"
                );
            } else if revealed && verdict.result != "new" {
                verdict.result = "review";
                verdict.reason += &format!(
                    "。候选改动了测试配置，用原配置再验{state}{extra}，与候选配置下的结果不同，交独立复核判断测试是否被削弱"
                );
            } else {
                verdict.reason +=
                    &format!("。候选改动了测试配置，用原配置再验的结果是{state}{extra}");
            }
        }
    }
    (
        verdict.result,
        json!({"reason":verdict.reason,"new":verdict.new,"existing":verdict.existing,
            "hidden":hidden,"config":config}),
    )
}

fn work(plan: &Plan, control: &AtomicU8, events: &mpsc::Sender<Event>) -> Finish {
    let stopped = || control.load(Ordering::Acquire) != 0;
    let place = place(&plan.root);
    let dir = place.join(&plan.run);
    let mut residue = false;
    let mut run = || -> Result<Finish> {
        private(&place)?;
        fs::DirBuilder::new().mode(0o700).create(&dir)?;
        let (config, files) = configuration(plan)?;
        let mut context = Context {
            plan,
            dir: dir.clone(),
            home: env::home_dir().ok_or("缺少用户目录")?,
            env: None,
            stopped: &stopped,
            events,
        };
        let mut steps = Vec::<Step>::new();
        let roles: [(&'static str, &str, &[String], bool); 3] = [
            ("baseline", &plan.base, &[], plan.compare),
            ("candidate", &plan.head, &[], true),
            ("original", &plan.head, &files, !config.is_empty()),
        ];
        for (role, commit, files, wanted) in roles {
            if !wanted {
                continue;
            }
            if stopped() {
                return Ok(("cancelled", V::Null));
            }
            let step = context.step(role, commit, files)?;
            let (status, leftover) = (step.status, step.leftover);
            let _ = events.send(Event::Step(Box::new(Step {
                output: step.output.clone(),
                digest: step.digest.clone(),
                commit: step.commit.clone(),
                failures: step.failures.clone(),
                ..step
            })));
            steps.push(step);
            if leftover > 0 {
                residue = true;
                return Err("有进程未能确认退出，已保留临时检出".into());
            }
            if status == "cancelled" {
                return Ok(("cancelled", V::Null));
            }
        }
        Ok(judge(plan, &steps, &config))
    };
    let result = run();
    let cleaned = residue || discard(&dir).is_ok();
    let (result, mut detail) = match result {
        // 停止后出现的错误是停止造成的，不当作环境故障。
        Err(_) | Ok(("cancelled", _)) if stopped() && !residue => {
            match control.load(Ordering::Acquire) {
                PAUSE => ("cancelled", json!({"reason":"项目已暂停，验证已停止"})),
                SHUTDOWN => ("interrupted", json!({"reason":"服务退出，验证已停止"})),
                _ => ("cancelled", json!({"reason":"已取消"})),
            }
        }
        Err(e) => ("environment", json!({"reason":e.to_string()})),
        Ok(v) => v,
    };
    if !cleaned {
        detail["note"] = json!("临时检出未能清理");
    }
    (result, detail)
}

pub fn label(result: &str) -> &'static str {
    match result {
        "pass" => "通过",
        "review" => "交独立复核",
        "new" => "新增失败",
        "existing" => "原有失败",
        "environment" => "环境故障",
        "failed" => "失败",
        "unknown" => "无法区分",
        "cancelled" => "已取消",
        "interrupted" => "已中断",
        _ => "运行中",
    }
}

// 登记本次运行并固定命令修订、基线和提交。返回的计划在事务提交后才启动。
pub fn start(db: &Db, root: &Path, p: &str, b: &V, receipt: &str) -> Result<(V, Plan)> {
    if control(db, p)?.1 {
        return Err("项目已暂停，恢复后再运行验证".into());
    }
    let check = settings::check(db, p, field(b, "id", 64)?)?;
    let binding = workspace::repository::binding(db, p)?.ok_or("请先绑定项目仓库")?;
    let folder = workspace::repository::folder(db, root, p)?;
    let repo = PathBuf::from(field(&folder, "path", 1024)?);
    workspace::repository::vet(&repo)?;
    let resolve = |name: &str, why: &str| -> Result<String> {
        let target = format!("{name}^{{commit}}");
        workspace::git(
            &repo,
            &[
                "rev-parse",
                "--verify",
                "--quiet",
                "--end-of-options",
                &target,
            ],
        )
        .map_err(|e| workspace::explain(e, why))
    };
    let base = resolve(
        field(&binding, "base", 64)?,
        "基线提交已不存在，请重新核对仓库",
    )?;
    let head = match b.get("ref") {
        None | Some(V::Null) => resolve("HEAD", "当前分支还没有提交")?,
        Some(_) => {
            let name = field(b, "ref", 200)?;
            if name.chars().any(|c| c.is_control() || c.is_whitespace()) {
                return Err("提交或分支名称无效".into());
            }
            resolve(name, "仓库中没有这个提交或分支")?
        }
    };
    let busy = |filter: &str| -> Result<i64> {
        Ok(db.query_row(
            &format!("select count(*) from check_run where result='running' and (?1=?1) {filter}"),
            [p],
            |r| r.get(0),
        )?)
    };
    if busy("and project=?1")? > 0 {
        return Err("本项目已有验证在运行".into());
    }
    if busy("")? >= LANES {
        return Err("已有两个项目在运行验证，请稍后再试".into());
    }
    if workspace::free(root)? < FLOOR {
        return Err("可用空间不足 256 MiB，请先释放空间".into());
    }
    let run = id();
    let compare = b["baseline"] != false && base != head;
    let rev = check["rev"].as_i64().ok_or("缺少修订")?;
    let key = field(&check, "id", 64)?;
    db.execute(
        "insert into check_run values(?1,?2,?3,?4,?5,?6,?7,?8,null,'running','{}',?9,null,?10)",
        params![
            run,
            p,
            key,
            rev,
            field(&binding, "key", 64)?,
            base,
            head,
            compare,
            now(),
            receipt
        ],
    )?;
    let name = field(&check, "name", 160)?;
    board::emit(
        db,
        p,
        "projectCheck",
        p,
        &format!("验证「{name}」开始 · 提交 {head:.10}"),
    )?;
    let list =
        |key: &str| -> Result<Vec<String>> { Ok(serde_json::from_value(check[key].clone())?) };
    let plan = Plan {
        run: run.clone(),
        project: p.to_owned(),
        repo,
        root: root.canonicalize()?,
        base,
        head: head.clone(),
        compare,
        command: field(&check, "command", 4000)?.to_owned(),
        timeout: check["timeout"].as_u64().ok_or("缺少超时")?,
        output: check["output"].as_u64().ok_or("缺少输出上限")? as usize * 1024,
        env: list("env")?,
        files: list("files")?,
    };
    Ok((json!({"id":run,"head":head,"receipt":receipt}), plan))
}

pub fn cancel(db: &Db, p: &str, b: &V, receipt: &str) -> Result<V> {
    if !db
        .prepare("select 1 from check_run where run_id=? and project=? and result='running'")?
        .exists(params![field(b, "id", 64)?, p])?
    {
        return Err("这次验证已经结束".into());
    }
    Ok(json!({"receipt":receipt}))
}

const RUN: &str = "json_object('id',run_id,'check',check_id,'rev',c.revision,'name',c.name,'command',c.command,
 'base',base_ref,'head',head_ref,'compared',compared,'result',result,'detail',json(detail),
 'created',r.created,'finished',finished,'steps',(select json_group_array(json_object('role',role,'commit',commit_ref,
 'status',status,'exit',exit_code,'signal',signal,'elapsed',elapsed,'bytes',bytes,'digest',digest,'truncated',truncated,
 'failures',json(failures),'note',note)) from (select * from check_step where run_id=r.run_id order by rowid)))
 from check_run r join project_check c using(check_id,revision)";

// 列表不含输出正文，展开某一步时再按编号读取。
pub fn read(db: &Db, p: &str, b: &V) -> Result<V> {
    if b.get("run").is_some() {
        return db
            .query_row(
                "select output from check_step join check_run using(run_id) where run_id=? and project=? and role=?",
                params![field(b, "run", 64)?, p, field(b, "role", 20)?],
                |r| Ok(json!({"output":r.get::<_, String>(0)?})),
            )
            .optional()?
            .ok_or_else(|| "没有这一步的输出".into());
    }
    Ok(json!({
        "checks":settings::checks(db,p)?,
        "bound":workspace::repository::binding(db,p)?.is_some(),
        "runs":rows(db,&format!("select {RUN} where r.project=? order by r.created desc,r.rowid desc limit 20"),[p])?
    }))
}

const HANDOFF: usize = 30_000;
fn clip(text: &str, limit: usize) -> String {
    let total = text.chars().count();
    if total <= limit {
        return text.to_owned();
    }
    let head = text.chars().take(limit).collect::<String>();
    format!("{head}…（共 {total} 字，已截断）")
}

// 供独立复核核对的真实记录。每条命令只取复核发起前已结束、提交完全相同的最近一次。
// 未通过和改动了测试配置的排在前面，正文放不下时从最后面开始压缩。没有记录时返回空值。
pub(super) fn evidence(
    db: &Db,
    p: &str,
    base: &str,
    head: &str,
    until: i64,
    room: usize,
) -> Result<V> {
    let mut found = rows(
        db,
        &format!(
            "select {RUN} where r.project=?1 and base_ref=?2 and head_ref=?3 and finished<=?4
             and result in ('pass','review','new','existing','environment','failed','unknown')
             and not exists(select 1 from check_run n where n.project=r.project and n.check_id=r.check_id
               and n.base_ref=?2 and n.head_ref=?3 and n.finished<=?4
               and n.result not in ('cancelled','interrupted') and n.rowid>r.rowid)
             order by case result when 'review' then 0 when 'new' then 1 when 'unknown' then 2
               when 'failed' then 3 when 'environment' then 4 when 'existing' then 5
               else iif(coalesce(json_array_length(detail,'$.config'),0)>0,6,7) end,r.rowid desc"
        ),
        params![p, base, head, until],
    )?;
    let runs = found.as_array_mut().ok_or("验证记录无效")?;
    let mut list = Vec::new();
    for run in runs {
        let detail = &run["detail"];
        let names = |key: &str| detail[key].as_array().map_or(&[][..], Vec::as_slice);
        let brief = |list: &[V], limit: usize| {
            let list = list.iter().filter_map(V::as_str).take(limit);
            list.map(|v| clip(v, 160)).collect::<Vec<_>>()
        };
        let (new, hidden, config) = (names("new"), names("hidden"), names("config"));
        let mut steps = Vec::new();
        for step in run["steps"].as_array().ok_or("验证记录无效")? {
            let output: String = db.query_row(
                "select substr(output,-800) from check_step where run_id=? and role=?",
                params![run["id"].as_str(), step["role"].as_str()],
                |r| r.get(0),
            )?;
            // 新增失败排在最前，其次是只在原配置下出现的，避免被大量原有失败挤掉。
            let mut failures = step["failures"].as_array().cloned().unwrap_or_default();
            failures.sort_by_key(|v| (!new.contains(v), !hidden.contains(v)));
            steps.push(
                json!({"role":step["role"],"commit":step["commit"],"status":step["status"],
                "exit":step["exit"],"digest":step["digest"],"failureCount":failures.len(),
                "failures":brief(&failures, 8),"outputTail":output}),
            );
        }
        let reason = clip(detail["reason"].as_str().unwrap_or_default(), 600);
        list.push(
            json!({"id":run["id"],"name":run["name"],"command":run["command"],"result":run["result"],
            "reason":reason,"newCount":new.len(),"new":brief(new, 8),
            "hiddenCount":hidden.len(),"hidden":brief(hidden, 8),
            "configurationCount":config.len(),"configuration":brief(config, 20),"steps":steps}),
        );
    }
    Ok(if list.is_empty() {
        V::Null
    } else {
        pack(list, room.min(HANDOFF))
    })
}

// 复核正文有长度上限。依次省略输出、各步名称和细节，结论、退出码和摘要始终保留。
// 仍放不下时才省略整条记录，并写明总数和被省略记录的结论，让复核者知道记录不全。
fn pack(mut list: Vec<V>, room: usize) -> V {
    let total = list.len();
    let large = |list: &[V]| json!(list).to_string().len() > room;
    for stage in 0..3 {
        for at in (0..total).rev() {
            if !large(&list) {
                break;
            }
            let run = &mut list[at];
            if stage == 2 {
                run["command"] = json!(clip(run["command"].as_str().unwrap_or_default(), 200));
                for key in ["new", "hidden", "configuration"] {
                    if let Some(names) = run[key].as_array_mut() {
                        names.truncate(3);
                    }
                }
            }
            for step in run["steps"].as_array_mut().into_iter().flatten() {
                if let Some(step) = step.as_object_mut() {
                    step.remove(["outputTail", "failures", "commit"][stage]);
                }
            }
        }
    }
    let mut omitted = std::collections::BTreeMap::<String, usize>::new();
    while !list.is_empty() && large(&list) {
        let run = list.pop().unwrap_or_default();
        let result = run["result"].as_str().unwrap_or_default().to_owned();
        *omitted.entry(result).or_default() += 1;
    }
    json!({"total":total,"omitted":total-list.len(),"omittedResults":omitted,"runs":list})
}

fn record(db: &Db, runner: &Runner) -> Result<()> {
    for event in &runner.backlog {
        match event {
            Event::Process(identity) => {
                db.execute(
                    "update check_run set process=? where run_id=? and result='running'",
                    params![identity.to_string(), runner.run],
                )?;
            }
            Event::Step(s) => {
                let note = if s.leftover > 0 {
                    format!("{} 个进程未能确认退出", s.leftover)
                } else {
                    String::new()
                };
                db.execute(
                    "insert into check_step values(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13)",
                    params![
                        runner.run,
                        s.role,
                        s.commit,
                        s.status,
                        s.exit,
                        s.signal,
                        s.elapsed,
                        s.output,
                        s.bytes as i64,
                        s.digest,
                        s.truncated,
                        json!(s.failures).to_string(),
                        note
                    ],
                )?;
                let name = match s.role {
                    "baseline" => "基线",
                    "original" => "原测试配置",
                    _ => "本次提交",
                };
                let mark = Mark::from(&**s);
                let text = if s.status == "cancelled" {
                    "已停止".into()
                } else {
                    describe(&mark)
                };
                board::emit(
                    db,
                    &runner.project,
                    "projectCheck",
                    &runner.project,
                    &format!("验证 · {name}{text} · {:.1} 秒", s.elapsed as f64 / 1000.0),
                )?;
            }
        }
    }
    if let Some((result, detail)) = &runner.finish {
        close(db, &runner.project, &runner.run, result, detail)?;
    }
    Ok(())
}
fn close(db: &Db, p: &str, run: &str, result: &str, detail: &V) -> Result<()> {
    if db.execute(
        "update check_run set result=?,detail=?,finished=? where run_id=? and result='running'",
        params![result, detail.to_string(), now(), run],
    )? != 1
    {
        return Err("验证记录已封存或不存在".into());
    }
    let name: String = db.query_row(
        "select name from check_run r join project_check using(check_id,revision) where run_id=?",
        [run],
        |r| r.get(0),
    )?;
    board::emit(
        db,
        p,
        "projectCheck",
        p,
        &format!(
            "验证「{name}」{} · {:.400}",
            label(result),
            detail["reason"].as_str().unwrap_or_default()
        ),
    )
}

// 服务异常退出时命令可能仍在运行。确认旧进程退出后才清理目录，不续跑也不推断结果。
pub fn recover(db: &Db, root: &Path) -> Result<()> {
    let running = db
        .prepare(
            "select run_id,project,coalesce(process,'{}') from check_run where result='running'",
        )?
        .query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for (run, p, process) in running {
        let dir = place(&root.canonicalize()?).join(&run);
        // 两种识别方式都要执行：先按进程记录，再按系统保护的标记。
        let reaped = process::reap(&dir, &serde_json::from_str(&process)?);
        let cleared = crate::guard::clear(&key(&run)).is_ok();
        let reason = if !reaped || !cleared {
            "服务异常退出，旧进程未能确认退出，已保留临时检出"
        } else if discard(&dir).is_err() {
            "服务异常退出，旧进程已结束，临时检出未能清理"
        } else {
            "服务异常退出，旧进程已结束，请重新运行"
        };
        close(db, &p, &run, "interrupted", &json!({"reason":reason}))?;
    }
    Ok(())
}

impl App {
    // 证据在事务提交成功后才从内存移除。写库失败时下次重试，不重新运行命令。
    pub fn settle_checks(&mut self) {
        for runner in &mut self.checks {
            runner.backlog.extend(runner.events.try_iter());
            if runner.handle.as_ref().is_some_and(|h| h.is_finished())
                && let Some(handle) = runner.handle.take()
            {
                runner.finish = Some(handle.join().unwrap_or((
                    "environment",
                    json!({"reason":"验证线程异常退出，请重新运行"}),
                )));
                runner.backlog.extend(runner.events.try_iter());
            }
            if runner.backlog.is_empty() && runner.finish.is_none() {
                continue;
            }
            let saved = (|| -> Result<()> {
                let tx = self.db.transaction()?;
                record(&tx, runner)?;
                tx.commit()?;
                Ok(())
            })();
            match saved {
                Ok(()) => {
                    runner.backlog.clear();
                    runner.finish = None;
                }
                Err(e) if !runner.warned => {
                    runner.warned = true;
                    eprintln!("验证证据尚未落库，稍后重试：{e}");
                }
                Err(_) => {}
            }
        }
        self.checks.retain(|runner| {
            runner.handle.is_some() || !runner.backlog.is_empty() || runner.finish.is_some()
        });
    }
    // 服务退出前停止全部命令，等进程组结束并登记后返回。
    pub fn stop_checks(&mut self) {
        for runner in &self.checks {
            runner.stop(&runner.project, None, SHUTDOWN);
        }
        let start = std::time::Instant::now();
        while !self.checks.is_empty() && start.elapsed() < Duration::from_secs(15) {
            self.settle_checks();
            thread::sleep(Duration::from_millis(20));
        }
    }
}

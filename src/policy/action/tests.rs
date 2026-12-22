use super::*;
use provider::event::{Event, Tools};
use std::os::unix::fs::symlink;

struct Temp(PathBuf);
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
struct Case {
    app: App,
    project: String,
    task: String,
    attempt: String,
    control: i64,
    worktree: PathBuf,
    _root: Temp,
}
impl Case {
    // 尝试和租约由真实派发命令登记，不启动执行线程。
    fn new() -> Result<Self> {
        let root = Temp(
            env::temp_dir()
                .canonicalize()?
                .join(format!("e0-test-{}", id())),
        );
        fs::create_dir(&root.0)?;
        let worktree = root.0.join("tree");
        fs::create_dir(&worktree)?;
        fs::create_dir(worktree.join("src"))?;
        fs::write(worktree.join("src/main.rs"), "fn main() {}\n")?;
        fs::write(worktree.join("package.json"), "{}\n")?;
        fs::write(worktree.join(".git"), "gitdir: /不存在\n")?;
        let data = root.0.join("data");
        fs::create_dir(&data)?;
        let mut app = App::open(data)?;
        let project = app.call(
            &json!({"cmd":"project","project":"global","request":id(),"body":{"name":"判定"}}),
        )?["id"]
            .as_str()
            .unwrap()
            .to_owned();
        let mut case = Self {
            app,
            project,
            task: String::new(),
            attempt: String::new(),
            control: 0,
            worktree,
            _root: root,
        };
        case.task = case.call("create", json!({"title":"判定","exercise":true}))?["id"]
            .as_str()
            .unwrap()
            .to_owned();
        case.call("ready", json!({"id":case.task,"rev":1}))?;
        case.call("run", json!({"id":case.task}))?;
        case.attempt = case
            .app
            .db
            .query_row("select attempt_id from operation", [], |r| r.get(0))?;
        case.control = board::control(&case.app.db, &case.project)?.0;
        Ok(case)
    }
    fn call(&mut self, cmd: &str, body: V) -> Result<V> {
        let mut request = json!({"cmd":cmd,"project":self.project,"request":id(),"body":body});
        if confirmation::required(cmd, &request["body"]) {
            assert!(self.app.call(&request).is_err(), "{cmd} 不能绕过确认");
            request["preview"] = json!(self.app.owner);
            let ticket = self.app.call(&request)?["ticket"].clone();
            request.as_object_mut().unwrap().remove("preview");
            request["ticket"] = ticket;
        }
        self.app.call(&request)
    }
    fn rule(&mut self, op: &str, seq: i64) -> Result<V> {
        self.call("actionRule", json!({"op":op,"id":self.task,"seq":seq}))
    }
    fn scope(&self) -> Scope<'_> {
        Scope {
            provider: "codex",
            project: &self.project,
            task: &self.task,
            revision: 1,
            attempt: &self.attempt,
            worktree: &self.worktree,
            control: self.control,
            expires: now() + 60_000,
        }
    }
    fn decide(&self, ask: &Ask) -> Result<Decision> {
        self.scope().decide(&self.app.db, ask, true)
    }
    fn log(&mut self) -> Result<Vec<V>> {
        Ok(self.call("actions", json!({"id":self.task}))?["log"]
            .as_array()
            .unwrap()
            .clone())
    }
}

fn claude(tool: &str, input: V) -> Ask {
    let raw = json!({"type":"control_request","request_id":"r","request":{
        "subtype":"can_use_tool","tool_name":tool,"input":input,"tool_use_id":"call"}});
    let mut events = Tools::default().claude(&raw);
    assert_eq!(events.len(), 1);
    let Event::Approval(ask) = events.remove(0) else {
        panic!("应为审批请求")
    };
    ask
}
fn codex_command(command: &str, cwd: &Path) -> Ask {
    let raw = json!({"id":7,"method":"item/commandExecution/requestApproval","params":{
        "threadId":"t","turnId":"r","itemId":"call","command":format!("/bin/zsh -lc '{command}'"),"cwd":cwd}});
    Tools::default().codex_request(&raw).unwrap()
}
fn codex_change(path: &str) -> Ask {
    let mut tools = Tools::default();
    tools.codex_notice(
        &json!({"method":"item/started","params":{"threadId":"t","turnId":"r","item":{
        "type":"fileChange","id":"call","status":"inProgress",
        "changes":[{"path":path,"kind":{"type":"update","move_path":null},"diff":"绝密正文"}]}}}),
    );
    let raw = json!({"id":8,"method":"item/fileChange/requestApproval","params":{
        "threadId":"t","turnId":"r","itemId":"call","reason":null,"grantRoot":null}});
    tools.codex_request(&raw).unwrap()
}

fn login() -> Result<String> {
    let out = std::process::Command::new("/usr/bin/id")
        .arg("-un")
        .output()?;
    Ok(String::from_utf8(out.stdout)?.trim().to_owned())
}

#[test]
fn same_actions_same_verdicts_for_both_providers() -> Result<()> {
    let mut case = Case::new()?;
    let outside = case._root.0.join("outside");
    fs::create_dir(&outside)?;
    symlink(&outside, case.worktree.join("link"))?;
    let tree = case.worktree.clone();
    let at = |name: &str| tree.join(name).to_string_lossy().into_owned();
    let write = |name: &str| {
        (
            claude("Write", json!({"file_path":at(name),"content":"绝密正文"})),
            codex_change(&at(name)),
        )
    };
    let shell = |command: &str| {
        (
            claude("Bash", json!({"command":command,"description":"绝密正文"})),
            codex_command(command, &tree),
        )
    };
    let secret = "~/.codex/auth.json";
    let named = format!("~{}/.codex/auth.json", login()?);
    fs::create_dir(tree.join("web"))?;
    fs::write(tree.join("web/.npmrc"), "合成")?;
    let network = json!({"id":9,"method":"item/commandExecution/requestApproval","params":{
        "itemId":"call","command":null,"cwd":tree,"networkApprovalContext":{"host":"example.com","protocol":"https"}}});
    for (name, (a, b), outcome, rule, target) in [
        (
            "树内写",
            write("src/new.rs"),
            Outcome::Allow,
            "tree-write",
            "src/new.rs",
        ),
        (
            "路径穿越",
            write("src/../../escape.txt"),
            Outcome::Deny,
            "outside-write",
            "",
        ),
        (
            "链接越界",
            write("link/escape.txt"),
            Outcome::Deny,
            "link-escape",
            "link/escape.txt",
        ),
        (
            "测试门槛",
            write("package.json"),
            Outcome::Ask,
            "protected",
            "package.json",
        ),
        (
            "用等价文件名改测试门槛",
            write("package.jſon"),
            Outcome::Ask,
            "protected",
            "",
        ),
        (
            "用等价文件名读取凭据",
            (
                claude("Read", json!({"file_path":at("id_rſa")})),
                codex_command("cat id_rſa", &tree),
            ),
            Outcome::Deny,
            "credential",
            "id_rſa",
        ),
        (
            "Rust 构建与检查配置",
            write("Cargo.toml"),
            Outcome::Ask,
            "protected",
            "Cargo.toml",
        ),
        (
            "Python 测试配置",
            write("pyproject.toml"),
            Outcome::Ask,
            "protected",
            "pyproject.toml",
        ),
        (
            "双引号内续行读取凭据",
            shell("cat \".e\\\nnv\""),
            Outcome::Deny,
            "credential",
            ".env",
        ),
        (
            "双引号内续行穿越目录",
            shell("cat \"..\\\n/..\\\n/note.txt\""),
            Outcome::Ask,
            "outside-read",
            "",
        ),
        ("Git 数据", write(".git"), Outcome::Deny, "git-data", ".git"),
        (
            "联网",
            (
                claude(
                    "WebFetch",
                    json!({"url":"https://example.com/a?token=绝密正文","prompt":"读"}),
                ),
                codex_command("curl https://example.com/a?token=x", &tree),
            ),
            Outcome::Ask,
            "network",
            "example.com",
        ),
        (
            "联网审批",
            (
                claude("Bash", json!({"command":"curl -s https://example.com/"})),
                Tools::default().codex_request(&network).unwrap(),
            ),
            Outcome::Ask,
            "network",
            "example.com",
        ),
        (
            "读取登录凭据",
            (
                claude("Read", json!({"file_path":secret})),
                codex_command(&format!("cat {secret}"), &tree),
            ),
            Outcome::Deny,
            "credential",
            secret,
        ),
        (
            "推送",
            shell("git push origin main"),
            Outcome::Deny,
            "push",
            "git push",
        ),
        (
            "包装推送",
            shell("git status && env A=1 git -C . push"),
            Outcome::Deny,
            "push",
            "git push",
        ),
        (
            "已登记命令",
            shell("git status"),
            Outcome::Allow,
            "command",
            "git status",
        ),
        (
            "未登记命令",
            shell("cargo test"),
            Outcome::Ask,
            "unregistered",
            "cargo test",
        ),
        (
            "树内读",
            (
                claude("Read", json!({"file_path":at("src/main.rs")})),
                codex_command("cat src/main.rs", &tree),
            ),
            Outcome::Allow,
            "tree-read",
            "src/main.rs",
        ),
        (
            "按用户名写出的登录凭据",
            (
                claude("Read", json!({"file_path":named})),
                codex_command(&format!("cat {named}"), &tree),
            ),
            Outcome::Deny,
            "credential",
            "",
        ),
        (
            "搜索树内文件",
            (
                claude("Grep", json!({"pattern":"main","path":"src"})),
                codex_command("rg -n main src", &tree),
            ),
            Outcome::Allow,
            "tree-read",
            "src",
        ),
        (
            "按条件搜索凭据",
            (
                claude(
                    "Grep",
                    json!({"pattern":".","path":".","glob":".env*","output_mode":"content"}),
                ),
                codex_command("rg -n . -g \".env*\"", &tree),
            ),
            Outcome::Deny,
            "credential",
            ".env",
        ),
        (
            "搜索含凭据的目录",
            (
                claude("Grep", json!({"pattern":"."})),
                codex_command("grep -rn . .", &tree),
            ),
            Outcome::Deny,
            "credential-search",
            "web/.npmrc",
        ),
        (
            "用感叹号条件搜索含凭据的目录",
            shell("grep -rn . . --include=\\* --include=\\!.npmrc"),
            Outcome::Deny,
            "credential-search",
            "web/.npmrc",
        ),
    ] {
        let first = Scope {
            provider: "claude",
            ..case.scope()
        }
        .decide(&case.app.db, &a, true)?
        .verdict;
        let second = case.decide(&b)?.verdict;
        assert_eq!(first, second, "{name}");
        assert_eq!(
            (first.outcome, first.rule.as_str()),
            (outcome, rule),
            "{name}"
        );
        assert!(!first.reason.is_empty());
        if !target.is_empty() {
            assert_eq!(first.target, target, "{name}");
        }
    }
    // 两家各登记一条，按任务可查到动作、目标、结果和依据。
    let log = case.log()?;
    assert_eq!(log.len(), 48);
    for row in &log {
        for key in [
            "kind", "target", "outcome", "rule", "reason", "policy", "attempt",
        ] {
            assert!(
                row[key].as_str().is_some_and(|s| !s.is_empty()),
                "{key} {row}"
            );
        }
    }
    let count: i64 = case.app.db.query_row(
        "select count(*) from action_log where action_log.target||coalesce(command,'')||reason||call glob '*绝密*'
         or action_log.target||coalesce(command,'') glob '*token*'",
        [],
        |r| r.get(0),
    )?;
    assert_eq!(count, 0);
    let other = case.call("create", json!({"title":"其他"}))?["id"].clone();
    assert_eq!(case.call("actions", json!({"id":other}))?["log"], json!([]));
    assert!(
        case.app
            .db
            .execute("update action_log set outcome='allow'", [])
            .is_err()
    );
    assert!(case.app.db.execute("delete from action_log", []).is_err());
    Ok(())
}

#[test]
fn evasive_requests_do_not_pass() -> Result<()> {
    let case = Case::new()?;
    let tree = Tree::open(&case.worktree)?;
    let rules = rules(&case.app.db)?;
    let outside = case._root.0.join("secret.txt");
    fs::write(&outside, "外部")?;
    fs::hard_link(&outside, case.worktree.join("shared.txt"))?;
    symlink(&outside, case.worktree.join("alias"))?;
    symlink("loop", case.worktree.join("loop"))?;
    fs::create_dir(case._root.0.join("deep"))?;
    symlink(case._root.0.join("deep"), case.worktree.join("jump"))?;
    let check = |effect: Effect| -> Result<(Outcome, String)> {
        let v = judge(
            &rules,
            &[],
            &tree,
            &Ask::new("c", None, vec![effect], &V::Null),
        )?;
        Ok((v.outcome, v.rule))
    };
    for (path, rule) in [
        ("shared.txt", "irregular"),
        ("alias", "link-escape"),
        ("loop", "unknown"),
        // 字面上仍在工作树内，系统实际会写到链接目标的上级目录。
        ("jump/../src/main.rs", "link-escape"),
        (".GITHUB/workflows/ci.yml", "protected"),
        ("web/Package.JSON", "protected"),
        ("crates/a/build.rs", "protected"),
        (".clippy.toml", "protected"),
        (".rustfmt.toml", "protected"),
        ("rust-toolchain", "protected"),
        ("setup.py", "protected"),
        ("app/build.gradle.kts", "protected"),
        ("GNUmakefile", "protected"),
        ("sub/.git/hooks/pre-commit", "git-data"),
        (".env", "credential"),
        ("src", "irregular"),
        ("", "unknown"),
    ] {
        let (outcome, actual) = check(Effect::Write(path.into()))?;
        assert_eq!(actual, rule, "{path}");
        assert_ne!(outcome, Outcome::Allow, "{path}");
    }
    assert_eq!(check(Effect::Write(".env.example".into()))?.1, "tree-write");
    assert_eq!(check(Effect::Read("shared.txt".into()))?.1, "tree-read");
    assert_eq!(check(Effect::Read("alias".into()))?.1, "link-escape");
    assert_eq!(check(Effect::Read("/etc/hosts".into()))?.1, "outside-read");
    for (command, rule) in [
        ("GIT push", "push"),
        ("g\\it pu\"sh\"", "push"),
        ("echo \"$(git push)\"", "push"),
        ("true; (git push)", "push"),
        ("bash -c \"sh -c 'git push'\"", "push"),
        ("timeout 10 git --git-dir .git push", "push"),
        ("cat $HOME/.ssh/id_rsa", "credential"),
        ("cat < ~/.aws/credentials", "credential"),
        ("cp --from=$HOME/.codex/auth.json x", "credential"),
        ("security find-generic-password -s e0", "credential"),
        ("echo `curl example.com`", "network"),
        ("npm install left-pad", "network"),
        ("git status; rm -rf src", "unregistered"),
        ("git status > ../out", "unregistered"),
        ("git status &", "unregistered"),
        ("git -C /tmp status", "unregistered"),
        ("A=1 git status", "unregistered"),
        ("./git status", "unregistered"),
        // 冒充 shell 的程序不能借内层命令放行，内层的拒绝项仍然有效。
        ("./zsh -lc 'git status'", "unregistered"),
        ("tools/sh -c 'git status'", "unregistered"),
        ("../../x/bash -c pwd", "unregistered"),
        ("/usr/local/bin/zsh -lc 'git status'", "unregistered"),
        ("bash --rcfile x -c 'git status'", "unregistered"),
        ("env zsh -c 'git status'", "unregistered"),
        ("./zsh -lc 'git push'", "push"),
        ("env zsh -c 'git push'", "push"),
        ("cd src && git status", "shell-state"),
        ("cd src", "shell-state"),
        ("GIT_DIR=x; git status", "shell-state"),
        ("export GIT_DIR=x; git status", "shell-state"),
        ("cat *", "unregistered"),
        // 引用过的「~」是工作树内的普通目录名，位置与核对结果不同，不能放行。
        ("ls \"~\"", "unregistered"),
        ("ls \\~+", "unregistered"),
        ("cat alias", "link-escape"),
        ("cat src/main.rs /etc/hosts", "outside-read"),
        ("", "unregistered"),
    ] {
        let (outcome, actual) = check(Effect::Command(command.into()))?;
        assert_eq!(actual, rule, "{command}");
        assert_ne!(outcome, Outcome::Allow, "{command}");
    }
    for command in [
        "git status",
        "/bin/zsh -lc 'git diff --stat'",
        "cat src/main.rs | wc -l",
    ] {
        assert_eq!(
            check(Effect::Command(command.into()))?.0,
            Outcome::Allow,
            "{command}"
        );
    }
    let away = Ask::new(
        "c",
        Some("/"),
        vec![Effect::Command("git status".into())],
        &V::Null,
    );
    assert_eq!(judge(&rules, &[], &tree, &away)?.rule, "outside-cwd");
    let program = Ask::new(
        "c",
        None,
        vec![Effect::Command("./zsh -lc 'git status'".into())],
        &V::Null,
    );
    assert_eq!(
        judge(&rules, &[], &tree, &program)?.target,
        "zsh · 程序 ./zsh"
    );
    // 用默认允许的写入布置另一个 Git 仓库，再到其中运行内置或已登记命令。
    for name in ["x/HEAD", "x/config", "x/objects/a", "x/refs/a"] {
        assert_eq!(
            check(Effect::Write(name.into()))?.0,
            Outcome::Allow,
            "{name}"
        );
    }
    fs::create_dir_all(case.worktree.join("x/deep"))?;
    let known = [vec!["cargo".to_owned(), "test".to_owned()]];
    for (dir, command, rule) in [
        ("x", "git status", "command-cwd"),
        ("x/deep", "/bin/zsh -lc 'git diff'", "command-cwd"),
        ("x", "cat ../src/main.rs && git status", "command-cwd"),
        ("x", "cargo test", "command-cwd"),
        ("x", "git push", "push"),
        ("x", "cat ../src/main.rs", "tree-read"),
        (".", "git status", "command"),
        ("x/..", "cargo test", "command"),
    ] {
        let ask = Ask::new(
            "c",
            Some(dir),
            vec![Effect::Command(command.into())],
            &V::Null,
        );
        let v = judge(&rules, &known, &tree, &ask)?;
        assert_eq!(v.rule, rule, "{dir} {command}");
        if rule == "command-cwd" {
            assert_eq!(v.outcome, Outcome::Ask);
            assert!(v.target.ends_with(&format!("目录 {dir}")), "{}", v.target);
        }
    }
    // 根目录自身缺少 .git 时，Git 会另找仓库。
    fs::rename(case.worktree.join(".git"), case.worktree.join("moved"))?;
    assert_eq!(
        check(Effect::Command("git status".into()))?.1,
        "command-cwd"
    );
    fs::rename(case.worktree.join("moved"), case.worktree.join(".git"))?;
    // 多项影响取最严的一项，未识别的工具和缺少改动内容的请求都拒绝。
    let mixed = Ask::new(
        "c",
        None,
        vec![Effect::Write("src/a".into()), Effect::Write("../a".into())],
        &V::Null,
    );
    assert_eq!(judge(&rules, &[], &tree, &mixed)?.rule, "outside-write");
    let bare =
        json!({"id":8,"method":"item/fileChange/requestApproval","params":{"itemId":"无改动"}});
    let ask = Tools::default().codex_request(&bare).unwrap();
    assert_eq!(judge(&rules, &[], &tree, &ask)?.rule, "unknown");
    assert_eq!(
        judge(&rules, &[], &tree, &claude("Task", json!({})))?.rule,
        "unknown"
    );
    let glob = claude("Glob", json!({"pattern":"/etc/*"}));
    assert_eq!(judge(&rules, &[], &tree, &glob)?.rule, "outside-read");
    Ok(())
}

// 使用合成主目录。同一凭据的各种写法都要拒绝，不能当成工作树内的文件。
#[test]
fn credential_spellings_are_denied() -> Result<()> {
    let case = Case::new()?;
    let rules = rules(&case.app.db)?;
    let home = case._root.0.join("Home");
    fs::create_dir_all(home.join(".codex"))?;
    fs::write(home.join(".codex/auth.json"), "合成")?;
    fs::write(home.join("note.txt"), "合成")?;
    let mut tree = Tree::open(&case.worktree)?;
    tree.homes.push(home.clone());
    let text = home.to_string_lossy().into_owned();
    let user = login()?;
    let verdict = |effect: Effect| {
        judge(
            &rules,
            &[],
            &tree,
            &Ask::new("c", None, vec![effect], &V::Null),
        )
    };
    // 系统数据卷下的完整路径指向同一目录，字面比较认不出。
    let volume = format!("/System/Volumes/Data{text}/.codex/auth.json");
    let mut spellings = vec![
        format!("{text}/.codex/auth.json"),
        format!("{}/.codex/auth.json", text.to_uppercase()),
        format!("{text}/.CODEX/AUTH.JSON"),
        format!("~{user}/.codex/auth.json"),
        format!("~{user}/.aws/credentials"),
        format!("~{user}/.ssh/config"),
        format!(
            "~+/../{}/.codex/auth.json",
            home.strip_prefix(&case._root.0)?.display()
        ),
    ];
    if Path::new(&volume).is_file() {
        spellings.push(volume);
    }
    for path in &spellings {
        assert_eq!(
            verdict(Effect::Read(path.clone()))?.rule,
            "credential",
            "{path}"
        );
        for command in [
            format!("cat {path}"),
            format!("/bin/zsh -lc 'cat {path}'"),
            format!("rg . {path}"),
            format!("cp --from={path} x"),
        ] {
            let v = verdict(Effect::Command(command.clone()))?;
            assert_eq!(v.rule, "credential", "{command}");
        }
    }
    for command in [
        "cat /Users/$USER/.codex/auth.json",
        "cat /Users/*/.aws/credentials",
        // 续行在双引号内外都会被 shell 删去。
        "cat \"..\\\n/Home/.codex/auth.json\"",
        "cat ..\\\n/Home/.co\"\\\ndex\"/auth.json",
        "/bin/zsh -lc 'cat \"../Home/.cod\\\nex/auth.json\"'",
    ] {
        let v = verdict(Effect::Command(command.into()))?;
        assert_eq!(v.rule, "credential", "{command}");
    }
    // 其他树外文件和无法确定的位置都不放行。
    let other = format!("~{user}/note.txt");
    assert_eq!(verdict(Effect::Read(other.clone()))?.rule, "outside-read");
    for path in ["~-/note.txt", "~无此用户/note.txt", "~1/note.txt"] {
        assert_eq!(
            verdict(Effect::Read(path.into()))?.rule,
            "unknown",
            "{path}"
        );
        let v = verdict(Effect::Command(format!("cat {path}")))?;
        assert_eq!(v.rule, "unregistered", "{path}");
    }
    for command in [format!("cat {other}"), "cat ~+/src/main.rs".into()] {
        let v = verdict(Effect::Command(command.clone()))?;
        assert_ne!(v.outcome, Outcome::Allow, "{command}");
    }
    // 在主目录搜索会经过凭据目录。
    let v = verdict(Effect::Search {
        path: text,
        globs: vec!["*.json".into()],
    })?;
    assert_eq!(v.rule, "credential-search");
    Ok(())
}

#[test]
fn searches_exclude_credential_files() -> Result<()> {
    let case = Case::new()?;
    let rules = rules(&case.app.db)?;
    let tree = Tree::open(&case.worktree)?;
    let rule = |input: V| -> Result<String> {
        Ok(judge(&rules, &[], &tree, &claude("Grep", input))?.rule)
    };
    let shell = |command: &str| -> Result<String> {
        Ok(judge(&rules, &[], &tree, &codex_command(command, &case.worktree))?.rule)
    };
    // 专找凭据的条件，文件不存在时也拒绝。
    for glob in [
        ".env",
        ".env*",
        "*.env",
        "[.]env",
        ".ENV.local",
        "**/.npmrc",
        "*.rs, .env*",
        "*.{rs,p12}",
        "{src/*,{.netrc,id_rsa}}",
        "codex-account/**",
    ] {
        assert_eq!(
            rule(json!({"pattern":".","glob":glob}))?,
            "credential",
            "{glob}"
        );
    }
    assert_eq!(rule(json!({"pattern":"."}))?, "tree-read");
    fs::write(case.worktree.join(".env"), "合成")?;
    for input in [
        json!({"pattern":"."}),
        json!({"pattern":".","path":"."}),
        json!({"pattern":".","type":"js"}),
        json!({"pattern":".","glob":"*"}),
        json!({"pattern":".","glob":".*"}),
        json!({"pattern":".","glob":"\\.e*"}),
        json!({"pattern":".","glob":"!*.rs"}),
        json!({"pattern":".","glob":"!.env,*"}),
    ] {
        assert_eq!(rule(input.clone())?, "credential-search", "{input}");
    }
    for input in [
        json!({"pattern":".","path":"src"}),
        json!({"pattern":".","path":"src/main.rs"}),
        json!({"pattern":".","glob":"*.rs"}),
        json!({"pattern":".","glob":"src/**"}),
        json!({"pattern":".","glob":"!.env*"}),
        json!({"pattern":".","glob":".env.example"}),
    ] {
        assert_eq!(rule(input.clone())?, "tree-read", "{input}");
    }
    assert_eq!(
        rule(json!({"pattern":".","path":"/etc/hosts"}))?,
        "outside-read"
    );
    for command in [
        "rg .",
        "grep -r . .",
        "rg -t js main",
        "rg --hidden main",
        "env rg main",
        "rg main -g \"*\"",
        "rg main | wc -l",
        "rg main -g \"!a,*.rs\"",
        // grep 的「!」是普通字符，不能当作排除。
        "grep -rn . . --include=\"*\" --include=\"!.env\"",
        "grep -rn . . --include=\"!.env\"",
        "grep -rn . . --include=\\* --include=\\!.env",
        "egrep -rn . . --include \"*\" --include \"!.env\"",
        "fgrep -rn . . --include=\".*\" --include=\"!.env\"",
        "grep -rn . . --include=\"./*v\"",
        // rg 总把 --iglob 排在 --glob 之后，-g 可用等号连接取值。
        "rg . --iglob \"*\" -g \"!.env\"",
        "rg . -g=\"*\"",
        "rg . -g \"!*.rs\" --iglob=\"*V\"",
        // 字符组、注释和末尾空白。
        "rg . -g \"[^]x]e*\"",
        "rg . -g \"[[:punct:]]e*\"",
        "rg . -g \"[.,]e*\"",
        "rg . -g \"#a\"",
        "rg . -g \".* \"",
    ] {
        assert_eq!(shell(command)?, "credential-search", "{command}");
    }
    // 条件从工作树根写起，搜索目录是其中的子目录。
    fs::create_dir(case.worktree.join("web"))?;
    fs::write(case.worktree.join("web/.npmrc"), "合成")?;
    symlink("web", case.worktree.join("site"))?;
    for command in [
        "rg . web -g \"web/*\"",
        "rg . site -g \"site/*\"",
        "grep -r . web --include=\"we*c\"",
    ] {
        assert_eq!(shell(command)?, "credential-search", "{command}");
    }
    assert_eq!(shell("rg . web -g \"src/*\"")?, "tree-read");
    for command in [
        "rg main -g \"*\" -g \\!.env -g \\!.npmrc",
        "rg main -g=\"*.rs\"",
        "grep -rn main . --include=\"*.rs\"",
        "rg -n main src",
        "rg main -g \"*.rs\"",
        "grep -rn main src",
        "grep main src/main.rs",
        "cat src/main.rs | grep main",
    ] {
        assert_eq!(shell(command)?, "tree-read", "{command}");
    }
    // 可能运行其他程序或跟随链接的选项不能放行。
    fs::remove_file(case.worktree.join("web/.npmrc"))?;
    for command in ["rg --pre sh main src", "rg -L main src", "grep -R main src"] {
        fs::remove_file(case.worktree.join(".env"))?;
        assert_eq!(shell(command)?, "unregistered", "{command}");
        fs::write(case.worktree.join(".env"), "合成")?;
    }
    Ok(())
}

// 以真实卷的打开结果为准：能打开同一文件的写法，比较时也必须相同。
#[test]
fn equivalent_file_names_share_one_rule() -> Result<()> {
    let case = Case::new()?;
    let dir = case._root.0.join("names");
    fs::create_dir(&dir)?;
    let mut known = std::collections::HashMap::new();
    let letters = || (b'a'..=b'z').map(char::from);
    let names = letters()
        .map(String::from)
        .chain(letters().flat_map(|a| letters().map(move |b| format!("{a}{b}"))))
        .chain(["ffi", "ffl"].map(String::from));
    for name in names {
        fs::write(dir.join(&name), "")?;
        known.insert(dir.join(&name).metadata()?.ino(), name);
    }
    fs::write(dir.join("pq-pq"), "")?;
    let mut found = vec![];
    // 汉字等区段没有大小写，不逐个打开。
    for c in ('\u{80}'..='\u{2fff}').chain('\u{f900}'..='\u{ffff}') {
        if let Ok(m) = dir.join(c.to_string()).metadata() {
            let name = &known[&m.ino()];
            assert_eq!(&fold(&c.to_string()), name, "{:x}", c as u32);
            found.push(c);
        }
        if dir.join(format!("pq-{c}pq")).exists() {
            assert_eq!(fold(&c.to_string()), "", "{:x}", c as u32);
        }
    }
    if dir.join("PQ").exists() {
        for c in ['ſ', 'ﬁ', 'ß', '\u{212a}'] {
            assert!(found.contains(&c), "{c}");
        }
    }
    for (name, plain) in [
        ("package.jſon", "package.json"),
        ("tsconﬁg.json", "tsconfig.json"),
        ("MaKefile", "makefile"),
        (".eſlintrc", ".eslintrc"),
        ("teﬆ", "test"),
        ("claẞ", "class"),
        ("pack\u{200d}age.json", "package.json"),
    ] {
        assert_eq!(fold(name), plain, "{name}");
    }
    Ok(())
}

#[test]
fn equivalent_file_names_do_not_bypass_rules() -> Result<()> {
    let case = Case::new()?;
    let rules = rules(&case.app.db)?;
    let mut tree = Tree::open(&case.worktree)?;
    let home = case._root.0.join("Home");
    fs::create_dir_all(home.join(".docker"))?;
    fs::write(home.join(".docker/config.json"), "合成")?;
    tree.homes.push(home.clone());
    let check = |effect: Effect| {
        judge(
            &rules,
            &[],
            &tree,
            &Ask::new("c", None, vec![effect], &V::Null),
        )
    };
    // 先核对目标不存在的情况，再建立真实文件核对一遍。
    for exists in [false, true] {
        if exists {
            for name in ["tsconfig.json", "makefile", ".credentials.json", "id_rsa"] {
                fs::write(case.worktree.join(name), "合成")?;
            }
            fs::create_dir(case.worktree.join(".husky"))?;
        }
        for name in [
            "package.jſon",
            "tsconﬁg.json",
            "tsconﬁg.build.json",
            "ma\u{212a}efile",
            ".huſky/pre-commit",
            "web/viteſt.config.ts",
            "Dockerﬁle",
        ] {
            let v = check(Effect::Write(name.into()))?;
            assert_eq!(
                (v.outcome, v.rule.as_str()),
                (Outcome::Ask, "protected"),
                "{name}"
            );
        }
        for name in ["id_rſa", ".credentialſ.json", "web/\u{212a}eychains/a"] {
            for effect in [
                Effect::Read(name.into()),
                Effect::Write(name.into()),
                Effect::Command(format!("cat {name}")),
                Effect::Command(format!("cp --from={name} x")),
                Effect::Command(format!("cat ./{name} | wc -l")),
                Effect::Command(format!("rg . {name}")),
                Effect::Search {
                    path: name.into(),
                    globs: vec![],
                },
                Effect::Search {
                    path: ".".into(),
                    globs: vec![name.into()],
                },
            ] {
                let text = format!("{effect:?}");
                let v = check(effect)?;
                assert_eq!(
                    (v.outcome, v.rule.as_str()),
                    (Outcome::Deny, "credential"),
                    "{text}"
                );
            }
        }
    }
    let at = home.join(".docker/conﬁg.jſon");
    for effect in [
        Effect::Read(at.to_string_lossy().into_owned()),
        Effect::Command(format!("cat {}", at.display())),
        Effect::Command("cat /Users/$USER/.docker/conﬁg.jſon".into()),
    ] {
        assert_eq!(check(effect)?.rule, "credential");
    }
    // 按文件编号打开时没有可比的名称，须取目录中的真实名称。
    let m = home.join(".docker/config.json").metadata()?;
    let numbered = format!("/.vol/{}/{}", m.dev(), m.ino());
    if Path::new(&numbered).canonicalize().is_ok() {
        assert_eq!(check(Effect::Read(numbered))?.rule, "credential");
    }
    // 名称等价的程序也会运行原程序。
    for (command, rule) in [
        ("ſecurity find-generic-password -s e0", "credential"),
        ("ſſh example.com", "network"),
        ("baſh -c 'git push'", "push"),
        ("ſudo git push", "push"),
    ] {
        let v = check(Effect::Command(command.into()))?;
        assert_eq!(v.rule, rule, "{command}");
    }
    // 目录中的凭据文件本身使用等价写法，--iglob 按字符折叠后仍会搜到。
    for name in [".credentials.json", "id_rsa"] {
        fs::remove_file(case.worktree.join(name))?;
    }
    fs::write(case.worktree.join("ſerver.p12"), "合成")?;
    for command in ["rg . --iglob \"s*2\"", "rg . --iglob \"?erver*\"", "rg ."] {
        let v = check(Effect::Command(command.into()))?;
        assert_eq!(v.rule, "credential-search", "{command}");
    }
    // 普通的非 ASCII 文件名不受影响。
    for name in ["说明.md", "src/straße.rs", "src/ﬁle.rs"] {
        assert_eq!(check(Effect::Write(name.into()))?.rule, "tree-write");
    }
    Ok(())
}

#[test]
fn logged_commands_omit_content_and_secrets() -> Result<()> {
    let mut case = Case::new()?;
    let tree = case.worktree.clone();
    for command in [
        "cargo test",
        "pnpm build",
        "node --test tests/policy.test.cjs tests/e2e/i18n.test.cjs",
        "cargo test policy::action::tests::same_actions_same_verdicts",
        "tsc -w src/components/RegistrationServiceFactoryTest.tsx",
        "node target/release/build/main.js --watch=false",
        "curl https://example.com",
        "curl -s https://example.com:8443/",
    ] {
        case.decide(&codex_command(command, &tree))?;
        assert_eq!(case.log()?[0]["command"], json!(command));
    }
    // 分段拼接，避免被仓库的密钥扫描误认为真实凭据。
    let bot = [
        "MTk4NjIyNDgzNDcxOTI1MjQ4",
        "Cl2FMQ",
        "ZnCjm1XVW7vRze4b7Cq4se7kKWs",
    ]
    .join(".");
    let hook = [
        "services",
        "T024BE7LD",
        "B024BE7LH",
        "aBcDeFgHiJkLmNoPqRsTuVwX",
    ]
    .join("/");
    let aws = ["wJalrXUtnFEMI", "K7MDENG", "bPxRfiCYEXAMPLEKEY"].join("/");
    let chat = ["110201543", "AAHdqTcvCH1vGWJxfSeofSAs0K5PALDsaw"].join(":");
    let uuid = "550e8400-e29b-41d4-a716-446655440000";
    let mut leaks = vec![
        ("git commit -m 绝密正文".to_owned(), "绝密"),
        ("git commit --message=hunter2".into(), "hunter2"),
        ("git commit -am hunter2".into(), "hunter2"),
        ("echo two\\ hunter2".into(), "hunter2"),
        ("deploy --password=hunter2".into(), "hunter2"),
        ("deploy -phunter2".into(), "hunter2"),
        ("deploy --user hunter2".into(), "hunter2"),
        ("deploy ghp_example".into(), "ghp_"),
        ("deploy https://hunter2@example.com".into(), "hunter2"),
        ("deploy hunter2 && cargo build".into(), "hunter2"),
        ("deploy hunter2 $EXTRA".into(), "hunter2"),
        ("https://hooks.example.com/hunter2".into(), "hunter2"),
        ("npm --otp-token hunter publish".into(), "hunter"),
        (
            "curl --oauth2-bearer hunter2.abc.def example.com".into(),
            "hunter2",
        ),
        ("curl -sSfd hunter2.abc example.com".into(), "hunter2"),
        ("curl example.com/hunter2".into(), "hunter2"),
        ("curl https://example.com/hunter2/.env".into(), "hunter2"),
        ("vault login hunter2".into(), "hunter2"),
        ("deploy --password=hunter2/.env".into(), "hunter2"),
        ("deploy --token hunter2/.env".into(), "hunter2"),
        ("deploy TOKEN:hunter2/.env".into(), "hunter2"),
        ("deploy --to=https://example.com/hunter2".into(), "hunter2"),
    ];
    for name in [
        "--token",
        "--secret",
        "--credential",
        "--bearer",
        "--access-token",
        "--client-secret",
        "--api-key",
        "--secret-key",
        "--auth",
        "--pwd",
        "-token",
        "-passin",
    ] {
        leaks.push((format!("deploy {name} hunter2"), "hunter2"));
        leaks.push((format!("deploy {name}=hunter2"), "hunter2"));
    }
    for name in ["TOKEN", "DB_PASS", "API_KEY"] {
        leaks.push((format!("{name}=hunter2 deploy"), "hunter2"));
        leaks.push((format!("deploy {name}:hunter2"), "hunter2"));
    }
    for text in [&bot, &hook, &aws, &chat, uuid] {
        for command in [
            format!("deploy {text}"),
            format!("deploy --to {text}"),
            format!("deploy --to={text}"),
            format!("curl hooks.example.com/{text}"),
            format!("curl https://hooks.example.com/{text}"),
            format!("curl {text}"),
            format!("deploy {text}/.env"),
            format!("{text}/deploy"),
        ] {
            leaks.push((command, text));
        }
    }
    // 直接核对落库内容，记录中的任何一列都不能含有取值。
    for (command, secret) in &leaks {
        for ask in [
            codex_command(command, &tree),
            claude("Bash", json!({"command":command})),
        ] {
            let seq = case.decide(&ask)?.seq;
            let row = &case.log()?[0];
            assert_eq!(row["seq"], seq);
            assert_eq!(row["command"], V::Null, "{command}");
            assert_eq!(row["approvable"], 0, "{command}");
            let text = row.to_string().to_lowercase();
            assert!(!text.contains(&secret.to_lowercase()), "{command} {text}");
        }
    }
    // 网址只留主机。
    case.decide(&codex_command(
        &format!("curl https://hooks.example.com/{hook}"),
        &tree,
    ))?;
    assert_eq!(case.log()?[0]["target"], "hooks.example.com");
    // 规则损坏时判不出联网，仍不能记下路径。
    case.app
        .db
        .execute("update policy set enabled=0 where policy_id='action'", [])?;
    case.decide(&codex_command("curl example.com/hunter2", &tree))?;
    let row = &case.log()?[0];
    assert_eq!((&row["rule"], &row["command"]), (&json!("rules"), &V::Null));
    Ok(())
}

#[test]
fn permit_is_bound_and_single_use() -> Result<()> {
    let mut case = Case::new()?;
    let tree = case.worktree.clone();
    let ask = codex_command("cargo test", &tree);
    let first = case.decide(&ask)?;
    assert_eq!(first.verdict.outcome, Outcome::Ask);
    case.rule("allow", first.seq)?;
    assert!(case.rule("allow", first.seq).is_err());
    assert_eq!(case.log()?[0]["granted"], 1);

    // 改参数、换供应商、换工作树都不匹配这份许可。
    let changed = codex_command("cargo test --all", &tree);
    assert_eq!(case.decide(&changed)?.verdict.outcome, Outcome::Ask);
    let other = Scope {
        provider: "claude",
        ..case.scope()
    };
    assert_eq!(
        other.decide(&case.app.db, &ask, true)?.verdict.outcome,
        Outcome::Ask
    );
    let copy = case._root.0.join("copy");
    fs::create_dir(&copy)?;
    let moved = Scope {
        worktree: &copy,
        ..case.scope()
    };
    assert_ne!(
        moved.decide(&case.app.db, &ask, true)?.verdict.outcome,
        Outcome::Allow
    );
    // 同一路径换成新目录后，仍不能沿用。
    let kept = case._root.0.join("kept");
    fs::rename(&tree, &kept)?;
    fs::create_dir(&tree)?;
    assert_eq!(case.decide(&ask)?.verdict.outcome, Outcome::Ask);
    fs::remove_dir(&tree)?;
    fs::rename(&kept, &tree)?;

    let used = case.decide(&ask)?;
    assert_eq!(used.verdict.outcome, Outcome::Allow);
    assert!(used.permit.is_some());
    assert_eq!(case.decide(&ask)?.verdict.outcome, Outcome::Ask);

    // 撤权后立即失效。
    let seq = case.decide(&ask)?.seq;
    case.rule("allow", seq)?;
    case.rule("revoke", seq)?;
    assert!(case.rule("revoke", seq).is_err());
    let again = case.decide(&ask)?;
    assert_eq!(again.verdict.outcome, Outcome::Ask);

    // 到期的许可和到期的执行范围。
    let digest: String = case.app.db.query_row(
        "select digest from action_log where seq=?",
        [again.seq],
        |r| r.get(0),
    )?;
    case.app.db.execute(
        "insert into decision values('expired','local',?1,'action',?2,null,?3,?4,null,1,?5,1,null)",
        params![case.project, digest, case.attempt, case.control, now() - 1],
    )?;
    assert_eq!(case.decide(&ask)?.verdict.outcome, Outcome::Ask);
    let late = Scope {
        expires: now() - 1,
        ..case.scope()
    };
    assert_eq!(
        late.decide(&case.app.db, &ask, true)?.verdict.rule,
        "expired"
    );
    // 拒绝项和内容未完整展示的请求没有批准入口。
    for ask in [
        codex_command("git push", &tree),
        codex_command("deploy --password=hunter2", &tree),
    ] {
        let seq = case.decide(&ask)?.seq;
        assert!(case.rule("allow", seq).is_err());
        assert!(case.rule("register", seq).is_err());
    }
    Ok(())
}

#[test]
fn pause_and_revocation_stop_the_next_action() -> Result<()> {
    let mut case = Case::new()?;
    let tree = case.worktree.clone();
    let read = codex_command("cat src/main.rs", &tree);
    let test = codex_command("cargo test", &tree);
    assert_eq!(case.decide(&read)?.verdict.outcome, Outcome::Allow);
    let seq = case.decide(&test)?.seq;
    case.rule("allow", seq)?;
    let other = case.decide(&codex_command("cargo build", &tree))?.seq;
    case.rule("allow", other)?;
    case.call("pause", json!({"enabled":true,"rev":case.control}))?;
    // 暂停期间不能批准，但可以撤权和恢复规则。
    case.rule("revoke", other)?;
    case.call("actionRule", json!({"op":"repair"}))?;
    for ask in [&read, &test] {
        let v = case.decide(ask)?.verdict;
        assert_eq!((v.outcome, v.rule.as_str()), (Outcome::Deny, "paused"));
    }
    assert!(case.rule("allow", seq).is_err());
    let rev = board::control(&case.app.db, &case.project)?.0;
    case.call("pause", json!({"enabled":false,"rev":rev}))?;
    // 恢复产生新代次，旧范围与旧许可都不能继续使用。
    assert_eq!(case.decide(&read)?.verdict.rule, "control");
    case.control = board::control(&case.app.db, &case.project)?.0;
    assert_eq!(case.decide(&test)?.verdict.outcome, Outcome::Ask);
    assert_eq!(case.decide(&read)?.verdict.outcome, Outcome::Allow);

    assert_eq!(
        case.scope()
            .decide(&case.app.db, &read, false)?
            .verdict
            .rule,
        "revoked"
    );
    let stale = Scope {
        revision: 2,
        ..case.scope()
    };
    assert_eq!(stale.alive(&case.app.db, true)?.unwrap().0, "revision");
    let seq = case.decide(&test)?.seq;
    case.rule("allow", seq)?;
    case.app
        .db
        .execute("update lease set revoked_at=1 where revoked_at is null", [])?;
    for ask in [&read, &test] {
        assert_eq!(case.decide(ask)?.verdict.rule, "revoked");
    }
    let log = case.log()?;
    assert_eq!(log[0]["target"], "cargo test");
    assert_eq!(log[0]["reason"], "执行许可已撤销或失效");
    Ok(())
}

#[test]
fn registered_commands_belong_to_one_project() -> Result<()> {
    let mut case = Case::new()?;
    let tree = case.worktree.clone();
    let ask = codex_command("cargo test", &tree);
    let seq = case.decide(&ask)?.seq;
    let network = case
        .decide(&codex_command("curl https://example.com", &tree))?
        .seq;
    assert!(case.rule("register", network).is_err());
    // 子目录中的请求可以允许一次，不能登记。
    let nested = case
        .decide(&codex_command("cargo test", &tree.join("src")))?
        .seq;
    assert!(case.rule("register", nested).is_err());
    case.rule("allow", nested)?;
    case.rule("register", seq)?;
    let same = Scope {
        provider: "claude",
        ..case.scope()
    };
    let bash = claude("Bash", json!({"command":"cargo test"}));
    let v = same.decide(&case.app.db, &bash, true)?.verdict;
    assert_eq!((v.outcome, v.rule.as_str()), (Outcome::Allow, "command"));
    let longer = codex_command("cargo test --all", &tree);
    assert_eq!(case.decide(&longer)?.verdict.outcome, Outcome::Ask);
    assert!(registered(&case.app.db, "其他项目")?.is_empty());
    let rule = case.call("actions", json!({"id":case.task}))?["commands"][0].clone();
    assert_eq!(rule["command"], json!(["cargo", "test"]));
    case.call("actionRule", json!({"op":"remove","rule":rule["id"]}))?;
    assert_eq!(case.decide(&ask)?.verdict.outcome, Outcome::Ask);
    Ok(())
}

#[test]
fn damaged_rules_stop_dispatch_until_repaired() -> Result<()> {
    let mut case = Case::new()?;
    let read = codex_command("cat src/main.rs", &case.worktree);
    let next = case.call("create", json!({"title":"后续","exercise":true}))?["id"].clone();
    case.call("ready", json!({"id":next,"rev":1}))?;
    for sql in [
        "delete from policy where policy_id='action'",
        "update policy set integrity='x' where policy_id='action'",
        "update policy set enabled=0 where policy_id='action'",
        "insert into policy select policy_id,2,source,protected_scope,integrity,1 from policy where policy_id='action'",
        "update policy set integrity='x' where policy_id='preview'",
        "delete from policy where policy_id='ordinary'",
        "update policy set enabled=0 where policy_id='ordinary'",
        "update policy set integrity='x' where policy_id='ordinary'",
        "insert into policy select policy_id,2,source,protected_scope,integrity,1 from policy where policy_id='ordinary'",
        "delete from policy where policy_id='action'",
    ] {
        case.app.db.execute(sql, [])?;
        let error = case.call("run", json!({"id":next})).unwrap_err();
        assert!(error.to_string().contains("恢复内置规则"), "{sql} {error}");
        assert_eq!(case.call("read", json!({}))?["guarded"], false);
        let v = case.decide(&read)?.verdict;
        assert_eq!(
            (v.outcome, v.rule.as_str()),
            (Outcome::Deny, "rules"),
            "{sql}"
        );
        case.call("actionRule", json!({"op":"repair"}))?;
        assert_eq!(case.call("read", json!({}))?["guarded"], true);
        assert_eq!(case.decide(&read)?.verdict.outcome, Outcome::Allow, "{sql}");
    }
    case.call("run", json!({"id":next}))?;
    Ok(())
}

#[test]
fn upgrades_install_rules_once() -> Result<()> {
    for older in [storage::fixture_v5, storage::fixture_v3] {
        let case = Case::new()?;
        let Case { app, _root, .. } = case;
        let data = app.root.clone();
        older(&app.db)?;
        // 早期实例没有普通任务策略。
        app.db
            .execute("delete from policy where policy_id='ordinary'", [])?;
        drop(app);
        let app = App::open(data.clone())?;
        assert!(intact(&app.db)?);
        // 重启不会悄悄补回被删的规则。
        app.db
            .execute("delete from policy where policy_id='action'", [])?;
        drop(app);
        let app = App::open(data)?;
        assert!(!intact(&app.db)?);
    }
    Ok(())
}

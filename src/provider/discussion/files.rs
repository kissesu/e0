// 提供给 Codex 讨论的读取工具，与 Claude 的 Read、Glob、Grep 对应。由 e0 在本进程内读取，
// 不启动任何程序，也没有写入操作。
use super::*;
use std::time::Instant;

const TEXT: usize = 60_000;
const LINES: u64 = 2000;
const FILE: u64 = 20 * 1024 * 1024;
const NAMES: usize = 1000;
const HITS: usize = 200;
const TIME: Duration = Duration::from_secs(10);
// 逐层列出和搜索时略过。指定其中的路径仍可读取。
const SKIP: [&str; 3] = [".git", "node_modules", "target"];

pub const GUIDE: &str =
    "本会话没有命令行，也不能修改文件。查看文件用 e0_list、e0_search 和 e0_read。";

pub fn specs() -> V {
    let text = |about: &str| json!({"type":"string","description":about});
    let tool = |name: &str, about: &str, fields: V, needed: V| {
        json!({"type":"function","name":name,"description":about,"inputSchema":{
            "type":"object","properties":fields,"required":needed,"additionalProperties":false}})
    };
    let path = "相对项目目录的路径，也可以是绝对路径";
    let name = "只看文件名匹配的文件，可用 * 和 ?，例如 *.rs";
    json!([
        tool(
            "e0_read",
            "读取一个文本文件，返回带行号的内容。",
            json!({"path":text(path),
                "start":{"type":"integer","description":"起始行，从 1 开始"},
                "lines":{"type":"integer","description":"最多读取多少行，默认 2000"}}),
            json!(["path"])
        ),
        tool(
            "e0_list",
            "列出目录及其子目录中的文件，略过 .git、node_modules 和 target。",
            json!({"path":text(path),"name":text(name)}),
            json!([])
        ),
        tool(
            "e0_search",
            "在文件中查找一段文字，不区分大小写，返回路径、行号和所在行。",
            json!({"text":text("要查找的文字，按原样匹配"),"path":text(path),"name":text(name)}),
            json!(["text"])
        ),
    ])
}
// 活动记录中的名称和对象，与 Claude 一致。
pub fn describe(tool: &str, args: &V) -> (&'static str, String) {
    let (name, key) = match tool {
        "e0_read" => ("Read", "path"),
        "e0_list" => ("Glob", "name"),
        "e0_search" => ("Grep", "text"),
        _ => ("未知工具", ""),
    };
    let target = [key, "path"].iter().find_map(|k| args[*k].as_str());
    (name, target.unwrap_or_default().to_owned())
}

pub fn call(talk: &Talk, tool: &str, args: &V) -> Result<String> {
    let path = resolve(talk, args["path"].as_str().unwrap_or("."))?;
    let name = args["name"].as_str().filter(|n| !n.is_empty());
    match tool {
        "e0_read" => read(
            &path,
            args["start"].as_u64().unwrap_or(1).max(1),
            args["lines"].as_u64().unwrap_or(LINES).clamp(1, LINES),
        ),
        "e0_list" => list(&path, name),
        "e0_search" => {
            let text = args["text"].as_str().unwrap_or_default();
            if text.is_empty() {
                return Err("缺少要查找的文字".into());
            }
            search(&path, name, text)
        }
        _ => Err("没有这个工具".into()),
    }
}

// 绑定仓库后与 Claude 的 Read 相同，本人能读的文件都能读。未绑定时只能读本项目的附件。
fn resolve(talk: &Talk, path: &str) -> Result<PathBuf> {
    let found = talk
        .dir
        .join(path)
        .canonicalize()
        .map_err(|_| format!("找不到 {path}"))?;
    if !talk.read && !found.starts_with(talk.dir.canonicalize()?) {
        return Err("用户还没有绑定仓库，只能读取附件".into());
    }
    Ok(found)
}
// 只打开普通文件。管道和设备可能一直不返回。
fn load(path: &Path, limit: u64) -> Result<String> {
    let meta = path.metadata()?;
    if !meta.is_file() {
        return Err("不是普通文件".into());
    }
    if meta.len() > limit {
        return Err("文件过大".into());
    }
    let mut raw = Vec::new();
    fs::File::open(path)?.take(limit).read_to_end(&mut raw)?;
    if raw.contains(&0) {
        return Err("不是文本文件".into());
    }
    Ok(String::from_utf8_lossy(&raw).into_owned())
}

fn read(path: &Path, start: u64, lines: u64) -> Result<String> {
    let text = load(path, FILE)?;
    let mut out = String::new();
    let mut rows = (1..).zip(text.lines()).skip(start as usize - 1);
    for (n, line) in rows.by_ref().take(lines as usize) {
        let row = format!("{n}\t{line}\n");
        if out.len() + row.len() > TEXT {
            if out.is_empty() {
                // 单行就超过上限时给出开头，再从下一行继续。
                out.extend(row.chars().take(TEXT / 4));
                out.push_str(&format!("\n第 {n} 行过长，只显示开头\n"));
            } else {
                out.push_str(&format!("还有内容，从第 {n} 行继续读取\n"));
            }
            return Ok(out);
        }
        out.push_str(&row);
    }
    if let Some((n, _)) = rows.next() {
        out.push_str(&format!("还有内容，从第 {n} 行继续读取\n"));
    }
    if out.is_empty() {
        out.push_str(if text.is_empty() {
            "文件是空的"
        } else {
            "这一行之后没有内容"
        });
    }
    Ok(out)
}

fn matches(pattern: &str, name: &str) -> bool {
    let (p, n): (Vec<_>, Vec<_>) = (pattern.chars().collect(), name.chars().collect());
    let (mut i, mut j, mut star) = (0, 0, None);
    while j < n.len() {
        if p.get(i) == Some(&'*') {
            star = Some((i, j));
            i += 1;
        } else if p.get(i).is_some_and(|c| *c == '?' || *c == n[j]) {
            (i, j) = (i + 1, j + 1);
        } else if let Some((at, from)) = star {
            star = Some((at, from + 1));
            (i, j) = (at + 1, from + 1);
        } else {
            return false;
        }
    }
    p[i..].iter().all(|c| *c == '*')
}
// 逐个交给 visit，返回假时停止。不跟随链接，读不了的目录略过。返回是否看完。
fn walk(root: &Path, name: Option<&str>, mut visit: impl FnMut(&Path) -> bool) -> bool {
    let start = Instant::now();
    let mut dirs = vec![root.to_owned()];
    while let Some(dir) = dirs.pop() {
        let mut entries: Vec<_> = fs::read_dir(&dir).into_iter().flatten().flatten().collect();
        entries.sort_by_key(|e| e.file_name());
        let mut inner = Vec::new();
        for e in entries {
            if start.elapsed() > TIME {
                return false;
            }
            let Ok(kind) = e.file_type() else { continue };
            let title = e.file_name();
            let title = title.to_string_lossy();
            if kind.is_dir() && !SKIP.contains(&&*title) {
                inner.push(e.path());
            } else if kind.is_file() && name.is_none_or(|p| matches(p, &title)) && !visit(&e.path())
            {
                return false;
            }
        }
        dirs.extend(inner.into_iter().rev());
    }
    true
}
fn finish(out: String, all: bool) -> String {
    match (out.is_empty(), all) {
        (true, true) => "没有找到".into(),
        (_, true) => out,
        (_, false) => out + "结果未列全，请缩小范围\n",
    }
}
fn list(root: &Path, name: Option<&str>) -> Result<String> {
    if !root.is_dir() {
        return Err("不是目录".into());
    }
    let (mut out, mut count) = (String::new(), 0);
    let all = walk(root, name, |path| {
        if count == NAMES || out.len() > TEXT {
            return false;
        }
        count += 1;
        let short = path.strip_prefix(root).unwrap_or(path);
        out.push_str(&format!("{}\n", short.display()));
        true
    });
    Ok(finish(out, all))
}
fn search(root: &Path, name: Option<&str>, text: &str) -> Result<String> {
    let wanted = text.to_lowercase();
    let (mut out, mut count) = (String::new(), 0);
    let mut look = |path: &Path| {
        let Ok(body) = load(path, FILE / 10) else {
            return true;
        };
        let short = path
            .strip_prefix(root)
            .ok()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(path);
        for (n, line) in (1..).zip(body.lines()) {
            if !line.to_lowercase().contains(&wanted) {
                continue;
            }
            if count == HITS || out.len() > TEXT {
                return false;
            }
            count += 1;
            let line: String = line.trim().chars().take(300).collect();
            out.push_str(&format!("{}:{n}: {line}\n", short.display()));
        }
        true
    };
    let all = if root.is_dir() {
        walk(root, name, look)
    } else {
        look(root)
    };
    Ok(finish(out, all))
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Temp(PathBuf);
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn reads_lists_and_searches_without_touching_files() -> Result<()> {
        let dir = Temp(test_dir().join(format!("e0-files-{}", id())));
        let repo = dir.0.join("repo");
        fs::create_dir_all(repo.join("src"))?;
        fs::create_dir_all(repo.join("target"))?;
        fs::write(repo.join("README.md"), "第一行\nNeedle 在这里\n")?;
        fs::write(repo.join("src/a.rs"), "let needle = 1;\n")?;
        fs::write(repo.join("target/b.rs"), "needle")?;
        fs::write(repo.join("bin"), [0, 1])?;
        fs::write(repo.join("long"), "行\n".repeat(2500))?;
        fs::write(repo.join("wide"), "宽".repeat(TEXT))?;
        fs::write(dir.0.join("outside"), "仓库外")?;
        std::os::unix::fs::symlink("..", repo.join("up"))?;
        let mut talk = super::super::tests::talk("codex", None);
        talk.dir = repo.clone();
        let run = |talk: &Talk, tool: &str, args: V| call(talk, tool, &args);

        let text = run(&talk, "e0_read", json!({"path":"README.md"}))?;
        assert_eq!(text, "1\t第一行\n2\tNeedle 在这里\n");
        let text = run(&talk, "e0_read", json!({"path":"README.md","start":2}))?;
        assert_eq!(text, "2\tNeedle 在这里\n");
        assert!(run(&talk, "e0_read", json!({"path":"long"}))?.ends_with("从第 2001 行继续读取\n"));
        assert!(run(&talk, "e0_read", json!({"path":"wide"}))?.contains("第 1 行过长"));
        for (name, found) in [("*.??", "README.md\nsrc/a.rs\n"), ("a*s", "src/a.rs\n")] {
            assert_eq!(run(&talk, "e0_list", json!({"name":name}))?, found);
        }
        assert_eq!(
            run(&talk, "e0_search", json!({"text":"NEEDLE"}))?,
            "README.md:2: Needle 在这里\nsrc/a.rs:1: let needle = 1;\n"
        );
        assert_eq!(run(&talk, "e0_search", json!({"text":"没有"}))?, "没有找到");
        for (tool, args) in [
            ("e0_read", json!({"path":"bin"})),
            ("e0_read", json!({"path":"src"})),
            ("e0_read", json!({"path":"missing"})),
            ("e0_write", json!({"path":"README.md"})),
        ] {
            assert!(run(&talk, tool, args).is_err(), "{tool}");
        }

        // 绑定后可读取本人能读的其他文件，未绑定时不能离开附件目录，链接也不行。
        let outside = json!({"path":dir.0.join("outside")});
        assert_eq!(run(&talk, "e0_read", outside.clone())?, "1\t仓库外\n");
        talk.read = false;
        for args in [
            outside,
            json!({"path":"../outside"}),
            json!({"path":"up/outside"}),
        ] {
            assert!(run(&talk, "e0_read", args).is_err());
        }
        assert!(run(&talk, "e0_read", json!({"path":"README.md"})).is_ok());
        Ok(())
    }
}

// 内容搜索会读出范围内的文件。先看文件名条件是否专找凭据，再查目录中实际会搜到的凭据文件。
// 判断条件时宁可多算：正向条件不区分大小写、不限层级，排除条件只认明确写出的文件名。
use super::*;

const LIMIT: usize = 20_000;

pub fn judge(rules: &V, tree: &Tree, base: &Path, raw: &str, globs: &[String]) -> Result<Verdict> {
    let found = file(rules, tree, base, raw, false)?;
    if found.outcome == Outcome::Deny {
        return Ok(found);
    }
    let Ok(at) = tree.locate(base, raw) else {
        return Ok(found);
    };
    if let Some(name) = globs.iter().find_map(|g| aimed(rules, g)) {
        let target = tree.show(&at.real.join(name));
        return verdict(rules, "credential", "credential", target);
    }
    if !at.real.is_dir() {
        return Ok(found);
    }
    // 不跟随链接，与两家搜索工具的默认行为一致。读不到的目录，客户端以同一用户也读不到。
    let mut rest = vec![(at.real.clone(), false)];
    let mut seen = 0;
    while let Some((dir, private)) = rest.pop() {
        let private = private || tree.stored(rules, &dir);
        for entry in fs::read_dir(&dir).into_iter().flatten().flatten() {
            seen += 1;
            if seen > LIMIT {
                return verdict(rules, "search-wide", "read", found.target);
            }
            let path = entry.path();
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if kind.is_dir() {
                if entry.file_name() != ".git" {
                    rest.push((path, private));
                }
            } else if kind.is_file()
                && (private || tree.named(rules, &path))
                && covers(globs, &tree.names(&at, &path)?)
            {
                let target = tree.show(&path);
                return verdict(rules, "credential-search", "credential", target);
            }
        }
    }
    Ok(found)
}

impl Tree {
    // 条件可能从工作树根写起，也可能经链接目录写起，因此给出实际路径和请求中的路径。
    fn names(&self, root: &Located, path: &Path) -> Result<[PathBuf; 2]> {
        let rest = path.strip_prefix(&root.real)?;
        Ok([&root.real, &root.plain].map(|dir| {
            [&self.real, &self.given]
                .into_iter()
                .find_map(|tree| dir.strip_prefix(tree).ok())
                .unwrap_or(dir)
                .join(rest)
        }))
    }
}

// grep 的 --include 只有正向含义，「!」和花括号都是普通字符，「*」还能跨越目录。
// 除原条件外再按末段放宽一次，宁可多算。
fn include(glob: &str) -> Vec<String> {
    if glob.contains(['!', '{', '}', '\\']) {
        return vec!["*".into()];
    }
    let tail = glob.rsplit(['*', '?', '/', '[', ']']).next();
    vec![glob.into(), format!("*{}", tail.unwrap_or_default())]
}

pub struct Arguments {
    pub simple: bool,
    pub roots: Vec<String>,
    pub globs: Vec<String>,
}
// 命令行搜索的参数。含未列出的选项时不算简单搜索，并补查当前目录，避免把选项的取值误当成目录。
pub fn arguments(name: &str, args: &[String]) -> Arguments {
    let known = if name == "rg" {
        "nilcwoHFvsx"
    } else {
        "nilcwoHhFEvsxr"
    };
    let (mut simple, mut recursive, mut pattern) = (true, name == "rg", false);
    let (mut words, mut globs, mut late) = (vec![], vec![], vec![]);
    let mut args = args.iter();
    while let Some(word) = args.next() {
        let (flag, value) = match word.split_once('=') {
            Some((flag, value)) => (flag, Some(value)),
            None => (word.as_str(), None),
        };
        // 两类工具的条件语义不同，只认各自的选项。
        let list = match (name == "rg", flag) {
            (true, "-g" | "--glob") => Some(&mut globs),
            // rg 不看先后，总把 --iglob 排在 --glob 之后。
            (true, "--iglob") => Some(&mut late),
            (false, "--include") => Some(&mut globs),
            _ => None,
        };
        if word == "--" {
            words.extend(args.by_ref().cloned());
        } else if let Some(list) = list {
            let glob = value.map(str::to_owned).or_else(|| args.next().cloned());
            if name == "rg" {
                list.extend(glob);
            } else {
                list.extend(glob.iter().flat_map(|g| include(g)));
            }
        } else if let Some(glob) = word.strip_prefix("-g").filter(|_| name == "rg") {
            globs.push(glob.to_owned());
        } else if word == "-e" {
            pattern = true;
            args.next();
        } else if word.len() > 1
            && let Some(flags) = word.strip_prefix('-')
        {
            recursive |= flags.contains(['r', 'R']);
            simple &= flags.chars().all(|c| known.contains(c));
        } else {
            words.push(word.clone());
        }
    }
    let mut roots = words.split_off(usize::from(!pattern).min(words.len()));
    if !simple || roots.is_empty() && recursive {
        roots.push(".".into());
    }
    globs.append(&mut late);
    Arguments {
        simple,
        roots,
        globs,
    }
}

enum Token {
    Many,
    One,
    Char(char),
}
fn tokens(text: &str) -> Vec<Token> {
    let mut out = vec![];
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        rest = &rest[c.len_utf8()..];
        out.push(match c {
            '*' => Token::Many,
            '?' => Token::One,
            // 字符组内可再含「]」，边界难以确定。从「[」到最后一个「]」按任意内容处理。
            '[' => {
                rest = rest.rfind(']').map_or("", |end| &rest[end + 1..]);
                Token::Many
            }
            c => Token::Char(c),
        });
    }
    out
}
// 带回溯的通配匹配，字符和路径层级共用。
fn wild<P, N>(p: &[P], n: &[N], many: impl Fn(&P) -> bool, one: impl Fn(&P, &N) -> bool) -> bool {
    let (mut i, mut j, mut back) = (0, 0, None);
    while j < n.len() {
        if i < p.len() && many(&p[i]) {
            back = Some((i, j));
            i += 1;
        } else if i < p.len() && one(&p[i], &n[j]) {
            i += 1;
            j += 1;
        } else if let Some((from, at)) = back {
            back = Some((from, at + 1));
            i = from + 1;
            j = at + 1;
        } else {
            return false;
        }
    }
    p[i..].iter().all(many)
}
fn fits(pattern: &str, name: &str) -> bool {
    wild(
        &tokens(pattern),
        &name.chars().collect::<Vec<_>>(),
        |t| matches!(t, Token::Many),
        |t, c| match t {
            Token::Char(p) => p == c,
            _ => true,
        },
    )
}

// 展开花括号。含转义、不成对或过多时返回空，由调用方按最宽的情况处理。
fn spread(glob: &str) -> Option<Vec<String>> {
    if glob.contains('\\') {
        return None;
    }
    let mut out = vec![];
    let mut rest = vec![glob.to_owned()];
    while let Some(text) = rest.pop() {
        if out.len() + rest.len() > 256 {
            return None;
        }
        // 取最内层的一组，嵌套的外层留到下一轮。
        let Some(end) = text.find('}') else {
            if text.contains('{') {
                return None;
            }
            out.push(text);
            continue;
        };
        let start = text[..end].rfind('{')?;
        for part in text[start + 1..end].split(',') {
            rest.push(format!("{}{part}{}", &text[..start], &text[end + 1..]));
        }
    }
    Some(out)
}

// 条件是否专找凭据文件。文件尚不存在时也拒绝，与直接读取同名文件一致。
fn aimed(rules: &V, glob: &str) -> Option<String> {
    let rules = &rules["credentials"];
    if glob.starts_with('!') {
        return None;
    }
    let names = rules["names"].as_array()?;
    for text in spread(&fold(glob.trim_end()))? {
        for part in text.split('/') {
            if listed(&rules["except"], part) {
                continue;
            }
            // 「*.json」这类宽条件也能匹配凭据，但并非专找，留给目录检查。
            let plain = tokens(part)
                .iter()
                .filter(|t| matches!(t, Token::Char(_)))
                .count();
            for name in names.iter().filter_map(V::as_str) {
                let sample = name.replace('*', "x");
                if like(name, part) || fits(part, &sample) && plain * 2 >= sample.len() {
                    return Some(name.into());
                }
            }
        }
    }
    None
}

// rg 的 --iglob 逐字符折叠大小写。只换单个字符，不改变长度，「?」仍对应一个字符。
fn single(text: &str) -> String {
    fn one(c: char, mut to: impl Iterator<Item = char>) -> char {
        to.next().filter(|_| to.next().is_none()).unwrap_or(c)
    }
    text.chars()
        .map(|c| one(c, c.to_lowercase()))
        .map(|c| one(c, c.to_uppercase()))
        .map(|c| one(c, c.to_lowercase()))
        .collect()
}

// 后写的条件优先。没有正向条件时，未被排除的文件都会搜到。
fn covers(globs: &[String], paths: &[PathBuf]) -> bool {
    let name = paths[0].file_name().unwrap_or_default().to_string_lossy();
    let name = name.as_ref();
    let small = paths
        .iter()
        .map(|p| {
            p.components()
                .map(|c| single(&c.as_os_str().to_string_lossy()))
                .collect::<Vec<_>>()
        })
        .collect::<Vec<_>>();
    let mut covered = globs.iter().all(|g| g.starts_with('!'));
    for glob in globs {
        if let Some(text) = glob.strip_prefix('!') {
            if !text.contains(['/', '['])
                && spread(text).is_some_and(|list| list.iter().any(|p| fits(p, name)))
            {
                covered = false;
            }
        } else {
            // rg 忽略以「#」开头的条件和末尾空白。字符组里混有分隔符时无法拆分，按全部匹配处理。
            let glob = single(glob.trim_end());
            let vague =
                glob.starts_with('#') || glob.contains('[') && glob.contains(['/', '{', ',']);
            covered |= vague
                || spread(&glob).is_none_or(|list| {
                    list.iter().any(|text| {
                        // 前后各补一层「**」，匹配任一层目录即视为包含其中的文件。
                        let parts = std::iter::once("**")
                            .chain(text.split('/').filter(|s| !s.is_empty() && *s != "."))
                            .chain(["**"])
                            .collect::<Vec<_>>();
                        small
                            .iter()
                            .any(|path| wild(&parts, path, |p| *p == "**", |p, n| fits(p, n)))
                    })
                });
        }
    }
    covered
}

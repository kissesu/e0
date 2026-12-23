// 执行记录写入数据库前的脱敏。只能识别常见格式，普通单词形式的口令无法辨认。
const HIDDEN: &str = "【已隐去】";
const NAMES: [&str; 14] = [
    "token",
    "secret",
    "password",
    "passwd",
    "passphrase",
    "api_key",
    "api-key",
    "apikey",
    "access_key",
    "accesskey",
    "private_key",
    "privatekey",
    "credential",
    "authorization",
];
// 常见服务的密钥前缀与最短长度。
const PREFIXES: [(&str, usize); 16] = [
    ("sk-", 20),
    ("sk_", 20),
    ("rk_", 20),
    ("ghp_", 20),
    ("gho_", 20),
    ("ghu_", 20),
    ("ghs_", 20),
    ("ghr_", 20),
    ("github_pat_", 20),
    ("glpat-", 16),
    ("npm_", 20),
    ("xox", 16),
    ("AKIA", 20),
    ("ASIA", 20),
    ("AIza", 30),
    ("eyJ", 30),
];

// 私钥跨越多行，因此同一段输出要用同一个实例按行处理。
#[derive(Default)]
pub struct Redactor {
    key: bool,
}

fn quote(c: char) -> bool {
    matches!(c, '"' | '\'' | '`')
}
fn secret(run: &str) -> bool {
    run.split('/').any(|part| {
        PREFIXES
            .iter()
            .any(|(prefix, size)| part.len() >= *size && part.starts_with(prefix))
            || part.split('.').any(|v| {
                v.len() >= 32
                    && v.bytes().any(|b| b.is_ascii_lowercase())
                    && v.bytes().any(|b| b.is_ascii_uppercase())
                    && v.bytes().any(|b| b.is_ascii_digit())
            })
    })
}
fn named(run: &str) -> bool {
    let name = run.to_ascii_lowercase();
    !name.contains('/') && NAMES.iter().any(|n| name.contains(n))
}
// 名称后面的取值范围。支持等号、冒号、JSON 引号和命令行参数。
fn value(text: &[char], name: &str, at: usize) -> Option<(usize, usize)> {
    let skip = |mut i: usize, more: &str| {
        while text
            .get(i)
            .is_some_and(|&c| quote(c) || matches!(c, ' ' | '\\') || more.contains(c))
        {
            i += 1;
        }
        i
    };
    let mark = skip(at, "");
    let start = if matches!(text.get(mark), Some(':' | '=' | '：')) {
        skip(mark, ":=>：")
    } else if name.starts_with('-') && mark > at {
        mark
    } else {
        return None;
    };
    // 认证头的取值含方案名和空格，整行隐去。
    let name = name.to_ascii_lowercase();
    let whole = name.contains("authorization");
    let close = Some(text[start - 1]).filter(|&c| quote(c));
    let end = text[start..]
        .iter()
        .position(|&c| match close {
            Some(q) => c == q,
            None => quote(c) || !whole && c.is_whitespace(),
        })
        .map_or(text.len(), |n| start + n);
    let found: String = text[start..end].iter().collect();
    let found = found.trim_end_matches([',', ';', ')', '}']);
    let plain = matches!(
        found,
        "" | "true" | "false" | "null" | "None" | "undefined" | "string"
    ) || name.ends_with("tokens") && found.parse::<f64>().is_ok();
    (!plain).then_some((start, end))
}

impl Redactor {
    pub fn text(&mut self, text: &str) -> String {
        text.split_inclusive('\n').map(|l| self.line(l)).collect()
    }
    fn line(&mut self, line: &str) -> String {
        let (mut rest, end) = line.strip_suffix('\n').map_or((line, ""), |l| (l, "\n"));
        let mut out = String::new();
        loop {
            if self.key {
                let Some(at) = rest.find("-----END") else {
                    return out + end;
                };
                rest = rest[at + 8..].split_once("-----").map_or("", |v| v.1);
                self.key = false;
            }
            let begin = rest
                .find("-----BEGIN")
                .filter(|&at| rest[at..].contains("PRIVATE KEY"));
            let Some(at) = begin else {
                scan(rest, &mut out);
                return out + end;
            };
            scan(&rest[..at], &mut out);
            out.push_str(HIDDEN);
            rest = rest[at + 10..]
                .split_once("PRIVATE KEY")
                .map_or("", |v| v.1);
            self.key = true;
        }
    }
}

// 去掉终端控制字符，避免颜色代码把密钥拆开。
fn printable(text: &str) -> Vec<char> {
    let mut out = Vec::new();
    let mut input = text.chars().peekable();
    while let Some(c) = input.next() {
        if c == '\u{1b}' && input.next_if_eq(&'[').is_some() {
            for c in input.by_ref() {
                if ('@'..='~').contains(&c) {
                    break;
                }
            }
        } else if !c.is_control() || c == '\t' {
            out.push(c);
        }
    }
    out
}
fn scan(text: &str, out: &mut String) {
    let text = printable(text);
    let word = |c: char| c.is_ascii_alphanumeric() || "_-.~+/%".contains(c);
    let mut i = 0;
    while i < text.len() {
        if !word(text[i]) {
            // 地址中的用户名和口令。
            if text[i..].starts_with(&[':', '/', '/']) {
                let start = i + 3;
                let end = text[start..]
                    .iter()
                    .position(|&c| c.is_whitespace() || quote(c) || matches!(c, '/' | '?' | '#'))
                    .map_or(text.len(), |n| start + n);
                if let Some(at) = text[start..end].iter().rposition(|&c| c == '@')
                    && text[start..start + at] != ['g', 'i', 't']
                {
                    out.push_str("://");
                    out.push_str(HIDDEN);
                    i = start + at;
                    continue;
                }
            }
            // 空白处不必回看，否则长串空格会反复扫描。
            if !text[i].is_whitespace()
                && ["密码", "口令", "密钥", "令牌"]
                    .iter()
                    .any(|n| out.trim_end().ends_with(n))
                && let Some((start, end)) = value(&text, "", i)
            {
                out.extend(&text[i..start]);
                out.push_str(HIDDEN);
                i = end;
                continue;
            }
            out.push(text[i]);
            i += 1;
            continue;
        }
        let end = text[i..]
            .iter()
            .position(|&c| !word(c))
            .map_or(text.len(), |n| i + n);
        let run: String = text[i..end].iter().collect();
        i = end;
        if secret(&run) {
            out.push_str(HIDDEN);
            continue;
        }
        out.push_str(&run);
        let login = matches!(run.as_str(), "-u" | "--user");
        let found = if named(&run) {
            value(&text, &run, i)
        } else if login {
            value(&text, "-", i).filter(|&(a, b)| text[a..b].contains(&':'))
        } else if matches!(run.as_str(), "Bearer" | "bearer" | "Basic") {
            value(&text, "-", i)
                .filter(|&(a, b)| b - a >= 8 && text[a..b].iter().any(char::is_ascii_digit))
        } else {
            None
        };
        if let Some((start, end)) = found {
            out.extend(&text[i..start]);
            out.push_str(HIDDEN);
            i = end;
        }
    }
}

pub fn redact(text: &str) -> String {
    Redactor::default().text(text)
}

#[test]
fn records_hide_credentials_and_keep_ordinary_text() {
    let mixed = "Ab1".repeat(14);
    let long = "a".repeat(30);
    for (text, expected) in [
        (
            format!("export OPENAI_API_KEY={mixed}"),
            "export OPENAI_API_KEY=*",
        ),
        ("password=a!b@c 完成".into(), "password=* 完成"),
        (
            "{\"access_token\": \"x y\", \"n\": 1}".into(),
            "{\"access_token\": \"*\", \"n\": 1}",
        ),
        ("Authorization: Basic YTpi more".into(), "Authorization: *"),
        (
            "curl -H 'authorization: token abc' https://a.b".into(),
            "curl -H 'authorization: *' https://a.b",
        ),
        ("Bearer abcdefg123".into(), "Bearer *"),
        (
            "git clone https://me:pw@host.dev/a.git".into(),
            "git clone https://*@host.dev/a.git",
        ),
        (
            "tool --password hunter2 run".into(),
            "tool --password * run",
        ),
        ("curl -u me:pw https://a.b".into(), "curl -u * https://a.b"),
        (format!("用 ghp_{long} 登录"), "用 * 登录"),
        (format!("\u{1b}[31msk-\u{1b}[0m{long}"), "*"),
        ("数据库密码：abc123 已更新".into(), "数据库密码：* 已更新"),
        ("口令\t = abc123".into(), "口令\t = *"),
        (format!("值 {mixed}"), "值 *"),
    ] {
        let expected = expected.replace('*', HIDDEN);
        assert_eq!(redact(&text), expected, "{text}");
        assert_eq!(redact(&expected), expected, "重复脱敏改变了结果");
    }
    for text in [
        "commit 4c93019f0e1d2c3b4a5968778695a4b3c2d1e0f9",
        "019a3e2f-7c1b-4d55-9d0e-6a1f2b3c4d5e",
        "input_tokens: 42, max_tokens=1000",
        "cat: /etc/passwd: Permission denied",
        "git@github.com:a/b.git 与 ssh://git@github.com/a/b",
        "src/token/mod.rs:12: fn main() {}",
        "a\n\tb\n",
        "token: null",
    ] {
        assert_eq!(redact(text), text);
    }
    // 私钥样本与上面的密钥一样在运行时拼出，源码中不留完整的凭据格式。
    let edge = |side: &str, kind: &str| format!("-----{side} {kind}PRIVATE KEY{}", "-".repeat(5));
    let (begin, end) = (edge("BEGIN", "RSA "), edge("END", "RSA "));
    assert_eq!(begin.len(), 31);
    let mut lines = Redactor::default();
    assert_eq!(
        lines.text(&format!("{begin}\nMIIabc\n")),
        format!("{HIDDEN}\n\n")
    );
    assert_eq!(lines.text(&format!("第二段\n{end}尾\n")), "\n尾\n");
    let (begin, end) = (edge("BEGIN", ""), edge("END", ""));
    assert_eq!(
        redact(&format!("a {begin}\\nabc\\n{end} b")),
        format!("a {HIDDEN} b")
    );
}

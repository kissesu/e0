// 判定记录的脱敏。记录不能修改和删除，拿不准时整条命令不保存，只留程序名或主机。
use super::*;

// 任何位置出现即视为涉及凭据。比较前去掉「-」和「_」。
const TERMS: [&str; 12] = [
    "token",
    "secret",
    "credential",
    "passw",
    "passphrase",
    "bearer",
    "cookie",
    "apikey",
    "accesskey",
    "privatekey",
    "jwt",
    "oauth",
];
// 选项名或「名称=」「名称:」中出现时，取值可能是凭据或正文。
const NAMES: [&str; 14] = [
    "key", "auth", "pass", "pwd", "user", "header", "data", "cert", "dsn", "message", "body",
    "title", "content", "prompt",
];

fn holds(text: &str, terms: &[&str]) -> bool {
    let text = text.to_ascii_lowercase().replace(['-', '_'], "");
    terms.iter().any(|t| text.contains(t))
}

// 取值不能记录的选项。短选项可以合写或直接连着取值，例如 -sSfd、-phunter2。
pub fn flag(word: &str) -> bool {
    let Some(name) = word.strip_prefix('-') else {
        return false;
    };
    let name = name.split(['=', ':']).next().unwrap_or_default();
    let short = |c: char| matches!(c.to_ascii_lowercase(), 'p' | 'u' | 'h' | 'd' | 'b' | 'm');
    holds(name, &TERMS)
        || holds(name, &NAMES)
        || name.starts_with(short)
        || !name.starts_with('-')
            && (name.len() <= 3 || name.contains(|c: char| c.is_ascii_uppercase()))
            && name.contains(short)
}

// 按大小写和数字的切换分段，「Name」这样的首字母大写算一段。返回段数和最长一段。
fn runs(text: &str) -> (usize, usize) {
    let class = |b: u8| match b {
        b'0'..=b'9' => 0,
        b'A'..=b'Z' => 1,
        _ => 2,
    };
    let (mut count, mut size, mut longest, mut last) = (0, 0, 0, 3);
    for b in text.bytes() {
        let now = class(b);
        if now != last && (last, now) != (1, 2) {
            count += 1;
            size = 0;
        }
        size += 1;
        longest = longest.max(size);
        last = now;
    }
    (count, longest)
}

// 随机串。先按分隔符拆段逐段判断，再合计全部分段，避免夹有「/」「.」「-」的密钥漏过。
pub fn random(word: &str) -> bool {
    let mixed = |s: &str| {
        s.bytes().any(|b| b.is_ascii_digit()) && s.bytes().any(|b| b.is_ascii_alphabetic())
    };
    let (mut total, mut joins) = (0, 0);
    for part in word
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|s| !s.is_empty())
    {
        let (count, longest) = runs(part);
        let size = part.len();
        if size >= 8 && (count - 1) * 3 >= size
            || size >= 16 && mixed(part)
            || size >= 12 && part.bytes().all(|b| b.is_ascii_digit())
            || longest >= 24
        {
            return true;
        }
        total += size;
        joins += count - 1;
    }
    total >= 20 && joins * 6 >= total
        || word.len() >= 20 && !word.contains(['/', '.']) && mixed(word)
}

// 只含协议、主机和端口的网址，可以完整展示。
fn address(word: &str) -> bool {
    word.split_once("://").is_some_and(|(kind, rest)| {
        !kind.is_empty()
            && kind.bytes().all(|b| b.is_ascii_alphabetic())
            && !rest.strip_suffix('/').unwrap_or(rest).contains('/')
            && !random(rest)
    })
}
// 路径常带密钥。联网命令中省略协议的「主机/路径」同样处理。
fn routed(word: &str, network: bool) -> bool {
    network
        && !word.contains("://")
        && word.split_once('/').is_some_and(|(head, rest)| {
            !rest.is_empty() && !head.starts_with('.') && head.contains(['.', ':'])
        })
}

// 词中带有不能记录的取值。
pub fn valued(word: &str) -> bool {
    // 「::」是测试名等的路径分隔，不是取值。
    let named = word
        .split_once('=')
        .or_else(|| word.split_once(':').filter(|_| !word.contains("::")))
        .is_some_and(|(name, _)| {
            !name.contains('/') && (holds(name, &NAMES) || holds(name, &TERMS))
        });
    named || flag(word) || random(word) || word.contains("://")
}

fn hidden(word: &str, network: bool) -> bool {
    word.len() > 80
        || !word
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_./%+,:=-".contains(&b))
        || word == "login"
        || holds(word, &TERMS)
        || routed(word, network)
        || valued(word) && !address(word)
}

// 只有单条命令的每个词都是普通短参数时才保存原文，否则整条不保存，也就不能批准。
pub fn display(ask: &Ask, network: bool) -> Option<String> {
    let [Effect::Command(text)] = ask.effects.as_slice() else {
        return None;
    };
    let parsed = shell::parse(text);
    let [argv] = parsed.commands.as_slice() else {
        return None;
    };
    let text = argv.join(" ");
    (parsed.plain
        && !argv.is_empty()
        && text.len() <= 200
        && !argv.iter().any(|w| hidden(w, network))
        && memory::validate(&text).is_ok())
    .then_some(text)
}

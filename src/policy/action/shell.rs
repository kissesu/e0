// 只识别判定所需的命令结构，不求值。含展开、重定向或子命令时标为非普通命令，
// 不能按已登记命令放行，但仍拆出其中的程序名供拒绝规则核对。

pub struct Parsed {
    pub commands: Vec<Vec<String>>,
    pub plain: bool,
}

pub fn parse(text: &str) -> Parsed {
    nested(text, 0)
}

const SHELLS: [&str; 5] = ["sh", "bash", "zsh", "dash", "ksh"];

// 只认裸名和系统目录。仓库自带的同名程序内容不可知，不能当作 shell。
pub fn system(program: &str) -> &str {
    ["/bin/", "/usr/bin/"]
        .iter()
        .find_map(|dir| program.strip_prefix(dir))
        .unwrap_or(program)
}
fn trusted(program: &str) -> bool {
    SHELLS.contains(&system(program))
}
// 命令中任何位置的「shell -c 脚本」。只用于找出被包住的命令，不表示可以放行。
fn inner(argv: &[String]) -> Option<&String> {
    let shell = argv.iter().position(|w| {
        let name = super::base_name(w);
        SHELLS.contains(&name.as_str())
    })?;
    let mut rest = argv[shell + 1..].iter();
    rest.find(|w| w.starts_with('-') && !w.starts_with("--") && w.contains('c'))?;
    rest.find(|w| !w.starts_with('-'))
}

fn nested(text: &str, depth: usize) -> Parsed {
    let mut out = split(text);
    // 引号内的替换同样会执行。去掉引号再拆一次，找出被包住的命令。
    if !out.plain {
        out.commands
            .extend(split(&text.replace(['"', '\''], " ")).commands);
    }
    let mut commands = Vec::new();
    for argv in out.commands {
        let script = inner(&argv)
            .filter(|_| depth < 4)
            .map(|script| nested(script, depth + 1));
        let Some(script) = script else {
            commands.push(argv);
            continue;
        };
        // 两家客户端以「/bin/zsh -lc 命令」包装，此时判定对象就是内层命令。
        // 其他路径的同名程序、多余参数和间接调用都保留外层，内层只供拒绝规则核对。
        let wrapped = matches!(argv.as_slice(), [program, flag, _]
            if trusted(program) && matches!(flag.as_str(), "-c" | "-lc"));
        out.plain &= wrapped && script.plain;
        if !wrapped {
            commands.push(argv);
        }
        commands.extend(script.commands);
    }
    Parsed {
        commands,
        plain: out.plain,
    }
}

fn split(text: &str) -> Parsed {
    let mut commands: Vec<Vec<String>> = Vec::new();
    let mut argv: Vec<String> = Vec::new();
    let mut word: Option<String> = None;
    let mut plain = true;
    let mut quoted = false;
    let mut chars = text.chars().peekable();
    macro_rules! end_word {
        () => {
            let literal = std::mem::take(&mut quoted);
            if let Some(w) = word.take() {
                // 引用过的「~」和「$HOME」是普通文件名，路径核对却会当成主目录。
                if literal && ["~", "$HOME", "${HOME}"].iter().any(|p| w.starts_with(p)) {
                    plain = false;
                }
                argv.push(w);
            }
        };
    }
    macro_rules! end_command {
        () => {
            end_word!();
            if !argv.is_empty() {
                commands.push(std::mem::take(&mut argv));
            }
        };
    }
    while let Some(c) = chars.next() {
        quoted |= matches!(c, '\'' | '"' | '\\');
        match c {
            ' ' | '\t' => {
                end_word!();
            }
            '\n' | ';' => {
                end_command!();
            }
            '&' | '|' => {
                let double = chars.next_if_eq(&c).is_some();
                // 单个 & 转入后台，|& 合并错误输出，均不按普通命令处理。
                if c == '&' && !double || c == '|' && chars.peek() == Some(&'&') {
                    plain = false;
                }
                end_command!();
            }
            '(' | ')' | '`' => {
                plain = false;
                end_command!();
            }
            '<' | '>' => {
                plain = false;
                end_word!();
            }
            '\'' => {
                let w = word.get_or_insert_default();
                loop {
                    match chars.next() {
                        Some('\'') => break,
                        Some(c) => w.push(c),
                        None => {
                            plain = false;
                            break;
                        }
                    }
                }
            }
            '"' => {
                let w = word.get_or_insert_default();
                loop {
                    match chars.next() {
                        Some('"') => break,
                        Some('\\') if matches!(chars.peek(), Some('"' | '\\' | '$' | '`')) => {
                            w.extend(chars.next());
                        }
                        // 反斜杠加换行是续行，双引号内外都由 shell 删去。
                        Some('\\') if chars.next_if_eq(&'\n').is_some() => {}
                        Some(c) => {
                            plain &= !matches!(c, '$' | '`' | '!');
                            w.push(c);
                        }
                        None => {
                            plain = false;
                            break;
                        }
                    }
                }
            }
            '\\' => match chars.next() {
                Some('\n') => {}
                Some(c) => word.get_or_insert_default().push(c),
                None => plain = false,
            },
            _ => {
                if matches!(c, '$' | '*' | '?' | '[' | ']' | '{' | '}' | '!' | '#')
                    || c.is_control()
                    || c == '=' && word.is_none()
                    // 只有「~」和「~/」能直接定位，「~名字」「~+」「~-」由 shell 另行展开。
                    || c == '~'
                        && word.is_none()
                        && chars.peek().is_some_and(|c| !matches!(c, '/' | ' ' | '\t' | '\n'))
                {
                    plain = false;
                }
                word.get_or_insert_default().push(c);
            }
        }
    }
    end_command!();
    Parsed { commands, plain }
}

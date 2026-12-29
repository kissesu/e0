//! 只投影类型、时间、会话关系、工作目录、模型和用量。正文、工具参数等未知字段由
//! 反序列化器直接跳过。行缓冲只在读取线程内复用，解析错误也不携带原文。
use super::{Counts, Key, Sample, key};
use chrono::DateTime;
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;
use std::path::Path;

#[derive(Default, Deserialize, Serialize)]
pub(super) struct Cursor {
    pub session: Option<Key>,
    pub parent: Option<Key>,
    model: String,
    pub excluded: bool,
}

// 类型通常排在 payload 之前。枚举不匹配即停止，正文行不进入用量解析。
#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum CodexKind {
    SessionMeta,
    TurnContext,
    EventMsg,
}
#[derive(Deserialize)]
struct CodexLine<'a> {
    #[serde(rename = "type")]
    kind: CodexKind,
    timestamp: Option<&'a str>,
    #[serde(borrow)]
    payload: &'a RawValue,
}

#[derive(Deserialize)]
struct ClaudeLine<'a> {
    #[serde(rename = "type")]
    kind: &'a str,
    timestamp: Option<&'a str>,
    #[serde(borrow)]
    message: Option<&'a RawValue>,
    #[serde(rename = "sessionId")]
    session: Option<&'a str>,
    #[serde(rename = "requestId")]
    request: Option<&'a str>,
    cwd: Option<String>,
}

#[derive(Deserialize)]
struct Session<'a> {
    id: &'a str,
    forked_from_id: Option<&'a str>,
    parent_thread_id: Option<&'a str>,
    #[serde(borrow)]
    source: Option<&'a RawValue>,
}

#[derive(Deserialize)]
struct Origin<'a> {
    #[serde(borrow)]
    subagent: Agent<'a>,
}

#[derive(Deserialize)]
struct Agent<'a> {
    #[serde(borrow)]
    thread_spawn: Parent<'a>,
}

#[derive(Deserialize)]
struct Parent<'a> {
    parent_thread_id: &'a str,
}

#[derive(Deserialize)]
struct Turn<'a> {
    model: &'a str,
}

#[derive(Deserialize)]
struct TokenEvent<'a> {
    #[serde(rename = "type")]
    kind: &'a str,
    info: Option<TokenCount>,
}

#[derive(Deserialize)]
struct TokenCount {
    last_token_usage: Tokens,
    total_token_usage: Cumulative,
}

#[derive(Deserialize)]
struct Cumulative {
    total_tokens: u64,
}

#[derive(Deserialize)]
struct Tokens {
    input_tokens: u64,
    output_tokens: u64,
    #[serde(default)]
    cached_input_tokens: u64,
    total_tokens: Option<u64>,
}

#[derive(Deserialize)]
struct Answer<'a> {
    id: &'a str,
    model: &'a str,
    usage: ClaudeUsage,
}

#[derive(Deserialize)]
struct ClaudeUsage {
    input_tokens: u64,
    output_tokens: u64,
    #[serde(default)]
    cache_read_input_tokens: u64,
    #[serde(default)]
    cache_creation_input_tokens: u64,
}

fn model_id(value: &str) -> &str {
    if value.len() <= 128
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_./:".contains(&b))
    {
        value
    } else {
        ""
    }
}

fn timestamp(value: Option<&str>) -> Option<i64> {
    let at = DateTime::parse_from_rfc3339(value?)
        .ok()?
        .timestamp_millis();
    (at > 0).then_some(at)
}

fn inside(cwd: &Path, root: &Path) -> bool {
    // macOS 同一临时目录可能经由 /tmp 或 /private/tmp 到达，不解析日志提供的路径。
    let absolute = |p: &Path| {
        if p.starts_with("/tmp") || p.starts_with("/var") {
            Path::new("/private").join(p.strip_prefix("/").unwrap())
        } else {
            p.to_owned()
        }
    };
    cwd.starts_with(root) || absolute(cwd).starts_with(absolute(root))
}

impl Cursor {
    pub fn codex(&mut self, line: &[u8], fallback: Key) -> Option<Sample> {
        let event: CodexLine = serde_json::from_slice(line).ok()?;
        let payload = event.payload.get();
        match event.kind {
            CodexKind::SessionMeta if self.session.is_none() => {
                // 分叉日志可能带着父会话原来的元数据。只有本文件的首个编号决定归属。
                let meta: Session = serde_json::from_str(payload).ok()?;
                self.session = Some(key(&[meta.id.as_bytes()]));
                let origin = meta.forked_from_id.or(meta.parent_thread_id).or_else(|| {
                    let info: Origin = serde_json::from_str(meta.source?.get()).ok()?;
                    Some(info.subagent.thread_spawn.parent_thread_id)
                });
                self.parent = origin
                    .filter(|s| !s.is_empty() && *s != meta.id)
                    .map(|s| key(&[s.as_bytes()]));
                None
            }
            CodexKind::TurnContext => {
                let turn: Turn = serde_json::from_str(payload).ok()?;
                self.model = model_id(turn.model).to_owned();
                None
            }
            CodexKind::EventMsg => {
                let data: TokenEvent = serde_json::from_str(payload).ok()?;
                if data.kind != "token_count" {
                    return None;
                }
                let info = data.info?;
                let d = info.last_token_usage;
                let total = info.total_token_usage.total_tokens;
                let counts = Counts::new(d.input_tokens, d.cached_input_tokens, d.output_tokens)?;
                if total < counts.tokens() || d.total_tokens.is_some_and(|n| n != counts.tokens()) {
                    return None;
                }
                let session = self.session.unwrap_or(fallback);
                let cumulative = total.to_le_bytes();
                Some(Sample {
                    id: key(&[b"codex", &session, &cumulative]),
                    session: Some(session),
                    // 复制的 token_count 可能重新打过时间戳，凭累计和这笔增量认出它。
                    signature: Some(key(&[
                        &cumulative,
                        &counts.input.to_le_bytes(),
                        &counts.cached.to_le_bytes(),
                        &counts.output.to_le_bytes(),
                    ])),
                    model: self.model.clone(),
                    at: timestamp(event.timestamp)?,
                    counts,
                })
            }
            _ => None,
        }
    }

    pub fn claude(&mut self, line: &[u8], root: &Path, fallback: Key) -> Option<Sample> {
        if self.excluded {
            return None;
        }
        let event: ClaudeLine = serde_json::from_slice(line).ok()?;
        if self.session.is_none() {
            self.session = event
                .session
                .filter(|id| !id.is_empty())
                .map(|id| key(&[b"claude-session", id.as_bytes()]));
        }
        if event
            .cwd
            .as_deref()
            .is_some_and(|cwd| inside(Path::new(cwd), root))
        {
            self.session.get_or_insert(fallback);
            self.excluded = true;
            return None;
        }
        if event.kind != "assistant" {
            return None;
        }
        let msg: Answer = serde_json::from_str(event.message?.get()).ok()?;
        let request = event.request.unwrap_or_default();
        if msg.id.is_empty() {
            return None;
        }
        let u = msg.usage;
        let cached = u.cache_read_input_tokens;
        let input = u
            .input_tokens
            .checked_add(u.cache_creation_input_tokens)?
            .checked_add(cached)?;
        // 同一条回复在原文件、续接、子代理、分叉副本里的两个编号都相同。
        Some(Sample {
            id: key(&[b"claude", msg.id.as_bytes(), request.as_bytes()]),
            session: Some(self.session.unwrap_or(fallback)),
            signature: None,
            at: timestamp(event.timestamp)?,
            model: model_id(msg.model).to_owned(),
            counts: Counts::new(input, cached, u.output_tokens)?,
        })
    }
}

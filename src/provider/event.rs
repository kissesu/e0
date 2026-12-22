// 两家供应商共用的回合事件。这里只翻译原始消息，不判断是否放行。
use super::*;
use policy::action::{Ask, Effect};
use std::collections::HashMap;

#[derive(Debug, PartialEq, Eq)]
pub enum Event {
    Accepted {
        turn: String,
        model: String,
    },
    Text(String),
    // 由宿主代为执行的单次工具，成功回执以宿主写入为准。
    Invoke {
        call: String,
        tool: String,
        args: V,
    },
    // 官方客户端准备执行自带工具，等待宿主判定。
    Approval(Ask),
    Started {
        call: String,
        tool: &'static str,
    },
    Output {
        call: String,
        bytes: usize,
    },
    Ended {
        call: String,
        tool: &'static str,
        state: &'static str,
    },
    Usage(V),
    Final(String),
    Interrupted(String),
}

#[derive(Debug, PartialEq, Eq)]
pub enum Reply {
    Done,
    Allow,
    Deny(String),
}

impl Event {
    // 只读通道沿用原有消息格式，用量并入终稿。出现工具事件即中止。
    pub fn text_only(self, usage: &mut V) -> Result<Option<V>> {
        Ok(Some(match self {
            Self::Accepted { turn, model } => json!({"kind":"accepted","model":model,"turn":turn}),
            Self::Text(text) => json!({"kind":"delta","text":text}),
            Self::Usage(value) => {
                *usage = value;
                return Ok(None);
            }
            Self::Final(text) => json!({"kind":"final","text":text,"usage":usage.take()}),
            Self::Interrupted(reason) => return Err(reason.into()),
            _ => return Err("只读通道未授权工具".into()),
        }))
    }
}

// 记录本回合出现过的工具。Codex 的文件改动先于审批请求单独送达，需按编号对应。
#[derive(Default)]
pub struct Tools {
    calls: HashMap<String, &'static str>,
    changes: HashMap<String, V>,
    denied: std::collections::HashSet<String>,
}

fn text<'a>(v: &'a V, key: &str) -> Option<&'a str> {
    v[key].as_str().filter(|s| !s.trim().is_empty())
}

impl Tools {
    pub fn deny(&mut self, call: &str) {
        self.denied.insert(call.into());
    }
    fn ended(&mut self, call: &str, ok: bool) -> Option<Event> {
        let tool = self.calls.remove(call)?;
        Some(Event::Ended {
            call: call.into(),
            tool,
            state: if self.denied.remove(call) {
                "denied"
            } else if ok {
                "completed"
            } else {
                "failed"
            },
        })
    }

    // Codex App Server 的审批请求。审批请求不含文件改动，没有先收到改动时按无法识别处理。
    pub fn codex_request(&self, m: &V) -> Option<Ask> {
        let p = &m["params"];
        let call = text(p, "itemId")?;
        let mut effects = vec![];
        let cwd = text(p, "cwd");
        let params = match m["method"].as_str()? {
            "item/commandExecution/requestApproval" => {
                let network = &p["networkApprovalContext"];
                if !network.is_null() {
                    effects.push(Effect::Network(
                        network["host"].as_str().unwrap_or_default().into(),
                    ));
                }
                if let Some(command) = text(p, "command") {
                    effects.push(Effect::Command(command.into()));
                }
                if !p["additionalPermissions"].is_null() {
                    effects.push(Effect::Unknown("additionalPermissions".into()));
                }
                json!(["command", p["command"], network, p["additionalPermissions"]])
            }
            "item/fileChange/requestApproval" => {
                let changes = &self.changes.get(call).cloned().unwrap_or(V::Null);
                for change in changes.as_array().into_iter().flatten() {
                    match text(change, "path") {
                        Some(path) => effects.push(Effect::Write(path.into())),
                        None => effects.push(Effect::Unknown("fileChange".into())),
                    }
                    // 改名同时影响原路径和新路径。
                    if let Some(path) = text(&change["kind"], "move_path") {
                        effects.push(Effect::Write(path.into()));
                    }
                }
                if !p["grantRoot"].is_null() {
                    effects.push(Effect::Unknown("grantRoot".into()));
                }
                json!(["fileChange", changes, p["grantRoot"]])
            }
            _ => return None,
        };
        Some(Ask::new(call, cwd, effects, &params))
    }

    pub fn codex_notice(&mut self, m: &V) -> Option<Event> {
        let p = &m["params"];
        let item = &p["item"];
        let kind = |item: &V| match item["type"].as_str() {
            Some("commandExecution") => Some("command"),
            Some("fileChange") => Some("write"),
            _ => None,
        };
        match m["method"].as_str()? {
            "item/started" => {
                let (call, tool) = (text(item, "id")?, kind(item)?);
                if tool == "write" {
                    self.changes.insert(call.into(), item["changes"].clone());
                }
                self.calls.insert(call.into(), tool);
                Some(Event::Started {
                    call: call.into(),
                    tool,
                })
            }
            "item/fileChange/patchUpdated" => {
                self.changes
                    .insert(text(p, "itemId")?.into(), p["changes"].clone());
                None
            }
            "item/commandExecution/outputDelta" => Some(Event::Output {
                call: text(p, "itemId")?.into(),
                bytes: p["delta"].as_str()?.len(),
            }),
            "item/completed" => {
                let call = text(item, "id")?;
                kind(item)?;
                self.changes.remove(call);
                if item["status"] == "declined" {
                    self.deny(call);
                }
                self.ended(call, item["status"] == "completed")
            }
            _ => None,
        }
    }

    // Claude Agent SDK 的原始消息，包括权限控制请求和工具往返。
    pub fn claude(&mut self, m: &V) -> Vec<Event> {
        let blocks = |m: &V| {
            m["message"]["content"]
                .as_array()
                .cloned()
                .unwrap_or_default()
        };
        match m["type"].as_str() {
            Some("control_request") if m["request"]["subtype"] == "can_use_tool" => {
                claude_request(&m["request"])
                    .map(Event::Approval)
                    .into_iter()
                    .collect()
            }
            Some("assistant") => blocks(m)
                .iter()
                .filter(|b| b["type"] == "tool_use")
                .filter_map(|b| {
                    let call = text(b, "id")?.to_owned();
                    let tool = claude_kind(b["name"].as_str()?);
                    self.calls.insert(call.clone(), tool);
                    Some(Event::Started { call, tool })
                })
                .collect(),
            Some("user") => blocks(m)
                .iter()
                .filter(|b| b["type"] == "tool_result")
                .filter_map(|b| Some((text(b, "tool_use_id")?, b)))
                .flat_map(|(call, b)| {
                    let bytes = match &b["content"] {
                        V::String(s) => s.len(),
                        V::Array(list) => list
                            .iter()
                            .filter_map(|v| v["text"].as_str())
                            .map(str::len)
                            .sum(),
                        _ => 0,
                    };
                    let output = (bytes > 0).then(|| Event::Output {
                        call: call.into(),
                        bytes,
                    });
                    [output, self.ended(call, b["is_error"] != true)]
                })
                .flatten()
                .collect(),
            _ => vec![],
        }
    }
}

fn claude_kind(name: &str) -> &'static str {
    match name {
        "Read" | "Glob" | "Grep" => "read",
        "Write" | "Edit" | "MultiEdit" | "NotebookEdit" => "write",
        "Bash" => "command",
        "WebFetch" | "WebSearch" => "network",
        _ => "other",
    }
}

// SDK 约定空格和花括号外的逗号分隔多个条件。
fn patterns(text: &str) -> Vec<String> {
    let mut depth = 0_usize;
    text.split(|c: char| {
        match c {
            '{' => depth += 1,
            '}' => depth = depth.saturating_sub(1),
            _ => {}
        }
        c.is_whitespace() || c == ',' && depth == 0
    })
    .filter(|s| !s.is_empty())
    .map(str::to_owned)
    .collect()
}

fn claude_request(r: &V) -> Option<Ask> {
    let call = text(r, "tool_use_id")?;
    let name = r["tool_name"].as_str().unwrap_or_default();
    let input = &r["input"];
    let unknown = || Effect::Unknown(name.into());
    let path = |key: &str, make: fn(String) -> Effect| {
        text(input, key).map_or_else(unknown, |p| make(p.into()))
    };
    let effects = match name {
        "Read" => vec![path("file_path", Effect::Read)],
        // 文件名条件决定会读出哪些文件，随目录一并交给宿主核对。
        "Grep" => vec![Effect::Search {
            path: text(input, "path").unwrap_or(".").into(),
            globs: patterns(input["glob"].as_str().unwrap_or_default()),
        }],
        "Glob" => {
            let mut list = vec![Effect::Read(text(input, "path").unwrap_or(".").into())];
            // 模式本身可以指向其他目录，按通配符之前的部分核对。
            let pattern = input["pattern"].as_str().unwrap_or_default();
            let fixed = pattern
                .split(['*', '?', '[', '{'])
                .next()
                .unwrap_or_default();
            let tail = &pattern[fixed.len()..];
            if tail.contains("..") || tail.split(['{', ',']).any(|s| s.starts_with(['/', '~'])) {
                list.push(unknown());
            } else if fixed.starts_with('~') {
                list.push(Effect::Read(fixed.into()));
            } else if !fixed.is_empty() {
                let full = Path::new(text(input, "path").unwrap_or(".")).join(fixed);
                list.push(Effect::Read(full.to_string_lossy().into_owned()));
            }
            list
        }
        "Write" | "Edit" | "MultiEdit" => vec![path("file_path", Effect::Write)],
        "NotebookEdit" => vec![path("notebook_path", Effect::Write)],
        "Bash" => {
            let mut list = vec![path("command", Effect::Command)];
            if input["dangerouslyDisableSandbox"] == true {
                list.push(unknown());
            }
            list
        }
        "WebFetch" => vec![path("url", Effect::Network)],
        "WebSearch" => vec![Effect::Network(String::new())],
        _ => vec![unknown()],
    };
    Some(Ask::new(call, None, effects, &json!([name, input])))
}

//! 只消费可核对的公开事件。推理项只取 summary，绝不读取原始响应或会话文件。
use super::{catalog, transport::Server};
use crate::db::{clean, redact};
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

type Tool<'a> = dyn FnMut(&str, &str, Value) -> Result<Value> + 'a;

pub(super) struct Stream<'a> {
    session: &'a str,
    identity: &'a str,
    tools: &'a [Value],
    cancel: &'a AtomicBool,
    emit: &'a mut dyn FnMut(Value) -> Result<()>,
    call: &'a mut Tool<'a>,
    code: &'a mut String,
    children: HashSet<String>,
    totals: HashMap<String, Value>,
}

#[derive(Default)]
struct Frame {
    started: HashSet<(String, String, String)>,
    seen: HashSet<(String, String, String)>,
    output: HashMap<String, String>,
    changed: HashSet<String>,
    line_at: Option<Instant>,
    summaries: HashMap<String, String>,
    answer: String,
    streamed: String,
    usage: Value,
    compacted: bool,
}

fn bound(item: &Value, key: &str) -> String {
    item[key].as_str().unwrap_or_default().to_owned()
}

impl<'a> Stream<'a> {
    pub fn new(
        session: &'a str,
        identity: &'a str,
        tools: &'a [Value],
        cancel: &'a AtomicBool,
        emit: &'a mut dyn FnMut(Value) -> Result<()>,
        call: &'a mut Tool<'a>,
        code: &'a mut String,
    ) -> Self {
        Self {
            session,
            identity,
            tools,
            cancel,
            emit,
            call,
            code,
            children: HashSet::new(),
            totals: HashMap::new(),
        }
    }
    pub fn set_code(&mut self, code: &str) {
        *self.code = code.to_owned()
    }

    pub fn publish(&mut self, v: Value) -> Result<()> {
        (self.emit)(clean(v))
    }

    // last.totalTokens 也可能是压缩后的上下文估算，不能直接相加。
    // 每个线程只计累计值的增量，不把旧回合的重发、重复通知或估算当成新消耗。
    fn usage(&mut self, thread: &str, raw: &Value) -> Value {
        let mut usage = raw.clone();
        let total = &raw["total"];
        let mut delta = json!({});
        let prior = self.totals.get(thread);
        for (key, val) in total.as_object().into_iter().flatten() {
            let Some(n) = val.as_u64() else { continue };
            if let Some(before) = prior.and_then(|p| p[key].as_u64()) {
                if n >= before {
                    delta[key] = json!(n - before)
                }
            } else if let Some(last) = raw["last"][key].as_u64()
                && last <= n
            {
                delta[key] = json!(last)
            }
        }
        if total.is_object() {
            self.totals.insert(thread.into(), total.clone());
        }
        usage["delta"] = delta;
        usage
    }

    fn tool(&mut self, server: &mut Server, msg: &Value, allowed: bool) -> Result<bool> {
        let p = &msg["params"];
        let name = p["tool"].as_str().unwrap_or("");
        let id = p["callId"].as_str().unwrap_or("");
        let response = if !allowed
            || id.is_empty()
            || self.cancel.load(Ordering::Acquire)
            || !self.tools.iter().any(|spec| spec["name"] == name)
        {
            Err(anyhow::anyhow!("该成员或回合不能执行此操作"))
        } else {
            (self.call)(id, name, p["arguments"].clone())
        };
        let success = response.is_ok();
        let end = response.as_ref().is_ok_and(|v| v["end_turn"] == true);
        let mut picture = None;
        let text = match response {
            Ok(mut v) => {
                if name == "e0_check" {
                    picture = v.as_object_mut().and_then(|obj| obj.remove("screenshot"));
                }
                serde_json::to_string(&v)?
            }
            Err(e) => redact(&e.to_string()),
        };
        let mut items = vec![json!({"type":"inputText","text":text})];
        if let Some(url) = picture {
            items.push(json!({"type":"inputImage","imageUrl":url}));
        }
        server.send(json!({"id":msg["id"],"result":{"success":success,"contentItems":items}}))?;
        Ok(end)
    }

    fn item(
        &mut self,
        frame: &mut Frame,
        thread: &str,
        turn: &str,
        stage: &str,
        item: &Value,
    ) -> Result<()> {
        let kind = item["type"].as_str().unwrap_or("");
        let id = bound(item, "id");
        // 失败回合的最终列表也会带上尚未结束的工具，不能补造终态回执。
        let stage = if item["status"] == "inProgress" {
            "started"
        } else {
            stage
        };
        let done = stage == "completed";
        if !id.is_empty() {
            let key = (thread.into(), turn.into(), id.clone());
            if frame.seen.contains(&key) {
                return Ok(());
            }
            if done {
                frame.seen.insert(key);
            } else if !frame.started.insert(key) {
                return Ok(());
            }
        }
        let body = match kind {
            "agentMessage" => {
                if done && thread == self.session && item["phase"] != "commentary" {
                    frame.answer = bound(item, "text");
                }
                return Ok(());
            }
            "contextCompaction" => {
                if done && thread == self.session {
                    frame.compacted = true
                }
                return Ok(());
            }
            "reasoning" => {
                if !done {
                    return Ok(());
                }
                let mut summaries = item["summary"].as_array().cloned().unwrap_or_default();
                if let Some(s) = frame.summaries.remove(&id).filter(|_| summaries.is_empty()) {
                    summaries.push(json!(s));
                }
                if summaries.is_empty() {
                    return Ok(());
                }
                json!({"type":"reasoning","id":id,"summary":summaries})
            }
            "commandExecution" => {
                let mut copy = item.clone();
                if done
                    && let Some(output) = frame.output.remove(&id)
                    && copy["aggregatedOutput"]
                        .as_str()
                        .is_none_or(|s| s.len() < output.len())
                {
                    copy["aggregatedOutput"] = json!(output);
                }
                copy
            }
            "collabAgentToolCall" => {
                for receiver in item["receiverThreadIds"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                {
                    self.children.insert(receiver.to_owned());
                }
                json!({"type":kind,"id":id,"tool":item["tool"],"status":item["status"],
                    "senderThreadId":item["senderThreadId"],"receiverThreadIds":item["receiverThreadIds"],
                    "model":item["model"],"reasoningEffort":item["reasoningEffort"]})
            }
            "subAgentActivity" => {
                if let Some(child) = item["agentThreadId"].as_str() {
                    self.children.insert(child.to_owned());
                }
                item.clone()
            }
            "fileChange" | "mcpToolCall" | "dynamicToolCall" | "webSearch" | "imageView"
            | "plan" => item.clone(),
            _ => return Ok(()),
        };
        self.publish(json!({"kind":"receipt","session":thread,"turn":turn,"action":id,"stage":stage,"item":body}))
    }

    pub fn collect(
        &mut self,
        server: &mut Server,
        expected: Option<&str>,
        isolated: bool,
    ) -> Result<(String, Value)> {
        let compacting = expected.is_none();
        let mut turn = expected.unwrap_or("").to_owned();
        let mut frame = Frame::default();
        let mut interrupted = None;
        let mut awaiting_start = Instant::now();
        self.set_code(if compacting {
            "compact_failed"
        } else {
            "turn_unknown"
        });
        loop {
            awaiting_start += server.client.pause(&self.cancel)?;
            if turn.is_empty() {
                ensure!(!self.cancel.load(Ordering::Acquire), "工作已停止");
                ensure!(
                    awaiting_start.elapsed() < Duration::from_secs(60),
                    "原生客户端未确认开始压缩"
                );
            }
            if self.cancel.load(Ordering::Acquire) && interrupted.is_none() && !turn.is_empty() {
                server.request(
                    "turn/interrupt",
                    json!({"threadId":self.session,"turnId":turn}),
                )?;
                interrupted = Some(Instant::now());
            }
            if interrupted.is_some_and(|start| start.elapsed() > Duration::from_secs(8)) {
                bail!("原生回合中断未确认，已回收专属进程并保留待核对的效果")
            }
            // 即使输出在一阵密集写入后就停了，也要把最后一行交给画布。
            if !frame.changed.is_empty()
                && frame
                    .line_at
                    .is_none_or(|at| at.elapsed() >= Duration::from_millis(250))
            {
                frame.line_at = Some(Instant::now());
                for id in frame.changed.drain() {
                    if let Some(output) = frame.output.get(&id) {
                        let tail = crate::db::command_tail(output);
                        self.publish(json!({"kind":"command.output","action":id,"line":tail.lines().next_back().unwrap_or(""),"tail":tail}))?;
                    }
                }
            }
            let Some(msg) = server.next()? else { continue };
            let Some(method) = msg["method"].as_str() else {
                continue;
            };
            let p = &msg["params"];
            let thread = p["threadId"].as_str().unwrap_or("");
            let actual = p["turnId"]
                .as_str()
                .or_else(|| p["turn"]["id"].as_str())
                .unwrap_or("");
            let root = thread == self.session;
            let related =
                (root && (turn.is_empty() || actual == turn)) || self.children.contains(thread);
            if msg.get("id").is_some() {
                if method == "item/tool/call" {
                    if self.tool(server, &msg, related && !compacting)? {
                        server.request(
                            "turn/interrupt",
                            json!({"threadId":self.session,"turnId":turn}),
                        )?;
                        return Ok((String::new(), frame.usage));
                    }
                } else {
                    server.decline(&msg)?;
                    if related {
                        self.publish(json!({"kind":"receipt","session":thread,"turn":actual,
                            "stage":"completed","action":msg["id"].to_string(),
                            "item":{"type":"permission","method":method,"status":"declined"}}))?;
                    }
                }
                continue;
            }
            if method == "thread/started" {
                let parent = bound(&p["thread"], "parentThreadId");
                if parent == self.session || self.children.contains(&parent) {
                    self.children.insert(bound(&p["thread"], "id"));
                }
                continue;
            }
            if method == "account/rateLimits/updated" {
                // 账号通知不带线程号。保留主额度受限信号和各窗口的恢复时间，不复制余额和账户资料。
                let limits = catalog::snapshot(p);
                if limits["limitId"].as_str().is_none_or(|id| id == "codex")
                    && (catalog::exhausted(&limits)
                        || ["primary", "secondary"].iter().any(|k| {
                            limits[k]["usedPercent"].is_number()
                                && limits[k]["resetsAt"].is_number()
                        }))
                {
                    self.publish(
                        json!({"kind":"limits","limits":limits,"identity":self.identity}),
                    )?;
                    if isolated && catalog::exhausted(&limits) {
                        self.set_code("quota");
                        if !turn.is_empty() {
                            server.request(
                                "turn/interrupt",
                                json!({"threadId":self.session,"turnId":turn}),
                            )?;
                        }
                        bail!("研究区订阅额度已用尽，停止本次实验回合");
                    }
                }
                continue;
            }
            if method == "account/updated" {
                let account = catalog::account(server)?;
                let changed = account["identity"] != self.identity;
                let interruption = if changed && !turn.is_empty() {
                    self.set_code("account_changed");
                    Some(server.request(
                        "turn/interrupt",
                        json!({"threadId":self.session,"turnId":turn}),
                    ))
                } else {
                    None
                };
                self.publish(json!({"kind":"account","account":account,"previous":self.identity}))?;
                if changed {
                    self.set_code("account_changed");
                    interruption.transpose()?;
                    bail!("登录身份已变化，原生回合已请求中断")
                }
                continue;
            }
            if root
                && method == "thread/tokenUsage/updated"
                && (turn.is_empty() || actual != turn)
                && !self.totals.contains_key(thread)
            {
                self.totals
                    .insert(thread.into(), p["tokenUsage"]["total"].clone());
                continue;
            }
            if !related {
                continue;
            }
            if compacting && turn.is_empty() {
                // thread/resume 会先补送旧回合用量。只认原生启动事件，不能将旧用量
                // 错绑为压缩回合，否则既会重复记账又会漏掉真正的完成回执。
                if !root
                    || actual.is_empty()
                    || !(method == "turn/started"
                        || method == "thread/compacted"
                        || (method.starts_with("item/")
                            && p["item"]["type"] == "contextCompaction"))
                {
                    continue;
                }
                turn = actual.to_owned();
            }
            match method {
                "item/started" | "item/completed" => {
                    self.item(
                        &mut frame,
                        thread,
                        actual,
                        if method == "item/started" {
                            "started"
                        } else {
                            "completed"
                        },
                        &p["item"],
                    )?;
                }
                "item/agentMessage/delta" if root && !compacting => {
                    if let Some(delta) = p["delta"].as_str() {
                        frame.streamed.push_str(delta);
                        self.publish(
                            json!({"kind":"delta","session":thread,"turn":actual,"text":delta}),
                        )?;
                    }
                }
                "item/commandExecution/outputDelta" => {
                    let id = bound(p, "itemId");
                    frame.changed.insert(id.clone());
                    frame
                        .output
                        .entry(id)
                        .or_default()
                        .push_str(&bound(p, "delta"));
                }
                "item/reasoning/summaryTextDelta" => {
                    frame
                        .summaries
                        .entry(bound(p, "itemId"))
                        .or_default()
                        .push_str(&bound(p, "delta"));
                }
                "turn/diff/updated" | "turn/plan/updated" | "model/rerouted"
                | "model/verification" => {
                    self.publish(json!({"kind":"receipt","session":thread,"turn":actual,"action":format!("{actual}-{method}"),
                        "stage":"updated","item":{"type":method,"data":p}}))?;
                }
                "thread/tokenUsage/updated" => {
                    let usage = self.usage(thread, &p["tokenUsage"]);
                    if root {
                        frame.usage = usage.clone()
                    }
                    let limit = usage["modelContextWindow"].as_f64().unwrap_or_default();
                    let recent = usage["last"]["totalTokens"].as_f64().unwrap_or_default();
                    self.publish(
                        json!({"kind":"usage","session":thread,"turn":actual,"usage":usage,
                        "needs_compaction":root && !compacting && limit>0. && recent>=limit*0.90}),
                    )?;
                }
                "thread/compacted" if root => frame.compacted = true,
                "turn/completed" if root => {
                    let reply = &p["turn"];
                    for item in reply["items"].as_array().into_iter().flatten() {
                        self.item(&mut frame, thread, actual, "completed", item)?;
                    }
                    let status = reply["status"].as_str().context("原生回合缺少结束状态")?;
                    if status != "completed" {
                        let error = &reply["error"];
                        let info = error["codexErrorInfo"]
                            .as_str()
                            .or_else(|| {
                                error["codexErrorInfo"]
                                    .as_object()?
                                    .keys()
                                    .next()
                                    .map(String::as_str)
                            })
                            .unwrap_or(status);
                        self.set_code(info);
                        if status == "interrupted" {
                            bail!("原生回合已中断")
                        }
                        let message = redact(error["message"].as_str().unwrap_or("回合失败"));
                        if info == "other" {
                            // 宿主根据同一工作的尝试记录说明是否已续跑，失败事件保留原文。
                            bail!("{message}")
                        }
                        bail!("Codex 回合出错（{info}）。{message}")
                    }
                    ensure!(interrupted.is_none(), "回合结束时工作已停止，结果待核对");
                    if frame.compacted {
                        self.publish(json!({"kind":"compacted","session":thread,"turn":actual}))?;
                    }
                    ensure!(!compacting || frame.compacted, "原生客户端未确认压缩完成");
                    let answer = if frame.answer.is_empty() {
                        frame.streamed
                    } else {
                        frame.answer
                    };
                    return Ok((redact(&answer), frame.usage));
                }
                _ => {}
            }
        }
    }
}

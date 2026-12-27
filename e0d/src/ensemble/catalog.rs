//! 使用同一份定义生成宿主工具、成员说明和运行时校验规则。
use super::*;

#[derive(Clone, Copy)]
pub(super) enum Audience {
    Everyone,
    Producers,
    Coordinator,
    Verifier,
}

impl Audience {
    fn includes(self, role: &str) -> bool {
        match self {
            Self::Everyone => matches!(role, "co" | "re" | "en" | "ch" | "ve"),
            Self::Producers => matches!(role, "co" | "re" | "en"),
            Self::Coordinator => role == "co",
            Self::Verifier => role == "ve",
        }
    }
}

pub(super) struct Operation {
    pub name: &'static str,
    pub description: &'static str,
    pub audience: Audience,
    pub core_only: bool,
    pub schema: Value,
}

impl Operation {
    pub fn allows(&self, group: &str, role: &str) -> bool {
        (!self.core_only || group == CORE) && self.audience.includes(role)
    }

    pub fn spec(&self) -> Value {
        json!({"name":self.name, "description":self.description, "inputSchema":self.schema})
    }

    pub fn validate(&self, args: &Value) -> Result<()> {
        validate(&self.schema, args, "参数")
    }
}

// 只解释本目录用到的 JSON Schema 子集。即使客户端没有校验，也不接受额外身份字段。
fn validate(schema: &Value, arg: &Value, field: &str) -> Result<()> {
    match schema["type"].as_str() {
        Some("object") => {
            let fields = arg
                .as_object()
                .with_context(|| format!("{field}应为对象"))?;
            if let Some(required) = schema["required"].as_array() {
                for key in required {
                    let key = key.as_str().context("定义中缺少字段名")?;
                    ensure!(fields.contains_key(key), "缺少参数 {key}");
                }
            }
            for (key, value) in fields {
                let spec = schema["properties"]
                    .get(key)
                    .with_context(|| format!("不接受参数 {key}"))?;
                validate(spec, value, key)?;
            }
        }
        Some("array") => {
            let items = arg.as_array().with_context(|| format!("{field}应为列表"))?;
            for value in items {
                validate(&schema["items"], value, field)?;
            }
        }
        Some("string") => {
            let s = arg.as_str().with_context(|| format!("{field}应为文字"))?;
            ensure!(
                !s.trim().is_empty() && !s.contains('\0'),
                "{field}不能为空或含有空字符"
            );
        }
        Some("integer") => ensure!(arg.as_i64().is_some_and(|v| v > 0), "{field}应为正整数"),
        Some("boolean") => ensure!(arg.is_boolean(), "{field}应为布尔值"),
        _ => bail!("未知的工具参数类型"),
    }
    if let Some(values) = schema["enum"].as_array() {
        ensure!(values.contains(arg), "{field}不在可选范围内");
    }
    Ok(())
}

fn fields(required: &[&str], properties: Value) -> Value {
    json!({"type":"object", "properties":properties, "required":required, "additionalProperties":false})
}

pub(super) fn catalog() -> &'static [Operation] {
    use Audience::*;
    static OPERATIONS: std::sync::OnceLock<Vec<Operation>> = std::sync::OnceLock::new();
    OPERATIONS.get_or_init(||{
        let mut ops = Vec::new();
        let mut op = |audience, core_only, name, description, required:&[&str], properties|{
            ops.push(Operation {name, description, audience, core_only, schema:fields(required, properties)});
        };
        let text = json!({"type":"string","minLength":1});
        let strings = json!({"type":"array","items":text});
        let integer = json!({"type":"integer","minimum":1});
        let boolean = json!({"type":"boolean"});
        let record = json!({"type":"string","enum":["message","handoff","receipt"]});
        op(Everyone,false,"e0_record_search","按关键词查找本群对话、本人收发的消息或所参与任务的工具回执。用返回的标识读取原文。", &["query"],
            json!({"query":text,"kind":record,"before":integer}));
        op(Everyone,false,"e0_record_read","读取一条有权查看的消息或回执原文并登记读取。",&["kind","id"],
            json!({"kind":record,"id":text}));
        op(Everyone,false,"e0_member_message","给本群某成员留言，作为有来源的资料送入其上下文。",&["member","text"],
            json!({"member":text,"text":text}));
        op(Coordinator,false,"e0_member_add","按需增加成员。研究者与工程师自动配检查者，补配检查者时用 checks 指定跟进对象。",&["role"],
            json!({"role":{"type":"string","enum":["re","en","ve","ch"]},"name":text,"checks":text}));
        op(Coordinator,false,"e0_member_state","暂停、恢复或停用本群成员。停用会删除其会话与笔记。",&["member","status","reason"],
            json!({"member":text,"status":{"type":"string","enum":["paused","active","disabled"]},"reason":text}));
        op(Coordinator,false,"e0_task_delegate","把本项工作交给本群研究者或工程师。说明预期结果与依据。由接手者直接答复，你无需复述。",&["member","text"],
            json!({"member":text,"text":text,"materials":strings}));
        op(Producers,false,"e0_task_create","为新发现另开任务。若使用上游结论，dependencies 填所依赖的任务号。",&["title","reason"],
            json!({"title":text,"reason":text,"member":text,"dependencies":strings}));
        op(Producers,false,"e0_task_reopen","用反例或纠正重开本群同项目中已结束的任务。",&["task","reason"],
            json!({"task":text,"reason":text}));
        op(Producers,false,"e0_plan_submit","提交行动计划或修订及其依据，自动送给对应检查者。",&["text"],
            json!({"text":text,"reason":text}));
        let repair = fields(&["correction","cause_type","diagnosis","failure_case","regression_case"],json!({
            "correction":text,"cause_type":{"type":"string","enum":["understanding","plan","implementation","environment","evaluation"]},
            "diagnosis":text,"failure_case":text,"regression_case":text
        }));
        op(Producers,false,"e0_result_submit","提交完成声明与依据，文件成果提供相对路径和名称。修复时用 repair 指明纠正号、根因、原失败条件和应保持的反向用例，自动交给检查者和独立验证者。",&["text","evidence"],
            json!({"text":text,"evidence":text,"path":text,"name":text,"unresolved":text,"repair":repair}));
        op(Producers,false,"e0_check_request","将中途判断或草案送给本人的检查者，收到反馈后继续。",&["text"],json!({"text":text}));
        op(Producers,false,"e0_verify_request","请求独立复核具体候选及预期，收到复核反馈后继续。",&["text"],
            json!({"text":text,"member":text,"artifact":text}));
        op(Everyone,false,"e0_correction","指出原结论与反例。区分团队误判、澄清和新需求。可指定原任务、结论记录、成果、触发消息、受影响任务和同类前次纠正号。已交付的误判会重开原任务。",&["text","evidence"],
            json!({"text":text,"evidence":text,"task":text,"artifact":text,"corrects":text,"trigger":text,
                "category":{"type":"string","enum":["team_error","clarification","new_requirement"]},"previous":text,"affected_tasks":strings}));
        op(Verifier,false,"e0_verification_submit","提交独立复测，区分支持、矛盾和未知。修复复测需分别摘录原失败条件和反向用例的真实输出，填入 failure_observed 和 regression_observed。",&["method","expected","observed","scope","gaps","verdict"],
            json!({"method":text,"expected":text,"observed":text,"scope":text,"gaps":text,"failure_observed":text,"regression_observed":text,"verdict":{"type":"string","enum":["supported","contradicted","unknown"]}}));
        op(Coordinator,true,"e0_project_create","人类提出长期工作时建立项目。目标沿用原始意图，不能自行改动目标或扩大授权。",&["name","goal"],
            json!({"name":text,"goal":text}));
        op(Producers,false,"e0_project_understanding","记录对当前项目目标的理解，区分事实、假设与待确认问题。",&["text"],
            json!({"text":text,"facts":text,"hypotheses":text,"questions":text}));
        op(Producers,true,"e0_human_request","新想法供讨论，问题卡收集普通回复。只有变更目标或扩大授权时提交含依据和影响的提议卡。",&["kind","title","text"],
            json!({"kind":{"type":"string","enum":["question","proposal","idea"]},"title":text,"text":text,"options":strings,"basis":text,
                   "goal":text,"grant":fields(&["roots","network","overage"],json!({"roots":strings,"network":boolean,"overage":boolean}))}));
        op(Coordinator,true,"e0_timer_create","设置到期提醒。due_at 为 Unix 毫秒。周期重复填 interval_ms 或 daily，二者选一。",&["text","due_at"],
            json!({"text":text,"due_at":integer,"interval_ms":integer,"daily":boolean}));
        op(Coordinator,true,"e0_watch_create","对人类明确委托的文件持续关注，保存关注问题与对象。",&["text","path"],
            json!({"text":text,"path":text}));
        op(Coordinator,true,"e0_preference_save","记录人类明确要求记住的偏好。",&["text"],
            json!({"text":text}));
        ops
    })
}

pub(super) fn capabilities(group: &str, role: &str) -> String {
    let mut lines = Vec::new();
    for operation in catalog() {
        // 各角色独立提出纠正，即使只承担检查工作的成员也保留其纠正能力说明。
        let shared =
            matches!(operation.audience, Audience::Everyone) && operation.name != "e0_correction";
        if shared != role.is_empty() || !operation.allows(group, if shared { "co" } else { role }) {
            continue;
        }
        lines.push(format!("- {}", operation.description));
    }
    lines.join("\n")
}

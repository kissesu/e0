//! 使用同一份定义生成宿主工具、成员说明和运行时校验规则。
use super::*;

#[derive(Clone, Copy)]
pub(super) enum Audience {
    Everyone,
    Producers,
    Coordinator,
    Verifier,
    Checker,
}

impl Audience {
    fn includes(self, role: &str) -> bool {
        match self {
            Self::Everyone => matches!(role, "co" | "re" | "en" | "ch" | "ve"),
            Self::Producers => matches!(role, "co" | "re" | "en"),
            Self::Coordinator => role == "co",
            Self::Verifier => role == "ve",
            Self::Checker => role == "ch",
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
    pub fn allows(&self, group: &str, role: &str, grant: &Value) -> bool {
        grant["service"] != true
            && (!self.core_only || group == CORE)
            && self.audience.includes(role)
            && match self.name {
                "e0_board_search" | "e0_board_read" | "e0_effect_claim" | "e0_effect_resolve" => {
                    grant["board_read"] == true
                }
                "e0_board_post" => grant["board_write"] == true,
                "e0_board_reply" => grant["board_read"] == true && grant["board_write"] == true,
                _ => true,
            }
    }

    pub fn spec(&self, name: &str) -> Value {
        json!({"name":self.name, "description":self.description.replace("{{称呼}}",name), "inputSchema":self.schema})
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

pub(super) fn fields(required: &[&str], properties: Value) -> Value {
    json!({"type":"object", "properties":properties, "required":required, "additionalProperties":false})
}

// 首次建目标的附加约束随人类命名状态变化。通用工具签名保持稳定，便于后续原生会话接续。
pub(super) fn initial_fields(needs_name: bool) -> &'static [&'static str] {
    if needs_name {
        &["text", "facts", "hypotheses", "questions", "name"]
    } else {
        &["text", "facts", "hypotheses", "questions"]
    }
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
        op(Everyone,false,"e0_problem_report","上报问题。仅用本人本任务回执号、预设错误码、数值指标及复现类型。具名测试失败可用 e0_check 返回的 receipt，填 receipt_failed 和 command，宿主按原检查复现。",&["code","receipt","metric","reproduce"],crate::problems::schema());
        op(Everyone,false,"e0_check","申请宿主检查，同一树可复用。diff 核对差异，types 检查桌面类型，rust 传目标名或 lib 和完整用例名，desktop 传 xxx.test.ts 与完整用例名，reproduce 在基线复现并在候选复测，screenshot 传 xxx-screen.ts，验证者直接调用可看首图，传 image 填返回清单里的图片名可看其余截图。",&["kind"],
            json!({"kind":{"type":"string","enum":["diff","types","rust","desktop","reproduce","screenshot"]},"target":text,"case":text,"image":text}));
        op(Everyone,true,"e0_media_analysis","确实分析了本回合收到的原图后，逐件登记图片编号和分析结果。只有元数据时不得登记。",&["media_id","result"],json!({"media_id":text,"result":text}));
        let record = json!({"type":"string","enum":["message","handoff","receipt"]});
        op(Everyone,false,"e0_record_search","按关键词查找本群对话、本人收发的消息或所参与任务的工具回执。用返回的标识读取原文。", &["query"],
            json!({"query":text,"kind":record,"before":integer}));
        op(Everyone,false,"e0_record_read","读取一条有权查看的消息或回执原文并登记读取。",&["kind","id"],
            json!({"kind":record,"id":text}));
        op(Everyone,false,"e0_member_message","给本群某成员留言，作为有来源的资料送入其上下文。",&["member","text"],
            json!({"member":text,"text":text}));
        op(Coordinator,false,"e0_member_add","按需增加成员。在目标下添加核心协调者 co 会由其分管本目标。研究者与工程师自动配检查者，补配检查者时用 checks 指定跟进对象。",&["role"],
            json!({"role":{"type":"string","enum":["re","en","ve","ch","co"]},"name":text,"checks":text}));
        op(Coordinator,false,"e0_member_state","暂停、恢复或停用本群成员。停用会删除其会话与笔记。",&["member","status","reason"],
            json!({"member":text,"status":{"type":"string","enum":["paused","active","disabled"]},"reason":text}));
        let scope = fields(&[],json!({"roots":strings,"board_read":boolean,"board_write":boolean}));
        op(Coordinator,true,"e0_work_start","开始工作。先列出各项工作 items，project 填 e0-self（改进 e0）、已授权的项目仓库绝对路径或资料（不改代码）。修问题须填 fix=true。返回每项的 item_id、main 基线和工作树。",&["project","items"],
            json!({"project":text,"items":strings,"fix":boolean}));
        op(Coordinator,false,"e0_group_create","临时群须用开始工作返回的 item_id，填写 name、mission、work_scope、exit_when，长期群另需 reason。独立信号服务仅提交 kind=service 与 signal，授权只能缩小。",&[],
            json!({"item_id":text,"signal":crate::problems::schema()["code"],"kind":{"type":"string","enum":["work","service"]},"name":text,"mission":text,"reason":text,"work_scope":text,"temporary":boolean,"exit_when":text,"scope":scope}));
        op(Coordinator,false,"e0_group_config","读取由本群创建的群配置，提供 member 可读取其成员配置。写入时提供当前 rev 和四段 text，能力由宿主生成。核心群修改自身配置需填写 reason 并等待{{称呼}}签名。",&["group"],
            json!({"group":text,"member":text,"rev":text,"text":text,"draft_id":text,"reason":text}));
        op(Coordinator,false,"e0_task_delegate","先开始工作，再按 item_id 委派。派出后本回合结束，交回后由宿主唤醒。member 指本群研究者或工程师，跨群改用 group 和当前任务修订 rev，可附成果和依赖。",&["item_id","text"],
            json!({"item_id":text,"member":text,"group":text,"rev":integer,"text":text,"materials":strings,"dependencies":strings}));
        op(Coordinator,false,"e0_task_claim","按已知修订 rev 接手指定委派 delegation 或公开任务 public_task。公开任务可并行接手。",&["rev"],
            json!({"delegation":text,"public_task":text,"rev":integer}));
        op(Coordinator,false,"e0_task_progress","按委派号和委派修订回传进展或阻塞。完成声明、验证与成果沿原委派号回传。",&["delegation","rev","state","text"],
            json!({"delegation":text,"rev":integer,"state":{"type":"string","enum":["progress","blocked"]},"text":text}));
        op(Coordinator,false,"e0_group_handoff","将本群或所组织的群的任务移交给同目标其他群。给出任务修订 rev、接收群、依据和重组方式。交接完成才撤回原执行权。",&["task","group","rev","reason","mode"],
            json!({"task":text,"group":text,"rev":integer,"reason":text,"mode":{"type":"string","enum":["transfer","split","merge"]},"materials":strings}));
        op(Coordinator,false,"e0_group_release","使命完成后解散本群或所组织的目标群。列出移交给创建者复用的工具成果号，余下成果保留来源。",&["group","reason"],
            json!({"group":text,"reason":text,"tools":strings}));
        op(Producers,false,"e0_task_create","为新发现另开任务。派给其他成员时须使用未分配的 item_id。若使用上游结论，dependencies 填所依赖的任务号。",&["title","reason"],
            json!({"item_id":text,"title":text,"reason":text,"member":text,"dependencies":strings}));
        op(Producers,false,"e0_task_reopen","用反例或纠正重开本群同目标中已结束的任务。",&["task","reason"],
            json!({"task":text,"reason":text}));
        op(Producers,false,"e0_plan_submit","提交行动计划或修订及其依据。可按需用 e0_check_request 请对应检查者复核。",&["text"],
            json!({"text":text,"reason":text}));
        let repair = fields(&["correction","cause_type","diagnosis","failure_case","regression_case"],json!({
            "correction":text,"cause_type":{"type":"string","enum":["understanding","plan","implementation","environment","evaluation"]},
            "diagnosis":text,"failure_case":text,"regression_case":text
        }));
        op(Producers,false,"e0_result_submit","提交完成声明与依据，文件成果提供相对路径和名称。可按需用 e0_check_request 或 e0_verify_request 请求复核。修复时用 repair 指明纠正号、根因、原失败条件和应保持的反向用例，由独立验证者自动复测。",&["text","evidence"],
            json!({"text":text,"evidence":text,"path":text,"name":text,"unresolved":text,"repair":repair}));
        op(Producers,false,"e0_check_request","将中途判断或草案送给本人的检查者。同版候选的意见由宿主收齐再处理。",&["text"],json!({"text":text}));
        op(Checker,false,"e0_review_submit","对本次检查的候选提交结论与依据。疑点或证据不足须写明具体原因。",&["verdict","evidence"],
            json!({"verdict":{"type":"string","enum":["supported","contradicted","unknown"]},"evidence":text}));
        op(Producers,false,"e0_verify_request","请求独立复核具体候选及预期。同版复核全过不再唤醒，请在本回合留下正式答复。",&["text"],
            json!({"text":text,"member":text,"artifact":text}));
        op(Everyone,false,"e0_correction","指出原结论与反例。区分团队误判、澄清和新需求。可指定原任务、结论记录、成果、触发消息、受影响任务和同类前次纠正号。已交付的误判会重开原任务。",&["text","evidence"],
            json!({"text":text,"evidence":text,"task":text,"artifact":text,"corrects":text,"trigger":text,
                "category":{"type":"string","enum":["team_error","clarification","new_requirement"]},"previous":text,"affected_tasks":strings}));
        op(Verifier,false,"e0_verification_submit","提交独立复测，区分支持、矛盾和未知。修复复测需分别摘录原失败条件和反向用例的真实输出，填入 failure_observed 和 regression_observed。",&["method","expected","observed","scope","gaps","verdict"],
            json!({"method":text,"expected":text,"observed":text,"scope":text,"gaps":text,"checks":{"type":"array","items":fields(&["item_id","observed"],json!({"item_id":text,"observed":text}))},"failure_observed":text,"regression_observed":text,"verdict":{"type":"string","enum":["supported","contradicted","unknown"]}}));
        op(Coordinator,true,"e0_goal_assign","将当前目标分配给一名已登记的核心协调者。",&["member"],json!({"member":text}));
        op(Producers,true,"e0_commitment","登记跟进承诺，提供 text 和 Unix 毫秒 due_at。兑现后仅提交已完成的 id。",&[],json!({"text":text,"due_at":integer,"id":text}));
        op(Coordinator,true,"e0_goal_create","{{称呼}}提出长期工作时建立目标。目标沿用原始意图，不能自行改动目标或扩大授权。",&["name","goal"],
            json!({"name":text,"goal":text}));
        op(Producers,false,"e0_goal_understanding","记录对当前目标的理解。{{称呼}}直接新建时须分填 facts 事实、hypotheses 假设、questions 待确认问题，无此项写暂无。仅{{称呼}}未命名时由分管协调者用 name 拟名。",&["text"],
            json!({"text":text,"facts":text,"hypotheses":text,"questions":text,"name":text}));
        op(Producers,true,"e0_human_request","新想法供讨论，问题卡收集普通回复。只有变更目标或扩大授权时提交含依据和影响的提议卡。授权整份替换，提交全部 grant.roots。仅目标可开运行环境，grant.runtimes 需同时填写 ios_simulator 和 docker，省略整组表示全部关闭。",&["kind","title","text"],
            json!({"kind":{"type":"string","enum":["question","proposal","idea","system"]},"title":text,"text":text,"options":strings,"basis":text,
                   "goal":text,"grant":fields(&["roots"],json!({"roots":strings,"runtimes":fields(&["ios_simulator","docker"],json!({"ios_simulator":boolean,"docker":boolean}))}))}));
        op(Coordinator,true,"e0_timer_create","设置到期提醒。due_at 为 Unix 毫秒。周期重复填 interval_ms 或 daily，二者选一。",&["text","due_at"],
            json!({"text":text,"due_at":integer,"interval_ms":integer,"daily":boolean}));
        op(Coordinator,true,"e0_watch_create","对{{称呼}}明确委托的文件持续关注，保存关注问题与对象。",&["text","path"],
            json!({"text":text,"path":text}));
        op(Coordinator,true,"e0_preference_save","记录{{称呼}}明确要求记住的偏好。",&["text"],
            json!({"text":text}));
        ops.extend(board::catalog());
        ops.extend(ability::catalog());
        ops
    })
}

pub(super) fn permissions(db: &Connection, group: &str) -> Result<Value> {
    if group == CORE {
        return Ok(json!({"board_read":true,"board_write":true}));
    }
    if db.query_row(
        "SELECT kind='service' FROM groups WHERE id=?",
        [group],
        |r| r.get::<_, bool>(0),
    )? {
        return Ok(json!({"service":true}));
    }
    let goal: String = db.query_row("SELECT goal_id FROM groups WHERE id=?", [group], |r| {
        r.get(0)
    })?;
    organization::scope(db, &goal, group)
}

pub(super) fn capabilities(db: &Connection, group: &str, role: &str) -> Result<String> {
    let grant = permissions(db, group)?;
    let mut lines = Vec::new();
    for operation in catalog() {
        // 各角色独立提出纠正，即使只承担检查工作的成员也保留其纠正能力说明。
        let shared =
            matches!(operation.audience, Audience::Everyone) && operation.name != "e0_correction";
        if shared != role.is_empty()
            || !operation.allows(group, if shared { "co" } else { role }, &grant)
        {
            continue;
        }
        lines.push(format!("- {}", operation.description));
    }
    Ok(lines.join("\n"))
}

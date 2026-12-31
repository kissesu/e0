use super::super::catalog::{Audience::*, Operation, fields};
use super::*;

pub(super) fn catalog() -> Vec<Operation> {
    let text = json!({"type":"string","minLength":1});
    let strings = json!({"type":"array","items":text});
    let boolean = json!({"type":"boolean"});
    let origin = json!({"type":"string","enum":["human","team","unknown"]});
    let mut ops = Vec::new();
    let mut op = |audience, core_only, name, description, required: &[&str], properties| {
        ops.push(Operation {
            name,
            description,
            audience,
            core_only,
            schema: fields(required, properties),
        });
    };
    op(
        Everyone,
        false,
        "e0_ability_search",
        "查找本项工作可用的能力、输入输出、运行条件和局限。检索不会运行工具。",
        &[],
        json!({"query":text}),
    );
    op(
        Everyone,
        false,
        "e0_ability_use",
        "选择能力修订，给出用途和发现来源。返回命令须在本回合的 e0 命令沙箱中单独执行，实际调用以回执为准。",
        &["id", "reason"],
        json!({"id":text,"reason":text,"args":strings,"discovery":text,"choice":origin}),
    );
    op(
        Producers,
        false,
        "e0_ability_register",
        "把本群稳定成果登记为可复用能力。给出缺口、原办法、失败条件及独立复核号，分别摘录原例和正常行为的实际输出。已有能力提供 family。",
        &[
            "name",
            "artifact",
            "verification",
            "gap",
            "previous",
            "failure",
            "input",
            "output",
            "requirements",
            "scope",
            "limits",
            "runner",
            "failure_observed",
            "regression_observed",
        ],
        json!({"name":text,"artifact":text,"verification":text,"gap":text,"previous":text,"failure":text,
            "input":text,"output":text,"requirements":text,"scope":text,"limits":text,"runner":text,
            "failure_observed":text,"regression_observed":text,"family":text,"origin":origin,
            "network":boolean,"materials":text,"kind":{"type":"string","enum":["tool","model","method","organization"]},
            "hypothesis":text,"prediction":text,"difference":text,"before":text,"after":text}),
    );
    op(
        Coordinator,
        false,
        "e0_ability_state",
        "按修订号暂停、弃用或恢复已验证的能力。记录处置依据，保留旧任务的版本和实际调用。",
        &["id", "state", "reason"],
        json!({"id":text,"state":{"type":"string","enum":["active","disabled","deprecated"]},
            "reason":text,"incident":text}),
    );
    op(
        Everyone,
        false,
        "e0_ability_evidence",
        "给本群实际使用的能力追加结果、局限和更正。独立复核用本项工作的复核号。调用本身不能证明效果。",
        &["call", "observed", "limits"],
        json!({"call":text,"observed":text,"limits":text,"verification":text,"corrects":text}),
    );
    op(
        Coordinator,
        true,
        "e0_ability_share",
        "只在需要扩大授权时向{{称呼}}提议跨目标公开具体修订和适用条件。enabled 为 false 时立即停止该修订的跨目标共享。",
        &["id", "reason"],
        json!({"id":text,"reason":text,"enabled":boolean}),
    );
    ops
}

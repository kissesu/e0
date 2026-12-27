use super::super::catalog::{Audience::*, Operation, fields};
use super::*;

pub(super) fn operations() -> Vec<Operation> {
    let mut ops = Vec::new();
    let mut op = |audience, name, description, required: &[&str], properties| {
        ops.push(Operation {
            audience,
            name,
            description,
            core_only: false,
            schema: fields(required, properties),
        });
    };
    let text = json!({"type":"string","minLength":1});
    let groups = json!({"type":"array","items":text});
    let integer = json!({"type":"integer","minimum":1});
    let post = json!({"type":"string","enum":["discovery","help","work","result"]});
    let reference = fields(
        &["kind", "id"],
        json!({"kind":{"type":"string","enum":["task","artifact","event","memory","capability"]},"id":text}),
    );
    let refs = json!({"type":"array","items":reference});
    op(
        Everyone,
        "e0_group_message",
        "给本项目其他群发送直接消息。回复时附原消息号。",
        &["group", "text"],
        json!({"group":text,"text":text,"reply_to":text}),
    );
    op(
        Everyone,
        "e0_board_post",
        "在本项目发布发现、求助、待接手工作或成果。新帖填 type 与 text，转发仅填 source_id。可用 groups 限定接收群。",
        &[],
        json!({"type":post,"text":text,"groups":groups,"refs":refs,"source_id":text}),
    );
    op(
        Everyone,
        "e0_board_search",
        "按类型、关键词或引用对象检索有权查看的帖子摘要。需要原文时另行读取。",
        &[],
        json!({"type":post,"query":text,"ref":reference,"before":integer}),
    );
    op(
        Everyone,
        "e0_board_read",
        "读取帖子原文和可见回复，登记本次读取。",
        &["post"],
        json!({"post":text}),
    );
    op(
        Everyone,
        "e0_board_reply",
        "回复原帖或用 corrects 标记更正。回传结果时附实际成果号或复核记录号，通知发帖方和所有接手群。",
        &["post", "text"],
        json!({"post":text,"text":text,"corrects":{"type":"boolean"},"refs":refs,"artifact":text,"verification":text}),
    );
    op(
        Everyone,
        "e0_memory_write",
        "将独立复核后的结论、相反证据和适用条件写入项目记忆。修订时附 supersedes，限定接收群用 groups。",
        &["topic", "text", "scope", "verification"],
        json!({"topic":text,"text":text,"scope":text,"verification":text,"supersedes":text,"groups":groups}),
    );
    op(
        Everyone,
        "e0_memory_search",
        "检索项目记忆摘要。核对依据或冲突的修订时读取原文。",
        &[],
        json!({"query":text,"before":integer}),
    );
    op(
        Everyone,
        "e0_memory_read",
        "读取项目记忆、原复核依据和相关修订，登记本次读取。",
        &["id"],
        json!({"id":text}),
    );
    op(
        Producers,
        "e0_effect_claim",
        "对公开任务中只能生效一次的外部操作，先按唯一目的登记。仅首次返回 execute 为真时可执行，原意图号须传给外部接口。结果未知先对账。",
        &["public_task", "purpose"],
        json!({"public_task":text,"purpose":text}),
    );
    op(
        Producers,
        "e0_effect_resolve",
        "用实际执行或对账的原生工具回执确认结果。回执输出须含 JSON 对象，intent 为登记号，applied 表明是否已生效。",
        &["intent", "receipt"],
        json!({"intent":text,"receipt":text}),
    );
    ops
}

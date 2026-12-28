//! 修复群只拿到问题的固定字段，不接收原消息或原始回执。
use super::*;

pub(super) fn prompt(row: &Value) -> String {
    let step = field(row, "reproduce");
    let suite = check::suite(step)
        .map(|name| format!("相关离线用例见 e0d/tests/{name}.rs。"))
        .unwrap_or_default();
    format!(
        "问题 {}，错误码 {}，复现步骤 {}，同类信号 {} 次。{suite}\n\
        先在 e0d/tests/ 下新增一个测试文件，只用旧版已有的接口写出复现这个问题的用例，它在当前源码上必须失败。\
        再修改 e0d/src 或 desktop/src 下的源码，让新用例和已有用例都通过。已有测试、依赖和构建脚本不能改。\
        写不出能稳定失败的用例时不要修改源码，说明原因即可。不要安装、访问其他目录或提交 Git。禁止联网。\
        修复后简述修改，验证群会用固定命令独立复跑。",
        field(row, "issue"),
        field(row, "code"),
        step,
        row["frequency"],
    )
}

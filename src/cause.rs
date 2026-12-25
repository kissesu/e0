// 执行或分析停下后，由服务给出原因类别，页面据此分到「需要你」或「技术失败」。
// 只比对本机的固定说明，不从模型或供应商返回的文字里推断。
use super::*;

// 本人主动停止或取消，既不是失败，也不需要处理。
pub const OWNER: &str = "owner";
pub const LOGIN: &str = "login";
pub const MACOS: &str = "macos";
pub const RESOURCE: &str = "resource";
// 测试失败、复核退回、断线、沙箱故障，以及没有列入上面几类的全部情况。
pub const TECHNICAL: &str = "technical";

pub fn of(reason: &str) -> &'static str {
    if reason == analysis::CANCELLED {
        OWNER
    } else if accounts::dispatch::signed_out(reason) {
        LOGIN
    } else if reason.contains(workspace::repository::DENIED) {
        MACOS
    } else if reason.contains(workspace::SPACE) || accounts::dispatch::used_up(reason) {
        RESOURCE
    } else {
        TECHNICAL
    }
}

#[test]
fn only_fixed_reasons_ask_the_owner() {
    use accounts::{claude, dispatch};
    for reason in [
        dispatch::LOGIN,
        dispatch::CLI_LOGIN,
        dispatch::RELOGIN,
        claude::LOGIN,
        claude::EXTRA,
        claude::COST,
        claude::RELOGIN,
    ] {
        assert_eq!(of(reason), LOGIN, "{reason}");
        assert_eq!(of(&format!("复核中断 · {reason}")), LOGIN);
    }
    for reason in [
        dispatch::SPENT,
        claude::EMPTY,
        claude::LIMIT,
        claude::SPENT,
        workspace::SPACE,
    ] {
        assert_eq!(of(reason), RESOURCE, "{reason}");
    }
    assert_eq!(of(&dispatch::exhausted(1).to_string()), RESOURCE);
    assert_eq!(of(workspace::repository::DENIED), MACOS);
    assert_eq!(of(analysis::CANCELLED), OWNER);
    for reason in [
        "文本测试失败，检查行尾空白或冲突标记后返工",
        "独立复核拒绝，请重开返工 · 请登录后授权并清理磁盘空间",
        "模型连接已断开",
        "回合或许可已失效",
        "e0 服务曾中断，上次的执行进程已全部结束",
        guard::FAULT,
        provider::LIMITED,
        dispatch::PROVIDER,
        dispatch::UNVERIFIED,
        dispatch::UNSTARTED,
        dispatch::CUT,
        dispatch::LOST,
        claude::RUNTIME,
        claude::SDK,
    ] {
        assert_eq!(of(reason), TECHNICAL, "{reason}");
    }
}

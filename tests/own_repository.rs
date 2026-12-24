// Cargo 按顺序运行各个测试程序，因此这里开始时单元测试已经全部结束，对照用例可以独占机器。
// 用例本体需要访问服务内部的函数，仍放在 src/flow/check/tests.rs，只在启用 self-check 时编译。
use std::{io::Write, process::Command};

const CASE: &str = "flow::check::tests::own_repository_matches_terminal";

// 名称须与用例本体相同：对照时两侧按这个名称排除，否则会无限嵌套。
#[test]
fn own_repository_matches_terminal() {
    let out = Command::new(env!("CARGO"))
        .args(["test", "--locked", "--features", "self-check"])
        .args(["--bin", "e0d", "--", "--exact", CASE, "--show-output"])
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .unwrap();
    let text = [out.stdout, out.stderr].map(|v| String::from_utf8_lossy(&v).into_owned());
    println!("{}\n{}", text[0], text[1]);
    // 测试框架不显示已通过用例的输出。直接写标准错误，让普通日志也能看出对照了什么内容、两侧结果如何。
    for line in text[0].lines().filter(|line| line.starts_with("对照")) {
        let _ = std::io::stderr().write_all(format!("{line}\n").as_bytes());
    }
    assert!(out.status.success(), "对照用例未通过：{}", out.status);
    // 名称写错、用例被移走或被跳过时 Cargo 也会返回成功，须核对实际运行的名称、数量和状态。
    let lines = |start: &str| {
        let list = text[0].lines().filter(|line| line.starts_with(start));
        list.collect::<Vec<_>>()
    };
    assert_eq!(lines("running "), ["running 1 test"]);
    let ran = lines("test ")
        .into_iter()
        .filter(|line| line.contains(" ... "))
        .collect::<Vec<_>>();
    assert_eq!(ran, [format!("test {CASE} ... ok")]);
    let result = lines("test result: ");
    assert_eq!(result.len(), 1, "{result:?}");
    assert!(result[0].starts_with("test result: ok. 1 passed; 0 failed; 0 ignored;"));
}

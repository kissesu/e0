use std::{env, path::PathBuf, process::Command};

fn main() {
    // 仅宿主复跑 cargo test 的调试构建使用离线替身。发布版没有这个入口。
    println!("cargo:rustc-check-cfg=cfg(e0_replay_tests)");
    println!("cargo:rerun-if-env-changed=E0_REPLAY_TMP");
    if env::var("PROFILE").as_deref() == Ok("debug") && env::var_os("E0_REPLAY_TMP").is_some() {
        println!("cargo:rustc-cfg=e0_replay_tests");
    }
    println!("cargo:rerun-if-changed=src/kernel/sandbox/launch.c");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        println!("cargo:rerun-if-changed=src/kernel/phone/power.c");
        println!("cargo:rustc-link-lib=framework=IOKit");
        println!("cargo:rustc-link-lib=framework=SystemConfiguration");
        println!("cargo:rustc-link-lib=framework=CFNetwork");
        println!("cargo:rustc-link-lib=framework=CoreFoundation");
        cc::Build::new()
            .file("src/kernel/phone/power.c")
            .compile("e0power");
        let output = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("e0-sandbox");
        let status = Command::new("/usr/bin/clang")
            .args([
                "-Os",
                "-Wall",
                "-Wextra",
                "-Werror",
                "-x",
                "objective-c",
                "-framework",
                "AppKit",
                "src/kernel/sandbox/launch.c",
                "-o",
            ])
            .arg(output)
            .status()
            .expect("无法编译命令沙箱启动器");
        assert!(status.success(), "命令沙箱启动器编译失败");
    }
}

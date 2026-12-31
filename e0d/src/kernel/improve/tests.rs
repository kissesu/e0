use super::source;

#[test]
fn kernel_paths_are_protected_and_runtime_paths_are_not() {
    for path in [
        "e0d/src/kernel/approval/keys.rs",
        "e0d/src/kernel/improve/check.rs",
        "e0d/src/kernel/record.rs",
        "e0d/src/kernel/upgrade-v9.sql",
        "e0d/src/kernel/native_policy.rs",
        "e0d/src/kernel/sandbox/launch.c",
        "e0d/src/kernel/merge.rs",
        "e0d/src/kernel/merge/release.rs",
        "e0d/src/native/process/commands.rs",
        "e0d/src/problems.rs",
        "e0d/src/checklist/check.rs",
        "e0d/src/checklist/rules.rs",
        "e0d/src/checklist/review.rs",
        "e0d/src/checklist/preflight.rs",
        "e0d/src/kernel/sandbox/gui.sb",
        "e0d/src/native/transport.rs",
        "desktop/runtime/claude-tools.mjs",
        "desktop/runtime/relay/main.go",
        "desktop/runtime/Login.m",
        "desktop/runtime/Permissions.m",
        "desktop/scripts/build.mjs",
        "desktop/scripts/package.mjs",
        "e0d/src/kernel/codemode.rs",
        "e0d/src/lib.rs",
        "desktop/src/main.ts",
        "desktop/src/presence.ts",
        "desktop/src/renderer/approvals.tsx",
        "desktop/src/renderer/runtimes.ts",
    ] {
        assert!(source::sensitive(path), "未识别宿主内核 {path}");
    }
    for path in [
        "e0d/src/follow/parse.rs",
        "e0d/src/queue.rs",
        "e0d/src/native/process.rs",
        "e0d/src/ensemble/catalog.rs",
        "e0d/src/observer/mod.rs",
        "e0d/src/db.rs",
        "desktop/src/renderer/chat.tsx",
    ] {
        assert!(!source::sensitive(path), "误把群运行时当作内核 {path}");
    }
}

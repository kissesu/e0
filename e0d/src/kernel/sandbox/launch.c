// 只接受宿主给出的规则、工作目录和参数。以新的责任进程启动，禁止继承客户端的环境和额外描述符。
#import <AppKit/AppKit.h>
#include <errno.h>
#include <fcntl.h>
#include <sys/sysctl.h>
#include <signal.h>
#include <spawn.h>
#include <stdio.h>
#include <string.h>
#include <sys/wait.h>
#include <unistd.h>

extern int responsibility_spawnattrs_setdisclaim(posix_spawnattr_t *, int) __attribute__((weak_import));

static int fail(int error) {
    fprintf(stderr, "无法在独立隐私权限下启动命令沙箱：%s\n", strerror(error));
    return 125;
}

int main(int count, char **args) {
    if (count == 2 && !strcmp(args[1], "--window")) {
        // 在复跑所用的同一沙箱里创建不显示的窗口，不接触桌面应用或用户内容。
        @autoreleasepool {
            [NSApplication sharedApplication];
            [NSApp setActivationPolicy:NSApplicationActivationPolicyProhibited];
            if (![NSScreen mainScreen]) return 1;
            NSWindow *window = [[NSWindow alloc] initWithContentRect:NSMakeRect(0, 0, 2, 2)
                styleMask:NSWindowStyleMaskBorderless backing:NSBackingStoreBuffered defer:NO];
            return window && window.windowNumber > 0 ? 0 : 1;
        }
    }
    if (count == 3 && !strcmp(args[1], "--probe")) {
        // 规则文件只能由启动器读取。浏览器启动前也要能查询虚拟机标志。
        int value;
        size_t length = sizeof(value);
        if (open(args[2], O_RDONLY) != -1 || errno != EPERM) return fail(EPERM);
        if (sysctlbyname("kern.hv_vmm_present", &value, &length, NULL, 0) && errno != ENOENT)
            return fail(errno);
        return 0;
    }
    if (count < 4 || args[1][0] != '/' || args[2][0] != '/') return fail(EINVAL);
    if (!responsibility_spawnattrs_setdisclaim) return fail(ENOTSUP);
    if (chdir(args[2])) return fail(errno);
    posix_spawnattr_t attr;
    posix_spawn_file_actions_t files;
    int error;
    if ((error = posix_spawnattr_init(&attr)) ||
        (error = responsibility_spawnattrs_setdisclaim(&attr, 1)) ||
        (error = posix_spawnattr_setflags(&attr, POSIX_SPAWN_CLOEXEC_DEFAULT)) ||
        (error = posix_spawn_file_actions_init(&files))) return fail(error);
    for (int fd = 0; fd <= 2; ++fd)
        if ((error = posix_spawn_file_actions_addinherit_np(&files, fd))) return fail(error);

    // 只在 sandbox-exec 成功之后才由 env 解释宿主列出的环境参数与程序。
    char *argv[count + 3];
    argv[0] = "/usr/bin/sandbox-exec";
    argv[1] = "-f";
    argv[2] = args[1];
    argv[3] = "--";
    argv[4] = "/usr/bin/env";
    for (int i = 3; i <= count; ++i) argv[i + 2] = args[i];
    char *env[] = { "PATH=/usr/bin:/bin", NULL };
    pid_t pid;
    if ((error = posix_spawn(&pid, argv[0], &files, &attr, argv, env))) return fail(error);
    int status;
    while (waitpid(pid, &status, 0) < 0)
        if (errno != EINTR) return fail(errno);
    return WIFEXITED(status) ? WEXITSTATUS(status) : 128 + WTERMSIG(status);
}

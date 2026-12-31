#import <Foundation/Foundation.h>
#import <ServiceManagement/ServiceManagement.h>
#include <unistd.h>

// 登录代理只做两件事，管理本应用的登录项，或在系统登录时把进程交给同包的守护程序。
int main(int argc, const char *argv[]) {
    @autoreleasepool {
        if (argc != 2) return 1;
        if (!strcmp(argv[1], "guard")) {
            NSURL *resources = NSBundle.mainBundle.bundleURL.URLByDeletingLastPathComponent.URLByDeletingLastPathComponent;
            NSURL *exe = [resources URLByAppendingPathComponent:@"e0d"];
            execl(exe.fileSystemRepresentation, "e0d", "guard", NULL);
            perror("无法启动同包宿主");
            return 1;
        }
        SMAppService *agent = [SMAppService agentServiceWithPlistName:@"local.e0.guard.plist"];
        SMAppServiceStatus status = agent.status;
        NSError *error = nil;
        if (!strcmp(argv[1], "settings")) {
            [SMAppService openSystemSettingsLoginItems];
        } else if (!strcmp(argv[1], "enable")) {
            // 第一次登记前，系统也可能返回 NotFound。用户在系统设置中关闭时不能替他重新开启。
            if (status == SMAppServiceStatusNotRegistered || status == SMAppServiceStatusNotFound) {
                [agent registerAndReturnError:&error];
                status = agent.status;
            }
        } else if (!strcmp(argv[1], "refresh")) {
            // 系统按登记时的签名放行代理。换版后的程序签名不同，仍开启时按新程序重新登记。
            if (status == SMAppServiceStatusEnabled) {
                if ([agent unregisterAndReturnError:&error]) [agent registerAndReturnError:&error];
                status = agent.status;
            }
        } else if (!strcmp(argv[1], "disable")) {
            [agent unregisterAndReturnError:&error];
            status = agent.status;
        } else if (strcmp(argv[1], "status")) {
            return 1;
        }
        if (error && status != SMAppServiceStatusRequiresApproval) {
            fprintf(stderr, "登录代理操作失败 %s %ld\n", error.domain.UTF8String, (long)error.code);
            return 1;
        }
        if (status == SMAppServiceStatusRequiresApproval) puts("requires-approval");
        else if (status == SMAppServiceStatusEnabled) puts("enabled");
        else puts("disabled");
        return 0;
    }
}

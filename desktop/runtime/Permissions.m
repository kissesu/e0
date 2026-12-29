// 在 e0 主进程下查本应用的通知权限。查询不初始化 Electron 会自动申请权限的通知器。
#import <AppKit/AppKit.h>
#import <UserNotifications/UserNotifications.h>
#include <node_api.h>

static void reply(napi_env env, napi_value callback, void *context, void *state) {
    if (!env) return;
    napi_value receiver, value;
    napi_get_undefined(env, &receiver);
    napi_create_string_utf8(env, state, NAPI_AUTO_LENGTH, &value);
    napi_call_function(env, receiver, callback, 1, &value, NULL);
}

static void finish(napi_threadsafe_function callback, const char *state) {
    napi_call_threadsafe_function(callback, (void *)state, napi_tsfn_nonblocking);
    napi_release_threadsafe_function(callback, napi_tsfn_release);
}

static napi_value notifications(napi_env env, napi_callback_info info) {
    napi_value args[2], name;
    size_t count = 2;
    bool request;
    napi_threadsafe_function callback;
    napi_create_string_utf8(env, "e0.notifications", NAPI_AUTO_LENGTH, &name);
    if (napi_get_cb_info(env, info, &count, args, NULL, NULL) != napi_ok || count != 2 ||
        napi_get_value_bool(env, args[0], &request) != napi_ok ||
        napi_create_threadsafe_function(env, args[1], NULL, name, 1, 1, NULL, NULL, NULL,
                                        reply, &callback) != napi_ok) {
        napi_throw_error(env, NULL, "无法查询通知权限");
        return NULL;
    }
    // 未打包的 Electron 不是 e0，不查询或改变它的授权。
    if (![NSBundle.mainBundle.bundleIdentifier isEqualToString:@"local.e0"]) {
        finish(callback, "development");
        return NULL;
    }
    UNUserNotificationCenter *center = UNUserNotificationCenter.currentNotificationCenter;
    if (request) {
        [center requestAuthorizationWithOptions:UNAuthorizationOptionAlert | UNAuthorizationOptionSound | UNAuthorizationOptionBadge
                             completionHandler:^(BOOL granted, NSError *error) {
            finish(callback, error ? "failed" : granted ? "granted" : "denied");
        }];
    } else {
        [center getNotificationSettingsWithCompletionHandler:^(UNNotificationSettings *settings) {
            if (!settings) return finish(callback, "failed");
            switch (settings.authorizationStatus) {
                case UNAuthorizationStatusNotDetermined: return finish(callback, "default");
                case UNAuthorizationStatusAuthorized: return finish(callback, "granted");
                default: return finish(callback, "denied");
            }
        }];
    }
    return NULL;
}

// 恢复码到期只检查剪贴板的所有权。用户后来复制的内容无需读取，也不能被清除。
static napi_value copyCode(napi_env env, napi_callback_info info) {
    napi_value value;
    size_t count = 1, length;
    char code[54];
    if (napi_get_cb_info(env, info, &count, &value, NULL, NULL) != napi_ok || count != 1 ||
        napi_get_value_string_utf8(env, value, code, sizeof(code), &length) != napi_ok || length != 53) {
        napi_throw_error(env, NULL, "恢复码格式无效");
        return NULL;
    }
    NSPasteboard *board = NSPasteboard.generalPasteboard;
    NSInteger change = [board clearContents];
    if (![board setString:[NSString stringWithUTF8String:code] forType:NSPasteboardTypeString]) {
        napi_throw_error(env, NULL, "无法复制恢复码");
        return NULL;
    }
    dispatch_after(dispatch_time(DISPATCH_TIME_NOW, 60 * NSEC_PER_SEC), dispatch_get_main_queue(), ^{
        if (board.changeCount == change) [board clearContents];
    });
    return NULL;
}

NAPI_MODULE_INIT() {
    napi_property_descriptor methods[] = {
        { "notifications", NULL, notifications, NULL, NULL, NULL, napi_default, NULL },
        { "copyCode", NULL, copyCode, NULL, NULL, NULL, napi_default, NULL },
    };
    napi_define_properties(env, exports, 2, methods);
    return exports;
}

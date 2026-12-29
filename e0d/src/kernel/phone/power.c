#include <IOKit/ps/IOPowerSources.h>
#include <IOKit/ps/IOPSKeys.h>
#include <IOKit/pwr_mgt/IOPMLib.h>
#include <IOKit/IOMessage.h>
#include <SystemConfiguration/SystemConfiguration.h>
#include <CFNetwork/CFNetwork.h>
#include <stdio.h>
#include <string.h>

// 只阻止接电时的系统闲置睡眠。显示器、合盖和用户主动睡眠不受限制。
int e0_power_ac(void) {
    CFTypeRef info = IOPSCopyPowerSourcesInfo();
    if (!info) return -1;
    CFStringRef source = IOPSGetProvidingPowerSourceType(info);
    int ac = source ? CFEqual(source, CFSTR(kIOPSACPowerValue)) : -1;
    CFRelease(info);
    return ac;
}

int e0_phone_power(IOPMAssertionID *assertion, int active) {
    if (active)
        return IOPMAssertionCreateWithName(kIOPMAssertionTypePreventUserIdleSystemSleep,
            kIOPMAssertionLevelOn, CFSTR("e0 Phone Access"), assertion);
    return IOPMAssertionRelease(*assertion);
}

// 后台没有 NSApplication。系统发出睡眠或唤醒通知时，直接唤醒在等回执的手机。
typedef int (*PowerEvent)(const void *, int);
typedef struct {
    io_connect_t connection;
    const void *state;
    PowerEvent event;
} PowerListener;

static void changed(void *context, io_service_t service, natural_t type, void *argument) {
    (void)service;
    PowerListener *listener = context;
    if (type == kIOMessageSystemWillSleep)
        listener->event(listener->state, 1);
    if (type == kIOMessageSystemHasPoweredOn)
        listener->event(listener->state, 2);
    if (type == kIOMessageCanSystemSleep || type == kIOMessageSystemWillSleep)
        IOAllowPowerChange(listener->connection, (long)argument);
}

static void network_changed(SCDynamicStoreRef store, CFArrayRef keys, void *context) {
    (void)store;
    (void)keys;
    PowerListener *listener = context;
    listener->event(listener->state, 3);
}

static CFRunLoopSourceRef network_source(PowerListener *listener) {
    SCDynamicStoreContext ctx = {0, listener, NULL, NULL, NULL};
    SCDynamicStoreRef store = SCDynamicStoreCreate(NULL, CFSTR("e0"), network_changed, &ctx);
    if (!store) return NULL;
    const void *patterns[] = {
        CFSTR("State:/Network/Global/(IPv4|IPv6|DNS|Proxies)"),
        CFSTR("State:/Network/Interface/[^/]+/(Link|IPv4|IPv6|AirPort)"),
        CFSTR("Setup:/Network/Service/[^/]+/Proxies")
    };
    CFArrayRef keys = CFArrayCreate(NULL, patterns, 3, &kCFTypeArrayCallBacks);
    CFRunLoopSourceRef source = NULL;
    if (SCDynamicStoreSetNotificationKeys(store, NULL, keys))
        source = SCDynamicStoreCreateRunLoopSource(NULL, store, 0);
    CFRelease(keys);
    CFRelease(store);
    return source;
}

int e0_system_watch(int network, const void *state, PowerEvent event) {
    IONotificationPortRef port;
    io_object_t notification;
    PowerListener listener = {IO_OBJECT_NULL, state, event};
    listener.connection = IORegisterForSystemPower(&listener, &port, changed, &notification);
    if (!listener.connection) return -1;
    CFRunLoopSourceRef source = IONotificationPortGetRunLoopSource(port);
    CFRunLoopAddSource(CFRunLoopGetCurrent(), source, kCFRunLoopDefaultMode);
    CFRunLoopSourceRef changes = network ? network_source(&listener) : NULL;
    if (changes) CFRunLoopAddSource(CFRunLoopGetCurrent(), changes, kCFRunLoopDefaultMode);
    while ((!network || changes) && event(state, 0))
        CFRunLoopRunInMode(kCFRunLoopDefaultMode, 1, false);
    if (changes) {
        CFRunLoopRemoveSource(CFRunLoopGetCurrent(), changes, kCFRunLoopDefaultMode);
        CFRelease(changes);
    }
    CFRunLoopRemoveSource(CFRunLoopGetCurrent(), source, kCFRunLoopDefaultMode);
    IODeregisterForSystemPower(&notification);
    IOServiceClose(listener.connection);
    IONotificationPortDestroy(port);
    return network && !changes ? -1 : 0;
}

// 由系统针对实际的 HTTPS 地址解析例外列表。自动脚本和不能给两个客户端统一使用的
// 代理类型不当成直连。只取主机和端口，不向钥匙串索取任何资料。
int e0_proxy(const char *url, char *out, size_t length) {
    CFDictionaryRef settings = CFNetworkCopySystemProxySettings();
    if (!settings) return -1;
    CFURLRef target = CFURLCreateWithBytes(NULL, (const UInt8 *)url, strlen(url), kCFStringEncodingUTF8, NULL);
    CFArrayRef choices = target ? CFNetworkCopyProxiesForURL(target, settings) : NULL;
    CFRelease(settings);
    if (target) CFRelease(target);
    if (!choices) return -1;
    int result = -1;
    if (CFArrayGetCount(choices) > 0) {
        CFDictionaryRef first = CFArrayGetValueAtIndex(choices, 0);
        CFStringRef type = CFDictionaryGetValue(first, kCFProxyTypeKey);
        if (type && CFEqual(type, kCFProxyTypeNone)) result = 0;
        else if (type && (CFEqual(type, kCFProxyTypeHTTPS) || CFEqual(type, kCFProxyTypeHTTP))) {
            CFStringRef name = CFDictionaryGetValue(first, kCFProxyHostNameKey);
            CFNumberRef number = CFDictionaryGetValue(first, kCFProxyPortNumberKey);
            char host[512];
            int port;
            if (name && number && CFStringGetCString(name, host, sizeof(host), kCFStringEncodingUTF8)
                && CFNumberGetValue(number, kCFNumberIntType, &port) && port > 0 && port < 65536) {
                const char *format = strchr(host, ':') && host[0] != '[' ? "http://[%s]:%d" : "http://%s:%d";
                int written = snprintf(out, length, format, host, port);
                if (written > 0 && (size_t)written < length) result = 1;
            }
        }
    }
    CFRelease(choices);
    return result;
}

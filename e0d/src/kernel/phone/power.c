#include <IOKit/ps/IOPowerSources.h>
#include <IOKit/ps/IOPSKeys.h>
#include <IOKit/pwr_mgt/IOPMLib.h>
#include <IOKit/IOMessage.h>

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

int e0_phone_watch(const void *state, PowerEvent event) {
    IONotificationPortRef port;
    io_object_t notification;
    PowerListener listener = {IO_OBJECT_NULL, state, event};
    listener.connection = IORegisterForSystemPower(&listener, &port, changed, &notification);
    if (!listener.connection) return -1;
    CFRunLoopSourceRef source = IONotificationPortGetRunLoopSource(port);
    CFRunLoopAddSource(CFRunLoopGetCurrent(), source, kCFRunLoopDefaultMode);
    while (event(state, 0))
        CFRunLoopRunInMode(kCFRunLoopDefaultMode, 1, false);
    CFRunLoopRemoveSource(CFRunLoopGetCurrent(), source, kCFRunLoopDefaultMode);
    IODeregisterForSystemPower(&notification);
    IOServiceClose(listener.connection);
    IONotificationPortDestroy(port);
    return 0;
}

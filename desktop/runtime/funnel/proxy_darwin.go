package main

/*
#cgo LDFLAGS: -framework CoreFoundation -framework CFNetwork
#include <CoreFoundation/CoreFoundation.h>
#include <CFNetwork/CFNetwork.h>
#include <stdlib.h>
#include <string.h>
#include <netdb.h>

typedef struct {
    char host[NI_MAXHOST];
    int port;
    int socks;
} ProxyAddress;

// 由系统按目标地址应用当前网络及其例外列表，只取代理类型、主机和端口。
static ProxyAddress proxyForOrigin(const char *origin) {
    ProxyAddress result = {0};
    CFDictionaryRef settings = CFNetworkCopySystemProxySettings();
    if (!settings) return result;
    CFURLRef url = CFURLCreateWithBytes(NULL, (const UInt8 *)origin, strlen(origin), kCFStringEncodingUTF8, NULL);
    CFArrayRef list = url ? CFNetworkCopyProxiesForURL(url, settings) : NULL;
    if (list && CFArrayGetCount(list)) {
        CFDictionaryRef first = CFArrayGetValueAtIndex(list, 0);
        CFStringRef type = CFDictionaryGetValue(first, kCFProxyTypeKey);
        CFStringRef host = CFDictionaryGetValue(first, kCFProxyHostNameKey);
        CFNumberRef port = CFDictionaryGetValue(first, kCFProxyPortNumberKey);
        result.socks = CFEqual(type, kCFProxyTypeSOCKS);
        if ((result.socks || CFEqual(type, kCFProxyTypeHTTP) || CFEqual(type, kCFProxyTypeHTTPS)) &&
            host && port && CFStringGetCString(host, result.host, sizeof(result.host), kCFStringEncodingUTF8))
            CFNumberGetValue(port, kCFNumberIntType, &result.port);
    }
    if (list) CFRelease(list);
    if (url) CFRelease(url);
    CFRelease(settings);
    return result;
}
*/
import "C"

import (
	"net"
	"net/url"
	"strconv"
	"unsafe"
)

func systemProxy(target *url.URL) (*url.URL, error) {
	host := target.Hostname()
	if host == "localhost" || net.ParseIP(host).IsLoopback() {
		return nil, nil
	}
	origin := C.CString(target.Scheme + "://" + target.Host)
	defer C.free(unsafe.Pointer(origin))
	addr := C.proxyForOrigin(origin)
	if addr.port == 0 {
		return nil, nil
	}
	// macOS 的 HTTPS 代理通过 HTTP CONNECT 建隧道。
	scheme := "http"
	if addr.socks != 0 {
		scheme = "socks5"
	}
	return &url.URL{Scheme: scheme, Host: net.JoinHostPort(C.GoString(&addr.host[0]), strconv.Itoa(int(addr.port)))}, nil
}

// Node-API 的稳定入口。只在独立子进程加载，在第一次读取管道之前收紧整个进程。
#include <sandbox.h>
#include <sys/socket.h>
#include <fcntl.h>
#include <netinet/in.h>
#include <unistd.h>
#include <errno.h>
#include <sys/resource.h>

typedef struct napi_env__ *napi_env;
typedef struct napi_value__ *napi_value;

napi_value napi_register_module_v1(napi_env env, napi_value exports) {
    struct rlimit cpu = { 6, 7 };
    struct rlimit core = { 0, 0 };
    if (setrlimit(RLIMIT_CORE, &core) || setrlimit(RLIMIT_CPU, &cpu) ||
        sandbox_init("(version 1)(deny default)", 0, NULL)) _exit(120);
    // 在系统层尝试打开公共文件及连接回环地址。沙箱失效时不接收任何请求。
    if (open("/etc/hosts", O_RDONLY) != -1 || errno != EPERM) _exit(121);
    if (open("/dev/null", O_WRONLY) != -1 || errno != EPERM) _exit(123);
    int fd = socket(AF_INET, SOCK_STREAM, 0);
    if (fd != -1) {
        struct sockaddr_in local = { .sin_family=AF_INET, .sin_port=htons(1), .sin_addr.s_addr=htonl(INADDR_LOOPBACK) };
        if (connect(fd, (struct sockaddr *)&local, sizeof(local)) != -1 || errno != EPERM) _exit(122);
        close(fd);
    }
    return exports;
}

#!/bin/sh
# 只模拟同包组件的管道消息。真实的登录、确认和转发在 tsnet 测试控制服务器上验证。
set -eu
work=$(/usr/bin/dirname "$0")
test "$PWD" = "$HOME" && test "$(/usr/bin/basename "$PWD")" = tsnet
printf 'http://127.0.0.1:%s' "$1" >"$work/proxy"
printf '%s\n' "$$" >"$work/started"
if test -f "$work/login"; then
    echo '{"state":"login","url":"https://login.tailscale.com/a/e0-isolated"}'
    while test ! -f "$work/authenticated"; do /bin/sleep 0.1; done
    echo '{"state":"funnel","url":"https://login.tailscale.com/admin/e0-isolated"}'
    while test ! -f "$work/approved"; do /bin/sleep 0.1; done
fi
if test -f "$work/host"; then
    printf '{"state":"ready","host":"%s"}\n' "$(/bin/cat "$work/host")"
else
    echo '{"state":"ready","host":"e0.example.ts.net"}'
fi
if test -f "$work/watch"; then
    while test ! -f "$work/removed"; do /bin/sleep 0.1; done
    echo '{"state":"login","url":"https://login.tailscale.com/a/e0-again"}'
fi
read -r end || :
echo "$$" >"$work/stopped"

#!/bin/sh
# 只模拟安装进度和专线状态，HTTP 由测试通过临时 Unix 套接字发送。
set -eu
work=$(/usr/bin/dirname "$0")
test -S "$1" && test "$2" = phone.example.test
printf '%s' "$1" >"$work/proxy"
printf '%s\n' "$$" >"$work/started"
if test -n "$3"; then
    test "$3" = test-server
    printf '%s\n' '{"state":"installing"}'
    if test -f "$work/conflict"; then
        printf '%s\n' '{"state":"conflict","digest":"test","preview":"443 端口已用于 HTTPS。核对分流配置。\nlisten 443;\nssl_preread on;"}'
        read -r approval
        test "$approval" = approve
    fi
    printf '%s\n' '{"state":"installed"}'
    if test -f "$work/dns"; then
        printf '%s\n' '{"state":"dns","records":["phone.example.test A 192.0.2.5","phone.example.test CAA 0 issue \"letsencrypt.org; accounturi=https://acme.invalid/acct/1; validationmethods=tls-alpn-01\""]}'
        while test ! -f "$work/confirmed"; do /bin/sleep 0.1; done
        printf '%s\n' '{"state":"certificate"}'
    fi
fi
printf '%s\n' '{"state":"ready"}'
read -r end || :
echo "$$" >"$work/stopped"

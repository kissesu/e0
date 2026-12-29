#!/bin/sh
set -eu
cd "$(dirname "$0")"
printf '%s\n' "$*" >> calls
case "$*" in
  version) if test -f version; then cat version; else echo 1.90.0; fi ;;
  'status --json')
    if test -f node-status; then cat node-status; else
      echo '{"BackendState":"Running","Self":{"DNSName":"mac.example.ts.net.","CapMap":{"funnel":[],"https://tailscale.com/cap/funnel-ports?ports=443,8443,10000":[]}},"CurrentTailnet":{"MagicDNSEnabled":true},"CertDomains":["mac.example.ts.net"]}'
    fi ;;
  'serve status --json')
    if test -f proxy; then
      published=$(cat port)
      printf '{"TCP":{"%s":{"HTTPS":true}},"Web":{"mac.example.ts.net:%s":{"Handlers":{"/":{"Proxy":"%s"}}}},"AllowFunnel":{"mac.example.ts.net:%s":true}}\n' "$published" "$published" "$(cat proxy)" "$published"
    elif test -f existing; then
      cat existing
    else
      echo '{"TCP":{"8443":{"HTTPS":true}}}'
    fi ;;
  'funnel --bg --https='*' http://127.0.0.1:'*) printf '%s' "${3#--https=}" > port; printf '%s' "$4" > proxy ;;
  'serve https:443 / http://127.0.0.1:'*) printf '443' > port; printf '%s' "$4" > proxy ;;
  'funnel 443 on'|'funnel 443 off') : ;;
  'funnel --https='*' off'|'serve https:443 / off') rm proxy port ;;
  *) exit 1 ;;
esac

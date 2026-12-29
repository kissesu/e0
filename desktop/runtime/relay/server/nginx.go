package main

import (
	"bytes"
	"errors"
	"fmt"
	"net"
	"os"
	"os/exec"
	"path/filepath"
	"regexp"
	"sort"
	"strings"

	"local.e0/relay/wire"
)

const nginxMain = "/etc/nginx/nginx.conf"
const internal = "127.0.0.1:9443"

type change struct {
	path          string
	before, after []byte
}
type plan struct {
	bind    string
	edits   []change
	preview string
}

var listenLine = regexp.MustCompile(`(?m)^([\t ]*)listen[\t ]+(?:0\.0\.0\.0:)?443([\t ]+[^;#\n]*);[\t ]*(?:#[^\n]*)?$`)
var listeners = regexp.MustCompile(`(?m)^[^#\n]*\blisten\s+(?:0\.0\.0\.0:)?443(?:\s|;)`)
var serverNames = regexp.MustCompile(`(?m)\bserver_name\s+([^;]+);`)
var inUse = regexp.MustCompile(`(?m)^\s*(stream\s*\{|real_ip_header\s+)|\bproxy_protocol\b`)

// 只接受能完整列出变动的标准 HTTPS 监听。保留其余站点原始客户端地址。
// 所有预览都来自当前服务器文件，批准后再核对一次摘要，拒绝套用过期方案。
func nginxPlan(host string, files map[string][]byte) (plan, error) {
	var paths []string
	for path := range files {
		paths = append(paths, path)
	}
	sort.Strings(paths)
	p := plan{bind: internal}
	var preview strings.Builder
	preview.WriteString("443 端口已用于 HTTPS。按域名分流，现有网站仍在原域名提供服务，通过 PROXY 协议保留来访地址。检查配置通过后平滑重载 Nginx。\n")
	count := 0
	for _, path := range paths {
		b := files[path]
		for _, rule := range serverNames.FindAllSubmatch(b, -1) {
			for _, name := range strings.Fields(string(rule[1])) {
				if strings.EqualFold(strings.Trim(name, `"'.`), host) {
					return p, errors.New("这个子域名已被现有网站使用，请改用独立子域名")
				}
			}
		}
		if inUse.Match(b) {
			return p, errors.New("已有独立的转发或来源地址规则，无法安全地自动修改 Nginx")
		}
		n := len(listenLine.FindAll(b, -1))
		if n != len(listeners.FindAll(b, -1)) {
			return p, errors.New("无法单独识别现有网站的 443 监听，请先拆分监听配置")
		}
		var invalid bool
		next := listenLine.ReplaceAllFunc(b, func(line []byte) []byte {
			match := listenLine.FindSubmatch(line)
			args := string(match[2])
			if !strings.Contains(" "+strings.Join(strings.Fields(args), " ")+" ", " ssl ") {
				invalid = true
			}
			before := string(line)
			after := string(match[1]) + "listen 127.0.0.1:8443" + args + " proxy_protocol;\n" + string(match[1]) + "set_real_ip_from 127.0.0.1;\n" + string(match[1]) + "real_ip_header proxy_protocol;"
			fmt.Fprintf(&preview, "\n%s\n- %s\n+ %s\n", path, before, strings.ReplaceAll(after, "\n", "\n+ "))
			count++
			return []byte(after)
		})
		if invalid {
			return p, errors.New("443 端口未使用标准的 Nginx HTTPS 配置")
		}
		if path == nginxMain {
			extra := fmt.Sprintf(`
# e0 仅转发指定子域名，HTTPS 在 Mac 终止
stream {
    map $ssl_preread_server_name $e0_upstream {
        %s %s;
        default 127.0.0.1:8443;
    }
    server {
        listen 443;
        ssl_preread on;
        proxy_protocol on;
        proxy_pass $e0_upstream;
    }
}
`, host, internal)
			next = append(next, extra...)
			fmt.Fprintf(&preview, "\n%s 末尾新增\n%s", path, extra)
		}
		if !bytes.Equal(b, next) {
			p.edits = append(p.edits, change{path, b, next})
		}
	}
	if count == 0 || files[nginxMain] == nil {
		return p, errors.New("443 端口已被占用，未找到可独立修改的 Nginx HTTPS 入口，现有服务未改动")
	}
	p.preview = preview.String()
	return p, nil
}

func inspect(host string) (plan, error) {
	l, err := net.Listen("tcp4", ":443")
	if err == nil {
		l.Close()
		return plan{bind: ":443"}, nil
	}
	for _, addr := range []string{internal, "127.0.0.1:8443"} {
		l, err = net.Listen("tcp4", addr)
		if err != nil {
			return plan{}, errors.New("用于分流的本机端口已被占用，现有服务未改动")
		}
		l.Close()
	}
	dump, err := exec.Command("nginx", "-T").Output()
	if err != nil {
		return plan{}, errors.New("443 端口已被占用，无法核对 Nginx 配置。请先为 e0 子域名设置 SNI 透传或提供独立的 443 入口")
	}
	files := map[string][]byte{}
	for _, line := range strings.Split(string(dump), "\n") {
		if !strings.HasPrefix(line, "# configuration file ") {
			continue
		}
		path, err := filepath.EvalSymlinks(strings.TrimSuffix(strings.TrimPrefix(line, "# configuration file "), ":"))
		if err != nil || !filepath.IsAbs(path) {
			return plan{}, errors.New("无法读取现有网站配置路径")
		}
		files[path], err = os.ReadFile(path)
		if err != nil {
			return plan{}, err
		}
	}
	return nginxPlan(host, files)
}
func (p plan) commit(approved string, nginx func(...string) error) (err error) {
	if len(p.edits) == 0 {
		return nil
	}
	if approved == "" || approved != p.digest() {
		return errors.New("网站配置已变化，需要重新确认")
	}
	var installed []change
	defer func() {
		if err == nil {
			return
		}
		for _, edit := range installed {
			if e := os.WriteFile(edit.path, edit.before, 0); e != nil {
				err = errors.Join(err, e)
			}
		}
	}()
	for _, edit := range p.edits {
		current, e := os.ReadFile(edit.path)
		if e != nil || !bytes.Equal(current, edit.before) {
			return errors.New("网站配置已变化，需要重新确认")
		}
		installed = append(installed, edit)
		if err = os.WriteFile(edit.path, edit.after, 0); err != nil {
			return err
		}
	}
	if nginx("-t") != nil {
		return errors.New("Nginx 配置检查未通过，已还原，原有服务未重载")
	}
	if nginx("-s", "reload") != nil {
		return errors.New("Nginx 重载失败，已还原原配置")
	}
	return nil
}
func (p plan) digest() string {
	text := p.preview
	for _, edit := range p.edits {
		text += wire.Digest(edit.before)
	}
	return wire.Digest([]byte(text))
}

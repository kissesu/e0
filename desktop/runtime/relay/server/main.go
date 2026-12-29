// Linux 上的中转只读 ClientHello、转发 TLS 字节。网站的私钥与 ACME 账号从不上传。
package main

import (
	"bytes"
	"crypto/x509"
	"encoding/base64"
	"encoding/json"
	"errors"
	"fmt"
	"net"
	"os"
	"os/exec"
	"path/filepath"
	"time"

	"local.e0/relay/wire"
)

const home = "/var/lib/e0-relay"
const unit = "/etc/systemd/system/e0-relay.service"
const service = `[Unit]
Description=e0 phone relay
After=network-online.target

[Service]
Type=notify
TimeoutStartSec=20
User=e0-relay
WorkingDirectory=/var/lib/e0-relay
ExecStart=/var/lib/e0-relay/relay
Restart=always
RestartSec=2
StateDirectory=e0-relay
StateDirectoryMode=0700
AmbientCapabilities=CAP_NET_BIND_SERVICE
CapabilityBoundingSet=CAP_NET_BIND_SERVICE
NoNewPrivileges=yes
PrivateTmp=yes
ProtectSystem=strict
ProtectHome=yes
ProtectKernelTunables=yes
ProtectControlGroups=yes
RestrictAddressFamilies=AF_INET AF_INET6 AF_UNIX
UMask=0077

[Install]
WantedBy=multi-user.target
`

type settings struct {
	Host, Bind string
	Peer       []byte
}
type receipt struct {
	Peer                   []byte
	Preview, Digest, Error string
}

func tool(name string, args ...string) error {
	if err := exec.Command(name, args...).Run(); err != nil {
		return fmt.Errorf("%s 未能完成：%w", name, err)
	}
	return nil
}

func provision(host string, peer []byte, approved string) (receipt, error) {
	var answer receipt
	if os.Geteuid() != 0 {
		return answer, errors.New("安装中转需要服务器上的管理员权限")
	}
	if !wire.ValidHost(host) {
		return answer, errors.New("中转域名无效")
	}
	cert, err := x509.ParseCertificate(peer)
	if err != nil || cert.VerifyHostname(host) != nil {
		return answer, errors.New("Mac 身份无效")
	}
	var old settings
	existing, err := os.ReadFile(filepath.Join(home, "settings.json"))
	if err == nil {
		if json.Unmarshal(existing, &old) != nil || old.Host != host || !bytes.Equal(peer, old.Peer) {
			return answer, errors.New("服务器已经绑定其他域名或 Mac，未替换原有中转")
		}
		id, err := wire.Identity(home, host, true)
		if err != nil {
			return answer, err
		}
		answer.Peer = id.Certificate[0]
		return answer, tool("systemctl", "enable", "--now", "e0-relay.service")
	}
	if !os.IsNotExist(err) {
		return answer, err
	}
	if _, err = os.Lstat(unit); !os.IsNotExist(err) {
		return answer, errors.New("服务器已有同名服务，未改动")
	}
	p, err := inspect(host)
	if err != nil {
		return answer, err
	}
	if len(p.edits) > 0 && p.digest() != approved {
		answer.Preview = p.preview
		answer.Digest = p.digest()
		return answer, nil
	}
	exe, err := os.Executable()
	if err != nil {
		return answer, err
	}
	binary, err := os.ReadFile(exe)
	if err != nil {
		return answer, err
	}
	if err = os.Mkdir(home, 0700); err != nil {
		return answer, err
	}
	installed, created := false, false
	defer func() {
		if !installed {
			if _, err := os.Stat(unit); err == nil {
				tool("systemctl", "disable", "--now", "e0-relay.service")
				os.Remove(unit)
				tool("systemctl", "daemon-reload")
			}
			os.RemoveAll(home)
			if created {
				tool("userdel", "e0-relay")
			}
		}
	}()
	// 不复用同名的既有账户。仅在本次用户创建成功后才允许失败回滚删除它。
	if err = tool("useradd", "--system", "--home-dir", home, "--shell", "/usr/sbin/nologin", "--no-create-home", "e0-relay"); err != nil {
		return answer, errors.New("无法创建专用中转账户，请检查服务器是否已有同名账户")
	}
	created = true
	id, err := wire.Identity(home, host, true)
	if err != nil {
		return answer, err
	}
	data, err := json.Marshal(settings{host, p.bind, peer})
	if err != nil {
		return answer, err
	}
	if err = wire.Save(filepath.Join(home, "settings.json"), data, 0600); err != nil {
		return answer, err
	}
	if err = wire.Save(filepath.Join(home, "relay"), binary, 0700); err != nil {
		return answer, err
	}
	if err = tool("chown", "-R", "e0-relay", home); err != nil {
		return answer, err
	}
	if err = wire.Save(unit, []byte(service), 0644); err != nil {
		return answer, err
	}
	if err = tool("systemctl", "daemon-reload"); err != nil {
		return answer, err
	}
	if err = tool("systemctl", "enable", "--now", "e0-relay.service"); err != nil {
		return answer, err
	}
	if err = p.commit(approved, func(args ...string) error { return tool("nginx", args...) }); err != nil {
		return answer, err
	}
	answer.Peer = id.Certificate[0]
	installed = true
	return answer, nil
}
func serve() error {
	data, err := os.ReadFile("settings.json")
	if err != nil {
		return err
	}
	var cfg settings
	if err = json.Unmarshal(data, &cfg); err != nil {
		return err
	}
	me, err := wire.Identity(".", cfg.Host, true)
	if err != nil {
		return err
	}
	secure, err := wire.Secure(cfg.Host, me, cfg.Peer, true)
	if err != nil {
		return err
	}
	binary, err := os.ReadFile("relay")
	if err != nil {
		return err
	}
	server := wire.Relay{Host: cfg.Host, TLS: secure, Version: wire.Digest(binary), Proxied: cfg.Bind == internal, Upgrade: func(data []byte) error {
		if err := wire.Save("relay", data, 0700); err != nil {
			return err
		}
		time.AfterFunc(time.Second, func() { os.Exit(0) })
		return nil
	}}
	l, err := net.Listen("tcp4", cfg.Bind)
	if err != nil {
		return err
	}
	defer l.Close()
	// 监听成功后才允许安装程序继续变更网站。启动失败让 systemd 返回错误。
	if path := os.Getenv("NOTIFY_SOCKET"); path != "" {
		notify, err := net.Dial("unixgram", path)
		if err != nil {
			return err
		}
		_, err = notify.Write([]byte("READY=1"))
		notify.Close()
		if err != nil {
			return err
		}
	}
	return server.Serve(l)
}
func main() {
	if len(os.Args) == 5 && os.Args[1] == "install" {
		peer, err := base64.RawURLEncoding.DecodeString(os.Args[3])
		var result receipt
		if err == nil {
			result, err = provision(os.Args[2], peer, os.Args[4])
		}
		if err != nil {
			result.Error = err.Error()
		}
		json.NewEncoder(os.Stdout).Encode(result)
		return
	}
	if err := serve(); err != nil {
		fmt.Fprintln(os.Stderr, err)
		os.Exit(1)
	}
}

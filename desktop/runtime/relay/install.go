package main

import (
	"context"
	"encoding/base64"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"net"
	"os"
	"os/exec"
	"path/filepath"
	"regexp"
	"strings"
	"time"
)

const systemSSH = "/usr/bin/ssh"

var loginPattern = regexp.MustCompile(`^([a-zA-Z0-9_][a-zA-Z0-9_.-]*@)?[a-zA-Z0-9_][a-zA-Z0-9_.-]*$`)

func shellWord(s string) string { return "'" + strings.ReplaceAll(s, "'", "'\\''") + "'" }

// 交互仅由终端里的系统 ssh 或远端 sudo 完成。e0 不创建密码框，不接管终端输入或输出。
func interactive(ctx context.Context, dir string, args []string) error {
	var words []string
	for _, arg := range args {
		words = append(words, shellWord(arg))
	}
	file := filepath.Join(dir, "e0.command")
	done := filepath.Join(dir, "result")
	os.Remove(done)
	script := "#!/bin/sh\n" + systemSSH + " " + strings.Join(words, " ") + "\nresult=$?\nprintf '%s\\n' \"$result\" > " + shellWord(done) + "\nexit \"$result\"\n"
	if err := os.WriteFile(file, []byte(script), 0700); err != nil {
		return err
	}
	if err := exec.CommandContext(ctx, "/usr/bin/open", "-a", "Terminal", file).Run(); err != nil {
		return err
	}
	timeout := time.NewTimer(5 * time.Minute)
	defer timeout.Stop()
	for {
		select {
		case <-ctx.Done():
			return ctx.Err()
		case <-timeout.C:
			return errors.New("终端验证已超时，未继续安装")
		case <-time.After(300 * time.Millisecond):
			b, err := os.ReadFile(done)
			if os.IsNotExist(err) {
				continue
			}
			if err != nil {
				return err
			}
			if string(b) != "0\n" {
				return errors.New("系统 ssh 未完成授权，已停止设置")
			}
			return nil
		}
	}
}

func address(ctx context.Context, login string) (string, error) {
	if !loginPattern.MatchString(login) {
		return "", errors.New("请填入 用户@地址 或本机 SSH 配置里的名字")
	}
	b, err := exec.CommandContext(ctx, systemSSH, "-G", "--", login).Output()
	if err != nil {
		return "", errors.New("系统 ssh 无法读取这个登录配置")
	}
	for _, line := range strings.Split(string(b), "\n") {
		if strings.HasPrefix(line, "hostname ") {
			ips, err := net.DefaultResolver.LookupIP(ctx, "ip4", strings.TrimSpace(line[9:]))
			if err != nil || len(ips) == 0 {
				break
			}
			return ips[0].String(), nil
		}
	}
	return "", errors.New("未找到服务器的 IPv4 地址")
}

type loginSession struct{ socket, login string }

func (s loginSession) run(ctx context.Context, command string, stdin io.Reader) (string, error) {
	cmd := exec.CommandContext(ctx, systemSSH, "-S", s.socket, "-oBatchMode=yes", "-oClearAllForwardings=yes", "-T", "--", s.login, command)
	cmd.Stdin = stdin
	out, err := cmd.Output()
	if err != nil {
		return "", errors.New("远程命令未完成，请检查登录权限和服务器环境")
	}
	return strings.TrimSpace(string(out)), nil
}
func (s loginSession) close() {
	ctx, cancel := context.WithTimeout(context.Background(), 5*time.Second)
	defer cancel()
	exec.CommandContext(ctx, systemSSH, "-S", s.socket, "-O", "exit", "--", s.login).Run()
}

func install(ctx context.Context, host, login string, public []byte, confirm <-chan string, r *reporter) (config, error) {
	var cfg config
	r.set(progress{State: "installing"})
	ip, err := address(ctx, login)
	if err != nil {
		return cfg, err
	}
	dir, err := os.MkdirTemp("/private/tmp", "e0-ssh-")
	if err != nil {
		return cfg, err
	}
	defer os.RemoveAll(dir)
	s := loginSession{filepath.Join(dir, "master"), login}
	master := []string{"-M", "-S", s.socket, "-oControlPersist=600", "-oConnectTimeout=15", "-oClearAllForwardings=yes", "-Nf", "--", login}
	batch := append([]string{"-oBatchMode=yes", "-oStrictHostKeyChecking=yes"}, master...)
	if err = exec.CommandContext(ctx, systemSSH, batch...).Run(); err != nil {
		if ctx.Err() != nil {
			return cfg, ctx.Err()
		}
		r.set(progress{State: "terminal"})
		if err = interactive(ctx, dir, master); err != nil {
			return cfg, err
		}
	}
	defer s.close()
	r.set(progress{State: "installing"})
	arch, err := s.run(ctx, "uname -sm", nil)
	if err != nil {
		return cfg, err
	}
	cpu := map[string]string{"Linux x86_64": "amd64", "Linux aarch64": "arm64"}[arch]
	if cpu == "" {
		return cfg, errors.New("中转需要有 systemd 的 Linux x86_64 或 arm64 服务器")
	}
	work, err := s.run(ctx, "umask 077; mktemp -d /tmp/e0-install.XXXXXXXX", nil)
	if err != nil || !regexp.MustCompile(`^/tmp/e0-install\.[a-zA-Z0-9]{8}$`).MatchString(work) {
		return cfg, errors.New("服务器无法创建临时安装目录")
	}
	defer func() {
		ctx, cancel := context.WithTimeout(context.Background(), 8*time.Second)
		defer cancel()
		s.run(ctx, "rm -f "+work+"/relay "+work+"/result; rmdir "+work, nil)
	}()
	exe, err := os.Executable()
	if err != nil {
		return cfg, err
	}
	binary, err := os.Open(filepath.Join(filepath.Dir(exe), "relay-linux-"+cpu))
	if err != nil {
		return cfg, err
	}
	defer binary.Close()
	if _, err = s.run(ctx, "umask 077; cat > "+work+"/relay && chmod 700 "+work+"/relay", binary); err != nil {
		return cfg, err
	}
	approved := "-"
	for {
		// 参数只取自校验过的域名、本机公钥和预览摘要。远程 stdout 只接收安装结果。
		args := fmt.Sprintf("%s/relay install %s %s %s", work, host, base64.RawURLEncoding.EncodeToString(public), approved)
		out, err := s.run(ctx, "if [ \"$(id -u)\" = 0 ]; then "+args+"; elif sudo -n true 2>/dev/null; then sudo -n "+args+"; else echo AUTH; fi", nil)
		if err != nil {
			return cfg, err
		}
		if out == "AUTH" {
			r.set(progress{State: "terminal"})
			cmd := "umask 077; sudo " + args + " > " + work + "/result"
			if err = interactive(ctx, dir, []string{"-S", s.socket, "-tt", "--", login, cmd}); err != nil {
				return cfg, err
			}
			out, err = s.run(ctx, "cat "+work+"/result", nil)
			if err != nil {
				return cfg, err
			}
		}
		var reply struct {
			Peer                   []byte
			Preview, Digest, Error string
		}
		if json.Unmarshal([]byte(out), &reply) != nil {
			return cfg, errors.New("无法读取服务器的安装结果")
		}
		if reply.Error != "" {
			return cfg, errors.New(reply.Error)
		}
		if reply.Preview == "" {
			if len(reply.Peer) == 0 {
				return cfg, errors.New("服务器未返回中转身份")
			}
			return config{Host: host, IP: ip, Peer: reply.Peer}, nil
		}
		if !regexp.MustCompile(`^[a-f0-9]{64}$`).MatchString(reply.Digest) {
			return cfg, errors.New("配置摘要无效")
		}
		r.set(progress{State: "conflict", Preview: reply.Preview, Digest: reply.Digest})
		select {
		case <-ctx.Done():
			return cfg, ctx.Err()
		case op := <-confirm:
			if op != "approve" {
				return cfg, errors.New("已取消网站配置更改")
			}
		}
		approved = reply.Digest
		r.set(progress{State: "installing"})
	}
}

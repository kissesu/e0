// e0 独立的 tsnet 设备。与 e0d 之间只传步骤、官方链接和实际域名。
// 关闭标准输入即撤销发布，连宿主异常退出也不会留下独立的公网代理。
package main

import (
	"context"
	"encoding/json"
	"errors"
	"io"
	"log"
	"net/http"
	"net/http/httputil"
	"net/url"
	"os"
	"strconv"
	"strings"
	"time"

	"tailscale.com/ipn"
	"tailscale.com/net/tshttpproxy"
	"tailscale.com/tsnet"
	"tailscale.com/types/logger"
)

type step struct {
	State string `json:"state"`
	URL   string `json:"url,omitempty"`
	Host  string `json:"host,omitempty"`
}

// 只限制组件没有给出下一步的时间，登录、管理员审批及已发布的入口不计时。
func reportSteps(cancel context.CancelFunc, out *json.Encoder) func(step) error {
	const limit = 30 * time.Second
	timer := time.AfterFunc(limit, cancel)
	return func(s step) error {
		if s.State == "connecting" {
			timer.Reset(limit)
		} else {
			timer.Stop()
		}
		return out.Encode(s)
	}
}

func main() {
	if len(os.Args) != 2 {
		os.Exit(1)
	}
	port, err := strconv.ParseUint(os.Args[1], 10, 16)
	if err != nil || port == 0 {
		os.Exit(1)
	}
	dir, err := os.Getwd()
	if err != nil {
		os.Exit(1)
	}
	if err := tshttpproxy.SetProxyFunc(systemProxy); err != nil {
		os.Exit(1)
	}
	node := &tsnet.Server{Dir: dir, Hostname: "e0", UserLogf: logger.Discard}
	out := json.NewEncoder(os.Stdout)
	ctx, cancel := context.WithCancelCause(context.Background())
	defer cancel(nil)
	go func() {
		_, _ = io.Copy(io.Discard, os.Stdin)
		cancel(nil)
	}()
	context.AfterFunc(ctx, func() {
		// ListenFunnel 的内部 Up 在等待网络时不能传入取消信号。
		time.Sleep(2 * time.Second)
		os.Exit(0)
	})
	report := reportSteps(func() { cancel(context.DeadlineExceeded) }, out)
	err = serve(ctx, node, uint16(port), report)
	if context.Cause(ctx) == context.DeadlineExceeded || (err != nil && ctx.Err() == nil) {
		_ = out.Encode(step{State: "error"})
		os.Exit(1)
	}
}

// 固定目标，不能由外部请求选择上游。宿主还会独立核对 Host、Origin、会话和防伪造标记。
func proxy(port uint16, host string) *http.Server {
	target := &url.URL{Scheme: "http", Host: "127.0.0.1:" + strconv.Itoa(int(port))}
	forward := &httputil.ReverseProxy{
		Rewrite: func(r *httputil.ProxyRequest) {
			r.SetURL(target)
			r.Out.Host = r.In.Host
		},
		Transport: &http.Transport{ResponseHeaderTimeout: 30 * time.Second, IdleConnTimeout: 30 * time.Second},
	}
	return &http.Server{
		Handler: http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
			if r.Host != host || r.Method == http.MethodConnect || r.URL.IsAbs() {
				http.NotFound(w, r)
				return
			}
			forward.ServeHTTP(w, r)
		}),
		ReadHeaderTimeout: 10 * time.Second, ReadTimeout: 60 * time.Second, IdleTimeout: 60 * time.Second,
		ErrorLog: log.New(io.Discard, "", 0),
	}
}

func serve(ctx context.Context, node *tsnet.Server, port uint16, send func(step) error, options ...tsnet.FunnelOption) error {
	lc, err := node.LocalClient()
	if err != nil {
		return err
	}
	defer node.Close()
	var server *http.Server
	var stopped chan error
	closeServer := func() {
		if server != nil {
			server.Close()
			server = nil
			stopped = nil
		}
	}
	defer closeServer()
	var last step
	report := func(s step) error {
		if last == s {
			return nil
		}
		last = s
		return send(s)
	}
	startedLogin := false
	poll := func() error {
		ctx, cancel := context.WithTimeout(ctx, 12*time.Second)
		defer cancel()
		status, err := lc.StatusWithoutPeers(ctx)
		if err != nil {
			return err
		}
		switch status.BackendState {
		case "NeedsLogin":
			if server != nil {
				closeServer()
				if err := report(step{State: "connecting"}); err != nil {
					return err
				}
			}
			if status.AuthURL != "" {
				return report(step{State: "login", URL: status.AuthURL})
			}
			if !startedLogin {
				startedLogin = true
				return lc.StartLoginInteractive(ctx)
			}
			return nil
		case "NeedsMachineAuth":
			closeServer()
			return report(step{State: "approval"})
		case "Running":
			startedLogin = false
		default:
			return nil
		}
		if status.Self == nil {
			return errors.New("缺少本机设备状态")
		}
		if ipn.CheckFunnelAccess(443, status.Self) != nil || len(status.CertDomains) == 0 {
			closeServer()
			if last.State == "funnel" || last.State == "connecting" {
				return nil
			}
			info, err := lc.QueryFeature(ctx, "funnel")
			if err != nil {
				return err
			}
			if info.Complete {
				return report(step{State: "connecting"})
			}
			if info.URL == "" {
				return errors.New("未获得 Funnel 确认地址")
			}
			return report(step{State: "funnel", URL: info.URL})
		}
		// ListenFunnel 使用控制服务器返回的第一个证书域名，包括实际分配的设备名。
		host := strings.TrimSuffix(status.CertDomains[0], ".")
		if server != nil {
			if host != last.Host {
				closeServer()
				return report(step{State: "renamed"})
			}
			return nil
		}
		ln, err := node.ListenFunnel("tcp", ":443", append(options, tsnet.FunnelOnly())...)
		if err != nil {
			return err
		}
		server = proxy(port, host)
		stopped = make(chan error, 1)
		go func(s *http.Server, done chan error) { done <- s.Serve(ln) }(server, stopped)
		return report(step{State: "ready", Host: host})
	}
	timer := time.NewTicker(time.Second)
	defer timer.Stop()
	for {
		if err := poll(); err != nil {
			return err
		}
		if last.State == "renamed" {
			return nil
		}
		select {
		case <-ctx.Done():
			return nil
		case err := <-stopped:
			return err
		case <-timer.C:
		}
	}
}

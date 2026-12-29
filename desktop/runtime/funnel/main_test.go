package main

import (
	"bufio"
	"context"
	"crypto/tls"
	"crypto/x509"
	"encoding/json"
	"fmt"
	"io"
	"net"
	"net/http"
	"net/http/httptest"
	"net/url"
	"strconv"
	"strings"
	"sync/atomic"
	"testing"
	"testing/synctest"
	"time"

	"tailscale.com/net/netns"
	"tailscale.com/net/tshttpproxy"
	"tailscale.com/tailcfg"
	"tailscale.com/tailcfg/nodecap"
	"tailscale.com/tsnet"
	"tailscale.com/tstest/integration"
	"tailscale.com/tstest/integration/testcontrol"
	"tailscale.com/types/logger"
)

func TestMain(m *testing.M) {
	if err := tshttpproxy.SetProxyFunc(systemProxy); err != nil {
		panic(err)
	}
	m.Run()
}

func TestConnectionDeadline(t *testing.T) {
	synctest.Test(t, func(t *testing.T) {
		ctx, cancel := context.WithCancel(t.Context())
		defer cancel()
		reportSteps(cancel, json.NewEncoder(io.Discard))
		synctest.Sleep(30 * time.Second)
		if ctx.Err() == nil {
			t.Fatal("组件没有返回下一步时必须结束等待")
		}
	})
	synctest.Test(t, func(t *testing.T) {
		ctx, cancel := context.WithCancel(t.Context())
		defer cancel()
		report := reportSteps(cancel, json.NewEncoder(io.Discard))
		for _, state := range []string{"login", "approval", "funnel", "ready"} {
			if err := report(step{State: state}); err != nil {
				t.Fatal(err)
			}
			synctest.Sleep(time.Hour)
			if ctx.Err() != nil {
				t.Fatal("不应中断", state)
			}
		}
		if err := report(step{State: "connecting"}); err != nil {
			t.Fatal(err)
		}
		synctest.Sleep(30 * time.Second)
		if ctx.Err() == nil {
			t.Fatal("再次连接时应重新计时")
		}
	})
}

func TestLocalAccessSkipsSystemProxy(t *testing.T) {
	for _, host := range []string{"localhost", "127.0.0.1:3000", "[::1]:3000"} {
		proxy, err := systemProxy(&url.URL{Scheme: "http", Host: host})
		if err != nil || proxy != nil {
			t.Fatal("本机转发不得经过系统代理", host)
		}
	}
}

func until(t *testing.T, predicate func() bool) {
	t.Helper()
	for until := time.Now().Add(20 * time.Second); time.Now().Before(until); time.Sleep(50 * time.Millisecond) {
		if predicate() {
			return
		}
	}
	t.Fatal("等待本地控制服务器超时")
}

// 由第二个 tsnet 节点扮演 Funnel 入口，经 Tailscale PeerAPI 升级为到 e0 的连接。
func ingress(ctx context.Context, relay *tsnet.Server, peer, target string) (net.Conn, error) {
	c, err := relay.Dial(ctx, "tcp", peer)
	if err != nil {
		return nil, err
	}
	r, _ := http.NewRequest(http.MethodPost, "http://"+peer+"/v0/ingress", nil)
	r.Header.Set("Tailscale-Ingress-Src", "127.0.0.1:5678")
	r.Header.Set("Tailscale-Ingress-Target", target)
	if err = r.Write(c); err != nil {
		c.Close()
		return nil, err
	}
	res, err := http.ReadResponse(bufio.NewReader(c), r)
	if err != nil {
		c.Close()
		return nil, err
	}
	res.Body.Close()
	if res.StatusCode != 101 {
		c.Close()
		return nil, fmt.Errorf("Funnel 未接受连接 %d", res.StatusCode)
	}
	return c, nil
}

func TestFunnel(t *testing.T) {
	netns.SetEnabled(false)
	t.Cleanup(func() { netns.SetEnabled(true) })
	for _, k := range []string{"TS_AUTHKEY", "TS_AUTH_KEY", "TS_CLIENT_ID", "TS_CLIENT_SECRET", "TSNET_FORCE_LOGIN"} {
		t.Setenv(k, "")
	}
	const host = "e0.example.ts.net"
	const enable = "https://login.tailscale.com/admin/fixture-funnel"
	var removed atomic.Bool
	control := &testcontrol.Server{
		DERPMap:   integration.RunDERPAndSTUN(t, logger.Discard, "127.0.0.1"),
		DNSConfig: &tailcfg.DNSConfig{Proxied: true}, MagicDNSDomain: "example.ts.net",
		RequireAuth: true, DefaultNodeCapabilities: &tailcfg.NodeCapMap{},
		Logf: logger.Discard,
		// testcontrol 未实现此端点。仅为真正的 QueryFeature 请求补上控制端回复。
		MaybeRejectRequest: func(r *http.Request) (int, string, string) {
			if removed.Load() && r.URL.Path == "/machine/map" {
				return http.StatusNotFound, "", "node not found"
			}
			if r.URL.Path != "/machine/feature/query" {
				return 0, "", ""
			}
			var req tailcfg.QueryFeatureRequest
			if json.NewDecoder(r.Body).Decode(&req) != nil || req.Feature != "funnel" || req.NodeKey.IsZero() {
				return 400, "", "请求有误"
			}
			return 200, "", `{"URL":"` + enable + `","ShouldWait":true}`
		},
	}
	control.HTTPTestServer = httptest.NewServer(control)
	t.Cleanup(control.HTTPTestServer.Close)
	// 测试证书仅在这两个进程内有效，不接触系统钥匙串或 ACME。
	cert := httptest.NewTLSServer(nil)
	defer cert.Close()
	roots := x509.NewCertPool()
	roots.AddCert(cert.Certificate())
	backend := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if r.Host != host || r.Header.Get("Origin") != "https://"+host || r.URL.Path != "/api/view" {
			http.NotFound(w, r)
			return
		}
		io.WriteString(w, "隔离手机入口")
	}))
	defer backend.Close()
	port := backend.Listener.Addr().(*net.TCPAddr).Port
	ctx, cancel := context.WithTimeout(t.Context(), 75*time.Second)
	defer cancel()
	state := t.TempDir()
	node := &tsnet.Server{Dir: state, Hostname: "e0", ControlURL: control.BaseURL(), UserLogf: logger.Discard}
	updates := make(chan step, 10)
	done := make(chan error, 1)
	go func() {
		done <- serve(ctx, node, uint16(port), func(s step) error { updates <- s; return nil },
			tsnet.FunnelTLSConfig(&tls.Config{Certificates: cert.TLS.Certificates}))
	}()
	next := func(name string) step {
		t.Helper()
		select {
		case s := <-updates:
			if s.State != name {
				t.Fatalf("期望 %s，得到 %s", name, s.State)
			}
			return s
		case err := <-done:
			t.Fatalf("发布提前停止 %v", err)
		case <-time.After(20 * time.Second):
			t.Fatal("等待超时", name)
		}
		return step{}
	}
	login := next("login")
	if !strings.HasPrefix(login.URL, control.BaseURL()+"/auth/") || !control.CompleteAuth(login.URL) {
		t.Fatal("登录未交给测试控制服务器")
	}
	if next("funnel").URL != enable {
		t.Fatal("没有使用控制服务器的确认页")
	}
	lc, err := node.LocalClient()
	if err != nil {
		t.Fatal(err)
	}
	st, err := lc.StatusWithoutPeers(ctx)
	if err != nil {
		t.Fatal(err)
	}
	key := st.Self.PublicKey
	caps := tailcfg.NodeCapMap{nodecap.HTTPS: {}, nodecap.Funnel: {}, nodecap.FunnelPorts + "?ports=443": {}}
	control.SetNodeCapMap(key, caps)
	if next("ready").Host != host {
		t.Fatal("证书域名不符")
	}
	cfg, err := lc.GetServeConfig(ctx)
	if err != nil || len(cfg.AllowFunnel) != 1 || !cfg.AllowFunnel[host+":443"] {
		t.Fatal("发布范围不符", err)
	}
	relay := &tsnet.Server{Dir: t.TempDir(), Hostname: "relay", ControlURL: control.BaseURL(), UserLogf: logger.Discard}
	relayClient, err := relay.LocalClient()
	if err != nil {
		t.Fatal(err)
	}
	defer relay.Close()
	until(t, func() bool {
		s, err := relayClient.StatusWithoutPeers(ctx)
		return err == nil && s.AuthURL != "" && control.CompleteAuth(s.AuthURL)
	})
	peer, err := relay.Up(ctx)
	if err != nil {
		t.Fatal(err)
	}
	control.SetUnsignedPeerAPIOnly(peer.Self.PublicKey, true)
	until(t, func() bool {
		found, err := lc.WhoIs(ctx, peer.TailscaleIPs[0].String())
		return err == nil && found.Node.UnsignedPeerAPIOnly
	})
	addr, err := url.Parse(st.Self.PeerAPIURL[1])
	if err != nil {
		t.Fatal(err)
	}
	client := &http.Client{Timeout: 5 * time.Second, Transport: &http.Transport{
		DisableKeepAlives: true, TLSClientConfig: &tls.Config{RootCAs: roots, ServerName: "example.com"},
		DialContext: func(ctx context.Context, _, target string) (net.Conn, error) {
			return ingress(ctx, relay, addr.Host, target)
		},
	}}
	get := func(path, domain string) (int, string, error) {
		r, _ := http.NewRequest(http.MethodGet, "https://"+host+path, nil)
		r.Host = domain
		r.Header.Set("Origin", "https://"+host)
		resp, err := client.Do(r)
		if err != nil {
			return 0, "", err
		}
		defer resp.Body.Close()
		body, err := io.ReadAll(resp.Body)
		return resp.StatusCode, string(body), err
	}
	if code, body, err := get("/api/view", host); err != nil || code != 200 || body != "隔离手机入口" {
		t.Fatal(code, body, err)
	}
	for _, sample := range [][2]string{{"/rpc", host}, {"/api/view", "127.0.0.1:" + strconv.Itoa(port)}} {
		if code, _, err := get(sample[0], sample[1]); err != nil || code != 404 {
			t.Fatal("越界请求", code, err)
		}
	}
	control.SetNodeCapMap(key, tailcfg.NodeCapMap{})
	next("funnel")
	if _, _, err := get("/api/view", host); err == nil {
		t.Fatal("撤销发布权限后仍然能访问")
	}
	control.SetNodeCapMap(key, caps)
	next("ready")
	if code, _, err := get("/api/view", host); err != nil || code != 200 {
		t.Fatal("恢复权限后未重新发布", code, err)
	}
	cancel()
	if err := <-done; err != nil {
		t.Fatal(err)
	}
	if _, _, err := get("/api/view", host); err == nil {
		t.Fatal("关闭后仍然能访问")
	}
	// 重建节点，仍复用自己的设备密钥，控制服务器不再发出登录挑战。
	again := &tsnet.Server{Dir: state, Hostname: "e0", ControlURL: control.BaseURL(), UserLogf: logger.Discard}
	back, stop := context.WithTimeout(t.Context(), 30*time.Second)
	defer stop()
	saved, err := again.Up(back)
	if err != nil || saved.Self.PublicKey != key {
		t.Fatal("重新启动时没有复用设备身份", err)
	}
	// 与 Tailscale 的 TestNodeRemovedHealth 一致，控制端删机后对下一次 map 请求返回 404。
	again.Close()
	removed.Store(true)
	removedNode := &tsnet.Server{Dir: state, Hostname: "e0", ControlURL: control.BaseURL(), UserLogf: logger.Discard}
	go func() {
		done <- serve(back, removedNode, uint16(port), func(s step) error { updates <- s; return nil },
			tsnet.FunnelTLSConfig(&tls.Config{Certificates: cert.TLS.Certificates}))
	}()
	if !strings.HasPrefix(next("login").URL, control.BaseURL()+"/auth/") {
		t.Fatal("设备失效后未回到登录步骤")
	}
	stop()
	if err := <-done; err != nil {
		t.Fatal(err)
	}
}

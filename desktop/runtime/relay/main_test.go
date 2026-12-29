package main

import (
	"bytes"
	"compress/gzip"
	"context"
	"crypto/tls"
	"crypto/x509"
	"io"
	"net"
	"net/http"
	"os"
	"path/filepath"
	"strings"
	"sync"
	"testing"
	"time"

	"local.e0/relay/wire"
)

const domain = "phone.example.test"

func must[T any](t *testing.T, v T, e error) T {
	t.Helper()
	if e != nil {
		t.Fatal(e)
	}
	return v
}

func listener(t *testing.T, network, addr string) net.Listener {
	t.Helper()
	l, err := net.Listen(network, addr)
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { l.Close() })
	return l
}

// 模拟中转系统能看到的全部明文，包括解开专线后的载荷。
type capture struct {
	net.Listener
	mu    sync.Mutex
	data  bytes.Buffer
	links []net.Conn
}
type tapped struct {
	net.Conn
	owner *capture
}

func (c tapped) Read(data []byte) (int, error) {
	n, err := c.Conn.Read(data)
	c.owner.mu.Lock()
	c.owner.data.Write(data[:n])
	c.owner.mu.Unlock()
	return n, err
}
func (c *capture) Accept() (net.Conn, error) {
	link, err := c.Listener.Accept()
	if err != nil {
		return nil, err
	}
	c.mu.Lock()
	c.links = append(c.links, link)
	c.mu.Unlock()
	return tapped{link, c}, nil
}
func (c *capture) disconnect() {
	c.mu.Lock()
	defer c.mu.Unlock()
	for _, link := range c.links {
		link.Close()
	}
	c.links = nil
}
func (c *capture) check(t *testing.T, marker string) {
	c.mu.Lock()
	defer c.mu.Unlock()
	if c.data.Len() == 0 || !bytes.Contains(c.data.Bytes(), []byte(domain)) || bytes.Contains(c.data.Bytes(), []byte(marker)) {
		t.Fatal("没有截获域名或截获了 HTTPS 内容")
	}
}

func identity(t *testing.T, server bool) tls.Certificate {
	t.Helper()
	cert, err := wire.Identity(t.TempDir(), domain, server)
	return must(t, cert, err)
}

func setup(t *testing.T, certs *certificates, backend http.Handler) (string, *wire.Tunnel, *capture, *capture) {
	t.Helper()
	// Unix 路径在 macOS 上不能超过 103 字节。
	dir, err := os.MkdirTemp("/private/tmp", "e0-r-")
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { os.RemoveAll(dir) })
	socket := filepath.Join(dir, "http")
	l := listener(t, "unix", socket)
	origin := &http.Server{Handler: backend}
	go origin.Serve(l)
	t.Cleanup(func() { origin.Close() })
	relay, mac := identity(t, true), identity(t, false)
	server, err := wire.Secure(domain, relay, mac.Certificate[0], true)
	if err != nil {
		t.Fatal(err)
	}
	client, err := wire.Secure(domain, mac, relay.Certificate[0], false)
	if err != nil {
		t.Fatal(err)
	}
	public := &capture{Listener: listener(t, "tcp4", "127.0.0.1:0")}
	addr := public.Addr().String()
	r := &wire.Relay{Host: domain, TLS: server, Version: wire.Digest([]byte("linux"))}
	go r.Serve(public)
	t.Cleanup(public.disconnect)
	tunnel := &wire.Tunnel{TLS: client, Address: addr, Software: func(string) ([]byte, error) { return []byte("linux"), nil }}
	tunnel.Start(t.Context())
	inner := &capture{Listener: tunnel}
	serverHTTP := website(socket, certs)
	go serverHTTP.ServeTLS(inner, "", "")
	t.Cleanup(func() { serverHTTP.Close(); tunnel.Close() })
	return addr, tunnel, public, inner
}
func TestEncryptedRoute(t *testing.T) {
	const marker = "e0-secret-text-b71"
	cert := identity(t, true)
	certs := &certificates{host: domain}
	certs.site.Store(&cert)
	finish := make(chan struct{})
	addr, tunnel, public, inner := setup(t, certs, http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if r.Host != domain || r.Header.Get("Cookie") != marker || r.Header.Get("X-Forwarded-For") != "" {
			t.Error("请求内容或来源不符")
		}
		if r.URL.Path == "/api/changes" {
			w.Header().Set("Content-Type", "application/json")
			io.WriteString(w, "\n")
			w.(http.Flusher).Flush()
			select {
			case <-r.Context().Done():
				return
			case <-finish:
			}
			io.WriteString(w, "{\"changed\":[\"messages\"]}")
			return
		}
		types := map[string]string{"/": "text/html", "/p.js": "text/javascript", "/p.css": "text/css", "/api": "application/json"}
		w.Header().Set("Content-Type", types[r.URL.Path]+"; charset=utf-8")
		io.WriteString(w, strings.Repeat(marker, 200))
	}))
	roots := x509.NewCertPool()
	roots.AddCert(cert.Leaf)
	tx := &http.Transport{TLSClientConfig: &tls.Config{RootCAs: roots, ServerName: domain}, ForceAttemptHTTP2: true, DisableCompression: true,
		DialContext: func(ctx context.Context, network, _ string) (net.Conn, error) {
			return (&net.Dialer{}).DialContext(ctx, network, addr)
		}}
	t.Cleanup(tx.CloseIdleConnections)
	client := &http.Client{Transport: tx, Timeout: 8 * time.Second}
	fetch := func(path, encoding string, compressed bool) {
		t.Helper()
		req, _ := http.NewRequest("GET", "https://"+domain+path, nil)
		req.Header.Set("Cookie", marker)
		req.Header.Set("Accept-Encoding", encoding)
		req.Header.Set("X-Forwarded-For", "192.0.2.1")
		start := time.Now()
		res, err := client.Do(req)
		if err != nil {
			t.Fatal(err)
		}
		defer res.Body.Close()
		t.Logf("%s HTTP/%d 首字节 %s", path, res.ProtoMajor, time.Since(start))
		if res.StatusCode != 200 || res.ProtoMajor != 2 || (res.Header.Get("Content-Encoding") == "gzip") != compressed {
			t.Fatal(res.Status, res.Proto, res.Header)
		}
		var stream io.Reader = res.Body
		if compressed {
			gz, err := gzip.NewReader(stream)
			if err != nil {
				t.Fatal(err)
			}
			defer gz.Close()
			stream = gz
		}
		body, err := io.ReadAll(stream)
		if err != nil || string(body) != strings.Repeat(marker, 200) {
			t.Fatal("应答不正确", err)
		}
	}
	fetch("/", "br, gzip", false)
	fetch("/p.js", "br, gzip", true)
	fetch("/p.css", "gzip;q=1", true)
	fetch("/api", "gzip", true)
	fetch("/api", "gzip;q=0", false)
	req, _ := http.NewRequest("POST", "https://"+domain+"/api/changes", nil)
	req.Header.Set("Cookie", marker)
	req.Header.Set("Accept-Encoding", "gzip")
	resp, err := client.Do(req)
	if err != nil {
		t.Fatal(err)
	}
	reader, err := gzip.NewReader(resp.Body)
	if err != nil {
		t.Fatal(err)
	}
	one := make([]byte, 1)
	if _, err = io.ReadFull(reader, one); err != nil || string(one) != "\n" {
		t.Fatal("保活未实时抵达", err)
	}
	close(finish)
	tail, err := io.ReadAll(reader)
	reader.Close()
	resp.Body.Close()
	if err != nil || string(tail) != "{\"changed\":[\"messages\"]}" {
		t.Fatal("同一响应内没有完整补读", err)
	}
	public.check(t, marker)
	inner.check(t, marker)
	for _, host := range []string{"other.example.test", "127.0.0.1"} {
		link, err := tls.Dial("tcp", addr, &tls.Config{ServerName: host, RootCAs: roots})
		if err == nil {
			link.Close()
			t.Fatal("转发了其他域名")
		}
		if strings.Contains(err.Error(), "x509") {
			t.Fatal("不应向其他域名出示证书")
		}
	}
	attacker := tunnel.TLS.Clone()
	attacker.Certificates = []tls.Certificate{identity(t, false)}
	link, err := tls.Dial("tcp", addr, attacker)
	if err == nil {
		defer link.Close()
		link.SetDeadline(time.Now().Add(time.Second))
		if n, err := link.Read(make([]byte, 128)); n > 0 || err == nil {
			t.Fatal("未登记的连接收到了专线数据")
		}
	}
	tx.CloseIdleConnections()
	public.disconnect()
	time.Sleep(100 * time.Millisecond)
	fetch("/", "gzip", false)
}
func TestUpgradeOnce(t *testing.T) {
	relay, mac := identity(t, true), identity(t, false)
	cfg, err := wire.Secure(domain, relay, mac.Certificate[0], true)
	if err != nil {
		t.Fatal(err)
	}
	auth, err := wire.Secure(domain, mac, relay.Certificate[0], false)
	if err != nil {
		t.Fatal(err)
	}
	l := listener(t, "tcp4", "127.0.0.1:0")
	updates := make(chan string, 4)
	r := &wire.Relay{Host: domain, TLS: cfg, Version: "old", Upgrade: func(b []byte) error { updates <- string(b); return nil }}
	go r.Serve(l)
	tunnel := &wire.Tunnel{TLS: auth, Address: l.Addr().String(), Software: func(string) ([]byte, error) { return []byte("new"), nil }}
	tunnel.Start(t.Context())
	defer tunnel.Close()
	select {
	case v := <-updates:
		if v != "new" {
			t.Fatal(v)
		}
	case <-time.After(4 * time.Second):
		t.Fatal("未升级")
	}
	select {
	case <-updates:
		t.Fatal("重复升级")
	case <-time.After(150 * time.Millisecond):
	}
}
func TestLoginInput(t *testing.T) {
	for _, s := range []string{"root@192.0.2.4", "office", "phone-local"} {
		if !loginPattern.MatchString(s) {
			t.Fatal(s)
		}
	}
	for _, s := range []string{"root:123@server", "-oX", "a;touch x", "a@a@b", "os\n", "~/.ssh/id"} {
		if loginPattern.MatchString(s) {
			t.Fatal(s)
		}
	}
	for _, s := range []string{"-a.example.com", "x.example.test\n", "a.example.c/", "1.2.3.4", "x..test", "*.a.test"} {
		if wire.ValidHost(s) {
			t.Fatal(s)
		}
	}
}

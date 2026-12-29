// Mac 端只向外拨号。解密后只访问同一宿主创建的受限 Unix 套接字。
package main

import (
	"bufio"
	"bytes"
	"compress/gzip"
	"context"
	"crypto/tls"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"log"
	"net"
	"net/http"
	"net/http/httputil"
	"net/url"
	"os"
	"path/filepath"
	"strconv"
	"strings"
	"sync"
	"time"

	"golang.org/x/crypto/acme"
	"local.e0/relay/wire"
)

type progress struct {
	State   string   `json:"state"`
	Message string   `json:"message,omitempty"`
	Records []string `json:"records,omitempty"`
	Preview string   `json:"preview,omitempty"`
	Digest  string   `json:"digest,omitempty"`
}
type reporter struct {
	sync.Mutex
	out    io.Writer
	state  progress
	online bool
	last   []byte
}

func (r *reporter) set(p progress) { r.Lock(); defer r.Unlock(); r.state = p; r.emit() }
func (r *reporter) network(online bool, _ error) {
	r.Lock()
	defer r.Unlock()
	r.online = online
	r.emit()
}
func (r *reporter) emit() {
	p := r.state
	if !r.online && p.State == "ready" {
		p = progress{State: "connecting"}
	}
	if p.State == "" {
		return
	}
	b, _ := json.Marshal(p)
	if !bytes.Equal(r.last, b) {
		r.last = b
		r.out.Write(append(b, '\n'))
	}
}

type config struct {
	Host, IP string
	Peer     []byte
}

func acceptsGzip(s string) bool {
	for _, coding := range strings.Split(s, ",") {
		name, quality, ok := strings.Cut(strings.TrimSpace(coding), ";")
		if !strings.EqualFold(strings.TrimSpace(name), "gzip") {
			continue
		}
		if !ok {
			return true
		}
		value, err := strconv.ParseFloat(strings.TrimPrefix(strings.TrimSpace(quality), "q="), 64)
		return err == nil && value > 0
	}
	return false
}

// 长轮询只传空白保活与末尾一个 JSON 值。不能把整段正文等到结束再压缩。
type flushGzip struct{ *gzip.Writer }

func (g flushGzip) Write(p []byte) (int, error) {
	n, err := g.Writer.Write(p)
	if err == nil {
		err = g.Flush()
	}
	return n, err
}
func streamGzip(res *http.Response) {
	src := res.Body
	input, output := io.Pipe()
	res.Header.Set("Content-Encoding", "gzip")
	res.Header.Del("Content-Length")
	res.ContentLength = -1
	res.Body = input
	go func() {
		defer src.Close()
		writer := gzip.NewWriter(output)
		_, err := io.Copy(flushGzip{writer}, src)
		if final := writer.Close(); err == nil {
			err = final
		}
		output.CloseWithError(err)
	}()
}

func website(socket string, certs *certificates) *http.Server {
	target := &url.URL{Scheme: "http", Host: "localhost"}
	transport := &http.Transport{ResponseHeaderTimeout: 70 * time.Second, IdleConnTimeout: 45 * time.Second, DisableCompression: true,
		DialContext: func(ctx context.Context, _, _ string) (net.Conn, error) {
			return (&net.Dialer{}).DialContext(ctx, "unix", socket)
		}}
	proxy := &httputil.ReverseProxy{Transport: transport, Rewrite: func(req *httputil.ProxyRequest) {
		req.SetURL(target)
		req.Out.Host = certs.host
		req.Out.Header.Del("Forwarded")
	}, ModifyResponse: func(res *http.Response) error {
		mime, _, _ := strings.Cut(res.Header.Get("Content-Type"), ";")
		switch mime {
		case "text/css", "text/javascript", "application/json", "application/manifest+json":
		default:
			return nil
		}
		res.Header.Add("Vary", "Accept-Encoding")
		if !acceptsGzip(res.Request.Header.Get("Accept-Encoding")) {
			return nil
		}
		if res.Request.URL.Path == "/api/changes" && res.ContentLength < 0 {
			streamGzip(res)
			return nil
		}
		defer res.Body.Close()
		var compressed bytes.Buffer
		dst := gzip.NewWriter(&compressed)
		if _, err := io.Copy(dst, res.Body); err != nil {
			return err
		}
		if err := dst.Close(); err != nil {
			return err
		}
		res.Header.Set("Content-Encoding", "gzip")
		res.ContentLength = int64(compressed.Len())
		res.Header.Set("Content-Length", strconv.Itoa(compressed.Len()))
		res.Body = io.NopCloser(&compressed)
		return nil
	}}
	return &http.Server{TLSConfig: &tls.Config{MinVersion: tls.VersionTLS12, GetCertificate: certs.selectCert, NextProtos: []string{"h2", "http/1.1", acme.ALPNProto}},
		Handler: http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
			if r.Host != certs.host || r.Method == http.MethodConnect || r.URL.IsAbs() || r.Header.Get("Upgrade") != "" {
				http.NotFound(w, r)
				return
			}
			proxy.ServeHTTP(w, r)
		}), ReadHeaderTimeout: 10 * time.Second, ReadTimeout: 60 * time.Second, IdleTimeout: 90 * time.Second, MaxHeaderBytes: 32 << 10,
		ErrorLog: log.New(io.Discard, "", 0)}
}

func run(ctx context.Context, socket, host, login string, confirm <-chan string, report *reporter) error {
	if !wire.ValidHost(host) {
		return errors.New("请填入独立子域名")
	}
	me, err := wire.Identity(".", host, false)
	if err != nil {
		return err
	}
	var cfg config
	if login != "" {
		cfg, err = install(ctx, host, login, me.Certificate[0], confirm, report)
		if err != nil {
			return err
		}
		b, err := json.Marshal(cfg)
		if err != nil {
			return err
		}
		if err = wire.Save("relay.json", b, 0600); err != nil {
			return err
		}
	} else {
		b, err := os.ReadFile("relay.json")
		if err != nil {
			return err
		}
		if err = json.Unmarshal(b, &cfg); err != nil {
			return err
		}
		if cfg.Host != host || net.ParseIP(cfg.IP) == nil {
			return errors.New("当前子域名与中转登记不符")
		}
	}
	secure, err := wire.Secure(host, me, cfg.Peer, false)
	if err != nil {
		return err
	}
	dir, err := os.Executable()
	if err != nil {
		return err
	}
	t := &wire.Tunnel{TLS: secure, Address: net.JoinHostPort(cfg.IP, "443"), Status: report.network, Software: func(arch string) ([]byte, error) {
		return os.ReadFile(filepath.Join(filepath.Dir(dir), "relay-linux-"+arch))
	}}
	report.set(progress{State: "installed"})
	report.set(progress{State: "connecting"})
	t.Start(ctx)
	defer t.Close()
	certs := &certificates{host: host}
	httpd := website(socket, certs)
	defer httpd.Close()
	failures := make(chan error, 2)
	go func() { failures <- httpd.ServeTLS(t, "", "") }()
	go func() { failures <- certs.renew(ctx, cfg.IP, report) }()
	select {
	case <-ctx.Done():
		return nil
	case err := <-failures:
		return err
	}
}

func main() {
	if len(os.Args) != 4 {
		os.Exit(2)
	}
	ctx, cancel := context.WithCancel(context.Background())
	defer cancel()
	input := make(chan string, 1)
	go func() {
		s := bufio.NewScanner(os.Stdin)
		for s.Scan() {
			input <- s.Text()
		}
		cancel()
	}()
	report := &reporter{out: os.Stdout}
	if err := run(ctx, os.Args[1], os.Args[2], os.Args[3], input, report); err != nil && ctx.Err() == nil {
		report.set(progress{State: "error", Message: fmt.Sprint(err)})
		os.Exit(1)
	}
}

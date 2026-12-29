package main

import (
	"bytes"
	"context"
	"crypto/ecdsa"
	"crypto/tls"
	"encoding/base64"
	"encoding/json"
	"encoding/pem"
	"fmt"
	"net"
	"net/http"
	"net/http/httptest"
	"os"
	"strings"
	"sync/atomic"
	"testing"
	"time"

	"github.com/miekg/dns"
	"golang.org/x/crypto/acme"
	"local.e0/relay/wire"
)

func TestDNSandACME(t *testing.T) {
	t.Chdir(t.TempDir())
	ctx, cancel := context.WithTimeout(t.Context(), 12*time.Second)
	defer cancel()
	site := identity(t, true)
	certs := &certificates{host: domain}
	addr, _, _, _ := setup(t, certs, http.NotFoundHandler())
	key, err := wire.Key("account.key")
	if err != nil {
		t.Fatal(err)
	}

	// 本机 DNS 和签发机构。先让中转以自己的账号下单，再用 Mac 账号走完整域名验证。
	var approved, checked atomic.Bool
	var url string
	var accountID string
	var record string
	const ip = "192.0.2.1"
	conn, err := net.ListenPacket("udp4", "127.0.0.1:0")
	if err != nil {
		t.Fatal(err)
	}
	dnsServer := dns.Server{PacketConn: conn, Handler: dns.HandlerFunc(func(w dns.ResponseWriter, r *dns.Msg) {
		q := r.Question[0]
		resp := new(dns.Msg).SetReply(r)
		if q.Name != domain+"." {
			t.Error(q.Name)
		}
		if q.Qtype == dns.TypeA {
			resp.Answer = []dns.RR{&dns.A{Hdr: dns.RR_Header{Name: q.Name, Rrtype: dns.TypeA, Class: 1}, A: net.ParseIP(ip).To4()}}
		}
		if q.Qtype == dns.TypeCAA && approved.Load() {
			resp.Answer = []dns.RR{&dns.CAA{Hdr: dns.RR_Header{Name: q.Name, Rrtype: dns.TypeCAA, Class: 1}, Tag: "issue", Value: record}}
		}
		w.WriteMsg(resp)
	})}
	go dnsServer.ActivateAndServe()
	defer dnsServer.Shutdown()

	acmeServer := httptest.NewUnstartedServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		w.Header().Set("Replay-Nonce", "TESTNONCE")
		w.Header().Set("Location", url+"/order")
		write := func(text string) { fmt.Fprint(w, strings.ReplaceAll(text, "$url", url)) }
		switch r.URL.Path {
		case "/directory":
			write(`{"newAccount":"$url/register","newNonce":"$url/nonce","newOrder":"$url/orders"}`)
		case "/nonce":
			w.WriteHeader(200)
		case "/orders":
			var req struct{ Protected string }
			var header struct{ Kid string }
			json.NewDecoder(r.Body).Decode(&req)
			b, _ := base64.RawURLEncoding.DecodeString(req.Protected)
			json.Unmarshal(b, &header)
			if record != "letsencrypt.org; accounturi="+header.Kid+"; validationmethods=tls-alpn-01" {
				w.WriteHeader(http.StatusForbidden)
				write(`{"type":"urn:ietf:params:acme:error:caa","detail":"CAA 拒绝"}`)
				return
			}
			w.WriteHeader(http.StatusCreated)
			write(`{"status":"pending","authorizations":["$url/auth"],"finalize":"$url/finalize"}`)
		case "/auth":
			status := "pending"
			if checked.Load() {
				status = "valid"
			}
			write(`{"identifier":{"type":"dns","value":"` + domain + `"},"status":"` + status + `","challenges":[{"type":"tls-alpn-01","url":"$url/accept","token":"abcde","status":"pending"}]}`)
		case "/accept":
			// 挑战证书由 Mac 临时自签，只核对本次挑战专属的内容。
			d := &tls.Dialer{Config: &tls.Config{ServerName: domain, NextProtos: []string{acme.ALPNProto}, InsecureSkipVerify: true, VerifyConnection: func(s tls.ConnectionState) error {
				proof := certs.proof.Load()
				if s.NegotiatedProtocol != acme.ALPNProto || proof == nil || !bytes.Equal(s.PeerCertificates[0].Raw, proof.Certificate[0]) {
					return fmt.Errorf("未收到本轮域名验证")
				}
				return nil
			}}}
			c, err := d.DialContext(ctx, "tcp", addr)
			if err != nil {
				t.Error(err)
				w.WriteHeader(400)
				return
			}
			c.Close()
			checked.Store(true)
			write(`{"type":"tls-alpn-01","url":"$url/accept","status":"valid"}`)
		case "/order":
			write(`{"status":"ready","finalize":"$url/finalize"}`)
		case "/finalize":
			write(`{"status":"valid","certificate":"$url/chain"}`)
		case "/chain":
			pem.Encode(w, &pem.Block{Type: "CERTIFICATE", Bytes: site.Certificate[0]})
		default:
			t.Error(r.URL.Path)
			w.WriteHeader(404)
		}
	}))
	defer acmeServer.Close()
	url = "http://" + acmeServer.Listener.Addr().String()
	accountID = url + "/acct/mac"
	record = caa(accountID)
	acmeServer.Start()
	server := conn.LocalAddr().String()
	todo, err := missing(ctx, server, domain, ip, accountID)
	if err != nil || len(todo) != 1 || !strings.Contains(todo[0], accountID) {
		t.Fatal(todo, err)
	}
	approved.Store(true)
	if todo, err = missing(ctx, server, domain, ip, accountID); err != nil || len(todo) != 0 {
		t.Fatal(todo, err)
	}
	other := url + "/acct/relay"
	if _, err = missing(ctx, server, domain, ip, other); err == nil {
		t.Fatal("其他账号被接受")
	}
	intruder, err := wire.Key("other.key")
	if err != nil {
		t.Fatal(err)
	}
	ca := &acme.Client{Key: intruder, DirectoryURL: url + "/directory", KID: acme.KeyID(other), HTTPClient: acmeServer.Client()}
	if _, err = ca.AuthorizeOrder(ctx, acme.DomainIDs(domain)); err == nil || !strings.Contains(err.Error(), "CAA") {
		t.Fatal("模拟签发方未按 CAA 拒绝", err)
	}
	ca = &acme.Client{Key: key, DirectoryURL: url + "/directory", KID: acme.KeyID(accountID), HTTPClient: acmeServer.Client()}
	if err = certs.issue(ctx, ca, site.PrivateKey.(*ecdsa.PrivateKey)); err != nil {
		t.Fatal(err)
	}
	if !checked.Load() || certs.site.Load() == nil || certs.proof.Load() != nil {
		t.Fatal("证书签发状态不正确")
	}
	for _, p := range []string{"site.chain", "account.key"} {
		if info, err := os.Stat(p); err != nil || info.Mode().Perm() != 0600 {
			t.Fatal("证书存储权限错误")
		}
	}
}

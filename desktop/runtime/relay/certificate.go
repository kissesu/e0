package main

import (
	"context"
	"crypto/ecdsa"
	"crypto/rand"
	"crypto/tls"
	"crypto/x509"
	"encoding/json"
	"errors"
	"fmt"
	"net"
	"os"
	"strings"
	"sync/atomic"
	"time"

	"github.com/miekg/dns"
	"golang.org/x/crypto/acme"
	"local.e0/relay/wire"
)

type certificates struct {
	host  string
	site  atomic.Pointer[tls.Certificate]
	proof atomic.Pointer[tls.Certificate]
}

func (c *certificates) selectCert(hello *tls.ClientHelloInfo) (*tls.Certificate, error) {
	if hello.ServerName != c.host {
		return nil, errors.New("域名不符")
	}
	if len(hello.SupportedProtos) == 1 && hello.SupportedProtos[0] == acme.ALPNProto {
		if cert := c.proof.Load(); cert != nil {
			return cert, nil
		}
		return nil, errors.New("没有待验证的证书")
	}
	cert := c.site.Load()
	if cert == nil || !time.Now().Before(cert.Leaf.NotAfter) {
		return nil, errors.New("证书尚未就绪")
	}
	return cert, nil
}

func account(ctx context.Context) (*acme.Client, error) {
	k, err := wire.Key("account.key")
	if err != nil {
		return nil, err
	}
	client := &acme.Client{Key: k, DirectoryURL: acme.LetsEncryptURL}
	b, err := os.ReadFile("account.uri")
	if err == nil {
		client.KID = acme.KeyID(b)
		return client, nil
	}
	if !os.IsNotExist(err) {
		return nil, err
	}
	acc, err := client.Register(ctx, &acme.Account{}, acme.AcceptTOS)
	if errors.Is(err, acme.ErrAccountAlreadyExists) {
		acc, err = client.GetReg(ctx, "")
	}
	if err != nil {
		return nil, err
	}
	if err = wire.Save("account.uri", []byte(acc.URI), 0600); err != nil {
		return nil, err
	}
	client.KID = acme.KeyID(acc.URI)
	return client, nil
}

func caa(uri string) string {
	return "letsencrypt.org; accounturi=" + uri + "; validationmethods=tls-alpn-01"
}
func records(host, ip, uri string) []string {
	return []string{host + " A " + ip, fmt.Sprintf("%s CAA 0 issue %q", host, caa(uri))}
}

// 只接受指定子域本身的记录，不把继承的宽泛许可或另一个签发账号当成已配置。
func missing(ctx context.Context, server, host, ip, uri string) ([]string, error) {
	client := dns.Client{Timeout: 4 * time.Second}
	var result []string
	names := records(host, ip, uri)
	for i, typ := range []uint16{dns.TypeA, dns.TypeCAA, dns.TypeAAAA} {
		q := new(dns.Msg).SetQuestion(dns.Fqdn(host), typ)
		msg, _, err := client.ExchangeContext(ctx, q, server)
		if err != nil {
			return nil, err
		}
		if msg.Truncated {
			tcp := dns.Client{Net: "tcp", Timeout: 4 * time.Second}
			msg, _, err = tcp.ExchangeContext(ctx, q, server)
			if err != nil || msg.Truncated {
				return nil, errors.New("DNS 记录不完整，请稍后重试")
			}
		}
		if msg.Rcode != dns.RcodeSuccess && msg.Rcode != dns.RcodeNameError {
			return nil, errors.New("无法核对 DNS 记录")
		}
		found := false
		for _, r := range msg.Answer {
			if !strings.EqualFold(r.Header().Name, q.Question[0].Name) {
				continue
			}
			switch row := r.(type) {
			case *dns.AAAA:
				return nil, errors.New("子域名已有 IPv6 地址，中转目前使用 IPv4，请使用独立子域名")
			case *dns.A:
				if typ != dns.TypeA || row.A.String() != ip {
					return nil, errors.New("存在指向其他地址的 A 记录，请为 e0 使用独立子域名")
				}
				found = true
			case *dns.CAA:
				if strings.EqualFold(row.Tag, "iodef") {
					continue
				}
				if typ != dns.TypeCAA || !strings.EqualFold(row.Tag, "issue") || strings.ReplaceAll(row.Value, " ", "") != strings.ReplaceAll(caa(uri), " ", "") {
					return nil, errors.New("存在其他签发许可，请只保留列出的 CAA 签发记录")
				}
				found = true
			case *dns.CNAME:
				return nil, errors.New("该子域名已有别名记录，请使用独立子域名")
			}
		}
		if !found && typ != dns.TypeAAAA {
			result = append(result, names[i])
		}
	}
	return result, nil
}

func (c *certificates) load(chain [][]byte, key *ecdsa.PrivateKey) error {
	if len(chain) == 0 {
		return errors.New("证书链为空")
	}
	leaf, err := x509.ParseCertificate(chain[0])
	if err != nil {
		return err
	}
	if !key.PublicKey.Equal(leaf.PublicKey) || leaf.VerifyHostname(c.host) != nil {
		return errors.New("证书与本机密钥或域名不符")
	}
	c.site.Store(&tls.Certificate{Certificate: chain, PrivateKey: key, Leaf: leaf})
	return nil
}

func (c *certificates) issue(ctx context.Context, client *acme.Client, key *ecdsa.PrivateKey) error {
	order, err := client.AuthorizeOrder(ctx, acme.DomainIDs(c.host))
	if err != nil {
		return err
	}
	for _, url := range order.AuthzURLs {
		a, err := client.GetAuthorization(ctx, url)
		if err != nil {
			return err
		}
		if a.Identifier.Value != c.host || a.Identifier.Type != "dns" || a.Wildcard {
			return errors.New("证书授权域名不符")
		}
		if a.Status == acme.StatusValid {
			continue
		}
		var ch *acme.Challenge
		for _, candidate := range a.Challenges {
			if candidate.Type == "tls-alpn-01" {
				ch = candidate
				break
			}
		}
		if ch == nil {
			return errors.New("缺少 HTTPS 域名验证")
		}
		proof, err := client.TLSALPN01ChallengeCert(ch.Token, c.host)
		if err != nil {
			return err
		}
		c.proof.Store(&proof)
		defer c.proof.Store(nil)
		if _, err = client.Accept(ctx, ch); err != nil {
			return err
		}
		if _, err = client.WaitAuthorization(ctx, url); err != nil {
			return err
		}
	}
	ready, err := client.WaitOrder(ctx, order.URI)
	if err != nil {
		return err
	}
	csr, err := x509.CreateCertificateRequest(rand.Reader, &x509.CertificateRequest{DNSNames: []string{c.host}}, key)
	if err != nil {
		return err
	}
	chain, _, err := client.CreateOrderCert(ctx, ready.FinalizeURL, csr, true)
	if err != nil {
		return err
	}
	if err = c.load(chain, key); err != nil {
		return err
	}
	data, err := json.Marshal(chain)
	if err != nil {
		return err
	}
	return wire.Save("site.chain", data, 0600)
}

func (c *certificates) renew(ctx context.Context, ip string, r *reporter) error {
	key, err := wire.Key("site.key")
	if err != nil {
		return err
	}
	if data, err := os.ReadFile("site.chain"); err == nil {
		var chain [][]byte
		if err = json.Unmarshal(data, &chain); err != nil {
			return err
		}
		if err = c.load(chain, key); err != nil {
			return err
		}
	} else if !os.IsNotExist(err) {
		return err
	}
	for ctx.Err() == nil {
		if cert := c.site.Load(); cert != nil && time.Now().Before(cert.Leaf.NotAfter) {
			r.set(progress{State: "ready"})
			until := time.Until(cert.Leaf.NotAfter.Add(-cert.Leaf.NotAfter.Sub(cert.Leaf.NotBefore) / 3))
			if until > 0 {
				select {
				case <-ctx.Done():
					return ctx.Err()
				case <-time.After(until):
				}
			}
		}
		cert := c.site.Load()
		renewal := cert != nil && time.Now().Before(cert.Leaf.NotAfter)
		if err := c.obtain(ctx, ip, key, r, renewal); err != nil {
			if !renewal || !time.Now().Before(cert.Leaf.NotAfter) {
				return err
			}
			// 原证书仍有效时，续签故障不应断开已登记的手机。
			r.set(progress{State: "ready", Message: "证书续签未完成，稍后自动重试。" + err.Error()})
			select {
			case <-ctx.Done():
				return ctx.Err()
			case <-time.After(min(time.Hour, time.Until(cert.Leaf.NotAfter))):
			}
		}
	}
	return ctx.Err()
}

func (c *certificates) obtain(ctx context.Context, ip string, key *ecdsa.PrivateKey, r *reporter, renewal bool) error {
	timed, cancel := context.WithTimeout(ctx, time.Minute)
	client, err := account(timed)
	cancel()
	if err != nil {
		return fmt.Errorf("无法登记证书账号：%w", err)
	}
	cfg, err := dns.ClientConfigFromFile("/etc/resolv.conf")
	if err != nil || len(cfg.Servers) == 0 {
		return errors.New("未找到系统 DNS 服务器")
	}
	server := net.JoinHostPort(cfg.Servers[0], cfg.Port)
	for {
		todo, err := missing(ctx, server, c.host, ip, string(client.KID))
		if err == nil && len(todo) == 0 {
			break
		}
		if err != nil {
			todo = records(c.host, ip, string(client.KID))
		}
		p := progress{State: "dns", Records: todo}
		if err != nil {
			p.Message = err.Error()
		}
		if renewal {
			if err != nil {
				return err
			}
			return fmt.Errorf("请核对 DNS 记录：%s", strings.Join(todo, "，"))
		}
		r.set(p)
		select {
		case <-ctx.Done():
			return ctx.Err()
		case <-time.After(8 * time.Second):
		}
	}
	// 未连接时不要反复向签发方提交无法验证的订单。
	for {
		r.Lock()
		online := r.online
		r.Unlock()
		if online {
			break
		}
		r.set(progress{State: "connecting"})
		select {
		case <-ctx.Done():
			return ctx.Err()
		case <-time.After(time.Second):
		}
	}
	if !renewal {
		r.set(progress{State: "certificate"})
	}
	timed, cancel = context.WithTimeout(ctx, 4*time.Minute)
	err = c.issue(timed, client, key)
	cancel()
	if err != nil {
		return fmt.Errorf("申请证书失败：%w", err)
	}
	return nil
}

// Package wire 只负责中转专线。公网证书和签发账号不参与这层握手。
package wire

import (
	"crypto/ecdsa"
	"crypto/elliptic"
	"crypto/rand"
	"crypto/sha256"
	"crypto/tls"
	"crypto/x509"
	"crypto/x509/pkix"
	"encoding/hex"
	"errors"
	"math/big"
	"os"
	"path/filepath"
	"strings"
	"time"
)

const Protocol = "e0-relay/1"
const (
	Ping   byte = 0
	Stream byte = 1
	Update byte = 2
)

func ValidHost(host string) bool {
	if len(host) > 253 || strings.Count(host, ".") < 2 || host != strings.ToLower(host) {
		return false
	}
	for _, s := range strings.Split(host, ".") {
		if len(s) == 0 || len(s) > 63 || s[0] == '-' || s[len(s)-1] == '-' {
			return false
		}
		for _, c := range s {
			if !(c >= 'a' && c <= 'z' || c >= '0' && c <= '9' || c == '-') {
				return false
			}
		}
	}
	top := host[strings.LastIndexByte(host, '.')+1:]
	return strings.ContainsAny(top, "abcdefghijklmnopqrstuvwxyz")
}

func Digest(b []byte) string { v := sha256.Sum256(b); return hex.EncodeToString(v[:]) }

// 同目录原子替换，不留半个私钥或未写完的可执行文件。
func Save(path string, data []byte, mode os.FileMode) error {
	f, err := os.CreateTemp(filepath.Dir(path), ".e0-*")
	if err != nil {
		return err
	}
	defer os.Remove(f.Name())
	if _, err = f.Write(data); err == nil {
		err = f.Chmod(mode)
	}
	if err == nil {
		err = f.Sync()
	}
	closeErr := f.Close()
	if err != nil {
		return err
	}
	if closeErr != nil {
		return closeErr
	}
	return os.Rename(f.Name(), path)
}

func Key(path string) (*ecdsa.PrivateKey, error) {
	b, err := os.ReadFile(path)
	if err == nil {
		return x509.ParseECPrivateKey(b)
	}
	if !os.IsNotExist(err) {
		return nil, err
	}
	k, err := ecdsa.GenerateKey(elliptic.P256(), rand.Reader)
	if err != nil {
		return nil, err
	}
	b, err = x509.MarshalECPrivateKey(k)
	if err != nil {
		return nil, err
	}
	return k, Save(path, b, 0600)
}

func Identity(dir, host string, server bool) (tls.Certificate, error) {
	file := filepath.Join(dir, "identity")
	k, err := Key(file + ".key")
	if err != nil {
		return tls.Certificate{}, err
	}
	der, err := os.ReadFile(file + ".crt")
	if os.IsNotExist(err) {
		purpose := x509.ExtKeyUsageClientAuth
		if server {
			purpose = x509.ExtKeyUsageServerAuth
		}
		serial, err := rand.Int(rand.Reader, new(big.Int).Lsh(big.NewInt(1), 128))
		if err != nil {
			return tls.Certificate{}, err
		}
		template := &x509.Certificate{SerialNumber: serial, Subject: pkix.Name{CommonName: "e0 relay"},
			NotBefore: time.Now().Add(-time.Hour), NotAfter: time.Now().AddDate(20, 0, 0), DNSNames: []string{host},
			KeyUsage: x509.KeyUsageDigitalSignature, ExtKeyUsage: []x509.ExtKeyUsage{purpose}}
		der, err = x509.CreateCertificate(rand.Reader, template, template, &k.PublicKey, k)
		if err != nil {
			return tls.Certificate{}, err
		}
		if err = Save(file+".crt", der, 0600); err != nil {
			return tls.Certificate{}, err
		}
	} else if err != nil {
		return tls.Certificate{}, err
	}
	cert, err := x509.ParseCertificate(der)
	if err != nil {
		return tls.Certificate{}, err
	}
	if !k.PublicKey.Equal(cert.PublicKey) || cert.VerifyHostname(host) != nil {
		return tls.Certificate{}, errors.New("中转身份与当前域名不匹配")
	}
	return tls.Certificate{Certificate: [][]byte{der}, PrivateKey: k, Leaf: cert}, nil
}

func Secure(host string, own tls.Certificate, other []byte, server bool) (*tls.Config, error) {
	peer, err := x509.ParseCertificate(other)
	if err != nil {
		return nil, err
	}
	roots := x509.NewCertPool()
	roots.AddCert(peer)
	cfg := &tls.Config{MinVersion: tls.VersionTLS13, Certificates: []tls.Certificate{own}, NextProtos: []string{Protocol},
		VerifyConnection: func(s tls.ConnectionState) error {
			if s.NegotiatedProtocol != Protocol || len(s.PeerCertificates) == 0 || !s.PeerCertificates[0].Equal(peer) {
				return errors.New("中转身份核对失败")
			}
			return nil
		}}
	if server {
		cfg.ClientAuth = tls.RequireAndVerifyClientCert
		cfg.ClientCAs = roots
	} else {
		cfg.RootCAs = roots
		cfg.ServerName = host
	}
	return cfg, nil
}

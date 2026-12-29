package wire

import (
	"bufio"
	"bytes"
	"crypto/tls"
	"encoding/binary"
	"errors"
	"io"
	"net"
	"runtime"
	"sync"
	"time"
)

const MaxBinary = 32 << 20

// 用标准库读取 ClientHello，不发送响应、不向来访手机出示中转身份。
// 读过的 TLS 记录原封不动交给 Mac，含分段到达的记录。
type readerConn struct {
	net.Conn
	r io.Reader
}

func (c readerConn) Read(b []byte) (int, error) { return c.r.Read(b) }

type inspectConn struct{ readerConn }

func (c inspectConn) Write(b []byte) (int, error) { return len(b), nil }
func hello(c net.Conn, host string) (net.Conn, bool) {
	var raw bytes.Buffer
	var match, back bool
	probe := inspectConn{readerConn{c, io.TeeReader(io.LimitReader(c, 128<<10), &raw)}}
	server := tls.Server(probe, &tls.Config{GetConfigForClient: func(info *tls.ClientHelloInfo) (*tls.Config, error) {
		match = info.ServerName == host
		back = len(info.SupportedProtos) == 1 && info.SupportedProtos[0] == Protocol
		return nil, errors.New("仅检查域名")
	}})
	_ = server.Handshake()
	if !match {
		return nil, false
	}
	return readerConn{c, io.MultiReader(&raw, c)}, back
}

type Relay struct {
	Proxied bool
	Host    string
	TLS     *tls.Config
	Version string
	Upgrade func([]byte) error
	mu      sync.Mutex
	waiting chan net.Conn
}

func (r *Relay) Serve(l net.Listener) error {
	r.waiting = make(chan net.Conn)
	slots := make(chan struct{}, 256)
	for {
		c, err := l.Accept()
		if err != nil {
			return err
		}
		select {
		case slots <- struct{}{}:
			go func() { defer func() { <-slots }(); r.connect(c) }()
		default:
			c.Close()
		}
	}
}
func (r *Relay) connect(raw net.Conn) {
	raw.SetDeadline(time.Now().Add(10 * time.Second))
	var in net.Conn = raw
	if r.Proxied {
		br := bufio.NewReaderSize(raw, 256)
		h, err := br.ReadSlice('\n')
		if err != nil || !bytes.HasPrefix(h, []byte("PROXY ")) {
			raw.Close()
			return
		}
		in = readerConn{raw, br}
	}
	conn, back := hello(in, r.Host)
	if conn == nil {
		raw.Close()
		return
	}
	if !back {
		select {
		case r.waiting <- conn:
		case <-time.After(2 * time.Second):
			raw.Close()
		}
		return
	}
	defer raw.Close()
	link := tls.Server(conn, r.TLS)
	if link.Handshake() != nil {
		return
	}
	// 只在双向身份核对完成后报告中转版本，更新包由 Mac 选择。
	if _, err := io.WriteString(link, runtime.GOARCH+" "+r.Version+"\n"); err != nil {
		return
	}
	var cmd [1]byte
	if _, err := io.ReadFull(link, cmd[:]); err != nil {
		return
	}
	if cmd[0] == Update {
		link.SetDeadline(time.Now().Add(2 * time.Minute))
		var n uint32
		if binary.Read(link, binary.BigEndian, &n) != nil || n == 0 || n > MaxBinary || r.Upgrade == nil {
			return
		}
		data := make([]byte, n)
		if _, err := io.ReadFull(link, data); err != nil {
			return
		}
		r.mu.Lock()
		defer r.mu.Unlock()
		if r.Upgrade(data) == nil {
			link.Write([]byte{Update})
		}
		return
	}
	if cmd[0] != Stream {
		return
	}
	// 空闲时也监听 Mac 关机或重连，避免把新请求交给已经断开的通道。
	link.SetReadDeadline(time.Time{})
	closed := make(chan error, 1)
	go func() { _, err := link.Read(cmd[:]); closed <- err }()
	tick := time.NewTicker(12 * time.Second)
	defer tick.Stop()
	for {
		link.SetWriteDeadline(time.Now().Add(25 * time.Second))
		select {
		case <-closed:
			return
		case <-tick.C:
			if _, err := link.Write([]byte{Ping}); err != nil {
				return
			}
		case public := <-r.waiting:
			defer public.Close()
			link.SetReadDeadline(time.Now())
			if err, ok := (<-closed).(net.Error); !ok || !err.Timeout() {
				return
			}
			if _, err := link.Write([]byte{Stream}); err != nil {
				return
			}
			link.SetDeadline(time.Time{})
			public.SetDeadline(time.Time{})
			go func() { io.Copy(link, public); link.Close() }()
			io.Copy(public, link)
			return
		}
	}
}

package wire

import (
	"bufio"
	"context"
	"crypto/tls"
	"encoding/binary"
	"errors"
	"net"
	"strings"
	"sync"
	"time"
)

// 预先建立空闲通道。每条 HTTPS 连接独占一条，掉线后在 Mac 端重拨。
// 通道在交给 HTTP 服务前只收控制字节，公网内容不参与版本判断。
type Tunnel struct {
	Address      string
	TLS          *tls.Config
	Software     func(arch string) ([]byte, error)
	Status       func(online bool, err error)
	incoming     chan net.Conn
	ctx          context.Context
	cancel       context.CancelFunc
	upgrade      sync.Mutex
	arch, digest string
	restarting   time.Time
	mu           sync.Mutex
	ready        int
}

func (t *Tunnel) Start(ctx context.Context) {
	t.ctx, t.cancel = context.WithCancel(ctx)
	t.incoming = make(chan net.Conn)
	for range 4 {
		go t.worker()
	}
}
func (t *Tunnel) Accept() (net.Conn, error) {
	select {
	case c := <-t.incoming:
		return c, nil
	case <-t.ctx.Done():
		return nil, net.ErrClosed
	}
}
func (t *Tunnel) Close() error   { t.cancel(); return nil }
func (t *Tunnel) Addr() net.Addr { return &net.UnixAddr{Name: "e0", Net: "unix"} }

func (t *Tunnel) worker() {
	delay := 250 * time.Millisecond
	for t.ctx.Err() == nil {
		start := time.Now()
		err := t.dial()
		if err == nil || time.Since(start) > 30*time.Second {
			delay = 250 * time.Millisecond
		}
		if err != nil {
			t.mu.Lock()
			if t.ready == 0 && t.Status != nil {
				t.Status(false, err)
			}
			t.mu.Unlock()
			select {
			case <-time.After(delay):
				delay = min(2*delay, 15*time.Second)
			case <-t.ctx.Done():
				return
			}
		}
	}
}
func (t *Tunnel) dial() error {
	d := tls.Dialer{Config: t.TLS, NetDialer: &net.Dialer{Timeout: 10 * time.Second}}
	c, err := d.DialContext(t.ctx, "tcp", t.Address)
	if err != nil {
		return err
	}
	closeLink := context.AfterFunc(t.ctx, func() { c.Close() })
	handedOff := false
	defer func() {
		if !handedOff {
			closeLink()
			c.Close()
		}
	}()
	c.SetDeadline(time.Now().Add(15 * time.Second))
	input := bufio.NewReaderSize(c, 128)
	line, err := input.ReadSlice('\n')
	if err != nil {
		return err
	}
	arch, version, ok := strings.Cut(strings.TrimSpace(string(line)), " ")
	if !ok || arch != "amd64" && arch != "arm64" {
		return errors.New("中转系统类型无效")
	}
	if t.Software != nil {
		if err := t.checkRelease(c, input, arch, version); err != nil {
			return err
		}
	}
	if _, err = c.Write([]byte{Stream}); err != nil {
		return err
	}
	t.mu.Lock()
	t.ready++
	if t.ready == 1 && t.Status != nil {
		t.Status(true, nil)
	}
	t.mu.Unlock()
	defer func() { t.mu.Lock(); t.ready--; t.mu.Unlock() }()
	for {
		c.SetReadDeadline(time.Now().Add(32 * time.Second))
		flag, err := input.ReadByte()
		if err != nil {
			return err
		}
		if flag == Ping {
			continue
		}
		if flag != Stream {
			return errors.New("中转消息无效")
		}
		c.SetDeadline(time.Time{})
		select {
		case t.incoming <- readerConn{c, input}:
			handedOff = true
			closeLink()
			return nil
		case <-t.ctx.Done():
			return t.ctx.Err()
		}
	}
}

// 每个版本只核对一次随包二进制。服务重启时，不让其余空闲通道重复上传。
func (t *Tunnel) checkRelease(c net.Conn, input *bufio.Reader, arch, version string) error {
	t.upgrade.Lock()
	defer t.upgrade.Unlock()
	if arch == t.arch && version == t.digest {
		return nil
	}
	if time.Now().Before(t.restarting) {
		return errors.New("中转程序正在重启")
	}
	data, err := t.Software(arch)
	if err != nil {
		return err
	}
	t.arch, t.digest = arch, Digest(data)
	if t.digest == version {
		return nil
	}
	c.SetDeadline(time.Now().Add(2 * time.Minute))
	if _, err = c.Write([]byte{Update}); err != nil {
		return err
	}
	if err = binary.Write(c, binary.BigEndian, uint32(len(data))); err != nil {
		return err
	}
	if _, err = c.Write(data); err != nil {
		return err
	}
	reply, err := input.ReadByte()
	if err != nil || reply != Update {
		return errors.New("中转更新未完成")
	}
	t.restarting = time.Now().Add(5 * time.Second)
	return errors.New("中转程序正在重启")
}

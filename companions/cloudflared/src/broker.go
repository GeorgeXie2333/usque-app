// The companion owns no network handles. Each stream or datagram socket is
// an opaque, process-local ID. The Engine may reject any OPEN independently.
package main

import (
	"context"
	"encoding/binary"
	"encoding/json"
	"errors"
	"io"
	"net"
	"net/netip"
	"os"
	"sync"
	"time"
)

const (
	initFrame byte = 1 + iota
	stopFrame
	eventFrame
	openFrame
	openedFrame
	rejectFrame
	dataFrame
	closeFrame
	finFrame
	maxPayload   = 65536
	maxFlows     = 128
	maxFlowBytes = 512 << 10
)

var (
	errProtocol = errors.New("invalid broker frame")
	errDenied   = errors.New("broker denied flow")
)

type frame struct {
	kind byte
	id   uint32
	data []byte
}

func readFrame(r io.Reader) (frame, error) {
	var h [9]byte
	if _, err := io.ReadFull(r, h[:4]); err != nil {
		return frame{}, err
	}
	n := binary.BigEndian.Uint32(h[:4])
	if n < 5 || n > maxPayload+5 {
		return frame{}, errProtocol
	}
	if _, err := io.ReadFull(r, h[4:]); err != nil {
		return frame{}, err
	}
	f := frame{h[4], binary.BigEndian.Uint32(h[5:]), make([]byte, n-5)}
	_, err := io.ReadFull(r, f.data)
	return f, err
}

func (f frame) write(w io.Writer) error {
	if len(f.data) > maxPayload {
		return errProtocol
	}
	p := make([]byte, 9+len(f.data))
	binary.BigEndian.PutUint32(p[:4], uint32(len(f.data)+5))
	p[4] = f.kind
	binary.BigEndian.PutUint32(p[5:9], f.id)
	copy(p[9:], f.data)
	n, err := w.Write(p)
	if err == nil && n != len(p) {
		return io.ErrShortWrite
	}
	return err
}

type request struct {
	Kind   string `json:"kind"`
	Target string `json:"target"`
	JWT    string `json:"jwt,omitempty"`
}

type status struct {
	State    string `json:"state"`
	Protocol string `json:"protocol,omitempty"`
	Code     string `json:"code,omitempty"`
}

type broker struct {
	ctx    context.Context
	cancel context.CancelFunc
	out    chan frame
	mu     sync.Mutex
	next   uint32
	flows  map[uint32]*flow
}

func newBroker(parent context.Context) *broker {
	ctx, cancel := context.WithCancel(parent)
	return &broker{ctx: ctx, cancel: cancel, out: make(chan frame, 128), flows: make(map[uint32]*flow)}
}

// There is only one reader and writer. A stalled origin cannot block the
// multiplexer's reader while an unrelated QUIC session waits for a packet.
func (b *broker) serve(r io.Reader, w io.Writer) {
	go func() {
		defer b.cancel()
		for {
			select {
			case f := <-b.out:
				if f.write(w) != nil {
					return
				}
			case <-b.ctx.Done():
				return
			}
		}
	}()
	go func() {
		defer b.cancel()
		for {
			f, err := readFrame(r)
			if err != nil || b.receive(f) != nil {
				return
			}
		}
	}()
}

func (b *broker) receive(f frame) error {
	if f.kind == stopFrame && f.id == 0 && len(f.data) == 0 {
		return io.EOF
	}
	if f.id == 0 || f.kind < openedFrame || f.kind > finFrame {
		return errProtocol
	}
	if f.kind != openedFrame && f.kind != dataFrame && len(f.data) != 0 {
		return errProtocol
	}
	b.mu.Lock()
	c := b.flows[f.id]
	known := f.id <= b.next
	b.mu.Unlock()
	if !known {
		return errProtocol
	}
	if c == nil {
		return nil
	} // A close can race in-flight replies.
	return c.receive(f)
}

func (b *broker) emit(s status) {
	data, _ := json.Marshal(s)
	select {
	case b.out <- frame{eventFrame, 0, data}:
	default:
		b.cancel()
	}
}

func (b *broker) open(ctx context.Context, req request, remote net.Addr) (*flow, error) {
	data, err := json.Marshal(req)
	if err != nil || len(data) > maxPayload {
		return nil, errDenied
	}
	b.mu.Lock()
	if len(b.flows) >= maxFlows || b.next == ^uint32(0) || b.ctx.Err() != nil {
		b.mu.Unlock()
		return nil, errDenied
	}
	b.next++
	_, packet := remote.(*net.UDPAddr)
	c := &flow{b: b, id: b.next, remote: remote, packet: packet, changed: make(chan struct{}), ready: make(chan error, 1)}
	if packet {
		c.local = &net.UDPAddr{}
	} else {
		c.local = &net.TCPAddr{}
	}
	b.flows[c.id] = c
	b.mu.Unlock()
	ctx, cancel := context.WithTimeout(ctx, 10*time.Second)
	defer cancel()
	select {
	case b.out <- frame{openFrame, c.id, data}:
	case <-ctx.Done():
		c.forget()
		return nil, ctx.Err()
	case <-b.ctx.Done():
		c.forget()
		return nil, net.ErrClosed
	}
	select {
	case err = <-c.ready:
		if err == nil {
			return c, nil
		}
	case <-ctx.Done():
		err = ctx.Err()
	case <-b.ctx.Done():
		err = net.ErrClosed
	}
	c.Close()
	return nil, err
}

type flow struct {
	b                                 *broker
	id                                uint32
	remote, local                     net.Addr
	packet                            bool
	ready                             chan error
	mu                                sync.Mutex
	opened, closed, readEOF, writeEOF bool
	pending                           [][]byte
	buffered                          int
	changed                           chan struct{}
	readBy, writeBy                   time.Time
	writer                            sync.Mutex
}

// No SyscallConn or OOB methods. quic-go must use its basic PacketConn path.
var _ net.Conn = (*flow)(nil)
var _ net.PacketConn = (*flow)(nil)

func (c *flow) signal() {
	close(c.changed)
	c.changed = make(chan struct{})
}

func (c *flow) receive(f frame) error {
	c.mu.Lock()
	defer c.mu.Unlock()
	if c.closed {
		return nil
	}
	if !c.opened {
		switch f.kind {
		case rejectFrame, closeFrame:
			c.closed = true
			c.ready <- errDenied
		case openedFrame:
			if len(f.data) > 0 {
				addr, err := netip.ParseAddrPort(string(f.data))
				if err != nil {
					return errProtocol
				}
				if c.packet {
					c.local = net.UDPAddrFromAddrPort(addr)
				} else {
					c.local = net.TCPAddrFromAddrPort(addr)
				}
			}
			c.opened = true
			c.ready <- nil
		default:
			return errProtocol
		}
		return nil
	}
	switch f.kind {
	case dataFrame:
		if c.readEOF || (!c.packet && len(f.data) == 0) {
			return errProtocol
		}
		if len(c.pending) >= 512 || c.buffered+len(f.data) > maxFlowBytes {
			if c.packet {
				return nil
			} // UDP drop under pressure, never truncate a stream.
			c.closed = true
			c.pending = nil
			c.notifyClose()
		} else {
			c.pending = append(c.pending, f.data)
			c.buffered += len(f.data)
		}
	case closeFrame:
		c.closed = true
	case finFrame:
		if c.packet || c.readEOF {
			return errProtocol
		}
		c.readEOF = true
	default:
		return errProtocol
	}
	c.signal()
	return nil
}

func (c *flow) forget() {
	c.b.mu.Lock()
	delete(c.b.flows, c.id)
	c.b.mu.Unlock()
}

func (c *flow) notifyClose() {
	select {
	case c.b.out <- frame{kind: closeFrame, id: c.id}:
	default:
		c.b.cancel()
	}
}

func (c *flow) Close() error {
	c.mu.Lock()
	if !c.closed {
		c.closed = true
		c.pending = nil
		c.signal()
		c.notifyClose()
	}
	c.mu.Unlock()
	c.forget()
	return nil
}

func (c *flow) LocalAddr() net.Addr  { return c.local }
func (c *flow) RemoteAddr() net.Addr { return c.remote }
func (c *flow) SetDeadline(t time.Time) error {
	c.mu.Lock()
	c.readBy, c.writeBy = t, t
	c.signal()
	c.mu.Unlock()
	return nil
}
func (c *flow) SetReadDeadline(t time.Time) error {
	c.mu.Lock()
	c.readBy = t
	c.signal()
	c.mu.Unlock()
	return nil
}
func (c *flow) SetWriteDeadline(t time.Time) error {
	c.mu.Lock()
	c.writeBy = t
	c.signal()
	c.mu.Unlock()
	return nil
}

func deadline(t time.Time) <-chan time.Time {
	if t.IsZero() {
		return nil
	}
	return time.After(time.Until(t))
}

func (c *flow) Read(p []byte) (int, error) {
	for {
		c.mu.Lock()
		if c.b.ctx.Err() != nil {
			c.mu.Unlock()
			return 0, net.ErrClosed
		}
		by, changed := c.readBy, c.changed
		if !by.IsZero() && !time.Now().Before(by) {
			c.mu.Unlock()
			return 0, os.ErrDeadlineExceeded
		}
		if len(c.pending) > 0 {
			chunk := c.pending[0]
			if c.packet && len(chunk) > len(p) {
				c.buffered -= len(chunk)
				c.pending[0] = nil
				c.pending = c.pending[1:]
				c.mu.Unlock()
				return 0, io.ErrShortBuffer
			}
			n := copy(p, chunk)
			c.buffered -= n
			if n == len(chunk) {
				c.pending[0] = nil
				c.pending = c.pending[1:]
			} else {
				c.pending[0] = chunk[n:]
			}
			c.mu.Unlock()
			return n, nil
		}
		if c.readEOF || c.closed {
			c.mu.Unlock()
			return 0, io.EOF
		}
		c.mu.Unlock()
		select {
		case <-changed:
		case <-deadline(by):
		case <-c.b.ctx.Done():
			return 0, net.ErrClosed
		}
	}
}

func (c *flow) ReadFrom(p []byte) (int, net.Addr, error) {
	n, err := c.Read(p)
	return n, c.remote, err
}

func (c *flow) send(kind byte, p []byte) error {
	f := frame{kind, c.id, append([]byte(nil), p...)}
	for {
		c.mu.Lock()
		by, changed := c.writeBy, c.changed
		closed := c.closed || c.writeEOF
		c.mu.Unlock()
		if closed || c.b.ctx.Err() != nil {
			return net.ErrClosed
		}
		if !by.IsZero() && !time.Now().Before(by) {
			return os.ErrDeadlineExceeded
		}
		select {
		case c.b.out <- f:
			return nil
		case <-changed:
		case <-deadline(by):
		case <-c.b.ctx.Done():
			return net.ErrClosed
		}
	}
}

func (c *flow) Write(p []byte) (int, error) {
	c.writer.Lock()
	defer c.writer.Unlock()
	if c.packet {
		if len(p) > maxPayload {
			return 0, io.ErrShortBuffer
		}
		if err := c.send(dataFrame, p); err != nil {
			return 0, err
		}
		return len(p), nil
	}
	sent := 0
	for len(p) > 0 {
		n := min(len(p), 32<<10)
		if err := c.send(dataFrame, p[:n]); err != nil {
			return sent, err
		}
		sent += n
		p = p[n:]
	}
	return sent, nil
}

func (c *flow) CloseWrite() error {
	c.writer.Lock()
	defer c.writer.Unlock()
	if c.packet {
		return errDenied
	}
	if err := c.send(finFrame, nil); err != nil {
		return err
	}
	c.mu.Lock()
	c.writeEOF = true
	c.mu.Unlock()
	return nil
}

func (c *flow) WriteTo(p []byte, addr net.Addr) (int, error) {
	to, ok := addr.(*net.UDPAddr)
	if !ok || !c.packet || to.AddrPort() != c.remote.(*net.UDPAddr).AddrPort() {
		return 0, errDenied
	}
	return c.Write(p)
}

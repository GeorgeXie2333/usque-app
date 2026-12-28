//go:build ignore

// Generate the offline service catalog from the reviewed, local V2Fly DLC
// checkout. No network, external Go modules or upstream executables needed.
// From the repository root:
// go run crates/usque-geo/tests/fixtures/catalog.go <DLC checkout>
package main

import (
	"bufio"
	"bytes"
	"crypto/sha256"
	"encoding/binary"
	"fmt"
	"os"
	"path/filepath"
	"regexp"
	"sort"
	"strings"
)

const revision = "2c22408bf551d648cad456c14499ca7a508e8952"
const dir = "crates/usque-geo/data/services"
const serviceNames = "openai anthropic github telegram whatsapp signal discord line kakao youtube netflix spotify twitch steam bbc bilibili aparat naver rakuten shopee yandex vk google-gemini github-copilot onedrive icloud googlefcm apple-tvplus tiktok x disney instagram google microsoft apple meta"

var slug = regexp.MustCompile("^[a-z0-9-]+$")

func check(err error) {
	if err != nil {
		panic(err)
	}
}

type node struct {
	terminal bool
	children map[byte]*node
}

func (n *node) add(pattern string) {
	for i := len(pattern) - 1; i >= 0; i-- {
		ch := pattern[i]
		if n.children == nil {
			n.children = make(map[byte]*node)
		}
		if n.children[ch] == nil {
			n.children[ch] = new(node)
		}
		n = n.children[ch]
	}
	n.terminal = true
}

type catalog struct {
	root   node
	seen   map[string]bool
	extras []string
	count  int
}

func (c *catalog) load(id string) {
	if !slug.MatchString(id) {
		panic("unexpected category")
	}
	if c.seen[id] {
		return
	}
	c.seen[id] = true
	file, err := os.Open(filepath.Join(os.Args[1], "data", id))
	check(err)
	defer file.Close()
	lines := bufio.NewScanner(file)
	for lines.Scan() {
		line, _, _ := strings.Cut(lines.Text(), "#")
		fields := strings.Fields(line)
		if len(fields) == 0 {
			continue
		}
		// Include all attributes, without interpreting them as country actions.
		for _, attr := range fields[1:] {
			if !strings.HasPrefix(attr, "@") {
				panic(line)
			}
		}
		tag, arg, found := strings.Cut(fields[0], ":")
		if !found {
			tag, arg = "domain", fields[0]
		}
		switch tag {
		case "include":
			if len(fields) != 1 {
				panic(line)
			}
			c.load(arg)
		case "regexp", "keyword":
			c.extras = append(c.extras, fields[0])
		case "domain", "full":
			if !regexp.MustCompile("^[a-z0-9._-]+$").MatchString(arg) {
				panic(line)
			}
			c.root.add(arg)
			if tag == "domain" {
				c.root.add("+." + arg)
			}
			c.count++
		default:
			panic(line)
		}
	}
	check(lines.Err())
}

func writeBE(b *bytes.Buffer, v any) { check(binary.Write(b, binary.BigEndian, v)) }

func bitmap(b *bytes.Buffer, bits []bool) {
	words := make([]uint64, (len(bits)+63)/64)
	for i, v := range bits {
		if v {
			words[i/64] |= uint64(1) << (i % 64)
		}
	}
	writeBE(b, uint64(len(words)))
	writeBE(b, words)
}

// One standard Zstandard raw block. Our small embedded fixtures need no host
// compressor. This also makes the snapshots byte-stable across platforms.
func frame(body []byte) []byte {
	if len(body) > 128*1024 {
		panic("service exceeds single-block budget")
	}
	out := []byte{0x28, 0xb5, 0x2f, 0xfd, 0xa0}
	out = binary.LittleEndian.AppendUint32(out, uint32(len(body)))
	flags := (len(body) << 3) | 1
	out = append(out, byte(flags), byte(flags>>8), byte(flags>>16))
	return append(out, body...)
}

func (c *catalog) mrs() []byte {
	var terminals, degrees []bool
	var edges []byte
	nodes := []*node{&c.root}
	for len(nodes) != 0 {
		n := nodes[0]
		nodes = nodes[1:]
		terminals = append(terminals, n.terminal)
		var keys []int
		for ch := range n.children {
			keys = append(keys, int(ch))
		}
		sort.Ints(keys)
		for _, ch := range keys {
			nodes = append(nodes, n.children[byte(ch)])
			degrees = append(degrees, false)
			edges = append(edges, byte(ch))
		}
		degrees = append(degrees, true)
	}
	var out bytes.Buffer
	out.WriteString("MRS\x01\x00")
	writeBE(&out, uint64(c.count))
	writeBE(&out, uint64(0))
	out.WriteByte(1)
	bitmap(&out, terminals)
	bitmap(&out, degrees)
	writeBE(&out, uint64(len(edges)))
	out.Write(edges)
	return frame(out.Bytes())
}

func main() {
	if len(os.Args) != 2 {
		panic("expected a local DLC checkout")
	}
	var index strings.Builder
	fmt.Fprintln(&index, revision)
	for _, name := range strings.Fields(serviceNames) {
		c := catalog{seen: map[string]bool{}}
		c.load(name)
		body := c.mrs()
		check(os.WriteFile(filepath.Join(dir, name+".mrs"), body, 0644))
		fmt.Fprintf(&index, "%s\t%x\t%d", name, sha256.Sum256(body), c.count)
		for _, extra := range c.extras {
			fmt.Fprintf(&index, "\t%s", extra)
		}
		fmt.Fprintln(&index)
	}
	check(os.WriteFile(filepath.Join(dir, "index.tsv"), []byte(index.String()), 0644))
}

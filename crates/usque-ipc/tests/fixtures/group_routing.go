//go:build ignore

// Independent wire reference for Usque's grouped-routing IPC additions.
// Run from the repository root with go run crates/usque-ipc/tests/fixtures/group_routing.go.
// The frozen Go VPN oracle has no Usque control protocol.
package main

import (
	"encoding/binary"
	"fmt"
)

func field(n uint64, data []byte) []byte {
	key := binary.AppendUvarint(nil, n<<3|2)
	return append(binary.AppendUvarint(key, uint64(len(data))), data...)
}

func main() {
	for _, f := range []struct {
		name  string
		tag   uint64
		value string
	}{
		{"profile", 32, "{}"},
		{"request", 63, `{"op":"status"}`},
		{"response", 36, `{"groups":[]}`},
	} {
		fmt.Printf("%s %x\n", f.name, field(f.tag, field(1, []byte(f.value))))
	}
	var flags []byte
	for _, n := range []uint64{75, 76, 77} {
		flags = binary.AppendUvarint(flags, n<<3)
		flags = append(flags, 1)
	}
	fmt.Printf("capabilities %x\n", flags)
}

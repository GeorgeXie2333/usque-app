// Independent Go wire reference for the private desktop IPC extension.
// Run from the repository root with go run crates/usque-ipc/tests/fixtures/application_sessions.go.
// The archived upstream VPN client has no local Engine/Agent IPC protocol.
package main

import (
	"encoding/binary"
	"fmt"
)

type wire []byte

func number(tag int, value uint64) wire {
	return binary.AppendUvarint(binary.AppendUvarint(nil, uint64(tag)<<3), value)
}

func field(tag int, parts ...wire) wire {
	var payload wire
	for _, part := range parts {
		payload = append(payload, part...)
	}
	key := binary.AppendUvarint(nil, uint64(tag)<<3|2)
	return append(binary.AppendUvarint(key, uint64(len(payload))), payload...)
}

func str(tag int, value string) wire { return field(tag, wire(value)) }

func main() {
	emit := func(name string, bytes wire) { fmt.Printf("%s %x\n", name, bytes) }
	emit("capabilities", number(68, 1))
	emit("status", field(60))
	emit("enable", field(61, str(1, "t"), str(2, "r"), str(3, "o"), number(4, 1), str(5, "a"), str(5, "b")))
	emit("retire", field(61, str(1, "u"), str(3, "p")))
	emit("active", field(34, number(1, 5), str(2, "u"), str(3, "r"), str(4, "o"), number(5, 1), number(6, 16)))
	emit("agent", number(25, 1))
	emit("prepare", field(40, field(1, str(1, "c"), number(2, 7), str(3, "d"), number(4, 2), number(5, 9), str(6, "a"), str(7, "b"))))
	emit("publish", field(40, str(2, "i")))
	emit("release", field(40, str(3, "i")))
	emit("handle", field(21, str(1, "i"), str(2, "c"), str(3, "s"), number(4, 9), field(5, number(1, 42), number(6, 1)), number(7, 1)))
	emit("published", field(21, str(1, "i"), str(2, "c"), str(3, "s"), number(4, 9), number(6, 1), number(7, 1)))
	emit("socket", field(41, str(1, "i"), field(2, str(1, "c"), str(2, "192.0.2.1:443"), number(3, 6), number(4, 9))))
}

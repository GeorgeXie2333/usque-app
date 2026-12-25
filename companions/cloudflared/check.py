"""Start a connector built for this machine and wait until it reports ready.

The check needs no credentials and opens no network connection. It uses an empty
environment outside the Engine sandbox. Windows AppContainer startup in the
Engine requires LOCALAPPDATA.
"""

import json
import struct
import subprocess
import sys
from pathlib import Path

INIT, EVENT = 1, 3


def check(command: list[str]) -> None:
    payload = b'{"version":1,"check":true}'
    result = subprocess.run(  # noqa: S603 - the caller names a connector it just built.
        command,
        input=struct.pack(">IBI", len(payload) + 5, INIT, 0) + payload,
        capture_output=True,
        env={},
        timeout=30,
        check=False,
    )
    data = result.stdout
    if len(data) < 9:
        raise ValueError(f"connector exited with {result.returncode} before it was ready")
    length, kind, flow = struct.unpack(">IBI", data[:9])
    if (kind, flow, length) != (EVENT, 0, len(data) - 4):
        raise ValueError("connector sent an unexpected frame")
    if json.loads(data[9:]).get("state") != "ready":
        raise ValueError("connector is not ready")


if __name__ == "__main__":
    image = Path(sys.argv[1]).resolve()
    check([str(image)])
    print(f"CONNECTOR_READY={image.name}")

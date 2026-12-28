"""Close installed Linux clients before the package replaces their files.

Embedded in native package hooks, including the new pre-install hook for
upgrades from versions whose removal hook stopped only the Agent. No user
IPC, credentials, process arguments or environment are needed.
"""

from __future__ import annotations

import os
import signal
import stat
import time

_CLIENTS = ("/usr/lib/usque/usque", "/usr/lib/usque/usque-engine")


def _installed() -> dict[str, os.stat_result]:
    for directory in ("/usr", "/usr/lib", "/usr/lib/usque"):
        info = os.lstat(directory)
        if not stat.S_ISDIR(info.st_mode) or info.st_uid != 0 or info.st_mode & 0o022:
            raise SystemExit("Untrusted Usque installation directory")
    images = {}
    for path in _CLIENTS:
        try:
            info = os.lstat(path)
        except FileNotFoundError:
            continue
        if not stat.S_ISREG(info.st_mode) or info.st_uid != 0 or info.st_mode & 0o022:
            raise SystemExit("Untrusted Usque client executable")
        images[path] = info
    return images


def _matches(pid: int, images: dict[str, os.stat_result]) -> bool:
    link = f"/proc/{pid}/exe"
    image = images.get(os.readlink(link))
    return (
        image is not None
        and os.path.samestat(os.stat(link), image)
        and os.path.samefile(f"/proc/{pid}/root", "/")
    )


def _request_exit(pid: int, images: dict[str, os.stat_result]) -> None:
    # A numeric PID may be reused between enumeration and signalling. Recheck
    # the exact installed image after binding the handle and signal only that
    # handle. Never fall back to process-name matching or a forced kill.
    if not hasattr(os, "pidfd_open") or not hasattr(signal, "pidfd_send_signal"):
        raise SystemExit("Close Usque in all sessions and retry package maintenance")
    handle = os.pidfd_open(pid)
    try:
        if _matches(pid, images):
            signal.pidfd_send_signal(handle, signal.SIGTERM)
    finally:
        os.close(handle)


def stop_installed_clients() -> None:
    if os.geteuid() != 0 or not os.path.samefile("/proc/self", f"/proc/{os.getpid()}"):
        raise SystemExit("Usque package maintenance requires the local system process view")
    images = _installed()
    deadline = time.monotonic() + 20
    pending: set[int] = set()
    while True:
        active = set()
        for entry in os.listdir("/proc"):
            if not entry.isdecimal() or int(entry) <= 1:
                continue
            pid = int(entry)
            try:
                if _matches(pid, images):
                    if pid not in pending:
                        _request_exit(pid, images)
                    active.add(pid)
            except (FileNotFoundError, ProcessLookupError):
                # A process exited, or a kernel thread has no executable.
                continue
        if not active:
            return
        if time.monotonic() >= deadline:
            raise SystemExit("Usque is still running. Close it in all sessions and retry")
        pending = active
        time.sleep(0.1)

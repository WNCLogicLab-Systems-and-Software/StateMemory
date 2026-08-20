"""Local Unix IPC security primitives for StateMemory."""

from __future__ import annotations

from dataclasses import dataclass
import os
from pathlib import Path
import socket
import stat
import struct
import sys


class IpcSecurityError(RuntimeError):
    def __init__(self, code: str):
        self.code = code
        super().__init__(code)


@dataclass(frozen=True)
class PeerCredentials:
    pid: int
    uid: int
    gid: int


def secure_runtime_directory(base_runtime_dir: Path | None = None) -> Path:
    """Create/validate the user-only LogicLab runtime directory."""
    if base_runtime_dir is None:
        raw = os.environ.get("XDG_RUNTIME_DIR", "").strip()
        if not raw:
            raise IpcSecurityError("xdg_runtime_dir_unavailable")
        base = Path(raw)
    else:
        base = Path(base_runtime_dir)

    logiclab = base / "logiclab"
    root = logiclab / "statememory"
    for path in (logiclab, root):
        if path.is_symlink():
            raise IpcSecurityError("runtime_directory_symlink")
        path.mkdir(mode=0o700, parents=True, exist_ok=True)
        if path.is_symlink() or not path.is_dir():
            raise IpcSecurityError("runtime_directory_invalid")
        metadata = path.stat()
        if metadata.st_uid != os.geteuid():
            raise IpcSecurityError("runtime_directory_wrong_owner")
        os.chmod(path, 0o700)
    return root


def peer_credentials(sock: socket.socket) -> PeerCredentials:
    """Read kernel-reported Linux Unix peer credentials."""
    if sys.platform != "linux" or not hasattr(socket, "SO_PEERCRED"):
        raise IpcSecurityError("unsupported_platform")
    raw = sock.getsockopt(socket.SOL_SOCKET, socket.SO_PEERCRED, struct.calcsize("3i"))
    pid, uid, gid = struct.unpack("3i", raw)
    return PeerCredentials(pid=pid, uid=uid, gid=gid)


def ensure_secure_socket_parent(socket_path: Path) -> Path:
    """Validate an explicit socket parent without following a symlink directory."""
    parent = Path(socket_path).parent
    if parent.is_symlink():
        raise IpcSecurityError("runtime_directory_symlink")
    parent.mkdir(mode=0o700, parents=True, exist_ok=True)
    if parent.is_symlink() or not parent.is_dir():
        raise IpcSecurityError("runtime_directory_invalid")
    if parent.stat().st_uid != os.geteuid():
        raise IpcSecurityError("runtime_directory_wrong_owner")
    os.chmod(parent, 0o700)
    return parent


def remove_stale_socket(socket_path: Path) -> None:
    """Remove only a stale Unix socket object in a validated runtime directory."""
    path = Path(socket_path)
    if not path.exists() and not path.is_symlink():
        return
    metadata = path.lstat()
    if not stat.S_ISSOCK(metadata.st_mode):
        raise IpcSecurityError("socket_path_not_socket")
    if metadata.st_uid != os.geteuid():
        raise IpcSecurityError("socket_wrong_owner")
    path.unlink()

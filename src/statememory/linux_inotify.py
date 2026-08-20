"""Minimal Linux inotify wrapper for bounded StateMemory watches."""

from __future__ import annotations

import ctypes
import ctypes.util
from dataclasses import dataclass
import os
from pathlib import Path
import selectors
import struct
import sys


IN_ACCESS = 0x00000001
IN_MODIFY = 0x00000002
IN_ATTRIB = 0x00000004
IN_CLOSE_WRITE = 0x00000008
IN_MOVED_FROM = 0x00000040
IN_MOVED_TO = 0x00000080
IN_CREATE = 0x00000100
IN_DELETE = 0x00000200
IN_DELETE_SELF = 0x00000400
IN_MOVE_SELF = 0x00000800
IN_IGNORED = 0x00008000
IN_NONBLOCK = os.O_NONBLOCK
IN_CLOEXEC = os.O_CLOEXEC
DEFAULT_WATCH_MASK = (
    IN_CLOSE_WRITE
    | IN_ATTRIB
    | IN_MOVED_FROM
    | IN_MOVED_TO
    | IN_CREATE
    | IN_DELETE
    | IN_DELETE_SELF
    | IN_MOVE_SELF
)
_HEADER = struct.Struct("=iIII")


@dataclass(frozen=True)
class InotifyEvent:
    wd: int
    mask: int
    cookie: int
    name: str
    path: Path


class LinuxInotify:
    def __init__(self) -> None:
        if sys.platform != "linux":
            raise OSError("unsupported_platform")
        library = ctypes.util.find_library("c")
        if not library:
            raise OSError("libc_unavailable")
        self._libc = ctypes.CDLL(library, use_errno=True)
        self._libc.inotify_init1.argtypes = [ctypes.c_int]
        self._libc.inotify_init1.restype = ctypes.c_int
        self._libc.inotify_add_watch.argtypes = [
            ctypes.c_int,
            ctypes.c_char_p,
            ctypes.c_uint32,
        ]
        self._libc.inotify_add_watch.restype = ctypes.c_int
        fd = self._libc.inotify_init1(IN_NONBLOCK | IN_CLOEXEC)
        if fd < 0:
            error = ctypes.get_errno()
            raise OSError(error, os.strerror(error))
        self._fd = fd
        self._selector = selectors.DefaultSelector()
        self._selector.register(fd, selectors.EVENT_READ)
        self._paths: dict[int, Path] = {}

    def add_watch(self, path: Path, mask: int = DEFAULT_WATCH_MASK) -> int:
        resolved = Path(path)
        wd = self._libc.inotify_add_watch(
            self._fd,
            os.fsencode(resolved),
            mask,
        )
        if wd < 0:
            error = ctypes.get_errno()
            raise OSError(error, os.strerror(error), str(resolved))
        self._paths[wd] = resolved
        return wd

    def read(self, timeout_ms: int) -> list[InotifyEvent]:
        if self._fd < 0:
            return []
        if not self._selector.select(max(timeout_ms, 0) / 1000):
            return []
        try:
            data = os.read(self._fd, 65536)
        except BlockingIOError:
            return []

        events: list[InotifyEvent] = []
        offset = 0
        while offset + _HEADER.size <= len(data):
            wd, mask, cookie, name_length = _HEADER.unpack_from(data, offset)
            offset += _HEADER.size
            end = offset + name_length
            if end > len(data):
                break
            raw_name = data[offset:end].split(b"\0", 1)[0]
            offset = end
            name = os.fsdecode(raw_name) if raw_name else ""
            root = self._paths.get(wd, Path("."))
            path = root / name if name else root
            events.append(InotifyEvent(wd, mask, cookie, name, path))
        return events

    def close(self) -> None:
        if getattr(self, "_fd", -1) < 0:
            return
        try:
            self._selector.unregister(self._fd)
        except Exception:
            pass
        self._selector.close()
        os.close(self._fd)
        self._fd = -1
        self._paths.clear()

    def __enter__(self) -> "LinuxInotify":
        return self

    def __exit__(self, *_args: object) -> None:
        self.close()

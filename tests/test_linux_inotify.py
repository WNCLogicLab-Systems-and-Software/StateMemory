import sys

import pytest

from statememory.linux_inotify import IN_CLOSE_WRITE, IN_CREATE, LinuxInotify


@pytest.mark.skipif(sys.platform != "linux", reason="Linux inotify only")
def test_inotify_reports_bounded_created_file_path(tmp_path):
    watcher = LinuxInotify()
    try:
        watcher.add_watch(tmp_path, IN_CREATE | IN_CLOSE_WRITE)
        target = tmp_path / "changed.txt"
        target.write_text("changed", encoding="utf-8")
        events = watcher.read(timeout_ms=1000)
    finally:
        watcher.close()

    assert any(event.path == target for event in events)

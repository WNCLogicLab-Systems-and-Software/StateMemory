import os
import socket
import stat
import sys

import pytest

from statememory.ipc import IpcSecurityError, peer_credentials, secure_runtime_directory


def test_secure_runtime_directory_is_user_only(tmp_path):
    root = secure_runtime_directory(tmp_path)
    mode = stat.S_IMODE(root.stat().st_mode)
    assert root == tmp_path / "logiclab" / "statememory"
    assert mode == 0o700
    assert root.stat().st_uid == os.geteuid()


def test_secure_runtime_directory_rejects_symlink(tmp_path):
    logiclab = tmp_path / "logiclab"
    logiclab.mkdir()
    target = tmp_path / "elsewhere"
    target.mkdir()
    (logiclab / "statememory").symlink_to(target, target_is_directory=True)

    with pytest.raises(IpcSecurityError) as error:
        secure_runtime_directory(tmp_path)
    assert error.value.code == "runtime_directory_symlink"


@pytest.mark.skipif(sys.platform != "linux", reason="SO_PEERCRED contract is Linux v1")
def test_peer_credentials_are_kernel_reported_for_local_unix_client(tmp_path):
    path = tmp_path / "peer.sock"
    listener = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
    client = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
    try:
        listener.bind(str(path))
        listener.listen(1)
        client.connect(str(path))
        accepted, _ = listener.accept()
        try:
            credentials = peer_credentials(accepted)
        finally:
            accepted.close()
    finally:
        client.close()
        listener.close()

    assert credentials.uid == os.geteuid()
    assert credentials.pid == os.getpid()

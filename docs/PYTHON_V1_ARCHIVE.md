# Python V1 archive

Python V1 is no longer the production StateMemory implementation.

The exact complete pre-Rust repository is preserved at:

```text
branch: archive/python-v1-final
commit: 946073e11bf55e92364f4a4ec54ab42a81d10388
```

The original archive pointer also remains:

```text
archive/python-v1-pre-rust-promotion
```

Both point to the same accepted pre-Rust checkpoint.

## What is preserved

The archive contains the complete Python-era repository, including:

- `src/statememory/`;
- Python regression tests under `tests/`;
- Python-era systemd unit material;
- configuration examples;
- historical project/status documentation;
- Python implementation and generated-view behavior that served as the Rust compatibility oracle.

No Python source is being reconstructed from memory. The archive is the original Git history.

## Access without disturbing main

Preferred method:

```bash
cd ~/Projects/logiclab-statememory
git fetch origin
git worktree add ../logiclab-statememory-python-v1 archive/python-v1-final
```

Inspect:

```bash
cd ../logiclab-statememory-python-v1
git status
git log -1 --oneline
```

Expected checkpoint:

```text
946073e...
```

Remove the worktree later without deleting the branch:

```bash
cd ~/Projects/logiclab-statememory
git worktree remove ../logiclab-statememory-python-v1
```

## Restore a file for investigation

Read a historical file without switching branches:

```bash
git show archive/python-v1-final:src/statememory/cli.py
```

Extract the full archive into a temporary directory:

```bash
mkdir -p /tmp/statememory-python-v1
git archive archive/python-v1-final | tar -x -C /tmp/statememory-python-v1
```

## Policy

Python V1 is:

- historical reference;
- regression/compatibility evidence;
- recovery/donor material.

Python V1 is not:

- the live StateMemory service;
- the default development target;
- an alternate authority;
- a branch to silently merge back into `main`.

New production implementation belongs to the Rust line unless a new evidence-backed migration decision explicitly changes that direction.

## Rust compatibility copy

The current Rust line may retain Python V1 files while they are still useful to automated parity/regression verification. Their presence does not make Python an active implementation.

If those files are eventually removed from `main`, the archive branches above must remain intact and the Rust verifier must retain an equivalent compatibility strategy before removal.

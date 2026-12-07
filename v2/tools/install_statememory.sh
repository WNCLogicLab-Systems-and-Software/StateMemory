#!/usr/bin/env bash
set -euo pipefail

if [ "$(id -u)" -eq 0 ]; then
  echo "Refusing root execution: run install_statememory.sh as an ordinary non-root user." >&2
  exit 2
fi

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "${SCRIPT_DIR}/../.." && pwd)"

BINARY=""
PASSTHROUGH=()
while [ $# -gt 0 ]; do
  case "$1" in
    --binary)
      if [ $# -lt 2 ]; then
        echo "--binary requires a path" >&2
        exit 2
      fi
      BINARY="$2"
      PASSTHROUGH+=("$1" "$2")
      shift 2
      ;;
    *)
      PASSTHROUGH+=("$1")
      shift
      ;;
  esac
done

if [ -z "$BINARY" ]; then
  for candidate in \
    "${REPO_ROOT}/v2/target/release/statememoryd" \
    "${REPO_ROOT}/v2/target/debug/statememoryd" \
    "$(command -v statememoryd 2>/dev/null || true)"; do
    if [ -n "$candidate" ] && [ -x "$candidate" ]; then
      BINARY="$candidate"
      break
    fi
  done
  if [ -n "$BINARY" ]; then
    PASSTHROUGH=("--binary" "$BINARY" "${PASSTHROUGH[@]}")
  fi
fi

if [ -z "$BINARY" ] || [ ! -x "$BINARY" ]; then
  echo "statememoryd binary not found locally. Build offline first with:" >&2
  echo "  cargo build --manifest-path ${REPO_ROOT}/v2/Cargo.toml --release --locked" >&2
  exit 1
fi

exec "$BINARY" install "${PASSTHROUGH[@]}"

#!/usr/bin/env bash
set -u -o pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
V2="$ROOT/v2"
STAMP="$(date -u +%Y%m%dT%H%M%SZ)"
OUT="$V2/verification/$STAMP"
mkdir -p "$OUT"

REPORT="$OUT/report.txt"
SUMMARY="$OUT/summary.tsv"
: >"$REPORT"
: >"$SUMMARY"

PASS=0
FAIL=0
SKIP=0

log() {
  printf '%s\n' "$*" | tee -a "$REPORT"
}

record() {
  local name="$1"
  local status="$2"
  printf '%s\t%s\n' "$status" "$name" | tee -a "$SUMMARY" >/dev/null
  case "$status" in
    PASS) PASS=$((PASS + 1)) ;;
    FAIL) FAIL=$((FAIL + 1)) ;;
    SKIP) SKIP=$((SKIP + 1)) ;;
  esac
}

run_step() {
  local name="$1"
  shift
  local slug
  slug="$(printf '%s' "$name" | tr ' /:' '____' | tr -cd '[:alnum:]_.-')"
  local logfile="$OUT/$slug.log"

  log ""
  log "== $name =="
  log "+ $*"
  if "$@" >"$logfile" 2>&1; then
    record "$name" PASS
    tail -n 20 "$logfile" | tee -a "$REPORT" >/dev/null
    return 0
  else
    local code=$?
    record "$name" FAIL
    log "exit=$code log=$logfile"
    tail -n 80 "$logfile" | tee -a "$REPORT" >/dev/null
    return "$code"
  fi
}

skip_step() {
  local name="$1"
  local reason="$2"
  record "$name" SKIP
  log "SKIP $name — $reason"
}

log "StateMemory V2 local verification"
log "UTC: $(date -u --iso-8601=seconds)"
log "repo: $ROOT"
log "head: $(git -C "$ROOT" rev-parse HEAD 2>/dev/null || printf unknown)"
log "branch: $(git -C "$ROOT" branch --show-current 2>/dev/null || printf unknown)"
log "kernel: $(uname -srmo 2>/dev/null || true)"
log "python: $(python3 --version 2>&1 || true)"
log "rustc: $(rustc --version 2>&1 || true)"
log "cargo: $(cargo --version 2>&1 || true)"

if ! command -v cargo >/dev/null 2>&1; then
  log ""
  log "Cargo is required for V2 verification."
  record "Rust toolchain available" FAIL
  log "SUMMARY PASS=$PASS FAIL=$FAIL SKIP=$SKIP"
  exit 1
fi
record "Rust toolchain available" PASS

run_step "cargo fmt check" cargo fmt --manifest-path "$V2/Cargo.toml" -- --check || true
run_step "cargo check locked" cargo check --manifest-path "$V2/Cargo.toml" --locked || true
run_step "cargo test locked" cargo test --manifest-path "$V2/Cargo.toml" --locked || true
run_step "cargo build locked" cargo build --manifest-path "$V2/Cargo.toml" --locked || true

if cargo clippy --version >/dev/null 2>&1; then
  run_step "cargo clippy" cargo clippy --manifest-path "$V2/Cargo.toml" --locked --all-targets -- -D warnings || true
else
  skip_step "cargo clippy" "clippy component is not installed"
fi

BIN="$V2/target/debug/statememoryd"
if [[ -x "$BIN" ]]; then
  run_step "daemon identity smoke" "$BIN" || true
  run_step "CLI help smoke" "$BIN" help || true
  run_step "Core PC preview smoke" "$BIN" core-preview || true
else
  skip_step "daemon identity smoke" "debug binary was not built"
  skip_step "CLI help smoke" "debug binary was not built"
  skip_step "Core PC preview smoke" "debug binary was not built"
fi

TMP="$(mktemp -d -t statememory-v2-verify-XXXXXX)"
trap 'rm -rf "$TMP"' EXIT
mkdir -p "$TMP/Projects/demo"
cat >"$TMP/Projects/demo/Cargo.toml" <<'EOF'
[package]
name = "demo"
version = "0.1.0"
edition = "2021"
EOF

if [[ -x "$BIN" ]]; then
  run_step "scan dry-run smoke" \
    "$BIN" scan \
    --database "$TMP/dry/state/statememory.db" \
    --projects-root "$TMP/Projects" \
    --generated-root "$TMP/dry/Generated" \
    --observed-at "2026-09-20T17:59:00Z" \
    --dry-run || true

  if [[ -e "$TMP/dry/state/statememory.db" ]]; then
    record "scan dry-run leaves database absent" FAIL
    log "dry-run unexpectedly created $TMP/dry/state/statememory.db"
  else
    record "scan dry-run leaves database absent" PASS
  fi

  run_step "one-shot scan smoke" \
    "$BIN" scan \
    --database "$TMP/scan/state/statememory.db" \
    --projects-root "$TMP/Projects" \
    --generated-root "$TMP/scan/Generated" \
    --observed-at "2026-09-20T18:00:00Z" || true

  SNAP="$TMP/scan/state/export/current-v1.json"
  if [[ -f "$SNAP" ]]; then
    run_step "snapshot V1 protocol validation" \
      env PYTHONPATH="$ROOT/src" python3 -c \
      'import json,sys; from statememory.protocol import validate_snapshot; p=json.load(open(sys.argv[1], encoding="utf-8")); validate_snapshot(p); print("revision", p["revision"])' \
      "$SNAP" || true
  else
    skip_step "snapshot V1 protocol validation" "scan did not produce current-v1.json"
  fi

  cat >"$TMP/history.log" <<'EOF'
Start-Date: 2026-09-20  12:00:00
Commandline: apt install alpha
Install: alpha:amd64 (1.2.3)
End-Date: 2026-09-20  12:00:01
EOF

  run_step "APT reconstruction dry-run" \
    "$BIN" reconstruct-apt \
    --database "$TMP/apt/statememory.db" \
    --apt-log "$TMP/history.log" \
    --utc-offset "-04:00" \
    --dry-run || true

  run_step "APT reconstruction first import" \
    "$BIN" reconstruct-apt \
    --database "$TMP/apt/statememory.db" \
    --apt-log "$TMP/history.log" \
    --utc-offset "-04:00" \
    --recorded-at "2026-09-20T18:01:00Z" || true

  run_step "APT reconstruction idempotent reimport" \
    "$BIN" reconstruct-apt \
    --database "$TMP/apt/statememory.db" \
    --apt-log "$TMP/history.log" \
    --utc-offset "-04:00" \
    --recorded-at "2026-09-20T18:02:00Z" || true

  run_step "history summary smoke" \
    "$BIN" history \
    --database "$TMP/apt/statememory.db" \
    --summary || true

  run_step "V1 V2 shadow snapshot parity" \
    python3 "$V2/tools/shadow_compare.py" \
    --v2-binary "$BIN" \
    --projects-root "$ROOT" \
    --workspace "$TMP/shadow" || true

  run_step "Core scan dry-run isolation" \
    "$BIN" core-scan \
    --database "$TMP/core-dry/state/statememory.db" \
    --observed-at "2026-09-20T20:10:00Z" \
    --dry-run || true

  if [[ -e "$TMP/core-dry/state/statememory.db" ]]; then
    record "Core scan dry-run leaves database absent" FAIL
    log "core dry-run unexpectedly created $TMP/core-dry/state/statememory.db"
  else
    record "Core scan dry-run leaves database absent" PASS
  fi

  run_step "Core scan isolated V2 persistence" \
    "$BIN" core-scan \
    --database "$TMP/core/state/statememory.db" \
    --observed-at "2026-09-20T20:11:00Z" || true

  run_step "Core V2 namespace isolation" \
    python3 - "$TMP/core/state/statememory.db" <<'PY'
import sqlite3
import sys
from pathlib import Path

database = Path(sys.argv[1])
connection = sqlite3.connect(database)
v1_schema = connection.execute("select version from schema_version").fetchone()[0]
v2_schema = connection.execute("select version from v2_schema_version").fetchone()[0]
v1_revision = connection.execute("select coalesce(max(id), 0) from events").fetchone()[0]
v2_revision = connection.execute("select coalesce(max(id), 0) from v2_events").fetchone()[0]
assert v1_schema == 3, v1_schema
assert v2_schema == 1, v2_schema
assert v1_revision == 0, v1_revision
assert v2_revision > 0, v2_revision
assert not database.parent.joinpath("export/current-v1.json").exists()
assert database.parent.joinpath("export/current-v2.json").exists()
print("v1_schema", v1_schema, "v2_schema", v2_schema, "v1_revision", v1_revision, "v2_revision", v2_revision)
PY

  run_step "systemd install dry-run" \
    "$BIN" systemd-install \
    --executable "$BIN" \
    --unit-dir "$TMP/systemd/user" \
    --interval-minutes 15 \
    --dry-run || true
else
  skip_step "scan dry-run smoke" "debug binary was not built"
  skip_step "scan dry-run leaves database absent" "debug binary was not built"
  skip_step "one-shot scan smoke" "debug binary was not built"
  skip_step "snapshot V1 protocol validation" "debug binary was not built"
  skip_step "APT reconstruction dry-run" "debug binary was not built"
  skip_step "APT reconstruction first import" "debug binary was not built"
  skip_step "APT reconstruction idempotent reimport" "debug binary was not built"
  skip_step "history summary smoke" "debug binary was not built"
  skip_step "V1 V2 shadow snapshot parity" "debug binary was not built"
  skip_step "Core scan dry-run isolation" "debug binary was not built"
  skip_step "Core scan dry-run leaves database absent" "debug binary was not built"
  skip_step "Core scan isolated V2 persistence" "debug binary was not built"
  skip_step "Core V2 namespace isolation" "debug binary was not built"
  skip_step "systemd install dry-run" "debug binary was not built"
fi

if python3 -c 'import pytest' >/dev/null 2>&1; then
  run_step "Python V1 regression suite"     env PYTHONPATH="$ROOT/src" python3 -m pytest -q "$ROOT/tests" || true
else
  skip_step "Python V1 regression suite" "pytest is not installed"
fi

log ""
log "SUMMARY PASS=$PASS FAIL=$FAIL SKIP=$SKIP"
log "Artifacts: $OUT"

cat >"$OUT/result.json" <<EOF
{
  "head": "$(git -C "$ROOT" rev-parse HEAD 2>/dev/null || printf unknown)",
  "pass": $PASS,
  "fail": $FAIL,
  "skip": $SKIP,
  "report": "$REPORT",
  "summary": "$SUMMARY"
}
EOF

if (( FAIL > 0 )); then
  exit 1
fi
exit 0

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

# Defaults used by legacy CLI tests must also stay inside this disposable root.
# Development guards remain enabled; no production-path exemption is introduced.
TMP="$(mktemp -d -t statememory-v2-verify-XXXXXX)"
trap 'rm -rf "$TMP"' EXIT
mkdir -p "$TMP/default-state" "$TMP/default-generated" "$TMP/default-projects"
export STATEMEMORY_DEV=1 STATEMEMORY_ISOLATED=1
export XDG_STATE_HOME="$TMP/default-state"
export STATEMEMORY_GENERATED_ROOT="$TMP/default-generated"
export STATEMEMORY_PROJECTS_ROOT="$TMP/default-projects"
# Existing unit tests change process-wide environment variables. Serial test
# scheduling avoids those races; tests' internal thread/process races still run.
export RUST_TEST_THREADS=1
# Every default Core entry point uses disposable fixture sources. Never sample
# the owner's live hardware or service/session state during qualification.
export STATEMEMORY_CORE_FIXTURE_ROOT="$TMP/core-sources"
python3 - "$STATEMEMORY_CORE_FIXTURE_ROOT" <<'PYHARDWARE'
from pathlib import Path
import sys
r=Path(sys.argv[1])
def put(p,v):
 p=r/p;p.parent.mkdir(parents=True,exist_ok=True);p.write_text(v)
put('etc/os-release','ID=fixture\nVERSION_ID=1\nPRETTY_NAME=Synthetic Linux\n')
put('proc/sys/kernel/osrelease','1.0-fixture\n')
put('proc/sys/kernel/random/boot_id','00000000-0000-0000-0000-000000000000\n')
put('proc/cpuinfo','processor: 0\nmodel name: Synthetic CPU\nphysical id: 0\ncore id: 0\nflags: sse2\n')
put('proc/meminfo','MemTotal: 1024 kB\n')
put('sys/class/dmi/id/sys_vendor','Fixture\n')
put('proc/self/mountinfo','')
for p in ['sys/block','sys/class/drm','sys/class/net','sys/class/power_supply','sys/class/thermal','sys/class/sound','sys/class/input','sys/bus/usb/devices','proc/pressure']:
 (r/p).mkdir(parents=True,exist_ok=True)
PYHARDWARE

cat >"$TMP/verify-config.json" <<'EOF'
{
  "profiles": ["core", "developer", "gaming", "ai", "personal-desktop", "work"],
  "first_run_notice_acknowledged": true,
  "consented_profiles": ["core", "developer", "gaming", "ai", "personal-desktop", "work"]
}
EOF
# Descriptor fixtures below live under this explicitly authorized synthetic root.
# Retained project paths do not independently grant collector read authority.
python3 - "$TMP/verify-config.json" "$TMP/Projects" <<'PYCONFIG'
import json, sys
from pathlib import Path
path = Path(sys.argv[1])
config = json.loads(path.read_text())
config["projects_root"] = sys.argv[2]
path.write_text(json.dumps(config))
PYCONFIG
export STATEMEMORY_CONFIG="$TMP/verify-config.json"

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

# Mandatory privacy gates fail immediately; failure is never ignored.
if ! run_step "private-information scanner synthetic contract" python3 "$V2/tools/test_private_information_scan.py"; then
  log "Mandatory privacy scanner contract failed."
  exit 1
fi
if ! run_step "private-information synthetic fixtures and new qualification artifacts" \
  python3 "$V2/tools/private_information_scan.py" --root "$ROOT" \
  --include docs/superpowers/fixtures --include v2/tests/privacy_adversarial_02c.rs \
  --include docs/v2/PRIVACY_02C_QUALIFICATION.md --include docs/DEVELOPMENT_CHECKPOINT.md \
  --include v2/src/authorization.rs --include v2/src/cli.rs --include v2/src/daily_views.rs \
  --include v2/src/reconcile.rs --include v2/src/resident_observer.rs --include v2/src/resident_service.rs \
  --include v2/tools/private_information_scan.py --include v2/tools/test_private_information_scan.py \
  --include v2/tools/verify_local.sh \
  --allowlist "$V2/tools/private_information_allowlist.json"; then
  log "Mandatory review-scope privacy scan failed."
  exit 1
fi

run_step "cargo fmt check" cargo fmt --manifest-path "$V2/Cargo.toml" -- --check || true
run_step "cargo check locked" cargo check --manifest-path "$V2/Cargo.toml" --locked || true
run_step "cargo test locked" cargo test --manifest-path "$V2/Cargo.toml" --locked || true

BIN="${CARGO_TARGET_DIR:-$V2/target}/debug/statememoryd"
rm -f "$BIN"
BUILD_OK=0
if run_step "cargo build locked" cargo build --manifest-path "$V2/Cargo.toml" --locked; then
  BUILD_OK=1
fi

if cargo clippy --version >/dev/null 2>&1; then
  run_step "cargo clippy" cargo clippy --manifest-path "$V2/Cargo.toml" --locked --all-targets -- -D warnings || true
else
  skip_step "cargo clippy" "clippy component is not installed"
fi

# CLI smoke fixtures use an empty HOME/manager root supplied by the qualification
# runner and a synthetic default runtime PATH. Explicit per-test PATH fixtures
# remain authoritative. This harness wrapper is never installed or product code.
if (( BUILD_OK == 1 )); then
  NATIVE_BIN="$BIN"
  mkdir -p "$TMP/default-runtime-bin" "$TMP/fixture-cli"
  ln -s /usr/bin/git "$TMP/default-runtime-bin/git"
  printf '#!/bin/sh\nprintf "Python 3.12.0\\n"\n' >"$TMP/default-runtime-bin/python3"
  chmod 700 "$TMP/default-runtime-bin/python3"
  cat >"$TMP/fixture-cli/statememoryd" <<'SMCLI'
#!/bin/sh
if [ "$PATH" = "$STATEMEMORY_VERIFY_BUILD_PATH" ]; then PATH="$STATEMEMORY_VERIFY_RUNTIME_PATH"; export PATH; fi
exec "$STATEMEMORY_VERIFY_NATIVE_BIN" "$@"
SMCLI
  chmod 700 "$TMP/fixture-cli/statememoryd"
  export STATEMEMORY_VERIFY_BUILD_PATH="$PATH"
  export STATEMEMORY_VERIFY_NATIVE_BIN="$NATIVE_BIN" STATEMEMORY_VERIFY_RUNTIME_PATH="$TMP/default-runtime-bin"
  BIN="$TMP/fixture-cli/statememoryd"
fi



if (( BUILD_OK == 1 )) && [[ -x "$BIN" ]]; then
  run_step "daemon identity smoke" "$BIN" || true
  run_step "CLI help smoke" "$BIN" help || true
  run_step "Core PC preview smoke" "$BIN" core-preview || true

  run_step "Core preview privacy surface" \
    python3 - "$BIN" <<'PY'
import json
import subprocess
import sys

payload = json.loads(subprocess.check_output([sys.argv[1], "core-preview"], text=True))
assert payload["authority"] == "observation-only"
assert payload["persisted"] is False

forbidden = {
    "password", "passwd", "token", "api_key", "apikey", "authorization",
    "cookie", "private_key", "secret", "credential", "credentials",
    "prompt", "response", "stdout", "stderr", "transcript", "clipboard",
    "environment", "env", "serial", "serial_number", "product_serial",
    "uuid", "product_uuid", "machine_id", "wwn", "ssid", "bssid",
    "wifi_ssid", "wifi_password", "psk", "mac", "mac_address",
    "ip", "ip_address", "ipv4", "ipv6", "gateway", "hostname",
    "host_name", "username", "user_name", "edid", "uniq", "imei", "imsi",
}

def walk(value, path="$"):
    if isinstance(value, dict):
        for key, item in value.items():
            normalized = key.strip().lower().replace("-", "_").replace(" ", "_")
            assert normalized not in forbidden, (path, key)
            assert not normalized.endswith(("_password", "_token", "_secret", "_serial", "_serial_number", "_uuid")), (path, key)
            walk(item, f"{path}.{key}")
    elif isinstance(value, list):
        for index, item in enumerate(value):
            walk(item, f"{path}[{index}]")

walk(payload)
print("core preview privacy keys clean")
PY
else
  skip_step "daemon identity smoke" "debug binary was not built"
  skip_step "CLI help smoke" "debug binary was not built"
  skip_step "Core PC preview smoke" "debug binary was not built"
  skip_step "Core preview privacy surface" "debug binary was not built"
fi

mkdir -p "$TMP/Projects/demo"
cat >"$TMP/Projects/demo/Cargo.toml" <<'EOF'
[package]
name = "demo"
version = "0.1.0"
edition = "2021"
EOF

cat >"$TMP/Projects/demo/Dockerfile" <<'EOF'
FROM rust:latest
RUN echo this-content-must-never-be-published
EOF

if (( BUILD_OK == 1 )) && [[ -x "$BIN" ]]; then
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

  run_step "Unified reconcile publishes V1 plus V2 and unit template targets reconcile" \
    python3 - "$BIN" "$TMP/reconcile" <<'PY'
import json
import subprocess
import sys
from pathlib import Path

binary = Path(sys.argv[1])
root = Path(sys.argv[2])
projects = root / "Projects"
project = projects / "demo"
generated = root / "Generated"
database = root / "state" / "statememory.db"
config = root / "config.json"
unit_dir = root / "systemd" / "user"
mise = root / "fake-mise"
context = root / "context-current-v1.json"

project.mkdir(parents=True)
(project / "Cargo.toml").write_text(
    "[package]\nname='demo'\nversion='0.1.0'\n",
    encoding="utf-8",
)
(project / "Dockerfile").write_text("FROM rust:latest\n", encoding="utf-8")
(project / "mise.toml").write_text("[tools]\nnode='22'\n", encoding="utf-8")
mise.write_text(
    """#!/bin/sh
if [ "$MISE_SAFE" != "1" ]; then
  exit 90
fi
case " $* " in
  *" --local "*)
    printf '%s\\n' '{"node":[{"version":"22.14.0","requested_version":"22","install_path":"/private/project/node","source":{"MiseToml":"/private/project/mise.toml"},"installed":true,"active":true}]}'
    ;;
  *)
    printf '%s\\n' '{"node":[{"version":"22.14.0","requested_version":"22","install_path":"/private/global/node","source":{"MiseToml":"/private/global/config.toml"},"installed":true,"active":true}],"python":[{"version":"3.13.7","install_path":"/private/global/python","installed":true,"active":false}]}'
    ;;
esac
""",
    encoding="utf-8",
)
mise.chmod(0o700)
context.write_text(
    json.dumps(
        {
            "protocol": "bjarki-context",
            "schema_version": 1,
            "context_id": "ctx-verifier",
            "generated_at": "2026-09-21T19:59:59Z",
            "activity": {
                "id": "activity-development",
                "name": "Development",
                "profile_id": "development",
                "source": "kde",
                "observed_at": "2026-09-21T19:59:59Z",
            },
            "machine": {
                "id": "gaming-pc",
                "display_name": "Gaming PC",
                "recognition": "automatic",
                "enrollment_status": "enrolled",
                "hardware_profile": {"class": "desktop", "vendor_model": "private-ish"},
            },
            "project": {
                "active": {
                    "id": "demo",
                    "name": "Demo Project",
                    "root": "/sensitive/context/project",
                    "source": "explicit",
                    "confidence": "authoritative",
                },
                "detected": {
                    "id": "demo",
                    "name": "Demo Project",
                    "confidence": "high",
                    "score": 99,
                    "signals": ["process_cwd", "git_repository"],
                },
                "mismatch": False,
                "ambiguous": False,
            },
            "workspace": {
                "profile_id": "development",
                "mode": "development",
                "preferred_tools": ["terminal"],
                "restore_profile": "development-default",
            },
            "evidence": {
                "project_detection": {
                    "confidence": "high",
                    "signals": ["process_cwd", "git_repository"],
                    "last_updated": "2026-09-21T19:59:59Z",
                }
            },
            "health": {
                "status": "current",
                "activity": "current",
                "machine": "current",
                "project": "current",
                "detectors": "current",
            },
        }
    ),
    encoding="utf-8",
)
config.write_text(
    json.dumps(
        {
            "profiles": ["core", "developer", "gaming", "ai", "personal-desktop"],
            "first_run_notice_acknowledged": True,
            "consented_profiles": ["core", "developer", "gaming", "ai", "personal-desktop"],
            "provenance": {
                "runtime_managers": {
                    "nvm": {"enabled": False},
                    "uv": {"enabled": False},
                    "rustup": {"enabled": False},
                },
                "project_environments": {"enabled": False},
                "project_descriptors": False,
            }
        }
    ),
    encoding="utf-8",
)

base = [
    str(binary),
    "reconcile",
    "--config",
    str(config),
    "--database",
    str(database),
    "--projects-root",
    str(projects),
    "--generated-root",
    str(generated),
    "--mise-executable",
    str(mise),
    "--context-snapshot",
    str(context),
    "--observed-at",
    "2026-09-21T20:00:00Z",
]

preview = json.loads(subprocess.check_output([*base, "--dry-run"], text=True))
assert preview["authority"] == "observation-only", preview
assert preview["persisted"] is False, preview
assert preview["overall_status"] == "preview", preview
assert preview["adapters"]["compatibility-v1"]["status"] == "preview", preview
assert preview["adapters"]["core-v2"]["status"] == "preview", preview
assert preview["adapters"]["context-v2"]["status"] == "preview", preview
assert preview["adapters"]["context-v2"]["metrics"]["coverage_status"] == "healthy", preview
assert preview["adapters"]["local-ai-v2"]["status"] == "preview", preview
for source in ("ollama_installed", "ollama_running"):
    coverage = preview["adapters"]["local-ai-v2"]["metrics"]["sources"][source]["coverage_status"]
    assert coverage in {"healthy", "degraded", "unavailable"}, (source, coverage, preview)
assert preview["adapters"]["snapshot-v2"]["reason_code"] == "dry_run", preview
assert not database.exists(), database
assert not generated.exists(), generated

result = json.loads(subprocess.check_output(base, text=True))
assert result["authority"] == "observation-only", result
assert result["persisted"] is True, result
assert result["overall_status"] == "healthy", result
for adapter in ("compatibility-v1", "core-v2", "developer-v2", "toolchain-v2", "context-v2", "local-ai-v2", "snapshot-v2"):
    assert result["adapters"][adapter]["status"] == "healthy", (adapter, result)

v1 = database.parent / "export" / "current-v1.json"
v2 = database.parent / "export" / "current-v2.json"
assert v1.exists(), v1
assert v2.exists(), v2
v2_payload = json.loads(v2.read_text(encoding="utf-8"))
assert v2_payload["protocol"] == "logiclab-statememory-v2", v2_payload
assert "core-os" in v2_payload["states"], v2_payload["states"].keys()
assert "developer-descriptors" in v2_payload["states"], v2_payload["states"].keys()
assert "developer-toolchain-mise" in v2_payload["states"], v2_payload["states"].keys()
assert "developer-toolchain-mise-project" in v2_payload["states"], v2_payload["states"].keys()
assert "developer-toolchain-path-active" in v2_payload["states"], v2_payload["states"].keys()
assert "context-bjarki" in v2_payload["states"], v2_payload["states"].keys()
assert "developer" in v2_payload["profiles"], v2_payload["profiles"]
assert "ai" in v2_payload["profiles"], v2_payload["profiles"]
assert v2_payload["coverage"]["developer-toolchains"]["coverage_status"] == "healthy"
assert v2_payload["coverage"]["context-bjarki"]["coverage_status"] == "healthy"
assert result["adapters"]["context-v2"]["metrics"]["baselines"] == 1, result
assert result["adapters"]["context-v2"]["metrics"]["transitions"] == 0, result
local_ai_metrics = result["adapters"]["local-ai-v2"]["metrics"]
for field in ("installed_coverage_status", "running_coverage_status"):
    assert local_ai_metrics[field] in {"healthy", "degraded", "unavailable"}, (field, local_ai_metrics)
assert local_ai_metrics["v1_revision_before"] == local_ai_metrics["v1_revision_after"], local_ai_metrics
for collector in ("ai-ollama-installed", "ai-ollama-running"):
    assert collector in v2_payload["coverage"], (collector, v2_payload["coverage"])
    assert v2_payload["coverage"][collector]["coverage_status"] in {"healthy", "degraded", "unavailable"}

serialized_v2 = json.dumps(v2_payload, sort_keys=True)
assert "/private/" not in serialized_v2, serialized_v2
assert "install_path" not in serialized_v2, serialized_v2
assert "executable_path" not in serialized_v2, serialized_v2
assert "/sensitive/context/project" not in serialized_v2, serialized_v2
assert "Gaming PC" not in serialized_v2, serialized_v2
assert "process_cwd" not in serialized_v2, serialized_v2
assert "vendor_model" not in serialized_v2, serialized_v2
assert '"prompt"' not in serialized_v2, serialized_v2
assert '"response"' not in serialized_v2, serialized_v2
assert '"template"' not in serialized_v2, serialized_v2
assert '"model_path"' not in serialized_v2, serialized_v2
context_state = v2_payload["states"]["context-bjarki"][0]["state"]
assert context_state["machine"]["id"] == "gaming-pc", context_state
assert context_state["profile"]["profile_id"] == "development", context_state
assert context_state["active_project"]["project_id"] == "demo", context_state
assert context_state["detected_project"]["confidence"] == "high", context_state
assert (generated / "Systems" / "BEAR Runtime.md").exists()

semantic_metrics = result["adapters"]["compatibility-v1"]["metrics"]["semantic_projection"]
assert semantic_metrics["status"] == "healthy", semantic_metrics
assert semantic_metrics["generated_files"] == 1, semantic_metrics

ai_os = generated / "Systems" / "AI OS Evidence.md"
base_view = generated / "Views" / "StateMemory.base"
assert ai_os.exists(), ai_os
assert base_view.exists(), base_view
ai_os_text = ai_os.read_text(encoding="utf-8")
base_text = base_view.read_text(encoding="utf-8")
bear_runtime_text = (generated / "Systems" / "BEAR Runtime.md").read_text(encoding="utf-8")

assert 'sm_type: "ai-os-evidence"' in ai_os_text
assert 'sm_context_coverage: "healthy"' in ai_os_text
assert 'sm_toolchain_coverage: "healthy"' in ai_os_text
assert "Retained profile evidence: development" in ai_os_text
assert "Retained active-project evidence: demo" in ai_os_text
assert "developer-toolchain-mise" in ai_os_text
assert 'sm_type: "bear-runtime"' in bear_runtime_text
assert 'sm_domain: "bear"' in bear_runtime_text
assert 'name: "AI OS"' in base_text

serialized_ai_os = ai_os_text
assert "/private/" not in serialized_ai_os, serialized_ai_os
assert "install_path" not in serialized_ai_os, serialized_ai_os
assert "/sensitive/context/project" not in serialized_ai_os, serialized_ai_os
assert "Gaming PC" not in serialized_ai_os, serialized_ai_os
assert "process_cwd" not in serialized_ai_os, serialized_ai_os
assert "vendor_model" not in serialized_ai_os, serialized_ai_os

# StateMemory-owned semantic views are disposable projections. Delete them and
# require byte-identical reconstruction from the same durable evidence.
expected_ai_os = ai_os_text
expected_base = base_text
ai_os.unlink()
base_view.unlink()
assert not ai_os.exists(), ai_os
assert not base_view.exists(), base_view

regenerated = json.loads(subprocess.check_output(base, text=True))
assert regenerated["overall_status"] == "healthy", regenerated
assert ai_os.exists(), ai_os
assert base_view.exists(), base_view
assert ai_os.read_text(encoding="utf-8") == expected_ai_os
assert base_view.read_text(encoding="utf-8") == expected_base

(project / "Dockerfile").unlink()
empty_base = [*base[:-1], "2026-09-21T20:01:00Z"]
empty_result = json.loads(subprocess.check_output(empty_base, text=True))
assert empty_result["overall_status"] == "healthy", empty_result
assert empty_result["adapters"]["developer-v2"]["status"] == "healthy", empty_result
assert empty_result["adapters"]["developer-v2"]["metrics"]["evidence"] == 0, empty_result
assert empty_result["adapters"]["developer-v2"]["metrics"]["removals"] == 1, empty_result
assert empty_result["adapters"]["toolchain-v2"]["status"] == "healthy", empty_result
assert empty_result["adapters"]["toolchain-v2"]["metrics"]["evidence"] > 0, empty_result
assert empty_result["adapters"]["context-v2"]["status"] == "healthy", empty_result
assert empty_result["adapters"]["context-v2"]["metrics"]["baselines"] == 0, empty_result
assert empty_result["adapters"]["context-v2"]["metrics"]["transitions"] == 0, empty_result

empty_v2 = json.loads(v2.read_text(encoding="utf-8"))
assert empty_v2["profiles"] == ["ai", "core", "developer", "gaming", "personal-desktop"], empty_v2["profiles"]
assert "developer-descriptors" not in empty_v2["states"], empty_v2["states"].keys()
assert empty_v2["coverage"]["developer-descriptors"]["coverage_status"] == "healthy", empty_v2["coverage"]

# Optional Context must not become a whole-reconcile dependency. Preserve the
# last valid Context projection while coverage reports the missing source.
original_context = context.read_text(encoding="utf-8")
preserved_context = empty_v2["states"]["context-bjarki"][0]["state"]
context.unlink()

missing_context_base = [*base[:-1], "2026-09-21T20:01:10Z"]
missing_context_result = json.loads(subprocess.check_output(missing_context_base, text=True))
assert missing_context_result["overall_status"] == "healthy", missing_context_result
for adapter in ("compatibility-v1", "core-v2", "developer-v2", "toolchain-v2", "local-ai-v2", "snapshot-v2"):
    assert missing_context_result["adapters"][adapter]["status"] == "healthy", (adapter, missing_context_result)
assert missing_context_result["adapters"]["context-v2"]["status"] == "healthy", missing_context_result
assert missing_context_result["adapters"]["context-v2"]["metrics"]["coverage_status"] == "unavailable", missing_context_result
assert missing_context_result["adapters"]["context-v2"]["metrics"]["reason_code"] == "context-snapshot-unavailable", missing_context_result
assert missing_context_result["adapters"]["context-v2"]["metrics"]["baselines"] == 0, missing_context_result
assert missing_context_result["adapters"]["context-v2"]["metrics"]["transitions"] == 0, missing_context_result
missing_context_v2 = json.loads(v2.read_text(encoding="utf-8"))
assert missing_context_v2["states"]["context-bjarki"][0]["state"] == preserved_context, missing_context_v2
missing_ai_os = ai_os.read_text(encoding="utf-8")
assert 'sm_context_coverage: "unavailable"' in missing_ai_os, missing_ai_os
assert "Coverage: **unavailable**" in missing_ai_os, missing_ai_os
assert "Retained profile evidence: development" in missing_ai_os, missing_ai_os
assert "Retained active-project evidence: demo" in missing_ai_os, missing_ai_os

# Invalid/private Context is an honest degraded source, not removal authority.
context.write_text(original_context, encoding="utf-8")
private_context = json.loads(original_context)
private_context["workspace"]["token"] = "must-not-persist"
context.write_text(json.dumps(private_context), encoding="utf-8")

degraded_context_base = [*base[:-1], "2026-09-21T20:01:20Z"]
degraded_context_result = json.loads(subprocess.check_output(degraded_context_base, text=True))
assert degraded_context_result["overall_status"] == "healthy", degraded_context_result
for adapter in ("compatibility-v1", "core-v2", "developer-v2", "toolchain-v2", "local-ai-v2", "snapshot-v2"):
    assert degraded_context_result["adapters"][adapter]["status"] == "healthy", (adapter, degraded_context_result)
assert degraded_context_result["adapters"]["context-v2"]["status"] == "healthy", degraded_context_result
assert degraded_context_result["adapters"]["context-v2"]["metrics"]["coverage_status"] == "degraded", degraded_context_result
assert degraded_context_result["adapters"]["context-v2"]["metrics"]["reason_code"] == "context-snapshot-private-field", degraded_context_result
assert degraded_context_result["adapters"]["context-v2"]["metrics"]["baselines"] == 0, degraded_context_result
assert degraded_context_result["adapters"]["context-v2"]["metrics"]["transitions"] == 0, degraded_context_result
degraded_context_v2 = json.loads(v2.read_text(encoding="utf-8"))
degraded_ai_os = ai_os.read_text(encoding="utf-8")
assert 'sm_context_coverage: "degraded"' in degraded_ai_os, degraded_ai_os
assert "Coverage: **degraded**" in degraded_ai_os, degraded_ai_os
assert "must-not-persist" not in degraded_ai_os, degraded_ai_os
assert degraded_context_v2["states"]["context-bjarki"][0]["state"] == preserved_context, degraded_context_v2
assert "must-not-persist" not in json.dumps(degraded_context_v2, sort_keys=True), degraded_context_v2

context.write_text(original_context, encoding="utf-8")
context_payload = json.loads(context.read_text(encoding="utf-8"))
context_payload["context_id"] = "ctx-verifier-next"
context_payload["generated_at"] = "2026-09-21T20:02:00Z"
context_payload["activity"]["name"] = "Renamed Development"
context_payload["activity"]["profile_id"] = "personal"
context_payload["workspace"]["profile_id"] = "personal"
context_payload["evidence"]["project_detection"]["last_updated"] = "2026-09-21T20:02:00Z"
context.write_text(json.dumps(context_payload), encoding="utf-8")

changed_base = [*base[:-1], "2026-09-21T20:02:00Z"]
changed_result = json.loads(subprocess.check_output(changed_base, text=True))
assert changed_result["overall_status"] == "healthy", changed_result
assert changed_result["adapters"]["context-v2"]["status"] == "healthy", changed_result
assert changed_result["adapters"]["context-v2"]["metrics"]["baselines"] == 0, changed_result
assert changed_result["adapters"]["context-v2"]["metrics"]["transitions"] == 1, changed_result

changed_v2 = json.loads(v2.read_text(encoding="utf-8"))
changed_context = changed_v2["states"]["context-bjarki"][0]["state"]
assert changed_context["profile"]["profile_id"] == "personal", changed_context
changed_serialized = json.dumps(changed_context, sort_keys=True)
assert "Renamed Development" not in changed_serialized, changed_serialized
assert "/sensitive/context/project" not in changed_serialized, changed_serialized

subprocess.check_call(
    [
        str(binary),
        "systemd-install",
        "--executable",
        str(binary),
        "--unit-dir",
        str(unit_dir),
        "--interval-minutes",
        "15",
    ]
)
scan_unit = (unit_dir / "logiclab-statememory-scan.service").read_text(encoding="utf-8")
scan_exec = next(
    line.strip()
    for line in scan_unit.splitlines()
    if line.strip().startswith("ExecStart=")
)
assert scan_exec.endswith(" reconcile"), scan_exec
assert not scan_exec.endswith(" scan"), scan_exec
print(
    "reconcile",
    result["overall_status"],
    "v1",
    v1.name,
    "v2",
    v2.name,
    "periodic-unit-command",
    "reconcile",
)
PY

  run_step "Project views periodic scan integration" \
    python3 - "$BIN" "$TMP/project-views" <<'PY'
import json
import subprocess
import sys
from pathlib import Path

binary = Path(sys.argv[1])
root = Path(sys.argv[2])
projects = root / "Projects"
project = projects / "demo"
generated = root / "Generated"
database = root / "state" / "statememory.db"
metadata = root / "projects.json"

project.mkdir(parents=True)
(project / "Cargo.toml").write_text(
    "[package]\nname='demo'\nversion='0.1.0'\n",
    encoding="utf-8",
)
metadata.write_text(
    json.dumps(
        {
            "schema_version": 1,
            "projects": {
                "demo": {
                    "category": "Development / Tools",
                    "status": "active",
                }
            },
        }
    ),
    encoding="utf-8",
)

def scan(observed_at):
    return json.loads(
        subprocess.check_output(
            [
                str(binary),
                "scan",
                "--database",
                str(database),
                "--projects-root",
                str(projects),
                "--generated-root",
                str(generated),
                "--project-metadata",
                str(metadata),
                "--observed-at",
                observed_at,
            ],
            text=True,
        )
    )

first = scan("2026-09-20T20:20:00Z")
assert first["generated_files"] == first["runtimes"] + 19, first
dashboard = generated / "Projects" / "Dashboard.md"
category = generated / "Projects" / "Categories" / "Development - Tools.md"
detail = generated / "Projects" / "Details" / "demo.md"
for path in (dashboard, category, detail):
    assert path.exists(), path

dashboard_text = dashboard.read_text(encoding="utf-8")
detail_text = detail.read_text(encoding="utf-8")
assert "Development / Tools" in dashboard_text
assert "active" in dashboard_text
assert "> Category: **Development / Tools**" in detail_text
assert "> Status: **active**" in detail_text

projects.rename(root / "Projects.offline")
degraded = scan("2026-09-20T20:30:00Z")
assert degraded["generated_files"] == degraded["runtimes"] + 17, degraded
assert degraded["coverage"]["projects"]["complete"] is False
assert degraded["coverage"]["projects"]["status"] == "root-unavailable"
assert detail.read_text(encoding="utf-8") == detail_text
assert dashboard.exists()
assert category.exists()
degraded_dashboard = dashboard.read_text(encoding="utf-8")
assert "| — | — | — | — | — | — |" in degraded_dashboard
assert "Development / Tools" not in degraded_dashboard

print(
    "generated",
    first["generated_files"],
    "degraded preservation",
    degraded["coverage"]["projects"]["status"],
)
PY

  run_step "Base project views without metadata" \
    python3 - "$BIN" "$TMP/base-project-views" <<'PY'
import json
import subprocess
import sys
from pathlib import Path

binary = Path(sys.argv[1])
root = Path(sys.argv[2])
projects = root / "Projects"
project = projects / "demo"
generated = root / "Generated"
database = root / "state" / "statememory.db"
metadata = root / "missing-projects.json"

project.mkdir(parents=True)
(project / "Cargo.toml").write_text(
    "[package]\nname='demo'\nversion='0.1.0'\n",
    encoding="utf-8",
)

result = json.loads(
    subprocess.check_output(
        [
            str(binary),
            "scan",
            "--database",
            str(database),
            "--projects-root",
            str(projects),
            "--generated-root",
            str(generated),
            "--project-metadata",
            str(metadata),
            "--observed-at",
            "2026-09-20T20:22:00Z",
        ],
        text=True,
    )
)

dashboard = generated / "Projects" / "Dashboard.md"
detail = generated / "Projects" / "Details" / "demo.md"

assert not metadata.exists(), metadata
assert dashboard.exists(), dashboard
assert detail.exists(), detail
assert result["generated_files"] == result["runtimes"] + 18, result

dashboard_text = dashboard.read_text(encoding="utf-8")
detail_text = detail.read_text(encoding="utf-8")
assert "| Project | Type | Git | Branch | Commit | Worktree |" in dashboard_text
assert "Categories and statuses" not in dashboard_text
assert "> [!summary] Current state" in detail_text
assert "> Category:" not in detail_text
assert "> Status:" not in detail_text

print(
    "projects",
    result["projects"],
    "runtimes",
    result["runtimes"],
    "generated",
    result["generated_files"],
)
PY

  run_step "Runtime views periodic scan integration" \
    python3 - "$BIN" "$TMP/runtime-views" <<'PY'
import json
import subprocess
import sys
from pathlib import Path

binary = Path(sys.argv[1])
root = Path(sys.argv[2])
projects = root / "Projects"
generated = root / "Generated"
database = root / "state" / "statememory.db"
metadata = root / "missing-projects.json"
config = root / "config.json"
stale = generated / "Systems" / "Runtimes" / "stale-runtime.md"

projects.mkdir(parents=True)
config.write_text(
    json.dumps(
        {
            "profiles": ["core", "developer", "gaming", "ai", "personal-desktop"],
            "first_run_notice_acknowledged": True,
            "consented_profiles": ["core", "developer", "gaming", "ai", "personal-desktop"],
            "provenance": {
                "runtime_managers": {
                    "nvm": {"enabled": False},
                    "uv": {"enabled": False},
                    "rustup": {"enabled": False},
                },
                "project_environments": {"enabled": False},
                "project_descriptors": False,
            }
        }
    ),
    encoding="utf-8",
)
stale.parent.mkdir(parents=True)
stale.write_text(
    "preserve until System Provenance has authoritative cleanup coverage",
    encoding="utf-8",
)

result = json.loads(
    subprocess.check_output(
        [
            str(binary),
            "scan",
            "--config",
            str(config),
            "--database",
            str(database),
            "--projects-root",
            str(projects),
            "--generated-root",
            str(generated),
            "--project-metadata",
            str(metadata),
            "--observed-at",
            "2026-09-20T20:25:00Z",
        ],
        text=True,
    )
)

workstation = generated / "Systems" / "Kubuntu Workstation.md"
runtime_dir = generated / "Systems" / "Runtimes"
details = [path for path in runtime_dir.glob("*.md") if path.name != stale.name]

assert not metadata.exists(), metadata
assert workstation.exists(), workstation
assert result["generated_files"] == result["runtimes"] + 17, result
assert len(details) == result["runtimes"], (len(details), result["runtimes"])
assert stale.exists(), stale

text = workstation.read_text(encoding="utf-8")
assert "# 🖥 Kubuntu Workstation" in text
assert "## Development runtimes" in text

print(
    "runtimes",
    result["runtimes"],
    "generated",
    result["generated_files"],
    "stale-preserved",
    stale.exists(),
)
PY

  run_step "Daily Today and dated view integration" \
    python3 - "$BIN" "$TMP/daily-views" <<'PY'
import json
import subprocess
import sys
from pathlib import Path

binary = Path(sys.argv[1])
root = Path(sys.argv[2])
projects = root / "Projects"
generated = root / "Generated"
database = root / "state" / "statememory.db"
metadata = root / "missing-projects.json"
config = root / "config.json"

projects.mkdir(parents=True)
config.write_text(
    json.dumps(
        {
            "profiles": ["core", "developer", "gaming", "ai", "personal-desktop"],
            "first_run_notice_acknowledged": True,
            "consented_profiles": ["core", "developer", "gaming", "ai", "personal-desktop"],
            "provenance": {
                "runtime_managers": {
                    "nvm": {"enabled": False},
                    "uv": {"enabled": False},
                    "rustup": {"enabled": False},
                },
                "project_environments": {"enabled": False},
                "project_descriptors": False,
            }
        }
    ),
    encoding="utf-8",
)

subprocess.check_call(
    [
        str(binary),
        "scan",
        "--config",
        str(config),
        "--database",
        str(database),
        "--projects-root",
        str(projects),
        "--generated-root",
        str(generated),
        "--project-metadata",
        str(metadata),
        "--observed-at",
        "2026-09-20T20:40:00-04:00",
    ]
)

today = generated / "Daily" / "Today.md"
dated = generated / "Daily" / "2026-09-20.md"
assert today.exists(), today
assert dated.exists(), dated
today_text = today.read_text(encoding="utf-8")
dated_text = dated.read_text(encoding="utf-8")
assert today_text == dated_text
assert "# 🗓 Sunday, September 20, 2026" in today_text
assert "## Recent activity" in today_text
assert "## Active work" in today_text
assert "Reconstructed setup activity" in today_text
assert "Last scan: `2026-09-20T20:40:00-04:00`" in today_text
print("daily views identical", today == today, "bytes", len(today_text.encode("utf-8")))
PY

  run_step "Setup History generated view integration" \
    python3 - "$TMP/daily-views/Generated/Systems/Setup History.md" <<'PY'
import sys
from pathlib import Path

path = Path(sys.argv[1])
assert path.exists(), path
text = path.read_text(encoding="utf-8")
assert "# 🧾 Setup History" in text
assert "Reconstructed events: **0**" in text
assert "- Installed: **0**" in text
assert "- Upgraded: **0**" in text
assert "- Removed: **0**" in text
assert "- Purged: **0**" in text
assert "No package-history events are currently available." in text
print("setup history bytes", len(text.encode("utf-8")))
PY

  run_step "System Provenance generated view integration" \
    python3 - "$BIN" "$TMP/system-provenance" <<'PY'
import json
import os
import shutil
import subprocess
import sys
from pathlib import Path

binary = Path(sys.argv[1])
root = Path(sys.argv[2])
projects = root / "Projects"
generated = root / "Generated"
database = root / "state" / "statememory.db"
metadata = root / "missing-projects.json"
config = root / "config.json"
fake_bin = root / "bin"

(projects / "stale").mkdir(parents=True)
(projects / "stale" / "Cargo.toml").write_text("[package]\nname='stale'\n", encoding="utf-8")
fake_bin.mkdir(parents=True)
fake_python = fake_bin / "python3"
fake_python.write_text("#!/bin/sh\necho 'Python 3.13.9'\n", encoding="utf-8")
fake_python.chmod(0o755)

config.write_text(
    json.dumps(
        {
            "profiles": ["core", "developer", "gaming", "ai", "personal-desktop"],
            "first_run_notice_acknowledged": True,
            "consented_profiles": ["core", "developer", "gaming", "ai", "personal-desktop"],
            "provenance": {
                "runtime_managers": {
                    "nvm": {"enabled": False},
                    "uv": {"enabled": False},
                    "rustup": {"enabled": False},
                },
                "project_environments": {"enabled": False},
                "project_descriptors": False,
            }
        }
    ),
    encoding="utf-8",
)

env = os.environ.copy()
env["PATH"] = str(fake_bin)

subprocess.check_call(
    [
        str(binary),
        "scan",
        "--config",
        str(config),
        "--database",
        str(database),
        "--projects-root",
        str(projects),
        "--generated-root",
        str(generated),
        "--project-metadata",
        str(metadata),
        "--observed-at",
        "2026-09-20T20:40:00-04:00",
    ],
    env=env,
)

stale_project = generated / "Projects" / "Details" / "stale.md"
stale_runtime = generated / "Systems" / "Runtimes" / "python3.md"
assert stale_project.exists(), stale_project
assert stale_runtime.exists(), stale_runtime

shutil.rmtree(projects / "stale")
fake_python.unlink()

unmanifested_human = generated / "Projects" / "Details" / "human-note.md"
unmanifested_human.write_text("---\nsm_generated: true\n---\nstale project\n", encoding="utf-8")

subprocess.check_call(
    [
        str(binary),
        "scan",
        "--config",
        str(config),
        "--database",
        str(database),
        "--projects-root",
        str(projects),
        "--generated-root",
        str(generated),
        "--project-metadata",
        str(metadata),
        "--observed-at",
        "2026-09-20T20:41:00-04:00",
    ],
    env=env,
)

provenance = generated / "Systems" / "System Provenance.md"
assert provenance.exists(), provenance
text = provenance.read_text(encoding="utf-8")
assert "# 🧬 System Provenance" in text
assert "| projects | yes | ok |" in text
assert "| nvm | yes | disabled |" in text
assert not stale_project.exists(), stale_project
assert stale_runtime.exists(), stale_runtime
assert unmanifested_human.exists(), unmanifested_human
print(
    "project cleanup authoritative",
    not stale_project.exists(),
    "runtime preserved",
    stale_runtime.exists(),
    "unmanifested preserved",
    unmanifested_human.exists(),
)
PY

  run_step "BEAR generated views integration" \
    python3 - "$BIN" "$TMP/bear-views" <<'PY'
import json
import sqlite3
import subprocess
import sys
from pathlib import Path

binary = Path(sys.argv[1])
root = Path(sys.argv[2])
projects = root / "Projects"
generated = root / "Generated"
database = root / "state" / "statememory.db"
metadata = root / "missing-projects.json"
config = root / "config.json"

projects.mkdir(parents=True)
config.write_text(
    json.dumps(
        {
            "profiles": ["core", "developer", "gaming", "ai", "personal-desktop"],
            "first_run_notice_acknowledged": True,
            "consented_profiles": ["core", "developer", "gaming", "ai", "personal-desktop"],
            "provenance": {
                "runtime_managers": {
                    "nvm": {"enabled": False},
                    "uv": {"enabled": False},
                    "rustup": {"enabled": False},
                },
                "project_environments": {"enabled": False},
                "project_descriptors": False,
            }
        }
    ),
    encoding="utf-8",
)

def scan(observed_at):
    return json.loads(
        subprocess.check_output(
            [
                str(binary),
                "scan",
                "--config",
                str(config),
                "--database",
                str(database),
                "--projects-root",
                str(projects),
                "--generated-root",
                str(generated),
                "--project-metadata",
                str(metadata),
                "--observed-at",
                observed_at,
            ],
            text=True,
        )
    )

first = scan("2026-09-20T20:42:00-04:00")
assert first["generated_files"] == first["runtimes"] + 17, first

connection = sqlite3.connect(database)
connection.execute(
    """
    INSERT INTO events (
        occurred_at, recorded_at, event_type, category, subject,
        source, observation_type, confidence, before_state, after_state,
        details, event_key, source_event_id
    ) VALUES (?, ?, ?, ?, ?, 'bear', 'reported', 'direct', NULL, NULL, ?, ?, ?)
    """,
    (
        "2026-09-20T20:42:30-04:00",
        "2026-09-20T20:42:30-04:00",
        "profile.activated",
        "operating-profile",
        "BEAR",
        json.dumps({"profile": "performance", "activation": "manual"}, separators=(",", ":")),
        "verify-bear-profile",
        "verify-bear-profile",
    ),
)
connection.commit()
connection.close()

second = scan("2026-09-20T20:43:00-04:00")
assert second["generated_files"] == second["runtimes"] + 17, second

expected = [
    generated / "Dashboard.md",
    generated / "Systems" / "BEAR Runtime.md",
    generated / "Systems" / "Resource Authority.md",
    generated / "Systems" / "Performance Baselines.md",
    generated / "Provenance" / "Timeline.md",
    generated / "Provenance" / "Recent Changes.md",
    generated / "Provenance" / "BEAR Events.md",
    generated / "Provenance" / "Configuration Changes.md",
]
for path in expected:
    assert path.exists(), path

runtime_text = (generated / "Systems" / "BEAR Runtime.md").read_text(encoding="utf-8")
events_text = (generated / "Provenance" / "BEAR Events.md").read_text(encoding="utf-8")
assert "performance" in runtime_text
assert "profile.activated" in events_text
assert "\"details\"" not in events_text
print("bear pages", len(expected), "generated", second["generated_files"])
PY

  run_step "Generated view human-owned path safety" \
    python3 - "$BIN" "$TMP/generated-path-safety" <<'PY'
import hashlib
import json
import subprocess
import sys
from pathlib import Path

binary = Path(sys.argv[1])
root = Path(sys.argv[2])
vault = root / "Vault"
generated = vault / "Generated"
projects = root / "Projects"
database = root / "state" / "statememory.db"
metadata = root / "missing-projects.json"
config = root / "config.json"

projects.mkdir(parents=True)
config.write_text(
    json.dumps(
        {
            "profiles": ["core", "developer", "gaming", "ai", "personal-desktop"],
            "first_run_notice_acknowledged": True,
            "consented_profiles": ["core", "developer", "gaming", "ai", "personal-desktop"],
            "provenance": {
                "runtime_managers": {
                    "nvm": {"enabled": False},
                    "uv": {"enabled": False},
                    "rustup": {"enabled": False},
                },
                "project_environments": {"enabled": False},
                "project_descriptors": False,
            }
        }
    ),
    encoding="utf-8",
)

human_files = {
    vault / "Home.md": b"human home\n",
    vault / ".obsidian" / "graph.json": b'{"human":true}\n',
    vault / "Ideas" / "idea.md": b"human idea\n",
    vault / "Research" / "note.md": b"human research\n",
}
for path, content in human_files.items():
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_bytes(content)

before = {
    path: hashlib.sha256(path.read_bytes()).hexdigest()
    for path in human_files
}

subprocess.check_call(
    [
        str(binary),
        "scan",
        "--config",
        str(config),
        "--database",
        str(database),
        "--projects-root",
        str(projects),
        "--generated-root",
        str(generated),
        "--project-metadata",
        str(metadata),
        "--observed-at",
        "2026-09-20T20:45:00-04:00",
    ]
)

after = {
    path: hashlib.sha256(path.read_bytes()).hexdigest()
    for path in human_files
}
assert before == after, (before, after)
assert generated.is_dir(), generated
print("human files unchanged", len(human_files))
PY

  run_step "Semantic Obsidian generated projection integration" \
    python3 - "$TMP/generated-path-safety/Vault/Generated" <<'PY'
import sys
from pathlib import Path

generated = Path(sys.argv[1])
dashboard = generated / "Projects" / "Dashboard.md"
base = generated / "Views" / "StateMemory.base"

dashboard_text = dashboard.read_text(encoding="utf-8")
assert dashboard_text.startswith("---\n"), dashboard_text[:80]
assert 'sm_schema: "statememory.obsidian.v1"' in dashboard_text
assert "sm_generated: true" in dashboard_text
assert 'sm_type: "project-dashboard"' in dashboard_text

base_text = base.read_text(encoding="utf-8")
assert 'sm_schema == "statememory.obsidian.v1"' in base_text
assert 'sm_generated == true' in base_text
assert 'name: "Projects"' in base_text
assert 'name: "Runtimes"' in base_text
assert 'name: "Systems"' in base_text
assert 'name: "Daily"' in base_text

print("semantic frontmatter and StateMemory.base verified")
PY

  # Frozen Python intentionally retains the pre-03B-03 active-PATH semantics.
  # Compare unchanged presentation/protocol contracts on one synthetic runtime,
  # rather than comparing corrected native discovery against live owner PATH.
  # All equality assertions below remain unchanged; F06 tests cover the changed
  # native inactive/failure behavior separately.
  mkdir -p "$TMP/parity-home" "$TMP/parity-bin"
  printf '#!/bin/sh\nprintf "Python 3.12.0\\n"\n' >"$TMP/parity-bin/python3"
  chmod 700 "$TMP/parity-bin/python3"
  ln -s "$(command -v git)" "$TMP/parity-bin/git"
  parity_env() {
    local executable
    executable="$(command -v "$1")"
    shift
    env HOME="$TMP/parity-home" PATH="$TMP/parity-bin" "$executable" "$@"
  }

  run_step "Python V1 Rust V2 presentation parity" \
    parity_env env PYTHONPATH="$ROOT/src" "$(command -v python3)" "$ROOT/v2/tools/presentation_compare.py" \
      --v2-binary "$BIN" \
      --workspace "$TMP/presentation-parity"

  SNAP="$TMP/scan/state/export/current-v1.json"
  if [[ -f "$SNAP" ]]; then
    run_step "snapshot V1 protocol validation" \
      env PYTHONPATH="$ROOT/src" python3 -c \
      'import json,sys; from statememory.protocol import validate_snapshot; p=json.load(open(sys.argv[1], encoding="utf-8")); validate_snapshot(p); print("revision", p["revision"])' \
      "$SNAP" || true
  else
    skip_step "snapshot V1 protocol validation" "scan did not produce current-v1.json"
  fi

  run_step "Developer preview smoke" \
    "$BIN" developer-preview \
    --database "$TMP/scan/state/statememory.db" || true

  run_step "Developer scan dry-run isolation" \
    "$BIN" developer-scan \
    --database "$TMP/scan/state/statememory.db" \
    --observed-at "2026-09-20T20:20:00Z" \
    --dry-run || true

  run_step "Developer dry-run leaves V2 namespace absent" \
    python3 - "$TMP/scan/state/statememory.db" <<'PY'
import sqlite3
import sys
from pathlib import Path

database = Path(sys.argv[1])
connection = sqlite3.connect(database)
has_v2 = connection.execute(
    "select exists(select 1 from sqlite_master where type='table' and name='v2_schema_version')"
).fetchone()[0]
assert not has_v2
print("developer preview/dry-run left V2 namespace absent")
PY

  run_step "Invalid project checkpoint leaves V2 namespace absent" \
    python3 - "$BIN" "$TMP/scan/state/statememory.db" <<'PY'
import sqlite3
import subprocess
import sys
from pathlib import Path

binary = Path(sys.argv[1])
database = Path(sys.argv[2])

result = subprocess.run(
    [
        str(binary),
        "project-checkpoint",
        "--database",
        str(database),
        "--project",
        "missing-project",
        "--success-source",
        "explicit-user",
        "--observed-at",
        "2026-09-20T20:20:30Z",
    ],
    stdout=subprocess.PIPE,
    stderr=subprocess.PIPE,
    text=True,
)
assert result.returncode != 0

connection = sqlite3.connect(database)
for table in [
    "v2_schema_version",
    "v2_events",
    "v2_states",
    "v2_collector_coverage",
    "v2_checkpoints",
]:
    exists = connection.execute(
        "select exists(select 1 from sqlite_master where type='table' and name=?)",
        (table,),
    ).fetchone()[0]
    assert not exists, table
connection.close()

print("missing project rejected without V2 initialization")
PY

  run_step "Developer scan preserves V1 and publishes V2 profile" \
    python3 - "$BIN" "$TMP/scan/state/statememory.db" <<'PY'
import hashlib
import json
import sqlite3
import subprocess
import sys
from pathlib import Path

binary = Path(sys.argv[1])
database = Path(sys.argv[2])
v1_snapshot = database.parent / "export" / "current-v1.json"
before_hash = hashlib.sha256(v1_snapshot.read_bytes()).hexdigest()
connection = sqlite3.connect(database)
before_revision = connection.execute("select coalesce(max(id),0) from events").fetchone()[0]
connection.close()

payload = json.loads(
    subprocess.check_output(
        [
            str(binary),
            "developer-scan",
            "--database",
            str(database),
            "--observed-at",
            "2026-09-20T20:21:00Z",
        ],
        text=True,
    )
)
assert payload["persisted"] is True
assert payload["profile"] == "developer"

after_hash = hashlib.sha256(v1_snapshot.read_bytes()).hexdigest()
connection = sqlite3.connect(database)
after_revision = connection.execute("select coalesce(max(id),0) from events").fetchone()[0]
v2_schema = connection.execute("select version from v2_schema_version").fetchone()[0]
developer_states = connection.execute(
    "select count(*) from v2_states where state_type='developer-descriptors'"
).fetchone()[0]
connection.close()

snapshot = json.loads((database.parent / "export" / "current-v2.json").read_text(encoding="utf-8"))
assert before_hash == after_hash
assert before_revision == after_revision
assert v2_schema == 4
assert developer_states > 0
assert snapshot["profiles"] == ["core", "developer"]
serialized = json.dumps(snapshot)
assert "this-content-must-never-be-published" not in serialized
print("developer states", developer_states, "v1 revision", before_revision, "preserved")
PY

  run_step "Developer project coverage gates authoritative removals" \
    python3 - "$BIN" "$TMP/scan/state/statememory.db" "$TMP/developer-coverage/state/statememory.db" <<'PY'
import json
import shutil
import sqlite3
import subprocess
import sys
from pathlib import Path

binary = Path(sys.argv[1])
source_database = Path(sys.argv[2])
database = Path(sys.argv[3])
database.parent.mkdir(parents=True, exist_ok=True)
shutil.copy2(source_database, database)

connection = sqlite3.connect(database)
initial = connection.execute(
    "select count(*) from v2_states where state_type='developer-descriptors'"
).fetchone()[0]
assert initial > 0
connection.execute("delete from observed_states where state_type='project'")
connection.execute(
    """
    update collector_coverage
    set coverage_status='degraded', reason_code='projects-root-partial'
    where collector_id='projects'
    """
)
connection.commit()
connection.close()

degraded = json.loads(
    subprocess.check_output(
        [
            str(binary),
            "developer-scan",
            "--database",
            str(database),
            "--observed-at",
            "2026-09-20T20:21:30Z",
        ],
        text=True,
    )
)
assert degraded["persisted"] is True

connection = sqlite3.connect(database)
preserved = connection.execute(
    "select count(*) from v2_states where state_type='developer-descriptors'"
).fetchone()[0]
degraded_coverage = connection.execute(
    """
    select coverage_status, reason_code
    from v2_collector_coverage
    where collector_id='developer-descriptors'
    """
).fetchone()
removed_events = connection.execute(
    "select count(*) from v2_events where event_type='developer_state_removed'"
).fetchone()[0]
assert preserved == initial
assert degraded_coverage == ("degraded", "projects-root-partial")
assert removed_events == 0

connection.execute(
    """
    update collector_coverage
    set coverage_status='healthy', reason_code=null,
        last_success_at='2026-09-20T20:21:35Z'
    where collector_id='projects'
    """
)
connection.commit()
connection.close()

healthy = json.loads(
    subprocess.check_output(
        [
            str(binary),
            "developer-scan",
            "--database",
            str(database),
            "--observed-at",
            "2026-09-20T20:21:40Z",
        ],
        text=True,
    )
)
assert healthy["persisted"] is True

connection = sqlite3.connect(database)
remaining = connection.execute(
    "select count(*) from v2_states where state_type='developer-descriptors'"
).fetchone()[0]
removed_events = connection.execute(
    "select count(*) from v2_events where event_type='developer_state_removed'"
).fetchone()[0]
healthy_coverage = connection.execute(
    """
    select coverage_status, reason_code
    from v2_collector_coverage
    where collector_id='developer-descriptors'
    """
).fetchone()
connection.close()

assert remaining == 0
assert removed_events == initial
assert healthy_coverage == ("healthy", None)
print("degraded project coverage preserved", initial, "Developer states; healthy empty removed them")
PY

  run_step "Computer Map v0.1 read-only projection" \
    python3 - "$BIN" "$TMP/scan/state/statememory.db" "$TMP/computer-map/state/statememory.db" <<'PY'
import json
import shutil
import sqlite3
import subprocess
import sys
from pathlib import Path

binary = Path(sys.argv[1])
source_database = Path(sys.argv[2])
database = Path(sys.argv[3])
database.parent.mkdir(parents=True, exist_ok=True)
shutil.copy2(source_database, database)

subprocess.check_call(
    [
        str(binary),
        "core-scan",
        "--database",
        str(database),
        "--observed-at",
        "2026-09-20T20:21:50Z",
    ],
    stdout=subprocess.DEVNULL,
)

connection = sqlite3.connect(database)
before_v1 = connection.execute("select coalesce(max(id),0) from events").fetchone()[0]
before_v2 = connection.execute("select coalesce(max(id),0) from v2_events").fetchone()[0]
connection.close()

payload = json.loads(
    subprocess.check_output(
        [str(binary), "computer-map", "--database", str(database)],
        text=True,
    )
)

assert payload["protocol"] == "logiclab-statememory-computer-map"
assert payload["schema_version"] == 1
assert payload["authority"] == "observation-only"
assert "database" not in payload

domains = payload["domains"]
assert set(domains) == {"core", "desktop", "artifacts", "development", "gaming", "ai"}

assert domains["core"]["implemented"] is True
assert domains["core"]["coverage_status"] in {"healthy", "degraded"}
assert "core-os" in domains["core"]["collections"]

assert domains["development"]["implemented"] is True
assert domains["development"]["coverage_status"] in {"healthy", "degraded"}
assert "v1-project" in domains["development"]["collections"]
assert "developer-descriptors" in domains["development"]["collections"]

for name in ["desktop", "artifacts", "gaming"]:
    assert domains[name]["implemented"] is False
    assert domains[name]["coverage_status"] == "unavailable"
    assert domains[name]["reason_code"] == "adapter-not-implemented"
    assert domains[name]["collections"] == {}

assert domains["ai"]["implemented"] is True
assert domains["ai"]["coverage_status"] == "unavailable"
assert domains["ai"]["reason_code"] is None
assert domains["ai"]["collections"] == {}

connection = sqlite3.connect(database)
after_v1 = connection.execute("select coalesce(max(id),0) from events").fetchone()[0]
after_v2 = connection.execute("select coalesce(max(id),0) from v2_events").fetchone()[0]
connection.close()

assert before_v1 == after_v1
assert before_v2 == after_v2
print("computer map projected Core + Development + bounded AI domain without mutation")
PY

  run_step "Project checkpoint record latest idempotency" \
    python3 - "$BIN" "$TMP/scan/state/statememory.db" <<'PY'
import json
import sqlite3
import subprocess
import sys
from pathlib import Path

binary = Path(sys.argv[1])
database = Path(sys.argv[2])
args = [
    str(binary),
    "project-checkpoint",
    "--database",
    str(database),
    "--project",
    "demo",
    "--success-source",
    "build-and-tests-passed",
    "--observed-at",
    "2026-09-20T20:22:00Z",
]
first = json.loads(subprocess.check_output(args, text=True))
second = json.loads(subprocess.check_output(args, text=True))
assert first["checkpoint"]["checkpoint_id"] == second["checkpoint"]["checkpoint_id"]
assert first["checkpoint"]["status"] == "known_good"
assert first["checkpoint"]["success_source"] == "build-and-tests-passed"

latest = json.loads(
    subprocess.check_output(
        [
            str(binary),
            "project-checkpoint",
            "--database",
            str(database),
            "--project",
            "demo",
            "--latest",
        ],
        text=True,
    )
)
assert latest["latest"]["checkpoint_id"] == first["checkpoint"]["checkpoint_id"]

connection = sqlite3.connect(database)
checkpoint_count = connection.execute(
    "select count(*) from v2_checkpoints where checkpoint_type='project' and subject='demo'"
).fetchone()[0]
event_count = connection.execute(
    "select count(*) from v2_events where event_type='project_checkpoint_recorded' and subject='demo'"
).fetchone()[0]
evidence_json = connection.execute(
    "select evidence_json from v2_checkpoints where checkpoint_id=?",
    (first["checkpoint"]["checkpoint_id"],),
).fetchone()[0]
connection.close()

assert checkpoint_count == 1
assert event_count == 1
assert "/tmp/" not in evidence_json
assert "Dockerfile" not in evidence_json
assert "this-content-must-never-be-published" not in evidence_json
evidence = json.loads(evidence_json)
assert "project_state_hash" in evidence
assert "runtime_evidence" in evidence

clean_diff = json.loads(
    subprocess.check_output(
        [
            str(binary),
            "project-checkpoint",
            "--database",
            str(database),
            "--project",
            "demo",
            "--diff-latest",
        ],
        text=True,
    )
)
assert clean_diff["diff"]["changed"] is False
assert clean_diff["diff"]["causation"] == "not-inferred"
print("checkpoint", first["checkpoint"]["checkpoint_id"], "idempotent and privacy-bounded")
PY

  run_step "Project checkpoint detects later descriptor change" \
    python3 - "$BIN" "$TMP/scan/state/statememory.db" "$TMP/Projects" "$TMP/scan/Generated" <<'PY'
import json
import subprocess
import sys
from pathlib import Path

binary = Path(sys.argv[1])
database = Path(sys.argv[2])
projects = Path(sys.argv[3])
generated = Path(sys.argv[4])

cargo = projects / "demo" / "Cargo.toml"
cargo.write_text(
    '[package]\nname = "demo"\nversion = "0.2.0"\nedition = "2021"\n',
    encoding="utf-8",
)

subprocess.run(
    [
        str(binary),
        "scan",
        "--database",
        str(database),
        "--projects-root",
        str(projects),
        "--generated-root",
        str(generated),
        "--observed-at",
        "2026-09-20T20:23:00Z",
    ],
    check=True,
    stdout=subprocess.PIPE,
    stderr=subprocess.PIPE,
    text=True,
)

diff = json.loads(
    subprocess.check_output(
        [
            str(binary),
            "project-checkpoint",
            "--database",
            str(database),
            "--project",
            "demo",
            "--diff-latest",
        ],
        text=True,
    )
)
assert diff["diff"]["changed"] is True
assert diff["diff"]["project_environment_changed"] is True
assert diff["diff"]["causation"] == "not-inferred"
print("checkpoint diff detected descriptor-state change without causal claim")
PY

  run_step "Project diagnose merges V1 and V2 candidate timeline" \
    python3 - "$BIN" "$TMP/scan/state/statememory.db" "$TMP/Projects" <<'PY'
import json
import subprocess
import sys
from pathlib import Path

binary = Path(sys.argv[1])
database = Path(sys.argv[2])
projects = Path(sys.argv[3])

dockerfile = projects / "demo" / "Dockerfile"
dockerfile.write_text(
    "FROM rust:1.94\nRUN echo newer-content-must-never-be-published\n",
    encoding="utf-8",
)

subprocess.run(
    [
        str(binary),
        "developer-scan",
        "--database",
        str(database),
        "--observed-at",
        "2026-09-20T20:24:00Z",
    ],
    check=True,
    stdout=subprocess.PIPE,
    stderr=subprocess.PIPE,
    text=True,
)

diagnostic = json.loads(
    subprocess.check_output(
        [
            str(binary),
            "project-diagnose",
            "--database",
            str(database),
            "--project",
            "demo",
            "--limit",
            "32",
        ],
        text=True,
    )
)["diagnostic"]

assert diagnostic is not None
assert diagnostic["changed_since_known_good"] is True
assert diagnostic["causation"] == "not-inferred"
assert diagnostic["timeline_truncated"] is False
candidates = diagnostic["candidate_changes"]
assert candidates
assert all(item["event_id"] > 0 for item in candidates)
assert all(item["relation"] == "observed-after-known-good" for item in candidates)
assert {item["source_stream"] for item in candidates} >= {"v1", "v2"}
timestamps = [item["occurred_at"] for item in candidates]
assert timestamps == sorted(timestamps), timestamps

serialized = json.dumps(diagnostic)
assert "newer-content-must-never-be-published" not in serialized
assert str(projects) not in serialized
assert '"causation": "not-inferred"' in serialized

groups = diagnostic["grouped_changes"]
assert groups
assert all(group["interpretation"] == "candidate-change-group" for group in groups)
assert all(group["causation"] == "not-inferred" for group in groups)
assert all("event_refs" in group for group in groups)
group_ids = {group["group_id"] for group in groups}
assert "build-dependency-inputs" in group_ids
for forbidden in ["score", "probability", "likelihood", "likely", "ranking", "rank"]:
    assert forbidden not in serialized.lower(), forbidden

print(
    "diagnostic candidates",
    len(candidates),
    "streams",
    sorted({item["source_stream"] for item in candidates}),
    "groups",
    sorted(group_ids),
)

outcome = json.loads(
    subprocess.check_output(
        [
            str(binary),
            "project-outcome",
            "--database",
            str(database),
            "--project",
            "demo",
            "--kind",
            "tests",
            "--status",
            "failed",
            "--source",
            "cargo-test",
            "--observed-at",
            "2026-09-20T20:25:00Z",
        ],
        text=True,
    )
)
assert outcome["recorded"] is True
failure_event_id = outcome["outcome"]["event_id"]

with_failure = json.loads(
    subprocess.check_output(
        [
            str(binary),
            "project-diagnose",
            "--database",
            str(database),
            "--project",
            "demo",
            "--limit",
            "32",
        ],
        text=True,
    )
)["diagnostic"]

failure = with_failure["first_observed_failure_or_degradation"]
assert failure["event_id"] == failure_event_id
assert failure["occurred_at"] == "2026-09-20T20:25:00Z"
assert failure["kind"] == "tests"
assert failure["status"] == "failed"
assert failure["source_label"] == "cargo-test"
assert failure["interpretation"] == "observed-outcome-boundary"
assert failure["causation"] == "not-inferred"

failure_ids = {
    (item["source_stream"], item["event_id"])
    for item in with_failure["candidate_event_refs_before_failure"]
}
candidate_ids = {
    (item["source_stream"], item["event_id"])
    for item in with_failure["candidate_changes"]
}
assert failure_ids
assert failure_ids <= candidate_ids
assert ("v2", failure_event_id) not in candidate_ids
assert all(
    item["occurred_at"] < failure["occurred_at"]
    for item in with_failure["candidate_changes"]
)

import sqlite3
connection = sqlite3.connect(database)
after_state = connection.execute(
    """with visible as (
         select after_state, row_number() over (order by id) as ordinal
         from v2_events where attribution_status='resolved'
           and attribution_profile in ('core','developer','gaming','ai','personal-desktop','work')
       ) select after_state from visible where ordinal=?""",
    (failure_event_id,),
).fetchone()[0]
connection.close()
outcome_state = json.loads(after_state)
assert set(outcome_state) == {"kind", "status", "source_label"}
assert outcome_state == {
    "kind": "tests",
    "status": "failed",
    "source_label": "cargo-test",
}

windowed = json.loads(
    subprocess.check_output(
        [
            str(binary),
            "project-diagnose",
            "--database",
            str(database),
            "--project",
            "demo",
            "--limit",
            "32",
            "--pre-failure-window-minutes",
            "1",
        ],
        text=True,
    )
)["diagnostic"]
window = windowed["pre_failure_evidence_window"]
assert window is not None
assert window["minutes"] == 1
assert window["end_at"].startswith("2026-09-20T20:25:00")
assert window["start_at"].startswith("2026-09-20T20:24:00")
assert window["truncated"] is False
assert window["interpretation"] == "bounded-pre-failure-temporal-window"
assert window["causation"] == "not-inferred"

window_ids = {
    (item["source_stream"], item["event_id"])
    for item in window["candidate_event_refs"]
}
near_candidates = {
    (item["source_stream"], item["event_id"])
    for item in windowed["candidate_changes"]
    if item["occurred_at"] == "2026-09-20T20:24:00Z"
}
older_candidates = {
    (item["source_stream"], item["event_id"])
    for item in windowed["candidate_changes"]
    if item["occurred_at"] == "2026-09-20T20:23:00Z"
}
assert near_candidates
assert window_ids == near_candidates
assert not (window_ids & older_candidates)

incident_checkpoint_id = with_failure["checkpoint"]["checkpoint_id"]

dockerfile.write_text(
    "FROM rust:1.95\nRUN echo recovery-content-must-never-be-published\n",
    encoding="utf-8",
)
subprocess.run(
    [
        str(binary),
        "developer-scan",
        "--database",
        str(database),
        "--observed-at",
        "2026-09-20T20:26:00Z",
    ],
    check=True,
    stdout=subprocess.PIPE,
    stderr=subprocess.PIPE,
    text=True,
)

post_failure = json.loads(
    subprocess.check_output(
        [
            str(binary),
            "project-diagnose",
            "--database",
            str(database),
            "--project",
            "demo",
            "--checkpoint-id",
            incident_checkpoint_id,
            "--limit",
            "64",
        ],
        text=True,
    )
)["diagnostic"]
post_failure_candidates = [
    item for item in post_failure["candidate_changes"]
    if item["occurred_at"] == "2026-09-20T20:26:00Z"
]
assert post_failure_candidates
post_failure_candidate_id = post_failure_candidates[-1]["event_id"]

recovery = json.loads(
    subprocess.check_output(
        [
            str(binary),
            "project-checkpoint",
            "--database",
            str(database),
            "--project",
            "demo",
            "--success-source",
            "build-and-tests-passed",
            "--observed-at",
            "2026-09-20T20:27:00Z",
        ],
        text=True,
    )
)
recovery_checkpoint_id = recovery["checkpoint"]["checkpoint_id"]

historical = json.loads(
    subprocess.check_output(
        [
            str(binary),
            "project-diagnose",
            "--database",
            str(database),
            "--project",
            "demo",
            "--checkpoint-id",
            incident_checkpoint_id,
            "--limit",
            "64",
        ],
        text=True,
    )
)["diagnostic"]

recovery_boundary = historical["first_known_good_after_failure"]
assert recovery_boundary is not None
assert recovery_boundary["checkpoint_id"] == recovery_checkpoint_id
assert recovery_boundary["observed_at"] == "2026-09-20T20:27:00Z"
assert recovery_boundary["success_source"] == "build-and-tests-passed"
assert recovery_boundary["relation"] == "first-observed-known-good-after-failure"
assert recovery_boundary["interpretation"] == "observed-known-good-recovery-boundary"
assert recovery_boundary["causation"] == "not-inferred"

recovery_interval = historical["recovery_evidence_interval"]
assert recovery_interval is not None
assert recovery_interval["start_at"] == "2026-09-20T20:25:00Z"
assert recovery_interval["end_at"] == "2026-09-20T20:27:00Z"
assert recovery_interval["truncated"] is False
assert recovery_interval["interpretation"] == "bounded-failure-to-recovery-interval"
assert recovery_interval["causation"] == "not-inferred"
recovery_refs = {
    (item["source_stream"], item["event_id"])
    for item in recovery_interval["candidate_event_refs"]
}
assert ("v2", post_failure_candidate_id) in recovery_refs
assert ("v2", failure_event_id) not in recovery_refs

latest_after_recovery = json.loads(
    subprocess.check_output(
        [
            str(binary),
            "project-diagnose",
            "--database",
            str(database),
            "--project",
            "demo",
            "--limit",
            "64",
        ],
        text=True,
    )
)["diagnostic"]
assert latest_after_recovery["checkpoint"]["checkpoint_id"] == recovery_checkpoint_id
assert latest_after_recovery["first_observed_failure_or_degradation"] is None
assert latest_after_recovery["first_known_good_after_failure"] is None
assert latest_after_recovery["recovery_evidence_interval"] is None

historical_serialized = json.dumps(historical)
assert "recovery-content-must-never-be-published" not in historical_serialized
assert str(projects) not in historical_serialized

open_outcome = json.loads(
    subprocess.check_output(
        [
            str(binary),
            "project-outcome",
            "--database",
            str(database),
            "--project",
            "demo",
            "--kind",
            "build",
            "--status",
            "failed",
            "--source",
            "cargo-build",
            "--observed-at",
            "2026-09-20T20:28:00Z",
        ],
        text=True,
    )
)
open_failure_event_id = open_outcome["outcome"]["event_id"]

incident_index = json.loads(
    subprocess.check_output(
        [
            str(binary),
            "project-incidents",
            "--database",
            str(database),
            "--project",
            "demo",
            "--limit",
            "16",
        ],
        text=True,
    )
)
assert incident_index["project_id"] == "demo"
assert incident_index["interpretation"] == "derived-project-incident-index"
assert incident_index["causation"] == "not-inferred"
assert incident_index["truncated"] is False
incidents = incident_index["incidents"]
assert len(incidents) == 2, incidents

open_incident = incidents[0]
assert open_incident["state"] == "open"
assert open_incident["anchor"]["checkpoint_id"] == recovery_checkpoint_id
assert open_incident["failure"]["event_id"] == open_failure_event_id
assert open_incident["recovery"] is None
assert open_incident["interpretation"] == "derived-project-incident"
assert open_incident["causation"] == "not-inferred"

recovered_incident = incidents[1]
assert recovered_incident["state"] == "recovered"
assert recovered_incident["anchor"]["checkpoint_id"] == incident_checkpoint_id
assert recovered_incident["failure"]["event_id"] == failure_event_id
assert recovered_incident["recovery"]["checkpoint_id"] == recovery_checkpoint_id
assert recovered_incident["observed_outcome_count"] == 1
assert recovered_incident["interpretation"] == "derived-project-incident"
assert recovered_incident["causation"] == "not-inferred"

incident_serialized = json.dumps(incident_index)
assert "recovery-content-must-never-be-published" not in incident_serialized
assert "newer-content-must-never-be-published" not in incident_serialized
assert str(projects) not in incident_serialized

print(
    "first failure",
    failure["occurred_at"],
    failure["kind"],
    failure["status"],
    "prior candidates",
    len(failure_ids),
    "1-minute window candidates",
    len(window_ids),
    "recovery",
    recovery_boundary["observed_at"],
    "recovery interval candidates",
    len(recovery_refs),
    "incidents",
    [(item["state"], item["failure"]["observed_at"]) for item in incidents],
)
PY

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

  # Linked-worktree metadata outside an authorized root must not be admitted
  # implicitly by qualification. Use a self-contained synthetic Git repository.
  mkdir -p "$TMP/shadow-projects/demo"
  git -c init.templateDir= init -q "$TMP/shadow-projects/demo"
  printf '[package]\nname = "synthetic-parity"\nversion = "0.1.0"\n' >"$TMP/shadow-projects/demo/Cargo.toml"
  git -C "$TMP/shadow-projects/demo" add Cargo.toml
  git -C "$TMP/shadow-projects/demo" -c core.hooksPath=/dev/null -c commit.gpgsign=false -c user.name=Synthetic -c user.email=synthetic@example.invalid commit -qm fixture

  run_step "V1 V2 shadow snapshot and presentation parity" \
    parity_env python3 - "$V2/tools/shadow_compare.py" "$BIN" "$TMP/shadow-projects" "$TMP/shadow" <<'PY'
import json
from pathlib import Path
import subprocess
import sys

tool = Path(sys.argv[1])
binary = Path(sys.argv[2])
projects = Path(sys.argv[3])
workspace = Path(sys.argv[4])

process = subprocess.run(
    [
        sys.executable,
        str(tool),
        "--v2-binary",
        str(binary),
        "--projects-root",
        str(projects),
        "--workspace",
        str(workspace),
    ],
    text=True,
    stdout=subprocess.PIPE,
    stderr=subprocess.PIPE,
    check=False,
)
assert process.returncode == 0, (process.stdout, process.stderr)
payload = json.loads(process.stdout)
assert payload["comparison_mode"] == "concurrent", payload
assert payload["snapshot_equal"] is True, payload
assert payload["presentation_equal"] is True, payload
assert payload["equal"] is True, payload
assert payload["differences"] == [], payload
assert payload["timing"]["elapsed_seconds"] >= 0, payload
print("concurrent shadow parity", payload["timing"]["elapsed_seconds"], "seconds")
PY

  run_step "Shadow campaign evidence accumulation" \
    parity_env python3 "$V2/tools/shadow_campaign.py" \
    --v2-binary "$BIN" \
    --projects-root "$TMP/shadow-projects" \
    --workspace "$TMP/shadow-campaign" \
    --runs 2 \
    --interval-seconds 0 || true

  run_step "Shadow readiness explicit criteria" \
    parity_env python3 "$V2/tools/shadow_readiness.py" \
    --campaign-workspace "$TMP/shadow-campaign" \
    --min-runs 2 \
    --min-span-seconds 0 || true

  run_step "Shadow readiness rejects unmet criteria" \
    parity_env python3 - "$V2/tools/shadow_readiness.py" "$TMP/shadow-campaign" <<'PY'
import json
import subprocess
import sys

tool, workspace = sys.argv[1], sys.argv[2]
process = subprocess.run(
    [
        sys.executable,
        tool,
        "--campaign-workspace",
        workspace,
        "--min-runs",
        "3",
        "--min-span-seconds",
        "0",
    ],
    text=True,
    stdout=subprocess.PIPE,
    stderr=subprocess.PIPE,
    check=False,
)
assert process.returncode == 1, process
payload = json.loads(process.stdout)
assert payload["ready"] is False, payload
assert payload["checks"]["minimum_runs"] is False, payload
assert payload["checks"]["zero_mismatches"] is True, payload
assert payload["checks"]["zero_errors"] is True, payload
print("unmet criteria correctly rejected")
PY

  run_step "Shadow campaign resume preserves ledger" \
    parity_env python3 - "$V2/tools/shadow_campaign.py" "$TMP/shadow-campaign" "$BIN" "$TMP/shadow-projects" <<'PY'
import json
from pathlib import Path
import subprocess
import sys

tool = Path(sys.argv[1])
workspace = Path(sys.argv[2])
binary = Path(sys.argv[3])
projects = Path(sys.argv[4])

process = subprocess.run(
    [
        sys.executable,
        str(tool),
        "--v2-binary",
        str(binary),
        "--projects-root",
        str(projects),
        "--workspace",
        str(workspace),
        "--runs",
        "1",
        "--interval-seconds",
        "0",
        "--resume",
    ],
    text=True,
    stdout=subprocess.PIPE,
    stderr=subprocess.PIPE,
    check=False,
)
assert process.returncode == 0, (process.stdout, process.stderr)
summary = json.loads((workspace / "summary.json").read_text(encoding="utf-8"))
records = [
    json.loads(line)
    for line in (workspace / "campaign.jsonl").read_text(encoding="utf-8").splitlines()
    if line.strip()
]
assert summary["completed_runs"] == 3, summary
assert summary["equal_runs"] == 3, summary
assert summary["mismatch_runs"] == 0, summary
assert summary["error_runs"] == 0, summary
assert [record["run"] for record in records] == [1, 2, 3], records
print("resumed campaign to", summary["completed_runs"], "runs")
PY

  run_step "Promotion preflight is read-only" \
    parity_env python3 - "$BIN" "$V2/tools/promotion_preflight.py" "$TMP/shadow-campaign" "$TMP/promotion-preflight" "$TMP/scan/state/statememory.db" "$TMP/scan/state/export/current-v1.json" <<'PY'
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys

binary = Path(sys.argv[1])
tool = Path(sys.argv[2])
campaign = Path(sys.argv[3])
root = Path(sys.argv[4])
source_database = Path(sys.argv[5])
source_snapshot = Path(sys.argv[6])
unit_dir = root / "systemd" / "user"
state = root / "state"
database = state / "statememory.db"
snapshot = state / "export" / "current-v1.json"
fake_systemctl = root / "bin" / "systemctl"
systemctl_log = root / "systemctl.log"
evidence = root / "preflight.json"
deployment_binary = root / "install" / "statememoryd"

unit_dir.mkdir(parents=True)
snapshot.parent.mkdir(parents=True)
fake_systemctl.parent.mkdir(parents=True)

shutil.copy2(source_database, database)
shutil.copy2(source_snapshot, snapshot)

(unit_dir / "logiclab-statememory-observer.service").write_text(
    "[Service]\nExecStart=/usr/bin/python3 -m statememory.cli observe\n",
    encoding="utf-8",
)
(unit_dir / "logiclab-statememory-scan.service").write_text(
    "[Service]\nExecStart=/usr/bin/python3 -m statememory.cli scan\n",
    encoding="utf-8",
)
(unit_dir / "logiclab-statememory-scan.timer").write_text(
    "[Timer]\nUnit=logiclab-statememory-scan.service\n",
    encoding="utf-8",
)

fake_systemctl.write_text(
    "#!/bin/sh\n"
    f"printf '%s\\n' \"$*\" >> {systemctl_log}\n"
    "case \"$2\" in\n"
    "  is-active) echo active; exit 0 ;;\n"
    "  is-enabled) echo enabled; exit 0 ;;\n"
    "  *) echo prohibited >&2; exit 99 ;;\n"
    "esac\n",
    encoding="utf-8",
)
fake_systemctl.chmod(0o755)

process = subprocess.run(
    [
        sys.executable,
        str(tool),
        "--v2-binary",
        str(binary),
        "--campaign-workspace",
        str(campaign),
        "--min-runs",
        "3",
        "--min-span-seconds",
        "0",
        "--database",
        str(database),
        "--unit-dir",
        str(unit_dir),
        "--deployment-binary",
        str(deployment_binary),
        "--systemctl",
        str(fake_systemctl),
        "--evidence-out",
        str(evidence),
    ],
    text=True,
    stdout=subprocess.PIPE,
    stderr=subprocess.PIPE,
    check=False,
)
assert process.returncode == 0, (process.stdout, process.stderr)
payload = json.loads(process.stdout)
assert payload["preflight_passed"] is True, payload
assert payload["mutation_performed"] is False, payload
assert payload["checks"]["shadow_ready"] is True, payload
assert payload["checks"]["rollback_unit_hashes_available"] is True, payload
assert payload["checks"]["live_unit_dir_writable"] is True, payload
assert payload["checks"]["deployment_path_writable"] is True, payload
assert payload["deployment_binary"] == str(deployment_binary.resolve()), payload
assert payload["rust_unit_preview"]["deployment_binary"] == str(deployment_binary.resolve()), payload
assert payload["checks"]["systemctl_state_readable"] is True, payload
assert payload["checks"]["rust_unit_preview_safe"] is True, payload
assert payload["current_units"]["logiclab-statememory-observer.service"]["implementation"] == "python-v1"
assert evidence.is_file(), evidence

commands = systemctl_log.read_text(encoding="utf-8").splitlines()
assert commands, commands
for command in commands:
    assert " is-active " in f" {command} " or " is-enabled " in f" {command} ", command
    for forbidden in (
        " enable ", " disable ", " start ", " stop ", " restart ",
        " daemon-reload ", " mask ", " unmask ",
    ):
        assert forbidden not in f" {command} ", command

print("preflight passed read-only with", len(commands), "systemctl queries")
PY

  run_step "Promotion bundle stages without activation" \
    parity_env python3 - "$BIN" "$V2/tools/promotion_bundle.py" "$TMP/shadow-campaign" "$TMP/promotion-preflight" "$TMP/promotion-bundle" <<'PY'
import hashlib
import json
from pathlib import Path
import sqlite3
import subprocess
import sys

binary = Path(sys.argv[1])
tool = Path(sys.argv[2])
campaign = Path(sys.argv[3])
preflight_root = Path(sys.argv[4])
bundle = Path(sys.argv[5])
unit_dir = preflight_root / "systemd" / "user"
database = preflight_root / "state" / "statememory.db"
fake_systemctl = preflight_root / "bin" / "systemctl"
systemctl_log = preflight_root / "systemctl.log"
deployment_binary = preflight_root / "install" / "statememoryd"

def sha(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()

live_before = {
    path.name: sha(path)
    for path in unit_dir.iterdir()
    if path.is_file()
}
log_before = systemctl_log.read_text(encoding="utf-8").splitlines()

process = subprocess.run(
    [
        sys.executable,
        str(tool),
        "--v2-binary",
        str(binary),
        "--campaign-workspace",
        str(campaign),
        "--min-runs",
        "3",
        "--min-span-seconds",
        "0",
        "--output-dir",
        str(bundle),
        "--database",
        str(database),
        "--unit-dir",
        str(unit_dir),
        "--deployment-binary",
        str(deployment_binary),
        "--systemctl",
        str(fake_systemctl),
    ],
    text=True,
    stdout=subprocess.PIPE,
    stderr=subprocess.PIPE,
    check=False,
)
assert process.returncode == 0, (process.stdout, process.stderr)
payload = json.loads(process.stdout)
assert payload["prepared"] is True, payload
assert payload["activation_performed"] is False, payload

manifest = json.loads((bundle / "manifest.json").read_text(encoding="utf-8"))
assert manifest["activation_performed"] is False, manifest
assert manifest["authority"] == "preparation-only", manifest
assert manifest["schema_version"] == 2, manifest
assert manifest["binary"]["deployment_path"] == str(deployment_binary.resolve()), manifest
assert manifest["binary"]["source_sha256"] == sha(binary), manifest
assert manifest["binary"]["staged_sha256"] == sha(binary), manifest
assert manifest["binary"]["preexisting"] is False, manifest
assert manifest["binary"]["rollback_sha256"] is None, manifest

for name in (
    "logiclab-statememory-observer.service",
    "logiclab-statememory-scan.service",
    "logiclab-statememory-scan.timer",
):
    assert (bundle / "rollback" / "systemd" / "user" / name).is_file(), name
    assert (bundle / "proposed" / "systemd" / "user" / name).is_file(), name

staged_binary = bundle / "proposed" / "bin" / "statememoryd"
assert staged_binary.is_file(), staged_binary
assert sha(staged_binary) == sha(binary)
assert not deployment_binary.exists(), deployment_binary
for name in (
    "logiclab-statememory-observer.service",
    "logiclab-statememory-scan.service",
):
    text = (bundle / "proposed" / "systemd" / "user" / name).read_text(encoding="utf-8")
    assert str(deployment_binary.resolve()) in text, text
    assert str(binary.resolve()) not in text, text

backup_db = bundle / "rollback" / "state" / "statememory.db"
connection = sqlite3.connect(f"file:{backup_db}?mode=ro", uri=True)
connection.execute("select count(*) from events").fetchone()
connection.close()

activation = (bundle / "ACTIVATION_PLAN.sh").read_text(encoding="utf-8")
rollback = (bundle / "ROLLBACK_PLAN.sh").read_text(encoding="utf-8")
assert "verify_sha256" in activation
assert "systemctl --user stop" in activation
assert "systemctl --user stop logiclab-statememory-scan.service" in activation
assert "systemctl --user daemon-reload" in activation
assert f"install -m 0755 {staged_binary} {deployment_binary.resolve()}" in activation
assert "verify_sha256" in rollback
assert "systemctl --user stop" in rollback
assert "systemctl --user stop logiclab-statememory-scan.service" in rollback
assert f"rm -f {deployment_binary.resolve()}" in rollback
assert "systemctl --user daemon-reload" in rollback

live_after = {
    path.name: sha(path)
    for path in unit_dir.iterdir()
    if path.is_file()
}
assert live_after == live_before, (live_before, live_after)

log_after = systemctl_log.read_text(encoding="utf-8").splitlines()
for command in log_after[len(log_before):]:
    assert " is-active " in f" {command} " or " is-enabled " in f" {command} ", command

print("bundle staged", len(manifest["proposed_units"]), "units; live units unchanged")
PY

  run_step "Promotion bundle refuses insufficient shadow evidence" \
    parity_env python3 - "$BIN" "$V2/tools/promotion_bundle.py" "$TMP/shadow-campaign" "$TMP/promotion-preflight" "$TMP/promotion-bundle-rejected" <<'PY'
from pathlib import Path
import subprocess
import sys

binary = Path(sys.argv[1])
tool = Path(sys.argv[2])
campaign = Path(sys.argv[3])
preflight_root = Path(sys.argv[4])
bundle = Path(sys.argv[5])

process = subprocess.run(
    [
        sys.executable,
        str(tool),
        "--v2-binary",
        str(binary),
        "--campaign-workspace",
        str(campaign),
        "--min-runs",
        "4",
        "--min-span-seconds",
        "0",
        "--output-dir",
        str(bundle),
        "--database",
        str(preflight_root / "state" / "statememory.db"),
        "--unit-dir",
        str(preflight_root / "systemd" / "user"),
        "--deployment-binary",
        str(preflight_root / "install" / "statememoryd"),
        "--systemctl",
        str(preflight_root / "bin" / "systemctl"),
    ],
    text=True,
    stdout=subprocess.PIPE,
    stderr=subprocess.PIPE,
    check=False,
)
assert process.returncode == 1, (process.stdout, process.stderr)
assert (bundle / "FAILED.txt").is_file(), bundle
assert not (bundle / "proposed").exists(), bundle
assert not (bundle / "manifest.json").exists(), bundle
print("insufficient campaign correctly blocked bundle preparation")
PY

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

  run_step "Core scan preserves populated V1 compatibility state" \
    python3 - "$BIN" "$TMP/Projects" "$TMP/core-compat/state/statememory.db" "$TMP/core-compat/Generated" <<'PY'
import hashlib
import json
import sqlite3
import subprocess
import sys
from pathlib import Path

binary = Path(sys.argv[1])
projects = Path(sys.argv[2])
database = Path(sys.argv[3])
generated = Path(sys.argv[4])

subprocess.run(
    [
        str(binary),
        "scan",
        "--database",
        str(database),
        "--projects-root",
        str(projects),
        "--generated-root",
        str(generated),
        "--observed-at",
        "2026-09-20T20:11:30Z",
    ],
    check=True,
    stdout=subprocess.PIPE,
    stderr=subprocess.PIPE,
    text=True,
)

v1_snapshot = database.parent / "export" / "current-v1.json"
before_bytes = v1_snapshot.read_bytes()
before_hash = hashlib.sha256(before_bytes).hexdigest()
connection = sqlite3.connect(database)
before_revision = connection.execute("select coalesce(max(id), 0) from events").fetchone()[0]
connection.close()
assert before_revision > 0

subprocess.run(
    [
        str(binary),
        "core-scan",
        "--database",
        str(database),
        "--observed-at",
        "2026-09-20T20:12:00Z",
    ],
    check=True,
    stdout=subprocess.PIPE,
    stderr=subprocess.PIPE,
    text=True,
)

after_hash = hashlib.sha256(v1_snapshot.read_bytes()).hexdigest()
connection = sqlite3.connect(database)
after_revision = connection.execute("select coalesce(max(id), 0) from events").fetchone()[0]
v2_revision = connection.execute("select coalesce(max(id), 0) from v2_events").fetchone()[0]
connection.close()

assert after_hash == before_hash, (before_hash, after_hash)
assert after_revision == before_revision, (before_revision, after_revision)
assert v2_revision > 0
assert (database.parent / "export" / "current-v2.json").exists()
print("v1 revision", before_revision, "unchanged; v2 revision", v2_revision)
PY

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
assert v1_schema == 4, v1_schema
assert v2_schema == 4, v2_schema
assert v1_revision == 0, v1_revision
assert v2_revision > 0, v2_revision
assert not database.parent.joinpath("export/current-v1.json").exists()
assert database.parent.joinpath("export/current-v2.json").exists()
print("v1_schema", v1_schema, "v2_schema", v2_schema, "v1_revision", v1_revision, "v2_revision", v2_revision)
PY

  run_step "Core current-v2 protocol and privacy surface" \
    python3 - "$TMP/core/state/export/current-v2.json" <<'PY'
import json
import sys
from pathlib import Path

snapshot = json.loads(Path(sys.argv[1]).read_text(encoding="utf-8"))
assert snapshot["protocol"] == "logiclab-statememory-v2"
assert snapshot["schema_version"] == 1
assert snapshot["v1_compat_revision"] == 0
assert snapshot["revision"] > 0
assert snapshot["profiles"] == ["core"]

forbidden = {
    "password", "passwd", "token", "api_key", "apikey", "authorization",
    "cookie", "private_key", "secret", "credential", "credentials",
    "prompt", "response", "stdout", "stderr", "transcript", "clipboard",
    "environment", "env", "serial", "serial_number", "product_serial",
    "uuid", "product_uuid", "machine_id", "wwn", "ssid", "bssid",
    "wifi_ssid", "wifi_password", "psk", "mac", "mac_address",
    "ip", "ip_address", "ipv4", "ipv6", "gateway", "hostname",
    "host_name", "username", "user_name", "edid", "uniq", "imei", "imsi",
}

def walk(value, path="$"):
    if isinstance(value, dict):
        for key, item in value.items():
            normalized = key.strip().lower().replace("-", "_").replace(" ", "_")
            assert normalized not in forbidden, (path, key)
            assert not normalized.endswith(("_password", "_token", "_secret", "_serial", "_serial_number", "_uuid")), (path, key)
            walk(item, f"{path}.{key}")
    elif isinstance(value, list):
        for index, item in enumerate(value):
            walk(item, f"{path}[{index}]")

walk(snapshot)
print("current-v2 protocol", snapshot["protocol"], "revision", snapshot["revision"])
PY

  run_step "V2 history summary smoke" \
    "$BIN" v2-history \
    --database "$TMP/core/state/statememory.db" \
    --summary || true

  run_step "Query-only commands never create missing database" \
    python3 - "$BIN" "$TMP/read-only-missing/state/statememory.db" <<'PY'
import subprocess
import sys
from pathlib import Path

binary = Path(sys.argv[1])
database = Path(sys.argv[2])

def run(args, expect_success):
    result = subprocess.run(
        [str(binary), *args],
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        text=True,
    )
    if expect_success:
        assert result.returncode == 0, (args, result.stderr)
    else:
        assert result.returncode != 0, (args, result.stdout)
    assert not database.exists(), (args, database)

run(["history", "--database", str(database), "--summary"], False)
run(["v2-history", "--database", str(database), "--summary"], False)
run(["computer-map", "--database", str(database)], False)
run(
    [
        "project-checkpoint",
        "--database",
        str(database),
        "--project",
        "demo",
        "--latest",
    ],
    False,
)
run(
    [
        "project-diagnose",
        "--database",
        str(database),
        "--project",
        "demo",
    ],
    False,
)
run(
    [
        "project-incidents",
        "--database",
        str(database),
        "--project",
        "demo",
    ],
    True,
)

print("query-only commands left missing database absent")
PY

  run_step "Core invalid timestamp non-mutation" \
    python3 - "$BIN" "$TMP/core-invalid/state/statememory.db" <<'PY'
import subprocess
import sys
from pathlib import Path

binary = sys.argv[1]
database = Path(sys.argv[2])
result = subprocess.run(
    [
        binary,
        "core-scan",
        "--database",
        str(database),
        "--observed-at",
        "not-a-timestamp",
    ],
    stdout=subprocess.PIPE,
    stderr=subprocess.PIPE,
    text=True,
)
assert result.returncode != 0
assert not database.exists(), database
print("invalid timestamp rejected without database creation")
PY

  run_step "systemd install dry-run" \
    "$BIN" systemd-install \
    --executable "$BIN" \
    --unit-dir "$TMP/systemd/user" \
    --interval-minutes 15 \
    --dry-run || true

  run_step "Reconcile promotion evidence tool help" \
    python3 "$V2/tools/reconcile_promotion_check.py" --help || true

  run_step "Reconcile cutover bundle tool help" \
    python3 "$V2/tools/reconcile_cutover_bundle.py" --help || true


  run_step "Reconcile cutover bundle stages without activation" \
    python3 - "$BIN" "$V2/tools/reconcile_cutover_bundle.py" "$TMP/reconcile-cutover-fixture" <<'PY'
import hashlib
import json
from pathlib import Path
import shutil
import sqlite3
import subprocess
import sys

binary = Path(sys.argv[1]).resolve()
tool = Path(sys.argv[2]).resolve()
root = Path(sys.argv[3]).resolve()
unit_dir = root / "live-systemd"
deployment = root / "live-bin" / "statememoryd"
database = root / "live-state" / "statememory.db"
report = root / "promotion-report.json"
bundle = root / "bundle"

unit_dir.mkdir(parents=True, exist_ok=True)
deployment.parent.mkdir(parents=True, exist_ok=True)
database.parent.mkdir(parents=True, exist_ok=True)
shutil.copy2(binary, deployment)
deployment.chmod(0o755)

observer = unit_dir / "logiclab-statememory-observer.service"
scan = unit_dir / "logiclab-statememory-scan.service"
timer = unit_dir / "logiclab-statememory-scan.timer"
observer.write_text(
    f"[Unit]\nDescription=fixture observer\n\n[Service]\nExecStart=\\\"{deployment}\\\" observe\n",
    encoding="utf-8",
)
scan.write_text(
    f"[Unit]\nDescription=fixture scan\n\n[Service]\nType=oneshot\nExecStart=\\\"{deployment}\\\" scan\n",
    encoding="utf-8",
)
timer.write_text(
    "[Unit]\nDescription=fixture timer\n\n[Timer]\nOnUnitInactiveSec=15min\n"
    "Unit=logiclab-statememory-scan.service\n",
    encoding="utf-8",
)

connection = sqlite3.connect(database)
connection.execute("create table fixture(id integer primary key, value text)")
connection.execute("insert into fixture(value) values ('preserve-me')")
connection.commit()
connection.close()

payload = {
    "safe_to_consider_cutover": True,
    "live_mutation_performed": False,
    "checks": {
        "scan_exit_zero": True,
        "reconcile_exit_zero": True,
        "v1_snapshot_equal": True,
    },
    "adapter_statuses": {
        "compatibility-v1": "healthy",
        "core-v2": "healthy",
        "developer-v2": "healthy",
        "toolchain-v2": "healthy",
        "context-v2": "healthy",
        "local-ai-v2": "healthy",
        "snapshot-v2": "healthy",
    },
    "comparison": {
        "v1_snapshot_equal": True,
        "generated_tree": {"equal": True},
    },
    "timing": {
        "scan_seconds": 45.0,
        "reconcile_seconds": 46.5,
        "reconcile_to_scan_ratio": 1.0333,
    },
}
report.write_text(json.dumps(payload), encoding="utf-8")

def sha(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()

live_hashes_before = {path.name: sha(path) for path in (observer, scan, timer)}
deployment_before = sha(deployment)

process = subprocess.run(
    [
        sys.executable,
        str(tool),
        "--candidate-binary",
        str(binary),
        "--promotion-report",
        str(report),
        "--output-dir",
        str(bundle),
        "--database",
        str(database),
        "--unit-dir",
        str(unit_dir),
        "--deployment-binary",
        str(deployment),
        "--interval-minutes",
        "15",
    ],
    text=True,
    stdout=subprocess.PIPE,
    stderr=subprocess.PIPE,
    check=False,
)
assert process.returncode == 0, (process.stdout, process.stderr)
result = json.loads(process.stdout)
assert result["prepared"] is True, result
assert result["activation_performed"] is False, result

manifest = json.loads((bundle / "manifest.json").read_text(encoding="utf-8"))
assert manifest["activation_performed"] is False, manifest
assert manifest["authority"] == "preparation-only", manifest
assert manifest["current_deployment"]["scan_exec_start"].endswith(" scan"), manifest
assert manifest["proposed_deployment"]["scan_exec_start"].endswith(" reconcile"), manifest
assert manifest["candidate_binary"]["supports_reconcile"] is True, manifest

proposed_scan = (
    bundle / "proposed" / "systemd" / "user" / "logiclab-statememory-scan.service"
).read_text(encoding="utf-8")
assert " reconcile" in proposed_scan, proposed_scan
assert 'statememoryd" scan' not in proposed_scan, proposed_scan

assert (bundle / "rollback" / "bin" / "statememoryd").is_file()
assert (bundle / "rollback" / "state" / "statememory.db").is_file()
for name in live_hashes_before:
    assert (bundle / "rollback" / "systemd" / "user" / name).is_file(), name

activation = (bundle / "ACTIVATION_PLAN.sh").read_text(encoding="utf-8")
rollback = (bundle / "ROLLBACK_PLAN.sh").read_text(encoding="utf-8")
assert "First live reconciliation" in activation
assert "Arm timer after successful first reconciliation" in activation
assert "First restored scan" in rollback
assert "Re-arm restored timer" in rollback

live_hashes_after = {path.name: sha(path) for path in (observer, scan, timer)}
assert live_hashes_after == live_hashes_before, (live_hashes_before, live_hashes_after)
assert sha(deployment) == deployment_before

connection = sqlite3.connect(database)
assert connection.execute("select value from fixture").fetchone()[0] == "preserve-me"
connection.close()

print("cutover bundle prepared; live fixture unchanged")
PY
else
  skip_step "scan dry-run smoke" "debug binary was not built"
  skip_step "scan dry-run leaves database absent" "debug binary was not built"
  skip_step "one-shot scan smoke" "debug binary was not built"
  skip_step "Project views periodic scan integration" "debug binary was not built"
  skip_step "Base project views without metadata" "debug binary was not built"
  skip_step "Runtime views periodic scan integration" "debug binary was not built"
  skip_step "Daily Today and dated view integration" "debug binary was not built"
  skip_step "Setup History generated view integration" "debug binary was not built"
  skip_step "System Provenance generated view integration" "debug binary was not built"
  skip_step "BEAR generated views integration" "debug binary was not built"
  skip_step "Generated view human-owned path safety" "debug binary was not built"
  skip_step "Semantic Obsidian generated projection integration" "debug binary was not built"
  skip_step "Python V1 Rust V2 presentation parity" "debug binary was not built"
  skip_step "snapshot V1 protocol validation" "debug binary was not built"
  skip_step "Developer preview smoke" "debug binary was not built"
  skip_step "Developer scan dry-run isolation" "debug binary was not built"
  skip_step "Developer dry-run leaves V2 namespace absent" "debug binary was not built"
  skip_step "Invalid project checkpoint leaves V2 namespace absent" "debug binary was not built"
  skip_step "Developer scan preserves V1 and publishes V2 profile" "debug binary was not built"
  skip_step "Developer project coverage gates authoritative removals" "debug binary was not built"
  skip_step "Computer Map v0.1 read-only projection" "debug binary was not built"
  skip_step "Project checkpoint record latest idempotency" "debug binary was not built"
  skip_step "Project checkpoint detects later descriptor change" "debug binary was not built"
  skip_step "Project diagnose merges V1 and V2 candidate timeline" "debug binary was not built"
  skip_step "APT reconstruction dry-run" "debug binary was not built"
  skip_step "APT reconstruction first import" "debug binary was not built"
  skip_step "APT reconstruction idempotent reimport" "debug binary was not built"
  skip_step "history summary smoke" "debug binary was not built"
  skip_step "V1 V2 shadow snapshot and presentation parity" "debug binary was not built"
  skip_step "Shadow campaign evidence accumulation" "debug binary was not built"
  skip_step "Shadow readiness explicit criteria" "debug binary was not built"
  skip_step "Shadow readiness rejects unmet criteria" "debug binary was not built"
  skip_step "Shadow campaign resume preserves ledger" "debug binary was not built"
  skip_step "Promotion preflight is read-only" "debug binary was not built"
  skip_step "Promotion bundle stages without activation" "debug binary was not built"
  skip_step "Promotion bundle refuses insufficient shadow evidence" "debug binary was not built"
  skip_step "Core scan dry-run isolation" "debug binary was not built"
  skip_step "Core scan dry-run leaves database absent" "debug binary was not built"
  skip_step "Core scan isolated V2 persistence" "debug binary was not built"
  skip_step "Core scan preserves populated V1 compatibility state" "debug binary was not built"
  skip_step "Core V2 namespace isolation" "debug binary was not built"
  skip_step "Core current-v2 protocol and privacy surface" "debug binary was not built"
  skip_step "V2 history summary smoke" "debug binary was not built"
  skip_step "Core invalid timestamp non-mutation" "debug binary was not built"
  skip_step "systemd install dry-run" "debug binary was not built"
  skip_step "Reconcile promotion evidence tool help" "debug binary was not built"
  skip_step "Reconcile cutover bundle tool help" "debug binary was not built"
  skip_step "Reconcile cutover bundle stages without activation" "debug binary was not built"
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

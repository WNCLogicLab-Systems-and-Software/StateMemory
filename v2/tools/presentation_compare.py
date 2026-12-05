#!/usr/bin/env python3
"""Compare stable Python V1 and Rust V2 generated presentation output."""

from __future__ import annotations

import argparse
import difflib
import json
import os
from pathlib import Path
import subprocess
import sys

from statememory.provenance import ProvenanceConfig
from statememory.scanner import run_scan


OBSERVED_AT = "2026-09-20T20:50:00-04:00"
CORE_FILES = (
    Path("Projects/Dashboard.md"),
    Path("Projects/Details/demo.md"),
    Path("Systems/Kubuntu Workstation.md"),
    Path("Systems/Setup History.md"),
    Path("Systems/System Provenance.md"),
    Path("Daily/Today.md"),
    Path("Daily/2026-09-20.md"),
)


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--v2-binary", required=True, type=Path)
    parser.add_argument("--workspace", required=True, type=Path)
    arguments = parser.parse_args()

    workspace = arguments.workspace.resolve()
    projects = workspace / "Projects"
    project = projects / "demo"
    project.mkdir(parents=True, exist_ok=True)
    (project / "Cargo.toml").write_text(
        "[package]\nname='demo'\nversion='0.1.0'\n",
        encoding="utf-8",
    )

    python_root = workspace / "python"
    rust_root = workspace / "rust"
    python_generated = python_root / "Generated"
    rust_generated = rust_root / "Generated"
    python_database = python_root / "state" / "statememory.db"
    rust_database = rust_root / "state" / "statememory.db"
    missing_metadata = workspace / "missing-projects.json"

    provenance = ProvenanceConfig(
        nvm_enabled=False,
        uv_enabled=False,
        rustup_enabled=False,
        project_environments_enabled=False,
        project_descriptors=False,
    )
    run_scan(
        database_path=python_database,
        projects_root=projects,
        generated_root=python_generated,
        observed_at=OBSERVED_AT,
        runtime_search_path=os.environ.get("PATH", ""),
        project_metadata=None,
        provenance_config=provenance,
    )

    config = workspace / "rust-config.json"
    config.write_text(
        json.dumps(
            {
                "profiles": ["core", "developer", "ai"],
                "first_run_notice_acknowledged": True,
                "consented_profiles": ["core", "developer", "ai"],
                "provenance": {
                    "runtime_managers": {
                        "nvm": {"enabled": False},
                        "uv": {"enabled": False},
                        "rustup": {"enabled": False},
                    },
                    "project_environments": {"enabled": False},
                    "project_descriptors": False,
                }
            },
            sort_keys=True,
        ),
        encoding="utf-8",
    )
    subprocess.check_call(
        [
            str(arguments.v2_binary),
            "scan",
            "--config",
            str(config),
            "--database",
            str(rust_database),
            "--projects-root",
            str(projects),
            "--generated-root",
            str(rust_generated),
            "--project-metadata",
            str(missing_metadata),
            "--observed-at",
            OBSERVED_AT,
        ]
    )

    compared = list(CORE_FILES)
    python_runtimes = {
        path.relative_to(python_generated)
        for path in (python_generated / "Systems" / "Runtimes").glob("*.md")
    }
    rust_runtimes = {
        path.relative_to(rust_generated)
        for path in (rust_generated / "Systems" / "Runtimes").glob("*.md")
    }
    if python_runtimes != rust_runtimes:
        print("runtime detail path mismatch", file=sys.stderr)
        print("python-only:", sorted(map(str, python_runtimes - rust_runtimes)), file=sys.stderr)
        print("rust-only:", sorted(map(str, rust_runtimes - python_runtimes)), file=sys.stderr)
        return 1
    compared.extend(sorted(python_runtimes))

    failed = False
    for relative in compared:
        python_path = python_generated / relative
        rust_path = rust_generated / relative
        if not python_path.is_file() or not rust_path.is_file():
            print(f"missing compared file: {relative}", file=sys.stderr)
            failed = True
            continue

        python_text = python_path.read_text(encoding="utf-8")
        rust_text = rust_path.read_text(encoding="utf-8")
        python_text = normalize_v1_non_repository_presentation(python_text)
        rust_body = normalize_v2_presentation(rust_text)
        if python_text == rust_body:
            continue

        failed = True
        print(f"presentation mismatch: {relative}", file=sys.stderr)
        diff = difflib.unified_diff(
            python_text.splitlines(),
            rust_body.splitlines(),
            fromfile=f"python/{relative}",
            tofile=f"rust/{relative}",
            lineterm="",
        )
        for line in diff:
            print(line, file=sys.stderr)

    if failed:
        return 1

    semantic_base = rust_generated / "Views" / "StateMemory.base"
    if not semantic_base.is_file():
        print("missing Rust semantic projection: Views/StateMemory.base", file=sys.stderr)
        return 1

    print(
        json.dumps(
            {
                "compared_files": len(compared),
                "runtime_details": len(python_runtimes),
                "semantic_base": True,
                "status": "match",
            },
            sort_keys=True,
        )
    )
    return 0


def normalize_v1_non_repository_presentation(text: str) -> str:
    """03C-05 approved presentation difference: confirmed non-repository is not clean.

    Normalize only the frozen V1 representation of known non-repositories; keep
    repository/unknown/dirty state and every other comparison byte unchanged.
    """
    import re
    if "- Repository: **no**" in text:
        text = text.replace("· **clean**", "· **not a Git repository**")
        text = text.replace("- Worktree: **clean**", "- Worktree: **not a Git repository**")
    return re.sub(r"(\| no \| — \| — \| )clean( \|)", r"\1not a Git repository\2", text)


def strip_statememory_semantic_frontmatter(text: str) -> str:
    if not text.startswith("---\n"):
        return text
    closing = text.find("\n---\n", 4)
    if closing < 0:
        return text
    header = text[4:closing]
    if 'sm_schema: "statememory.obsidian.v1"' not in header.splitlines():
        return text
    if "sm_generated: true" not in header.splitlines():
        return text
    return text[closing + 5 :]


def normalize_v2_presentation(text: str) -> str:
    text = strip_statememory_semantic_frontmatter(text)
    if "> [[Generated/Projects/Dashboard|View all " in text:
        lines = text.splitlines()
        filtered = []
        for line in lines:
            if line.startswith("> [[Generated/Projects/Dashboard|View all ") and line.endswith("projects in Projects Dashboard →]]"):
                continue
            filtered.append(line)
        res = []
        for line in filtered:
            if line == "" and res and res[-1] == "":
                continue
            res.append(line)
        return "\n".join(res) + ("\n" if text.endswith("\n") else "")
    return text


if __name__ == "__main__":
    raise SystemExit(main())

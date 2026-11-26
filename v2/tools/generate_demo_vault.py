#!/usr/bin/env python3
"""
Generates an isolated, self-contained demonstration Obsidian vault for visual inspection.
The vault contains:
  - Native Obsidian configuration (.obsidian/app.json, .obsidian/graph.json)
  - Full Generated/ structure (.base files, Computer Map.canvas, Start Here.md)
  - Detailed system provenance notes and runtime views
  - Representative projects across Rust, Python, TypeScript, and Go
  - Categorized project views and Daily activity note
  - Manifest file (.statememory-manifest.json) tracking all generated artifacts
  - Sample human-authored note in Notes/ to demonstrate safe coexistence
"""

import json
import os
import shutil
import subprocess
import sys
from pathlib import Path

def generate_demo_vault():
    repo_root = Path("/home/dad/Projects/logiclab-statememory-dev")
    vault_root = repo_root / "demo_vault"
    gen_root = vault_root / "Generated"
    binary = repo_root / "v2" / "target" / "debug" / "statememoryd"

    if not binary.is_file():
        raise FileNotFoundError(f"Binary not found at {binary}")

    # Clean existing demo_vault if present
    if vault_root.exists():
        shutil.rmtree(vault_root)

    vault_root.mkdir(parents=True, exist_ok=True)

    # Isolated synthetic workspace for projects and database
    synth_dir = vault_root / ".synth_workspace"
    synth_projects = synth_dir / "projects"
    synth_db = synth_dir / "statememory.db"
    synth_cfg = synth_dir / "config.json"
    synth_meta = synth_dir / "projects.json"
    synth_dir.mkdir(parents=True, exist_ok=True)
    synth_projects.mkdir(parents=True, exist_ok=True)

    # 1. Create representative synthetic projects
    projects_def = [
        ("statememory-core", "Rust Infrastructure", "Cargo.toml", '[package]\nname = "statememory-core"\nversion = "2.0.0"\n'),
        ("logiclab-dashboard", "Web Frontends", "package.json", '{\n  "name": "logiclab-dashboard",\n  "version": "1.0.0"\n}\n'),
        ("ai-pipeline", "AI & Model Engineering", "pyproject.toml", '[project]\nname = "ai-pipeline"\nversion = "0.1.0"\n'),
        ("telemetry-collector", "Developer Tooling", "go.mod", 'module logiclab/telemetry\n\ngo 1.22\n'),
        ("quantum-sim", "Research Prototypes", "Cargo.toml", '[package]\nname = "quantum-sim"\nversion = "0.1.0"\n'),
    ]

    meta_projects = {}
    for name, cat, filename, content in projects_def:
        pdir = synth_projects / name
        pdir.mkdir(exist_ok=True)
        (pdir / filename).write_text(content)
        (pdir / "README.md").write_text(f"# {name}\nActive project in {cat}.\n")
        (pdir / ".git").mkdir(exist_ok=True)
        (pdir / ".git" / "config").write_text("[core]\nrepositoryformatversion = 0\n")
        meta_projects[name] = {"category": cat, "status": "active"}

    synth_meta.write_text(json.dumps({"schema_version": 1, "projects": meta_projects}, indent=2))

    # 2. Config acknowledging privacy disclosure
    config_data = {
        "first_run_notice_acknowledged": True,
        "profiles": ["core", "developer", "gaming", "ai"],
        "projects_root": str(synth_projects),
        "generated_root": str(gen_root),
        "database_path": str(synth_db),
        "project_metadata_path": str(synth_meta),
    }
    synth_cfg.write_text(json.dumps(config_data, indent=2))

    env = os.environ.copy()
    env["STATEMEMORY_ISOLATED"] = "1"
    env["STATEMEMORY_DEV"] = "1"

    # 3. Initialize vault structure with native Bases, Canvas, and Manifest
    print("Provisioning demo vault...")
    subprocess.run([
        str(binary), "vault-init",
        "--vault", str(vault_root),
        "--generated-root", str(gen_root),
        "--config", str(synth_cfg),
    ], env=env, check=True)

    # 4. Run reconcile to generate complete semantic views
    print("Running reconcile to generate rich projections...")
    subprocess.run([
        str(binary), "reconcile",
        "--config", str(synth_cfg),
        "--database", str(synth_db),
        "--projects-root", str(synth_projects),
        "--generated-root", str(gen_root),
        "--project-metadata", str(synth_meta),
        "--observed-at", "2026-11-26T20:00:00Z",
    ], env=env, check=True)

    # 5. Add a human note in Notes/ to demonstrate peaceful coexistence
    notes_dir = vault_root / "Notes"
    notes_dir.mkdir(exist_ok=True)
    (notes_dir / "Architecture Notes.md").write_text(
        "# Engineering & Architecture Notes\n\n"
        "Authored manually by engineering lead.\n\n"
        "## Links to System State\n"
        "- Workstation state: [[Generated/Systems/Kubuntu Workstation|Kubuntu Workstation]]\n"
        "- Project views: [[Generated/Views/Projects.base|Projects Base]]\n"
        "- Architecture Canvas: [[Generated/Computer Map.canvas|Interactive Canvas]]\n"
    )

    # 6. Verify vault
    print("Verifying vault integrity...")
    res = subprocess.run([
        str(binary), "vault-verify",
        "--config", str(synth_cfg),
        "--generated-root", str(gen_root),
    ], env=env, check=True, stdout=subprocess.PIPE, text=True)
    print("Vault verify output:", res.stdout.strip())

    # Clean up temporary synth directory so only clean Obsidian vault remains
    shutil.rmtree(synth_dir)

    print(f"\nSuccessfully generated demonstration vault at:\n  {vault_root}")

if __name__ == "__main__":
    generate_demo_vault()

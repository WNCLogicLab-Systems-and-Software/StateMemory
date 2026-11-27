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

import argparse
import json
import os
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path


def generate_demo_vault(target_vault: Path, force: bool = False):
    repo_root = Path(__file__).resolve().parent.parent.parent
    gen_root = target_vault / "Generated"
    binary = repo_root / "v2" / "target" / "debug" / "statememoryd"

    if not binary.is_file():
        raise FileNotFoundError(f"Binary not found at {binary}. Build it first with 'cargo build'.")

    # Safety: do not delete existing vault without --force
    if target_vault.exists() and any(target_vault.iterdir()):
        if not force:
            print(
                f"Error: Target vault directory exists and is not empty: {target_vault}\n"
                "Pass --force to overwrite an existing demonstration vault.",
                file=sys.stderr,
            )
            sys.exit(1)
        shutil.rmtree(target_vault)

    target_vault.mkdir(parents=True, exist_ok=True)

    # Use a separate temporary directory for synthetic workspace to protect vault structure
    with tempfile.TemporaryDirectory(prefix="sm_synth_workspace_") as synth_tmp:
        synth_dir = Path(synth_tmp)
        synth_projects = synth_dir / "projects"
        synth_db = synth_dir / "statememory.db"
        synth_cfg = synth_dir / "config.json"
        synth_meta = synth_dir / "projects.json"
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
        print(f"Provisioning demo vault at {target_vault}...")
        subprocess.run([
            str(binary), "vault-init",
            "--vault", str(target_vault),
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
        notes_dir = target_vault / "Notes"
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

    print(f"\nSuccessfully generated demonstration vault at:\n  {target_vault}")


def main():
    parser = argparse.ArgumentParser(description="Generate an isolated demonstration Obsidian vault.")
    parser.add_argument(
        "--target-vault",
        type=Path,
        default=None,
        help="Target directory for demonstration vault (defaults to separate synthetic fixture directory)",
    )
    parser.add_argument(
        "--force",
        action="store_true",
        help="Allow overwriting target vault directory if it already exists",
    )
    args = parser.parse_args()

    repo_root = Path(__file__).resolve().parent.parent.parent
    if args.target_vault:
        target = args.target_vault.resolve()
    else:
        target = (repo_root / "v2" / "target" / "synthetic_demo_vault").resolve()

    generate_demo_vault(target, force=args.force)


if __name__ == "__main__":
    main()

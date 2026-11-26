#!/usr/bin/env python3
"""
StateMemory Production Safe Backup Tool
Performs a live, SQLite-consistent backup and captures configurations,
binaries, systemd services, generated views, and exports with cryptographic manifests.
"""

import hashlib
import json
import os
import shutil
import sqlite3
import sys
from datetime import datetime, timezone
from pathlib import Path

def compute_sha256(path: Path) -> str:
    h = hashlib.sha256()
    with open(path, "rb") as f:
        while chunk := f.read(65536):
            h.update(chunk)
    return h.hexdigest()

def backup_sqlite(src_path: Path, dst_path: Path) -> dict:
    dst_path.parent.mkdir(parents=True, exist_ok=True)
    # Open source in read-only mode via URI
    src_uri = f"file:{src_path.resolve()}?mode=ro"
    src_conn = sqlite3.connect(src_uri, uri=True)
    dst_conn = sqlite3.connect(dst_path)
    
    with dst_conn:
        src_conn.backup(dst_conn, pages=100)
    
    dst_conn.close()
    src_conn.close()
    
    # Run integrity check on the copy
    verify_conn = sqlite3.connect(dst_path)
    cur = verify_conn.cursor()
    cur.execute("PRAGMA integrity_check;")
    check_result = cur.fetchone()[0]
    
    cur.execute("SELECT name FROM sqlite_master WHERE type='table';")
    tables = [r[0] for r in cur.fetchall()]
    
    counts = {}
    for t in tables:
        cur.execute(f"SELECT count(*) FROM {t};")
        counts[t] = cur.fetchone()[0]
        
    cur.execute("SELECT version FROM schema_version;")
    v1_version = cur.fetchone()[0]
    cur.execute("SELECT version FROM v2_schema_version;")
    v2_version = cur.fetchone()[0]
    verify_conn.close()
    
    return {
        "integrity_check": check_result,
        "tables": tables,
        "counts": counts,
        "schema_version": v1_version,
        "v2_schema_version": v2_version,
        "size_bytes": dst_path.stat().st_size,
        "sha256": compute_sha256(dst_path),
    }

def perform_backup(target_dir: Path):
    target_dir = target_dir.resolve()
    target_dir.mkdir(parents=True, exist_ok=True)
    now_iso = datetime.now(timezone.utc).isoformat()
    
    manifest = {
        "timestamp": now_iso,
        "backup_destination": str(target_dir),
        "files": [],
        "database_metadata": None,
    }
    
    # 1. Database
    db_src = Path.home() / ".local/state/logiclab/statememory/statememory.db"
    db_dst = target_dir / "database/statememory.db"
    if db_src.exists():
        print(f"Backing up SQLite database from {db_src} -> {db_dst}...")
        db_meta = backup_sqlite(db_src, db_dst)
        manifest["database_metadata"] = db_meta
        manifest["files"].append({
            "category": "database",
            "source": str(db_src),
            "relative_path": "database/statememory.db",
            "size_bytes": db_meta["size_bytes"],
            "sha256": db_meta["sha256"],
        })
    else:
        print(f"WARNING: Database not found at {db_src}")
        
    # Copy historical DB snapshots if present
    state_dir = Path.home() / ".local/state/logiclab/statememory"
    for extra_db in state_dir.glob("statememory.db.*"):
        if extra_db.is_file():
            dst = target_dir / "database" / extra_db.name
            shutil.copy2(extra_db, dst)
            manifest["files"].append({
                "category": "database_snapshot",
                "source": str(extra_db),
                "relative_path": f"database/{extra_db.name}",
                "size_bytes": dst.stat().st_size,
                "sha256": compute_sha256(dst),
            })
            
    # 2. Configuration
    config_dir = Path.home() / ".config/logiclab/statememory"
    for cfg in ["config.json", "projects.json"]:
        p = config_dir / cfg
        if p.exists():
            dst = target_dir / "config" / cfg
            dst.parent.mkdir(parents=True, exist_ok=True)
            shutil.copy2(p, dst)
            manifest["files"].append({
                "category": "config",
                "source": str(p),
                "relative_path": f"config/{cfg}",
                "size_bytes": dst.stat().st_size,
                "sha256": compute_sha256(dst),
            })
            
    # 3. Binaries
    libexec_dir = Path.home() / ".local/libexec/logiclab-statememory"
    for bin_name in ["statememoryd", "statememoryd.pre-rejection-provenance"]:
        p = libexec_dir / bin_name
        if p.exists():
            dst = target_dir / "bin" / bin_name
            dst.parent.mkdir(parents=True, exist_ok=True)
            shutil.copy2(p, dst)
            manifest["files"].append({
                "category": "binary",
                "source": str(p),
                "relative_path": f"bin/{bin_name}",
                "size_bytes": dst.stat().st_size,
                "sha256": compute_sha256(dst),
            })
            
    # 4. Systemd services
    systemd_dir = Path.home() / ".config/systemd/user"
    for unit_name in [
        "logiclab-statememory-observer.service",
        "logiclab-statememory-scan.service",
        "logiclab-statememory-scan.timer",
    ]:
        p = systemd_dir / unit_name
        if p.exists():
            dst = target_dir / "systemd" / unit_name
            dst.parent.mkdir(parents=True, exist_ok=True)
            shutil.copy2(p, dst)
            manifest["files"].append({
                "category": "systemd",
                "source": str(p),
                "relative_path": f"systemd/{unit_name}",
                "size_bytes": dst.stat().st_size,
                "sha256": compute_sha256(dst),
            })
            
    # 5. Exports
    export_dir = state_dir / "export"
    for exp_name in ["current-v1.json", "current-v2.json"]:
        p = export_dir / exp_name
        if p.exists():
            dst = target_dir / "export" / exp_name
            dst.parent.mkdir(parents=True, exist_ok=True)
            shutil.copy2(p, dst)
            manifest["files"].append({
                "category": "export",
                "source": str(p),
                "relative_path": f"export/{exp_name}",
                "size_bytes": dst.stat().st_size,
                "sha256": compute_sha256(dst),
            })
            
    # 6. Obsidian vault generated files and vault configuration
    vault_root = Path.home() / "Knowledge/LogicLab"
    obsidian_dir = vault_root / ".obsidian"
    if obsidian_dir.exists():
        dst_obs = target_dir / "vault/.obsidian"
        shutil.copytree(obsidian_dir, dst_obs, dirs_exist_ok=True)
        for root, _, files in os.walk(dst_obs):
            for file in files:
                fp = Path(root) / file
                rel = fp.relative_to(target_dir)
                src = vault_root / rel.relative_to("vault")
                manifest["files"].append({
                    "category": "vault_config",
                    "source": str(src),
                    "relative_path": str(rel),
                    "size_bytes": fp.stat().st_size,
                    "sha256": compute_sha256(fp),
                })
                
    generated_dir = vault_root / "Generated"
    if generated_dir.exists():
        dst_gen = target_dir / "vault/Generated"
        shutil.copytree(generated_dir, dst_gen, dirs_exist_ok=True)
        for root, _, files in os.walk(dst_gen):
            for file in files:
                fp = Path(root) / file
                rel = fp.relative_to(target_dir)
                src = vault_root / rel.relative_to("vault")
                manifest["files"].append({
                    "category": "vault_generated",
                    "source": str(src),
                    "relative_path": str(rel),
                    "size_bytes": fp.stat().st_size,
                    "sha256": compute_sha256(fp),
                })
                
    # Write manifest.json
    manifest_path = target_dir / "manifest.json"
    with open(manifest_path, "w", encoding="utf-8") as f:
        json.dump(manifest, f, indent=2)
    print(f"Backup complete. Manifest written to {manifest_path}")
    print(f"Total files backed up: {len(manifest['files'])}")
    return manifest

def verify_restoration(backup_dir: Path, restore_dir: Path) -> bool:
    print(f"Verifying restoration from {backup_dir} into {restore_dir}...")
    manifest_path = backup_dir / "manifest.json"
    if not manifest_path.exists():
        raise FileNotFoundError(f"Manifest missing at {manifest_path}")
        
    with open(manifest_path, "r", encoding="utf-8") as f:
        manifest = json.load(f)
        
    restore_dir.mkdir(parents=True, exist_ok=True)
    
    # 1. Verify all backed up files match checksums
    for item in manifest["files"]:
        rel = item["relative_path"]
        backup_file = backup_dir / rel
        if not backup_file.exists():
            print(f"FAIL: Backup file {backup_file} does not exist!")
            return False
        csum = compute_sha256(backup_file)
        if csum != item["sha256"]:
            print(f"FAIL: Checksum mismatch on {backup_file}: expected {item['sha256']}, got {csum}")
            return False
            
    # 2. Test SQLite restoration and database operations in restored location
    db_backup = backup_dir / "database/statememory.db"
    db_restored = restore_dir / "statememory.db"
    shutil.copy2(db_backup, db_restored)
    
    conn = sqlite3.connect(db_restored)
    cur = conn.cursor()
    cur.execute("PRAGMA integrity_check;")
    res = cur.fetchone()[0]
    if res != "ok":
        print(f"FAIL: Restored DB integrity check failed: {res}")
        return False
        
    expected_meta = manifest.get("database_metadata", {})
    expected_counts = expected_meta.get("counts", {})
    for table, count in expected_counts.items():
        cur.execute(f"SELECT count(*) FROM {table};")
        restored_count = cur.fetchone()[0]
        if restored_count != count:
            print(f"FAIL: Row count mismatch in table {table}: expected {count}, got {restored_count}")
            return False
            
    # Verify write capability to restored database (does not touch production)
    cur.execute("CREATE TABLE _restore_verification (id INTEGER PRIMARY KEY, note TEXT);")
    cur.execute("INSERT INTO _restore_verification (note) VALUES ('restoration-verified');")
    conn.commit()
    cur.execute("SELECT note FROM _restore_verification;")
    if cur.fetchone()[0] != "restoration-verified":
        print("FAIL: Write test to restored database failed")
        return False
    cur.execute("DROP TABLE _restore_verification;")
    conn.commit()
    conn.close()
    
    print("Restoration integrity verification PASSED successfully.")
    return True

if __name__ == "__main__":
    if len(sys.argv) < 2:
        print("Usage: safe_backup.py <backup_dir> [--verify-restore <restore_dir>]")
        sys.exit(1)
        
    backup_path = Path(sys.argv[1])
    manifest = perform_backup(backup_path)
    
    if "--verify-restore" in sys.argv:
        idx = sys.argv.index("--verify-restore")
        restore_path = Path(sys.argv[idx + 1])
        ok = verify_restoration(backup_path, restore_path)
        if not ok:
            sys.exit(1)

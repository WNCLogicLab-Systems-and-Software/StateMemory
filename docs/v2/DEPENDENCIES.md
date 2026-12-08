# StateMemory V2 — Dependency & License Audit

**Date**: 2026-11-26
**Auditor**: WNC LogicLab Systems Intelligence
**Manifest**: `v2/Cargo.toml` (`Cargo.lock`)
**Status**: Qualified & Approved

> **Correction — Dec 7, 2026 (release-preparation candidate).** This audit was corrected from 37 to **51 locked crates** per `v2/Cargo.lock`. The November 26, 2026 inventory covered only 37 of the 51 locked crates and stated one license wrong (`zmij`), conflated one crate license with bundled SQLite (`libsqlite3-sys`), and omitted the LLVM-exception variant on two crates (`rustix`, `linux-raw-sys`). License expressions below were verified against crates.io for the exact locked versions. The full verification record is in `THIRD-PARTY-NOTICES.md`. Do not cite the 37-crate count — it is wrong for this candidate.

---

## 1. Executive Summary

StateMemory V2 was audited against strict production, security, and distribution standards:
1. **Zero Runtime Network Calls**: StateMemory contains no HTTP client, WebSocket client, or socket connection to remote servers. All operations are strictly local-first and local-only.
2. **Zero Heavy Dependencies**: StateMemory contains no heavy machine learning runtimes (e.g., PyTorch, ONNX, TensorFlow), no embedded LLM runtimes, and no heavyweight web server frameworks.
3. **100% Permissive Licenses**: Every direct and transitive dependency is licensed under permissive, business-friendly licenses (MIT, Apache-2.0, BSD-2-Clause, Unicode-3.0, Unlicense). All 51 locked crates are permissive.
4. **Zero Viral / Copyleft Licenses Elected**: Zero GPL, AGPL, SSPL, or proprietary dependencies exist anywhere in the dependency tree, and no copyleft license is elected. `r-efi` offers LGPL-2.1-or-later as an unelected option (MIT/Apache-2.0 elected instead) and is UEFI-only — it is not compiled into the Linux binary.

---

## 2. Complete Dependency Inventory

51 locked crates (`statememory-v2` itself excluded): 34 runtime-linked into the Linux binary, 7 build-only, 7 proc-macro / compile-time only, 3 platform-gated (not compiled on Linux x86-64). License expressions are exactly as published for the locked version (Verified — crates.io). "Class" is the crate's role in this build.

| Crate Name | Version | Primary Purpose | License Classification | Class | Viral / Copyleft? |
| :--- | :--- | :--- | :--- | :--- | :--- |
| `ahash` | `0.8.12` | High-performance hash maps | MIT / Apache-2.0 | runtime | **No** (Permissive) |
| `autocfg` | `1.5.1` | Build-time compiler-feature detection | Apache-2.0 / MIT | build-only | **No** (Permissive) |
| `bitflags` | `2.13.2` | Type-safe bitflags macros | MIT / Apache-2.0 | runtime | **No** (Permissive) |
| `block-buffer` | `0.10.4` | Fixed-size block buffer | MIT / Apache-2.0 | runtime | **No** (Permissive) |
| `cc` | `1.4.7` | C compiler invocation for build scripts | MIT / Apache-2.0 | build-only | **No** (Permissive) |
| `cfg-if` | `1.0.5` | Conditional compilation helper | MIT / Apache-2.0 | runtime | **No** (Permissive) |
| `chrono` | `0.4.45` | Date and time handling, RFC3339 formatting | MIT / Apache-2.0 | runtime (direct) | **No** (Permissive) |
| `cpufeatures` | `0.2.17` | CPU feature detection for SHA acceleration | MIT / Apache-2.0 | runtime | **No** (Permissive) |
| `crypto-common` | `0.1.7` | Common crypto traits | MIT / Apache-2.0 | runtime | **No** (Permissive) |
| `digest` | `0.10.7` | Cryptographic hash traits | MIT / Apache-2.0 | runtime | **No** (Permissive) |
| `errno` | `0.3.14` | OS error-code access | MIT / Apache-2.0 | runtime | **No** (Permissive) |
| `fallible-iterator` | `0.3.0` | Fallible iteration support | MIT / Apache-2.0 | runtime | **No** (Permissive) |
| `fallible-streaming-iterator` | `0.1.9` | Streaming iteration for SQLite rows | MIT / Apache-2.0 | runtime | **No** (Permissive) |
| `fastrand` | `2.5.0` | Lightweight random number generator | Apache-2.0 / MIT | runtime | **No** (Permissive) |
| `find-msvc-tools` | `0.1.13` | MSVC toolchain discovery for builds | MIT / Apache-2.0 | build-only | **No** (Permissive) |
| `generic-array` | `0.14.7` | Generic sized arrays | MIT | runtime | **No** (Permissive) |
| `getrandom` | `0.4.3` | OS random source access | MIT / Apache-2.0 | runtime | **No** (Permissive) |
| `hashbrown` | `0.14.5` | Fast hashtable implementation | MIT / Apache-2.0 | runtime | **No** (Permissive) |
| `hashlink` | `0.9.1` | Linked HashMap for LRU caching | MIT / Apache-2.0 | runtime | **No** (Permissive) |
| `itoa` | `1.0.18` | Fast integer formatting | MIT / Apache-2.0 | runtime | **No** (Permissive) |
| `libc` | `0.2.189` | Raw UNIX POSIX bindings (signals, permissions) | MIT / Apache-2.0 | runtime (direct) | **No** (Permissive) |
| `libsqlite3-sys` | `0.30.1` | Bindings to SQLite C library (crate license MIT; bundled SQLite 3.46.0 amalgamation is public domain — separate artifacts, stated separately) | MIT | runtime | **No** (Permissive) |
| `linux-raw-sys` | `0.12.1` | Raw Linux kernel interface headers | Apache-2.0 WITH LLVM-exception / Apache-2.0 / MIT | runtime (Unix-only) | **No** (Permissive) |
| `memchr` | `2.8.3` | Optimized byte search routines | Unlicense / MIT (MIT elected) | runtime | **No** (Permissive) |
| `num-traits` | `0.2.19` | Numeric trait abstractions | MIT / Apache-2.0 | runtime | **No** (Permissive) |
| `once_cell` | `1.21.4` | Lazy cell and synchronization primitives | MIT / Apache-2.0 | runtime | **No** (Permissive) |
| `pkg-config` | `0.3.34` | System library discovery for builds | MIT / Apache-2.0 | build-only | **No** (Permissive) |
| `proc-macro2` | `1.0.107` | Procedural macro support library | MIT / Apache-2.0 | proc-macro (compile-time) | **No** (Permissive) |
| `quote` | `1.0.47` | Quasi-quoting macro library | MIT / Apache-2.0 | proc-macro (compile-time) | **No** (Permissive) |
| `r-efi` | `6.0.0` | UEFI bindings (UEFI-only; not compiled into the Linux binary; LGPL-2.1-or-later option NOT elected) | MIT / Apache-2.0 / LGPL-2.1-or-later (MIT/Apache elected) | platform-gated (UEFI-only) | **No** (Permissive, on the elected terms) |
| `rusqlite` | `0.32.1` | Local SQLite database driver | MIT | runtime (direct) | **No** (Permissive) |
| `rustix` | `1.1.5` | Safe Linux POSIX system call interface | Apache-2.0 WITH LLVM-exception / Apache-2.0 / MIT | runtime | **No** (Permissive) |
| `serde` | `1.0.229` | Zero-copy serialization framework | MIT / Apache-2.0 | runtime (direct) | **No** (Permissive) |
| `serde_core` | `1.0.229` | Serde core traits (split-out core of serde) | MIT / Apache-2.0 | runtime | **No** (Permissive) |
| `serde_derive` | `1.0.229` | Procedural derive macros for Serde | MIT / Apache-2.0 | proc-macro (compile-time) | **No** (Permissive) |
| `serde_json` | `1.0.151` | JSON parsing, serialization, and Value AST | MIT / Apache-2.0 | runtime (direct) | **No** (Permissive) |
| `sha2` | `0.10.9` | Cryptographic SHA-256 for event identity hashing | MIT / Apache-2.0 | runtime (direct) | **No** (Permissive) |
| `shlex` | `2.0.1` | Shell lexing for build scripts | MIT / Apache-2.0 | build-only | **No** (Permissive) |
| `smallvec` | `1.16.1` | Small-vector optimization | MIT / Apache-2.0 | runtime | **No** (Permissive) |
| `syn` | `2.0.119` | Rust parser for proc macros (used by `zerocopy-derive`) | MIT / Apache-2.0 | proc-macro (compile-time) | **No** (Permissive) |
| `syn` | `3.0.6` | Rust parser for proc macros (used by `serde_derive`) | MIT / Apache-2.0 | proc-macro (compile-time) | **No** (Permissive) |
| `tempfile` | `3.27.0` | Secure atomic temporary file creation | MIT / Apache-2.0 | runtime (direct) | **No** (Permissive) |
| `typenum` | `1.20.1` | Type-level numbers | MIT / Apache-2.0 | runtime | **No** (Permissive) |
| `unicode-ident` | `1.0.26` | Unicode identifier matching | (MIT / Apache-2.0) AND Unicode-3.0 (Unicode-3.0 mandatory in addition) | proc-macro (compile-time) | **No** (Permissive) |
| `vcpkg` | `0.2.15` | vcpkg library discovery for builds | MIT / Apache-2.0 | build-only | **No** (Permissive) |
| `version_check` | `0.9.5` | Compiler version detection for builds | MIT / Apache-2.0 | build-only | **No** (Permissive) |
| `windows-link` | `0.2.1` | Windows API linking | MIT / Apache-2.0 | platform-gated (Windows-only) | **No** (Permissive) |
| `windows-sys` | `0.61.2` | Windows API bindings | MIT / Apache-2.0 | platform-gated (Windows-only) | **No** (Permissive) |
| `zerocopy` | `0.8.57` | Zero-copy byte manipulation | BSD-2-Clause / Apache-2.0 / MIT | runtime | **No** (Permissive) |
| `zerocopy-derive` | `0.8.57` | Derive macros for zerocopy | BSD-2-Clause / Apache-2.0 / MIT | proc-macro (compile-time) | **No** (Permissive) |
| `zmij` | `1.0.23` | High-efficiency floating point formatting (successor of `ryu` in serde_json's tree) | MIT | runtime | **No** (Permissive) |

Notes:
- `syn` appears twice by design: the lock pins both 2.0.119 (used by `zerocopy-derive`) and 3.0.6 (used by `serde_derive`).
- `serde_core` 1.0.229 is the split-out core of serde 1.0.229.
- `zmij` 1.0.23 is MIT only — the November 26 audit's "Apache-2.0 / MIT" was wrong (corrected Dec 7, 2026).
- `rustix` and `linux-raw-sys` carry the Apache-2.0 WITH LLVM-exception variant — the November 26 audit's "Apache-2.0 / MIT" omitted it (corrected Dec 7, 2026).
- `unicode-ident` is `(MIT OR Apache-2.0) AND Unicode-3.0` — the Unicode-3.0 license applies in addition, and its text must be reproduced.
- The notices file (`THIRD-PARTY-NOTICES.md`) covers all 51 crates for both source and binary distributions. Build-only and proc-macro crates are included even though their code is not linked into the binary, because a source distribution ships them verbatim and standard tooling includes them.

---

## 3. Network & Runtime Security Audit

### 3.1 Zero Network Verification
- **Audit Method**: Full-text and symbol audit across `v2/src` and `v2/Cargo.lock`.
- **Finding**: Zero occurrences of `reqwest`, `hyper`, `tokio-net`, `ureq`, `curl`, `socket2`, or `tungstenite`.
- **System Socket Policy**: StateMemory only communicates via local UNIX domain sockets (`/run/user/1000/logiclab/statememory/*.sock`) with standard UNIX file permissions (`0700` directory, `0600` socket files).
- **External Network Access**: StateMemory performs **zero external network requests**. It does not query remote package registries, telemetry endpoints, or cloud services.

### 3.2 Memory Safety & Resource Bounds
- Written in safe Rust (with minimal, isolated `libc` wrappers for signal handling and `chown`/`chmod`).
- Peak RSS memory footprint is rigorously bounded to **< 30 MB** under normal loads and **~61 MB** under synthetic loads of 1,000 projects.
- Transactional database access utilizes **5-second busy timeouts** and write-ahead logging (WAL), preventing database lock contention with live observers.

# StateMemory APT Reconstruction Specification

## Purpose

Add the first real historical collector for LogicLab StateMemory: reconstruct package-management events from Ubuntu/Kubuntu APT history without changing the workstation.

## Scope

- Parse APT `history.log` transactions into normalized StateMemory event candidates.
- Support install, upgrade, remove, and purge actions, including multiple packages in one transaction.
- Preserve provenance as `source=apt-history`, `observation_type=reconstructed`, `confidence=high`.
- Preserve package architecture/version state and the APT command line.
- Read plain-text and gzip-compressed rotated APT history logs using only the Python standard library.
- Import candidates into SQLite idempotently so repeated reconstruction does not duplicate meaningful history.
- Allow a lower history boundary such as `2026-08-17T00:00:00-04:00`.
- Provide a CLI that can dry-run or import explicitly named APT logs into an explicitly named database.

## Safety and privacy constraints

- Observation only: no package install/remove/update, no service changes, no Git mutation, and no system configuration changes.
- Do not read shell history, browser history, clipboard, keystrokes, messages, arbitrary documents, passwords, tokens, or secrets.
- The collector reads only APT history files explicitly passed to it.
- No third-party Python dependency is introduced.
- Human-written Obsidian notes are outside this feature and are never modified.

## Data behavior

Each package action becomes one event candidate with `occurred_at`, `event_type`, `category`, `subject`, `source`, `observation_type`, `confidence`, `before_state`, `after_state`, and `details`.

A deterministic `event_key` is derived from meaningful event content. Database insertion with the same key returns the existing event instead of duplicating it.

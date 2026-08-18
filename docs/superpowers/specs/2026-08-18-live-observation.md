# StateMemory Live Observation Design

## Goal

Turn StateMemory from reconstruction-only history into a bounded live observer for project/Git state and development-runtime state, while keeping all actions read-only and generating only approved Obsidian files under `Generated/`.

## Boundaries

StateMemory may inspect `~/Projects` directory names, the existence of known project manifests, Git metadata, executable paths, and safe `--version` output. It must not read arbitrary source/document contents, shell history, browser history, clipboard data, messages, secrets, tokens, or keystrokes. Git status output may be reduced to a dirty/clean boolean and filenames must not be stored.

StateMemory must not install, remove, update, clean, move, reconfigure, or mutate Git repositories. All subprocesses use fixed argument arrays without a shell.

## Storage

Schema version 2 adds `observed_states`, a current-state table keyed by `(state_type, subject)`. Existing event history remains intact. Each direct observation is compared with the current stored state; identical state creates no event. New or changed state creates one `observed` event with `confidence=direct`, then replaces the current state row.

The existing `snapshots` table remains reserved for the later retention/checkpoint subsystem.

## Project observation

Scan one directory level under configured `projects_root`. Record project name/path, detected project types based only on known manifest filenames, and bounded Git metadata: repository yes/no, branch, HEAD commit SHA, last commit timestamp, sanitized origin remote, and dirty/clean status. Remote URL userinfo is removed before storage.

## Runtime observation

Inspect known executable names across PATH. Store each visible instance separately with logical runtime name, executable path, resolved real path, first-line version output, scope, and a bounded provenance hint inferred from the path. Initial runtime set: Git, Python 3, Node, npm, rustc, Cargo, GitHub CLI, Ollama, and Godot.

## Change events

First project observation: `project_discovered`.
Changed project state: `project_state_changed`.
First runtime observation: `runtime_discovered`.
Changed runtime state: `runtime_state_changed`.
Unchanged observations create no event.

## Generated views

After a non-dry scan, regenerate only:

- `Generated/Projects/Dashboard.md`
- `Generated/Systems/Kubuntu Workstation.md`

No file outside configured `generated_root` is written.

## CLI

Add `statememory scan` with existing config/database defaults plus explicit overrides for project root, generated root, observation timestamp, and dry-run. `--dry-run` performs observation but creates no database and writes no generated files.

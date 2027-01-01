# release

## Overview

Release version synchronization and verification utility ensuring all JavaScript, Tauri, Rust, and Android manifests share a single consistent SemVer version and deterministic Android `versionCode`.

## Interface

- [`sync_version.py`](./sync_version.py): Stdlib-only CLI and module (`--set VERSION` or `--check VERSION`, optional `--root PATH`):
  - `ParsedSemVer` (dataclass): `major`, `minor`, `patch`, `prerelease`, and `.semver` property.
  - `parse_semver(raw)`: Strict SemVer parser allowing optional leading `v` and prerelease identifiers.
  - `compute_android_version_code(semver)`: Computes monotonic integer `major * 1_000_000 + minor * 10_000 + patch * 100 + rank` (`alpha` 10–29, `beta` 30–59, `rc` 60–98, other prerelease 50, stable 99).
  - `sync_versions(root, raw_version, check_only=False)`: Checks or updates `package.json`, `package-lock.json` (top-level and `packages[""]`), `pwa/package.json`, `pwa/package-lock.json`, `src-tauri/tauri.conf.json`, `src-tauri/Cargo.toml` (`[package].version`), `src-tauri/Cargo.lock` (`cadence-core` package entry), and `pwa/android/app/build.gradle` (`versionCode` and `versionName`).
  - Exit codes: `0` (matched / synced), `1` (drift detected in `--check` mode), `2` (invalid SemVer, missing field, or I/O/JSON error).

## Invariants

- Minor and patch components must be `< 100` for collision-free Android `versionCode` encoding.
- Existing line endings (`\r\n` vs `\n`) are preserved on every rewritten manifest via `_read_text_and_newline` / `_write_text_with_newline`.
- `--check` performs zero writes and reports every mismatched manifest path.
- Only the `cadence-core` package block in `src-tauri/Cargo.lock` and `[package]` section in `src-tauri/Cargo.toml` are edited.

## Side Effects

- `--set` rewrites up to 8 manifest/lock files in place under `--root` (default: repository root) when drift is detected.
- `--check` is read-only.

## Verification

- Release script unit tests: `python -m unittest discover -s scripts/release -p "test_*.py"`
- Dry-run check example: `python scripts/release/sync_version.py --check <version>`
- Repository frontend baseline: `npm test`

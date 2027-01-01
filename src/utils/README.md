# utils

## Overview
Focused frontend display utility helpers, currently formatting Engine storage and SMB share paths for user-facing display.

## Interface
- `formatEngineDisplayPath(rawPath, smbShares)` (`enginePathDisplay.ts`): Converts internal Core mount paths (e.g., `/tmp/cadence-mounts/smb_...`) into user-facing `//server/share/...` UNC paths.
- `formatEngineDisplayName(rawPath, fallbackName, smbShares)` (`enginePathDisplay.ts`): Resolves internal Core mount root names to the configured SMB share `displayName` or `share` name (or final path segment).
- `isSmbBackedPath(rawPath, smbShares)` (`enginePathDisplay.ts`): Returns true if `rawPath` starts with `\\` / `//` or resides under a known SMB share `mountPath`.

## Invariants
- Unmatched paths are returned unchanged (`formatEngineDisplayPath`) or reduced only to their leaf segment when `fallbackName` contains separators (`formatEngineDisplayName`).
- Matching checks exact `share.mountPath` or `${share.mountPath}/` prefix so similarly named sibling mount directories do not collide.

## Side Effects
- None (pure string formatting utilities).

## Verification
- Run: `npm test`

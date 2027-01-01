# Engine

## Overview
UI components for connecting Cadence to a remote or local Cadence Playback Engine and browsing/watching Engine-side storage directories (including mapped SMB shares).

## Interface
- `EngineConnectionGate` (`EngineConnectionGate.tsx`): Full-screen connection gate showing startup retry progress, saved Engine profiles (`connect`, `remove`), LAN-discovered nodes, manual URL probing (`probeAndStageAddress`), and connection-detail disclosures (`isLoopbackEngineUrl`, HTTPS fingerprint status).
- `EngineFolderBrowser` (`EngineFolderBrowser.tsx`): Directory browser over `engineClient.fsBrowse(path)` with breadcrumb history, SMB share display formatting (`formatEngineDisplayName` / `formatEngineDisplayPath`), and one-click `Add & Scan` / `Rescan` actions.

## Invariants
- `EngineFolderBrowser` disables non-directory or unreadable entries in the button UI (`disabled={!entry.isDir || !entry.readable}`), while `handleOpenDir` guards `if (!entry.isDir) return`. Newly added Engine folders are registered with `scanMode: 'auto_idle'` followed by an incremental scan (`forceFull: false`).
- `EngineConnectionGate` cancels any active startup auto-connect loop (`engine.cancelStartupConnection()`) before manual probe, saved-core connect, or discovery switching.

## Side Effects
- Invokes `EngineControllerContext` methods (`probeAndStageAddress`, `switchToSavedCore`, `retryStartupConnection`, `discoverCores`, `removeSavedCore`, `cancelStartupConnection`).
- Calls `engineClient.fsBrowse`, `engineClient.addFolder`, and `engineClient.scanFolders`, and emits optional toast messages.

## Verification
- Run: `npm test`

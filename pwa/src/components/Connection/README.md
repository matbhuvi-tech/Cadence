# Connection

## Overview
Engine pairing, diagnostics, UPnP stream pacing, and watched-library folder management UI for the Cadence Remote PWA. Supports native Android mDNS discovery, QR code pairing, manual host/PIN setup, certificate fingerprint review, recommendation service pairing, and support report submission.

## Interface
- `PairingView` (`PairingView.tsx`): Handles LAN discovery (`discoverLanDesktops`), QR scanning (`scanPairingQrCode`), saved profile selection, manual HTTPS/HTTP host+PIN entry (`local` or `core` engines), certificate untrusted/mismatch confirmation, and active-playback engine switch disposition (`'leave_core_playing' | 'stop_before_switch'`).
- `DiagnosticsSheet` (`DiagnosticsSheet.tsx`): Slide-over sheet displaying connection state, pinned fingerprint, lock-screen controls toggle, connection diagnostics runner, alternate endpoint probe, PIN update/trust actions, output device switching, Core renderer pacing settings, recommendation service pairing/language configuration, Android notification/battery shortcuts, and support report builder/submission.
- `LibraryFoldersSheet` (`LibraryFoldersSheet.tsx`): Modal for browsing directories on a Core engine, listing/adding/removing watched folders (`scanMode?: 'manual' | 'startup'`), triggering scans, and polling active scan status (`queued`/`running`).
- `PacingSettings` (`PacingSettings.tsx`): Collapsible settings panel controlling the global UPnP stream pacer switch and per-renderer pacing parameters (`initialOverfeedMultiplier`, `maxOverfeedMultiplier`, `relativeWndDipPct`, `initialLeadTargetMs`, `initialFillLeadMs`, `lockCruiseOnFillOrBackoff`, `retransOnlyBackoff`) with Ethernet/Wi-Fi recommendations.

## Invariants
- `PacingSettings` enables per-renderer pacing inputs only when `output?.transport === 'upnp'` and requires explicit save after loading Ethernet/Wi-Fi recommendations (notes fixed `1.18` initial fill multiplier).
- `LibraryFoldersSheet` clears scan polling timers on unmount, close, or when scan status leaves `'queued' | 'running'`, and dismisses on `Escape`.
- `PairingView` cancels any active fallback QR scan on unmount and gates untrusted/mismatched TLS certificates through explicit user confirmation (`pendingCert`) before trusting a fingerprint.
- `DiagnosticsSheet` delegates transport/TLS operations and recommendation pairing to service/platform helpers without performing audio decoding.

## Side Effects
- Calls native Android Capacitor bridge APIs (`discoverLanDesktops`, `probeCadenceServer`, `scanPairingQrCode`, `cancelFallbackQrScan`, `syncNativeServerProfile`, `CadenceRemote`).
- Issues Core RPC calls via `createPwaCoreClient` and parent callbacks (`onBrowseDirectory`, `onListFolders`, `onAddFolder`, `onRemoveFolder`, `onScanFolder`, `onGetScanStatus`).
- Reads/writes recommendation settings (`recommendationSettings`), saved server profiles (`serverProfiles`), and submits mobile support reports (`submitMobileSupportReport`).
- Registers `keydown` (`Escape`) listeners and bounded `setTimeout` scan-status poll timers.

## Verification
- Run: `npm test`

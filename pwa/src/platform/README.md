# platform

## Overview
Capacitor native bridge layer (`cadenceBridge.ts`) adapting Android native plugin methods (`CadenceRemote`, `@capacitor/app`, `@capacitor-mlkit/barcode-scanning`) for the PWA with web `fetch`/browser fallbacks where applicable.

## Interface
- `CadenceRemote` plugin registration (`registerPlugin<CadenceRemoteNativePlugin>('CadenceRemote')`) and `CapApp` re-export.
- `NativeHttpResponse`: Typed response envelope returned by native HTTP/recommendation requests.
- `isNativeAndroid()`: Returns true only when `Capacitor.isNativePlatform() && Capacitor.getPlatform() === 'android'`.
- `syncNativeServerProfile(profile)`: Syncs active URL, token, certificate fingerprint, and `trustInsecure` flag to `CadencePinnedStore` on Android.
- `syncCoreNativeMediaSession(options)`: Pushes Core playback metadata/state to the native Android foreground media session.
- `probeCadenceServer(...)`: Probes local or Core desktop servers (uses `CadenceRemote.probeServer` on Android or `fetch` `/healthz` + hello in web mode).
- `nativeOrFetchHttp(...)`: Routes HTTP requests through native pinned-TLS OkHttp on Android or `fetch` on web.
- `nativeRecommendationRequest(...)`: Routes recommendation HTTP/binary requests natively (supporting fingerprint pinning and opt-in LAN TOFU).
- `discoverLanDesktops(...)`: Runs Android mDNS discovery for paired Cadence services.
- `getAndroidNetworkDiagnostics()`: Reports network/Wi-Fi/VPN/battery/notification state.
- `scanPairingQrCode(...)` / `cancelFallbackQrScan()`: MLKit barcode scanner integration for pairing QR codes.

## Invariants
- Native-only sync helpers (`syncNativeServerProfile`, `syncCoreNativeMediaSession`) guard on `isNativeAndroid()` and no-op safely in web browsers; `nativeRecommendationRequest` has no `isNativeAndroid()` guard and invokes `CadenceRemote.recommendationRequest(options)` unconditionally.
- Web fallback `probeCoreNodeServer` enforces explicit request timeouts via `AbortController` and `window.setTimeout`, clearing timers in `finally`.
- `syncCoreNativeMediaSession` treats OS foreground-service restrictions as non-fatal.

## Side Effects
- Invokes Capacitor native plugin IPC (`CadenceRemote`, `BarcodeScanner`, `CapApp`), emits/listens for native plugin events (`socketOpen`, `socketEvent`, `socketClosed`, `socketFailure`, `serviceDiscovered`), and executes `fetch` requests in browser mode.

## Verification
- Run: `npm test`

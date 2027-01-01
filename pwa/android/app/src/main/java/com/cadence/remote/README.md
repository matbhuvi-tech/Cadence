# com.cadence.remote

## Overview
Native Android Capacitor plugin, foreground media session service, pinned-TLS OkHttp transport, and custom WebView client backing the Cadence Remote mobile app (`applicationId "com.cadence.remote"`). Provides lock-screen/notification playback controls without looping silent WebView audio, mDNS discovery, certificate/SPKI pinning for private LAN hosts, and background Wi-Fi radio quiescence when idle.

## Interface
- `MainActivity`: Extends Capacitor `BridgeActivity`, registers `CadenceRemotePlugin`, and installs `CadenceWebViewClient` on the bridge.
- `CadenceRemotePlugin` (`@CapacitorPlugin(name = "CadenceRemote")`):
  - `setServerProfile(PluginCall)`: Validates server URI scheme/host via `CadencePinnedStore.isAllowedServerUri` and updates the active profile.
  - `probeServer(PluginCall)`: Probes local or Core (`engineKind: "core"`, `/healthz`) desktop endpoints with pinned TLS and reports reachability, auth status, and observed certificate fingerprint.
  - `httpRequest(PluginCall)` / `recommendationRequest(PluginCall)`: Native HTTP request methods bypassing WebView CORS limits (`recommendationRequest` strictly enforces `https://`, defaults `Origin` to `https://localhost`, and applies certificate pinning or opt-in LAN TOFU).
  - `connectSocket(PluginCall)` / `sendSocketCommand(PluginCall)` / `disconnectSocket(PluginCall)`: Manages the shared WebSocket through `CadenceRemoteStateHolder` and relays `socketOpen`, `socketEvent`, `socketClosed`, and `socketFailure` events to JS.
  - `setBackgroundMode(PluginCall)` / `setMediaSessionEnabled(PluginCall)` / `syncCoreMediaSession(PluginCall)`: Coordinates background socket mode and foreground media session lifecycle.
  - `discoverServers(PluginCall)`: mDNS discovery for `_cadence._tcp.` and `_cadence-core._tcp.`.
  - `getNetworkDiagnostics(PluginCall)` / `requestNotificationPermission(PluginCall)` / `openBatterySettings(PluginCall)`: Network inspection, Android 13+ notification permission (`POST_NOTIFICATIONS`), and battery settings helpers.
- `CadenceRemoteStateHolder`: Shared static state and single-threaded `IO_EXECUTOR` WebSocket bridge between the Capacitor UI and `CadenceMediaService`.
  - Types: `SocketObserver`, `ServiceObserver`, `PlaybackSnapshot`.
  - Methods: `initContext`, `setSocketObserver`, `setServiceObserver`, `setMediaSessionEnabled`, `isMediaSessionEnabled`, `setBackgroundMode`, `connectSocket`, `sendCommandJson`, `updateCorePlaybackSnapshot`, `dispatchPlaybackControl`, `disconnectSocket`, `classifyThrowable`, `extractObservedFingerprint`.
- `CadenceMediaService`: Foreground `Service` (`foregroundServiceType="mediaPlayback"`) implementing `CadenceRemoteStateHolder.ServiceObserver`. Exposes `ACTION_SYNC` and binds a `MediaSessionCompat` (`"CadenceRemoteMedia"`) dispatching `resume`, `pause`, `next_track`, `prev_track`, `seek`, and `stop` commands.
- `CadencePinnedStore`: Final utility holding the active `ServerProfile` (public nested class) and building pinned OkHttp clients.
  - Methods: `setActiveProfile`, `getActiveProfile`, `getActiveClient`, `normalizeFingerprint`, `isAllowedServerUri`, `canUseRecommendationTofu`, `isPrivateOrLocalHost`, `matchesPairedHost`, `matchesPinnedCert`, `matchesExpectedFingerprint`, `computeCertDerSha256`, `computeObservedFingerprint`, `computeSpkiSha256`, `buildClient`.
- `CadenceWebViewClient`: Extends `BridgeWebViewClient` to intercept `GET`/`HEAD`/`OPTIONS` requests matching the paired desktop host and proxy them through `CadencePinnedStore.getActiveClient()` with CORS/Private-Network headers and certificate pin checking in `onReceivedSslError`.

## Invariants
- Allowed server URIs are strictly `https://` or `http://` targeting private LAN, loopback (`localhost`, `127.0.0.1`, `::1`), link-local, or `.local` hosts (`CadencePinnedStore.isAllowedServerUri`).
- `isPrivateOrLocalHost` accepts `"localhost"`, `"127.0.0.1"`, `"::1"`, and `*.local` literals, then parses numeric IPv4 literals synchronously without DNS lookups (other IPv6 literals are not parsed).
- TLS verification falls back from the system trust store to explicit DER/SPKI SHA-256 fingerprint pinning (or opt-in TOFU only when no fingerprint is configured), throwing `CADENCE_CERT_MISMATCH:` or `CADENCE_CERT_UNTRUSTED:` otherwise; `CadenceWebViewClient.onReceivedSslError` cancels any certificate that fails `matchesPinnedCert`.
- `CadenceWebViewClient` caps proxied response buffering at `MAX_IMAGE_BYTES` (4 MiB).
- Recommendation TOFU (`canUseRecommendationTofu`) is permitted only for `https` private/local hosts when `allowTofu` is true and no expected fingerprint is pinned.
- Background Wi-Fi radio quiescence: when backgrounded while idle or with lock-screen media session disabled, `CadenceRemoteStateHolder.setBackgroundMode` disconnects the WebSocket; when backgrounded during active/paused playback with media session enabled, it sends `{"action":"set_client_mode","heartbeat":false}` to suppress 5s heartbeats while preserving event-driven state pushes.
- `CadenceMediaService` starts in the foreground only while `isMediaSessionEnabled()` is true and playback is active or paused, stopping itself otherwise (`START_NOT_STICKY`).

## Side Effects
- Opens pinned OkHttp HTTP/WebSocket connections to the configured desktop host and performs mDNS (`NsdManager`) discovery on the LAN.
- Starts/stops the Android foreground service (`CadenceMediaService`), creates silent low-importance notification channel `cadence_remote_media` (notification ID `40401`), and registers a `MediaSessionCompat`.
- Emits Capacitor plugin events (`socketOpen`, `socketEvent`, `socketClosed`, `socketFailure`, `serviceDiscovered`) to the WebView and opens system notification permission / battery settings UI when invoked.
- Intercepts matching WebView host requests and proxies them natively via OkHttp.

## Verification
- Run in `pwa/android`: `.\gradlew.bat testDebugUnitTest`

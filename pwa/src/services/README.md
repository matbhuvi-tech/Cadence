# services

## Overview
Transport, Core protocol client, profile storage, artwork cache-versioning, recommendation service integration, cached mix persistence, and mobile diagnostics/support submission services for the Cadence Remote PWA.

## Interface
- `api.ts`: Local REST client using `nativeOrFetchHttp`. Exports `RemoteApiError`, `getArtworkUrl`, `fetchOutputDevices`, `selectOutputDevice`, `fetchReleases`, `fetchTracks`, `fetchQueue`, `sendPlaybackAction`, `sendRemoteCommand`, `searchLocalTracks`.
- `coreRemoteClient.ts`: Cadence Core protocol client (`CORE_PROTOCOL_VERSION = 1`, `CORE_MAX_MESSAGE_BYTES = 1048576`; `parseCoreDescriptor` accepts both `protocolVersion === 1` and `2`).
  - Timeouts: `CORE_DEFAULT_TIMEOUT_MS` (`15_000`), `CORE_CURATE_TIMEOUT_MS` (`90_000`), `CORE_ADMIT_TRACK_TIMEOUT_MS` (`180_000`), `getCoreRequestTimeoutMs`.
  - Functions & classes: `CoreClientError`, `parseCoreDescriptor`, `parseCoreSnapshot`, `projectCoreCatalogToReleases`, `mapCoreSnapshotToPwa`, `createPwaCoreClient`, `classifyCorePacingPreset`.
  - Key types: `CoreErrorCode`, `CoreDescriptor`, `CoreCatalogTrack`, `CoreSnapshot`, `CoreClientCommand`, `CoreHttpPostResult`, `CorePostFn`, `CoreExternalPlaybackInfo`, `CoreOutputDevice`, `CoreBrowseEntry`, `CoreWatchedFolder`, `CoreFolderScanStatus`, `CoreArtworkChange`, `CoreArtworkChangesPage`, `RendererPacingValues`, `RendererPacingSettings`, `CoreRendererPacingValues`, `CoreRendererPacingSettings`, `CorePacingPresetId`.
- `serverProfiles.ts`: URL normalization, pairing QR/JSON parsing, profile scoping, and `localStorage` persistence. Exports `normalizeBaseUrl`, `extractHostAndPort`, `formatFingerprintBlocks`, `parsePairingInput`, `buildProfileCacheKey`, `isSameProfileScope`, `loadActiveServerProfile`, `saveActiveServerProfile`, `loadSavedServerProfiles`, `removeSavedServerProfile`, `loadLockScreenControlsPref`, `saveLockScreenControlsPref`.
- `artworkVersionStore.ts`: Incremental artwork invalidation state per `(engineId, libraryId)`. Exports `ArtworkSyncState`, `EMPTY_ARTWORK_SYNC_STATE`, `loadArtworkSyncState`, `saveArtworkSyncState`, `applyArtworkChangesPage`, `resolveArtworkVersion`.
- `cachedMixes.ts`: Saves and validates offline recommendation mixes against live Core catalogs. Exports `CachedMixTrack`, `CachedMix`, `CachedMixValidation`, `loadCachedMixes`, `saveCachedMix`, `deleteCachedMix`, `validateCachedMix`.
- `recommendationSettings.ts`: Manages paired recommendation host/token/cert-fingerprint/voice-language settings and requests. Exports `RECOMMENDATION_HOST_STORAGE_KEY`, `RECOMMENDATION_CERT_FP_STORAGE_KEY`, `RECOMMENDATION_HOST_CHANGED_EVENT`, `RECOMMENDATION_VOICE_LANG_STORAGE_KEY`, `RECOMMENDATION_VOICE_LANG_CHANGED_EVENT`, `DEFAULT_RECOMMENDATION_PORT` (`8443`), `RecommendationVoiceLanguage`, `readRecommendationVoiceLanguage` / `writeRecommendationVoiceLanguage` (currently hardcoded to `'en'`), `readRecommendationToken`, `writeRecommendationToken`, `clearRecommendationCertFingerprint`, `readRecommendationCertFingerprint`, `writeRecommendationCertFingerprint`, `normalizeRecommendationHost`, `readRecommendationHost`, `writeRecommendationHost`, `formatRecommendationHostDisplay`, `arrayBufferToBase64`, `PostRecommendationOptions`, `postRecommendation`, `pairRecommendationService`.
- `mobileDiagnostics.ts`: Bounded diagnostic event store and support report submission. Exports `MOBILE_SUPPORT_EMAIL`, `DEFAULT_MOBILE_SUPPORT_WEBHOOK_URL`, `getMobileSupportWebhookUrl`, `setMobileSupportWebhookUrl`, `MobileSupportSubmissionResult`, `submitMobileSupportReport`, `MobileDiagEventKind`, `MobileDiagEvent`, `MobileSupportScenario`, `MOBILE_SUPPORT_SCENARIOS`, `mobileDiagnostics`, `MobileSupportReport`, `buildMobileSupportReport`.

## Invariants
- `api.ts` attaches `x-cadence-token` headers and strips `core_rel_` prefixes when generating Core artwork URLs (`/v1/artwork/:id` with optional `token` and `v` query params).
- `coreRemoteClient.ts` requires capabilities `['catalog.read', 'session.read', 'playback.control', 'queue.write']`, distinguishes track-level errors (`track_file_missing`, `insufficient_memory`, `not_found`, etc.), and elevates request timeouts for track-admission (`180s`) and curation (`90s`) operations.
- `artworkVersionStore.ts` caps per-release version tracking at `MAX_RELEASE_VERSIONS` (`500`), folding evicted offsets into `resetVersion`, and forces a full version reset on database ID change or `gap: true`.
- `cachedMixes.ts` keeps at most `12` mixes per library and marks tracks stale if missing from the live catalog or if their title changed.
- `recommendationSettings.ts` accepts only `http:`/`https:` origins without credentials, path, query, or hash (defaulting `https:` port to `8443`) and normalizes fingerprints to lowercase hex.
- `mobileDiagnostics.ts` keeps at most `250` events and restricts custom support webhook URLs to `https://` (or `http://127.0.0.1` / `http://localhost`).

## Side Effects
- Executes HTTP/RPC requests through `nativeOrFetchHttp`, `nativeRecommendationRequest`, and `fetch` (including `POST` with `Content-Type: text/plain;charset=utf-8` to the support webhook to avoid CORS preflight).
- Reads and writes `localStorage` keys (`cadence_active_profile`, `cadence_saved_profiles`, `cadence_token`, `cadence_lock_screen_controls`, `cadence_artwork_sync:*`, `cadence_cached_mixes_v1`, `cadence_mobile_diag_log_v1`, `cadence_mobile_support_webhook_url_v1`, `cadence.recommendation.*`).
- Dispatches `window` custom events (`cadence:recommendation-host-changed`, `cadence:recommendation-voice-lang-changed`).

## Verification
- Run: `npm test`

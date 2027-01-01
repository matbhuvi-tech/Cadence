# common

## Overview
Shared visual, artwork-loading, branding, and filtering utility components used across Cadence's desktop UI, including Engine-managed and local artwork renderers, hover previews, genre hierarchy filtering, atmospheric backdrops, startup splash screen, and concentric-C vector logo.

## Interface
- `EngineArtworkImg`, `extractEngineArtworkKey`, `extractEngineArtworkReleaseId`, `useResolvedMediaUrl` (`EngineArtworkImg.tsx`): Resolves `cadence-art://` and `cadence-artist-art://` URLs through `EngineControllerContext` (with cache/last-known fallbacks and lazy `IntersectionObserver` support) or falls back to `resolveMediaUrl`.
- `LocalArtworkImage`, `useLocalArtworkUrl` (`LocalArtworkImage.tsx`): Loads embedded/folder cover art via Tauri `getCoverArt` IPC or `/api/track-art` in browser mode with fallback URL handling.
- `CadenceArtworkFallback`, `CadenceArtworkFallbackProps` (`CadenceArtworkFallback.tsx`, `CadenceArtworkFallback.css`): Pure-CSS golden-ember + concentric-C emblem fallback tile toggled by `isPlaying`.
- `ArtworkHoverPreview`, `ArtworkHoverPreviewProps` (`ArtworkHoverPreview.tsx`): Portaled high-res hover preview card positioned relative to viewport bounds with a 180ms enter / 120ms leave debounce.
- `CadenceLogo`, `CadenceLogoProps` (`CadenceLogo.tsx`): Concentric-C SVG logo (`'currentColor' | 'gold' | 'white'`).
- `GenreFilterTree` (`GenreFilterTree.tsx`): Hierarchical genre/subgenre browser and alias search powered by `core/genreFacet` with direct vs. branch counts.
- `PanoramicAtmosphericBackdrop` (`PanoramicAtmosphericBackdrop.tsx`): Pixel-stop vertical atmospheric backdrop using `usePanoramicBackdrop` and `INLAY_SCAN_PATTERNS` blur adjustments.
- `StartupSplashScreen`, `StartupSplashScreenProps` (`StartupSplashScreen.tsx`, `StartupSplashScreen.css`): Pure-CSS startup splash overlay with progress bar and 480ms exit failsafe timer.

## Invariants
- `EngineArtworkImg` defers async Engine artwork resolution when `loading="lazy"` until the element enters the `IntersectionObserver` (`rootMargin: '480px'`) window.
- `CadenceArtworkFallback` and `StartupSplashScreen` use pure CSS animations with zero JS animation loops; `StartupSplashScreen` invokes `onExited` at most once (`hasExitedRef`).
- `ArtworkHoverPreview` clears pending hover/leave timeouts on unmount and disables preview when `disabled || !src`.
- `PanoramicAtmosphericBackdrop` anchors gradient darkening stops to `--header-base-height` pixels rather than percentages so fade geometry stays consistent across track counts.

## Side Effects
- Resolves Engine artwork URLs via `EngineControllerContext`, local artwork via `tauriBridge.getCoverArt` / `/api/track-art`, and auto-generated backdrops via `services/panoramicBackdropGenerator`.
- Portals `ArtworkHoverPreview` into `document.body`, creates `IntersectionObserver` instances (`EngineArtworkImg`), and schedules short UI timers (`ArtworkHoverPreview`, `StartupSplashScreen`).

## Verification
- Run: `npm test`

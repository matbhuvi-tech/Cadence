# pwa

## Overview
`pwa` (`cadence-remote-pwa` v`0.1.0`) is the mobile-first Progressive Web App and Capacitor-wrapped Android client for controlling Cadence bit-perfect audio playback over LAN HTTP/WebSockets or Cadence Core RPC. Built with React 19, TypeScript, Vite 8, Tailwind CSS 4, and Capacitor 8, it never streams audio to the phone for decoding—all audio decoding and DAC output remain strictly on the host desktop/Core engine.

## Subdirectories & Boundaries
- [`./src/README.md`](./src/README.md): React application shell, voice request flow, components, hooks, Capacitor bridge, services, and shared types.
- [`./android/README.md`](./android/README.md): Capacitor Android Gradle wrapper and native `com.cadence.remote` plugin, foreground MediaSession service, and pinned-TLS OkHttp transport.

## Interface
- `package.json`: Defines scripts `dev` (`vite`), `build` (`tsc -b && vite build`), `preview` (`vite preview`), and `cap:sync` (`npm run build && npx cap sync android`).
- `vite.config.ts`:
  - Uses `@vitejs/plugin-react`, `@tailwindcss/vite`, and a dev-only `voiceTestProxy` plugin (active only in `mode === 'voice-test'`, proxying `/voice-local` loopback POST requests to the TLS-pinned Windows voice-test certificate under `~/.cadence/voice-test/server.pem`).
  - Deduplicates `react`, `react-dom`, and `lucide-react` so shared modules imported from `../src` resolve against `pwa/node_modules`.
  - Serves on port `5174` with `/api` WebSocket+HTTP proxy to `http://127.0.0.1:4040`.
- `capacitor.config.ts`: Configures Capacitor app (`appId: 'com.cadence.remote'`, `appName: 'Cadence Remote'`, `webDir: '../src-tauri/src/remote/dist'`, `androidScheme: 'https'`, `backgroundColor: '#0D0E11'`, `disableBackButtonHandler: false`).

## Invariants
- Audiophile Transport Integrity: The remote PWA never streams audio data to the mobile device for playback; decoding and DAC output remain strictly on the host engine.
- Network PHY Quietness: WebSocket connectivity pauses or disconnects when the mobile screen sleeps (Android keeps event-driven pushes with heartbeats disabled only during active playback with lock-screen controls enabled), avoiding idle Wi-Fi radio wakeups and EMI near audio hardware.
- Bit-Perfect Volume Protection: Software volume sliders remain locked at unity gain (`100%`) by default during bit-perfect playback until explicitly unlocked.
- Output Synchronization: Vite build output (`../src-tauri/src/remote/dist`) must stay synchronized with both Tauri's embedded static remote server and Capacitor's `webDir`.
- `voiceTestProxy` accepts only loopback `POST` requests to `/v1/(pair|test(/save|/score)?)` matching the local `Origin` header, returning HTTP `403` otherwise.

## Side Effects
- `npm run --prefix pwa build` compiles and empties/replaces `../src-tauri/src/remote/dist`.
- `npm run --prefix pwa cap:sync` copies the built web bundle into the Android Capacitor project.
- Persists active pairing/auth tokens (`cadence_token`, `cadence_active_profile`, `cadence_saved_profiles`) and feature preferences in browser `localStorage`.

## Verification
- Build: `npm run --prefix pwa build`
- Tests: `npm test`

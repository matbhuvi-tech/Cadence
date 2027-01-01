# main

## Overview
Primary Android source set for the Cadence Remote app (`AndroidManifest.xml`, Java sources, assets, and resources). Declares `MainActivity`, foreground `CadenceMediaService` (`mediaPlayback`), `MediaButtonReceiver`, `FileProvider`, `allowBackup="false"`, `android:networkSecurityConfig="@xml/network_security_config"` (`cleartextTrafficPermitted="true"` in `res/xml/network_security_config.xml`), `com.google.mlkit.vision.DEPENDENCIES` (`barcode_ui`), and local-network, audio-record, `MODIFY_AUDIO_SETTINGS`, camera (QR fallback), notification, and foreground-service permissions.

## Subdirectories & Boundaries
- [`./java/README.md`](./java/README.md): Native Android Java sources for `com.cadence.remote`.

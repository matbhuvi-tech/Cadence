# app

## Overview
Android application module (`:app`) packaging Cadence Remote (`namespace = "com.cadence.remote"`, `applicationId "com.cadence.remote"`, `versionName "0.1.0"`, `versionCode 1`) with Capacitor Android, `androidx.media:media:1.7.0`, and `com.squareup.okhttp3:okhttp:4.12.0`. Configures ProGuard/R8 shrinking for release builds and optional release signing via `keystore.properties` or `CADENCE_KEYSTORE_*` environment variables (V1/V2/V3 signing).

## Subdirectories & Boundaries
- [`./src/README.md`](./src/README.md): Android source sets hosting the `main/` manifest and `com.cadence.remote` native implementation.

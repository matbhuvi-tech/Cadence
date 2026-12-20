# Installation Hub

Download verified release artifacts from [**Cadence GitHub Releases**](https://github.com/matbhuvi-tech/Cadence/releases), then choose the guide matching your hardware and operating system.

::: warning Keep Core UI and Playback Engine on the same release
Install and update **Cadence Core** (the Desktop controller, labelled **Core UI** in the app) and every **Playback Engine** you use from the same release. Different versions or builds can cause compatibility issues, including missing cover artwork, incomplete metadata, or unavailable features, even when the engine shows **Connected**.

This applies to local Windows engines and engines on separate Windows, Linux, Docker, or TrueNAS hosts. Updating Desktop does not update an engine on another machine. After connecting, compare **Engine** and **Core UI** in the Playback Engine panel. See [version checks and recovery](/docs/usage/troubleshooting#core-ui-and-playback-engine-version-mismatch).
:::

## Upgrading an existing library

1. Stop playback and close Cadence Desktop. Stop the Playback Engine before backing up its entire data directory, including any files beside `cadence.db`. Keep the backup until you have checked the upgraded library.
2. Update your existing installation using the platform guide below. Keep the same engine data directory and music paths. On Docker or TrueNAS, reuse the existing persistent volume or dataset and its container mount paths. On Windows, use the same Windows account and engine mode for the upgrade.
3. Open Desktop, connect to your usual engine, and check a familiar album, playlist, watched folder, and playback output. If the library appears empty, check the selected engine and its data directory before adding folders or starting a scan.
4. Leave the engine running with playback stopped. Auto-Enrichment picks up online albums already in the catalogue after the playback cooldown. Open **Curate** to check progress. If you previously paused enrichment and want it to continue, select **Resume**. A full rescan is unnecessary for albums already linked to online tracks.

**Upgrading an older Docker or TrueNAS deployment:** The guided installer can move a legacy host data folder into a Docker-managed volume. If it reports that the volume already contains `cadence.db`, the upgrade stops so you can choose which catalogue to keep. Back up both locations and check which contains your current playlists and edits. To use the existing volume, set `CADENCE_USE_EXISTING_VOLUME` to the exact volume name printed by the installer and rerun it. To keep the host catalogue, retain the current deployment until you can migrate to an empty destination.

On mobile, open the Remote at its usual address or install the updated Android APK over the existing app. Keep the existing app and browser data to retain locally stored preferences and pairing information.

::: tip Optional AI Recommendation Engine (Windows)
Running your Playback Engine on Linux or TrueNAS? You can pair it with the standalone **`Cadence.RecommendationEngine_<ver>_x64-setup.exe`** installer on a Windows PC to unlock bilingual voice/text search and acoustic **More Like This** similarity. See the [Recommendation Engine Guide](/docs/usage/recommendation-engine).
:::

<div class="cadence-platform-grid">
  <a class="cadence-platform-card" href="./windows">
    <div>
      <h3>Windows 10 / 11</h3>
      <p>All-in-One <code>Cadence_&lt;ver&gt;_x64-setup.exe</code> suite installer with Desktop controller, WASAPI Exclusive/UPnP engine, optional AI Recommendation Engine, Firewall helper, and optional Windows Service mode.</p>
    </div>
    <div class="cadence-platform-meta">
      <span class="cadence-platform-badge">Recommended for PCs</span>
      <span class="cadence-platform-cta">Windows guide <span class="cadence-platform-arrow" aria-hidden="true">→</span></span>
    </div>
  </a>

  <a class="cadence-platform-card" href="./docker">
    <div>
      <h3>Docker &amp; Compose</h3>
      <p>Guided <code>install.sh</code> wizard or manual Compose with Standard (SMB mounting, default) and Hardened Read-Only (UID 568, <code>/music:ro</code>) profiles on <code>amd64</code> &amp; <code>arm64</code>.</p>
    </div>
    <div class="cadence-platform-meta">
      <span class="cadence-platform-badge">Container / NAS</span>
      <span class="cadence-platform-cta">Docker guide <span class="cadence-platform-arrow" aria-hidden="true">→</span></span>
    </div>
  </a>

  <a class="cadence-platform-card" href="./truenas">
    <div>
      <h3>TrueNAS SCALE</h3>
      <p>Zero-host-package deployment for TrueNAS SCALE 25.10+ via <code>midclt</code> custom apps, dataset UID/GID <code>568</code> ACL walkthrough, and manual YAML steps for 24.10+.</p>
    </div>
    <div class="cadence-platform-meta">
      <span class="cadence-platform-badge">NAS Appliance</span>
      <span class="cadence-platform-cta">TrueNAS guide <span class="cadence-platform-arrow" aria-hidden="true">→</span></span>
    </div>
  </a>

  <a class="cadence-platform-card" href="./linux">
    <div>
      <h3>Linux (.deb / .rpm / systemd)</h3>
      <p>Pre-built zero-FFmpeg <code>.deb</code>, <code>.rpm</code>, and standalone <code>.tar.gz</code> packages with hardened <code>cadence-playback-engine.service</code> (<code>CAP_IPC_LOCK</code>).</p>
    </div>
    <div class="cadence-platform-meta">
      <span class="cadence-platform-badge">Bare Metal</span>
      <span class="cadence-platform-cta">Linux guide <span class="cadence-platform-arrow" aria-hidden="true">→</span></span>
    </div>
  </a>

  <a class="cadence-platform-card" href="./mobile">
    <div>
      <h3>Mobile Remote (PWA &amp; Android)</h3>
      <p>Instant zero-install Web PWA over Wi-Fi QR pairing (iOS &amp; Android) plus native Android Companion APK (<code>Cadence.Remote_&lt;ver&gt;.apk</code>).</p>
    </div>
    <div class="cadence-platform-meta">
      <span class="cadence-platform-badge">iOS &amp; Android</span>
      <span class="cadence-platform-cta">Mobile guide <span class="cadence-platform-arrow" aria-hidden="true">→</span></span>
    </div>
  </a>

  <a class="cadence-platform-card" href="./build-from-source">
    <div>
      <h3>Build from Source</h3>
      <p>Build <code>cadence-core</code>, standalone <code>cadence-engine</code>, Linux <code>cadence-headless</code>, NSIS installers, and this site from Rust + Node sources.</p>
    </div>
    <div class="cadence-platform-meta">
      <span class="cadence-platform-badge">Developers</span>
      <span class="cadence-platform-cta">Build guide <span class="cadence-platform-arrow" aria-hidden="true">→</span></span>
    </div>
  </a>
</div>

## Verify Downloads (`cadence_checksums.txt`)

Every release publishes a SHA-256 manifest (`cadence_checksums.txt`) and GitHub build provenance attestations.

::: tip Automatic Verification in `install.sh`
The Linux/TrueNAS guided installer (`install.sh`) downloads `cadence_checksums.txt` over HTTPS (TLS 1.2+) and verifies `install.py` and remote `compose*.yml` templates fail-closed before running Python.
:::

To verify Windows or Linux artifacts manually before installing:

::: code-group
```powershell [Windows PowerShell]
Get-FileHash .\Cadence_0.1.0_x64-setup.exe -Algorithm SHA256
# Compare against the matching entry in cadence_checksums.txt
```

```sh [Linux / macOS]
sha256sum -c --ignore-missing cadence_checksums.txt
```
:::

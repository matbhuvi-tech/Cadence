# First Steps & Pairing

Once your Playback Engine is running (on Linux, TrueNAS, or Windows), follow the path matching your controller: **Mobile Remote only** (phone or tablet, no Windows PC needed) or **Cadence Desktop** (Windows).

---

## 1. Connect Your Controller to the Engine

### Path A: Phone or Tablet Only *(Headless Linux / TrueNAS)*

- **iOS & Android Web PWA *(Zero Install)*:** Open `https://<engine-lan-ip>:4040` in Safari or Chrome on the same Wi-Fi network, accept the local self-signed TLS prompt once, and Mobile Remote connects automatically to the engine.
- **Android Native APK (`Cadence.Remote_<ver>.apk`):** Open the app → tap **Manual IP / Hostname & PIN** → switch the role toggle to **Cadence Core** → keep **HTTPS (Pinned)** → enter `<engine-lan-ip>` and port `4040` (leave **Pairing Token** blank) → tap **Connect** → verify the SHA-256 fingerprint (shown by `cadence-headless --doctor`) and tap **Trust & Pin Server**.

See the [Mobile Remote Guide](/docs/installation/mobile) for full details.

### Path B: Cadence Desktop *(Windows Controller)*

1. Launch **Cadence Core** on Windows.
2. **Local Windows Engine (Tray or Windows Service):** Desktop reads `localhost-pairing.json` automatically, pins the self-signed TLS certificate SHA-256 fingerprint, and connects to `https://127.0.0.1:4040`.
3. **NAS / Linux Engine over LAN:** Wait for mDNS auto-discovery or click **Add Engine by IP / Address** and enter `https://<engine-lan-ip>:4040`.

::: warning Check versions when using Desktop + Remote Engine
In Desktop's Playback Engine panel, compare **Engine** and **Core UI**. Install both from the same Cadence release; **Connected** confirms reachability, not full feature parity across mismatched builds. See [version checks and recovery](/docs/usage/troubleshooting#core-ui-and-playback-engine-version-mismatch).
:::

---

## 2. Add & Scan Your Music Library

Mounting a directory on Linux/Docker (`CADENCE_MUSIC_DIR=/music` or `CADENCE_BROWSE_ROOTS`) makes that path *browsable* to the engine, but **tracks are indexed only after you add and scan the watched folder**:

- **From Mobile Remote (Phone / Tablet):**
  1. Tap **Add Music Folder** on the empty Home view — or tap the top connection status pill → **Library Folders → Manage → Add Folder**.
  2. Browse your authorized roots (e.g. `/music`), drill into any subfolder if desired, and tap **Add & Scan This Folder**.
  3. Watch live scan progress; your albums appear automatically on Home, Library, and Search as soon as scanning completes.
  *(Note: Mobile Remote browses directories already mounted on the Linux/NAS host. Dynamic in-app SMB mounting requires Cadence Desktop.)*
- **From the Linux Host CLI (SSH / Headless Automation):**
  ::: code-group
  ```sh [Docker Compose]
  docker compose exec playback-engine /usr/local/bin/cadence-headless --folders-add /music --scan
  docker compose exec playback-engine /usr/local/bin/cadence-headless --folders-scan-status
  ```
  ```sh [Linux systemd]
  sudo -u cadence cadence-headless --folders-add /music --scan --data-dir /var/lib/cadence
  sudo -u cadence cadence-headless --folders-scan-status --data-dir /var/lib/cadence
  ```
  :::
- **From Cadence Desktop (Windows):** Navigate to **Browse → Add Folder** and choose local folders, mounted `/music` roots, or add SMB shares directly (when running the Standard Docker profile).

---

## 3. Select Your UPnP Audio Output & Link Preset

::: tip Recommended: UPnP network playback
Use a UPnP/DLNA network streamer (e.g. WiiM, Eversolo, HiFi Rose, BubbleUPnP) on the same LAN. The engine streams RAM-pinned original audio bytes directly to the renderer; Mobile Remote and Desktop act purely as controllers.
:::

1. **Discover & bind your renderer (while playback is stopped):**
   - **Mobile Remote:** Open **Now Playing**, tap the **Output Device** dropdown (or refresh button) to run off-thread SSDP discovery, and select your UPnP streamer. Cadence persists the device's UPnP UDN so it stays bound even if DHCP changes the streamer's IP later.
   - **Cadence Desktop:** Open **Settings → Audio Output** (or the bottom endpoint selector) and choose your **UPnP/DLNA** renderer (or **WASAPI Exclusive** on a local Windows PC).
   *(If your streamer lives on a network where multicast SSDP is filtered, see [`CADENCE_UPNP_DESC_URL` and multi-NIC SSDP configuration](/docs/usage/configuration#environment-variables-cadence_).)*
2. **Match your streamer's network connection (`Ethernet` vs. `Wi-Fi`):**
   - If the hop between your engine and UPnP streamer uses Wi-Fi, switch pacing from the wired default to **Wi-Fi**:
     - **Mobile Remote:** Tap the top connection status pill → **UPnP Stream Pacing → Wi-Fi Link**, then restart the engine when idle.
     - **Linux CLI:** Run `cadence-headless --pacer-preset wifi` (see [UPnP renderer pacing](/docs/usage/renderer-pacing)) and restart the engine.
     - **Cadence Desktop:** Open **Settings → Playback Engine → Renderer pacing**, select **Wi-Fi Recommended values**, save, and restart the engine.
3. **Verify Bit-Perfect Purity Mode:** Enable **Purity Mode (0 dB)** in Now Playing and disable any volume leveling or DSP inside your streamer's own settings.

---

## 4. Curate Metadata Safely When Idle *(Windows Desktop)*

See [Album enrichment](./album-enrichment) to check what Cadence has already applied, follow unresolved credits and manage optional online research.

When playback is stopped (and the 30-second storage cooldown has elapsed), open the **Curate** tab in **Cadence Desktop** to inspect musical credits (Composers, Lyricists, Vocalists, Soundtrack Provenance), preview federated metadata candidates, and review diffs before writing tags to disk.

::: warning Playback Storage Silence
Tag commits, folder scans, UPnP renderer scans, pacing saves, and online metadata enrichment are strictly paused or deferred (`deferred_until_idle`) whenever music is playing, paused, loading, or within the 30-second post-playback cooldown window.
:::

---

## 5. Enable Local AI Recommendations & Voice Search *(Optional)*

To unlock bilingual Tamil/English voice & text search (**Ask for music**) and acoustic **More Like This** similarity without sending data to the cloud:

1. Install **Cadence Recommendation Engine** via the All-in-One Windows installer or the standalone `Cadence.RecommendationEngine_<ver>_x64-setup.exe`.
2. Open the local **Setup & AI Models Dashboard** at `http://127.0.0.1:8444/` to download optional AI capability packs (Whisper `large-v3`, Ollama + `qwen2.5:7b`, MERT + CLAP, and Essentia via WSL2).
3. Copy the Recommendation Address, Ingest Token, and `server.pem` to your Playback Engine, and add your controller origins (e.g., `https://localhost`, `https://<engine-lan-ip>:4040`).

See the [Recommendation Engine Guide](/docs/usage/recommendation-engine) for step-by-step setup and [Recommendation Engine Architecture](/docs/architecture/recommendation-engine) for isolation details.

# Mobile Remote (PWA & Android APK)

**Cadence Remote** controls your Playback Engine directly over your local Wi-Fi network with **zero cloud accounts** — either as a standalone controller for a headless Linux / TrueNAS server (no Windows PC required) or alongside Cadence Desktop.

---

## Headless Linux or TrueNAS Setup *(No Windows PC)*

Ensure your phone or tablet is on the **same LAN / Wi-Fi network** as your Linux or TrueNAS Playback Engine and that your Linux firewall allows private-LAN traffic on TCP `4040`, TCP `18890`, and UDP `1900` (see [Linux firewall rules](/docs/usage/troubleshooting#linux-mobile-remote-cannot-connect-or-upnp-renderers-are-not-found)).

### Option A: Built-In Web PWA *(Zero Install — iOS & Android)*

Every Linux, Docker, TrueNAS, and Windows Playback Engine hosts the Mobile Remote Web PWA directly on its HTTPS control port:

1. Open **Safari** (iOS / iPadOS) or **Chrome** (Android) and navigate to:
   ```text
   https://<engine-lan-ip>:4040
   ```
   *(Replace `<engine-lan-ip>` with the `CADENCE_ADVERTISED_IP` configured during engine setup, e.g. `https://192.168.1.50:4040`.)*
2. Because Cadence generates a private, local self-signed TLS certificate on your server (never relying on external cloud domains), accept the one-time local certificate prompt in your browser:
   - **iOS Safari:** Tap **Show Details → visit this website → Visit Website**.
   - **Android Chrome:** Tap **Advanced → Proceed to `<engine-lan-ip>` (unsafe)**.
3. Mobile Remote loads and **automatically connects** to the hosting Playback Engine — no IP re-entry or pairing PIN required.
4. *(Recommended)* Add it to your home screen for a full-screen native layout (**Share → Add to Home Screen** on iOS; **⋮ → Add to Home screen** on Android).

### Option B: Android Companion APK *(Native TLS Pinning & Lock-Screen Media Session)*

For native SPKI SHA-256 certificate pinning and persistent Android lock-screen media controls:

1. Download **`Cadence.Remote_<ver>.apk`** from [**Cadence GitHub Releases**](https://github.com/matbhuvi-tech/Cadence/releases) and install it on your Android device.
2. On the **Choose Playback Engine** screen, tap **Manual IP / Hostname & PIN**.
3. Select **Cadence Core** *(gold highlight — do not leave it on Cadence Desktop)* and keep **HTTPS (Pinned)** selected.
4. Enter your server's LAN IPv4 address (e.g. `192.168.1.50`) and port **`4040`**. Leave **Pairing Token (Optional)** blank unless you configured a custom token, then tap **Connect**.
5. When **Confirm Engine TLS Certificate** appears, compare the displayed SHA-256 fingerprint against `cadence-headless --doctor` (or the `tlsSha256=` startup log line on your Linux host) and tap **Trust & Pin Server**.

### Complete Headless Onboarding from Your Phone

Once connected to a fresh Linux or TrueNAS engine:

1. **Add & scan your music folder:** Tap **Add Music Folder** on the empty Home screen (or tap the top connection pill → **Library Folders → Manage → Add Folder**), choose your mounted root (e.g. `/music`), and tap **Add & Scan This Folder**.
2. **Select your UPnP streamer:** Open **Now Playing** (or tap the output pill while playback is stopped), tap the **Output Device** selector, scan/choose your network streamer (e.g. WiiM, Eversolo, HiFi Rose, BubbleUPnP), and wait for it to bind.
3. **Match your streamer's network link (`Ethernet` vs. `Wi-Fi`):** Tap the top connection pill → **UPnP Stream Pacing**, choose **Ethernet Link** (wired streamer) or **Wi-Fi Link** (wireless hop to streamer), and restart the engine when idle to apply.

---

## Pairing with Cadence Desktop *(Windows PC)*

1. Ensure your phone/tablet is connected to the **same Wi-Fi network** as your Windows PC.
2. If your Playback Engine runs on Windows, ensure Private-network firewall rules allow remote access (**Start Menu → Cadence Playback Engine → Configure Windows Firewall (LAN Access)**).
3. In **Cadence Desktop**, click the **Remote** icon in the top bar.
4. Scan the displayed QR code with your phone's camera (Safari on iOS or Chrome on Android, or using the QR scanner inside the Android APK).

---

## Audiophile Transport Hygiene

- **Event-Driven Updates:** Mobile Remote receives live state changes over low-frequency heartbeats (`>= 5 s`) and SSE/WebSocket deltas rather than high-frequency HTTP polling bursts.
- **Playback-Time Disk Quiescence:** Folder scans, renderer network scans, and pacing preset saves automatically pause or defer (`deferred_until_idle`) during active playback and the 30-second post-playback storage cooldown.
- **Independent Sessions:** Closing Mobile Remote or switching controllers never interrupts an active Playback Engine stream to your UPnP renderer.

# UPnP renderer pacing and calibration

When you play music over UPnP, Cadence sends the track to a network player, called the *renderer* or *streamer*. The streamer holds a little music in reserve so it can keep playing between deliveries. **Pacing** controls how quickly Cadence sends the next portion. The music itself, its pitch and its playing speed stay the same.

## Choose a starting point

Choose the recommendation for the connection **between the engine and the streamer**. A phone used only as a remote can be on Wi-Fi in either case.

- **Ethernet Recommended values** suit a fully wired path. A steady cable connection usually lets Cadence send one second of music each second after startup. Sending faster for long periods can fill the streamer's available space and force delivery to stop and start.
- **Wi-Fi Recommended values** suit a path with a wireless hop. Other wireless traffic can briefly delay a delivery. At exactly playback speed, Cadence can maintain the remaining reserve but cannot rebuild what the streamer used during the delay. The Wi-Fi preset allows a little extra speed to build it back up.

Cadence keeps **one saved configuration per streamer** (applied while playback is stopped and the 30-second cooldown has elapsed). You can switch presets from any controller, then restart the **playback engine** to apply it:

- **Mobile Remote *(iOS/Android Web PWA or Android APK)*:** Tap the top connection status pill → **UPnP Stream Pacing**, tap **Ethernet Link** or **Wi-Fi Link**, then restart the playback engine when idle.
- **Linux / Docker Headless CLI:**
  ::: code-group
  ```sh [Docker Compose]
  docker compose exec playback-engine /usr/local/bin/cadence-headless --pacer-status
  docker compose exec playback-engine /usr/local/bin/cadence-headless --pacer-preset wifi
  docker compose restart playback-engine
  ```
  ```sh [Linux systemd]
  sudo -u cadence cadence-headless --pacer-status --data-dir /var/lib/cadence
  sudo -u cadence cadence-headless --pacer-preset wifi --data-dir /var/lib/cadence
  sudo systemctl restart cadence-playback-engine
  ```
  :::
- **Cadence Desktop *(Windows)*:** Open **Settings → Playback Engine → Renderer pacing**, check the streamer name above the controls, select **Ethernet Recommended values** or **Wi-Fi Recommended values** (or adjust individual fields), choose **Save pacing settings**, and restart the playback engine. If you switch the streamer from cable to Wi-Fi later, select and save the matching recommendation again.

## What each control does

These are the built-in starting values. A recommendation calibrated for your streamer can show different lead times. A multiplier of **1.08** means Cadence aims to send about 1.08 seconds of that track each second. A lead of **1,000 ms** means one second of music.

| Control | Ethernet | Wi-Fi | What it changes |
| --- | --- | --- | --- |
| **Initial overfeed multiplier** | 1.00 | 1.08 | Sets the starting pace **after** the brief initial fill. At 1.00 Cadence keeps up with playback. At 1.08 it can add about 80 ms of reserve per second while the streamer accepts data. A high value can fill a small streamer too quickly. |
| **Max overfeed multiplier** | 1.00 | 1.12 | Caps how fast Cadence can build reserve during steady playback. A low cap leaves less room to recover from a wireless pause. A high cap can make the streamer repeatedly ask Cadence to slow down. Set it at least as high as the initial overfeed multiplier. |
| **Cruise lock on fill/backoff** | On | Off | After filling or slowing down, Cadence can hold the steady pace instead of gradually speeding up again. With the wired values this settles at 1.00. Leaving it off on Wi-Fi gives Cadence room to recover between delays. |
| **Retransmission only backoff** | On | Off | When supported by the engine's network measurements, turning this on lets a resend alone trigger a slowdown. Other signs that the streamer is full can still trigger one. On Wi-Fi, an occasional resend is common, so reacting to every resend can slow delivery just when more reserve is needed. |
| **Window dip threshold (%)** | 92 | Blank | The “window” is how much more data the streamer says it can accept. During steady playback, Cadence can ease off when that room falls to the chosen percentage of its observed wide-open value. **92 means an 8% dip.** A higher number reacts sooner. A lower number tolerates a larger dip. Blank disables this particular early warning. It depends on the engine being able to observe the window. |
| **Initial lead target (ms)** | 1,200 | 1,200 | When the streamer reconnects to request the next part of the same track, Cadence uses this as its starting estimate of music already ahead. A large value assumes more reserve than a small one. Zero assumes no carried-over lead. This is an estimate of delivery, not a measurement inside the streamer. |
| **Initial fill lead (ms)** | 1,200 | 1,000 | On a fresh stream, Cadence leaves the faster fill phase when its estimated reserve reaches this much music. Zero lets it leave as soon as the estimate reaches zero. A small value gives less protection against an early delay. A large value asks for more startup filling, though Cadence can end the fill sooner if the streamer pushes back or the fill interval expires. |
| **Initial fill multiplier** | 1.18 (fixed) | 1.18 (fixed) | Sets the pace during that brief startup fill. Cadence aims to send about 1.18 seconds of music per second while building the reserve. The steady-playback cap applies after this phase, so a wired cap of 1.00 still allows a faster start. |

## Calibrate for your own streamer

Calibration helps when you want lead values based on how your streamer actually accepts music. Use the connection you normally listen over. On **TrueNAS, Linux Docker, or native Linux (`systemd`)**, start with a running engine and a scanned, writable music library (native Linux without Docker also requires `tshark`). Stop playback and wait at least 30 seconds. From the Cadence source directory on the host, run:

```sh
sh tools/renderer-calibration/calibrate-renderer.sh
```

1. Select your streamer and its connection type. The wizard generates two quiet test tracks, one CD-quality WAV and one much more demanding DSD256 track. It plays them through the streamer, watches delivery over the network and checks the engine's playback readings.
2. For each track, it estimates how far delivery gets ahead of playback before it sees a resend or the receiver reports no space. It takes half the smaller of the two observed leads, up to 1,200 ms. For example, clean leads of 800 and 1,600 ms give a wired recommendation of 400 ms for both lead fields. Wired calibration can also produce **0 and 0**. On Wi-Fi a positive result gets a minimum of 600 ms, and a zero result uses the built-in 1,200 and 1,000 ms values.
3. The two lead times come from this calculation. The multipliers, checkboxes and window threshold come from the selected link's preset. The wizard backs up the recommendation file and updates the entry for the tested link. Your saved configuration stays active until you choose to replace it.
4. Restart the engine to load the new recommendation. In **Renderer pacing**, click the matching recommendation button, review the values and choose **Save pacing settings**. Restart the engine once more to use them.

On **Windows**, the manual calibration tool uses Python and Wireshark/TShark to collect the two captures. The calibration instructions include the command, prerequisites and backup procedure. [Open the calibration tools guide](https://github.com/matbhuvi-tech/Cadence/tree/main/tools/renderer-calibration).

## Check the result by listening

Play a familiar track from the beginning, then try the highest-data-rate track you normally use. If playback breaks up near the start, compare **Initial fill lead** with the recommendation. If it starts cleanly but drops out after a wireless interruption, check whether **Cruise lock** is on or both overfeed values are 1.00. Those settings leave little room to rebuild the reserve. If delivery repeatedly surges and pauses, a high overfeed setting may be filling the streamer faster than it can accept music.

To undo a manual adjustment, reload the recommendation for your connection, save and restart the engine. If high-data-rate tracks still break up on Wi-Fi, try the same track over Ethernet with the wired recommendation. A pacing adjustment can bridge short delays only while the connection can deliver enough data overall.

## Warning: Wi-Fi dropouts with the pacer enabled

If you hear dropouts over Wi-Fi, **turn off UPnP Pacer temporarily and compare playback**. Open the UPnP Delivery Inspector from the playback bar, switch **UPnP Pacer** off, and restart the same demanding track. Listen for several minutes and try a track transition, keeping network conditions as similar as possible. If playback worsens or does not improve, switch the pacer back on. Unpaced delivery can be burstier and may worsen congestion; it is not a guaranteed fix.

For example, one DSD256 Wi-Fi session with audible dropouts showed **Uneven**, 48 late sender intervals of at least 25 ms, a 96 ms maximum gap, and a displayed delivery/track rate of 21.7/22.6 Mbps. A separate calibration capture reported 249 retransmissions over about 72 seconds. These observations justify comparing with the pacer off, but they do not prove the cause of the dropouts. The inspector measures sender writes, not the streamer's audio buffer or DAC timing; a brief rate deficit alone does not establish a dropout. With the pacer off, the inspector reports **Off** rather than the same pacing assessment.

If both modes drop out, compare the same track over Ethernet where possible and investigate Wi-Fi signal, interference, and competing traffic. Calibration recommendations are templates: they take effect only after you load and save them and restart the engine. The values in a recommendation do not by themselves establish the active renderer configuration.

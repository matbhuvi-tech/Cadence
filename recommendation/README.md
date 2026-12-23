# Offline recommendation fixture

Use Python 3.10+ from the repository root in PowerShell 7. The CLI needs no packages or servers. See below for optional HTTPS and voice support.

```powershell
py -3 recommendation/engine.py import
py -3 recommendation/engine.py coverage
'{"version":1,"text":"eighties duet"}' | py -3 recommendation/engine.py query
'{"version":1,"composer":"Ilayaraja","singers":["SPB","Janaki"],"years":[1980,1989]}' | py -3 recommendation/engine.py query
'{"version":1,"mode":"similar","seed":"a","exclude":["e"]}' | py -3 recommendation/engine.py query
'{"version":1,"mode":"rediscover"}' | py -3 recommendation/engine.py query
'{"version":1,"mode":"mix","seconds":420}' | py -3 recommendation/engine.py query
py -3 -m unittest discover -s recommendation
```

## Fixture contract v1

Import accepts an optional local JSON path and replaces the single raw snapshot in fixture.sqlite3. Use --db to select a separate local fixture database. See fixture.json for synthetic data. Library, generation, revision and as_of identify the snapshot. Each track has a unique string id, a recording group and a title. Optional fields include album, original film, original year, release_year, language, seconds, composer, individual singers and days_since_play relative to as_of. Null means unknown. Use consistent listening evidence across editions.

Coverage counts editions per decade. Release year supplies the decade when original year is missing. Only original years count toward year coverage. Edit aliases.json to resolve credits by role. Resolutions appear separately with their source and match criterion. Unknown or conflicting names go to review. No tags are inferred or written.

## Query contract v1

Pass one JSON object by argument or UTF-8 stdin. Mode defaults to search. Text also accepts the Phase 2 patterns in evaluate.py. Structured queries accept exact title, film, composer, all required singers, inclusive years and duet=true for exactly two distinct fully resolved singers. Seed and exclude use track IDs and remove whole recording groups.

Similar requires a seed and scores two points per shared singer, two for composer and one for decade. Rediscover orders known listens by age. Mix requires a positive seconds budget and greedily takes fitting tracks in rank order, breaking ties by ID. It can underfill. Unknown durations are excluded from timed queries.

Responses echo snapshot identity and interpretation, with ordered results, reasons and known_seconds. An empty list preserves strict filters. Invalid requests exit with code 2. The CLI has no live history, microphone, network or queue access.

## Phase 2 Windows preview

This is a single-listener prototype. Use a Windows machine separate from NAS playback. The service reads one local JSON snapshot at startup. It never contacts the NAS. The fixture uses library demo and should remain preview-only on a real Core. Do not change its identity to enable queueing.

Run these commands from the repository root in PowerShell. The one-time model download needs internet access. The running service uses only local model files. Keep the model, snapshot and private key on a local non-library drive.

```powershell
py -3.12 -m venv recommendation/.venv
$python = "recommendation/.venv/Scripts/python.exe"
& $python -m pip install -r recommendation/requirements.txt
$model = & $python -c "from faster_whisper.utils import download_model; print(download_model('tiny'))"
& $python recommendation/server.py --issue query
```

Copy the printed token privately. The service stores only its hash. Stop the service, reissue the token and restart to revoke the old token. The separate --issue ingest command reserves an independent credential for Phase 3. No ingestion route exists.

Use a certificate with a matching hostname trusted by the client. Android uses system trust anchors. Point private DNS for the hostname at the Windows private IPv4 address. Allow inbound TCP 8443 only from your remote on the private LAN. Do not port-forward. Use exact HTTPS origins without a trailing slash. The Android Capacitor origin is https://localhost. A browser needs the secure Remote origin and a reachable Core connection. Replace the example addresses, certificate paths and affinity mask with values for the deployment. Omit cores 0, 1 and all audio cores. Omit --model for typed-only testing.

```powershell
& $python recommendation/server.py --host 192.168.1.40 --mask 0xf0 --cert C:/private/fullchain.pem --key C:/private/server.key --origin https://localhost --origin https://remote.example.net --model $model
```

1. Connect Remote to Core. On Home, open **Ask for music**. Enter the Windows HTTPS origin including port 8443 and the query token. Pairing lives in memory while this view is mounted. Never enter a NAS credential here.
2. Type “eighties duet” and preview. Expect மழை from Hits 2005. Try the microphone, cancel, then finish another recording and correct the transcript. A recording is limited to 15 seconds. Finish sends mono 16 kHz signed little-endian PCM to Windows. Cancel before Finish discards it. Cancel after upload ignores the response. Already running inference can still finish. Ordinary music requests do not save audio or transcripts. Guided testing below stores explicitly saved takes.
3. For a verified offline export, pass --snapshot pointing to a v1 JSON file with the real Core library ID and track IDs. Check the interpretation and result titles. Only **Add to queue** submits a revision-checked append through Core. Verify the current entry and existing queue remain intact. Switch libraries and check that stale previews cannot be submitted. No NAS sync or export is included.

POST /v1/pair, /v1/query and /v1/transcribe require an allowed Origin and Authorization Bearer token. Send JSON v1 text with optional current and exclude track IDs, or structured filters. For similar requests current must identify the seed. Use structured seed for structured requests. History uses min_days (six months approximated as 180 days). Mood matches optional snapshot mood labels exactly. Explicit years require original years. Suggestions never auto-apply. Speech uses application/octet-stream and optional X-Language ta or en. Requests are processed serially during inference. The service has no idle analysis loop.

### Soundtrack credit review

With a configured local Ollama model and ingest credential, the Recommendation Engine exposes `POST /v1/enrichment/credit-review` over its existing HTTPS listener. The Playback Engine uses its existing `CADENCE_REC_URL`, `CADENCE_REC_INGEST_TOKEN`, and optional `CADENCE_REC_CERT` configuration after playback becomes idle and the regular cooldown expires. It sends bounded album/track titles and explicit source credit rows when conventional matching and native Wikimedia review cannot settle the credit. A targeted Wikimedia search attempts to recover usable source evidence when the initial sources contain none. Qwen returns a row index or abstains. The Playback Engine validates the index and retains the original source text and citation for review. The model is released after the request; cancellation closes the local inference request. Upgrade both engines to enable this capability.

## Repeatable checks

```powershell
& $python -m unittest discover -s recommendation
npx vitest run --project pwa
npm run --prefix pwa build
& $python -m pip install espeakng-loader==0.2.4
& $python recommendation/synthetic.py $model --mask 0xf0
```

For the listening test use the 10 prompts per group in evaluate.py. With consent, supply your own local test clips outside the repository named ta-1.pcm through ta-10.pcm, en-1.pcm through en-10.pcm and mixed-1.pcm through mixed-10.pcm, in the same PCM format. Run the command below. The evaluator compares normalized transcript differences and interpreted constraints separately. It has no queue connection. Also verify correction and queue behavior on the device.

```powershell
& $python recommendation/evaluate.py $model C:/private/clips --mask 0xf0
```

### 15 December 2026 prototype results

All 30 typed prompts returned fixture matches. The eSpeak NG synthetic test with multilingual Whisper Tiny after title normalization produced 0/10 Tamil, 3/10 English and 0/10 mixed correct intents. Transcript differences were 10, 7 and 10 respectively. Whisper Small in the earlier run also scored 3/30. Synthetic speech is a diagnostic only. The target of 27/30 human requests remains unverified. The nine-track Tamil query averaged 0.48 ms over 500 in-process calls. This excludes network time and transcription.

Chrome with a temporary test certificate pinned for the test process, simulated microphone and mock Core passed pairing, cancellation, transcription, typed correction, preview and a single explicit append. No physical Android device, trusted LAN deployment, real NAS queue or playback benchmark was verified. The isolated Android debug build passed with Gradle 8.14.3. The working tree's Gradle 9.7.1 wrapper failed during Android plugin initialization.

## Whisper large-v3 on the RTX 4070

Run on an idle Windows machine. Use the same isolated CPU mask as above, adjusted for the machine. The initial download includes several GB of model and runtime files. Inference is local. CUDA uses FP16 and fails if unavailable. CPU INT8 remains the default.

```powershell
$python = "recommendation/.venv/Scripts/python.exe"
& $python -m pip install -r recommendation/requirements-cuda.txt
$model = & $python -c "from faster_whisper.utils import download_model; print(download_model('large-v3', revision='edaa852ec7e145841d8ffdb056a99866b5f0a478'))"
& $python recommendation/synthetic.py $model --mask 0xf0 --device cuda
& $python recommendation/synthetic.py $model --mask 0xf0 --device cuda --music-context
& $python recommendation/synthetic.py $model --mask 0xf0 --device cuda --music-context --mixed-language ta
```

For the HTTPS server, add `--device cuda --music-context` to the command above with the large-v3 model path. Choose தமிழ் in Remote for Tamil or mixed speech, English for English. Auto uses language detection. The evaluator's --mixed-language flag controls only the ten mixed clips. The optional --show-synthetic flag prints synthetic transcripts only.

### Synthetic results, 15 December 2026

Each group has ten prompts. Scores compare the entire parsed intent with the typed reference, including constraints. All three runs used the same eSpeak NG prompts, beam size 3 and seed a. Total time sums the three group timers, including synthesis and interpretation, excluding model loading.

| large-v3 settings | Tamil | English | Mixed | Correct intents | Normalized transcript differences (ta/en/mixed) | Seconds |
|---|---:|---:|---:|---:|---|---:|
| Default, auto mixed | 0 | 5 | 0 | 5/30 | 10/6/10 | 11.47 |
| Music context, auto mixed | 5 | 8 | 1 | 14/30 | 7/3/10 | 11.90 |
| Music context, Tamil mixed | 5 | 8 | 3 | 16/30 | 7/3/10 | 11.21 |

The context supplies bilingual music terms and artist spellings. It can cause invented credits. Exact copied lists with at least two commas are suppressed, but shorter errors can remain. Always review before queueing. The parser accepts joined Tamil hour spelling and Tamil-script variants of “songs”. These changes were informed by this set, so treat the scores as development results. All ten mixed transcripts still differed from the references. Test fresh human recordings with evaluate.py and the same flags before considering Phase 3. The 27/30 exit criterion remains unmet.


## Guided recording on Android

For this workstation, install the local Cadence Voice Test debug APK from the Windows user folder under .cadence/voice-test. Launch recommendation/Start-Voice-Test.cmd while playback is idle. Keep the terminal open. The launcher uses the local large-v3 snapshot, GPU FP16, bilingual music context and a Tamil hint for mixed requests. Each launch displays a temporary token. The existing query and NAS credentials are unchanged.

The dedicated build runs beside Cadence Remote and opens directly to voice testing without a Core connection. The PC and phone must be on the same private network. The prefilled address is https://192.168.1.50:8443. This local APK trusts the generated public certificate for that address only. The matching private server.key stays on the PC. Share only the APK with your phone. The local certificate lasts 180 days. An IP or certificate change requires rebuilding this dedicated APK and updating the launcher. No firewall rules are modified. Windows must allow the phone to reach TCP 8443 on your private network.

1. Tap **Start or resume voice test**, enter the temporary token and pair.
2. Read each prompt naturally. Grant microphone permission on the first recording. Finish within 15 seconds, play back the take, then save or discard it. Closing the test discards unsaved audio. Reopen to resume at the first missing prompt. Use Previous or Next to replace a saved take.
3. After ten Tamil, ten English and ten mixed prompts, tap **Run benchmark**. Each request scores one saved clip. Stopping interrupts the sequence after the outstanding inference. Expand a language to compare transcripts and intents. Scores are in memory. Reopening and rerunning uses the saved clips. No queue commands are sent.
4. Stop the Windows service with Ctrl+C. Saved audio remains under %USERPROFILE%\.cadence\voice-test\clips until you remove it. Move this folder to a private archive to start another set, or delete it when no longer needed. The clips are unencrypted PCM. Keep the folder private.

The regular Remote also exposes **Ask for music → Guided voice test** when connected to Core and paired with a test-enabled Windows server trusted by that device. To enable this on an existing HTTPS deployment add --voice-test-dir with a fresh private directory outside the repository, --device cuda and --music-context using the cached Systran large-v3 model. Test mode uses a fresh token instead of query.key. All clients with that token can replace takes and request transcripts. Disable test mode after use by stopping the server.

For manual comparison, use evaluate.py with the saved clips directory, --device cuda --music-context --mixed-language ta and the same mask and model as above. The scorer always uses the fixture and seed a for repeatability. Do not count a simulated microphone run toward the human 27/30 goal.

## Browser voice test on this Windows PC

Run Start-Voice-Test.cmd, then run `npm run dev:voice` from the repository root. Open the localhost URL printed by Vite. Choose **Start or resume voice test**, paste the temporary token from the Windows launcher, and pair. Grant microphone access when you record. Use the same saved takes as the Android test. Stop both processes with Ctrl+C when finished.

Only Vite's voice-test development mode forwards local pairing and test POSTs. It reads the Windows public certificate from ~/.cadence/voice-test/server.pem and verifies the HTTPS service at its IP address on port 8443. No browser certificate installation is needed.

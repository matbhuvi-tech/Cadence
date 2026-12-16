# Cadence personal recommendation engine

Planning draft • 15 December 2026 • Single listener, approximately 900 Tamil albums from the 1970s onward

## Product goal

Find a song by voice or text, rediscover neglected music, and build a coherent queue that plays through even if the phone disconnects or Windows sleeps. Give rediscovery, similarity and uninterrupted listening equal weight in evaluation. Keep music, history and voice processing on the local network.

## Ownership and data flow

| From | To | Responsibility |
| --- | --- | --- |
| NAS playback engine | Windows | Push catalogue snapshot, changes and listening events when safe. NAS remains authoritative for track identity and availability. |
| Remote | Windows | Request search, recommendations and voice transcription. Send current seed and queue exclusions from existing remote state. |
| Windows | Remote | Return ordered NAS track IDs, display metadata, reasons, interpreted constraints and sync freshness. |
| Remote | NAS | On user action, submit the chosen list through the existing queue control path. NAS validates tracks and owns playback. |

Windows runs independently on the RTX 4070 PC with 32 GB RAM. Start with one Python application, a local SQLite store and an optional GPU worker. Separate ingestion, query interpretation, ranking and sequencing behind testable interfaces. Prioritize interactive voice requests over offline analysis. No shared live database, NAS filesystem polling or Windows dependency in the audio path.

Repository integration points include src-tauri/src/core_runtime/library.rs for catalogue fields, src-tauri/src/core_session/ for queue authority and pwa/src/hooks/useRemoteSocket.ts for remote state. Confirm the actual queue command and track ID mapping on the deployed NAS before integration. A queue entry ID identifies an occurrence, not the recording.

## Delivery sequence

### 1. Prove the Windows engine with a fixture

- Define versioned JSON contracts and a CLI that imports a representative offline catalogue fixture. Include compilations, missing credits, duplicate editions, Tamil script and inconsistent Roman spelling. Exercise the same handlers the eventual LAN API will use.
- Build a coverage report by decade for composer, individual singers, original film, year, language and duration. The reported 80% completeness is a starting estimate. Preserve raw credits and keep inferred values separate with source and confidence. Never rewrite tags.
- Seed editable aliases for Ilaiyaraaja, A.R. Rahman, M.S. Viswanathan, SPB, K.J. Yesudas, S. Janaki, K.S. Chithra, Chinmayi and P.B. Srinivas. Track roles separately. Use original film year ahead of reissue year. Flag ambiguous credits for review.
- Implement exact search, similar songs, rediscovery and duration-based mixes. Support the same structured request for text and future speech. Return reasons backed by data.

**Exit test** — A fixture with a 1980s duet reissued in 2005 matches an eighties duet query. A solo, an unknown singer and a duplicate reissue do not enter the strict duet results. Missing credits still allow broader discovery.

### 2. Prove remote connectivity and voice early

The listener's task is to ask for music, check the interpretation and queue it with one deliberate action.

- Pair the remote directly with Windows. Prototype trusted HTTPS, origin restrictions, microphone permission and authenticated requests on the actual Android app and browser PWA before committing to deployment. Use separate revocable credentials for NAS ingestion and remote queries. Keep the NAS playback credential on the remote. No public endpoint.
- Implement push-to-talk with cancel, editable transcript and typed fallback. Send bounded audio to Windows for local multilingual transcription. Discard recordings after processing and disable transcript logging by default.
- Compare a local multilingual Whisper implementation on Tamil, English and mixed speech against typed reference queries. Resolve names against the personal catalogue using aliases, transliterations and likely phonetic matches. Ask for a choice on ambiguous titles. Never let generated text supply playable IDs.
- Distinguish exact search from recommendations. Extract seed, composer, required singers, year range, mood, duration and exclusions. Preserve explicit filters. Offer to relax a filter when matches run out. Preview results before changing the queue.

| Spoken request | Expected outcome |
| --- | --- |
| “எண்பதுகளில் இளையராஜா இசையில் எஸ்.பி.பியும் ஜானகியும் பாடிய பாடல்கள்” | Require both singers, composer and 1980–1989 original year. |
| “Rahman songs like this one, ஒரு மணி நேரம்” | Use the current NAS track as seed and target 60 minutes. Ask for a seed if absent. |
| “Find songs by Chitra I haven't played in six months” | Apply a history window and disclose incomplete coverage. |
| “Find this film” followed by a title | Show matching releases without starting playback. |

**Exit test** — Run 30 spoken requests split evenly across the three language patterns. Initial target is 27 correct intents with all explicit constraints, zero unintended queue changes and a usable correction path for every failure. Record transcription and entity errors separately.

### 3. Connect NAS catalogue and history after approval

- First audit existing history and event sources. Do not assume historical skips or completions exist. Verify track identity across retags, moves and rescans. Namespace IDs by library and generation. Keep recording groups distinct from playable editions.
- NAS pushes a paged snapshot with a revision boundary, followed by ordered upserts and deletion records. Windows stages pages, validates counts and atomically publishes a complete revision. Acknowledge only committed batches. Deduplicate retries, detect sequence gaps and request replay or a fresh snapshot. Preserve the last complete snapshot during recovery.
- Capture play start, explicit skip, stop, completion and replay from existing control events. Include event ID, session, track, UTC time, listened duration, source and reason where available. Avoid progress polling. Ignore seeks, disconnects and technical failures as negative feedback.
- Defer export to safe idle windows. Use bounded memory for pending events and persist unsent batches on NAS system storage when idle. Resume from acknowledged cursors after Windows downtime. Record gaps on overflow and document possible loss on crash before flush. Mark history coverage unknown after unclean shutdown until reconciled.
- Report catalogue and history freshness independently. During long sessions, use remote queue context for immediate exclusions. Do not describe unobserved history as never played. If a strict history window cannot be verified, offer provisional results explicitly.

**Exit test** — Replay duplicate, interrupted and out-of-order batches, a deletion, a rescan and a Windows outage. Confirm stable counts, no double-counted listens, no partial snapshot exposure and recovery without delaying playback.

### 4. Deliver a full listening session

- Start with transparent scoring across the eligible catalogue. Combine seed singer pair, composer, era, explicit favourites, manual choices and replay history. Normalize over known features. Treat one skip as weak evidence. Keep separate lists for known long-unheard songs and tracks with little evidence.
- Sequence for duration and continuity. Remove duplicate recordings and queued tracks, space films and vary composers unless the listener requested one. Explain each pick. A strict request wins over variety. Show achievable duration if the library runs short.
- Submit the whole selected session to the NAS up front. Verify ordered batch support and retry semantics before enabling retries. Default to Add to queue. Require explicit Replace. Report stale IDs and preserve existing playback on failed submission.
- When Windows is unavailable, retain ordinary NAS browsing and playback. Allow reuse of cached mixes after NAS validation. Offer a longer prebuilt queue for extended listening. Continuous unattended replenishment beyond the submitted queue is a separate capability.

**Exit test** — Queue a 60-minute mix, disconnect the remote and shut down Windows. Verify the NAS completes the submitted sequence. Test stale tracks, double taps and reconnects without duplicate additions.

### 5. Test whether audio improves recommendations

**The NAS playback engine owns every library read for acoustic analysis**, including the initial sample, subsequent additions and retries. Windows never reads the NAS share directly. The NAS pushes audio to local Windows staging. GPU analysis, voice search and ranking can continue on Windows using only local data.

#### NAS export and playback protection

- Keep audio export off unless `CADENCE_ENABLE_AUDIO_EXPORT=1`. Configure it independently of `CADENCE_DISABLE_REC_SYNC`. In `audio_export.rs`, reuse the transport gate and background scheduling from `rec_sync.rs`. Never inherit Phase 3's exception for long pauses.
- Require confirmed idle and `EnrichmentIdleGate::is_transport_storage_idle()`. Block startup until state is known. Block Loading, Playing, Paused, shutdown and the full 30 seconds after stopping. Apply this to queue maintenance, file opens, reads, retries and network dispatch.
- Coordinate playback intent and dispatch through one revocable permit. Register for cancellation before checking eligibility, then atomically admit each read and POST against the current permit generation. Playback intent immediately invalidates outstanding permits. Race pacing waits and POSTs against `cancel_notify()`. Cancel where supported, discard stale results and close the handle as soon as possible. Playback never waits for disk, a worker lock or a Windows acknowledgement.
- Allow one chunk in flight, default 256 KiB, without prefetch. Pace reads and sends separately using `CADENCE_AUDIO_EXPORT_MAX_BPS` (default 2 MiB/s) without catch-up bursts. On Linux, trial `POSIX_FADV_RANDOM` on open and `POSIX_FADV_DONTNEED` after reads. Measure read-ahead and ZFS ARC behaviour on the target NAS. Neither hints nor cancellation guarantee physical silence.

**NAS exit test** — Trigger Play during sustained export at read, pacing, POST and acknowledgement boundaries. Compare physical reads, read-ahead, NIC traffic and playback startup latency against export disabled. Correlate device traces with `/proc/<pid>/io`, `iostat` and transport events. Test unknown state, prolonged pause, resume and cooldown. Keep export disabled if export I/O overlaps protected states or playback regresses.

#### Resumable transfer and Windows staging

- Persist `rec_audio_export_queue` in SQLite on NAS system storage. Key by library, generation, track ID and file revision. Record total bytes, acknowledged offset, SHA-256 progress, status and retry count. Derive the revision from file identity, size and high-resolution modification/change timestamps. Recheck the open file and catalogue path on resume and before finalisation. Discard changed transfers and restart at zero.
- Stream SHA-256 during export. Checkpoint resumable hash state with its matching offset, or reconstruct it through bounded idle-only reads after a crash. Never hash the whole library in advance.
- In `recommendation/server.py`, `ingest.py` and `audio_stage.py`, authenticate HTTPS uploads with `ingest.key`. Reject query credentials and chunks over 512 KiB. Stage locally under a quota. Acknowledge only contiguous bytes durably stored with a recoverable cursor. Reconcile partial files with that cursor after restart.
- For the same transfer and offset, identical retries return the committed cursor even after a lost final reply. Reject conflicting bytes and gaps with the expected offset. Reconcile the sender's checkpoint with Windows on retry. Verify final length and full SHA-256 before publishing for extraction. Retain completion receipts after purging audio.
- Invalidate stale associations on deletion or generation change. Expire abandoned partial files and optionally purge verified files once all requested embeddings, descriptors and passage annotations are cached. Test outages, crashes on either side, duplicate and reordered chunks, mutation, checksum failure, quota exhaustion and cleanup.

#### Windows extraction and GPU scheduling

- Isolate optional dependencies in `recommendation/requirements-audio.txt`. Pilot MERT (`m-a-p/MERT-v1-95M`) and CLAP (`laion/larger_clap_music`) on representative Tamil recordings before bulk extraction. Check licences, dependencies, input limits, PyAV format support including DSD, peak VRAM and listening quality.
- In `audio_embed.py`, use the same source intervals for both models. Start with three 20–30 second excerpts across early, middle and late passages. Before evaluation, freeze and version the positions, silence threshold, short-track rules, downmix, model-specific resampling, window splitting, pooling and aggregation. Record decode failures and unsupported formats. Audit a labelled sample for vocal and interlude coverage. Position alone cannot identify a passage.
- Store **each excerpt embedding and the aggregate track embedding** in Windows SQLite. Key by audio SHA-256, model ID and revision, preprocessing version and excerpt index or aggregate marker. Retain source timestamps and L2-normalise vectors. Reuse unchanged results and recompute only affected entries. Keep raga labels evidence-based and defer automatic classification.
- On the 12 GB RTX 4070, prioritise interactive Whisper, then interactive Qwen2.5:7B, then offline extraction. Run MERT and CLAP sequentially outside the server event loop. Admit bounded jobs only with sufficient VRAM headroom and no pending interactive work. Yield between jobs and unload the extractor if needed. Allow for running GPU work that cannot be preempted.
- Compare peak VRAM, voice accuracy and Whisper and Qwen response latency with extraction off and under load, including cold starts. Pause extraction if interactive targets are missed. Use exact NumPy cosine search on CPU. Benchmark the proposed sub-2 ms search target at about 10,000 tracks.

#### Essentia alongside MERT and CLAP

Pilot Essentia as an optional source of measurable audio features on the same Windows-staged recordings. Verify Windows installation, licensing and reproducibility before bulk analysis. Keep the existing extraction limits and interactive priorities. Neither feature extraction nor passage matching requires additional NAS access or playback telemetry.

- For the same source intervals used by MERT and CLAP, estimate tempo (BPM), onset rate, musical key and mode, and timbre (MFCC means and deviations). Keep raw values, units, available confidence scores and missing-value reasons. Version the Essentia build, parameters and exact time bounds alongside the audio hash. Keep passage estimates separate from track summaries.
- Compare tempo by ratio, onset rate and timbre by distance after standardisation on the development set, and key and mode by agreement when reliable. Check half-time and double-time errors. Omit unreliable estimates, especially on short passages. Key and mode alone cannot establish a raga.
- Compute cosine similarity separately for MERT and CLAP. Calibrate each score and the Essentia component scores on development examples to a common scale. Combine them by weighted mean over reliable shared evidence, with a minimum evidence threshold. Freeze weights and thresholds before held-out listening. Explain only measured similarities.

#### Instrumental interlude search

For “Find songs like the second interlude in this track”, compare the requested passage directly with instrumental interludes across eligible recordings. Preserve whole-track search for ordinary “more like this” requests.

1. Mark reference intervals by ear, including songs with multiple interludes or none. For automatic candidates, scan overlapping windows across the staged recording with a validated singing-voice detector. Merge contiguous low-vocal regions between sung sections, trim silence and reject short gaps. Label intros and outros separately. The three fixed excerpts can miss an entire interlude.
2. Record start and end times, confidence, detector revision and any manual correction. Use chronological order for first and second interludes. If the requested passage is ambiguous, ask for a timestamp or range. If no reliable passage exists, offer whole-track search explicitly.
3. Extract MERT, CLAP and Essentia features within each passage boundary. Keep these separate from the fixed excerpts used for track averages. Compare the selected seed against each eligible interlude using the calibrated scores. Retain the best qualifying match per recording, exclude the seed and its reissues, and apply the usual queue exclusions. Return both time ranges and the matching evidence. Queue the full song.
4. Test missed interludes, vocal bleed, silence, instrumental introductions and duplicate editions. Measure detection precision and recall against hand labels using a frozen overlap threshold. Blindly compare passage results with whole-track results for the same requests. Report accepted matches per ten, coverage, latency and any bias towards tracks with more candidate passages.

#### Blind comparison and release decision

1. In `eval_audio.py`, collect 30–50 favourite seeds across eras, singers, duets and styles. Reserve unseen seeds before tuning. Label good follow-ups and plausible unwanted matches for a development subset.
2. In `engine.py`, compare `metadata_only`, `audio_only` and `hybrid`. Preserve explicit filters, queue exclusions, recording deduplication and Phase 4 sequencing. Hybrid falls back to metadata where vectors are missing. Report coverage and exclude unsupported comparisons from audio-only scoring. Never claim acoustic evidence for a fallback.
3. Freeze the Phase 4 baseline, catalogue, history, structured requests, model settings, weights and minimum improvement and no-regression thresholds before held-out listening. Keep Qwen out of ranking. Randomise and blind list order for each seed. Check for clustering by mastering or reissue decade separately from original film year.
4. Report preference, accepted songs per ten suggestions, genuine rediscoveries per session, early skips, unwanted repeats and interruptions per seed and overall. Track interactive performance separately.

5. Compare MERT, CLAP and Essentia individually, then MERT plus CLAP with and without Essentia on the same eligible tracks. Report coverage separately. Keep all editions and passages of each recording in the same evaluation split.

**Release decision** — Leave audio ranking disabled by default. Enable it only if held-out preference beats the frozen baseline by the agreed margin without reducing rediscovery or session quality. Adopt Essentia only where it improves the comparison. Gate interlude search separately on pre-agreed detection, listening and latency targets. NAS export must independently pass its interruption test.

### 6. Evaluate local Qwen assistance

Extend the existing optional Ollama intent fallback with Qwen2.5:7B. Evaluate each capability separately against the best validated Phase 5 configuration, retaining Phase 4 if audio did not qualify.

- **Musical intent and conversation.** Translate Tamil, English and mixed requests into explicit constraints and soft preferences. For “songs like Mandram Vandha Thendralukku, especially the interludes, but fewer familiar hits”, resolve the seed locally and favour rediscovery. Carry constraints through follow-ups and clarify ambiguous edits. Use excerpt similarity for vocals, orchestration or interludes only after validating passage identification.
- **Taste and mood.** Build editable local preference profiles from explicit feedback and listening evidence. Test semantic mood discovery. Keep inferred moods, instruments and ragas separate from verified metadata and never write them to tags.
- **Explanations and reranking.** Explain picks using recorded ranking evidence. Separately test Qwen reordering a bounded shortlist of eligible NAS IDs. Reject invented IDs and reapply exclusions, filters, deduplication and sequencing. Fall back to deterministic results on timeout, invalid output or unavailable Ollama. Preserve preview and explicit queue confirmation.

**Exit test** — Compare interpretation accuracy, follow-up corrections, explanation fidelity and latency with Qwen assistance on and off. Blind-test ranking changes on fresh held-out seeds using Phase 5 metrics. Require zero explicit constraint violations or unintended queue changes.

## Proposed interface contracts

| Operation | Minimum contract |
| --- | --- |
| POST /v1/catalogue/batches | Library, generation, revision, batch ID, snapshot boundary or changes → committed cursor |
| POST /v1/history/batches | Library, sequence range, events, coverage gaps → committed cursor |
| POST /v1/audio/chunks | Library, generation, track ID, file revision, total bytes, offset, chunk, final flag and final SHA-256 → committed `acked_offset` and verification status |
| POST /v1/transcribe | Short audio clip, optional language hints → editable transcript |
| POST /v1/query | Text or structured intent, seed, exclusions, duration → interpretation, alternatives, ranked track IDs, reasons, freshness |
| POST /v1/feedback | Request ID, track ID, explicit preference, event ID → reversible preference |

These are new Windows endpoints. The remote continues to use Cadence's authenticated NAS control channel for playback. Validate library identity before accepting results, particularly when switching playback engines.

## [AUDIOPHILE IMPACT ASSESSMENT]

The Windows service may analyse its own local data at any time. The following controls apply to the NAS integration.

| Area | Proposed controls and verification |
| --- | --- |
| Disk I/O | No recommendation reads, writes, batch queries or exports during Loading, Playing, Paused or the 30 seconds after stopping. Cancel pending work on state change and verify with I/O traces. |
| Network/NIC | Push bounded, rate-limited batches only while idle. Stop dispatch immediately on playback intent. Measure in-flight traffic at transitions. No new heartbeat or NAS proxy for voice. |
| Thread/CPU | Keep capture off the streaming loop. Reuse idle scheduling with low CPU and I/O priority. Verify NAS affinity against actual CPU layout, reserving cores 0/1 and the streaming core. |
| Memory | Bound event buffers and export pages. No streaming-loop allocations, blocking, changes to locked audio memory or pressure on VirtualLock or Linux locked-memory headroom. Test overflow and cancellation. |

Require explicit approval before NAS implementation. Run targeted tests and Tier 2 resource comparisons against the current NAS baseline, including interrupted sync at playback start. Escalate to Tier 3 playback validation if audio delivery may be affected. Keep export independently disableable.

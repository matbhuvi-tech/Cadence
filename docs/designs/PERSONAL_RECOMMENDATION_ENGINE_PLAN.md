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

1. Keep pending track IDs and revisions in the export queue. If playback state is unknown, defer work. Start only when the engine confirms idle and the 30-second post-stop cooldown has elapsed. Paused, Loading and Playing are ineligible.
2. Allow one bounded read at a time. Check eligibility at dispatch for every chunk under the same coordination mechanism that revokes export on playback intent. Limit disk throughput as well as network throughput. Never prefetch a backlog.
3. On playback intent, revoke dispatch immediately and cancel outstanding work where supported. Never wait for a Windows acknowledgement on the playback path. Resume from the last acknowledged chunk in the next eligible window, restarting any changed track. Analyse only verified complete inputs.
4. Test Play during a sustained export on the target NAS. Trace outstanding physical reads, filesystem read-ahead, network traffic and playback startup latency against an export-disabled baseline. Cancellation alone cannot guarantee disk silence. Keep export disabled if background I/O overlaps protected states.

- Collect 30–50 favourite seeds across eras, singers, duets and styles. For a subset, label good follow-ups and plausible but unwanted matches. Reserve unseen seeds for the final comparison.
- Compare metadata-only ranking with audio-only and hybrid lists in blind listening tests. Evaluate MERT and one alternative on identical excerpts spanning vocal passages and interludes. Check whether results cluster by mastering era instead of musical character.
- Cache vectors by audio identity, model and preprocessing version. Start with exact CPU similarity and use the GPU for extraction. Recompute only affected items. Keep raga labels evidence-based and defer automatic classification until separately evaluated.

**Release decision** — Keep audio ranking only if preferred on held-out seeds without reducing rediscovery or session quality. Track accepted songs per ten suggestions, genuinely rediscovered songs per session, early skips, unwanted repeats and interruptions. Compare against the same metadata baseline. Track voice accuracy and response latency separately.

## Proposed interface contracts

| Operation | Minimum contract |
| --- | --- |
| POST /v1/catalogue/batches | Library, generation, revision, batch ID, snapshot boundary or changes → committed cursor |
| POST /v1/history/batches | Library, sequence range, events, coverage gaps → committed cursor |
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

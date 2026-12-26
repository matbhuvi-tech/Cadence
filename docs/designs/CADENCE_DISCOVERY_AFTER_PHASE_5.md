# Cadence discovery after Phase 5

18 December 2026 · Proposed delivery plan · [Original plan](PERSONAL_RECOMMENDATION_ENGINE_PLAN.md) · [Discovery brainstorm](https://chatgpt.com/share/6b247030-c99c-83e8-a633-4aa25daaa77c)

## First decision

The listener accepted the current weights. Proceed to More Like This on mobile and desktop. The implementation sequence below supersedes the earlier tuning and listening prerequisites for this personal rollout. The offline pilot is complete and live catalogue identity is the first dependency.

## What the December 17 run supports

Counts come from the local files in `recommendation/tamil_collection/`. This is an audit of saved outputs. Listening quality, NAS identity coverage, history completeness and playback safety remain unverified.

| Observation | Consequence |
| --- | --- |
| 5,203 inventory entries, 5,135 distinct ready hashes, 68 exclusions | Separate 24 duplicate-content entries from 35 ValueError, 4 PatchWelcomeError, 4 InvalidDataError and 1 CalledProcessError. Review only affected files later. Preserve the extraction. |
| 1,133 ready rows have year, 2,253 have either year or release_year. 154 titles match Track plus digits. | Resolve credits and original film year from the authoritative catalogue. Keep unknowns explicit. Defer decade mixes. |
| 25,675 song matches, exactly five per seed. Only 4,093 files appear as a suggestion. | Measure exposure and refill after exclusions. Absence from these short lists alone does not prove poor ranking. |
| 6,697 distinct source/start pairs from 3,369 files, 33,485 passage matches | 1,766 files have no candidate. Sample those for missed passages. One file, Vadakka Thekka Original, appears 175 times. Check for generic matches and bias toward songs with many passages. |
| 280 of 5,135 song first choices and 332 of 6,697 passage first choices share the seed's normalized album and title | Review likely alternate editions before tuning. Hey Goodbye Nanba from Aayitha Ezhuthu (Sony) points back to Aayitha Ezhuthu. Preserve genuinely different performances. |

To reproduce the last row, filter each CSV to rank 1 and compare both sides using `tamil_collection.identity`. Its 4,524 distinct keys across ready files are review hints. Never merge on this key alone.

## Milestone 1 — A trustworthy listening set

1. Freeze the ready manifest, collector source and model revisions, feature schemas and checksums alongside an existing offline catalogue and history export. Keep paths and fingerprints private. The collector is currently untracked. Preserve its exact version before editing. If no export is available, record that dependency and restrict the pilot to offline inspection until one is approved.
2. Build a reversible mapping from source and SHA to NAS track ID, recording group and edition. Use exact catalogue identifiers or unique verified path matches first. Review ambiguous matches with duration, credits and available audio evidence. Separate covers, reprises and alternate vocals. Keep playable editions selectable. Report matched, ambiguous, missing and unavailable counts. No ambiguous ID may enter a preview.
3. Validate cached MERT and CLAP dimensions, norms, finite values, model revisions and passage alignment with Essentia features. Quarantine failures individually. Run the Aayitha Ezhuthu regression case and a distinct-version counterexample. Require zero confirmed seed reissues and zero duplicate recording groups in every test list.
4. Generate a ten-seed development pack with ranked IDs, hidden system key, evidence and a simple listener score sheet. Include a compilation, an alternate edition, sparse metadata and at least one lesser-played favourite. This is the first useful deliverable.

### Milestone 1 results on 18 December

The private working set is in `recommendation/listening_sets/2/`. Use run 2. The first checker incorrectly expected 26 timbre values. The extractor produces 24. Run 2 validated all 5,135 tracks and 6,697 passage alignments, with zero rejected rows. The audit checks saved JSON and checksums, without rereading source audio. The manifest contains 5,064 WAV, 65 M4A, 5 FLAC and 1 MP3 files.

The frozen December 15 catalogue at revision 1457 contains 5,943 tracks. History is unobserved. The Windows Master share's Tamil folder agrees with the saved collection root. Hashing those Windows paths produced zero exact catalogue IDs. Normalized album and title plus duration within one second yielded 2,098 provisional candidates. Another 576 remain ambiguous and 2,461 lack a matching album/title key. Availability is unknown. These counts describe matching evidence only.

Use `pilot/listen.html` and `pilot/score_sheet.csv` for offline review. Keep `pilot/answer_key.json` closed until scoring is complete. The ten development seeds include a compilation, an alternate edition and three undated tracks. There is no verified lesser-played favourite yet. Two balanced, blinded lists per seed compare MERT and CLAP cosine similarity across the validated tracks. Five picks per list exercise the ballot workflow. A future controlled comparison remains optional.

Before enabling queue previews, obtain a verified engine-side path or source-to-ID export for this library generation, check availability and reconcile recording groups across editions. Confirm a lesser-played favourite with the listener or from reliable feedback. Text exclusions on the ballot are conservative and never merge catalogue entries. No DSD mapping is needed to close the offline pilot.

For a fresh run from `recommendation/`, choose an unused integer and keep playback fully stopped from 30 seconds before starting until both commands finish. Outputs are private and ignored by Git. The scripts refuse to overwrite an existing set or ballot.

```powershell
& ".venv\Scripts\python.exe" listening_set.py --playback-stopped 3
& ".venv\Scripts\python.exe" listening_pack.py --playback-stopped 3
& ".venv\Scripts\python.exe" -m unittest test_listening_set test_phase5 test_preview test_phase4
```

### Runtime only — prefer DSD when constructing the queue

Milestone 1 uses the existing 5,135 ready files unchanged. No DSD inventory, decoding, embedding, or edition mapping is required for the pilot. Rank each recording once without format weighting. At runtime, after ranking and before queue confirmation, resolve each recording against the current prepared catalogue. When the original WAV and its verified corresponding DSD edition are both playable, preview and queue the DSD track ID. A newly linked conversion needs no reanalysis. Keep both files independently selectable in the catalogue.

- Link conversions using verified source provenance or a confirmed mapping. Matching titles alone are insufficient. Keep the analysis source separate from the playback ID so a WAV embedding can recommend its DSD counterpart even when only the WAV was analysed. Verify timing alignment before transferring passage timestamps.
- Apply seed, queue and recent-play exclusions across both versions. If WAV is already queued, skip the pair and leave the existing queue untouched.
- Honour an explicit WAV choice. If DSD is unavailable or unsupported on the selected output, propose the original WAV when allowed and show its format before confirmation. If availability changes after preview, refresh the choice before submitting.
- Test both versions present, WAV-only analysis, either version already queued, DSD unavailable, explicit WAV selection and an unrelated performance with the same title. Use the same edition selection in both listening-test arms.

## Milestone 2 — Connect the existing analysis to Cadence

**Pilot scoring.** Keep means “I would happily listen to this song immediately after the seed.” Store the judgment against the ordered seed and suggestion pair. A skip applies to that pairing. Neither rating establishes a global song preference. Evaluate transitions between successive queue entries separately.

The listener kept 85 of 99 rated suggestions (CLAP 45/49, MERT 40/50). One suggestion was unrated. Two seeds accounted for the entire five-keep advantage. The pilot compared individual models. Keep the established blend by listener preference. No further scoring round is required for implementation.

### 2A — Verify recording identity first

Build a read-only reconciliation report in the Windows recommendation project. Use the frozen manifest, catalogue and a private mapping from Core. First prove the method on the ten seeds and 100 suggestion slots, then run it across all 5,135 files.

1. Inspect the existing Core export and track ID projection in `core_runtime/rec_sync.rs` and `core_runtime/mod.rs`. Use a verified export if available. Otherwise extend the guarded export with a versioned digest of the path relative to the configured Tamil root, using identical separator and Unicode rules on both ends. Keep absolute paths private. Include library, generation, revision, public track ID, availability, edition format and any established recording link.
2. Join unique keys and check duration and available source revision evidence. Flag collisions, moved files and conflicting evidence for review. Reuse verified mappings across unchanged revisions. Invalidate stale links on rescan. Album, title and duration alone stay provisional.
3. Preserve separate playable IDs for each edition. Test the Aayitha Ezhuthu reissue, distinct vocal versions, a compilation, a moved track and a verified WAV/DSD pair. Record one status per source and account for all 5,135. Only verified, available IDs qualify for audio previews. Require one real seed with five verified follow-ups for the first end-to-end demo. Report remaining gaps explicitly.

### 2B — Build and verify the Windows index

Reuse `tamil_collection.py` scoring and cached MERT, CLAP and Essentia data. Freeze song weights at **45% MERT, 30% Essentia, 25% CLAP** and passage weights at **50%, 40%, 10%** in the same order. Preserve percentile fusion, album masking and the existing year adjustment once. Check the collector and its dependencies into version control without private data.

Build a versioned index offline. Store a proposed 100 ranked candidates per seed with component scores and stable identifiers. The current five-row CSV cannot refill a list after exclusions. Validate the top five against the frozen song CSV before applying additional recording exclusions. Investigate differences and measure index size, build time and lookup latency. Publish by atomic swap only after validation. Retain the last compatible index for rollback.

### 2C — Serve a preview without changing the queue

Pass an explicit More Like This request through `recommendation/server.py`, `intent.py` and `engine.py`. Use the existing authenticated query route and keep ordinary text and voice requests working. The current default is metadata only. Preserve the approved audio order without a second hybrid weighting pass.

- Accept a pinned seed ID, catalogue identity, excluded queue IDs and limit. Resolve the seed to its recording even when the current track is DSD. Filter the seed, alternate editions, queued groups, unavailable tracks and explicit exclusions. Refill from the ranked candidates.
- Resolve the preferred playable edition at runtime using the edition selection rules above. Return ordered public IDs, title, album, format, supported reasons, catalogue freshness and ranking source. If output support is unknown, require confirmation before claiming compatibility.
- For missing coverage, offer clearly labelled metadata suggestions or a shorter list. Fail closed on a library mismatch. Test stale revisions, empty results, repeated requests and Windows unavailability. No preview request may mutate the queue.

## Milestone 3 — More like this

The user should be able to choose a next song without losing the current album or queue. Reuse the request and preview flow in `pwa/src/MusicRequest.tsx` and `src/components/Modals/AskMusicModal.tsx`. Trace `server.py` through `intent.py` to `engine.handle`, whose default is metadata only. Test that the selected mode and seed actually reach scoring.

Mobile opens a sheet and desktop a side panel. Pin the seed, show five distinct picks with one supported reason each, and offer a ten-song mix preview. Let the listener ask for fewer familiar songs where history permits. Artwork opens the album. Back restores the seed and scroll position. Only an explicit queue action sends selected NAS IDs for validation. Reject stale selections safely. Keep the current queue intact if Windows disconnects. Verify with a real phone and desktop, including an already queued alternate edition, missing vectors and an unavailable server.

### Delivery and release checks

1. Deliver the mobile Now Playing action first. Reuse the validated append path in `MusicRequest.tsx`. Show five songs and let the listener append one or several. Revalidate the queue revision and edition at confirmation. A double tap must append only once.
2. Deliver desktop parity through the same contract and add the ten-song preview after the five-song flow passes. Keep the original seed visible through playback changes. When history is unobserved, omit familiarity claims.
3. Run the recommendation unit suites, controller tests, type checks and a real phone and desktop session. Verify an unchanged current track, preserved queue order, correct DSD preference, WAV fallback and uninterrupted playback after the phone disconnects and Windows sleeps. Measure warm preview latency and resource use against the existing flow. Record hardware checks separately.
4. Enable for the personal library behind a reversible setting. Disable on wrong editions, stale IDs, unintended queue changes or playback regressions. Revert to the existing metadata flow without rewriting the queue.

## Milestone 4 — Home and Musical Moments

Keep Home, Library and Search. In `pwa/src/components/Home/HomeView.tsx`, retain the device selector, queue access and existing shelves as fallback. Replace Library Highlights first with a stable featured mix built from the tested preview. With verified engine history, show Recently Played and three to five Because You Played picks. Keep Recently Opened labelled accurately until then. Use Recently Added only with reliable import dates. Never infer a play from opening an album.

Test Musical Moments separately. Hand-label 30 full songs across zero, one and multiple predicted passages, including intros and vocal bleed. Match intervals one to one at intersection over union of at least 0.5. Proposed pilot targets are 90% precision and 75% recall. Compare passage search against whole-track results blind on fresh requests and require higher acceptance and measured responsive previews before promotion. Show both time ranges and queue the whole song. Offer timestamp clarification when numbering is uncertain. Start inside a song, then promote proven moments to Home.

Defer continuous radio until a finite mix survives controller loss and queue edits. Defer personalized daily mixes until history is trustworthy. Evaluate Qwen first on Tamil and mixed-language interpretation against frozen requests, with no authority to invent tracks or change the queue.

## [AUDIOPHILE IMPACT ASSESSMENT]

This document changes no runtime behavior. The first experiment uses offline copies on Windows with playback stopped and cooldown elapsed. No NAS scan, live SQLite batch, new background service or audio extraction is required for planning.

- Disk — suspend all nonessential work during Loading, Playing, Paused and 30 seconds after stop. Future previews use prepared memory only during playback. A cache miss must never trigger library reads.
- Network — no polling or automatic artwork bursts. Use bounded user-requested responses. Keep transport pacing unchanged.
- CPU — no new playback workers or changes to Core 0/1, streaming affinity or priorities. Measure controller and engine load before enabling integration.
- Memory — bound preview size and keep vectors outside the audio process. Leave VirtualLock and stream buffers unchanged.

Require human review before playback-sensitive implementation. Run targeted Phase 4, Phase 5, preview and controller tests, measure latency and resource impact against baseline, and verify NAS interruption protection independently before rollout. Disable the discovery extension on regression and preserve the existing queue and metadata path.

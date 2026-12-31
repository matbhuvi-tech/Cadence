# Album enrichment

Cadence checks album and track metadata in the background while playback is idle. It can save a verified composer or singer to the catalogue even when another song on the same album needs your attention. Automatic catalogue changes leave the audio files untouched. Writing file tags is a separate action in **Curate**.

In Cadence Desktop, open **Engine Storage & Library Folders → Album Enrichment → View enrichment status**. The page refreshes every 15 seconds while idle. If you want to stop background work, choose **Pause** on the Album Enrichment card. Choose **Resume** to continue.

## How a soundtrack moves through Cadence

Suppose you kept five songs from a film whose soundtrack lists seven. Cadence can identify the film and verify the five recordings without requiring the two missing songs. If one title appears twice with different singers, you may still need to listen to your copy to identify the version.

If a provider lists several movements as one recording, Curate can exclude the shared title and credits from the provider selection. You can still apply album details. Open **All tracks** to review the individual movements and enter any credits you can verify.

### Use filenames as track titles

Renaming a file leaves its embedded title intact. After rescanning, open the album in Curate and choose **Use filenames as track titles** above Tracks. Check **Changed** before selecting **Apply**. Cadence removes the last extension and keeps numbering and punctuation. The command leaves manually edited titles in the current draft and singer credits alone. Apply updates the catalogue. The files keep their names and tags.

### Active Channel

Cadence compares local tags, folder names and tracks with Apple Music candidates and Wikipedia soundtrack credits. When a film name is unclear, it can search using pairs of distinctive song titles. Optional SearXNG and Qwen can help find alternate spellings and align credits. Steps run as needed. A successful match can skip later lookups.

For Tamil film soundtracks, Cadence distinguishes playback singers from composers and lyricists. A composer who also sings can appear in both roles. The film year can differ from a reissue year. Matching a song from a compilation does not require moving the file or turning the compilation into a film album.

### Deep Research

Cadence reuses saved evidence and can fill gaps with additional lookups. It checks individual fields such as album title, album artist, composer, year, genre, track title and singers. Optional Gemini Batch can research unresolved fields independently of Qwen and SearXNG. For recordings that remain ambiguous, AcoustID can identify a fingerprint and MusicBrainz can supply recording details.

Verified changes can be saved immediately. Conflicting versions, protected edits and insufficient evidence can leave an album in **Manual review**. A completed investigation can be reconsidered after a relevant algorithm or model change. Waiting longer alone does not restart it.

## Read the dashboard

Use **Live requests** and **View queue breakdown** to see what is due now, busy or waiting for a retry. Use **Auto-applied by field** to see what happened over the selected time period. Expand a step to see each field and where it went next.

| Metric | What it counts |
| --- | --- |
| Albums due now | Albums eligible for dispatch at the latest refresh |
| Received | Field attempts during the selected period, including retries |
| Applied | Catalogue changes saved at this step |
| Already correct | Fields that already held the verified value |
| Moved on | Transfers to another step, with the destination shown on expansion |
| Pending | Attempts deferred at that point in time |
| Manual review | Fields referred for a human decision |
| No match | Lookups that found no qualifying match |
| Write skipped / Proposal dropped | A write was skipped or a proposal was superseded |

For example, **108 moved on** from Apple Music means 108 field transfers. Some may have gone straight to Gemini, and others may already be complete. Check the destination labels before attributing them to Wikipedia. One album can generate many attempts, so adding the rows will double-count work.

**All fields accounted for** means the recorded outcomes balance. Some may still be pending or awaiting review. The applied changes breakdown credits the evidence source, which can differ from the step that made the decision.

## When progress stops

1. Check that playback has stopped and the 30-second cooldown has elapsed. Pausing music still defers background work.
2. Check **Provider retries** for a temporary outage. Other eligible work can continue while a provider recovers.
3. Open **Curate** for unresolved fields. Compare track versions and listen if the filename and credits leave the recording unclear. After fixing a provider configuration problem, use **Re-enrich** on the affected folder to retry.

## Privacy and cost

Online lookups can send album names, track titles, credits or acoustic fingerprints to providers. SearXNG can forward search terms to external search engines even when Qwen runs locally. See the [Recommendation Engine guide](./recommendation-engine) for optional local components.

Gemini Batch can incur API charges when configured. Google Search grounding is off by default. Leaving it off still allows paid Gemini requests using supplied evidence. Field counts include retries and cached work, so use provider billing records to check spend. See [configuration](./configuration) for background worker and search controls.

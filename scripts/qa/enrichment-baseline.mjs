// Private export in, aggregate-only reproducible fixture out. No identifiers, paths or metadata leave this process.
import fs from 'node:fs';
import assert from 'node:assert/strict';
const [input, output, cohortOutput] = process.argv.slice(2);
if (!input || !output) throw new Error('Usage: node scripts/qa/enrichment-baseline.mjs PRIVATE_EXPORT OUTPUT_JSON [COHORT_JSON]');
const data = JSON.parse(fs.readFileSync(input, 'utf8').replace(/^\uFEFF/, ''));
const counts = rows => Object.fromEntries([...rows.reduce((m, r) => m.set(r.status, (m.get(r.status) ?? 0) + 1), new Map())].sort());
const exhausted = data.enrichment_track_state.filter(r => r.status === 'no_match' && r.reason_code === 'transient_exhausted');
const corrupted = new Set(data.releases.filter(r => r.title?.trim().toLowerCase() === 'alaigal oyivathillai').map(r => r.id));
const result = { releases: data.releases.length, tracks: data.tracks.length,
  albumStates: counts(data.enrichment_album_state), trackStates: counts(data.enrichment_track_state),
  historicalTransientMisses: exhausted.length, affectedReleases: new Set(exhausted.map(r => r.release_id)).size,
  rateBreakerMisses: exhausted.filter(r => /^rate\/breaker deferred \d+s$/.test(r.last_error ?? '')).length,
  genuineAcoustidMisses: data.enrichment_track_state.filter(r => r.status === 'no_match' && r.reason_code === 'acoustid_no_match').length,
  corruptionClusterReleases: corrupted.size,
  transientMissesInCorruptionCluster: exhausted.filter(r => corrupted.has(r.release_id)).length };
assert.equal(Object.values(result.albumStates).reduce((a,b)=>a+b,0), data.enrichment_album_state.length);
assert.equal(Object.values(result.trackStates).reduce((a,b)=>a+b,0), data.enrichment_track_state.length);
fs.writeFileSync(output, JSON.stringify(result, null, 2) + '\n');

 
// Reproducible row-level relationships without exporting private IDs, paths,
// text, URLs, timestamps, fingerprints, or provider payloads.
if (cohortOutput) {
  const releaseOrdinals = new Map(data.releases.map((r,i) => [r.id,i+1]));
  const trackOrdinals = new Map(data.tracks.map((r,i) => [r.id,i+1]));
  const tracks = new Map(data.tracks.map(r => [r.id,r]));
  const overlays = new Map(data.metadata_overlays.filter(r => r.entity_type === 'track' && r.field_name === 'track_artist').map(r => [r.entity_id,r]));
  const albums = new Map(data.enrichment_album_state.map(r => [r.release_id,r]));
  const knownStatuses = new Set(['resolved_auto','no_match','needs_review','user_locked','unsupported_format','pending','failed']);
  const missing = value => !value?.trim() || /^(unknown( artist| album| title| performer)?|untitled|\[untitled\]|untitled album|none|n\/a|na|null|undefined|blank|artist|album|various( artists)?|va|v\.a\.|v\/a|untagged|0000)$/i.test(value.trim()) || /^(\?+|[0-9 -]+|(?:track ?|audiotrack |track_|cd |disc ) *[0-9]+)$/i.test(value.trim());
  const rows = data.enrichment_track_state.map(r => {
    const t=tracks.get(r.track_id),o=overlays.get(r.track_id);
    assert(t && releaseOrdinals.has(r.release_id) && knownStatuses.has(r.status));
    const reason=r.reason_code === 'transient_exhausted' ? 'transient_exhausted' : r.reason_code === 'acoustid_no_match' ? 'acoustid_no_match' : 'other';
    return [trackOrdinals.get(r.track_id),releaseOrdinals.get(r.release_id),r.status,reason,
      /^rate\/breaker deferred \d+s$/.test(r.last_error ?? ''),Boolean(t.is_online),
      missing(o?.value_text?.trim() || t.artist_credit),Boolean(o?.locked || albums.get(r.release_id)?.status === 'user_locked'),
      corrupted.has(r.release_id)];
  }).sort((a,b)=>a[0]-b[0]);
  const columns=['trackOrdinal','releaseOrdinal','status','reasonClass','rateBreaker','online','placeholderArtist','snapshotLocked','corruptionCohort'];
  fs.writeFileSync(cohortOutput,JSON.stringify({columns,rows},null,0)+'\n');
}

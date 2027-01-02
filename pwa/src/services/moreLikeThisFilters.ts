import type { CoreCatalogTrack } from './coreRemoteClient';

export type MoreLikeThisTab = 'sound' | 'artist' | 'composer';

export interface ComposerOrAlbumArtistFilter {
  names: string[];
  source: 'composer' | 'album_artist';
}

export interface MobileSimilarTrackItem {
  id: string;
  title: string;
  album?: string | null;
  composer?: string | null;
  singers?: string[];
  release_id?: string | null;
  format?: string | null;
  edition?: string | null;
  seconds?: number | null;
  score?: number;
  reasons?: string[];
  is_dsd?: boolean;
  is_pggb?: boolean;
  preferred_dsd_used?: boolean;
}

export interface MobileSimilarPreviewResponse {
  library: string;
  as_of: string;
  results: MobileSimilarTrackItem[];
  ranking_source?: string;
  notice?: string;
  suggestion?: string;
}

export interface BuildMobileLocalMoreLikeThisParams {
  tab: 'artist' | 'composer';
  seedTrack: CoreCatalogTrack | undefined;
  catalogTracks: readonly CoreCatalogTrack[];
  excludeTrackIds: readonly string[];
  selectedArtist?: string;
  limit?: number;
}

const PLACEHOLDER_REGEX =
  /^(unknown(?:\s+(?:artist|composer|album|title))?|various(?:\s+artists)?|va|v\.a\.|v\/a|n\/a|na|artist|untagged|untitled|\[untitled\]|none|null|undefined|blank|\?+)$/i;

export function normalizeNameKey(name: string): string {
  return name.toLowerCase().replace(/[.\-_,\s]+/g, '');
}

export function isPlaceholderTag(val?: string | null): boolean {
  if (!val) return true;
  const trimmed = val.trim();
  if (!trimmed) return true;
  return PLACEHOLDER_REGEX.test(trimmed);
}

export function splitArtistCredits(raw?: string | null): string[] {
  if (!raw || isPlaceholderTag(raw)) return [];
  const parts = raw.split(/\s*(?:,|;|&|\/|\bfeat\.?\b|\bft\.?\b|\bfeaturing\b)\s*/i);
  const result: string[] = [];
  const seen = new Set<string>();
  for (const part of parts) {
    const trimmed = part.trim();
    if (!trimmed || isPlaceholderTag(trimmed)) continue;
    const key = normalizeNameKey(trimmed);
    if (!key || seen.has(key)) continue;
    seen.add(key);
    result.push(trimmed);
  }
  return result;
}

export function extractSeedTrackArtists(track?: CoreCatalogTrack): string[] {
  return splitArtistCredits(track?.artist);
}

export function extractSeedComposerOrAlbumArtist(
  track?: CoreCatalogTrack
): ComposerOrAlbumArtistFilter | null {
  const composers = splitArtistCredits(track?.composerName);
  if (composers.length > 0) {
    return { names: composers, source: 'composer' };
  }
  const albumArtists = splitArtistCredits(track?.albumArtist);
  if (albumArtists.length > 0) {
    return { names: albumArtists, source: 'album_artist' };
  }
  return null;
}

export function orderArtistsForPicker(
  artists: readonly string[],
  composerFilter: ComposerOrAlbumArtistFilter | null
): string[] {
  if (artists.length <= 1 || !composerFilter || composerFilter.source !== 'composer') {
    return [...artists];
  }
  const composerKeys = new Set(composerFilter.names.map(normalizeNameKey));
  const nonComposerArtists: string[] = [];
  const composerArtists: string[] = [];
  for (const artist of artists) {
    if (composerKeys.has(normalizeNameKey(artist))) {
      composerArtists.push(artist);
    } else {
      nonComposerArtists.push(artist);
    }
  }
  return [...nonComposerArtists, ...composerArtists];
}

export function normalizeAlbumKey(raw?: string | null): string {
  if (!raw) return '';
  return raw
    .normalize('NFKD')
    .replace(/[\u0300-\u036f]/g, '')
    .replace(/[‘’]/g, "'")
    .replace(/[“”]/g, '"')
    .replace(/[–—]/g, '-')
    .replace(
      /\s*\((?:original\s+motion\s+picture\s+soundtrack|original\s+soundtrack|original\s+score|motion\s+picture\s+soundtrack|original\s+film\s+soundtrack|ost)\)/gi,
      ''
    )
    .replace(
      /\s*\[(?:original\s+motion\s+picture\s+soundtrack|original\s+soundtrack|original\s+score|motion\s+picture\s+soundtrack|original\s+film\s+soundtrack|ost|dsd\d*|flac|wav|alac|hi-?res|ep|deluxe(?:\s+edition)?|remastered|expanded|special\s+edition)\]/gi,
      ''
    )
    .replace(
      /\s*-\s*(?:ep|single|lp|deluxe(?:\s+edition)?|remastered|expanded(?:\s+edition)?|bonus\s+track\s+version|original\s+soundtrack|ost)\b/gi,
      ''
    )
    .replace(/\s*\((?:ep|deluxe(?:\s+edition)?|remastered|expanded|special\s+edition)\)/gi, '')
    .replace(/\s*[([]\s*(?:disc|cd)\s*\d+\s*[)\]]/gi, '')
    .replace(/\s+/g, ' ')
    .trim()
    .toLowerCase();
}

function isTrackDsdFormat(track: CoreCatalogTrack): boolean {
  const formatUpper = (track.format || '').toUpperCase();
  return formatUpper.includes('DSD') || formatUpper === 'DSF' || formatUpper === 'DFF';
}

function hashSeededTrack(seedKey: string, trackId: string): number {
  const input = `${seedKey}::${trackId}`;
  let hash = 0x811c9dc5;
  for (let i = 0; i < input.length; i += 1) {
    hash ^= input.charCodeAt(i);
    hash = Math.imul(hash, 0x01000193);
  }
  return hash >>> 0;
}

function compareAudiophileEdition(a: CoreCatalogTrack, b: CoreCatalogTrack): number {
  const dsdA = isTrackDsdFormat(a) ? 1 : 0;
  const dsdB = isTrackDsdFormat(b) ? 1 : 0;
  if (dsdA !== dsdB) return dsdB - dsdA;

  const srDiff = (b.sampleRate ?? 0) - (a.sampleRate ?? 0);
  if (srDiff !== 0) return srDiff;

  const bdDiff = (b.bitDepth ?? 0) - (a.bitDepth ?? 0);
  if (bdDiff !== 0) return bdDiff;

  return a.id.localeCompare(b.id);
}

function compareCandidateDisplayOrder(
  a: CoreCatalogTrack,
  b: CoreCatalogTrack,
  seedKey: string
): number {
  const dsdA = isTrackDsdFormat(a) ? 1 : 0;
  const dsdB = isTrackDsdFormat(b) ? 1 : 0;
  if (dsdA !== dsdB) return dsdB - dsdA;

  const srDiff = (b.sampleRate ?? 0) - (a.sampleRate ?? 0);
  if (srDiff !== 0) return srDiff;

  const bdDiff = (b.bitDepth ?? 0) - (a.bitDepth ?? 0);
  if (bdDiff !== 0) return bdDiff;

  const hashDiff = hashSeededTrack(seedKey, a.id) - hashSeededTrack(seedKey, b.id);
  if (hashDiff !== 0) return hashDiff;
  return a.id.localeCompare(b.id);
}

function toMobileSimilarTrackItem(
  track: CoreCatalogTrack,
  reason: string,
  matchedArtistKeys?: ReadonlySet<string>
): MobileSimilarTrackItem {
  const extractedSingers = extractSeedTrackArtists(track);
  const singers =
    matchedArtistKeys && matchedArtistKeys.size > 0
      ? [
          ...extractedSingers.filter((name) => matchedArtistKeys.has(normalizeNameKey(name))),
          ...extractedSingers.filter((name) => !matchedArtistKeys.has(normalizeNameKey(name))),
        ]
      : extractedSingers;
  return {
    id: track.id,
    title: track.title,
    album: track.album || null,
    composer: track.composerName || track.albumArtist || null,
    singers,
    release_id: track.releaseId || null,
    format: track.format || null,
    seconds: track.durationSeconds ?? null,
    is_dsd: isTrackDsdFormat(track),
    reasons: [reason],
  };
}

export function buildLocalMoreLikeThisMatches({
  tab,
  seedTrack,
  catalogTracks,
  excludeTrackIds,
  selectedArtist,
  limit = 5,
}: BuildMobileLocalMoreLikeThisParams): MobileSimilarPreviewResponse {
  const rankingSource = tab === 'artist' ? 'local_artist_filter' : 'local_composer_filter';
  const excludeSet = new Set<string>(excludeTrackIds);
  if (seedTrack?.id) {
    excludeSet.add(seedTrack.id);
  }

  let seedArtists: string[] = [];
  let seedArtistKeys = new Set<string>();
  let seedComposer: ComposerOrAlbumArtistFilter | null = null;
  let seedTargetKeys = new Set<string>();

  if (tab === 'artist') {
    const chosenArtist = selectedArtist?.trim();
    seedArtists = chosenArtist ? [chosenArtist] : extractSeedTrackArtists(seedTrack);
    if (seedArtists.length === 0) {
      return {
        library: '',
        as_of: '',
        results: [],
        ranking_source: rankingSource,
        suggestion: 'No track artist metadata is available for this song.',
      };
    }
    seedArtistKeys = new Set(seedArtists.map(normalizeNameKey));
  } else {
    seedComposer = extractSeedComposerOrAlbumArtist(seedTrack);
    if (!seedComposer) {
      return {
        library: '',
        as_of: '',
        results: [],
        ranking_source: rankingSource,
        suggestion: 'No composer or album artist metadata is available for this song.',
      };
    }
    seedTargetKeys = new Set(seedComposer.names.map(normalizeNameKey));
  }

  const recordingGroups = new Map<string, CoreCatalogTrack[]>();
  for (const track of catalogTracks) {
    if (!track.id || excludeSet.has(track.id)) continue;

    let matched = false;
    if (tab === 'artist') {
      matched = extractSeedTrackArtists(track).some((name) =>
        seedArtistKeys.has(normalizeNameKey(name))
      );
    } else if (seedComposer!.source === 'composer') {
      matched = splitArtistCredits(track.composerName).some((name) =>
        seedTargetKeys.has(normalizeNameKey(name))
      );
    } else {
      matched = splitArtistCredits(track.albumArtist).some((name) =>
        seedTargetKeys.has(normalizeNameKey(name))
      );
    }

    if (!matched) continue;

    const albumKey = normalizeAlbumKey(track.album);
    const recordingKey = `${albumKey}::${track.title.trim().toLowerCase()}`;
    const group = recordingGroups.get(recordingKey);
    if (group) {
      group.push(track);
    } else {
      recordingGroups.set(recordingKey, [track]);
    }
  }

  const seedAlbumKey = seedTrack ? normalizeAlbumKey(seedTrack.album) : '';
  const otherAlbumCandidates: Array<{ track: CoreCatalogTrack; albumKey: string }> = [];
  const sameAlbumCandidates: Array<{ track: CoreCatalogTrack; albumKey: string }> = [];

  for (const group of recordingGroups.values()) {
    group.sort(compareAudiophileEdition);
    const best = group[0];
    if (!best) continue;
    const albumKey = normalizeAlbumKey(best.album);
    const isSameAlbum =
      Boolean(seedTrack?.releaseId && best.releaseId === seedTrack.releaseId) ||
      Boolean(seedAlbumKey && albumKey === seedAlbumKey);

    if (isSameAlbum) {
      sameAlbumCandidates.push({ track: best, albumKey });
    } else {
      otherAlbumCandidates.push({ track: best, albumKey });
    }
  }

  const seedOrderKey =
    tab === 'artist' && selectedArtist?.trim()
      ? `${seedTrack?.id ?? ''}::${normalizeNameKey(selectedArtist)}`
      : (seedTrack?.id ?? '');
  otherAlbumCandidates.sort((a, b) => compareCandidateDisplayOrder(a.track, b.track, seedOrderKey));
  sameAlbumCandidates.sort((a, b) => compareCandidateDisplayOrder(a.track, b.track, seedOrderKey));

  const selected: CoreCatalogTrack[] = [];
  const deferredOther: CoreCatalogTrack[] = [];
  const seenAlbums = new Set<string>();

  for (const entry of otherAlbumCandidates) {
    if (selected.length >= limit) break;
    if (entry.albumKey && seenAlbums.has(entry.albumKey)) {
      deferredOther.push(entry.track);
      continue;
    }
    if (entry.albumKey) seenAlbums.add(entry.albumKey);
    selected.push(entry.track);
  }

  for (const track of deferredOther) {
    if (selected.length >= limit) break;
    selected.push(track);
  }

  for (const entry of sameAlbumCandidates) {
    if (selected.length >= limit) break;
    selected.push(entry.track);
  }

  const reason =
    tab === 'artist'
      ? 'Same artist'
      : seedComposer!.source === 'composer'
        ? 'Same composer'
        : 'Same album artist';

  const results = selected.map((track) =>
    toMobileSimilarTrackItem(track, reason, tab === 'artist' ? seedArtistKeys : undefined)
  );

  return {
    library: '',
    as_of: '',
    results,
    ranking_source: rankingSource,
    suggestion:
      results.length === 0
        ? tab === 'artist'
          ? `No other songs by ${seedArtists[0]} found in your library.`
          : `No other songs by ${seedComposer!.names[0]} found in your library.`
        : undefined,
  };
}

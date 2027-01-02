import type { Release, Track } from '../core/types'
import {
  canonicalizeComposer,
  isPlaceholderTag,
  matchesComposer,
  normalizeCanonicalAlbumTitle,
  splitAndCanonicalizePerformers,
} from '../core/taxonomyUtils'
import { postRecommendationService } from './recommendationSettings'

export type MoreLikeThisTab = 'sound' | 'artist' | 'composer'

export interface ComposerOrAlbumArtistFilter {
  names: string[]
  source: 'composer' | 'album_artist'
}

export interface BuildLocalMoreLikeThisParams {
  tab: 'artist' | 'composer'
  seedTrack: Track | undefined
  seedRelease?: Release
  catalogTracks: readonly Track[]
  catalogReleases: readonly Release[]
  excludeTrackIds: readonly string[]
  selectedArtist?: string
  limit?: number
}

export function orderArtistsForPicker(
  artists: readonly string[],
  composerFilter: ComposerOrAlbumArtistFilter | null,
): string[] {
  if (artists.length <= 1 || !composerFilter || composerFilter.source !== 'composer') {
    return [...artists]
  }
  const composerKeys = new Set(composerFilter.names.map(normalizeNameKey))
  const nonComposerArtists: string[] = []
  const composerArtists: string[] = []
  for (const artist of artists) {
    if (composerKeys.has(normalizeNameKey(artist))) {
      composerArtists.push(artist)
    } else {
      nonComposerArtists.push(artist)
    }
  }
  return [...nonComposerArtists, ...composerArtists]
}

const PERFORMER_CREDIT_ROLES = new Set([
  'primary_artist',
  'featured_artist',
  'soloist',
  'ensemble',
])

function normalizeNameKey(name: string): string {
  return name
    .toLowerCase()
    .replace(/[.\-_,\s]+/g, ' ')
    .trim()
}

function hashSeededTrack(seedKey: string, trackId: string): number {
  const input = `${seedKey}::${trackId}`
  let hash = 0x811c9dc5
  for (let i = 0; i < input.length; i += 1) {
    hash ^= input.charCodeAt(i)
    hash = Math.imul(hash, 0x01000193)
  }
  return hash >>> 0
}

function appendUniqueNames(target: string[], seenKeys: Set<string>, candidates: readonly string[]): void {
  for (const raw of candidates) {
    const trimmed = raw.trim()
    if (!trimmed || isPlaceholderTag(trimmed)) continue
    const key = normalizeNameKey(trimmed)
    if (seenKeys.has(key)) continue
    seenKeys.add(key)
    target.push(trimmed)
  }
}

export function extractSeedTrackArtists(track: Track | undefined): string[] {
  if (!track) return []
  const names: string[] = []
  const seenKeys = new Set<string>()

  if (Array.isArray(track.credits)) {
    for (const credit of track.credits) {
      if (!PERFORMER_CREDIT_ROLES.has(credit.role)) continue
      if (isPlaceholderTag(credit.personName)) continue
      appendUniqueNames(names, seenKeys, splitAndCanonicalizePerformers(credit.personName))
    }
  }

  if (track.artistCredit && !isPlaceholderTag(track.artistCredit)) {
    appendUniqueNames(names, seenKeys, splitAndCanonicalizePerformers(track.artistCredit))
  }

  return names
}

export function extractSeedComposerOrAlbumArtist(
  track: Track | undefined,
  release?: Release,
): ComposerOrAlbumArtistFilter | null {
  const composerNames: string[] = []
  const seenComposers = new Set<string>()

  const composerCandidates: Array<string | undefined> = [track?.composerName]
  if (track && Array.isArray(track.credits)) {
    for (const credit of track.credits) {
      if (credit.role === 'composer') {
        composerCandidates.push(credit.personName)
      }
    }
  }
  composerCandidates.push(release?.composerName)

  for (const raw of composerCandidates) {
    if (!raw || isPlaceholderTag(raw)) continue
    const { canonicalName, key } = canonicalizeComposer(raw)
    if (key === 'unknown' || isPlaceholderTag(canonicalName)) continue
    appendUniqueNames(composerNames, seenComposers, [canonicalName])
  }

  if (composerNames.length > 0) {
    return { names: composerNames, source: 'composer' }
  }

  const albumArtistNames: string[] = []
  const seenAlbumArtists = new Set<string>()
  if (track?.albumArtist) {
    appendUniqueNames(albumArtistNames, seenAlbumArtists, splitAndCanonicalizePerformers(track.albumArtist))
  }
  if (release?.artistCredit) {
    appendUniqueNames(albumArtistNames, seenAlbumArtists, splitAndCanonicalizePerformers(release.artistCredit))
  }

  if (albumArtistNames.length > 0) {
    return { names: albumArtistNames, source: 'album_artist' }
  }

  return null
}

function isTrackDsdFormat(track: Track): boolean {
  if (track.format === 'DSD') return true
  const formatUpper = (track.format || '').toUpperCase()
  return formatUpper.includes('DSD') || formatUpper === 'DSF' || formatUpper === 'DFF'
}

function compareAudiophileEdition(a: Track, b: Track): number {
  const dsdA = isTrackDsdFormat(a) ? 1 : 0
  const dsdB = isTrackDsdFormat(b) ? 1 : 0
  if (dsdA !== dsdB) return dsdB - dsdA

  const srDiff = (b.sampleRate ?? 0) - (a.sampleRate ?? 0)
  if (srDiff !== 0) return srDiff

  const bdDiff = (b.bitDepth ?? 0) - (a.bitDepth ?? 0)
  if (bdDiff !== 0) return bdDiff

  return a.id.localeCompare(b.id)
}

function compareCandidateDisplayOrder(a: Track, b: Track, seedKey: string): number {
  const dsdA = isTrackDsdFormat(a) ? 1 : 0
  const dsdB = isTrackDsdFormat(b) ? 1 : 0
  if (dsdA !== dsdB) return dsdB - dsdA

  const srDiff = (b.sampleRate ?? 0) - (a.sampleRate ?? 0)
  if (srDiff !== 0) return srDiff

  const bdDiff = (b.bitDepth ?? 0) - (a.bitDepth ?? 0)
  if (bdDiff !== 0) return bdDiff

  const hashDiff = hashSeededTrack(seedKey, a.id) - hashSeededTrack(seedKey, b.id)
  if (hashDiff !== 0) return hashDiff
  return a.id.localeCompare(b.id)
}

function getNormalizedAlbumKey(track: Track, release?: Release): string {
  const rawTitle = release?.title || track.canonicalAlbumTitle || ''
  return normalizeCanonicalAlbumTitle(rawTitle).toLowerCase()
}

function toLocalSimilarTrackItem(
  track: Track,
  release: Release | undefined,
  reason: string,
  matchedArtistKeys?: ReadonlySet<string>,
): SimilarTrackItem {
  const extractedSingers = extractSeedTrackArtists(track)
  const singers =
    matchedArtistKeys && matchedArtistKeys.size > 0
      ? [
          ...extractedSingers.filter((name) => matchedArtistKeys.has(normalizeNameKey(name))),
          ...extractedSingers.filter((name) => !matchedArtistKeys.has(normalizeNameKey(name))),
        ]
      : extractedSingers
  return {
    id: track.id,
    title: track.title,
    album: release?.title || track.canonicalAlbumTitle || null,
    composer: track.composerName || release?.composerName || track.albumArtist || null,
    singers,
    release_id: track.releaseId || null,
    format: track.format || null,
    seconds: track.durationSeconds ?? track.duration ?? null,
    is_dsd: isTrackDsdFormat(track),
    reasons: [reason],
  }
}

export function buildLocalMoreLikeThisMatches({
  tab,
  seedTrack,
  seedRelease,
  catalogTracks,
  catalogReleases,
  excludeTrackIds,
  selectedArtist,
  limit = 5,
}: BuildLocalMoreLikeThisParams): SimilarPreviewResponse {
  const rankingSource = tab === 'artist' ? 'local_artist_filter' : 'local_composer_filter'
  const releaseById = new Map<string, Release>()
  for (const release of catalogReleases) {
    releaseById.set(release.id, release)
  }

  const excludeSet = new Set<string>(excludeTrackIds)
  if (seedTrack?.id) {
    excludeSet.add(seedTrack.id)
  }

  let seedArtists: string[] = []
  let seedArtistKeys = new Set<string>()
  let seedComposer: ComposerOrAlbumArtistFilter | null = null
  let seedAlbumArtistKeys = new Set<string>()

  if (tab === 'artist') {
    const chosenArtist = selectedArtist?.trim()
    if (chosenArtist) {
      seedArtists = [chosenArtist]
    } else {
      seedArtists = extractSeedTrackArtists(seedTrack)
    }
    if (seedArtists.length === 0) {
      return {
        library: '',
        as_of: '',
        results: [],
        ranking_source: rankingSource,
        suggestion: 'No track artist metadata is available for this song.',
      }
    }
    seedArtistKeys = new Set(seedArtists.map(normalizeNameKey))
  } else {
    seedComposer = extractSeedComposerOrAlbumArtist(seedTrack, seedRelease)
    if (!seedComposer) {
      return {
        library: '',
        as_of: '',
        results: [],
        ranking_source: rankingSource,
        suggestion: 'No composer or album artist metadata is available for this song.',
      }
    }
    if (seedComposer.source === 'album_artist') {
      seedAlbumArtistKeys = new Set(seedComposer.names.map(normalizeNameKey))
    }
  }

  const recordingGroups = new Map<string, Track[]>()
  for (const track of catalogTracks) {
    if (track.isOnline === false) continue
    if (!track.id || excludeSet.has(track.id)) continue

    let matched = false
    if (tab === 'artist') {
      const candidateArtists = extractSeedTrackArtists(track)
      matched = candidateArtists.some((name) => seedArtistKeys.has(normalizeNameKey(name)))
    } else if (seedComposer!.source === 'composer') {
      matched = seedComposer!.names.some((name) => matchesComposer(track, name))
    } else {
      const candidateRelease = track.releaseId ? releaseById.get(track.releaseId) : undefined
      const candidateAlbumArtists = [
        ...splitAndCanonicalizePerformers(track.albumArtist || ''),
        ...splitAndCanonicalizePerformers(candidateRelease?.artistCredit || ''),
      ]
      matched = candidateAlbumArtists.some((name) => seedAlbumArtistKeys.has(normalizeNameKey(name)))
    }

    if (!matched) continue

    const release = track.releaseId ? releaseById.get(track.releaseId) : undefined
    const albumKey = getNormalizedAlbumKey(track, release)
    const recordingKey = `${albumKey}::${track.title.trim().toLowerCase()}`
    const group = recordingGroups.get(recordingKey)
    if (group) {
      group.push(track)
    } else {
      recordingGroups.set(recordingKey, [track])
    }
  }

  const resolvedSeedRelease = seedRelease ?? (seedTrack?.releaseId ? releaseById.get(seedTrack.releaseId) : undefined)
  const seedAlbumKey = seedTrack ? getNormalizedAlbumKey(seedTrack, resolvedSeedRelease) : ''

  const otherAlbumCandidates: Array<{ track: Track; release?: Release; albumKey: string }> = []
  const sameAlbumCandidates: Array<{ track: Track; release?: Release; albumKey: string }> = []

  for (const group of recordingGroups.values()) {
    group.sort(compareAudiophileEdition)
    const best = group[0]
    if (!best) continue
    const release = best.releaseId ? releaseById.get(best.releaseId) : undefined
    const albumKey = getNormalizedAlbumKey(best, release)
    const isSameAlbum =
      Boolean(seedTrack?.releaseId && best.releaseId === seedTrack.releaseId) ||
      Boolean(seedAlbumKey && albumKey === seedAlbumKey)

    if (isSameAlbum) {
      sameAlbumCandidates.push({ track: best, release, albumKey })
    } else {
      otherAlbumCandidates.push({ track: best, release, albumKey })
    }
  }

  const seedOrderKey =
    tab === 'artist' && selectedArtist?.trim()
      ? `${seedTrack?.id ?? ''}::${normalizeNameKey(selectedArtist)}`
      : (seedTrack?.id ?? '')
  otherAlbumCandidates.sort((a, b) => compareCandidateDisplayOrder(a.track, b.track, seedOrderKey))
  sameAlbumCandidates.sort((a, b) => compareCandidateDisplayOrder(a.track, b.track, seedOrderKey))

  const selected: Array<{ track: Track; release?: Release }> = []
  const deferredOther: Array<{ track: Track; release?: Release }> = []
  const seenAlbums = new Set<string>()

  for (const entry of otherAlbumCandidates) {
    if (selected.length >= limit) break
    if (entry.albumKey && seenAlbums.has(entry.albumKey)) {
      deferredOther.push(entry)
      continue
    }
    if (entry.albumKey) seenAlbums.add(entry.albumKey)
    selected.push(entry)
  }

  for (const entry of deferredOther) {
    if (selected.length >= limit) break
    selected.push(entry)
  }

  for (const entry of sameAlbumCandidates) {
    if (selected.length >= limit) break
    selected.push(entry)
  }

  const reason =
    tab === 'artist'
      ? 'Same artist'
      : seedComposer!.source === 'composer'
        ? 'Same composer'
        : 'Same album artist'

  const results = selected.map(({ track, release }) =>
    toLocalSimilarTrackItem(
      track,
      release,
      reason,
      tab === 'artist' ? seedArtistKeys : undefined,
    ),
  )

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
  }
}

export interface SimilarTrackItem {
  id: string
  title: string
  album?: string | null
  composer?: string | null
  singers?: string[]
  release_id?: string | null
  format?: string | null
  edition?: string | null
  seconds?: number | null
  score?: number
  reasons?: string[]
  is_dsd?: boolean
  is_pggb?: boolean
  preferred_dsd_used?: boolean
}

export interface SimilarPreviewResponse {
  library: string
  as_of: string
  results: SimilarTrackItem[]
  ranking_source?: string
  notice?: string
  suggestion?: string
}

export interface FetchMoreLikeThisParams {
  host: string
  seedTrackId: string
  libraryId: string
  excludeTrackIds: string[]
  limit?: number
  signal?: AbortSignal
}

export async function fetchMoreLikeThis({
  host,
  seedTrackId,
  libraryId,
  excludeTrackIds,
  limit = 5,
  signal,
}: FetchMoreLikeThisParams): Promise<SimilarPreviewResponse> {
  const data = await postRecommendationService<SimilarPreviewResponse>(host, 'query', {
    signal,
    body: JSON.stringify({
      version: 1,
      mode: 'similar',
      seed: seedTrackId,
      library: libraryId,
      exclude: excludeTrackIds,
      limit,
      prefer_dsd: true,
    }),
  })
  if (data.library && data.library !== libraryId) {
    throw new Error('Library mismatch. Check your Recommendation Engine connection.')
  }
  return data
}

export function resolveAppendableSimilarTracks(
  items: readonly SimilarTrackItem[],
  catalogById: ReadonlyMap<string, Track>,
  queuedTrackIds: ReadonlySet<string>,
): Track[] {
  const seen = new Set<string>()
  const resolved: Track[] = []
  for (const item of items) {
    if (!item.id || seen.has(item.id) || queuedTrackIds.has(item.id)) continue
    const track = catalogById.get(item.id)
    if (!track) continue
    seen.add(item.id)
    resolved.push(track)
  }
  return resolved
}

export function isSimilarTrackDsd(item: SimilarTrackItem, liveTrack?: Track): boolean {
  if (item.is_dsd) return true
  const formatUpper = (item.format || liveTrack?.format || '').toUpperCase()
  return formatUpper.includes('DSD') || formatUpper === 'DSF' || formatUpper === 'DFF'
}

export function buildSimilarExcludeIds(
  queuedTrackIds: readonly string[],
  seenTrackIds: ReadonlySet<string>,
): string[] {
  const combined = new Set<string>(queuedTrackIds)
  for (const id of seenTrackIds) {
    if (id) combined.add(id)
  }
  return Array.from(combined)
}

import type {
  ArtistCreditItem,
  ArtistDetail,
  ArtistSummary,
  Release,
  Track,
} from './types'
import { groupAlbumReleases } from '../services/albumGroupingService'
import { isMissingTrackArtist, splitMultiArtistCredits } from './taxonomyUtils'

const ARTIST_PREFS_STORAGE_KEY = 'cadence:artist_editorial_prefs:v1'

export interface ResolvedArtistCredit {
  artistId?: string
  name: string
  role: string
}

export function normalizeArtistAlias(name: string): string {
  return name.replace(/[^\p{L}\p{N}]/gu, '').toLowerCase()
}

function normalizeProjectedCreditRole(role?: string): string {
  const trimmed = (role || '').trim()
  const lower = trimmed.toLowerCase()
  if (lower === 'primary' || lower === 'primary_artist' || lower === 'performer') return 'Performer'
  if (lower === 'featured' || lower === 'featured_artist' || lower === 'featured performer') return 'Featured'
  if (lower === 'composer') return 'Composer'
  if (lower === 'albumartist' || lower === 'album_artist' || lower === 'album artist') return 'AlbumArtist'
  return trimmed || 'Performer'
}

export function resolveArtistCredits(track: Track): ResolvedArtistCredit[] {
  if (Array.isArray(track.credits) && track.credits.length > 0) {
    const valid = track.credits
      .filter((c) => Boolean(c.personName?.trim()) && !isMissingTrackArtist(c.personName))
      .map((c) => ({
        artistId: c.personId?.trim() || undefined,
        name: c.personName.trim(),
        role: normalizeProjectedCreditRole(c.role),
      }))
    if (valid.length > 0) {
      const nonAlbumCredits = valid.filter((c) => c.role !== 'AlbumArtist')
      return nonAlbumCredits.length > 0 ? nonAlbumCredits : valid
    }
  }

  const fallback: ResolvedArtistCredit[] = []
  if (track.composerName?.trim()) {
    for (const s of splitMultiArtistCredits(track.composerName, 'Composer')) {
      if (!s.name.trim() || isMissingTrackArtist(s.name)) continue
      fallback.push({ name: s.name.trim(), role: s.role })
    }
  }
  if (track.artistCredit?.trim()) {
    for (const s of splitMultiArtistCredits(track.artistCredit, 'Performer')) {
      if (!s.name.trim() || isMissingTrackArtist(s.name)) continue
      fallback.push({ name: s.name.trim(), role: s.role })
    }
  }
  return fallback
}

export interface ClientArtistPreference {
  portraitUrl?: string
  portraitStatus?: 'pending' | 'enriched' | 'not_found' | 'manual_override'
  bioSummary?: string
  eraActive?: string
  primaryRole?: string
  mbid?: string
  appleArtistId?: string
}

function readArtistPreferences(): Record<string, ClientArtistPreference> {
  try {
    if (typeof window === 'undefined' || !window.localStorage) return {}
    const raw = window.localStorage.getItem(ARTIST_PREFS_STORAGE_KEY)
    if (!raw) return {}
    const parsed = JSON.parse(raw)
    return parsed && typeof parsed === 'object' && !Array.isArray(parsed) ? parsed : {}
  } catch {
    return {}
  }
}

export function saveClientArtistPreference(
  artistKeyOrId: string,
  artistName: string | undefined,
  patch: Partial<ClientArtistPreference>,
): void {
  try {
    if (typeof window === 'undefined' || !window.localStorage) return
    const current = readArtistPreferences()
    const keys = [artistKeyOrId.toLowerCase().trim()]
    if (artistName?.trim()) keys.push(artistName.trim().toLowerCase())
    for (const key of keys) {
      if (!key) continue
      current[key] = { ...(current[key] ?? {}), ...patch }
    }
    window.localStorage.setItem(ARTIST_PREFS_STORAGE_KEY, JSON.stringify(current))
  } catch {
    // ignore storage quota errors
  }
}

export function deriveCanonicalArtistsFromCatalog(
  releases: readonly Release[],
  tracks: readonly Track[],
  splitReleaseIds?: ReadonlySet<string>,
): ArtistSummary[] {
  const prefs = readArtistPreferences()
  const grouped = groupAlbumReleases([...releases], new Set(splitReleaseIds ?? []))
  const releaseToMasterId = new Map<string, string>()
  for (const grc of grouped) {
    const masterId = grc.masterRelease.id
    for (const cr of grc.constituentReleases) {
      releaseToMasterId.set(cr.id, masterId)
    }
  }

  const artistMap = new Map<
    string,
    {
      id: string
      name: string
      albums: Set<string>
      tracks: Set<string>
      roles: Set<string>
    }
  >()

  const ensureEntry = (rawName: string, explicitArtistId?: string) => {
    const trimmed = rawName.trim()
    const aliasKey = normalizeArtistAlias(trimmed) || trimmed.toLowerCase()
    let entry = artistMap.get(aliasKey)
    const cleanExplicitId = explicitArtistId?.trim()
    if (!entry) {
      entry = {
        id: cleanExplicitId || `art-${trimmed.toLowerCase().replace(/[^a-z0-9]/g, '_')}`,
        name: trimmed,
        albums: new Set(),
        tracks: new Set(),
        roles: new Set(),
      }
      artistMap.set(aliasKey, entry)
    } else if (cleanExplicitId && entry.id.startsWith('art-')) {
      entry.id = cleanExplicitId
    }
    return entry
  }

  for (const r of releases) {
    const masterReleaseId = releaseToMasterId.get(r.id) || r.id
    if (r.composerName?.trim()) {
      for (const s of splitMultiArtistCredits(r.composerName, 'Composer')) {
        if (!s.name.trim() || isMissingTrackArtist(s.name)) continue
        const entry = ensureEntry(s.name)
        entry.albums.add(masterReleaseId)
        entry.roles.add(s.role)
      }
    }
    if (r.artistCredit?.trim() && !isMissingTrackArtist(r.artistCredit)) {
      for (const s of splitMultiArtistCredits(r.artistCredit, 'AlbumArtist')) {
        if (!s.name.trim() || isMissingTrackArtist(s.name)) continue
        const entry = ensureEntry(s.name)
        entry.albums.add(masterReleaseId)
        entry.roles.add('AlbumArtist')
      }
    }
  }

  for (const t of tracks) {
    const masterReleaseId = (t.releaseId && releaseToMasterId.get(t.releaseId)) || t.releaseId
    for (const credit of resolveArtistCredits(t)) {
      if (!credit.name.trim() || isMissingTrackArtist(credit.name)) continue
      const entry = ensureEntry(credit.name, credit.artistId)
      if (masterReleaseId) entry.albums.add(masterReleaseId)
      entry.tracks.add(t.id)
      entry.roles.add(credit.role)
    }
  }

  const summaries: ArtistSummary[] = []
  for (const [key, item] of artistMap.entries()) {
    if (isMissingTrackArtist(item.name)) continue
    if (item.tracks.size === 0 && item.albums.size === 0) continue
    const rolesArr = Array.from(item.roles)
    const primaryRole = rolesArr.includes('Composer')
      ? 'Composer'
      : rolesArr.some((r) => r === 'Performer' || r === 'Featured' || r === 'Featured Performer')
        ? 'Performer'
        : rolesArr[0] || 'Performer'
    const cached = prefs[item.id.toLowerCase()] ?? prefs[item.name.toLowerCase()] ?? prefs[key]
    summaries.push({
      id: item.id,
      name: item.name,
      albumsCount: item.albums.size,
      tracksCount: item.tracks.size,
      roles: rolesArr,
      primaryRole: cached?.primaryRole || primaryRole,
      portraitUrl: cached?.portraitUrl,
      portraitStatus: cached?.portraitStatus ?? 'pending',
      eraActive: cached?.eraActive,
    })
  }
  return summaries
}

export function deriveCanonicalArtistDetailFromCatalog(
  artistId: string,
  releases: readonly Release[],
  tracks: readonly Track[],
  splitReleaseIds?: ReadonlySet<string>,
): ArtistDetail | null {
  if (releases.length === 0 && tracks.length === 0) return null
  const summaries = deriveCanonicalArtistsFromCatalog(releases, tracks, splitReleaseIds)
  const requestedAlias = normalizeArtistAlias(artistId)
  const summary = summaries.find(
    (s) =>
      s.id === artistId ||
      s.name.toLowerCase() === artistId.toLowerCase() ||
      (requestedAlias.length > 0 && normalizeArtistAlias(s.name) === requestedAlias),
  )
  if (!summary || isMissingTrackArtist(summary.name)) return null

  const normName = summary.name.toLowerCase()
  const targetAlias = normalizeArtistAlias(summary.name)
  const prefs = readArtistPreferences()
  const cached = prefs[summary.id.toLowerCase()] ?? prefs[normName] ?? prefs[targetAlias]
  const releaseById = new Map(releases.map((r) => [r.id, r]))

  const matchesSummaryCredit = (credit: { artistId?: string; name: string }): boolean => {
    if (!credit.name.trim() || isMissingTrackArtist(credit.name)) return false
    if (credit.artistId && summary.id && !summary.id.startsWith('art-') && credit.artistId === summary.id) {
      return true
    }
    return targetAlias.length > 0 && normalizeArtistAlias(credit.name) === targetAlias
  }

  const appearingTracks: ArtistCreditItem[] = []
  const appearingReleaseIds = new Set<string>()
  for (const t of tracks) {
    const resolved = resolveArtistCredits(t)
    const matched = resolved.filter(matchesSummaryCredit)
    if (matched.length === 0) continue

    const role = matched.some((c) => c.role === 'Composer')
      ? 'Composer'
      : matched.some((c) => c.role === 'Performer')
        ? 'Performer'
        : matched[0].role

    const coArtists: string[] = []
    const coSeen = new Set<string>()
    for (const c of resolved) {
      if (c.role === 'Composer' || c.role === 'AlbumArtist') continue
      if (matchesSummaryCredit(c)) continue
      const coAlias = normalizeArtistAlias(c.name)
      if (coAlias && !coSeen.has(coAlias)) {
        coSeen.add(coAlias)
        coArtists.push(c.name)
      }
    }

    if (t.releaseId) appearingReleaseIds.add(t.releaseId)
    const rel = releaseById.get(t.releaseId)
    appearingTracks.push({
      trackId: t.id,
      trackTitle: t.title,
      trackNumber: t.trackNumber,
      releaseId: t.releaseId,
      releaseTitle: rel?.title || t.albumTitle || 'Unknown Release',
      releaseYear: rel?.releaseYear ?? t.canonicalReleaseYear,
      role,
      format: t.format,
      sampleRate: t.sampleRate,
      bitDepth: t.bitDepth,
      drScore: t.drScore,
      durationSecs: t.durationSeconds || 0,
      fullArtistCredit: t.artistCredit || summary.name,
      coArtists,
    })
  }

  const matchingReleases = releases.filter((r) => {
    if (appearingReleaseIds.has(r.id)) return true
    if (
      r.composerName?.trim() &&
      splitMultiArtistCredits(r.composerName, 'Composer').some((c) => matchesSummaryCredit(c))
    ) {
      return true
    }
    if (
      r.artistCredit?.trim() &&
      !isMissingTrackArtist(r.artistCredit) &&
      splitMultiArtistCredits(r.artistCredit, 'AlbumArtist').some((c) => matchesSummaryCredit(c))
    ) {
      return true
    }
    return false
  })

  const groupedMatching = groupAlbumReleases(matchingReleases, new Set(splitReleaseIds ?? []))
  return {
    artist: {
      id: summary.id,
      name: summary.name,
      portraitUrl: cached?.portraitUrl || summary.portraitUrl,
      portraitStatus: cached?.portraitStatus || summary.portraitStatus,
      primaryRole: cached?.primaryRole || summary.primaryRole,
      eraActive: cached?.eraActive || summary.eraActive,
      bioSummary: cached?.bioSummary,
      mbid: cached?.mbid,
      appleArtistId: cached?.appleArtistId,
      createdAt: new Date().toISOString(),
    },
    albumsCount: groupedMatching.length,
    tracksCount: appearingTracks.length,
    roles: summary.roles,
    discography: matchingReleases,
    appearingTracks,
  }
}

export function computePlaylistFormatBreakdown(tracks: readonly Track[]): string {
  if (!tracks || tracks.length === 0) return '0 tracks • Empty'

  let dsdCount = 0
  let flacCount = 0
  let wavCount = 0
  let maxDsdRate = ''

  for (const t of tracks) {
    const fmt = (t.format || '').toUpperCase()
    if (fmt.includes('DSD') || fmt.includes('DSF') || fmt.includes('DFF')) {
      dsdCount++
      if (t.sampleRateStr?.includes('DSD256')) maxDsdRate = 'DSD256'
      else if (!maxDsdRate && t.sampleRateStr?.includes('DSD128')) maxDsdRate = 'DSD128'
      else if (!maxDsdRate && t.sampleRateStr?.includes('DSD64')) maxDsdRate = 'DSD64'
    } else if (fmt.includes('FLAC') || fmt.includes('ALAC')) {
      flacCount++
    } else if (fmt.includes('WAV')) {
      wavCount++
    }
  }

  if (dsdCount > 0 && flacCount > 0) {
    return `${tracks.length} tracks • DSD/FLAC hybrid`
  }
  if (dsdCount > 0) {
    return `${tracks.length} tracks • Pure ${maxDsdRate || 'DSD'}`
  }
  if (flacCount > 0) {
    const hasHiRes = tracks.some((t) => t.isHighRes)
    return `${tracks.length} tracks • ${hasHiRes ? 'Hi-Res FLAC' : 'Lossless FLAC'}`
  }
  if (wavCount > 0) {
    return `${tracks.length} tracks • Pure WAV`
  }
  return `${tracks.length} tracks • Mixed audio`
}

export function generatePlaylist4GridArtwork(
  tracks: readonly Track[],
  allReleases?: readonly Release[],
): string[] {
  if (!tracks || tracks.length === 0) return []
  const uniqueArts: string[] = []
  const relMap = new Map<string, string>()
  if (allReleases) {
    for (const r of allReleases) {
      const art = r.coverArtUrl || r.artwork?.frontCoverUrl
      if (art) relMap.set(r.id, art)
    }
  }

  for (const t of tracks) {
    const art = relMap.get(t.releaseId)
    if (art && !uniqueArts.includes(art)) {
      uniqueArts.push(art)
      if (uniqueArts.length === 4) break
    }
  }

  return uniqueArts
}

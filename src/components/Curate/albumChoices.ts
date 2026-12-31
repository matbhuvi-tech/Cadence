import { applyCurateTrackSelection } from '../../core/curateDraft'
import type { AlbumWorkItem } from './UnifiedCurateCockpit'
import type { CachedEnrichmentProposal } from './AutoEnrichmentPanel'
import type { EngineEnrichmentAlbumDetail } from '../../core/coreProtocol'

export const fields = {
  albumTitle: 'Album title',
  albumArtist: 'Album artist',
  composer: 'Composer',
  year: 'Year',
  genre: 'Genre',
  coverArt: 'Cover art',
}
export const sources = {
  filename: 'Use filenames as track titles',
  apple: 'Apple Music',
  musicbrainz: 'MusicBrainz',
  ai: 'AI',
  wikimedia: 'Wikimedia',
  local: 'Original',
}
export type Provider = keyof typeof sources
export type Choice = {
  key: keyof typeof fields | 'title' | 'artists'
  trackId?: string
  label: string
  original: string
  value: string
  options: Partial<Record<Provider, string>>
  explicit: boolean
  manual?: boolean
  citation?: string
  heldProvider?: Provider
}
type Archive = {
  albumId: string
  rejectionReason?: string
  artworkUrl?: string
  title?: string
  artist?: string
  composer?: string
  year?: number
  genre?: string
  trackRows: Map<string, { title?: string; artist?: string; conflicted?: boolean }>
}
function clean(value: unknown) {
  const text = String(value ?? '').trim()
  return /^(unknown( artist| album)?|n\/a|undefined|null|0)$/i.test(text) ? '' : text
}
export function albumChoices(
  album: AlbumWorkItem,
  cached?: CachedEnrichmentProposal | null,
  archive?: Archive | null,
  detail?: EngineEnrichmentAlbumDetail | null,
  paired = false,
) {
  const saved = archive?.albumId === album.id && !archive.rejectionReason ? archive : null
  const choices: Choice[] = []
  const currentDetail =
    detail?.releaseId.replace(/^core_rel_/, '') === album.id.replace(/^core_rel_/, '') ? detail : null
  // Use the same effective baseline as buildSparseDecisionChanges, keeping file values separately.
  const releaseValues = new Map<string, string>()
  const trackValues = new Map<string, string>()
  for (const ov of currentDetail?.overlays ?? []) {
    if (ov.entityType === 'release') releaseValues.set(ov.fieldName, String(ov.valueText ?? '').trim())
    if (ov.entityType === 'track')
      trackValues.set(ov.entityId + '/' + ov.fieldName, String(ov.valueText ?? '').trim())
  }
  const names = {
    albumTitle: 'album',
    albumArtist: 'album_artist',
    composer: 'composer',
    genre: 'genre',
    year: 'year',
    coverArt: 'cover_art',
  }

  for (const key of Object.keys(fields) as (keyof typeof fields)[]) {
    const f = album[key]
    const candidate = key === 'coverArt' ? cached?.coverArtUrl : cached?.[key]
    const previous =
      key === 'coverArt'
        ? saved?.artworkUrl
        : key === 'albumTitle'
          ? saved?.title
          : key === 'albumArtist'
            ? saved?.artist
            : saved?.[key]
    choices.push({
      key,
      label: fields[key],
      original: releaseValues.get(names[key]) ?? String(f.local ?? ''),
      value: String(f.selected ?? ''),
      explicit: !!f.userOverridden,
      manual: Boolean(f.userOverridden && f.source === 'manual_override'),
      options: {
        local: String(f.local ?? ''),
        apple: clean(f.apple) || clean(cached?.provider === 'apple' ? candidate : previous) || clean(previous),
        musicbrainz: clean(f.musicbrainz) || clean(cached?.provider === 'musicbrainz' ? candidate : null),
        ai: clean(f.ai),
      },
    })
  }
  const credits = new Map(
    paired && currentDetail
      ? currentDetail.tracks.map((t) => [
          t.trackId,
          t.wikimediaCredit?.trackId === t.trackId ? t.wikimediaCredit : undefined,
        ])
      : [],
  )
  for (const t of album.tracks) {
    const id = t.trackId,
      prior = saved?.trackRows.get(id),
      hit = cached?.tracksById.get(id)
    const wiki = credits.get(id)
    const inferred = (hit?.provenance ?? hit?.creditProvenance)?.toLowerCase() === 'release_inferred'
    for (const key of ['title', 'artists'] as const) {
      const title = key === 'title',
        original = title ? t.localTitle : t.localArtists
      const proposal = title
        ? (hit?.proposedTitle ?? hit?.title)
        : inferred
          ? undefined
          : (hit?.proposedArtist ?? hit?.artist)
      const conflict = (provider: string) =>
        t.providerDecisions?.some((d) => d.mapping?.provider === provider && d.mapping.status === 'conflicted')
      const explicit =
        !!(t.userOverridden && !t.selectedOverrides?.length) ||
        !!t.selectedOverrides?.includes(title ? 'matchedTitle' : 'matchedArtists')
      choices.push({
        key,
        trackId: id,
        label: title ? 'Track title' : 'Track artist',
        original: trackValues.get(id + '/' + (title ? 'track_title' : 'track_artist')) ?? original,
        value: (title ? t.matchedTitle : t.matchedArtists) ?? original,
        explicit,
        manual: Boolean(explicit && (t.selectionSources?.[key] ? t.selectionSources[key] === 'manual' : t.source === 'manual_override')),
        citation: title ? undefined : wiki?.sourceUrl,
        options: {
          filename: title ? (t.fileName || (t.filePath !== t.trackId ? t.filePath : '') || '').split(/[\\/]/).pop()?.replace(/\.[^.]+$/, '').trim() : undefined,
          local: original,
          apple: conflict('apple')
            ? ''
            : clean(title ? t.appleTitle : t.appleArtists) ||
              clean(cached?.provider === 'apple' ? proposal : null) ||
              clean(prior?.conflicted ? null : title ? prior?.title : prior?.artist),
          musicbrainz: conflict('musicbrainz')
            ? ''
            : clean(title ? t.mbTitle : t.mbArtists) ||
              clean(cached?.provider === 'musicbrainz' ? proposal : null),
          ai: clean(title ? t.aiTitle : t.aiArtists),
          wikimedia: title ? '' : clean(wiki?.artist),
        },
      })
    }
  }
  // Never offer the parent recording as a replacement for multiple movements.
  for (const provider of ['apple', 'musicbrainz', 'ai'] as const) {
    const groups = new Map<string, Choice[]>()
    for (const row of choices) {
      const name = row.options[provider]?.trim().toLowerCase().replace(/\s+/g, ' ')
      if (row.key !== 'title' || !name) continue
      const group = groups.get(name) ?? []
      group.push(row)
      groups.set(name, group)
    }
    const held = new Set<string>()
    for (const track of album.tracks) {
      if (track.durationDeltaSec != null && Math.abs(track.durationDeltaSec) > 15 &&
          track.providerDecisions?.some(d => d.mapping?.provider === provider)) held.add(track.trackId)
    }
    for (const group of groups.values()) {
      if (new Set(group.map(r => r.original.trim().toLowerCase())).size < 2) continue
      for (const row of group) if (row.trackId) held.add(row.trackId)
    }
    for (const row of choices) {
      if (row.trackId && held.has(row.trackId)) {
        delete row.options[provider]
        row.heldProvider = provider
      }
    }
  }
  return choices
}

export function adopt(album: AlbumWorkItem, rows: Choice[], provider: Provider | 'cadence' | 'manual', manual?: string) {
  const next = { ...album }
  const source =
    provider === 'filename' || provider === 'local' || provider === 'cadence'
      ? 'local_fallback'
      : provider === 'manual'
        ? 'manual_override'
        : provider === 'ai'
          ? 'ai_synthesized'
          : 'single_provider_match'
  const edits = new Map<string, { title?: string; artists?: string }>()
  for (const row of rows) {
    const v =
      provider === 'cadence'
        ? row.original
        : provider === 'manual'
          ? manual?.trim()
          : row.options[provider]
    if (provider !== 'cadence' && !v) continue
    if (provider === 'cadence' && rows.length > 1 && row.manual) continue
    const isBulkProvider =
      provider !== 'cadence' && provider !== 'local' && provider !== 'manual' && rows.length > 1
    if (provider === 'filename' && (row.manual || row.key !== 'title' || v === row.value)) continue
    if (isBulkProvider && provider !== 'filename' && (row.manual || (v === row.value && v === row.original))) continue
    const key = row.key
    if (key === 'title' || key === 'artists') {
      if (row.trackId) edits.set(row.trackId, { ...edits.get(row.trackId), [key]: v ?? '' })
    } else {
      if (provider !== 'cadence' && key === 'year' && !/^[1-9]\d{3}$/.test(v ?? '')) continue
      const isRevertToOriginal =
        provider === 'cadence' || (provider !== 'manual' && v === row.original)
      Object.assign(next, {
        [key]: {
          ...album[key],
          selected:
            key === 'year'
              ? /^[1-9]\d{3}$/.test(v ?? '')
                ? Number(v)
                : undefined
              : (v ?? ''),
          selectionSource: provider === 'cadence' ? undefined : provider,
          userOverridden: !isRevertToOriginal,
          requiresHumanReview: false,
          source,
        },
      })
    }
  }
  if (edits.size)
    next.tracks = album.tracks.map((t) => {
      const edit = edits.get(t.trackId)
      if (!edit) return t
      const selected = applyCurateTrackSelection(t, { ...edit, source })
      const selectionSources = { ...t.selectionSources }
      for (const key of ['title', 'artists'] as const) {
        if (edit[key] !== undefined) selectionSources[key] = provider === 'cadence' ? undefined : provider
      }
      return { ...selected, selectionSources }
    })
  return next
}

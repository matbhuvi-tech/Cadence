import type {
  EngineEnrichmentAlbumDetail,
  EnrichmentDecisionChange,
  EnrichmentRejectedField,
} from './coreProtocol'
import type { CurateDraftTrack } from './curateDraft'
import type { MetadataFieldState } from './types'

export interface SparseDecisionAlbumInput {
  id: string
  decisionRevision?: string
  sourceSignature?: string
  lastDecisionId?: string | null
  rejectedFields?: EnrichmentRejectedField[]
  albumTitle: MetadataFieldState<string>
  albumArtist: MetadataFieldState<string>
  composer: MetadataFieldState<string>
  year: MetadataFieldState<number | undefined>
  genre: MetadataFieldState<string>
  tracks: CurateDraftTrack[]
}

function normString(value: unknown): string {
  if (value === undefined || value === null) return ''
  return String(value).trim()
}

/**
 * Builds a strictly sparse patch of explicit user decisions.
 * Omitted fields are never sent so the engine preserves unrelated raw values,
 * automatic overlays, origins, and locks.
 */
export function buildSparseDecisionChanges(
  album: SparseDecisionAlbumInput,
  baselineOverlays?: EngineEnrichmentAlbumDetail['overlays'],
): EnrichmentDecisionChange[] {
  const changes: EnrichmentDecisionChange[] = []
  const baselineRelease = new Map<string, string>()
  const baselineTrack = new Map<string, Map<string, string>>()

  for (const ov of baselineOverlays ?? []) {
    const val = normString(ov.valueText)
    if (ov.entityType === 'release') {
      baselineRelease.set(ov.fieldName, val)
    } else if (ov.entityType === 'track') {
      let byField = baselineTrack.get(ov.entityId)
      if (!byField) {
        byField = new Map()
        baselineTrack.set(ov.entityId, byField)
      }
      byField.set(ov.fieldName, val)
    }
  }

  const pushRelease = (
    fieldName: string,
    field: MetadataFieldState<string | number | undefined>,
  ) => {
    if (!field.userOverridden) return
    const nextVal = normString(field.selected)
    const effectiveBaseline = baselineRelease.has(fieldName)
      ? baselineRelease.get(fieldName)!
      : normString(field.local)
    if (nextVal === effectiveBaseline) return
    changes.push(
      nextVal
        ? { field: fieldName, operation: 'set', value: nextVal, selectionSource: field.selectionSource }
        : { field: fieldName, operation: 'clear', selectionSource: field.selectionSource },
    )
  }

  pushRelease('album', album.albumTitle)
  pushRelease('album_artist', album.albumArtist)
  pushRelease('composer', album.composer)
  pushRelease('year', album.year)
  pushRelease('genre', album.genre)

  for (const trk of album.tracks) {
    const overrides = new Set(trk.selectedOverrides ?? [])
    const hasExplicitOverride = Boolean(trk.userOverridden || overrides.size > 0)
    if (!hasExplicitOverride) continue

    const baseFields = baselineTrack.get(trk.trackId)

    const maybePushTrack = (
      overrideKey: 'matchedTitle' | 'matchedArtists' | 'title' | 'artists',
      fieldName: 'track_title' | 'track_artist',
      localVal: string | undefined,
      selectedVal: string | undefined,
    ) => {
      // If selectedOverrides is populated, ONLY emit fields explicitly listed in it.
      const alias = fieldName === 'track_title' ? 'title' : 'artists'
      if (overrides.size > 0 && !overrides.has(overrideKey as never) && !overrides.has(alias as never)) return
      const nextVal = normString(selectedVal)
      const rawLocal = normString(localVal)
      const effBase = baseFields?.has(fieldName) ? baseFields.get(fieldName)! : rawLocal
      if (nextVal === effBase) return
      changes.push(
        nextVal
          ? { trackId: trk.trackId, field: fieldName, operation: 'set', value: nextVal, selectionSource: trk.selectionSources?.[alias] }
          : { trackId: trk.trackId, field: fieldName, operation: 'clear', selectionSource: trk.selectionSources?.[alias] },
      )
    }

    maybePushTrack('matchedTitle', 'track_title', trk.localTitle, trk.matchedTitle)
    maybePushTrack('matchedArtists', 'track_artist', trk.localArtists, trk.matchedArtists)
  }

  return changes
}

/**
 * Deterministic idempotency key for a sparse decision save so retrying after
 * a dropped acknowledgment replays safely without double-applying edits.
 */
export function makeDecisionIdempotencyKey(
  releaseId: string,
  expectedRevision: string,
  changes: readonly EnrichmentDecisionChange[],
): string {
  const canonical = JSON.stringify({
    releaseId,
    expectedRevision,
    changes: [...changes].map((c) => ({
      t: c.trackId ?? '',
      f: c.field,
      o: c.operation,
      v: c.value ?? '',
      source: c.selectionSource,
    })),
  })
  // FNV-1a 32-bit x 2 for compact, deterministic, collision-resistant key.
  let h1 = 0x811c9dc5
  let h2 = 0x01000193
  for (let i = 0; i < canonical.length; i++) {
    const ch = canonical.charCodeAt(i)
    h1 ^= ch
    h1 = Math.imul(h1, 0x01000193)
    h2 ^= ch ^ (i & 0xff)
    h2 = Math.imul(h2, 0x85ebca6b)
  }
  const cleanRel = releaseId.replace(/[^a-zA-Z0-9_-]/g, '').slice(0, 48)
  const revTag = expectedRevision.slice(0, 12)
  return `dec_${cleanRel}_${revTag}_${(h1 >>> 0).toString(16)}${(h2 >>> 0).toString(16)}`.slice(0, 256)
}

export interface LegacyDraftMigrationInput {
  releaseFields?: Record<string, { value?: string | number | null; userOverridden?: boolean; origin?: string }>
  tracks?: Array<{
    trackId: string
    title?: string
    artists?: string
    userOverridden?: boolean
    selectedOverrides?: string[]
    origin?: string
  }>
}

export interface LegacyDraftMigrationResult {
  changes: EnrichmentDecisionChange[]
  quarantinedFields: string[]
}

/**
 * Migrates a legacy full-payload draft without inferring user approval
 * from automatic overlays or unmarked fields.
 */
export function migrateLegacyDraftSafely(
  draft: LegacyDraftMigrationInput,
  currentEffective: {
    release?: Record<string, string | number | null | undefined>
    tracks?: Record<string, { title?: string; artists?: string }>
  },
): LegacyDraftMigrationResult {
  const changes: EnrichmentDecisionChange[] = []
  const quarantinedFields: string[] = []

  for (const [field, entry] of Object.entries(draft.releaseFields ?? {})) {
    const nextVal = normString(entry?.value)
    const curVal = normString(currentEffective.release?.[field])
    if (nextVal === curVal) continue
    if (entry?.userOverridden === true && entry.origin !== 'auto') {
      changes.push(
        nextVal
          ? { field, operation: 'set', value: nextVal }
          : { field, operation: 'clear' },
      )
    } else {
      quarantinedFields.push(`release:${field}`)
    }
  }

  for (const trk of draft.tracks ?? []) {
    const cur = currentEffective.tracks?.[trk.trackId]
    const overrides = new Set(trk.selectedOverrides ?? [])
    const explicitUser = trk.userOverridden === true && trk.origin !== 'auto'
    const checkTrackField = (key: 'title' | 'artists', fieldName: 'track_title' | 'track_artist', nextRaw?: string) => {
      const nextVal = normString(nextRaw)
      const curVal = normString(cur?.[key])
      if (nextVal === curVal) return
      if (overrides.has(key) || (overrides.size === 0 && explicitUser)) {
        changes.push(
          nextVal
            ? { trackId: trk.trackId, field: fieldName, operation: 'set', value: nextVal }
            : { trackId: trk.trackId, field: fieldName, operation: 'clear' },
        )
      } else {
        quarantinedFields.push(`track:${trk.trackId}:${fieldName}`)
      }
    }
    checkTrackField('title', 'track_title', trk.title)
    checkTrackField('artists', 'track_artist', trk.artists)
  }

  return { changes, quarantinedFields }
}

/**
 * Merges refreshed engine detail metadata into an album work item while
 * strictly preserving any unsaved manual user edits (R5).
 */
export function mergeDetailPreservingManualEdits<T extends SparseDecisionAlbumInput>(
  item: T,
  detail: EngineEnrichmentAlbumDetail,
): T {
  const releaseOverlays = new Map<string, string>()
  const trackOverlays = new Map<string, Map<string, string>>()
  for (const ov of detail.overlays ?? []) {
    if (ov.valueText === null || ov.valueText === undefined) continue
    if (ov.entityType === 'release') {
      releaseOverlays.set(ov.fieldName, ov.valueText)
    } else if (ov.entityType === 'track') {
      let byField = trackOverlays.get(ov.entityId)
      if (!byField) {
        byField = new Map()
        trackOverlays.set(ov.entityId, byField)
      }
      byField.set(ov.fieldName, ov.valueText)
    }
  }

  const overlayYearRaw = releaseOverlays.get('year')
  const overlayYear =
    overlayYearRaw && /^\d{4}$/.test(overlayYearRaw.trim())
      ? parseInt(overlayYearRaw.trim(), 10)
      : undefined

  return {
    ...item,
    decisionRevision: detail.decisionRevision ?? item.decisionRevision,
    sourceSignature: detail.sourceSignature ?? item.sourceSignature,
    lastDecisionId: detail.lastDecisionId !== undefined ? detail.lastDecisionId : item.lastDecisionId,
    rejectedFields: detail.rejectedFields ?? item.rejectedFields,
    albumTitle: item.albumTitle.userOverridden
      ? item.albumTitle
      : { ...item.albumTitle, selected: releaseOverlays.get('album') ?? item.albumTitle.selected },
    albumArtist: item.albumArtist.userOverridden
      ? item.albumArtist
      : { ...item.albumArtist, selected: releaseOverlays.get('album_artist') ?? item.albumArtist.selected },
    composer: item.composer.userOverridden
      ? item.composer
      : { ...item.composer, selected: releaseOverlays.get('composer') ?? item.composer.selected },
    year: item.year.userOverridden
      ? item.year
      : { ...item.year, selected: overlayYear ?? item.year.selected },
    genre: item.genre.userOverridden
      ? item.genre
      : { ...item.genre, selected: releaseOverlays.get('genre') ?? item.genre.selected },
    tracks: item.tracks.map((t) => {
      const tOv = trackOverlays.get(t.trackId)
      const overrides = new Set<string>(t.selectedOverrides ?? [])
      const keepAll = Boolean(t.userOverridden && overrides.size === 0)
      const keepTitle = keepAll || overrides.has('matchedTitle') || overrides.has('title')
      const keepArtists = keepAll || overrides.has('matchedArtists') || overrides.has('artists')
      return {
        ...t,
        matchedTitle: keepTitle ? t.matchedTitle : (tOv?.get('track_title') ?? t.matchedTitle),
        matchedArtists: keepArtists ? t.matchedArtists : (tOv?.get('track_artist') ?? t.matchedArtists),
      }
    }),
  }
}

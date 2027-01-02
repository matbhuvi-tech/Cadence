import { describe, expect, it, vi } from 'vitest'
import { CuratePartialSaveError, saveCurateSelection } from '../services/curateSparseSave'
import {
  buildSparseDecisionChanges,
  makeDecisionIdempotencyKey,
  mergeDetailPreservingManualEdits,
  migrateLegacyDraftSafely,
  type SparseDecisionAlbumInput,
} from '../core/curateDecisionSafety'
import type { EngineEnrichmentAlbumDetail } from '../core/coreProtocol'

function makeSevenGAlbum(): SparseDecisionAlbumInput {
  return {
    id: 'release-7g',
    decisionRevision: 'rev-1',
    sourceSignature: 'sig-1',
    lastDecisionId: null,
    rejectedFields: [],
    albumTitle: { local: '7G Rainbow Colony', selected: '7G Rainbow Colony', userOverridden: false },
    albumArtist: { local: 'Yuvan Shankar Raja', selected: 'Yuvan Shankar Raja', userOverridden: false },
    composer: { local: 'Yuvan Shankar Raja', selected: 'Yuvan Shankar Raja', userOverridden: false },
    year: { local: 2004, selected: 2004, userOverridden: false },
    genre: { local: 'Soundtrack', selected: 'Tamil Soundtrack', userOverridden: false },
    tracks: [
      {
        trackId: 't01',
        trackNumber: 1,
        localTitle: 'Ninaithu Ninaithu',
        localArtists: 'Shreya Ghoshal',
        matchedTitle: 'Ninaithu Ninaithu',
        matchedArtists: 'Shreya Ghoshal',
        fileName: '01 Ninaithu Ninaithu.m4a',
        durationSecs: 277,
        format: 'M4A',
        userOverridden: false,
      },
      {
        trackId: 't02',
        trackNumber: 2,
        localTitle: 'Track 2',
        localArtists: 'Harish Raghavendra',
        matchedTitle: 'Kanaa Kaanum Kaalangal',
        matchedArtists: 'Harish Raghavendra',
        fileName: '02 Kanaa Kaanum.m4a',
        durationSecs: 264,
        format: 'M4A',
        userOverridden: true,
        selectedOverrides: ['matchedTitle'],
      },
    ],
  }
}

describe.each(['Stage & Next', 'Commit Album'])('%s shared catalog save', () => {
  it('saves only the selected title and sends explicit artwork separately', async () => {
    const album = makeSevenGAlbum()
    const detail = {
      releaseId: album.id, decisionRevision: 'rev-1', sourceSignature: 'sig-1',
      overlays: [{ entityType: 'track', entityId: 't02', fieldName: 'track_artist', valueText: 'Auto Artist' }],
    } as EngineEnrichmentAlbumDetail
    const engine = {
      saveEnrichmentDecisions: vi.fn().mockResolvedValue(detail),
      applyEnrichmentAlbumAction: vi.fn().mockResolvedValue(detail),
    }
    await saveCurateSelection(engine, album, detail, 'https://example.org/cover.jpg')
    expect(engine.saveEnrichmentDecisions.mock.calls[0][0].changes).toEqual([
      { trackId: 't02', field: 'track_title', operation: 'set', value: 'Kanaa Kaanum Kaalangal' },
    ])
    expect(engine.applyEnrichmentAlbumAction).toHaveBeenCalledWith({
      releaseId: album.id, action: 'save_overlay', fields: {}, tracks: [],
      coverArtUrl: 'https://example.org/cover.jpg',
    })
  })
  it('fails closed when the decision baseline is missing', async () => {
    const engine = { saveEnrichmentDecisions: vi.fn(), applyEnrichmentAlbumAction: vi.fn() }
    await expect(saveCurateSelection(engine, makeSevenGAlbum(), null)).rejects.toThrow('has not loaded')
    expect(engine.saveEnrichmentDecisions).not.toHaveBeenCalled()
    expect(engine.applyEnrichmentAlbumAction).not.toHaveBeenCalled()
  })
  it('uses matching cached engine evidence when a catalog rebuild drops the local revision', async () => {
    const album = { ...makeSevenGAlbum(), decisionRevision: undefined, sourceSignature: undefined }
    const detail = { releaseId: album.id, decisionRevision: 'rev-current', sourceSignature: 'sig-current', overlays: [] } as unknown as EngineEnrichmentAlbumDetail
    const engine = { saveEnrichmentDecisions: vi.fn().mockResolvedValue(detail), applyEnrichmentAlbumAction: vi.fn() }
    await saveCurateSelection(engine, album, detail)
    expect(engine.saveEnrichmentDecisions).toHaveBeenCalledWith(expect.objectContaining({
      expectedRevision: 'rev-current', sourceSignature: 'sig-current',
      changes: [{ trackId: 't02', field: 'track_title', operation: 'set', value: 'Kanaa Kaanum Kaalangal' }],
    }))
  })
  it('rejects evidence from a different revision or an engine without the decision API', async () => {
    const album = makeSevenGAlbum()
    const engine = { saveEnrichmentDecisions: vi.fn(), applyEnrichmentAlbumAction: vi.fn() }
    const detail = { releaseId: album.id, decisionRevision: 'other', sourceSignature: 'sig-1', overlays: [] } as unknown as EngineEnrichmentAlbumDetail
    await expect(saveCurateSelection(engine, album, detail)).rejects.toThrow('evidence changed')
    await expect(saveCurateSelection(engine, album, { ...detail, decisionRevision: undefined })).rejects.toThrow('Update the engine')
    expect(engine.saveEnrichmentDecisions).not.toHaveBeenCalled()
  })
  it('leaves artwork untouched when metadata saving fails', async () => {
    const album = makeSevenGAlbum()
    const detail = { releaseId: album.id, decisionRevision: 'rev-1', sourceSignature: 'sig-1', overlays: [] } as unknown as EngineEnrichmentAlbumDetail
    const engine = { saveEnrichmentDecisions: vi.fn().mockRejectedValue(new Error('conflict')), applyEnrichmentAlbumAction: vi.fn() }
    await expect(saveCurateSelection(engine, album, detail, 'https://example.org/cover.jpg')).rejects.toThrow('conflict')
    expect(engine.applyEnrichmentAlbumAction).not.toHaveBeenCalled()
  })
  it('returns the saved revision after artwork failure so retry sends artwork only', async () => {
    const album = makeSevenGAlbum()
    const original = { releaseId: album.id, decisionRevision: 'rev-1', sourceSignature: 'sig-1', overlays: [] } as unknown as EngineEnrichmentAlbumDetail
    const saved = { ...original, decisionRevision: 'rev-2', overlays: [
      { entityType: 'track', entityId: 't02', fieldName: 'track_title', valueText: 'Kanaa Kaanum Kaalangal' },
    ] } as EngineEnrichmentAlbumDetail
    const engine = {
      saveEnrichmentDecisions: vi.fn().mockResolvedValue(saved),
      applyEnrichmentAlbumAction: vi.fn().mockRejectedValueOnce(new Error('offline')).mockResolvedValue(saved),
    }
    let failure: unknown
    try { await saveCurateSelection(engine, album, original, 'https://example.org/a.jpg') } catch (error) { failure = error }
    expect(failure).toBeInstanceOf(CuratePartialSaveError)
    const retry = { ...album, decisionRevision: 'rev-2' }
    await saveCurateSelection(engine, retry, (failure as CuratePartialSaveError).savedDetail, 'https://example.org/a.jpg')
    expect(engine.saveEnrichmentDecisions).toHaveBeenCalledTimes(1)
    expect(engine.applyEnrichmentAlbumAction).toHaveBeenCalledTimes(2)
  })
})

describe('Phase 2 Decision Safety (R4-R7)', () => {
  it('R4: emits strictly Track 02 title change without touching performer, siblings, or auto overlays', () => {
    const album = makeSevenGAlbum()
    const baselineOverlays: EngineEnrichmentAlbumDetail['overlays'] = [
      {
        entityType: 'release',
        entityId: 'release-7g',
        fieldName: 'genre',
        valueText: 'Tamil Soundtrack',
        origin: 'auto',
        provider: 'apple_music',
        locked: false,
      },
      {
        entityType: 'track',
        entityId: 't02',
        fieldName: 'track_artist',
        valueText: 'Automatic Performer',
        origin: 'auto',
        provider: 'apple_music',
        locked: false,
      },
    ]

    const changes = buildSparseDecisionChanges(album, baselineOverlays)
    expect(changes).toEqual([
      {
        trackId: 't02',
        field: 'track_title',
        operation: 'set',
        value: 'Kanaa Kaanum Kaalangal',
      },
    ])
  })

  it('R5: preserves unsaved manual edits when refreshed engine detail arrives', () => {
    const album = makeSevenGAlbum()
    album.albumTitle = {
      local: '7G Rainbow Colony',
      selected: '7/G Rainbow Colony (Manual)',
      userOverridden: true,
    }
    const refreshedDetail: EngineEnrichmentAlbumDetail = {
      releaseId: 'release-7g',
      decisionRevision: 'rev-2',
      sourceSignature: 'sig-1',
      lastDecisionId: 'dec-prev',
      rejectedFields: [
        {
          entityType: 'track',
          trackId: 't02',
          fieldName: 'track_artist',
          evidenceSignature: 'ev-1',
          rejectedValue: 'Wrong Singer',
        },
      ],
      rawTitle: '7G Rainbow Colony',
      rawArtist: 'Yuvan Shankar Raja',
      status: 'needs_review',
      vetoes: [],
      overlays: [
        {
          entityType: 'release',
          entityId: 'release-7g',
          fieldName: 'album',
          valueText: 'Provider Title',
          origin: 'auto',
          locked: false,
        },
        {
          entityType: 'release',
          entityId: 'release-7g',
          fieldName: 'genre',
          valueText: 'Indian Film Score',
          origin: 'auto',
          locked: false,
        },
        {
          entityType: 'track',
          entityId: 't02',
          fieldName: 'track_title',
          valueText: 'Provider Track 2',
          origin: 'auto',
          locked: false,
        },
        {
          entityType: 'track',
          entityId: 't02',
          fieldName: 'track_artist',
          valueText: 'Updated Auto Singer',
          origin: 'auto',
          locked: false,
        },
      ],
      tracks: [],
      userActions: [],
    }

    const merged = mergeDetailPreservingManualEdits(album, refreshedDetail)
    expect(merged.decisionRevision).toBe('rev-2')
    expect(merged.lastDecisionId).toBe('dec-prev')
    expect(merged.rejectedFields).toHaveLength(1)
    // Manual edits survive:
    expect(merged.albumTitle.selected).toBe('7/G Rainbow Colony (Manual)')
    expect(merged.tracks[1].matchedTitle).toBe('Kanaa Kaanum Kaalangal')
    // Non-overridden fields receive refreshed evidence:
    expect(merged.genre.selected).toBe('Indian Film Score')
    expect(merged.tracks[1].matchedArtists).toBe('Updated Auto Singer')
  })

  it('R6: emits explicit clear only for user-overridden emptied fields', () => {
    const album = makeSevenGAlbum()
    album.composer = { local: 'Yuvan Shankar Raja', selected: '', userOverridden: true }
    album.tracks[1].userOverridden = false
    album.tracks[1].selectedOverrides = []
    const changes = buildSparseDecisionChanges(album)
    expect(changes).toEqual([{ field: 'composer', operation: 'clear' }])
  })

  it('R7: produces deterministic idempotency keys and never promotes auto overlays during legacy draft migration', () => {
    const changes = [
      { trackId: 't02', field: 'track_title', operation: 'set' as const, value: 'Kanaa Kaanum Kaalangal' },
    ]
    const k1 = makeDecisionIdempotencyKey('release-7g', 'rev-1', changes)
    const k2 = makeDecisionIdempotencyKey('release-7g', 'rev-1', changes)
    const k3 = makeDecisionIdempotencyKey('release-7g', 'rev-2', changes)
    expect(k1).toBe(k2)
    expect(k1).not.toBe(k3)
    expect(k1.length).toBeLessThanOrEqual(256)

    const migrated = migrateLegacyDraftSafely(
      {
        releaseFields: {
          genre: { value: 'Auto Genre', origin: 'auto', userOverridden: false },
          album: { value: 'Manual Title', origin: 'user', userOverridden: true },
        },
        tracks: [
          { trackId: 't01', title: 'Auto Title', origin: 'auto', userOverridden: false },
          { trackId: 't02', title: 'Kanaa Kaanum', artists: 'Auto Artist', selectedOverrides: ['title'] },
        ],
      },
      {
        release: { genre: 'Soundtrack', album: '7G Rainbow Colony' },
        tracks: {
          t01: { title: 'Opening' },
          t02: { title: 'Track 2', artists: 'Harish Raghavendra' },
        },
      },
    )

    expect(migrated.changes).toEqual([
      { field: 'album', operation: 'set', value: 'Manual Title' },
      { trackId: 't02', field: 'track_title', operation: 'set', value: 'Kanaa Kaanum' },
    ])
    expect(migrated.quarantinedFields).toEqual([
      'release:genre',
      'track:t01:track_title',
      'track:t02:track_artist',
    ])
  })

  it('Option C: stale local_fallback, placeholder Unknown Artist, and raw-tag overrides yield to valid overlays', () => {
    const album = makeSevenGAlbum()
    album.albumArtist = {
      local: 'Unknown Artist',
      selected: 'Unknown Artist',
      source: 'local_fallback',
      userOverridden: true,
    }
    album.composer = {
      local: 'Original Composer',
      selected: 'Custom Manual Composer',
      source: 'manual_override',
      userOverridden: true,
    }
    album.genre = {
      local: 'Raw Genre',
      selected: 'Raw Genre',
      userOverridden: true,
    }
    album.albumTitle = {
      local: '7G Rainbow Colony',
      selected: '7G Rainbow Colony (Apple)',
      source: 'single_provider_match',
      userOverridden: true,
    }
    album.tracks[0] = {
      ...album.tracks[0],
      localTitle: 'Boom Boom -Shakakhan',
      localArtists: 'Unknown Artist',
      matchedTitle: 'Boom Boom -Shakakhan',
      matchedArtists: 'Unknown Artist',
      source: 'local_fallback',
      userOverridden: true,
      selectedOverrides: ['matchedTitle', 'matchedArtists'],
    }
    album.tracks[1] = {
      ...album.tracks[1],
      localArtists: 'Unknown Artist',
      matchedArtists: 'My Confirmed Singer',
      source: 'manual_override',
      selectionSources: { artists: 'manual' },
      userOverridden: true,
      selectedOverrides: ['matchedArtists'],
    }

    const detail: EngineEnrichmentAlbumDetail = {
      releaseId: 'release-7g',
      decisionRevision: 'rev-3',
      sourceSignature: 'sig-1',
      rawTitle: '7G Rainbow Colony',
      rawArtist: 'Unknown Artist',
      status: 'needs_review',
      vetoes: [],
      overlays: [
        { entityType: 'release', entityId: 'release-7g', fieldName: 'album', valueText: '7G Rainbow Colony (OST)', origin: 'auto', locked: false },
        { entityType: 'release', entityId: 'release-7g', fieldName: 'album_artist', valueText: 'A.R. Rahman', origin: 'auto', locked: false },
        { entityType: 'release', entityId: 'release-7g', fieldName: 'composer', valueText: 'Auto Composer', origin: 'auto', locked: false },
        { entityType: 'release', entityId: 'release-7g', fieldName: 'genre', valueText: 'Tamil', origin: 'auto', locked: false },
        { entityType: 'track', entityId: 't01', fieldName: 'track_title', valueText: 'Boom Boom', origin: 'auto', locked: false },
        { entityType: 'track', entityId: 't01', fieldName: 'track_artist', valueText: 'Udit Narayan & Sadhana Sargam', origin: 'auto', locked: false },
        { entityType: 'track', entityId: 't02', fieldName: 'track_artist', valueText: 'Other Auto Singer', origin: 'auto', locked: false },
      ],
      tracks: [],
      userActions: [],
    }

    const merged = mergeDetailPreservingManualEdits(album, detail)
    // Stale local_fallback / placeholder / raw-tag overrides adopt valid overlays:
    expect(merged.albumArtist.selected).toBe('A.R. Rahman')
    expect(merged.albumArtist.userOverridden).toBe(false)
    expect(merged.genre.selected).toBe('Tamil')
    expect(merged.genre.userOverridden).toBe(false)
    expect(merged.tracks[0].matchedTitle).toBe('Boom Boom')
    expect(merged.tracks[0].matchedArtists).toBe('Udit Narayan & Sadhana Sargam')
    expect(merged.tracks[0].selectedOverrides).toEqual([])
    expect(merged.tracks[0].userOverridden).toBe(false)
    // Genuine manual_override and distinct single_provider_match survive:
    expect(merged.composer.selected).toBe('Custom Manual Composer')
    expect(merged.albumTitle.selected).toBe('7G Rainbow Colony (Apple)')
    expect(merged.tracks[1].matchedArtists).toBe('My Confirmed Singer')
  })
})

import assert from 'node:assert/strict'
import { test  } from 'vitest'
import { createElement } from 'react'
import { renderToStaticMarkup } from 'react-dom/server'
import {
  CoreServiceError,
  parseCoreDescriptor,
  parseCoreRequest,
  parseCoreV2CatalogPage,
  parseCoreV2Descriptor,
  type CoreCommand,
  type CoreDescriptor,
  type EngineEnrichmentAlbumDetail,
  type EngineEnrichmentStatus,
  type EnrichmentSupportAudit,
  type TrackArtistAudit,
} from '../core/coreProtocol'
import { mapCoreCatalogToUi } from '../context/EngineControllerContext'
import { createEngineClient } from '../services/engineClient'
import { createRemoteEngineService } from '../services/engineService'
import {
  AutoEnrichmentHeaderStrip,
  AutoEnrichmentInspectorCard,
  extractCachedEnrichmentProposal,
} from '../components/Curate/AutoEnrichmentPanel'
import {
  SelectedTrackArtistDisplay,
  applyProposalToTrack,
} from '../components/Curate/UnifiedCurateCockpit'
import type { CurateDraftTrack } from '../core/curateDraft'

const core = { kind: 'core', engineId: 'room-core', libraryId: 'music-library', label: 'Room Core' } as const
const base = { protocolVersion: 1, engineId: core.engineId, libraryId: core.libraryId, commandId: 'command-1', expectedRevision: 3 }

test('v1 queue coordination uses entry IDs and validates every action strictly', () => {
  for (const command of [
    { operation: 'queue.control', action: 'next' },
    { operation: 'queue.control', action: 'previous' },
    { operation: 'queue.control', action: 'jump', entryId: 'duplicate-entry-2' },
    { operation: 'queue.control', action: 'modes', repeat: 'all', shuffle: true },
  ]) assert.deepEqual(parseCoreRequest({ ...base, ...command }, core), { ...base, ...command })
  for (const command of [
    { action: 'jump', entryId: '../path' }, { action: 'jump', trackId: 'song-a' },
    { action: 'next', entryId: 'extra' }, { action: 'advance-completed' },
    { action: 'modes', repeat: 'forever', shuffle: true },
    { action: 'modes', repeat: 'one', shuffle: 1 },
  ]) assert.throws(() => parseCoreRequest({ ...base, operation: 'queue.control', ...command }, core), CoreServiceError)
})

test('queue coordination requires its negotiated capability before sending mutations', async () => {
  const calls: unknown[] = []
  const hello: CoreDescriptor = {
    protocolVersion: 1, engineId: core.engineId, libraryId: core.libraryId, label: core.label,
    capabilities: ['catalog.read', 'session.read', 'playback.control', 'queue.write'], ready: true,
  }
  const state = {
    engineId: core.engineId, libraryId: core.libraryId, revision: 4,
    catalog: { revision: 0, tracks: [], nextCursor: null },
    queue: { entries: [], currentEntryId: null, repeat: 'off', shuffle: false },
    playback: { activity: 'idle', positionSeconds: 0 }, output: null,
  }
  const service = createRemoteEngineService(core, {
    async verifyPeer() { return { authenticated: true, engineId: core.engineId, libraryId: core.libraryId } },
    async request(request) {
      calls.push(request)
      return { ok: true, data: request.operation === 'core.hello' ? hello : state }
    },
  })
  const command = { operation: 'queue.control', action: 'next', commandId: 'next', expectedRevision: 3 } as unknown as CoreCommand
  await assert.rejects(service.execute(command), (error: unknown) => error instanceof CoreServiceError && error.code === 'unsupported_capability')
  assert.equal(calls.length, 1)
  hello.capabilities.push('queue.coordinate')
  assert.deepEqual(await service.execute(command), state)
  assert.equal(calls.length, 3)
})

test('parseCoreDescriptor and parseCoreV2Descriptor accept underscored capabilities like queue.play_selection', () => {
  const baseCapabilities = ['catalog.read', 'session.read', 'playback.control', 'queue.write', 'queue.coordinate', 'queue.play_selection']
  const v1 = parseCoreDescriptor({
    protocolVersion: 1,
    engineId: core.engineId,
    libraryId: core.libraryId,
    label: core.label,
    capabilities: baseCapabilities,
    ready: true,
  }, core)
  assert.ok(v1.capabilities.includes('queue.play_selection'))

  const v2 = parseCoreV2Descriptor({
    protocolVersion: 2,
    protocolRevision: 2,
    engineId: core.engineId,
    libraryId: core.libraryId,
    label: core.label,
    capabilities: [...baseCapabilities, 'enrichment.manage'],
    ready: true,
  }, core)
  assert.ok(v2.capabilities.includes('queue.play_selection'))

  for (const bad of ['Queue.Bad', 'bad cap', 'nodot', '_leading.cap', 'queue.']) {
    assert.throws(() => parseCoreDescriptor({
      protocolVersion: 1,
      engineId: core.engineId,
      libraryId: core.libraryId,
      label: core.label,
      capabilities: ['catalog.read', 'session.read', 'playback.control', 'queue.write', bad],
      ready: true,
    }, core), CoreServiceError)

    assert.throws(() => parseCoreV2Descriptor({
      protocolVersion: 2,
      engineId: core.engineId,
      libraryId: core.libraryId,
      label: core.label,
      capabilities: ['catalog.read', 'session.read', 'playback.control', 'queue.write', bad],
      ready: true,
    }, core), CoreServiceError)
  }
})

const engineProfile = {
  id: 'eng-profile',
  engineId: 'room-core',
  libraryId: 'music-library',
  label: 'Room Core',
  baseUrl: 'https://engine.invalid',
}

test('EngineClient rejects forbidden wire keys recursively in enrichment responses and maps new error codes', async () => {
  const clientWithFilePath = createEngineClient(engineProfile, async () => ({
    ok: true,
    data: {
      trackArtistAudit: {
        sampleResolutions: [{ trackId: 'trk_1', filePath: 'D:/Music/01.flac' }],
      },
    },
  }))
  await assert.rejects(
    clientWithFilePath.getEnrichmentAudit(),
    (error: unknown) => error instanceof CoreServiceError && error.code === 'invalid_payload',
  )

  const clientWithToken = createEngineClient(engineProfile, async () => ({
    ok: true,
    data: { roots: [{ folderId: 'r1', token: 'secret-token' }] },
  }))
  await assert.rejects(
    clientWithToken.getEnrichmentStatus(),
    (error: unknown) => error instanceof CoreServiceError && error.code === 'invalid_payload',
  )

  for (const code of ['transport_busy', 'enrichment_seed_failed'] as const) {
    const errClient = createEngineClient(engineProfile, async () => ({
      ok: false,
      error: { code },
    }))
    await assert.rejects(
      errClient.getEnrichmentStatus(),
      (error: unknown) => error instanceof CoreServiceError && error.code === code,
    )
  }

  const forwardedBodies: Array<Record<string, unknown>> = []
  const forwardingClient = createEngineClient(engineProfile, async (_target, body) => {
    forwardedBodies.push(body as Record<string, unknown>)
    return {
      ok: true,
      data: body.operation === 'enrichment.audit'
        ? { trackArtistAudit: { totalTracks: 10 } }
        : { state: 'active', roots: [], providerGates: [] },
    }
  })
  const audit = await forwardingClient.getEnrichmentAudit()
  assert.deepEqual(audit, { trackArtistAudit: { totalTracks: 10 } })
  await forwardingClient.controlEnrichment({
    action: 'rerun_missing',
    route: 'acoustid',
    onlyMissing: true,
    onlyDuplicates: false,
    acoustidApiKey: 'test-key',
  })
  assert.equal(forwardedBodies[0].operation, 'enrichment.audit')
  assert.equal(forwardedBodies[1].operation, 'enrichment.control')
  assert.equal(forwardedBodies[1].route, 'acoustid')
  assert.equal(forwardedBodies[1].onlyMissing, true)
  assert.equal(forwardedBodies[1].onlyDuplicates, false)
  assert.equal(forwardedBodies[1].acoustidApiKey, 'test-key')
})

test('extractCachedEnrichmentProposal supports acoustid and musicbrainz_recording providers', () => {
  const baseDetail: EngineEnrichmentAlbumDetail = {
    releaseId: 'rel_10',
    rawTitle: 'Roja',
    rawArtist: 'Various Artists',
    rawYear: 1992,
    rawComposer: 'A. R. Rahman',
    rawGenre: 'Soundtrack',
    status: 'needs_review',
    provider: 'acoustid',
    externalReleaseId: null,
    distance: 0.04,
    runnerUpDistance: null,
    vetoes: [],
    proposal: {
      provider: 'acoustid',
      tracks: [
        {
          localTrackId: 'trk_1',
          proposedArtist: 'Minmini',
          provenance: 'explicit_recording',
          autoApplyFields: [],
          reviewFields: ['track_artist'],
        },
      ],
    },
    overlays: [],
    tracks: [],
    artworkStatus: null,
    artworkSource: null,
    artworkWidth: null,
    artworkHeight: null,
    artworkTrace: [],
    userActions: [],
  }

  const acoustid = extractCachedEnrichmentProposal('rel_10', baseDetail)
  assert.equal(acoustid?.provider, 'acoustid')
  assert.equal(acoustid?.tracksById.get('trk_1')?.provenance, 'explicit_recording')

  const mbRecording = extractCachedEnrichmentProposal('core_rel_rel_10', {
    ...baseDetail,
    provider: 'musicbrainz_recording',
    proposal: {
      provider: 'musicbrainz_recording',
      tracks: [
        {
          localTrackId: 'trk_2',
          proposedArtist: 'A. R. Rahman',
          creditProvenance: 'release_inferred',
        },
      ],
    },
  })
  assert.equal(mbRecording?.provider, 'musicbrainz_recording')
  assert.equal(mbRecording?.tracksById.get('trk_2')?.provenance, 'release_inferred')
})

test('AutoEnrichmentHeaderStrip and AutoEnrichmentInspectorCard display track-artist coverage separately', () => {
  const status: EngineEnrichmentStatus = {
    state: 'complete',
    enabled: true,
    userPaused: false,
    cooldownRemainingSecs: null,
    currentReleaseId: null,
    currentAlbumTitle: null,
    totalAlbums: 100,
    coveredAlbums: 100,
    coveragePercent: 100,
    autoAppliedAlbums: 90,
    needsReviewAlbums: 10,
    noMatchAlbums: 0,
    userLockedAlbums: 0,
    pendingAlbums: 0,
    failedAlbums: 0,
    artworkCoveredAlbums: 95,
    artworkCoveragePercent: 95,
    artworkPendingItems: 0,
    totalArtists: 40,
    artistArtworkCovered: 32,
    artistArtworkCoveragePercent: 80,
    totalTracks: 1000,
    knownTrackArtists: 750,
    missingTrackArtists: 250,
    trackArtistCoveragePercent: 75,
    trackArtistsPending: 120,
    trackArtistsNeedsReview: 30,
    trackArtistsAutoApplied: 50,
    performerArtistsCount: 210,
    providerGates: [],
    roots: [],
  }

  const stripHtml = renderToStaticMarkup(
    createElement(AutoEnrichmentHeaderStrip, {
      status,
      busy: false,
      onTogglePause: () => {},
    }),
  )
  assert.ok(stripHtml.includes('Auto-Enrich 100% (100/100)'))
  assert.ok(stripHtml.includes('Track Artists 75% (750/1000)'))
  assert.ok(stripHtml.includes('250 missing'))
  assert.ok(stripHtml.includes('120 pending'))
  assert.ok(stripHtml.includes('30 review'))
  assert.ok(stripHtml.includes('Artist Portraits 80% (32/40)'))

  const mockClient = createEngineClient(engineProfile, async () => ({ ok: true, data: {} }))
  const inspectorHtml = renderToStaticMarkup(
    createElement(AutoEnrichmentInspectorCard, {
      albumId: 'rel_1',
      engineClient: mockClient,
      status,
      onCatalogMutated: () => {},
      showToast: () => {},
      refreshNonce: 0,
    }),
  )
  assert.ok(inspectorHtml.includes('Albums 100% (100/100)'))
  assert.ok(inspectorHtml.includes('Track Artists 75% (750/1000) · 250 missing · 120 pending · 30 review'))
  assert.ok(inspectorHtml.includes('Artist Portraits 80% (32/40)'))
})

test('SelectedTrackArtistDisplay warns on missing/placeholder artists and applyProposalToTrack guards overrides and release_inferred', () => {
  for (const missingArtist of ['Unknown Artist', 'Various Artists', '']) {
    const html = renderToStaticMarkup(
      createElement(SelectedTrackArtistDisplay, { matchedArtists: missingArtist }),
    )
    assert.ok(html.includes('Requires Action (Missing Artist'), `expected warning for ${missingArtist}`)
  }

  const validHtml = renderToStaticMarkup(
    createElement(SelectedTrackArtistDisplay, { matchedArtists: 'Minmini' }),
  )
  assert.ok(validHtml.includes('Minmini'))
  assert.ok(!validHtml.includes('Requires Action'))

  const baseTrack: CurateDraftTrack = {
    trackId: 'trk_1',
    trackNumber: 1,
    localTitle: 'Track 1',
    localArtists: 'Unknown Artist',
    localDuration: 240,
    matchedTitle: 'Track 1',
    matchedArtists: 'Unknown Artist',
    confidence: 0.9,
    source: 'local_fallback',
    requiresHumanReview: true,
  }

  const locked = applyProposalToTrack(
    { ...baseTrack, matchedArtists: 'User Singer', userOverridden: true },
    {
      localTrackId: 'trk_1',
      proposedTitle: 'Provider Title',
      proposedArtist: 'Provider Artist',
      autoApplyFields: [],
      reviewFields: [],
    },
  )
  assert.equal(locked.matchedTitle, 'Track 1')
  assert.equal(locked.matchedArtists, 'User Singer')

  const inferred = applyProposalToTrack(baseTrack, {
    localTrackId: 'trk_1',
    proposedTitle: 'Chinna Chinna Aasai',
    proposedArtist: 'A. R. Rahman',
    provenance: 'release_inferred',
    autoApplyFields: ['track_title'],
    reviewFields: ['track_artist'],
  })
  assert.equal(inferred.matchedTitle, 'Chinna Chinna Aasai')
  assert.equal(inferred.matchedArtists, 'Unknown Artist')
  assert.equal(inferred.requiresHumanReview, true)
  assert.deepEqual(inferred.selectedOverrides, ['matchedTitle'])
})

test('parseCoreV2CatalogPage validates bounded structured credits and artistProvenance, and mapCoreCatalogToUi maps Track.credits', () => {
  const validCredits = Array.from({ length: 12 }, (_, idx) => ({
    artistId: `art_${idx + 1}`,
    name: idx === 0 ? 'S. Janaki' : `Artist ${idx + 1}`,
    role: idx === 0 ? 'Primary' : idx === 1 ? 'Featured' : idx === 2 ? 'Composer' : 'AlbumArtist',
    mbid: idx === 0 ? '550e8400-e29b-41d4-a716-446655440000' : null,
  }))

  const page = parseCoreV2CatalogPage({
    revision: 5,
    nextCursor: null,
    tracks: [
      {
        id: 'trk_1',
        title: 'Chinna Chinna Aasai',
        artist: 'S. Janaki',
        album: 'Roja',
        durationSeconds: 305,
        releaseId: 'rel_1',
        artistProvenance: 'explicit_recording',
        credits: validCredits,
      },
    ],
  })

  assert.equal(page.tracks.length, 1)
  assert.equal(page.tracks[0].artistProvenance, 'explicit_recording')
  assert.equal(page.tracks[0].credits?.length, 12)

  const ui = mapCoreCatalogToUi(page.tracks)
  assert.equal(ui.tracks[0].credits.length, 12)
  assert.equal(ui.tracks[0].credits[0].role, 'Performer')
  assert.equal(ui.tracks[0].credits[1].role, 'Featured')
  assert.equal(ui.tracks[0].credits[2].role, 'Composer')
  assert.equal(ui.tracks[0].credits[3].role, 'AlbumArtist')

  // Reject > 12 credits
  assert.throws(
    () =>
      parseCoreV2CatalogPage({
        revision: 5,
        nextCursor: null,
        tracks: [
          {
            id: 'trk_1',
            title: 'Song',
            artist: 'Artist',
            album: 'Album',
            durationSeconds: 100,
            credits: [
              ...validCredits,
              { artistId: 'art_13', name: 'Extra Artist', role: 'Primary' },
            ],
          },
        ],
      }),
    (error: unknown) => error instanceof CoreServiceError && error.code === 'invalid_payload',
  )

  // Reject forbidden keys inside credits
  assert.throws(
    () =>
      parseCoreV2CatalogPage({
        revision: 5,
        nextCursor: null,
        tracks: [
          {
            id: 'trk_1',
            title: 'Song',
            artist: 'Artist',
            album: 'Album',
            durationSeconds: 100,
            credits: [{ artistId: 'art_1', name: 'Artist', role: 'Primary', filePath: 'D:/secret.flac' }],
          },
        ],
      }),
    (error: unknown) => error instanceof CoreServiceError && error.code === 'invalid_payload',
  )

  // Reject path-like artistId
  assert.throws(
    () =>
      parseCoreV2CatalogPage({
        revision: 5,
        nextCursor: null,
        tracks: [
          {
            id: 'trk_1',
            title: 'Song',
            artist: 'Artist',
            album: 'Album',
            durationSeconds: 100,
            credits: [{ artistId: '../etc/passwd', name: 'Artist', role: 'Primary' }],
          },
        ],
      }),
    (error: unknown) => error instanceof CoreServiceError && error.code === 'invalid_payload',
  )
})

test('getEnrichmentAudit parses typed TrackArtistAudit payload cleanly and rejects filePath inside sampleResolutions', async () => {
  const trackArtistAudit: TrackArtistAudit = {
    migrationCompleted: true,
    processedTracks: 1200,
    requeuedTracks: 145,
    cleanedInferredOverlays: 18,
    baselineMissingTracks: 210,
    currentMissingTracks: 65,
    knownTrackArtists: 1135,
    resolvedByRoute: {
      album_pair: 80,
      mb_recording_id: 22,
      track_search: 15,
      acoustid: 28,
    },
    needsReviewByReason: {
      soundtrack_composer_as_track_artist_suspect: 14,
      ambiguous_recording: 7,
    },
    unsupportedFormatTracks: 12,
    strictHoldoutEnabled: true,
    sampleResolutions: [
      {
        releaseId: 'rel_7',
        trackId: 'trk_42',
        route: 'acoustid',
        provider: 'acoustid',
        provenance: 'explicit_recording',
        confidence: 0.98,
        status: 'resolved_auto',
        reasonCode: null,
      },
    ],
  }

  const expectedPayload: EnrichmentSupportAudit = {
    duplicateCoverClusters: [{ coverHash: 'abc123', releaseCount: 3 }],
    flaggedReleases: [{ releaseId: 'rel_7' }],
    routeBreakdown: { standard: 90, folder_evidence: 10 },
    trackArtistAudit,
  }

  const validClient = createEngineClient(engineProfile, async () => ({
    ok: true,
    data: expectedPayload,
  }))
  const audit: EnrichmentSupportAudit = await validClient.getEnrichmentAudit()
  assert.deepEqual(audit, expectedPayload)
  assert.equal(audit.trackArtistAudit?.migrationCompleted, true)
  assert.equal(audit.trackArtistAudit?.strictHoldoutEnabled, true)
  assert.equal(audit.trackArtistAudit?.resolvedByRoute.acoustid, 28)
  assert.equal(audit.trackArtistAudit?.sampleResolutions[0]?.trackId, 'trk_42')

  const leakedPathClient = createEngineClient(engineProfile, async () => ({
    ok: true,
    data: {
      ...expectedPayload,
      trackArtistAudit: {
        ...trackArtistAudit,
        sampleResolutions: [
          {
            ...trackArtistAudit.sampleResolutions[0],
            filePath: 'D:/Music/Soundtracks/Roja/01.flac',
          },
        ],
      },
    },
  }))
  await assert.rejects(
    leakedPathClient.getEnrichmentAudit(),
    (error: unknown) => error instanceof CoreServiceError && error.code === 'invalid_payload',
  )
})

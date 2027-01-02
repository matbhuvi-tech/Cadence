import assert from 'node:assert/strict'
import { registerHooks } from 'node:module'
import { createElement } from 'react'
import { renderToStaticMarkup } from 'react-dom/server'
import { test, vi } from 'vitest'
import {
  CORE_PROTOCOL_VERSION,
  type CoreCatalogTrack,
  type CoreRequest,
  type CoreSnapshot,
} from '../core/coreProtocol'
import type { Release, Track } from '../core/types'
import type { AuthenticatedCoreChannel } from '../services/engineService'
import {
  buildLocalMoreLikeThisMatches,
  buildSimilarExcludeIds,
  extractSeedComposerOrAlbumArtist,
  extractSeedTrackArtists,
  fetchMoreLikeThis,
  isSimilarTrackDsd,
  orderArtistsForPicker,
  resolveAppendableSimilarTracks,
  type SimilarTrackItem,
} from '../services/moreLikeThisService'

registerHooks({
  load(url, context, nextLoad) {
    if (url.endsWith('.css')) {
      return { format: 'module', shortCircuit: true, source: 'export default {}' }
    }
    return nextLoad(url, context)
  },
})

// Ensure SSR globals exist before importing UI modules
if (typeof globalThis.window === 'undefined') {
  const store = new Map<string, string>()
  const storage = {
    getItem: (k: string) => store.get(k) ?? null,
    setItem: (k: string, v: string) => {
      store.set(k, v)
    },
    removeItem: (k: string) => {
      store.delete(k)
    },
    clear: () => {
      store.clear()
    },
  }
  ;(globalThis as Record<string, unknown>).window = {
    addEventListener: () => {},
    removeEventListener: () => {},
    dispatchEvent: () => true,
    location: { href: 'http://localhost:5173', search: '', pathname: '/' },
    localStorage: storage,
    matchMedia: () => ({ matches: false, addListener: () => {}, removeListener: () => {} }),
    __TAURI_INTERNALS__: undefined,
  }
  ;(globalThis as Record<string, unknown>).document = {
    getElementById: () => ({ innerHTML: '', appendChild: () => {} }),
    createElement: () => ({ style: {}, setAttribute: () => {}, appendChild: () => {} }),
    addEventListener: () => {},
    removeEventListener: () => {},
    body: { style: {}, classList: { add: () => {}, remove: () => {} } },
  }
  ;(globalThis as Record<string, unknown>).localStorage = storage
}

function makeTrack(id: string, title: string, format: Track['format'] = 'FLAC'): Track {
  return {
    id,
    releaseId: 'rel_1',
    title,
    artistCredit: 'Test Artist',
    format,
    durationSeconds: 200,
    trackNumber: 1,
    discNumber: 1,
    sampleRate: 44100,
    bitDepth: 16,
    filePath: `/music/${id}.${format.toLowerCase()}`,
    fileSizeBytes: 1000,
    isHighRes: format === 'DSD',
    credits: [],
  }
}

async function createActiveCoreStore() {
  const { createDesktopCoreControllerStore } = await import('../services/coreControllerTransport')
  const tracks: CoreCatalogTrack[] = [
    {
      id: 'trk_1',
      title: 'Seed Track',
      artist: 'Artist One',
      album: 'Album One',
      releaseId: 'rel_one',
      releaseYear: 2024,
      durationSeconds: 240,
      format: 'DSF',
      sampleRate: 11289600,
      bitDepth: 1,
      trackNumber: 1,
      discNumber: 1,
      hasCoverArt: true,
    },
    {
      id: 'trk_2',
      title: 'Queued Track',
      artist: 'Artist Two',
      album: 'Album Two',
      releaseId: 'rel_two',
      releaseYear: 2023,
      durationSeconds: 210,
      format: 'FLAC',
      sampleRate: 44100,
      bitDepth: 16,
      trackNumber: 2,
      discNumber: 1,
      hasCoverArt: true,
    },
  ]

  const snapshot: CoreSnapshot = {
    engineId: 'core_studio',
    libraryId: 'lib_master',
    revision: 3,
    catalog: {
      revision: 1,
      tracks,
      nextCursor: null,
    },
    queue: {
      entries: [
        { entryId: 'qe_1', trackId: 'trk_1' },
        { entryId: 'qe_2', trackId: 'trk_2' },
      ],
      currentEntryId: 'qe_1',
      repeat: 'off',
      shuffle: false,
    },
    playback: {
      activity: 'playing',
      positionSeconds: 18,
      owner: 'core',
    },
    output: {
      id: 'upnp_streamer',
      label: 'Reference DAC',
      transport: 'upnp',
    },
  }

  const channel: AuthenticatedCoreChannel = {
    async verifyPeer() {
      return {
        authenticated: true,
        engineId: 'core_studio',
        libraryId: 'lib_master',
      }
    },
    async request(req: CoreRequest) {
      if (req.operation === 'core.hello') {
        return {
          ok: true,
          data: {
            protocolVersion: CORE_PROTOCOL_VERSION,
            engineId: 'core_studio',
            libraryId: 'lib_master',
            label: 'Studio Core',
            capabilities: [
              'catalog.read',
              'session.read',
              'playback.control',
              'queue.write',
              'queue.coordinate',
            ],
            ready: true,
          },
        }
      }
      if (req.operation === 'session.snapshot') {
        return { ok: true, data: snapshot }
      }
      if (req.operation === 'catalog.page') {
        return {
          ok: true,
          data: {
            revision: 1,
            tracks,
            nextCursor: null,
          },
        }
      }
      return { ok: true, data: snapshot }
    },
  }

  const store = createDesktopCoreControllerStore({
    channelFactory: () => channel,
    localOwner: {
      getActivity: () => 'idle',
      stopAndAcknowledge: async () => true,
      request: async () => ({ ok: true, data: {} }),
    },
  })

  const staged = await store.stageCandidate({
    engineId: 'core_studio',
    libraryId: 'lib_master',
    label: 'Studio Core',
    baseUrl: 'https://192.168.1.50:4040',
    musicRoots: ['/music'],
  })
  assert.equal(staged.ok, true, staged.ok ? '' : staged.error)
  assert.equal(await store.activateStagedCore(), 'activated')
  return store
}

test('buildSimilarExcludeIds merges queued and seen IDs without duplicates', () => {
  const result = buildSimilarExcludeIds(
    ['trk_1', 'trk_2', 'trk_1'],
    new Set(['trk_2', 'trk_3', '']),
  )
  assert.deepEqual(result, ['trk_1', 'trk_2', 'trk_3'])
})

test('resolveAppendableSimilarTracks filters queued, missing, and duplicate items', () => {
  const catalogById = new Map<string, Track>([
    ['t1', makeTrack('t1', 'First')],
    ['t2', makeTrack('t2', 'Second')],
    ['t3', makeTrack('t3', 'Third')],
  ])
  const queued = new Set<string>(['t2'])
  const items: SimilarTrackItem[] = [
    { id: 't1', title: 'First' },
    { id: 't2', title: 'Second' },
    { id: 't_missing', title: 'Missing' },
    { id: 't1', title: 'First Duplicate' },
    { id: 't3', title: 'Third' },
  ]
  const resolved = resolveAppendableSimilarTracks(items, catalogById, queued)
  assert.deepEqual(
    resolved.map((t) => t.id),
    ['t1', 't3'],
  )
})

test('isSimilarTrackDsd identifies DSD formats and excludes PCM formats', () => {
  assert.equal(isSimilarTrackDsd({ id: '1', title: 'A', is_dsd: true }), true)
  assert.equal(isSimilarTrackDsd({ id: '2', title: 'B', format: 'DSF' }), true)
  assert.equal(isSimilarTrackDsd({ id: '3', title: 'C', format: 'dff' }), true)
  assert.equal(isSimilarTrackDsd({ id: '4', title: 'D', format: 'DSD256' }), true)
  assert.equal(isSimilarTrackDsd({ id: '5', title: 'E' }, makeTrack('5', 'E', 'DSD')), true)
  assert.equal(isSimilarTrackDsd({ id: '6', title: 'F', format: 'FLAC' }), false)
  assert.equal(isSimilarTrackDsd({ id: '7', title: 'G', format: 'WAV' }), false)
  assert.equal(isSimilarTrackDsd({ id: '8', title: 'H' }, makeTrack('8', 'H', 'FLAC')), false)
})

test('fetchMoreLikeThis posts expected payload to /v1/query and validates library match', async () => {
  const fetchMock = vi.fn(async (_url: string, init?: RequestInit) => {
    const parsed = JSON.parse(String(init?.body ?? '{}'))
    assert.deepEqual(parsed, {
      version: 1,
      mode: 'similar',
      seed: 'trk_1',
      library: 'lib_master',
      exclude: ['trk_1', 'trk_2'],
      limit: 5,
      prefer_dsd: true,
    })
    return new Response(
      JSON.stringify({
        library: 'lib_master',
        as_of: '2026-12-19T00:00:00Z',
        results: [{ id: 'trk_3', title: 'Related Song', format: 'DSF', is_dsd: true }],
      }),
      { status: 200, headers: { 'Content-Type': 'application/json' } },
    )
  })
  const origFetch = globalThis.fetch
  globalThis.fetch = fetchMock as unknown as typeof fetch

  try {
    const res = await fetchMoreLikeThis({
      host: 'https://192.168.1.50:8443',
      seedTrackId: 'trk_1',
      libraryId: 'lib_master',
      excludeTrackIds: ['trk_1', 'trk_2'],
    })
    assert.equal(fetchMock.mock.calls.length, 1)
    assert.equal(fetchMock.mock.calls[0]?.[0], 'https://192.168.1.50:8443/v1/query')
    assert.equal(res.results.length, 1)
    assert.equal(res.results[0]?.id, 'trk_3')

    fetchMock.mockResolvedValueOnce(
      new Response(
        JSON.stringify({
          library: 'lib_other',
          as_of: '2026-12-19T00:00:00Z',
          results: [],
        }),
        { status: 200, headers: { 'Content-Type': 'application/json' } },
      ),
    )

    await assert.rejects(
      () =>
        fetchMoreLikeThis({
          host: 'https://192.168.1.50:8443',
          seedTrackId: 'trk_1',
          libraryId: 'lib_master',
          excludeTrackIds: ['trk_1', 'trk_2'],
        }),
      /Library mismatch/,
    )
  } finally {
    globalThis.fetch = origFetch
  }
})

test('SanctuaryListeningLounge gates More Like This trigger on recommendation pairing without raw cadence-art img src', async () => {
  const store = await createActiveCoreStore()
  const { AudioPlayerProvider } = await import('../context/AudioPlayerContext')
  const { EngineControllerProvider } = await import('../context/EngineControllerContext')
  const { SanctuaryListeningLounge } = await import('../components/AudioPlayer/SanctuaryListeningLounge')

  const unpairedHtml = renderToStaticMarkup(
    createElement(
      AudioPlayerProvider,
      null,
      createElement(
        EngineControllerProvider,
        { storeOverride: store },
        createElement(SanctuaryListeningLounge, {
          isOpen: true,
          onClose: () => {},
        }),
      ),
    ),
  )

  assert.doesNotMatch(unpairedHtml, /More Like This/)
  assert.doesNotMatch(unpairedHtml, /src="cadence-art:\/\//)

  const pairedHtml = renderToStaticMarkup(
    createElement(
      AudioPlayerProvider,
      null,
      createElement(
        EngineControllerProvider,
        { storeOverride: store },
        createElement(SanctuaryListeningLounge, {
          isOpen: true,
          recommendationPaired: true,
          onClose: () => {},
        }),
      ),
    ),
  )

  assert.match(pairedHtml, /More Like This/)
  assert.doesNotMatch(pairedHtml, /src="cadence-art:\/\//)
})

test('SanctuaryMoreLikeThisPanel SSR renders header and Based on subtitle cleanly', async () => {
  const { SanctuaryMoreLikeThisPanel } = await import(
    '../components/AudioPlayer/SanctuaryMoreLikeThisPanel'
  )

  const html = renderToStaticMarkup(
    createElement(SanctuaryMoreLikeThisPanel, {
      seedTrackId: 'trk_1',
      seedTitle: 'Seed Track',
      libraryId: 'lib_master',
      queuedTrackIds: ['trk_1'],
      catalogTracks: [makeTrack('trk_1', 'Seed Track', 'DSD')],
      catalogReleases: [],
      onAddToQueue: () => {},
      onBack: () => {},
      initialHost: 'https://192.168.1.50:8443',
    }),
  )

  assert.match(html, /More Like This/)
  assert.match(html, /Based on Seed Track/)
  assert.match(html, /role="tablist"/)
  assert.match(html, /role="tab"[^>]*aria-selected="true"[^>]*>.*?For You/s)
  assert.match(html, /Artist/)
  assert.match(html, /Composer/)
  assert.doesNotMatch(html, /src="cadence-art:\/\//)
})

function makeRichTrack(overrides: Partial<Track> & { id: string; title: string }): Track {
  return {
    releaseId: 'rel_seed',
    recordingId: `rec_${overrides.id}`,
    trackNumber: 1,
    discNumber: 1,
    artistCredit: 'Test Artist',
    durationSeconds: 240,
    filePath: `/music/${overrides.id}.flac`,
    fileSize: 1000,
    storageMountId: 'mnt_1',
    sidecarStatus: 'synced',
    modifiedTimestamp: '2027-01-01T00:00:00Z',
    checksumValid: true,
    accurateRipConfidence: 0,
    sampleRateStr: '44.1 kHz / 16-bit',
    format: 'FLAC',
    sampleRate: 44100,
    bitDepth: 16,
    credits: [],
    masterReleaseId: `master_${overrides.releaseId ?? 'rel_seed'}`,
    isOnline: true,
    ...overrides,
  }
}

function makeRelease(overrides: Partial<Release> & { id: string; title: string }): Release {
  return {
    masterReleaseId: `master_${overrides.id}`,
    artistCredit: 'Various Artists',
    releaseYear: 2022,
    originalYear: 2022,
    label: '',
    catalogNumber: '',
    mediaFormat: 'FLAC',
    country: '',
    matrixRunout: '',
    artwork: {
      frontCoverUrl: '',
      resolution: '',
      width: 0,
      height: 0,
      dpi: 0,
      colorProfile: '',
      isLowRes: false,
      hasBookletPdf: false,
    },
    variants: [],
    discsCount: 1,
    tracksCount: 1,
    genreTags: [],
    storageMountId: 'mnt_1',
    ...overrides,
  }
}

test('extractSeedTrackArtists splits multi-artist strings and excludes placeholders', () => {
  const track = makeRichTrack({
    id: 't_seed',
    title: 'Alaikadal',
    artistCredit: 'A. R. Rahman, Antara Nandy & Unknown Artist',
    credits: [
      { personId: 'p1', personName: 'A. R. Rahman', role: 'primary_artist' },
      { personId: 'p2', personName: 'Siva Ananth', role: 'featured_artist' },
      { personId: 'p3', personName: 'Various Artists', role: 'primary_artist' },
      { personId: 'p4', personName: 'Ilango Krishnan', role: 'lyricist' },
    ],
  })

  assert.deepEqual(extractSeedTrackArtists(track), [
    'A. R. Rahman',
    'Siva Ananth',
    'Antara Nandy',
  ])

  assert.deepEqual(
    extractSeedTrackArtists(makeRichTrack({ id: 't_empty', title: 'Empty', artistCredit: 'Unknown Artist' })),
    [],
  )
  assert.deepEqual(extractSeedTrackArtists(undefined), [])
})

test('extractSeedComposerOrAlbumArtist prefers composer and falls back to album artist', () => {
  const withComposer = makeRichTrack({
    id: 't1',
    title: 'Song 1',
    composerName: 'A. R. Rahman',
    albumArtist: 'Some Band',
  })
  assert.deepEqual(extractSeedComposerOrAlbumArtist(withComposer), {
    names: ['A. R. Rahman'],
    source: 'composer',
  })

  const withAlbumArtistFallback = makeRichTrack({
    id: 't2',
    title: 'Song 2',
    composerName: '',
    albumArtist: 'Miles Davis',
  })
  assert.deepEqual(extractSeedComposerOrAlbumArtist(withAlbumArtistFallback), {
    names: ['Miles Davis'],
    source: 'album_artist',
  })

  const withReleaseFallback = makeRichTrack({
    id: 't3',
    title: 'Song 3',
    artistCredit: 'Singer X',
    releaseId: 'rel_aa',
  })
  const release = makeRelease({ id: 'rel_aa', title: 'Album AA', artistCredit: 'Pink Floyd' })
  assert.deepEqual(extractSeedComposerOrAlbumArtist(withReleaseFallback, release), {
    names: ['Pink Floyd'],
    source: 'album_artist',
  })

  const withNoComposerOrAlbumArtist = makeRichTrack({
    id: 't4',
    title: 'Song 4',
    composerName: 'Unknown Composer',
    albumArtist: 'Various Artists',
  })
  assert.equal(extractSeedComposerOrAlbumArtist(withNoComposerOrAlbumArtist), null)
})

test('buildLocalMoreLikeThisMatches filters by artist, deduplicates editions preferring DSD, and diversifies albums', () => {
  const seed = makeRichTrack({
    id: 'seed',
    title: 'Alaikadal',
    releaseId: 'rel_ps1',
    artistCredit: 'A. R. Rahman, Antara Nandy',
  })
  const sameAlbum = makeRichTrack({
    id: 'same_album',
    title: 'Ponni Nadhi',
    releaseId: 'rel_ps1',
    artistCredit: 'A. R. Rahman',
  })
  const dupFlac = makeRichTrack({
    id: 'dup_flac',
    title: 'Shared Song',
    releaseId: 'rel_a_flac',
    artistCredit: 'Antara Nandy',
    format: 'FLAC',
    sampleRate: 44100,
  })
  const dupDsd = makeRichTrack({
    id: 'dup_dsd',
    title: 'Shared Song',
    releaseId: 'rel_a_dsd',
    artistCredit: 'Antara Nandy',
    format: 'DSD',
    sampleRate: 2822400,
    bitDepth: 1,
  })
  const albumB1 = makeRichTrack({
    id: 'b1',
    title: 'Track B1',
    releaseId: 'rel_b',
    artistCredit: 'A. R. Rahman',
    format: 'FLAC',
  })
  const albumB2 = makeRichTrack({
    id: 'b2',
    title: 'Track B2',
    releaseId: 'rel_b',
    artistCredit: 'A. R. Rahman',
    format: 'FLAC',
  })
  const albumC = makeRichTrack({
    id: 'c1',
    title: 'Track C1',
    releaseId: 'rel_c',
    artistCredit: 'A. R. Rahman',
    format: 'FLAC',
  })
  const excluded = makeRichTrack({
    id: 'excluded',
    title: 'Excluded Track',
    releaseId: 'rel_d',
    artistCredit: 'A. R. Rahman',
  })
  const unrelated = makeRichTrack({
    id: 'other',
    title: 'Unrelated',
    releaseId: 'rel_e',
    artistCredit: 'Ilaiyaraaja',
  })

  const releases = [
    makeRelease({ id: 'rel_ps1', title: 'Ponniyin Selvan Part - 1 (Original Motion Picture Soundtrack)' }),
    makeRelease({ id: 'rel_a_flac', title: 'Album A [FLAC]' }),
    makeRelease({ id: 'rel_a_dsd', title: 'Album A [DSD]' }),
    makeRelease({ id: 'rel_b', title: 'Album B' }),
    makeRelease({ id: 'rel_c', title: 'Album C' }),
    makeRelease({ id: 'rel_d', title: 'Album D' }),
    makeRelease({ id: 'rel_e', title: 'Album E' }),
  ]

  const res = buildLocalMoreLikeThisMatches({
    tab: 'artist',
    seedTrack: seed,
    seedRelease: releases[0],
    catalogTracks: [seed, sameAlbum, dupFlac, dupDsd, albumB1, albumB2, albumC, excluded, unrelated],
    catalogReleases: releases,
    excludeTrackIds: ['excluded'],
    limit: 5,
  })

  assert.equal(res.ranking_source, 'local_artist_filter')
  const ids = res.results.map((r) => r.id)
  assert.ok(!ids.includes('seed'))
  assert.ok(!ids.includes('excluded'))
  assert.ok(!ids.includes('other'))
  assert.ok(!ids.includes('dup_flac'), 'FLAC duplicate should yield to DSD edition')
  assert.equal(ids[0], 'dup_dsd', 'DSD edition should be selected and prioritized')
  // Album B1 and C1 should appear before deferred B2, and same_album should be last
  assert.equal(ids.indexOf('b2') > ids.indexOf('c1'), true)
  assert.equal(ids[ids.length - 1], 'same_album')
})

test('buildLocalMoreLikeThisMatches filters by composer and falls back to album artist', () => {
  const seed = makeRichTrack({
    id: 'seed_c',
    title: 'Alaikadal',
    releaseId: 'rel_1',
    composerName: 'A. R. Rahman',
  })
  const sameComposer = makeRichTrack({
    id: 'comp_1',
    title: 'Roja Jaaneman',
    releaseId: 'rel_2',
    composerName: 'AR Rahman',
  })
  const diffComposer = makeRichTrack({
    id: 'comp_2',
    title: 'Other Song',
    releaseId: 'rel_3',
    composerName: 'Ilaiyaraaja',
  })
  const releases = [
    makeRelease({ id: 'rel_1', title: 'PS-1' }),
    makeRelease({ id: 'rel_2', title: 'Roja' }),
    makeRelease({ id: 'rel_3', title: 'Thalapathi' }),
  ]

  const composerRes = buildLocalMoreLikeThisMatches({
    tab: 'composer',
    seedTrack: seed,
    seedRelease: releases[0],
    catalogTracks: [seed, sameComposer, diffComposer],
    catalogReleases: releases,
    excludeTrackIds: [],
    limit: 5,
  })
  assert.deepEqual(composerRes.results.map((r) => r.id), ['comp_1'])
  assert.deepEqual(composerRes.results[0]?.reasons, ['Same composer'])

  // Album artist fallback when composer is absent
  const aaSeed = makeRichTrack({
    id: 'aa_seed',
    title: 'Time',
    releaseId: 'rel_dsotm',
    artistCredit: 'Pink Floyd',
    albumArtist: 'Pink Floyd',
  })
  const aaMatch = makeRichTrack({
    id: 'aa_match',
    title: 'Wish You Were Here',
    releaseId: 'rel_wywh',
    artistCredit: 'Pink Floyd',
    albumArtist: 'Pink Floyd',
  })
  const aaReleases = [
    makeRelease({ id: 'rel_dsotm', title: 'Dark Side of the Moon', artistCredit: 'Pink Floyd' }),
    makeRelease({ id: 'rel_wywh', title: 'Wish You Were Here', artistCredit: 'Pink Floyd' }),
  ]
  const aaRes = buildLocalMoreLikeThisMatches({
    tab: 'composer',
    seedTrack: aaSeed,
    seedRelease: aaReleases[0],
    catalogTracks: [aaSeed, aaMatch],
    catalogReleases: aaReleases,
    excludeTrackIds: [],
    limit: 5,
  })
  assert.deepEqual(aaRes.results.map((r) => r.id), ['aa_match'])
  assert.deepEqual(aaRes.results[0]?.reasons, ['Same album artist'])
})

test('SanctuaryMoreLikeThisPanel SSR renders Artist and Composer tabs with immediate local results', async () => {
  const { SanctuaryMoreLikeThisPanel } = await import(
    '../components/AudioPlayer/SanctuaryMoreLikeThisPanel'
  )

  const seed = makeRichTrack({
    id: 'trk_seed',
    title: 'Alaikadal',
    releaseId: 'rel_ps1',
    artistCredit: 'Antara Nandy',
    composerName: 'A. R. Rahman',
  })
  const artistMatch = makeRichTrack({
    id: 'trk_artist',
    title: 'Artist Match Song',
    releaseId: 'rel_a2',
    artistCredit: 'Antara Nandy',
    composerName: 'Other Composer',
  })
  const composerMatch = makeRichTrack({
    id: 'trk_comp',
    title: 'Composer Match Song',
    releaseId: 'rel_c2',
    artistCredit: 'Other Singer',
    composerName: 'A. R. Rahman',
  })
  const releases = [
    makeRelease({ id: 'rel_ps1', title: 'PS-1' }),
    makeRelease({ id: 'rel_a2', title: 'Album A2' }),
    makeRelease({ id: 'rel_c2', title: 'Album C2' }),
  ]

  const artistHtml = renderToStaticMarkup(
    createElement(SanctuaryMoreLikeThisPanel, {
      seedTrackId: 'trk_seed',
      seedTitle: 'Alaikadal',
      libraryId: 'lib_master',
      queuedTrackIds: ['trk_seed'],
      catalogTracks: [seed, artistMatch, composerMatch],
      catalogReleases: releases,
      onAddToQueue: () => {},
      onBack: () => {},
      initialHost: 'https://192.168.1.50:8443',
      initialTab: 'artist',
    }),
  )
  assert.match(artistHtml, /role="tab"[^>]*aria-selected="true"[^>]*>.*?Artist/s)
  assert.match(artistHtml, /Artist Match Song/)
  assert.doesNotMatch(artistHtml, /Composer Match Song/)
  assert.doesNotMatch(artistHtml, /aria-busy="true"/)

  const composerHtml = renderToStaticMarkup(
    createElement(SanctuaryMoreLikeThisPanel, {
      seedTrackId: 'trk_seed',
      seedTitle: 'Alaikadal',
      libraryId: 'lib_master',
      queuedTrackIds: ['trk_seed'],
      catalogTracks: [seed, artistMatch, composerMatch],
      catalogReleases: releases,
      onAddToQueue: () => {},
      onBack: () => {},
      initialHost: 'https://192.168.1.50:8443',
      initialTab: 'composer',
    }),
  )
  assert.match(composerHtml, /role="tab"[^>]*aria-selected="true"[^>]*>.*?Composer/s)
  assert.match(composerHtml, /Composer Match Song/)
  assert.doesNotMatch(composerHtml, /Artist Match Song/)
  assert.doesNotMatch(composerHtml, /aria-busy="true"/)
  // Artist tab shows matched artist rather than composer; Composer tab shows composer
  assert.match(artistHtml, /Antara Nandy/)
  assert.doesNotMatch(artistHtml, /Other Composer/)
  assert.match(composerHtml, /A\. R\. Rahman/)
  // Roving tabindex on tablist
  assert.match(artistHtml, /aria-selected="true"[^>]*tabindex="0"/)
  assert.match(artistHtml, /aria-selected="false"[^>]*tabindex="-1"/)
})

test('buildLocalMoreLikeThisMatches normalizes punctuation variants and puts matched artist first', () => {
  const seed = makeRichTrack({
    id: 'seed_punc',
    title: 'Seed Song',
    releaseId: 'rel_p1',
    artistCredit: 'K.S. Chithra',
  })
  const match = makeRichTrack({
    id: 'cand_punc',
    title: 'Variant Song',
    releaseId: 'rel_p2',
    artistCredit: 'Other Lead, K. S. Chithra',
    composerName: 'Ilaiyaraaja',
  })
  const releases = [
    makeRelease({ id: 'rel_p1', title: 'Album P1' }),
    makeRelease({ id: 'rel_p2', title: 'Album P2' }),
  ]

  const res = buildLocalMoreLikeThisMatches({
    tab: 'artist',
    seedTrack: seed,
    seedRelease: releases[0],
    catalogTracks: [seed, match],
    catalogReleases: releases,
    excludeTrackIds: [],
    limit: 5,
  })
  assert.deepEqual(res.results.map((r) => r.id), ['cand_punc'])
  assert.equal(res.results[0]?.singers?.[0], 'K. S. Chithra')
})

test('buildLocalMoreLikeThisMatches uses seed-salted ordering instead of pure A-Z', () => {
  const pool = Array.from({ length: 12 }, (_, idx) =>
    makeRichTrack({
      id: `trk_${String(idx).padStart(2, '0')}`,
      title: `${String.fromCharCode(65 + idx)} Song`,
      releaseId: `rel_${idx}`,
      composerName: 'A. R. Rahman',
      format: 'DSD',
      sampleRate: 2822400,
      bitDepth: 1,
    }),
  )
  const releases = pool.map((t) => makeRelease({ id: t.releaseId, title: `Album ${t.id}` }))

  const fromSeedA = buildLocalMoreLikeThisMatches({
    tab: 'composer',
    seedTrack: pool[0],
    seedRelease: releases[0],
    catalogTracks: pool,
    catalogReleases: releases,
    excludeTrackIds: [],
    limit: 5,
  })
  const fromSeedB = buildLocalMoreLikeThisMatches({
    tab: 'composer',
    seedTrack: pool[1],
    seedRelease: releases[1],
    catalogTracks: pool,
    catalogReleases: releases,
    excludeTrackIds: [],
    limit: 5,
  })

  assert.notDeepEqual(
    fromSeedA.results.map((r) => r.id),
    fromSeedB.results.map((r) => r.id),
  )
})

test('SanctuaryMoreLikeThisPanel SSR truncates long soundtrack album separately from credit', async () => {
  const { SanctuaryMoreLikeThisPanel } = await import(
    '../components/AudioPlayer/SanctuaryMoreLikeThisPanel'
  )

  const seed = makeRichTrack({
    id: 'trk_ps1',
    title: 'Chola Chola (From "Ponniyin Selvan Part - 1")',
    releaseId: 'rel_ps1',
    artistCredit: 'A. R. Rahman',
    composerName: 'A. R. Rahman',
  })
  const longRow = makeRichTrack({
    id: 'trk_ps2',
    title: 'Aazhi Mazhai Kanna',
    releaseId: 'rel_ps2',
    artistCredit: 'A. R. Rahman',
    composerName: 'A. R. Rahman',
    format: 'DSD',
    sampleRate: 11289600,
    bitDepth: 1,
  })
  const releases = [
    makeRelease({ id: 'rel_ps1', title: 'Ponniyin Selvan Part - 1 (Original Motion Picture Soundtrack)' }),
    makeRelease({ id: 'rel_ps2', title: 'Ponniyin Selvan Part - 2 (Original Motion Picture Soundtrack)' }),
  ]

  const html = renderToStaticMarkup(
    createElement(SanctuaryMoreLikeThisPanel, {
      seedTrackId: 'trk_ps1',
      seedTitle: seed.title,
      libraryId: 'lib_master',
      queuedTrackIds: ['trk_ps1'],
      catalogTracks: [seed, longRow],
      catalogReleases: releases,
      onAddToQueue: () => {},
      onBack: () => {},
      initialHost: 'https://192.168.1.50:8443',
      initialTab: 'composer',
    }),
  )

  assert.match(html, /class="min-w-0 truncate">Ponniyin Selvan Part - 2 \(Original Motion Picture Soundtrack\)<\/span>/)
  assert.match(html, /class="shrink-0 max-w-\[48%\] truncate">A\. R\. Rahman<\/span>/)
  assert.match(html, /title="Ponniyin Selvan Part - 2 \(Original Motion Picture Soundtrack\) · A\. R\. Rahman"/)
})

test('orderArtistsForPicker puts non-composer singers ahead of the composer', () => {
  const ordered = orderArtistsForPicker(
    ['A. R. Rahman', 'Ilango Krishnan', 'Sathya Prakash', 'V.M. Mahalingam'],
    { names: ['A. R. Rahman'], source: 'composer' },
  )
  assert.deepEqual(ordered, [
    'Ilango Krishnan',
    'Sathya Prakash',
    'V.M. Mahalingam',
    'A. R. Rahman',
  ])

  const unchanged = orderArtistsForPicker(
    ['Pink Floyd', 'David Gilmour'],
    { names: ['Pink Floyd'], source: 'album_artist' },
  )
  assert.deepEqual(unchanged, ['Pink Floyd', 'David Gilmour'])
})

test('buildLocalMoreLikeThisMatches scopes strictly to selectedArtist', () => {
  const seed = makeRichTrack({
    id: 'chola',
    title: 'Chola Chola',
    releaseId: 'rel_ps1',
    artistCredit: 'A. R. Rahman, Sathya Prakash, V.M. Mahalingam',
    composerName: 'A. R. Rahman',
  })
  const raathu = makeRichTrack({
    id: 'raathu',
    title: 'Raathu Raasan',
    releaseId: 'rel_karrupu',
    artistCredit: 'Sai Abhyankkar, V.M. Mahalingam, Paal Dabba',
    composerName: 'Sai Abhyankkar',
  })
  const sathyaTrack = makeRichTrack({
    id: 'sathya_song',
    title: 'Sathya Solo',
    releaseId: 'rel_other',
    artistCredit: 'Sathya Prakash',
    composerName: 'Other Composer',
  })
  const releases = [
    makeRelease({ id: 'rel_ps1', title: 'Ponniyin Selvan Part - 1' }),
    makeRelease({ id: 'rel_karrupu', title: 'Karrupu' }),
    makeRelease({ id: 'rel_other', title: 'Other Album' }),
  ]

  const byMahalingam = buildLocalMoreLikeThisMatches({
    tab: 'artist',
    seedTrack: seed,
    seedRelease: releases[0],
    catalogTracks: [seed, raathu, sathyaTrack],
    catalogReleases: releases,
    excludeTrackIds: [],
    selectedArtist: 'V.M. Mahalingam',
    limit: 5,
  })
  assert.deepEqual(byMahalingam.results.map((r) => r.id), ['raathu'])

  const bySathya = buildLocalMoreLikeThisMatches({
    tab: 'artist',
    seedTrack: seed,
    seedRelease: releases[0],
    catalogTracks: [seed, raathu, sathyaTrack],
    catalogReleases: releases,
    excludeTrackIds: [],
    selectedArtist: 'Sathya Prakash',
    limit: 5,
  })
  assert.deepEqual(bySathya.results.map((r) => r.id), ['sathya_song'])
})

test('SanctuaryMoreLikeThisPanel SSR renders Pick artist pills for multi-artist seeds and omits for single-artist', async () => {
  const { SanctuaryMoreLikeThisPanel } = await import(
    '../components/AudioPlayer/SanctuaryMoreLikeThisPanel'
  )

  const multiSeed = makeRichTrack({
    id: 'chola_seed',
    title: 'Chola Chola',
    releaseId: 'rel_ps1',
    artistCredit: 'A. R. Rahman, Sathya Prakash, V.M. Mahalingam',
    composerName: 'A. R. Rahman',
  })
  const raathu = makeRichTrack({
    id: 'raathu_row',
    title: 'Raathu Raasan',
    releaseId: 'rel_karrupu',
    artistCredit: 'Sai Abhyankkar, V.M. Mahalingam, Paal Dabba',
    composerName: 'Sai Abhyankkar',
  })
  const sathyaTrack = makeRichTrack({
    id: 'sathya_row',
    title: 'Sathya Solo',
    releaseId: 'rel_sathya',
    artistCredit: 'Sathya Prakash',
    composerName: 'Other Composer',
  })
  const singleSeed = makeRichTrack({
    id: 'single_seed',
    title: 'Solo Track',
    releaseId: 'rel_solo',
    artistCredit: 'Sathya Prakash',
    composerName: 'Other Composer',
  })
  const releases = [
    makeRelease({ id: 'rel_ps1', title: 'PS-1' }),
    makeRelease({ id: 'rel_karrupu', title: 'Karrupu' }),
    makeRelease({ id: 'rel_sathya', title: 'Sathya Album' }),
    makeRelease({ id: 'rel_solo', title: 'Solo Album' }),
  ]

  // Default selects first non-composer singer (Sathya Prakash), excluding Raathu Raasan
  const defaultHtml = renderToStaticMarkup(
    createElement(SanctuaryMoreLikeThisPanel, {
      seedTrackId: 'chola_seed',
      seedTitle: 'Chola Chola',
      libraryId: 'lib_master',
      queuedTrackIds: ['chola_seed'],
      catalogTracks: [multiSeed, raathu, sathyaTrack],
      catalogReleases: releases,
      onAddToQueue: () => {},
      onBack: () => {},
      initialHost: 'https://192.168.1.50:8443',
      initialTab: 'artist',
    }),
  )
  assert.match(defaultHtml, /role="radiogroup"/)
  assert.match(defaultHtml, /Pick:/)
  assert.match(defaultHtml, /role="radio"[^>]*aria-checked="true"[^>]*>.*?Sathya Prakash/s)
  assert.match(defaultHtml, /role="radio"[^>]*aria-checked="false"[^>]*>.*?V\.M\. Mahalingam/s)
  assert.match(defaultHtml, /role="radio"[^>]*aria-checked="false"[^>]*>.*?A\. R\. Rahman/s)
  assert.match(defaultHtml, /Sathya Solo/)
  assert.doesNotMatch(defaultHtml, /Raathu Raasan/)

  // Picking V.M. Mahalingam flips aria-checked and shows Raathu Raasan only
  const mahalingamHtml = renderToStaticMarkup(
    createElement(SanctuaryMoreLikeThisPanel, {
      seedTrackId: 'chola_seed',
      seedTitle: 'Chola Chola',
      libraryId: 'lib_master',
      queuedTrackIds: ['chola_seed'],
      catalogTracks: [multiSeed, raathu, sathyaTrack],
      catalogReleases: releases,
      onAddToQueue: () => {},
      onBack: () => {},
      initialHost: 'https://192.168.1.50:8443',
      initialTab: 'artist',
      initialSelectedArtist: 'V.M. Mahalingam',
    }),
  )
  assert.match(mahalingamHtml, /role="radio"[^>]*aria-checked="true"[^>]*>.*?V\.M\. Mahalingam/s)
  assert.match(mahalingamHtml, /Raathu Raasan/)
  assert.doesNotMatch(mahalingamHtml, /Sathya Solo/)

  // Single-artist seed omits the Pick: row
  const singleHtml = renderToStaticMarkup(
    createElement(SanctuaryMoreLikeThisPanel, {
      seedTrackId: 'single_seed',
      seedTitle: 'Solo Track',
      libraryId: 'lib_master',
      queuedTrackIds: ['single_seed'],
      catalogTracks: [singleSeed, sathyaTrack],
      catalogReleases: releases,
      onAddToQueue: () => {},
      onBack: () => {},
      initialHost: 'https://192.168.1.50:8443',
      initialTab: 'artist',
    }),
  )
  assert.doesNotMatch(singleHtml, /role="radiogroup"/)
  assert.doesNotMatch(singleHtml, /Pick:/)
})

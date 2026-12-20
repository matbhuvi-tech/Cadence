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
import type { Track } from '../core/types'
import type { AuthenticatedCoreChannel } from '../services/engineService'
import {
  buildSimilarExcludeIds,
  fetchMoreLikeThis,
  isSimilarTrackDsd,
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
  assert.doesNotMatch(html, /src="cadence-art:\/\//)
})

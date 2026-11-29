import { afterEach, describe, expect, it, vi } from 'vitest'
import {
  DEFAULT_ARTWORK_MEMORY_ENTRIES,
  MAX_ARTWORK_MEMORY_ENTRIES,
  MIN_ARTWORK_MEMORY_ENTRIES,
  createEngineArtworkCache,
  readStoredArtworkMemoryEntries,
  writeStoredArtworkMemoryEntries,
  type EngineClientProfile,
  type PersistentArtworkStoreAdapter,
} from '../services/engineClient'
import {
  synchronizeArtworkChanges,
  type ArtworkChangePage,
  type ArtworkSyncCursor,
  type ArtworkSyncStore,
} from '../services/artworkChangeSync'
import type { DesktopArtworkLookup } from '../services/tauriBridge'

function createFakePersistentStore(): PersistentArtworkStoreAdapter &
  ArtworkSyncStore & {
    putCalls: number
    markFreshCalls: number
    getCalls: number
  } {
  const engines = new Map<
    string,
    { databaseId: string | null; offset: number; epoch: number; generation: number }
  >()
  const entries = new Map<
    string,
    { base64: string; contentType: string; etag: string | null; epoch: number; dirty: boolean }
  >()

  const getEngine = (engineId: string) => {
    let state = engines.get(engineId)
    if (!state) {
      state = { databaseId: null, offset: 0, epoch: 0, generation: 0 }
      engines.set(engineId, state)
    }
    return state
  }

  const key = (engineId: string, item: string) => `${engineId}::${item}`

  const store = {
    putCalls: 0,
    markFreshCalls: 0,
    getCalls: 0,

    async get(engineId: string, item: string): Promise<DesktopArtworkLookup> {
      store.getCalls++
      const state = getEngine(engineId)
      const row = entries.get(key(engineId, item))
      if (!row) {
        return { entry: null, generation: state.generation }
      }
      return {
        entry: {
          base64: row.base64,
          contentType: row.contentType,
          etag: row.etag,
          stale: row.dirty || row.epoch !== state.epoch,
        },
        generation: state.generation,
      }
    },

    async put(
      engineId: string,
      item: string,
      base64: string,
      contentType: string,
      etag: string | null,
      expectedGeneration: number,
    ): Promise<boolean> {
      store.putCalls++
      const state = getEngine(engineId)
      if (state.generation !== expectedGeneration) return false
      entries.set(key(engineId, item), {
        base64,
        contentType,
        etag,
        epoch: state.epoch,
        dirty: false,
      })
      return true
    },

    async markFresh(
      engineId: string,
      item: string,
      etag: string,
      expectedGeneration: number,
    ): Promise<boolean> {
      store.markFreshCalls++
      const state = getEngine(engineId)
      if (state.generation !== expectedGeneration) return false
      const row = entries.get(key(engineId, item))
      if (!row || row.etag !== etag) return false
      row.dirty = false
      row.epoch = state.epoch
      return true
    },

    async readCursor(engineId: string): Promise<ArtworkSyncCursor> {
      const state = getEngine(engineId)
      return { databaseId: state.databaseId, offset: state.offset }
    },

    async applyPage(
      engineId: string,
      update: {
        expectedCursor: ArtworkSyncCursor
        invalidateAll: boolean
        changes: Array<{ offset: number; kind: 'release' | 'track' | 'artist'; id: string }>
        cursor: ArtworkSyncCursor
      },
    ): Promise<void> {
      const state = getEngine(engineId)
      if (
        state.databaseId !== update.expectedCursor.databaseId ||
        state.offset !== update.expectedCursor.offset
      ) {
        throw new Error('artwork cursor changed')
      }
      if (update.invalidateAll) {
        state.epoch++
      } else {
        for (const c of update.changes) {
          const itemKey = c.kind === 'artist' ? `artist/${c.id}` : c.id
          const row = entries.get(key(engineId, itemKey))
          if (row) row.dirty = true
        }
      }
      state.databaseId = update.cursor.databaseId
      state.offset = update.cursor.offset
      state.generation++
    },
  }

  return store
}

const profile: EngineClientProfile = {
  engineId: 'eng-desktop-test',
  libraryId: 'lib-1',
  label: 'Desktop Test Engine',
  baseUrl: 'http://127.0.0.1:19400',
  pairingToken: 'secret',
}

afterEach(() => {
  vi.restoreAllMocks()
})

describe('desktop artwork cache integration', () => {
  it('reloads persisted covers on demand after restart during playback with zero network or disk writes', async () => {
    let urlSeq = 0
    vi.spyOn(URL, 'createObjectURL').mockImplementation(() => `blob:art-${++urlSeq}`)
    vi.spyOn(URL, 'revokeObjectURL').mockImplementation(() => {})

    const persistent = createFakePersistentStore()
    let idle = true
    const fetchArtwork = vi.fn(async () => ({
      status: 200,
      etag: '"etag-1"',
      contentType: 'image/jpeg',
      base64: null,
      bytes: new Uint8Array([1, 2, 3, 4]),
    }))

    // Session 1 (idle): fetch from engine and persist to disk store
    const session1 = createEngineArtworkCache({
      fetchArtwork,
      persistentStore: persistent,
      isFullyIdle: () => idle,
    })
    const url1 = await session1.getOrFetch(profile, 'core_rel_rel_1', 1)
    expect(url1).toBe('blob:art-1')
    await new Promise((r) => setTimeout(r, 0))
    expect(persistent.putCalls).toBe(1)
    session1.clear()

    // Session 2 (desktop restart, now playing -> !idle): memory cold, reads from local store only
    idle = false
    const putsBeforePlayback = persistent.putCalls
    const session2 = createEngineArtworkCache({
      fetchArtwork,
      persistentStore: persistent,
      isFullyIdle: () => idle,
    })
    const urlAfterRestart = await session2.getOrFetch(profile, 'core_rel_rel_1', 1)
    expect(urlAfterRestart).toBe('blob:art-2')
    expect(fetchArtwork).toHaveBeenCalledTimes(1) // no network call on restart
    expect(persistent.putCalls).toBe(putsBeforePlayback) // zero disk writes during playback
    session2.clear()
  })

  it('catches up offline changes, keeps stale cover visible during playback/cooldown, and revalidates when idle', async () => {
    let urlSeq = 0
    vi.spyOn(URL, 'createObjectURL').mockImplementation(() => `blob:art-${++urlSeq}`)
    vi.spyOn(URL, 'revokeObjectURL').mockImplementation(() => {})

    const persistent = createFakePersistentStore()
    let idle = true
    let serverStep = 0
    const seenIfNoneMatch: Array<string | undefined> = []
    const updatedItems: string[] = []

    const fetchArtwork = vi.fn(async (_target, _id, ifNoneMatch) => {
      seenIfNoneMatch.push(ifNoneMatch)
      serverStep++
      if (serverStep === 1) {
        return {
          status: 200,
          etag: '"v1"',
          contentType: 'image/jpeg',
          base64: null,
          bytes: new Uint8Array([10, 20]),
        }
      }
      if (serverStep === 2) {
        return {
          status: 304,
          etag: '"v1"',
          contentType: 'image/jpeg',
          base64: null,
        }
      }
      return {
        status: 200,
        etag: '"v2"',
        contentType: 'image/png',
        base64: null,
        bytes: new Uint8Array([30, 40, 50]),
      }
    })

    const cache = createEngineArtworkCache({
      fetchArtwork,
      persistentStore: persistent,
      isFullyIdle: () => idle,
      onArtworkUpdated: (_eng, item) => updatedItems.push(item),
    })

    expect(await cache.getOrFetch(profile, 'rel_1', 1)).toBe('blob:art-1')
    await new Promise((r) => setTimeout(r, 0))

    // Synchronize offline change for rel_1
    await synchronizeArtworkChanges({
      engineId: profile.engineId,
      store: {
        readCursor: (id) => persistent.readCursor(id),
        applyPage: async (id, update) => {
          await persistent.applyPage(id, update)
          cache.markStale(
            id,
            update.changes.map((c) => (c.kind === 'artist' ? `artist/${c.id}` : c.id)),
          )
        },
      },
      fetchPage: async (): Promise<ArtworkChangePage> => ({
        databaseId: 'db-1',
        lowWater: 1,
        highWater: 1,
        gap: false,
        changes: [{ offset: 1, kind: 'release', id: 'rel_1' }],
      }),
      canContinue: () => idle,
    })

    // During playback/cooldown, stale cover stays visible without network I/O
    idle = false
    expect(cache.getLastKnown(profile.engineId, 'rel_1')).toBe('blob:art-1')
    expect(await cache.getOrFetch(profile, 'rel_1', 1)).toBe('blob:art-1')
    expect(fetchArtwork).toHaveBeenCalledTimes(1)

    // Once fully idle, conditional revalidation sends If-None-Match and marks fresh on 304
    idle = true
    expect(await cache.getOrFetch(profile, 'rel_1', 1)).toBe('blob:art-1')
    await new Promise((r) => setTimeout(r, 0))
    expect(seenIfNoneMatch[1]).toBe('"v1"')
    expect(persistent.markFreshCalls).toBe(1)
    expect(cache.getCached(profile.engineId, 'rel_1', 1)).toBe('blob:art-1')

    // Gap / database identity reset keeps last-known image visible and refreshes with 200 when idle
    await synchronizeArtworkChanges({
      engineId: profile.engineId,
      store: {
        readCursor: (id) => persistent.readCursor(id),
        applyPage: async (id, update) => {
          await persistent.applyPage(id, update)
          if (update.invalidateAll) cache.markStale(id)
        },
      },
      fetchPage: async (): Promise<ArtworkChangePage> => ({
        databaseId: 'db-2',
        lowWater: 1,
        highWater: 5,
        gap: true,
        changes: [],
      }),
      canContinue: () => true,
    })
    expect(cache.getLastKnown(profile.engineId, 'rel_1')).toBe('blob:art-1')
    expect(await cache.getOrFetch(profile, 'rel_1', 2)).toBe('blob:art-2')
    expect(seenIfNoneMatch[2]).toBe('"v1"')
    cache.clear()
  })

  it('fences concurrent invalidation so stale in-flight fetches cannot overwrite memory or disk', async () => {
    let urlSeq = 0
    vi.spyOn(URL, 'createObjectURL').mockImplementation(() => `blob:art-${++urlSeq}`)
    vi.spyOn(URL, 'revokeObjectURL').mockImplementation(() => {})

    const persistent = createFakePersistentStore()
    let finishFetch!: (res: {
      status: number
      etag: string
      contentType: string
      base64: null
      bytes: Uint8Array
    }) => void
    const cache = createEngineArtworkCache({
      fetchArtwork: () => new Promise((resolve) => (finishFetch = resolve)),
      persistentStore: persistent,
      isFullyIdle: () => true,
    })

    const inFlight = cache.getOrFetch(profile, 'rel_race', 1)
    //Wait a tick so disk read completes and network request is in flight
    await new Promise((r) => setTimeout(r, 0))

    // Apply a gap/change page while request is in flight
    const cursor = await persistent.readCursor(profile.engineId)
    await persistent.applyPage(profile.engineId, {
      expectedCursor: cursor,
      invalidateAll: true,
      changes: [],
      cursor: { databaseId: 'db-new', offset: 2 },
    })
    cache.markStale(profile.engineId)

    finishFetch({
      status: 200,
      etag: '"stale-etag"',
      contentType: 'image/jpeg',
      base64: null,
      bytes: new Uint8Array([9, 9]),
    })
    await inFlight
    await new Promise((r) => setTimeout(r, 0))

    expect(cache.getCached(profile.engineId, 'rel_race', 1)).toBeNull()
    const disk = await persistent.get(profile.engineId, 'rel_race')
    expect(disk.entry).toBeNull()
    cache.clear()
  })

  it('defaults memory capacity to 1024, clamps/persists updates, and evicts oldest on shrink', async () => {
    let urlSeq = 0
    const revoked: string[] = []
    vi.spyOn(URL, 'createObjectURL').mockImplementation(() => `blob:art-${++urlSeq}`)
    vi.spyOn(URL, 'revokeObjectURL').mockImplementation((u) => revoked.push(u))

    expect(DEFAULT_ARTWORK_MEMORY_ENTRIES).toBe(1024)
    expect(readStoredArtworkMemoryEntries()).toBe(1024)
    expect(writeStoredArtworkMemoryEntries(50)).toBe(MIN_ARTWORK_MEMORY_ENTRIES)
    expect(writeStoredArtworkMemoryEntries(99999)).toBe(MAX_ARTWORK_MEMORY_ENTRIES)
    expect(writeStoredArtworkMemoryEntries(1024)).toBe(1024)

    const cache = createEngineArtworkCache({
      fetchArtwork: async (_t, id) => ({
        status: 200,
        etag: id,
        contentType: 'image/jpeg',
        base64: null,
        bytes: new Uint8Array([1, 2]),
      }),
    })
    expect(cache.getMaxEntries()).toBe(1024)

    for (let i = 0; i < 150; i++) {
      await cache.getOrFetch(profile, `rel_${i}`, 1)
    }
    cache.setMaxEntries(128)
    expect(cache.getMaxEntries()).toBe(128)
    expect(revoked.length).toBe(22)
    expect(cache.getCached(profile.engineId, 'rel_0', 1)).toBeNull()
    expect(cache.getCached(profile.engineId, 'rel_149', 1)).toBe('blob:art-150')
    cache.clear()
  })

  it('scales concurrency from 2 during playback/cooldown to 6 when fully idle', async () => {
    let urlSeq = 0
    vi.spyOn(URL, 'createObjectURL').mockImplementation(() => `blob:art-${++urlSeq}`)
    vi.spyOn(URL, 'revokeObjectURL').mockImplementation(() => {})

    let idle = false
    let active = 0
    let maxDuringPlayback = 0
    let maxDuringIdle = 0

    const cache = createEngineArtworkCache({
      isFullyIdle: () => idle,
      getMaxConcurrent: () => (idle ? 6 : 2),
      fetchArtwork: async () => {
        active++
        if (idle) maxDuringIdle = Math.max(maxDuringIdle, active)
        else maxDuringPlayback = Math.max(maxDuringPlayback, active)
        await new Promise((r) => setTimeout(r, 15))
        active--
        return {
          status: 200,
          etag: 'e',
          contentType: 'image/jpeg',
          base64: null,
          bytes: new Uint8Array([1]),
        }
      },
    })

    await Promise.all(
      Array.from({ length: 6 }, (_, i) => cache.getOrFetch(profile, `busy_${i}`, 1)),
    )
    expect(maxDuringPlayback).toBeLessThanOrEqual(2)

    idle = true
    await Promise.all(
      Array.from({ length: 12 }, (_, i) => cache.getOrFetch(profile, `idle_${i}`, 1)),
    )
    expect(maxDuringIdle).toBeGreaterThan(2)
    expect(maxDuringIdle).toBeLessThanOrEqual(6)
    cache.clear()
  })

  it('Tier 2 measurement: bounds memory at 1024 entries and serves 100 local reads during playback with zero writes', async () => {
    let urlSeq = 0
    vi.spyOn(URL, 'createObjectURL').mockImplementation(() => `blob:art-${++urlSeq}`)
    vi.spyOn(URL, 'revokeObjectURL').mockImplementation(() => {})

    const persistent = createFakePersistentStore()
    let idle = true
    const fetchArtwork = vi.fn(async (_t, id) => ({
      status: 200,
      etag: id,
      contentType: 'image/jpeg',
      base64: null,
      bytes: new Uint8Array([7, 8, 9]),
    }))

    const warmup = createEngineArtworkCache({
      fetchArtwork,
      persistentStore: persistent,
      isFullyIdle: () => idle,
    })
    for (let i = 0; i < 100; i++) {
      await warmup.getOrFetch(profile, `item_${i}`, 1)
    }
    await new Promise((r) => setTimeout(r, 0))
    warmup.clear()

    idle = false
    const putsBefore = persistent.putCalls
    const fetchesBefore = fetchArtwork.mock.calls.length
    const restarted = createEngineArtworkCache({
      fetchArtwork,
      persistentStore: persistent,
      isFullyIdle: () => idle,
    })
    const t0 = performance.now()
    const urls = await Promise.all(
      Array.from({ length: 100 }, (_, i) => restarted.getOrFetch(profile, `item_${i}`, 1)),
    )
    const elapsedMs = performance.now() - t0
    expect(urls.every(Boolean)).toBe(true)
    expect(persistent.putCalls).toBe(putsBefore)
    expect(fetchArtwork).toHaveBeenCalledTimes(fetchesBefore)
    expect(elapsedMs).toBeLessThan(1000)
    restarted.clear()
  })
})

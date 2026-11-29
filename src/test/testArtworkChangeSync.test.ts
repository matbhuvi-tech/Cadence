import { describe, expect, it, vi } from 'vitest'
import { synchronizeArtworkChanges, type ArtworkSyncStore, type ArtworkChangePage } from '../services/artworkChangeSync'

const page = (overrides: Partial<ArtworkChangePage> = {}): ArtworkChangePage => ({
  databaseId: 'db', lowWater: 1, highWater: 0, gap: false, changes: [], ...overrides,
})

describe('artwork change synchronization', () => {
  it('applies bounded pages and advances the cursor only with each persisted page', async () => {
    let cursor = { databaseId: 'db' as string | null, offset: 0 }
    const applied: number[] = []
    const store: ArtworkSyncStore = {
      readCursor: async () => cursor,
      applyPage: async (_engine, update) => { applied.push(...update.changes.map(c => c.offset)); cursor = update.cursor },
    }
    const fetchPage = vi.fn(async (input: { after: number }) => input.after === 0
      ? page({ highWater: 3, changes: [{ offset: 1, kind: 'release', id: 'r' }, { offset: 2, kind: 'track', id: 't' }] })
      : page({ highWater: 4, changes: [{ offset: 3, kind: 'artist', id: 'a' }, { offset: 4, kind: 'release', id: 'new' }] }))
    await synchronizeArtworkChanges({ engineId: 'e', store, fetchPage, canContinue: () => true })
    expect(applied).toEqual([1, 2, 3])
    expect(cursor.offset).toBe(3)
    expect(fetchPage).toHaveBeenCalledTimes(2)
  })

  it('marks all cached artwork stale on a gap and persists the replacement identity and high water together', async () => {
    const applyPage = vi.fn(async () => {})
    const store: ArtworkSyncStore = { readCursor: async () => ({ databaseId: 'old', offset: 7 }), applyPage }
    await synchronizeArtworkChanges({ engineId: 'e', store, fetchPage: async () => page({ databaseId: 'new', highWater: 13, gap: true }), canContinue: () => true })
    expect(applyPage).toHaveBeenCalledWith('e', { expectedCursor: { databaseId: 'old', offset: 7 }, invalidateAll: true, changes: [], cursor: { databaseId: 'new', offset: 13 } })
  })

  it('does not persist a page when playback begins while the request is in flight', async () => {
    let idle = true
    const applyPage = vi.fn(async () => {})
    const store: ArtworkSyncStore = { readCursor: async () => ({ databaseId: 'db', offset: 0 }), applyPage }
    await synchronizeArtworkChanges({ engineId: 'e', store, fetchPage: async () => { idle = false; return page({ highWater: 1, changes: [{ offset: 1, kind: 'release', id: 'r' }] }) }, canContinue: () => idle })
    expect(applyPage).not.toHaveBeenCalled()
  })

  it('rejects a malformed or incomplete page without advancing its offset', async () => {
    const applyPage = vi.fn(async () => {})
    const store: ArtworkSyncStore = { readCursor: async () => ({ databaseId: 'db', offset: 0 }), applyPage }
    await expect(synchronizeArtworkChanges({ engineId: 'e', store, fetchPage: async () => page({ highWater: 2 }), canContinue: () => true })).rejects.toThrow()
    expect(applyPage).not.toHaveBeenCalled()
  })
})

it('binds change pages to the engine identity and sends the bounded offset request', async () => {
  const { createEngineClient } = await import('../services/engineClient')
  const post = vi.fn(async () => ({ ok: true, data: page({ highWater: 4, changes: [{ offset: 4, kind: 'release', id: 'r' }] }) }))
  const profile = { engineId: 'e', libraryId: 'l', label: 'Engine', baseUrl: 'http://localhost', pairingToken: 'secret' }
  const client = createEngineClient(profile, post)
  const received = await client.fetchArtworkChanges({ databaseId: 'db', after: 3, limit: 256 })
  expect(received.changes[0].id).toBe('r')
  expect(post).toHaveBeenCalledWith(expect.objectContaining({ baseUrl: profile.baseUrl }), expect.objectContaining({ protocolVersion: 2, engineId: 'e', libraryId: 'l', operation: 'artwork.changes', databaseId: 'db', after: 3, limit: 256 }))
})

it('passes the expected cursor to the store with every page', async () => {
  let cursor = { databaseId: 'db' as string | null, offset: 3 }
  const applied: unknown[] = []
  const store: ArtworkSyncStore = {
    readCursor: async () => cursor,
    applyPage: async (_engine, update) => { applied.push(update); cursor = update.cursor },
  }
  await synchronizeArtworkChanges({ engineId: 'e', store, fetchPage: async () => page({ highWater: 4, changes: [{ offset: 4, kind: 'release', id: 'r' }] }), canContinue: () => true })
  expect(applied).toEqual([{ expectedCursor: { databaseId: 'db', offset: 3 }, invalidateAll: false, changes: [{ offset: 4, kind: 'release', id: 'r' }], cursor: { databaseId: 'db', offset: 4 } }])
})

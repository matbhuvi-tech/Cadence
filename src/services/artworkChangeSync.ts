/** Coordinates a finite, event-driven change catch-up. The store must atomically
 * mark entries stale and save the cursor in a single durable transaction. */
export interface ArtworkChange {
  offset: number
  kind: 'release' | 'track' | 'artist'
  id: string
}

export interface ArtworkChangePage {
  databaseId: string
  lowWater: number
  highWater: number
  gap: boolean
  changes: ArtworkChange[]
}

export interface ArtworkSyncCursor { databaseId: string | null; offset: number }

export interface DesktopArtworkEntry {
  base64: string
  contentType: string
  etag: string | null
  stale: boolean
}

export interface DesktopArtworkLookup {
  entry: DesktopArtworkEntry | null
  generation: number
}
export interface ArtworkSyncStore {
  readCursor(engineId: string): Promise<ArtworkSyncCursor>
  applyPage(engineId: string, update: {
    expectedCursor: ArtworkSyncCursor
    invalidateAll: boolean
    changes: ArtworkChange[]
    cursor: ArtworkSyncCursor
  }): Promise<void>
}

export async function synchronizeArtworkChanges(options: {
  engineId: string
  store: ArtworkSyncStore
  fetchPage: (input: { databaseId: string | null; after: number; limit: number }) => Promise<ArtworkChangePage>
  canContinue: () => boolean
}): Promise<void> {
  if (!options.canContinue()) return
  let cursor = await options.store.readCursor(options.engineId)
  let target: number | null = null
  while (options.canContinue()) {
    const result = await options.fetchPage({ databaseId: cursor.databaseId, after: cursor.offset, limit: 256 })
    if (!options.canContinue()) return
    if (!result || typeof result.databaseId !== 'string' || !result.databaseId ||
        !Number.isSafeInteger(result.highWater) || result.highWater < 0 ||
        !Number.isSafeInteger(result.lowWater) || result.lowWater < 1 ||
        typeof result.gap !== 'boolean' || !Array.isArray(result.changes) || result.changes.length > 256) {
      throw new Error('Invalid artwork change page')
    }
    if (result.gap) {
      await options.store.applyPage(options.engineId, {
        expectedCursor: cursor, invalidateAll: true, changes: [], cursor: { databaseId: result.databaseId, offset: result.highWater },
      })
      return
    }
    if ((cursor.databaseId && cursor.databaseId !== result.databaseId) || cursor.offset > result.highWater ||
        cursor.offset < result.lowWater - 1) throw new Error('Inconsistent artwork change history')
    target ??= result.highWater
    let previous = cursor.offset
    for (const change of result.changes) {
      if (!change || !Number.isSafeInteger(change.offset) || change.offset <= previous ||
          change.offset > result.highWater || !['release', 'track', 'artist'].includes(change.kind) ||
          typeof change.id !== 'string' || !change.id) throw new Error('Invalid artwork change')
      previous = change.offset
    }
    const changes = result.changes.filter(change => change.offset <= target!)
    if (cursor.offset < target && changes.length === 0) throw new Error('Incomplete artwork change history')
    const nextOffset = changes.at(-1)?.offset ?? cursor.offset
    const next = { databaseId: result.databaseId, offset: nextOffset }
    if (changes.length || cursor.databaseId !== next.databaseId) {
      await options.store.applyPage(options.engineId, { expectedCursor: cursor, invalidateAll: false, changes, cursor: next })
    }
    cursor = next
    if (cursor.offset >= target) return
  }
}

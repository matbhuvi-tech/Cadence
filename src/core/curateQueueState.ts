import { loadCurateFilterState, type CurateFilterState } from './curatePriorities'
import { reviewDispositions, type ReviewDisposition } from './curateQueue'

export interface CurateQueueState {
  filter: CurateFilterState
  dispositions: ReviewDisposition[]
  search: string
  selectedAlbumId: string | null
  folder?: string
  provider?: string
  allAlbums?: boolean
  matchAll?: boolean
  albumType?: string
}

export function queueScopeKey(engineId?: string, libraryId?: string) {
  return `cadence.curate.queue.v1:${JSON.stringify([engineId ?? null, libraryId ?? null])}`
}

export function loadQueueState(key: string): CurateQueueState {
  try {
    const value = JSON.parse(globalThis.localStorage?.getItem(key) ?? '{}')
    const adapter = { getItem: () => JSON.stringify(value.filter ?? {}), setItem: () => {}, removeItem: () => {} }
    return {
      filter: loadCurateFilterState(adapter),
      ...(typeof value.folder === 'string' ? {folder:value.folder} : {}),
      ...(typeof value.provider === 'string' ? {provider:value.provider} : {}),
      ...(typeof value.albumType === 'string' ? {albumType:value.albumType} : {}),
      ...(value.allAlbums === true ? {allAlbums:true} : {}),
      ...(value.matchAll === true ? {matchAll:true} : {}),
      dispositions: Array.isArray(value.dispositions) ? value.dispositions.filter((v: unknown): v is ReviewDisposition => typeof v === 'string' && (reviewDispositions as readonly string[]).includes(v)) : [],
      search: typeof value.search === 'string' ? value.search : '',
      selectedAlbumId: typeof value.selectedAlbumId === 'string' ? value.selectedAlbumId : null,
    }
  } catch {
    return { filter: { priorities: [], categories: [] }, dispositions: [], search: '', selectedAlbumId: null }
  }
}

export function saveQueueState(key: string, state: CurateQueueState) {
  try { globalThis.localStorage?.setItem(key, JSON.stringify(state)); return Boolean(globalThis.localStorage) } catch { return false }
}


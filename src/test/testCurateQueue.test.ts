import { describe, it, expect } from 'vitest'
import { selectCurateQueue } from '../core/curateQueue'
import { loadQueueState, queueScopeKey, saveQueueState } from '../core/curateQueueState'
import type { CatalogProblemSummary } from '../core/curatePriorities'

const albums = [{ id: 'a', title: 'Alpha' }, { id: 'b', title: 'Beta' }]
const summary = { albumProblems: new Map([
  ['a', [{ categoryId: 'placeholder_track_titles', priority: 'P0', affectedTrackIds: ['t1', 't2'] }, { categoryId: 'missing_track_artist', priority: 'P1', affectedTrackIds: ['t1'] }]],
  ['b', [{ categoryId: 'placeholder_track_titles', priority: 'P0', affectedTrackIds: ['t3'] }]],
]) } as CatalogProblemSummary
const review = [
  { releaseId: 'a', trackId: 't1', field: 'track_artist', status: 'needs_review', reason: null },
  { releaseId: 'a', trackId: 't2', field: 'track_title', status: 'failed', reason: null },
  { releaseId: 'b', trackId: 't3', field: 'track_title', status: 'needs_review', reason: null },
]
const titleFilter = { priorities: ['P0'] as const, categories: ['placeholder_track_titles'] as const }

describe('curate queue', () => {
  it('intersects status with the same track and field and counts affected tracks', () => {
    const queue = selectCurateQueue(albums, summary, titleFilter, review, ['needs_review'], '')
    expect(queue.albums.map(a => a.id)).toEqual(['b'])
    expect(queue.affectedTrackCount).toBe(1)
    expect(queue.rows[0].evidence.map(item => item.trackId)).toEqual(['t3'])
  })
  it('finds unevaluated fields even when another field has evidence', () => {
    const queue = selectCurateQueue(albums, summary, titleFilter, review, ['not_evaluated'], '')
    expect([...queue.rows[0].affectedTracks]).toEqual(['t1'])
  })
  it('applies search after filters and preserves ordered results', () => {
    expect(selectCurateQueue(albums, summary, titleFilter, review, [], ' beTA ').albums.map(a => a.id)).toEqual(['b'])
    expect(selectCurateQueue(albums, summary, titleFilter, review, [], 'missing').albums).toEqual([])
  })
  it('matches all selected issues per album and counts each track once', () => {
    const filter = {priorities:[],categories:['missing_track_artist','placeholder_track_titles'] as const}
    const result = selectCurateQueue(albums,summary,filter,review,[],'',undefined,false,true)
    expect(result.albums.map(a=>a.id)).toEqual(['a'])
    expect(result.affectedTrackCount).toBe(2)
  })
  it('searches indexed tracks outside the issue queue when browsing all albums', () => {
    const result=selectCurateQueue([{id:'c',title:'Gamma'}],summary,{priorities:[],categories:[]},[],[],'duet',new Map([['c','Gamma Duet']]),true)
    expect(result.albums.map(a=>a.id)).toEqual(['c'])
  })
  it('persists queue state separately for each engine and library', () => {
    const data = new Map<string, string>()
    const original = Object.getOwnPropertyDescriptor(globalThis, 'localStorage')
    Object.defineProperty(globalThis, 'localStorage', { configurable: true, value: { getItem: (k: string) => data.get(k) ?? null, setItem: (k: string, v: string) => data.set(k, v) } })
    try {
      const one = queueScopeKey('e1', 'l1'), two = queueScopeKey('e1', 'l2')
      saveQueueState(one, { filter: titleFilter, dispositions: ['failed'], search: 'Alpha', selectedAlbumId: 'a' })
      expect(loadQueueState(one)).toMatchObject({ search: 'Alpha', selectedAlbumId: 'a', dispositions: ['failed'] })
      expect(loadQueueState(two)).toMatchObject({ search: '', selectedAlbumId: null, dispositions: [] })
    } finally {
      if (original) Object.defineProperty(globalThis, 'localStorage', original)
      else Reflect.deleteProperty(globalThis, 'localStorage')
    }
  })
})

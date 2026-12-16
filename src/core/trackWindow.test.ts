import { expect, test } from 'vitest'
import { trackLayout, trackWindow } from './trackWindow'
import { RelationalGraphEngine } from './graphEngine'
import type { Release, Track } from './types'

const metrics = { header: 106, columns: 38, row: 58, gap: 16 }
test.each([6000,100000,500000])('windows %i tracks and reaches the last match', size => {
  const groups = Array.from({length: size / 10}, (_, i) => ({id: String(i), tracks: Array(10)}))
  const start = performance.now()
  const layout = trackLayout(groups, new Set(), metrics)
  for (let i = 0; i <= 1000; i++) {
    const items = trackWindow(layout, layout.total*i/1000, 900)
    expect(items.reduce((n, item) => n + item.last - item.first,0)).toBeLessThan(35)
    if (i === 1000) expect(items.at(-1)?.i).toBe(groups.length-1)
  }
  console.info(size, 'layout + 1001 windows including assertions (ms)', performance.now()-start)
})
test('a giant box set, variable rows and collapsed albums remain bounded', () => {
  const groups = [{id:'a',tracks:Array(100000),rowHeight:98},{id:'b',tracks:Array(2)}]
  const layout = trackLayout(groups,new Set(['b']),metrics)
  const items = trackWindow(layout,layout.total-800,800)
  expect(items[0].first).toBeGreaterThan(99980)
  expect(items[0].last).toBe(100000)
  expect(items[1].last).toBe(0)
})
test('100k projected tracks preserve punctuation matching, exact counts and new catalogue isolation', () => {
  const engine = new RelationalGraphEngine()
  const releases = [{id:'album',title:'Soundtrack',composerName:'Composer'}] as Release[]
  const tracks = Array.from({length:100000},(_,i)=>({id:String(i),releaseId:'album',title:'Song '+i,
    artistCredit:i%2 ? 'S.Janaki' : 'Guest'} as Track))
  const query = (searchQuery:string) => engine.filterTracks({searchQuery}, tracks, releases)
  const start = performance.now()
  expect(query('S. Janaki')).toHaveLength(50000)
  const warm = performance.now()
  expect(query('Song 99999')[0].id).toBe('99999')
  console.info('100k search cold / warm (ms)',warm-start, performance.now()-warm)
  expect(engine.filterTracks({searchQuery:'Guest'},[],releases)).toEqual([])
},20000)

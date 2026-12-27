import { useEffect, useMemo, useRef, useState } from 'react'
import { ChevronDown, MoreHorizontal, Play, Plus } from 'lucide-react'
import { useTrackWindow } from '../../../../src/core/trackWindow'
import { getArtworkUrl, searchLocalTracks } from '../../services/api'
import type { DbRelease, DbTrack, EngineKind } from '../../types/remote'
import type { SortBy } from './catalogFilters'

export type AiFallbackTrack = {
  id: string
  title: string
  album?: string
  seconds?: number | null
  format?: string | null
  sample_rate?: number | null
  bit_depth?: number | null
}

type Page = { releases: DbRelease[]; tracksByRelease: Map<string, DbTrack[]>; total: number }
export type SearchPage = (query: string, offset: number) => Promise<Page>
type Props = {
  query: string; token: string; baseUrl?: string; engineKind?: EngineKind
  getArtworkVersion?: (releaseId: string) => number | undefined
  releases: DbRelease[]; tracks?: Map<string, DbTrack[]>; searchPage?: SearchPage
  aiMatchedTrackIds?: ReadonlySet<string> | null
  aiFallbackTracks?: AiFallbackTrack[]
  sortBy?: SortBy
  active?: string | null; pending?: boolean; incomplete?: boolean
  resultSelection?: (ids: string[], play: boolean) => Promise<boolean>
  onToast?: (msg: string) => void
  open: (release: DbRelease) => void
  act: (track: DbTrack, action: 'play' | 'queue' | 'next') => void
}
const metrics = { header: 92, columns: 0, row: 64, gap: 12 }
const normalize = (text: string) => text.toLowerCase().replace(/[\s.,\-_–—'"()/\\&:]+/g, '')
const time = (s: number) => Math.floor(s / 60) + ':' + String(Math.floor(s % 60)).padStart(2, '0')

export function MobileTracks({ query, token, baseUrl, engineKind, getArtworkVersion, releases, tracks, searchPage, aiMatchedTrackIds, aiFallbackTracks, sortBy = 'year_desc', active, pending, incomplete, open, act, resultSelection, onToast }: Props) {
  const aiActive = Boolean(aiMatchedTrackIds)
  const remote = !aiActive && (engineKind !== 'core' || !!searchPage)
  const [history, setHistory] = useState([0])
  const offset = history[history.length - 1]
  const [page, setPage] = useState<Page>()
  const [error, setError] = useState(false)
  const [attempt, retry] = useState(0)
  const canBatch = !!resultSelection
  const [sending, setSending] = useState(false)
  const submit = async (rows: DbTrack[], play: boolean) => {
    if (!resultSelection || sending) return
    setSending(true)
    try {
      const ok = await resultSelection(rows.map(t=>t.id), play)
      onToast?.(ok ? (play ? 'Playing ' : 'Queued ') + rows.length + ' tracks' : 'Could not update the queue. Check the engine and retry.')
    } finally { setSending(false) }
  }
  const [selection, select] = useState<{track: DbTrack; release: DbRelease}>()
  const [closed, setClosed] = useState(new Set<string>())
  const releasesRef = useRef(releases)
  releasesRef.current = releases
  useEffect(() => {
    if (!remote) return
    let stale = false
    setError(false)
    setPage(undefined)
    // Coalesce keyboard edits. Discard responses from obsolete searches or pages.
    const timer = window.setTimeout(async () => {
      try {
        if (document.hidden) throw new Error('Hidden')
        if (searchPage) {
          const result = await searchPage(query, offset)
          if (!stale) setPage(result)
        } else {
          const result = await searchLocalTracks(token, baseUrl, query, offset)
          if (stale) return
          const byId = new Map(releasesRef.current.map(r => [r.id, r]))
          const tracksByRelease = new Map<string, DbTrack[]>()
          const albums: DbRelease[] = []
          for (const t of result.tracks) {
            const id = t.releaseId || t.albumTitle || t.id
            if (!tracksByRelease.has(id)) {
              tracksByRelease.set(id, [])
              albums.push(byId.get(id) ?? { id, title: t.albumTitle || 'Unknown album', artistCredit: t.artistCredit,
                folderPath: '', folderName: '', isCompilation: false, hasDsd: false, hasHighRes: false, hasFlac: false })
            }
            tracksByRelease.get(id)!.push(t)
          }
          setPage({ releases: albums, tracksByRelease, total: result.total })
        }
      } catch { if (!stale) setError(true) }
    }, query ? 220 : 0)
    return () => { stale = true; window.clearTimeout(timer) }
  }, [query, token, baseUrl, remote, searchPage, offset, attempt])

  const groups = useMemo(() => {
    let result: Array<{ id: string; release: DbRelease; tracks: DbTrack[]; extraHeader: number }>
    if (aiActive && aiMatchedTrackIds) {
      const seenIds = new Set<string>()
      const byRelease = new Map<string, { release: DbRelease; tracks: DbTrack[] }>()
      const releaseById = new Map(releases.map(r => [r.id, r]))
      if (tracks) {
        for (const [relId, relTracks] of tracks.entries()) {
          const matched = relTracks.filter(t => aiMatchedTrackIds.has(t.id))
          if (!matched.length) continue
          const release = releaseById.get(relId) ?? {
            id: relId, title: matched[0].albumTitle || 'Unknown album', artistCredit: matched[0].artistCredit,
            folderPath: '', folderName: '', isCompilation: false, hasDsd: false, hasHighRes: false, hasFlac: false,
          }
          byRelease.set(relId, { release, tracks: matched })
          matched.forEach(t => seenIds.add(t.id))
        }
      }
      if (aiFallbackTracks?.length) {
        for (const ft of aiFallbackTracks) {
          if (!aiMatchedTrackIds.has(ft.id) || seenIds.has(ft.id)) continue
          const relKey = `ai_${(ft.album || 'unknown').toLowerCase().replace(/[^a-z0-9]+/g, '_')}`
          const existing = byRelease.get(relKey) ?? {
            release: {
              id: relKey, title: ft.album || 'Unknown album', artistCredit: '',
              folderPath: '', folderName: '', isCompilation: false,
              hasDsd: /dsd/i.test(ft.format || ''), hasHighRes: (ft.bit_depth || 0) > 16 || (ft.sample_rate || 0) > 48000,
              hasFlac: /flac/i.test(ft.format || ''),
            },
            tracks: [],
          }
          existing.tracks.push({
            id: ft.id, releaseId: relKey, filePath: ft.id, fileName: ft.title,
            title: ft.title, artistCredit: '', albumTitle: ft.album || '',
            durationSecs: ft.seconds ?? 0, format: ft.format || 'FLAC',
            bitDepth: ft.bit_depth ?? undefined, sampleRate: ft.sample_rate ?? undefined,
            hasEmbeddedArt: false, isOnline: true,
          })
          byRelease.set(relKey, existing)
        }
      }
      result = Array.from(byRelease.entries()).map(([id, g]) => ({
        id, release: g.release, tracks: g.tracks,
        extraHeader: canBatch && g.tracks.length > 1 && g.tracks.length <= 200 ? 48 : 0,
      }))
    } else {
      const match = normalize(query)
      const source = remote ? page?.tracksByRelease : tracks
      result = (remote ? page?.releases ?? [] : releases).flatMap(release => {
        const all = source?.get(release.id) ?? []
        const rows = remote || !match || normalize([release.title, release.composerName, release.artistCredit].join('|')).includes(match)
          ? all : all.filter(t => normalize([t.title,t.artistCredit,t.format,t.releaseYear].join('|')).includes(match))
        return rows.length ? [{ id: release.id, release, tracks: rows, extraHeader: canBatch && rows.length > 1 && rows.length <= 200 ? 48 : 0 }] : []
      })
    }
    if (!remote) {
      result.sort((a, b) => {
        if (sortBy === 'year_desc') {
          return (b.release.releaseYear || 0) - (a.release.releaseYear || 0) || a.release.title.localeCompare(b.release.title)
        }
        if (sortBy === 'year_asc') {
          return (a.release.releaseYear || 9999) - (b.release.releaseYear || 9999) || a.release.title.localeCompare(b.release.title)
        }
        if (sortBy === 'artist_asc') {
          return (a.release.composerName || a.release.artistCredit).localeCompare(b.release.composerName || b.release.artistCredit)
            || a.release.title.localeCompare(b.release.title)
        }
        return a.release.title.localeCompare(b.release.title)
      })
    }
    return result
  }, [aiActive, aiMatchedTrackIds, aiFallbackTracks, remote, releases, tracks, page, query, canBatch, sortBy])
  const count = useMemo(() => groups.reduce((n, g) => n + g.tracks.length, 0), [groups])
  const { ref: scrollRef, total: heightTotal, items } = useTrackWindow(groups, closed, metrics, query + ':' + offset)
  const total = page?.total ?? count
  return <section aria-label="Tracks" className="min-h-0 flex-1 flex flex-col px-3">
    <div className="flex items-center gap-3 min-h-12 text-xs text-zinc-300">
      <span role="status" className="mr-auto">{error ? 'Tracks unavailable' : remote && !page ? 'Searching…' :
        (remote && total ? (offset+1) + '–' + (offset+count) + ' of ' : '') + total.toLocaleString() + ' tracks'}</span>
      {error && <button className="min-h-12" onClick={() => retry(n => n+1)}>Retry</button>}
      {offset > 0 && <button className="min-h-12" onClick={() => setHistory(h => h.slice(0,-1))}>Previous</button>}
      {count > 0 && offset + count < total && <button className="min-h-12 min-w-12" onClick={() => setHistory(h => [...h, offset + count])}>Next</button>}
      {count > 0 && <button className="min-h-12" onClick={() => setClosed(closed.size ? new Set() : new Set(groups.map(g=>g.id)))}>{closed.size ? 'Expand all' : 'Collapse all'}</button>}
    </div>
    {error && <p className="text-sm text-zinc-400">{engineKind === 'core' ? 'Check the connection and retry.' : 'Local search needs an idle engine. Retry 30 seconds after stopping playback.'}</p>}
    {!error && !count && (!remote || page) && <p className="text-sm text-zinc-400">No matching tracks. Try another title or artist.</p>}
    <div ref={scrollRef} className="flex-1 min-h-0 overflow-y-auto pb-28 [overflow-anchor:none]">
      <div className="relative" style={{height: heightTotal}}>
        {items.map(({i,first,last,top,height}) => {
          const { release, tracks: rows, id } = groups[i]
          const url = release.hasCoverArt === false
            ? ''
            : getArtworkUrl(id, token, baseUrl, engineKind, getArtworkVersion?.(id))
          const expanded = !closed.has(id)
          return <article key={id} style={{top,height}} className="absolute inset-x-0 overflow-hidden rounded-2xl bg-[#12151d] ring-1 ring-inset ring-white/10">
            <div className="relative flex h-[92px] items-center gap-3 overflow-hidden pl-3">
              {url && <img src={url} alt="" className="absolute inset-0 w-full h-full object-cover opacity-25 blur-lg scale-110 pointer-events-none" />}
              <div className="absolute inset-0 bg-gradient-to-t from-[#12151d] to-transparent" />
              <button disabled={incomplete || !release.id} onClick={()=>open(release)} aria-label={'Open '+release.title} className="relative shrink-0">
                {url
                  ? <img src={url} alt="" className="w-16 h-16 rounded-lg object-cover bg-zinc-800"/>
                  : <div className="w-16 h-16 rounded-lg bg-zinc-800"/>}
              </button>
              <button className="relative flex items-center flex-1 min-w-0 text-left h-full" aria-expanded={expanded}
                onClick={()=>setClosed(old=>{const next = new Set(old); if (expanded) next.add(id); else next.delete(id); return next})}>
                <span className="flex-1 min-w-0">
                  <strong className="block truncate text-sm text-white">{release.title}</strong>
                  <span className="block truncate text-xs text-amber-200">{release.composerName || release.artistCredit} {release.releaseYear}</span>
                  <span className="text-xs text-zinc-300">{rows.length} {remote ? 'on this page' : query ? 'matches' : 'tracks'}</span>
                </span>
                <ChevronDown className="mx-3 w-5" style={{transform:expanded?'rotate(180deg)':''}}/>
              </button>
            </div>
            {groups[i].extraHeader > 0 && <div className="flex h-12 gap-3 items-center pl-3 text-xs">
              <button disabled={sending || pending} className="min-h-12 px-3 text-cyan-300" onClick={()=>submit(rows,true)}>▶ Play {rows.length}{remote ? ' on page' : ''}</button>
              <button disabled={sending || pending} className="min-h-12 px-3" onClick={()=>submit(rows,false)}>+ Queue {rows.length}{remote ? ' on page' : ''}</button>
            </div>}
            <div style={{paddingTop:first*metrics.row}}>
              {rows.slice(first,last).map(t=><div key={t.id} className="flex items-center h-16 border-t border-white/5">
                <button disabled={pending} aria-label={'Play '+t.title} onClick={()=>act(t,'play')} className="flex items-center min-w-0 flex-1 h-full text-left">
                  <Play className="w-4 mx-3 shrink-0 text-cyan-300"/>
                  <span className="min-w-0 flex-1"><span className={'block truncate text-sm '+(active===t.filePath?'text-cyan-300':'text-white')}>{t.title}</span>
                  <span className="block truncate text-xs text-zinc-400">{t.artistCredit} · {t.format} {t.bitDepth || ''} {t.sampleRate ? t.sampleRate/1000+' kHz' : ''}</span></span>
                  <span className="pl-2 text-xs text-zinc-400">{time(t.durationSecs)}</span>
                </button>
                <button disabled={pending} aria-label={'Queue '+t.title} onClick={()=>act(t,'queue')} className="grid place-items-center w-12 h-12"><Plus className="w-4"/></button>
                <button aria-label={'More actions for '+t.title} onClick={()=>select({track:t,release})} className="grid place-items-center w-12 h-12"><MoreHorizontal className="w-4"/></button>
              </div>)}
            </div>
          </article>
        })}
      </div>
    </div>
    {selection && <dialog ref={el=>{if(el && !el.open) el.showModal()}} onClose={()=>select(undefined)}
      className="m-auto mb-0 w-full max-w-lg rounded-t-2xl p-4 bg-zinc-900 text-white backdrop:bg-black/60" aria-label="Track actions">
      <h3 className="truncate font-semibold">{selection.track.title}</h3>
      <div className="grid text-left text-sm">
        <button className="min-h-12" onClick={()=>{act(selection.track,'next');select(undefined)}}>Play next</button>
        <button className="min-h-12" onClick={()=>{act(selection.track,'queue');select(undefined)}}>Add to end</button>
        <button className="min-h-12 text-amber-200" disabled={incomplete} onClick={()=>{open(selection.release);select(undefined)}}>{incomplete?'Load all albums to open':'Go to album'}</button>
        <button className="min-h-12" onClick={()=>select(undefined)}>Cancel</button>
      </div>
    </dialog>}
  </section>
}

import { isMissingTrackArtist } from '../../core/taxonomyUtils'
import { useEffect, useRef, useState, type ReactNode } from 'react'
import { Check, Copy, Disc, FolderOpen, Image as ImageIcon, Loader2, Pause, Pencil, Play, X } from 'lucide-react'
import { sources, type Choice, type Provider } from './albumChoices'
import { CurateArtworkThumbnail } from './CurateArtworkThumbnail'

type Props = {
  rows: Choice[]
  numbers: number[]
  suggest: () => void
  assist: ReactNode
  history: () => void
  apply: (rows: Choice[], provider: Provider | 'cadence' | 'manual', manual?: string) => void
  save: (preview: Choice[]) => void
  blocked: string
  busy: boolean
  fetching: boolean
  reset?: () => void
  onReviewLater?: () => void
  onStopPlayback?: () => void
  recovery?: ReactNode
  formatSummary?: string
  folderPath?: string
  activeTrackId?: string | null
  isTrackPlaying?: boolean
  loadingTrackId?: string | null
  onPlayTrack?: (trackId: string) => void
}

function splitFolderPathParts(folderPath: string): { prefixParts: string[]; leaf: string } {
  const trimmed = folderPath.trim()
  if (!trimmed) return { prefixParts: [], leaf: '' }
  const isRootOnly = /^[A-Za-z]:[\\/]+$/.test(trimmed) || /^[\\/]+$/.test(trimmed)
  if (isRootOnly) return { prefixParts: [], leaf: trimmed }
  const normalized = trimmed.replace(/[\\/]+$/, '')
  const segments = normalized.match(/[^\\/]+[\\/]+|[\\/]+|[^\\/]+/g)
  if (!segments || segments.length <= 1) return { prefixParts: [], leaf: normalized }
  return {
    prefixParts: segments.slice(0, -1),
    leaf: segments[segments.length - 1],
  }
}

const providers = (Object.keys(sources) as Provider[]).filter(p => p !== 'filename')

function renderValue(row: Choice, value: string, busy: boolean, thumbSize = 'w-9 h-9') {
  if (!value) return <span className="italic text-zinc-400">Missing</span>
  if (row.key !== 'coverArt') return value
  return busy ? (
    <span className="text-zinc-400">Cover art</span>
  ) : (
    <span className="inline-flex items-center gap-2">
      <CurateArtworkThumbnail
        src={value}
        alt="Album cover"
        className={`${thumbSize} rounded border border-white/10 shrink-0`}
      />
      <span className="text-xs text-zinc-300">
        {value === row.original ? 'Local cover' : 'Cover art'}
      </span>
    </span>
  )
}

function resolveSelectedColumn(
  r: Choice,
  available: Provider[],
  activeSource: 'cadence' | Provider,
): 'local' | Provider | null {
  if (r.value === r.original && !r.explicit) return 'local'
  const matches = (p: Provider) => Boolean(r.options[p]) && r.options[p] === r.value
  if (activeSource !== 'cadence' && matches(activeSource)) return activeSource
  const firstMatch = available.find(matches)
  if (firstMatch) return firstMatch
  if (r.value === r.original) return 'local'
  return null
}

export function AlbumReview({
  rows,
  numbers,
  suggest,
  assist,
  apply,
  save,
  blocked,
  busy,
  history,
  fetching,
  reset,
  onReviewLater,
  onStopPlayback,
  recovery,
  formatSummary,
  folderPath,
  activeTrackId = null,
  isTrackPlaying = false,
  loadingTrackId = null,
  onPlayTrack,
}: Props) {
  const trackMeta = numbers.map((number, i) => {
    const titleIndex = 6 + i * 2
    const artistIndex = titleIndex + 1
    const title = rows[titleIndex]
    const artist = rows[artistIndex]
    const isChanged =
      title.value !== title.original ||
      artist.value !== artist.original ||
      isMissingTrackArtist(artist.value)
    return { number: number || i + 1, i, titleIndex, artistIndex, title, artist, isChanged }
  })
  const changedTracks = trackMeta.filter((t) => t.isChanged)

  const [comparing, setComparing] = useState(false)
  const [showMatchSearch, setShowMatchSearch] = useState(false)
  const [trackTab, setTrackTab] = useState<'changed' | 'all'>(() =>
    changedTracks.length > 0 ? 'changed' : 'all',
  )
  const [activeSource, setActiveSource] = useState<'cadence' | Provider>('cadence')
  const [editing, setEditing] = useState(-1)
  const [manual, setManual] = useState('')
  const [copiedPath, setCopiedPath] = useState(false)
  const copyTimerRef = useRef<number | null>(null)

  useEffect(() => {
    return () => {
      if (copyTimerRef.current !== null) {
        window.clearTimeout(copyTimerRef.current)
      }
    }
  }, [])

  const trimmedFolderPath = folderPath?.trim() || ''
  const folderParts = trimmedFolderPath ? splitFolderPathParts(trimmedFolderPath) : null

  const handleCopyFolderPath = () => {
    if (!trimmedFolderPath) return
    void navigator.clipboard?.writeText(trimmedFolderPath)
    setCopiedPath(true)
    if (copyTimerRef.current !== null) {
      window.clearTimeout(copyTimerRef.current)
    }
    copyTimerRef.current = window.setTimeout(() => {
      setCopiedPath(false)
      copyTimerRef.current = null
    }, 1500)
  }

  const changed = new Set(rows.filter((r) => r.explicit && r.value !== r.original))
  const available = providers.filter((p) => p !== 'local' && rows.some((r) => r.options[p]))
  const pending = rows.filter((r) => r.key === 'artists' && isMissingTrackArtist(r.value)).length
  const coverRow = rows[5]
  const coverValue = coverRow ? coverRow.value : ''
  const [seenCoverValue, setSeenCoverValue] = useState<string>(() => (!busy && coverValue ? coverValue : ''))
  if (!busy && coverValue && seenCoverValue !== coverValue) {
    setSeenCoverValue(coverValue)
  }
  const canRenderCover = !busy || (Boolean(coverValue) && coverValue === seenCoverValue)
  const normalizeTrackId = (id?: string) => (id ? id.replace(/^core_trk_/, '') : '')
  const normalizedActiveTrackId = normalizeTrackId(activeTrackId ?? undefined)
  const normalizedLoadingTrackId = normalizeTrackId(loadingTrackId ?? undefined)
  const renderPlayButton = (trackId: string | undefined, number: number) => {
    if (!onPlayTrack || !trackId) return null
    const normId = normalizeTrackId(trackId)
    const isActive = Boolean(normalizedActiveTrackId) && normId === normalizedActiveTrackId
    const isThisPlaying = isActive && isTrackPlaying
    const isThisLoading = Boolean(normalizedLoadingTrackId) && normId === normalizedLoadingTrackId
    const label = isThisPlaying ? `Pause track ${number}` : `Play track ${number}`
    return (
      <button
        type="button"
        data-testid={`album-review-play-${trackId}`}
        aria-label={label}
        aria-pressed={isThisPlaying}
        title={label}
        onClick={() => onPlayTrack(trackId)}
        className={`p-1.5 rounded-full transition-colors shrink-0 ${
          isActive
            ? 'text-[#f7d56b] bg-[#e6c257]/15 hover:bg-[#e6c257]/25'
            : 'text-zinc-400 hover:text-zinc-100 hover:bg-white/[0.08]'
        }`}
      >
        {isThisLoading ? (
          <Loader2 className="w-3.5 h-3.5 animate-spin" aria-hidden="true" />
        ) : isThisPlaying ? (
          <Pause className="w-3.5 h-3.5 fill-current" aria-hidden="true" />
        ) : (
          <Play className="w-3.5 h-3.5 fill-current" aria-hidden="true" />
        )}
      </button>
    )
  }
  const cadencePopulatedCount = rows.filter((r) => Boolean(r.original)).length
  const showCadencePill = available.some((p) => p !== 'wikimedia')

  const visibleTracks = trackTab === 'changed' ? changedTracks : trackMeta

  const openEditor = (index: number, currentVal: string) => {
    if (editing === index) {
      setEditing(-1)
      return
    }
    setManual(currentVal)
    setEditing(index)
  }

  const renderEditor = (r: Choice) => {
    const list = providers.filter((p) => r.options[p])
    return (
      <div className="mt-2.5 rounded-lg border border-white/10 bg-[#1a1b1f] p-3.5 space-y-2">
        {list.length > 0 && (
          <div className="space-y-1">
            {list.map((p) => {
              const isSelected = r.options[p] === r.value
              return (
                <button
                  type="button"
                  key={p}
                  className={isSelected ? 'compare-cell-selected' : 'compare-cell'}
                  onClick={() => {
                    apply([r], p)
                    setActiveSource(p)
                    setEditing(-1)
                  }}
                >
                  <span className="w-28 shrink-0 text-xs text-zinc-400">{sources[p]}</span>
                  <span className="flex-1 min-w-0 break-words">
                    {renderValue(r, r.options[p]!, busy)}
                  </span>
                  {isSelected && <Check className="w-3.5 h-3.5 text-[#e6c257] shrink-0" />}
                </button>
              )
            })}
          </div>
        )}
        {r.citation && (
          <p className="break-all text-xs text-zinc-400">Wikimedia · {r.citation}</p>
        )}
        <form
          className="flex gap-2 pt-1"
          onSubmit={(e) => {
            e.preventDefault()
            apply([r], 'manual', manual)
            setEditing(-1)
          }}
        >
          <input
            className="flex-1"
            aria-label={'Edit ' + r.label}
            required
            pattern={
              r.key === 'year'
                ? '[1-9][0-9]{3}'
                : r.key === 'coverArt'
                  ? 'https://.+'
                  : undefined
            }
            placeholder={r.key === 'coverArt' ? 'HTTPS image URL' : r.label}
            value={manual}
            onChange={(e) => setManual(e.target.value)}
          />
          <button type="submit" className="primary" disabled={!manual.trim()}>
            Apply
          </button>
        </form>
      </div>
    )
  }

  const renderAlbumRow = (r: Choice, i: number) => {
    const isDiff = r.value !== r.original
    const isOpen = editing === i
    return (
      <div key={i} className="px-4 py-3">
        <div className="flex items-center gap-4">
          <span className="w-28 shrink-0 text-xs font-medium text-zinc-400">{r.label}</span>
          <div className="flex flex-1 min-w-0 items-center gap-2.5 flex-wrap break-words text-sm">
            {isDiff ? (
              <>
                <span className="line-through text-zinc-400">
                  {renderValue(r, r.original, busy, 'w-7 h-7')}
                </span>
                <span className="text-zinc-400" aria-hidden="true">
                  →
                </span>
                <span className="album-review-diff-chip">
                  {renderValue(r, r.value, busy, 'w-7 h-7')}
                </span>
              </>
            ) : (
              <span className="text-zinc-100">
                {renderValue(r, r.value, busy, 'w-8 h-8')}
              </span>
            )}
          </div>
          <button
            type="button"
            className="p-2 rounded-lg text-zinc-400 hover:text-zinc-100 shrink-0"
            aria-expanded={isOpen}
            aria-label={r.label + ' album'}
            title={isOpen ? 'Close editor' : `Edit ${r.label}`}
            onClick={() => openEditor(i, r.value)}
          >
            {isOpen ? (
              <X className="w-3.5 h-3.5" aria-hidden="true" />
            ) : (
              <Pencil className="w-3.5 h-3.5" aria-hidden="true" />
            )}
          </button>
        </div>
        {isOpen && renderEditor(r)}
      </div>
    )
  }

  const renderMatrixCell = (
    r: Choice,
    col: 'local' | Provider,
    cellValue: string,
    selectedCol: 'local' | Provider | null,
  ) => {
    if (!cellValue) {
      return <span className="px-2 py-1.5 text-xs italic text-zinc-400">Missing</span>
    }
    const isSelected = selectedCol === col
    return (
      <button
        type="button"
        className={isSelected ? 'compare-cell-selected' : 'compare-cell'}
        aria-pressed={isSelected}
        onClick={() => {
          apply([r], col === 'local' ? 'cadence' : col)
          if (col !== 'local') setActiveSource(col)
        }}
      >
        <span className="flex-1 min-w-0 break-words">
          {renderValue(r, cellValue, busy, 'w-9 h-9')}
        </span>
        {isSelected && <Check className="w-3.5 h-3.5 text-[#e6c257] shrink-0" aria-hidden="true" />}
      </button>
    )
  }

  const renderCompareAlbumMatrix = () => (
    <div className="rounded-lg border border-white/10 bg-[#141518] overflow-x-auto">
      <table className="w-full text-left border-collapse">
        <thead>
          <tr className="border-b border-white/[0.08] text-xs font-medium text-zinc-400">
            <th className="py-2.5 px-3 w-28">Field</th>
            <th className="py-2.5 px-2">Local</th>
            {available.map((p) => (
              <th key={p} className="py-2.5 px-2">
                {sources[p]}
              </th>
            ))}
          </tr>
        </thead>
        <tbody className="divide-y divide-white/[0.06]">
          {rows.slice(0, 6).map((r, i) => {
            const selectedCol = resolveSelectedColumn(r, available, activeSource)
            return (
              <tr key={i}>
                <td className="py-2.5 px-3 text-xs font-medium text-zinc-400 align-middle">
                  {r.label}
                </td>
                <td className="py-1.5 px-1.5 align-middle">
                  {renderMatrixCell(r, 'local', r.original, selectedCol)}
                </td>
                {available.map((p) => (
                  <td key={p} className="py-1.5 px-1.5 align-middle">
                    {renderMatrixCell(r, p, r.options[p] || '', selectedCol)}
                  </td>
                ))}
              </tr>
            )
          })}
        </tbody>
      </table>
    </div>
  )

  const renderCompareTracksMatrix = () => (
    <div className="rounded-lg border border-white/10 bg-[#141518] overflow-x-auto">
      <table className="w-full text-left border-collapse">
        <thead>
          <tr className="border-b border-white/[0.08] text-xs font-medium text-zinc-400">
            <th className="py-2.5 px-3 min-w-[160px]">Track</th>
            <th className="py-2.5 px-2">Local</th>
            {available.map((p) => (
              <th key={p} className="py-2.5 px-2">
                {sources[p]}
              </th>
            ))}
          </tr>
        </thead>
        <tbody className="divide-y divide-white/[0.06]">
          {visibleTracks.map(({ number, title, artist }) => {
            const selectedCol = resolveSelectedColumn(artist, available, activeSource)
            const isActiveRow =
              Boolean(normalizedActiveTrackId) &&
              normalizeTrackId(title.trackId) === normalizedActiveTrackId
            return (
              <tr key={title.trackId} className={isActiveRow ? 'bg-white/[0.04]' : undefined}>
                <td className="py-2.5 px-3 align-middle">
                  <div className="flex items-center gap-2">
                    {renderPlayButton(title.trackId, number)}
                    <span className={`text-xs font-mono tabular-nums w-6 shrink-0 ${isActiveRow ? 'text-[#f7d56b]' : 'text-zinc-400'}`}>
                      {String(number).padStart(2, '0')}
                    </span>
                    <span className="text-sm text-zinc-100 truncate">{title.value}</span>
                  </div>
                </td>
                <td className="py-1.5 px-1.5 align-middle">
                  {renderMatrixCell(artist, 'local', artist.original, selectedCol)}
                </td>
                {available.map((p) => (
                  <td key={p} className="py-1.5 px-1.5 align-middle">
                    {renderMatrixCell(artist, p, artist.options[p] || '', selectedCol)}
                  </td>
                ))}
              </tr>
            )
          })}
        </tbody>
      </table>
    </div>
  )

  const applyLabel =
    changed.size > 0
      ? `Apply ${changed.size} ${changed.size === 1 ? 'change' : 'changes'}`
      : 'Apply changes'

  return (
    <div className="album-review-shell">
      <div className="album-review-grid">
        <aside className="album-review-art">
          <div className="album-art-canvas">
            <div className="album-art-canvas-inner">
              {canRenderCover ? (
                <CurateArtworkThumbnail
                  src={coverValue}
                  alt={rows[0].value || 'Album cover'}
                  className="w-full h-full rounded-none border-0"
                  fallbackIconClassName="w-12 h-12 text-white/25"
                  fallbackLabel="No cover art"
                />
              ) : (
                <div className="w-full h-full bg-black/40 flex flex-col items-center justify-center text-center p-4 select-none">
                  <Disc className="w-12 h-12 text-white/25" aria-hidden="true" />
                  <span className="mt-2 text-xs text-zinc-400 leading-snug">
                    Artwork paused during playback
                  </span>
                </div>
              )}
            </div>
          </div>
          {coverRow && (
            <div className="mt-3">
              <button
                type="button"
                className="secondary w-full flex items-center justify-center gap-2 text-sm"
                aria-expanded={editing === 5}
                aria-label="Change cover"
                onClick={() => openEditor(5, coverValue)}
              >
                <ImageIcon className="w-4 h-4" aria-hidden="true" />
                <span>{editing === 5 ? 'Close cover editor' : 'Change cover'}</span>
              </button>
              {editing === 5 && renderEditor(coverRow)}
            </div>
          )}
          <h2 className="mt-4 text-lg font-semibold leading-snug text-zinc-100 break-words">
            {rows[0].value || 'Untitled album'}
          </h2>
          <p className="mt-1 text-sm text-zinc-400">
            {[rows[2].value || rows[1].value, rows[3].value].filter(Boolean).join(' · ')}
          </p>
          <p className="mt-1 text-xs font-mono tabular-nums text-zinc-400">
            {[numbers.length + ' tracks', formatSummary].filter(Boolean).join(' · ')}
          </p>
          {folderParts && (
            <div className="mt-4 rounded-lg border border-white/[0.09] bg-[#141518] p-3">
              <div className="flex items-center justify-between gap-2">
                <span className="inline-flex items-center gap-1.5 text-[11px] font-medium uppercase tracking-wider text-zinc-400">
                  <FolderOpen className="w-3.5 h-3.5 shrink-0" aria-hidden="true" />
                  <span>Folder</span>
                </span>
                <button
                  type="button"
                  className="album-review-icon-btn"
                  aria-label={copiedPath ? 'Copied folder path' : 'Copy folder path'}
                  title={copiedPath ? 'Copied' : 'Copy folder path'}
                  onClick={handleCopyFolderPath}
                >
                  {copiedPath ? (
                    <Check className="w-3.5 h-3.5 text-[#e6c257]" aria-hidden="true" />
                  ) : (
                    <Copy className="w-3.5 h-3.5" aria-hidden="true" />
                  )}
                </button>
              </div>
              <p
                className="mt-1.5 text-xs font-mono leading-relaxed break-words select-text"
                title={trimmedFolderPath}
                data-testid="album-review-folder-path"
              >
                {folderParts.prefixParts.map((part, idx) => (
                  <span key={idx} className="text-zinc-400">
                    {part}
                    <wbr />
                  </span>
                ))}
                <span className="text-zinc-100 font-medium">{folderParts.leaf}</span>
              </p>
            </div>
          )}
        </aside>

        <div className="album-review-main min-w-0">
          {/* Header Row */}
          <div className="flex items-center gap-2 flex-wrap mb-4">
            <h1 className="text-2xl font-semibold mr-auto">Album review</h1>
            <button type="button" className="secondary" onClick={history}>
              History
            </button>
            <button
              type="button"
              className={showMatchSearch ? 'source-chip' : 'secondary'}
              aria-expanded={showMatchSearch}
              aria-pressed={showMatchSearch}
              onClick={() => {
                setShowMatchSearch((v) => !v)
                setEditing(-1)
              }}
            >
              Find another match
            </button>
          </div>

          {showMatchSearch && (
            <div className="mb-4 rounded-lg border border-white/10 bg-[#141518] p-4">
              {assist}
            </div>
          )}

          {/* Source Strip + Compare Toggle */}
          <div className="flex items-center justify-between gap-3 flex-wrap mb-4">
            {available.length > 0 ? (
              <div className="album-review-source-strip" role="group" aria-label="Album source">
                {showCadencePill && (
                  <button
                    type="button"
                    className="source-chip"
                    aria-pressed={activeSource === 'cadence'}
                    onClick={() => {
                      apply(rows, 'cadence')
                      setActiveSource('cadence')
                      setEditing(-1)
                    }}
                  >
                    Cadence {cadencePopulatedCount}/{rows.length}
                  </button>
                )}
                {rows.some(row => row.heldProvider) && (
                  <span role="status">Shared recording or duration conflict. Affected titles and credits were excluded.</span>
                )}
                {available.map((p) => {
                  const count = rows.filter((r) => r.options[p]).length
                  return (
                    <button
                      type="button"
                      className="source-chip"
                      key={p}
                      aria-pressed={activeSource === p}
                      onClick={() => {
                        apply(rows, p)
                        setActiveSource(p)
                        setEditing(-1)
                      }}
                    >
                      {sources[p]} {count}/{rows.length}
                    </button>
                  )
                })}
              </div>
            ) : (
              <p className="text-xs text-zinc-400">
                No provider suggestions yet. Find another match or edit fields below.
              </p>
            )}
            {available.length > 0 && (
              <button
                type="button"
                className={comparing ? 'source-chip' : 'secondary'}
                aria-pressed={comparing}
                onClick={() => {
                  setComparing((v) => !v)
                  setEditing(-1)
                }}
              >
                Compare sources
              </button>
            )}
          </div>

          {/* Album Fields (Screen 1) or Side-by-Side Matrix (Screen 2) */}
          {fetching ? (
            <div
              className="rounded-lg border border-white/10 bg-[#141518] divide-y divide-white/[0.06]"
              role="status"
              aria-label="Searching providers"
            >
              <div className="flex items-center gap-2 px-4 py-3 text-xs text-zinc-400">
                <Loader2 className="w-3.5 h-3.5 animate-spin shrink-0" aria-hidden="true" />
                <span>Searching providers…</span>
              </div>
              {rows.slice(0, 6).map((r, i) => (
                <div key={i} className="flex items-center gap-4 px-4 py-3">
                  <span className="w-28 shrink-0 text-xs font-medium text-zinc-400">{r.label}</span>
                  <div className="h-3.5 w-48 rounded bg-white/[0.06]" aria-hidden="true" />
                </div>
              ))}
            </div>
          ) : comparing && available.length > 0 ? (
            renderCompareAlbumMatrix()
          ) : (
            <div className="rounded-lg border border-white/10 bg-[#141518] divide-y divide-white/[0.06]">
              {rows.slice(0, 6).map(renderAlbumRow)}
            </div>
          )}

          {/* Tracks Section */}
          <div className="mt-6">
            <div className="flex items-center gap-4 border-b border-white/[0.08] mb-3">
              <h2 className="font-semibold text-base mr-auto pb-2">Tracks</h2>
              {rows.some(r => r.options.filename && !r.manual && r.options.filename !== r.value) && (
                <button type="button" className="text-sm text-[#E6C361] pb-2 hover:underline"
                  onClick={() => {
                    apply(rows, 'filename')
                    setTrackTab('changed')
                    setEditing(-1)
                  }}>
                  Use filenames as track titles
                </button>
              )}
              <button
                type="button"
                className={`text-xs font-medium pb-2 rounded-none border-b-2 transition-colors ${
                  trackTab === 'changed'
                    ? 'border-[#e6c257] text-[#f7d56b]'
                    : 'border-transparent text-zinc-400 hover:text-zinc-200'
                }`}
                onClick={() => setTrackTab('changed')}
              >
                Changed ({changedTracks.length})
              </button>
              <button
                type="button"
                className={`text-xs font-medium pb-2 rounded-none border-b-2 transition-colors ${
                  trackTab === 'all'
                    ? 'border-[#e6c257] text-[#f7d56b]'
                    : 'border-transparent text-zinc-400 hover:text-zinc-200'
                }`}
                onClick={() => setTrackTab('all')}
              >
                All tracks ({numbers.length})
              </button>
            </div>

            {comparing && available.length > 0 ? (
              renderCompareTracksMatrix()
            ) : visibleTracks.length === 0 ? (
              <div className="rounded-lg border border-white/10 bg-[#141518] px-4 py-3 text-sm text-zinc-400">
                No changed tracks yet.
              </div>
            ) : (
              <div className="rounded-lg border border-white/10 bg-[#141518] divide-y divide-white/[0.06]">
                {visibleTracks.map(({ number, titleIndex, artistIndex, title, artist }) => {
                  const titleDiff = title.value !== title.original
                  const artistDiff = artist.value !== artist.original
                  const artistMissing = isMissingTrackArtist(artist.value)
                  const isRowEditing = editing === titleIndex || editing === artistIndex
                  const isActiveRow =
                    Boolean(normalizedActiveTrackId) &&
                    normalizeTrackId(title.trackId) === normalizedActiveTrackId
                  return (
                    <section
                      key={title.trackId}
                      className={`px-4 py-2.5 transition-colors ${isActiveRow ? 'bg-white/[0.04]' : ''}`}
                    >
                      <div className="flex items-center gap-2.5">
                        {renderPlayButton(title.trackId, number)}
                        <span className={`w-6 shrink-0 text-xs font-mono tabular-nums ${isActiveRow ? 'text-[#f7d56b]' : 'text-zinc-400'}`}>
                          {String(number).padStart(2, '0')}
                        </span>
                        <div className="flex-1 min-w-0 flex items-center gap-2.5 flex-wrap text-sm">
                          <span className="min-w-0">
                            {titleDiff ? (
                              <span className="inline-flex items-center gap-1.5 flex-wrap">
                                <span className="line-through text-zinc-400">{title.original}</span>
                                <span className="text-zinc-400">→</span>
                                <span className="album-review-diff-chip">{title.value}</span>
                              </span>
                            ) : (
                              <span className="text-zinc-100">{title.value}</span>
                            )}
                          </span>
                          <span className="text-zinc-500" aria-hidden="true">
                            ·
                          </span>
                          <span className="min-w-0">
                            {artistDiff ? (
                              <span className="inline-flex items-center gap-1.5 flex-wrap">
                                <span className="italic text-zinc-400 line-through">
                                  {artist.original || 'Missing'}
                                </span>
                                <span className="text-zinc-400">→</span>
                                <span className="album-review-diff-chip">{artist.value}</span>
                              </span>
                            ) : artistMissing ? (
                              <span className="text-amber-300 text-xs font-medium">
                                Add singer
                              </span>
                            ) : (
                              <span className="text-zinc-400">{artist.value}</span>
                            )}
                          </span>
                        </div>
                        <button
                          type="button"
                          className="p-2 rounded-lg text-zinc-400 hover:text-zinc-100 shrink-0"
                          aria-expanded={isRowEditing}
                          aria-label={`Edit track ${number}`}
                          title={isRowEditing ? 'Close track editor' : 'Edit track'}
                          onClick={() => openEditor(artistIndex, artist.value)}
                        >
                          {isRowEditing ? (
                            <X className="w-3.5 h-3.5" aria-hidden="true" />
                          ) : (
                            <Pencil className="w-3.5 h-3.5" aria-hidden="true" />
                          )}
                        </button>
                      </div>
                      {isRowEditing && (
                        <div className="mt-2.5 space-y-2">
                          <div className="flex gap-2">
                            <button
                              type="button"
                              className={editing === titleIndex ? 'source-chip' : 'secondary'}
                              aria-pressed={editing === titleIndex}
                              onClick={() => {
                                setManual(title.value)
                                setEditing(titleIndex)
                              }}
                            >
                              Track title
                            </button>
                            <button
                              type="button"
                              className={editing === artistIndex ? 'source-chip' : 'secondary'}
                              aria-pressed={editing === artistIndex}
                              onClick={() => {
                                setManual(artist.value)
                                setEditing(artistIndex)
                              }}
                            >
                              Track artist
                            </button>
                          </div>
                          {renderEditor(rows[editing])}
                        </div>
                      )}
                    </section>
                  )
                })}
              </div>
            )}
          </div>

          {recovery && <div className="mt-4">{recovery}</div>}

          {/* Sticky Footer */}
          <footer className="album-review-footer flex items-center justify-between gap-3 flex-wrap">
            <div className="flex items-center gap-2 flex-wrap">
              {onReviewLater && (
                <button type="button" className="text-sm text-zinc-400" onClick={onReviewLater}>
                  Review later
                </button>
              )}
              {reset && (
                <button
                  type="button"
                  className="secondary text-sm"
                  onClick={() => {
                    reset()
                    setEditing(-1)
                  }}
                >
                  Undo last edit
                </button>
              )}
            </div>
            <div className="flex items-center gap-3 flex-wrap justify-end">
              {pending > 0 && (
                <span className="text-xs text-amber-200">
                  {pending} missing {pending === 1 ? 'singer' : 'singers'}
                </span>
              )}
              <span className="text-xs text-zinc-400" role="status">
                {blocked || (fetching ? 'Finding matches…' : 'Original files unchanged')}
              </span>
              {onStopPlayback && (
                <button
                  type="button"
                  className="secondary text-xs px-2.5 py-1"
                  onClick={onStopPlayback}
                >
                  Stop playback
                </button>
              )}
              <button
                type="button"
                className="primary"
                disabled={fetching || !changed.size || !!blocked}
                onClick={() => save(rows)}
              >
                {applyLabel}
              </button>
            </div>
          </footer>
        </div>
      </div>
    </div>
  )
}

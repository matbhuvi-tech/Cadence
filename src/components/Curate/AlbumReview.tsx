import { isMissingTrackArtist } from '../../core/taxonomyUtils'
import { useState, type ReactNode } from 'react'
import { Disc, Image as ImageIcon } from 'lucide-react'
import { sources, type Choice, type Provider } from './albumChoices'
import { CurateArtworkThumbnail } from './CurateArtworkThumbnail'

type Props = {
  rows: Choice[]
  numbers: number[]
  suggest: () => void
  assist: ReactNode
  history: () => void
  apply: (rows: Choice[], provider: Provider | 'manual', manual?: string) => void
  save: () => void
  blocked: string
  busy: boolean
  fetching: boolean
  reset?: () => void
  onReviewLater?: () => void
  recovery?: ReactNode
}
const providers = Object.keys(sources) as Provider[]
function display(row: Choice, value: string, busy: boolean) {
  if (!value) return 'Missing'
  if (row.key !== 'coverArt') return value
  return busy ? (
    'Artwork'
  ) : (
    <CurateArtworkThumbnail src={value} alt="Album cover" className="w-16 h-16 rounded-lg" />
  )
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
  recovery,
}: Props) {
  const [showAll, setShowAll] = useState(false)
  const [source, setSource] = useState<Provider>()
  const [mode, setMode] = useState<'edit' | 'assist' | 'review'>('edit')
  const [editing, setEditing] = useState(-1)
  const [manual, setManual] = useState('')
  const review = mode === 'review'
  const changed = new Set(rows.filter((r) => r.explicit && r.value !== r.original))
  const available = providers.filter((p) => p !== 'local' && rows.some((r) => r.options[p]))
  const preview = source && available.includes(source) ? source : undefined
  const previewTotal = preview ? rows.filter((r) => r.options[preview]).length : 0
  const offered = rows.filter(
    (r) => preview && r.options[preview] && r.options[preview] !== r.original && !r.explicit,
  )
  const value = (r: Choice) =>
    (preview && !r.explicit && r.options[preview] !== r.original && r.options[preview]) || r.value
  const pending = rows.filter((r) => r.key === 'artists' && isMissingTrackArtist(value(r))).length
  const coverRow = rows[5]
  const coverValue = coverRow ? value(coverRow) : ''
  const editor = (r: Choice) => {
    const list = providers.filter((p) => r.options[p])
    return (
      <div className="mt-3 rounded-xl bg-white/5 p-4">
        {list.map((p) => (
          <button
            className="flex w-full gap-4 items-center text-left"
            key={p}
            onClick={() => {
              apply([r], p)
              setEditing(-1)
            }}
          >
            <span className="w-32">{sources[p]}</span>
            {display(r, r.options[p]!, busy)}
          </button>
        ))}
        {r.citation && <p className="break-all text-xs text-zinc-400">Wikimedia · {r.citation}</p>}
        <form
          className="flex gap-2 mt-2"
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
            pattern={r.key === 'year' ? '[1-9][0-9]{3}' : r.key === 'coverArt' ? 'https://.+' : undefined}
            placeholder={r.key === 'coverArt' ? 'HTTPS image URL' : r.label}
            value={manual}
            onChange={(e) => setManual(e.target.value)}
          />
          <button type="submit" className="primary" disabled={!manual.trim()}>Apply</button>
        </form>
      </div>
    )
  }
  const compact = (r: Choice, i: number) => {
    const text = value(r)
    const missing = r.key === 'artists' ? isMissingTrackArtist(text) : !text
    return (
      <button
        className="text-left flex-1 min-w-0 truncate"
        key={i}
        aria-label={r.label + ' ' + r.trackId}
        aria-expanded={editing === i}
        title={text || r.label}
        disabled={!!preview}
        onClick={() => {
          setManual(text)
          setEditing(editing === i ? -1 : i)
        }}
      >
        <span className={missing || text !== r.original ? 'text-amber-200' : ''}>
          {missing ? (r.key === 'artists' ? 'Add singer' : 'Add title') : text}
        </span>
      </button>
    )
  }
  const field = (r: Choice, i: number) => {
    const current = value(r)
    const list = providers.filter((p) => r.options[p])
    if (review && !changed.has(r)) return null
    return (
      <div key={i} className="border-b border-white/10 py-3">
        <div className="flex items-center gap-4">
          <span className="w-28 shrink-0 text-zinc-400">{r.label}</span>
          <div className="flex flex-1 gap-3 items-center flex-wrap break-words">
            {current !== r.original && <span className="text-zinc-500">{display(r, r.original, busy)} →</span>}
            <strong className={current !== r.original ? 'text-amber-200' : 'font-medium'}>
              {display(r, current, busy)}
            </strong>
            {!review && (
              <small className="text-zinc-400">
                {list
                  .filter((p) => p !== 'local' && r.options[p] === current)
                  .map((p) => sources[p])
                  .join(' · ') || (r.explicit ? 'Your choice' : current ? '' : 'No suggestion')}
              </small>
            )}
          </div>
          {!review && !preview && (
            <button
              aria-expanded={editing === i}
              aria-label={r.trackId ? 'Close editor' : r.label + ' album'}
              onClick={() => {
                setManual(current)
                setEditing(editing === i ? -1 : i)
              }}
            >
              {editing === i ? 'Close' : list.some((p) => p !== 'local') ? 'Compare' : 'Edit'}
            </button>
          )}
        </div>
        {!review && editing === i && !preview && editor(r)}
      </div>
    )
  }
  const showTracksHeading = !review || rows.some((r) => r.trackId && changed.has(r))
  const trackEntries = numbers
    .map((number, i) => {
      const index = 6 + i * 2
      const title = rows[index]
      const artist = rows[index + 1]
      if (review && !changed.has(title) && !changed.has(artist)) return null
      if (!review) {
        if (
          !showAll &&
          i >= 4 &&
          !isMissingTrackArtist(value(artist)) &&
          !changed.has(title) &&
          !changed.has(artist) &&
          !preview
        )
          return null
        return (
          <section key={title.trackId} className="py-1.5">
            <div className="flex items-center gap-2">
              <span className="w-8 text-zinc-400">{String(number || i + 1).padStart(2, '0')}</span>
              {compact(title, index)}
              <span className="text-zinc-500">·</span>
              {compact(artist, index + 1)}
            </div>
            {(editing === index || editing === index + 1) && field(rows[editing], editing)}
          </section>
        )
      }
      return (
        <section key={title.trackId} className="flex gap-4">
          <span className="w-8 text-zinc-400 pt-4">{number || i + 1}</span>
          <div className="flex-1">
            {review && !changed.has(title) && <p className="pt-4">{title.value}</p>}
            {field(title, index)}
            {field(artist, index + 1)}
          </div>
        </section>
      )
    })
    .filter(Boolean)
  return (
    <div className="album-review-shell">
      <div className="album-review-grid">
        <aside className="album-review-art">
          <div className="album-art-canvas">
            <div className="album-art-canvas-inner">
              {!busy ? (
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
          {!review && !preview && coverRow && (
            <div className="mt-3">
              <button
                className="flex items-center gap-2 text-sm text-zinc-300"
                aria-expanded={editing === 5}
                aria-label="Change cover"
                onClick={() => {
                  setManual(coverValue)
                  setEditing(editing === 5 ? -1 : 5)
                }}
              >
                <ImageIcon className="w-4 h-4" aria-hidden="true" />
                <span>{editing === 5 ? 'Close cover editor' : 'Change cover'}</span>
              </button>
              {editing === 5 && editor(coverRow)}
            </div>
          )}
          <h2 className="mt-4 text-lg font-semibold leading-snug text-zinc-100 break-words">
            {rows[0].value || 'Untitled album'}
          </h2>
          <p className="mt-1 text-sm text-zinc-400">
            {[rows[2].value || rows[1].value, rows[3].value, numbers.length + ' tracks']
              .filter(Boolean)
              .join(' · ')}
          </p>
        </aside>

        <div className="album-review-details min-w-0">
          <div className="flex items-center gap-2 flex-wrap mb-5">
            <h1 className="text-2xl font-semibold mr-auto">
              {review ? 'Review changes' : 'Album review'}
            </h1>
            <button type="button" className="secondary" onClick={history}>History</button>
            {!review && (
              <button
                type="button"
                className="secondary"
                onClick={() => {
                  setMode(mode === 'assist' ? 'edit' : 'assist')
                  setSource(undefined)
                  setEditing(-1)
                }}
              >
                {mode === 'assist' ? 'Close search' : 'Find another match'}
              </button>
            )}
          </div>
          {mode === 'assist' && assist}
          {!review && (
            <div className="rounded-xl bg-[#1c1d20] p-4 mb-2">
              <div className="flex gap-2 items-center flex-wrap">
                <strong className="mr-auto">Album source</strong>
                {available.some((p) => p !== 'wikimedia') && !preview && (
                  <button type="button" className="secondary" onClick={suggest}>Use Cadence suggestions</button>
                )}
                {available.map((p) => (
                  <button
                    type="button"
                    className="source-chip"
                    key={p}
                    aria-pressed={preview === p}
                    onClick={() => {
                      setSource(preview === p ? undefined : p)
                      setEditing(-1)
                    }}
                  >
                    {sources[p]} · {rows.filter((r) => r.options[p]).length}
                  </button>
                ))}
              </div>
              {reset && !preview && (
                <button
                  type="button"
                  className="secondary mt-3"
                  onClick={() => {
                    reset()
                    setEditing(-1)
                  }}
                >
                  Undo last edit
                </button>
              )}
              {preview ? (
                <div className="mt-3 flex gap-3 items-center">
                  <span className="mr-auto">
                    {offered.length > 0
                      ? `${offered.length} new ${offered.length === 1 ? 'field' : 'fields'}. Keeps your edits and fills only where the source has data.`
                      : `All ${previewTotal} ${previewTotal === 1 ? 'field' : 'fields'} from ${sources[preview]} already match or are already applied.`}
                  </span>
                  <button type="button" className="secondary" onClick={() => setSource(undefined)}>
                    {offered.length > 0 ? 'Cancel' : 'Close'}
                  </button>
                  {offered.length > 0 && (
                    <button
                      type="button"
                      className="primary"
                      onClick={() => {
                        apply(rows, preview)
                        setSource(undefined)
                      }}
                    >
                      Use {sources[preview]}
                    </button>
                  )}
                </div>
              ) : (
                <p className="mt-2 text-zinc-400">
                  {available.length
                    ? 'Preview a source across the album, or edit individual values.'
                    : 'No provider suggestions yet. Find another match or edit the missing details below.'}
                </p>
              )}
            </div>
          )}
          {review && <p>Only selected changes are staged in Cadence. Writing file tags requires a separate commit.</p>}
          {rows.slice(0, 5).map(field)}
          {review && coverRow && field(coverRow, 5)}
        </div>

        <div className="album-review-tracks min-w-0">
          {showTracksHeading && (
            <div className="flex items-center gap-3 mb-3">
              <h2 className="font-semibold mr-auto">Tracks</h2>
              {!review && numbers.length > 4 && !preview && (
                <button onClick={() => setShowAll(!showAll)}>
                  {showAll ? 'Show highlights' : 'View all ' + numbers.length + ' tracks'}
                </button>
              )}
            </div>
          )}
          {trackEntries.length > 0 && (
            <div className="rounded-xl border border-white/10 bg-[#141518] px-3 divide-y divide-white/10">
              {trackEntries}
            </div>
          )}
          <div className="mt-4 rounded-xl border border-white/10 bg-[#16171b] p-4 flex flex-col gap-3">
            <div className="flex items-center gap-3 flex-wrap text-sm text-zinc-400">
              <span className="mr-auto" role="status">
                {blocked ||
                  (fetching ? 'Finding matches…' : changed.size + ' selected changes · Original files unchanged')}
              </span>
              {pending > 0 && (
                <span className="text-amber-200">
                  {pending} missing {pending === 1 ? 'singer' : 'singers'}
                </span>
              )}
            </div>
            <div className="flex items-center gap-2 flex-wrap justify-end">
              {onReviewLater && (
                <button className="mr-auto" onClick={onReviewLater}>
                  Review later
                </button>
              )}
              {review && <button type="button" className="secondary" onClick={() => setMode('edit')}>Back to editing</button>}
              <button
                className="primary"
                disabled={!!preview || fetching || !changed.size || (review && !!blocked)}
                onClick={() => {
                  if (review) save()
                  else {
                    setEditing(-1)
                    setMode('review')
                    document.querySelector('.journey main')?.parentElement?.scrollTo?.(0, 0)
                  }
                }}
              >
                {review ? 'Save in Cadence' : 'Review changes'}
              </button>
            </div>
          </div>
          {recovery}
        </div>
      </div>
    </div>
  )
}

import { isMissingTrackArtist } from '../../core/taxonomyUtils'
import { useState, type ReactNode } from 'react'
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
  const offered = rows.filter(
    (r) => preview && r.options[preview] && r.options[preview] !== r.original && !r.explicit,
  )
  const value = (r: Choice) =>
    (preview && !r.explicit && r.options[preview] !== r.original && r.options[preview]) || r.value
  const pending = rows.filter((r) => r.key === 'artists' && isMissingTrackArtist(value(r))).length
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
        {!review && editing === i && !preview && (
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
              <button disabled={!manual.trim()}>Apply</button>
            </form>
          </div>
        )}
      </div>
    )
  }
  return (
    <>
      <div className="flex items-center gap-2 flex-wrap my-5">
        {!busy && rows[5].value && display(rows[5], rows[5].value, busy)}
        <div className="mr-auto">
          <small className="text-zinc-400">{review ? 'Review changes' : 'Album review'}</small>
          <h1 className="text-2xl font-semibold">{rows[0].value || 'Untitled album'}</h1>
          <p className="text-zinc-400">
            {[rows[2].value || rows[1].value, rows[3].value, numbers.length + ' tracks']
              .filter(Boolean)
              .join(' · ')}
          </p>
        </div>
        <button onClick={history}>History</button>
        {!review && (
          <button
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
        <div className="rounded-xl bg-[#1c1d20] p-4">
          <div className="flex gap-2 items-center flex-wrap">
            <strong className="mr-auto">Album source</strong>
            {available.some((p) => p !== 'wikimedia') && !preview && (
              <button onClick={suggest}>Use Cadence suggestions</button>
            )}
            {available.map((p) => (
              <button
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
                {offered.length} available fields. Keeps your edits and fills only where the source has data.
              </span>
              <button onClick={() => setSource(undefined)}>Cancel</button>
              <button
                className="primary"
                disabled={!offered.length}
                onClick={() => {
                  apply(rows, preview)
                  setSource(undefined)
                }}
              >
                Use {sources[preview]}
              </button>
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
      {rows.slice(0, 6).map(field)}
      {(!review || rows.some((r) => r.trackId && changed.has(r))) && (
        <h2 className="mt-7 font-semibold">Tracks</h2>
      )}
      {numbers.map((number, i) => {
        const index = 6 + i * 2,
          title = rows[index],
          artist = rows[index + 1]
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
            <section key={title.trackId} className="border-b border-white/10 py-1">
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
      })}
      {!review && numbers.length > 4 && !preview && (
        <button onClick={() => setShowAll(!showAll)}>
          {showAll ? 'Show highlights' : 'View all ' + numbers.length + ' tracks'}
        </button>
      )}
      <footer className="sticky bottom-0 py-4 bg-[#101113] border-t border-white/10 flex items-center gap-3 flex-wrap">
        <span className="mr-auto" role="status">
          {blocked ||
            (fetching ? 'Finding matches…' : changed.size + ' selected changes · Original files unchanged')}
        </span>
        {review && <button onClick={() => setMode('edit')}>Back to editing</button>}
        {pending > 0 && (
          <span>
            {pending} missing {pending === 1 ? 'singer' : 'singers'}
          </span>
        )}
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
      </footer>
    </>
  )
}

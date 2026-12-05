import { useMemo, useState } from 'react'
import { Check, ChevronRight, Search } from 'lucide-react'
import { genreIds, genreParents } from '../../core/genreFacet'

import type { GenreOption } from '../../core/genreFacet'

interface GenreFilterTreeProps {
  options: GenreOption[]
  selected?: string
  exact?: boolean
  onSelect: (genre?: string) => void
  onExactChange: (exact: boolean) => void
}

const chip = 'inline-flex min-h-12 items-center gap-1.5 rounded-full border border-white/10 px-3 text-xs sm:min-h-8'

export function GenreFilterTree({ options, selected, exact, onSelect, onExactChange }: GenreFilterTreeProps) {
  const [path, setPath] = useState<string[]>([])
  const [query, setQuery] = useState('')
  const { roots, children, labels } = useMemo(() => {
    const labels = new Map(options.map(option => [option.id, option.label]))
    const children = new Map<string, string[]>()
    const roots: string[] = []
    for (const id of labels.keys()) {
      const parents = genreParents(id).filter(parent => parent !== id && labels.has(parent))
      if (parents.length === 0) roots.push(id)
      for (const parent of parents) children.set(parent, [...(children.get(parent) ?? []), id])
    }
    return { roots, children, labels }
  }, [options])
  const selectedId = selected ? genreIds([selected])[0] : undefined
  const visiblePath = path.filter(id => labels.has(id))
  const current = visiblePath[visiblePath.length - 1]
  const normalizedQuery = query.trim().toLowerCase()
  const aliasMatch = normalizedQuery ? genreIds([normalizedQuery])[0] : undefined
  const results = normalizedQuery
    ? [...labels.keys()].filter(id => id.includes(normalizedQuery) || id === aliasMatch)
    : []
  const subgenres = (children.get(current) ?? []).filter(id => !visiblePath.includes(id))

  const counts = useMemo(() => new Map(options.map(option => [option.id, option])), [options])

  function countBadge(id: string) {
    const option = counts.get(id)
    if (!option) return null
    const count = exact && id !== 'other' ? option.directCount : option.branchCount
    return (
      <span
        aria-label={count + (count === 1 ? ' album' : ' albums')}
        className="inline-flex min-w-7 shrink-0 justify-center rounded-full bg-zinc-800 px-1.5 py-0.5 text-[10px] font-medium tabular-nums text-zinc-200"
      >
        {count}
      </span>
    )
  }

  function filterButton(id: string, label = labels.get(id)) {
    const active = selectedId === id
    return (
      <button
        key={id}
        type="button"
        aria-pressed={active}
        onClick={() => onSelect(active ? undefined : labels.get(id))}
        className={chip + (active ? ' border-amber-400/50 bg-amber-400/20 text-amber-100' : ' bg-white/5 text-zinc-300 hover:bg-white/10')}
      >
        {active && <Check aria-hidden="true" className="h-3.5 w-3.5" />}
        {label}
        {id !== current && countBadge(id)}
      </button>
    )
  }

  return (
    <section aria-label="Genre filters" className="min-w-0 rounded-xl border border-amber-300/20 bg-zinc-950/30">
      <div className="flex flex-wrap items-center gap-x-4 gap-y-1 border-b border-white/10 p-2 sm:px-3">
        <label className="relative min-w-36 flex-1">
          <Search aria-hidden="true" className="absolute left-3 top-1/2 h-4 w-4 -translate-y-1/2 text-zinc-400" />
          <input
            type="search"
            aria-label="Search genres and aliases"
            placeholder="Search genres and aliases"
            value={query}
            onChange={event => setQuery(event.target.value)}
            className="min-h-12 w-full rounded-lg border border-white/10 bg-white/5 pl-9 pr-3 text-sm text-white placeholder:text-zinc-400 sm:min-h-8"
          />
        </label>
        <label className="flex min-h-12 items-center gap-2 whitespace-nowrap text-xs text-zinc-200 sm:min-h-8">
          <input type="checkbox" className="accent-amber-400" checked={!exact} onChange={event => onExactChange(!event.target.checked)} />
          Include subgenres
        </label>
      </div>

      {normalizedQuery ? (
        <div className="flex max-h-44 flex-wrap items-start gap-2 overflow-y-auto p-3">
          {results.length ? results.map(id => filterButton(id)) : <p className="text-xs text-zinc-400">No genres match your search.</p>}
        </div>
      ) : (
        <div className="grid min-w-0 sm:grid-cols-[minmax(8rem,1fr)_minmax(0,3fr)]">
          <nav aria-label="Browse genres" className="flex max-h-48 gap-1 overflow-auto border-b border-white/10 p-2 sm:flex-col sm:border-b-0 sm:border-r">
            {roots.map(id => (
              <button
                key={id}
                type="button"
                aria-label={'Browse ' + labels.get(id) + ' genre'}
                aria-current={visiblePath[0] === id ? 'true' : undefined}
                onClick={() => setPath([id])}
                className={'flex min-h-12 shrink-0 items-center justify-between gap-2 rounded-lg px-3 text-left text-xs sm:min-h-8 ' + (visiblePath[0] === id ? 'bg-amber-400/15 text-amber-100' : 'text-zinc-300 hover:bg-white/10')}
              >
                {!!children.get(id)?.length && <ChevronRight aria-hidden="true" className="h-3.5 w-3.5 shrink-0" />}
                <span className="flex-1">{labels.get(id)}</span>
                {countBadge(id)}
              </button>
            ))}
          </nav>
          <div className="max-h-48 min-w-0 overflow-auto p-3">
            {current ? (
              <>
                {visiblePath.length > 1 && (
                  <button type="button" onClick={() => setPath(visiblePath.slice(0, -1))} className="mb-2 min-h-12 text-xs text-amber-200 sm:min-h-8">
                    ← {labels.get(visiblePath[visiblePath.length - 2])}
                  </button>
                )}
                <div className="flex flex-wrap items-center gap-2">
                  <h3 className="mr-1 text-sm font-semibold text-white">{labels.get(current)}</h3>
                  {countBadge(current)}
                  {filterButton(current, selectedId === current ? 'Selected' : 'Filter by ' + labels.get(current))}
                </div>
                {subgenres.length > 0 && (
                  <ul aria-label="Subgenres" className="mt-2 flex flex-wrap gap-2">
                    {subgenres.map(id => (
                      <li key={id} className="inline-flex items-center gap-0.5">
                        {filterButton(id)}
                        {!!children.get(id)?.length && (
                          <button
                            type="button"
                            aria-label={'Browse ' + labels.get(id) + ' subgenres'}
                            onClick={() => setPath([...visiblePath, id])}
                            className="inline-flex min-h-12 min-w-12 items-center justify-center rounded-lg text-zinc-300 hover:bg-white/10 sm:min-h-8 sm:min-w-8"
                          >
                            <ChevronRight aria-hidden="true" className="h-4 w-4" />
                          </button>
                        )}
                      </li>
                    ))}
                  </ul>
                )}
              </>
            ) : (
              <p className="text-xs text-zinc-400">Choose a genre to see its filter options.</p>
            )}
          </div>
        </div>
      )}
    </section>
  )
}

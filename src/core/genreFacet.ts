import parents from './genreTree'

const aliases = new Map([
  ['prog rock', 'progressive rock'],
  ['psych rock', 'psychedelic rock'],
])

export function genreIds(tags: string | string[] | null | undefined): string[] {
  const values = Array.isArray(tags) ? tags : (tags ?? '').split(/[,;|]/)
  return [...new Set(values.map(value => {
    const key = value.trim().normalize('NFC').toLowerCase()
    return aliases.get(key) ?? key
  }).filter(key => key && key !== 'unclassified' && key !== 'library import'))]
}

export function genreParents(id: string): string[] {
  if (id === 'other') return []
  return Object.prototype.hasOwnProperty.call(parents, id) ? parents[id] : ['other']
}

function branch(id: string): Set<string> {
  const result = new Set([id])
  const pending = [id]
  while (pending.length) {
    const current = pending.pop()!
    for (const parent of genreParents(current)) {
      if (result.has(parent)) continue
      result.add(parent)
      pending.push(parent)
    }
  }
  return result
}

function genreLabel(id: string): string {
  return id.replace(/(^|\s)\p{L}/gu, letter => letter.toUpperCase())
}

export const canonicalGenreLabels = Object.keys(parents)
  .filter(id => id !== 'other')
  .map(genreLabel)
  .sort((a, b) => a.localeCompare(b))

export interface GenreOption {
  id: string
  label: string
  directCount: number
  branchCount: number
}

export function genreOptions(albums: Iterable<string | string[] | null | undefined>): GenreOption[] {
  const options = new Map<string, GenreOption>()
  function getOption(id: string): GenreOption {
    let option = options.get(id)
    if (!option) {
      option = {
        id,
        label: genreLabel(id),
        directCount: 0,
        branchCount: 0,
      }
      options.set(id, option)
    }
    return option
  }

  const branches = new Map<string, Set<string>>()
  for (const tags of albums) {
    const membership = new Set<string>()
    for (const id of genreIds(tags)) {
      getOption(id).directCount++
      let ancestors = branches.get(id)
      if (!ancestors) {
        ancestors = branch(id)
        branches.set(id, ancestors)
      }
      for (const ancestor of ancestors) membership.add(ancestor)
    }
    for (const id of membership) getOption(id).branchCount++
  }
  return [...options.values()].sort((a, b) => a.label.localeCompare(b.label))
}

export function matchesGenre(tags: string | string[] | null | undefined, selection: string, exact = false): boolean {
  const target = genreIds([selection])[0]
  return genreIds(tags).some(id => exact && target !== 'other' ? id === target : branch(id).has(target))
}

import type { EnrichmentReviewItem } from './coreProtocol'
import type { CatalogProblemSummary, CurateAlbumSummary, CurateFilterState, CurateProblemCategoryId } from './curatePriorities'

const fieldByCategory: Record<CurateProblemCategoryId, string[]> = {
  cd_rip_suffix: ['album'], artist_as_album_title: ['album'],
  placeholder_track_titles: ['track_title'], missing_track_artist: ['track_artist'],
  track_artist_copied_from_album: ['track_artist'], featured_artist_missing_from_tag: ['track_artist'],
  missing_track_year: ['track_year'], missing_track_genre: ['track_genre'],
  missing_release_year: ['release_year', 'year'], missing_album_genre: ['release_genre', 'genre'],
  missing_artist_and_composer: ['album_artist', 'composer'],
  missing_cover_art: ['cover_art'], compilation_missing_original_album: ['original_album'],
  multi_soundtrack_missing_provenance: ['provenance'], duplicate_editions_missing_note: ['edition_note'],
}

export const reviewDispositions = ['needs_review', 'no_match', 'failed', 'pending', 'auto_applied', 'user_locked', 'not_evaluated', 'artist_review'] as const
export type ReviewDisposition = typeof reviewDispositions[number]

export function selectCurateQueue<T extends CurateAlbumSummary>(
  albums: readonly T[], summary: CatalogProblemSummary, filter: CurateFilterState,
  review: readonly EnrichmentReviewItem[], dispositions: readonly ReviewDisposition[], search: string, searchIndex?: ReadonlyMap<string,string>, includeAll = false, matchAll = false,
) {
  const byRelease = new Map<string, EnrichmentReviewItem[]>()
  const query = search.trim().normalize('NFKC').toLowerCase()
  for (const item of review) {
    const group = byRelease.get(item.releaseId)
    if (group) group.push(item)
    else byRelease.set(item.releaseId, [item])
  }
  const matchesDisposition = (item: EnrichmentReviewItem) => dispositions.includes(item.status as ReviewDisposition) ||
    (dispositions.includes('artist_review') && item.field === 'track_artist' && item.status === 'needs_review')
  const issueScope = filter.categories.length > 0 || filter.priorities.length > 0
  const rows = albums.flatMap(album => {
    if (filter.selectedAlbumIdFilter && filter.selectedAlbumIdFilter !== album.id) return []
    if (query && !(searchIndex?.get(album.id) ?? album.title).normalize('NFKC').toLowerCase().includes(query)) return []
    const evidence = byRelease.get(album.id.replace(/^core_rel_/, '')) ?? []
    const affectedTracks = new Set<string>()
    const relevantEvidence = new Set<EnrichmentReviewItem>()
    const problems = (summary.albumProblems.get(album.id) ?? []).flatMap(problem => {
      if (filter.priorities.length && !filter.priorities.includes(problem.priority)) return []
      if (filter.categories.length && !filter.categories.includes(problem.categoryId)) return []
      const matched = (id?: string) => {
        const fields = fieldByCategory[problem.categoryId]
        const records = evidence.filter(item => (item.trackId ?? undefined) === id && fields.includes(item.field))
        const selected = dispositions.length ? records.filter(matchesDisposition) : records
        for (const item of selected) relevantEvidence.add(item)
        return !dispositions.length || selected.length > 0 ||
          (!records.length && dispositions.includes('not_evaluated'))
      }
      if (!problem.affectedTrackIds) return matched() ? [problem] : []
      const ids = problem.affectedTrackIds.filter(id => matched(id))
      for (const id of ids) affectedTracks.add(id)
      return ids.length ? [{ ...problem, affectedTrackIds: ids }] : []
    })
    if (matchAll && !filter.categories.every(id => problems.some(problem => problem.categoryId === id))) return []
    if (!issueScope) {
      for (const item of evidence) {
        const wanted = dispositions.length ? matchesDisposition(item) :
          ['needs_review', 'no_match', 'failed', 'pending'].includes(item.status)
        if (wanted) {
          relevantEvidence.add(item)
          if (item.trackId) affectedTracks.add(item.trackId)
        }
      }
    }
    if ((!includeAll || issueScope || dispositions.length) && !problems.length && !relevantEvidence.size) return []
    return [{
      album, problems, affectedTracks, evidence: [...relevantEvidence],
      priority: problems.map(problem => problem.priority).sort()[0] ?? 'P4',
    }]
  })
  rows.sort((a, b) => a.priority.localeCompare(b.priority) ||
    b.affectedTracks.size - a.affectedTracks.size ||
    a.album.title.normalize('NFKC').localeCompare(b.album.title.normalize('NFKC')) ||
    a.album.id.localeCompare(b.album.id))
  return { rows, albums: rows.map(row => row.album), affectedTrackCount: new Set(rows.flatMap(row => [...row.affectedTracks])).size }
}

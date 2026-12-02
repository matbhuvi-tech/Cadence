import { expect, it } from 'vitest'
import { filterAndSortReleases } from './catalogFilters'
import type { DbRelease } from '../../types/remote'

it('filters albums by composer without confusing the album artist', () => {
  const releases = [
    { id: 'a', title: 'A', artistCredit: 'Singer', composerName: 'Composer A' },
    { id: 'b', title: 'B', artistCredit: 'Composer A', composerName: 'Composer B' },
  ] as DbRelease[]
  expect(filterAndSortReleases(releases, '', { composer: 'Composer A' }, 'title_asc').map(r => r.id)).toEqual(['a'])
})

it('matches composer, performer and mastering on the same album track', () => {
  const releases = [{ id: 'a', title: 'A', artistCredit: 'Artists', composerName: 'One', trackFacets: [
    { composer: 'One', performer: 'Singer A', dr: 8 },
    { composer: 'Two', performer: 'Singer B', dr: 15 },
  ] }] as unknown as DbRelease[]
  expect(filterAndSortReleases(releases, '', { composer: 'Two', performer: 'Singer B', mastering: 'audiophile_dr14' }, 'title_asc')).toHaveLength(1)
  expect(filterAndSortReleases(releases, '', { composer: 'One', performer: 'Singer B' }, 'title_asc')).toHaveLength(0)
})

it('includes old and undated releases in era filters', async () => {
  const { matchesReleaseEra } = await import('./catalogFilters')
  expect(matchesReleaseEra(1942, '1940s')).toBe(true)
  expect(matchesReleaseEra(null, 'Unknown year')).toBe(true)
  expect(matchesReleaseEra(1942, 'Unknown year')).toBe(false)
})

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

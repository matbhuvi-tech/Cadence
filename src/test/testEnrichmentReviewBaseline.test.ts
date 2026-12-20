import { expect, test } from 'vitest'
import { DEFAULT_PRIORITY_SETTINGS, evaluateCatalogProblems, filterAndRankCurateAlbums,
  resolveFilterTransition } from '../core/curatePriorities'
import { reviewFixture } from './enrichmentReviewFixture'

test('R1 counts distinct affected IDs and separates artist attempts from open issues', () => {
  const { releases, raw, tracks, artistReviews, overlays } = reviewFixture()
  const summary = evaluateCatalogProblems(tracks, releases, DEFAULT_PRIORITY_SETTINGS)
  const albums = filterAndRankCurateAlbums(releases, summary, {
    priorities: ['P0'], categories: ['placeholder_track_titles'],
  })
  expect(albums).toHaveLength(23)
  expect(tracks).toHaveLength(171)
  expect(summary.categoryCounts.placeholder_track_titles).toEqual({ count: 147, unit: 'tracks' })
  expect(summary.priorityAlbumCounts.P0).toBe(23)
  expect(summary.priorityAlbumCounts.P1).toBe(23)
  expect(summary.totalActionableAlbums).toBe(23)
  const problems = [...summary.albumProblems.values()].flat()
  const affected = (category: string) => new Set(problems.flatMap(problem =>
    problem.categoryId === category ? problem.affectedTrackIds ?? [] : []))
  const titles = affected('placeholder_track_titles')
  const missing = affected('missing_track_artist')
  expect(missing.size).toBe(32)
  expect(artistReviews.filter(id => missing.has(id))).toEqual(['r0-0', 'r0-7', 'r2-0'])
  expect(artistReviews.filter(id => titles.has(id) && missing.has(id))).toEqual(['r2-0'])
  expect(raw[0].title).toBe('Track 1')
  expect(tracks[0].title).toBe('Overture')
  expect(overlays[0].locked).toBe(true)
  expect(raw[8].artistCredit).toBe('')
  expect(tracks[8].artistCredit).toBe('Soloist')
  expect(overlays[1].locked).toBe(false)
})

test('R2 legacy empty filter resets to the full queue (baseline reproduction)', () => {
  const { releases, tracks } = reviewFixture()
  const summary = evaluateCatalogProblems(tracks, releases, DEFAULT_PRIORITY_SETTINGS)
  const result = resolveFilterTransition(releases, summary,
    { priorities: ['P0'], categories: ['missing_track_artist'] }, 'filter_change')
  expect(result.filteredAlbums).toHaveLength(23)
  expect(result.filter.categories).toEqual([])
})

test('model-free detector and review queue timing on the sanitized fixture', () => {
  const { tracks, releases } = reviewFixture()
  const samples: number[] = []
  for (let i = 0; i < 110; i++) {
    const start = performance.now()
    const summary = evaluateCatalogProblems(tracks, releases, DEFAULT_PRIORITY_SETTINGS)
    const albums = filterAndRankCurateAlbums(releases, summary, {
      priorities: ['P0'], categories: ['placeholder_track_titles'],
    })
    const elapsed = performance.now() - start
    expect(albums).toHaveLength(23)
    if (i >= 10) samples.push(elapsed)
  }
  samples.sort((a, b) => a - b)
  console.info('Synthetic detector and queue milliseconds', {
    samples: samples.length, median: (samples[49] + samples[50]) / 2, p95: samples[94],
  })
})

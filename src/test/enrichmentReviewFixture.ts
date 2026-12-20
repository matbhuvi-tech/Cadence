import type { Release, Track } from '../core/types'

// Synthetic IDs and tags only. No file access, provider calls or model setup.
export function reviewFixture() {
  const releases = Array.from({ length: 23 }, (_, i) => ({
    id: 'r' + i, title: 'Fixture ' + String(i).padStart(2, '0'),
    artistCredit: 'Ensemble', composerName: 'Composer', releaseYear: 2004,
    genreTags: ['Soundtrack'], coverArtUrl: 'fixture',
  } as Release))
  const raw = releases.flatMap(({ id }, i) =>
    Array.from({ length: i < 10 ? 8 : 7 }, (_, j) => ({
      id: id + '-' + j, releaseId: id,
      title: j < (i < 10 ? 7 : 6) ? 'Track ' + (j + 1) : 'Finale',
      artistCredit: j === 0 || j === 7 ? '' : 'Singer',
    } as Track)))
  const overlays = [
    { id: 'r0-0', field: 'title', value: 'Overture', origin: 'user', locked: true },
    { id: 'r1-0', field: 'artistCredit', value: 'Soloist', origin: 'auto', locked: false },
  ] as const
  const tracks = raw.map(track => {
    const overlay = overlays.find(row => row.id === track.id)
    return overlay ? { ...track, [overlay.field]: overlay.value } : { ...track }
  })
  const artistReviews = ['r0-0', 'r0-7', 'r2-0', 'r1-0']
  return { releases, raw, overlays, tracks, artistReviews }
}

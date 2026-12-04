import assert from 'node:assert/strict'
import { test } from 'vitest'
import {
  splitMultiArtistCredits,
  isCompoundArtistException,
  generateMonogramAvatar,
} from '../core/taxonomyUtils'
import {
  deriveCanonicalArtistDetailFromCatalog,
  deriveCanonicalArtistsFromCatalog,
} from '../core/libraryProjection'
import type { CreditRole, Release, Track } from '../core/types'

test('testArtistTokenizer', () => {

console.log('--- Testing Artist Tokenizer & Compound Safeguards ---')

// Test 1: Conflated Artists Split Correctly
const test1 = splitMultiArtistCredits('Udit Narayan, Madhushree')
console.log('Test 1 (Udit Narayan, Madhushree):', test1.map((c) => c.name))
if (test1.length !== 2 || test1[0].name !== 'Udit Narayan' || test1[1].name !== 'Madhushree') {
  throw new Error(`Test 1 Failed: Expected 2 artists, got ${JSON.stringify(test1)}`)
}

// Test 2: Conjunctions with spacing
const test2 = splitMultiArtistCredits('Sonu Nigam & Kavita Krishnamurthy')
console.log('Test 2 (Sonu Nigam & Kavita Krishnamurthy):', test2.map((c) => c.name))
if (test2.length !== 2 || test2[0].name !== 'Sonu Nigam' || test2[1].name !== 'Kavita Krishnamurthy') {
  throw new Error(`Test 2 Failed: Expected 2 artists, got ${JSON.stringify(test2)}`)
}

// Test 3: Compound duo with standard hyphen
const test3 = splitMultiArtistCredits('Shankar-Ehsaan-Loy')
console.log('Test 3 (Shankar-Ehsaan-Loy):', test3.map((c) => c.name))
if (test3.length !== 1 || test3[0].name !== 'Shankar-Ehsaan-Loy') {
  throw new Error(`Test 3 Failed: Compound duo was incorrectly split!`)
}

// Test 4: Compound duo with spaces around hyphen
const test4 = splitMultiArtistCredits('Shankar - Ehsaan - Loy')
console.log('Test 4 (Shankar - Ehsaan - Loy):', test4.map((c) => c.name))
if (test4.length !== 1 || test4[0].name !== 'Shankar-Ehsaan-Loy') {
  throw new Error(`Test 4 Failed: Spaced hyphen was split!`)
}

// Test 5: Compound duo with en-dash (Salim–Sulaiman)
const test5 = splitMultiArtistCredits('Salim–Sulaiman')
console.log('Test 5 (Salim–Sulaiman):', test5.map((c) => c.name))
if (test5.length !== 1 || test5[0].name !== 'Salim–Sulaiman') {
  throw new Error(`Test 5 Failed: En-dash compound was split!`)
}

// Test 6: Compound duo with standard hyphen (Salim-Sulaiman)
const test6 = splitMultiArtistCredits('Salim-Sulaiman')
console.log('Test 6 (Salim-Sulaiman):', test6.map((c) => c.name))
if (test6.length !== 1 || test6[0].name !== 'Salim–Sulaiman') {
  throw new Error(`Test 6 Failed: Hyphen compound was split!`)
}

// Test 7: Word containing "with" substring must NOT be split (Bill Withers)
const test7 = splitMultiArtistCredits('Bill Withers')
console.log('Test 7 (Bill Withers):', test7.map((c) => c.name))
if (test7.length !== 1 || test7[0].name !== 'Bill Withers') {
  throw new Error(`Test 7 Failed: Bill Withers was split on substring 'with'!`)
}

// Test 8: Word containing "and" or compound (Anand-Milind)
const test8 = splitMultiArtistCredits('Anand-Milind')
console.log('Test 8 (Anand-Milind):', test8.map((c) => c.name))
if (test8.length !== 1 || test8[0].name !== 'Anand-Milind') {
  throw new Error(`Test 8 Failed: Anand-Milind was split on substring 'and'!`)
}

// Test 9: Featuring clause
const test9 = splitMultiArtistCredits('A. R. Rahman feat. Blaaze')
console.log('Test 9 (A. R. Rahman feat. Blaaze):', test9)
if (test9.length !== 2 || test9[0].name !== 'A. R. Rahman' || test9[1].name !== 'Blaaze' || test9[1].joinPhrase !== 'feat.') {
  throw new Error(`Test 9 Failed: Featuring clause failed!`)
}

// Test 10: Monogram Avatar generation
const avatarSvg = generateMonogramAvatar('A. R. Rahman')
if (!avatarSvg.startsWith('data:image/svg+xml') || !avatarSvg.includes('AR')) {
  throw new Error(`Test 10 Failed: Invalid monogram avatar SVG: ${avatarSvg}`)
}
console.log('Test 10 (Monogram Avatar): Success (length: ' + avatarSvg.length + ')')

console.log('All 10 Relational Tokenizer Tests Passed Perfectly!')

})

test('splitMultiArtistCredits excludes missing/placeholder artists and corrupted whitelist entries', () => {
  for (const placeholder of ['Unknown Artist', 'Various Artists', 'VA', 'V.A.', 'V/A', 'Track 01', '???', '']) {
    assert.deepEqual(splitMultiArtistCredits(placeholder), [], `Expected [] for "${placeholder}"`)
  }
  assert.equal(isCompoundArtistException('bbthedilse'), null)
  const mixed = splitMultiArtistCredits('Unknown Artist, S. Janaki feat. VA')
  assert.deepEqual(
    mixed.map((c) => c.name),
    ['S. Janaki'],
  )
})

function makeRelease(overrides: Partial<Release>): Release {
  return {
    id: 'rel-1',
    masterReleaseId: 'rel-1',
    title: 'Test Album',
    artistCredit: 'Various Artists',
    releaseYear: 1992,
    originalYear: 1992,
    label: 'Test',
    catalogNumber: 'CAT-1',
    mediaFormat: 'FLAC',
    country: 'IN',
    matrixRunout: '',
    artwork: {
      frontCoverUrl: '',
      resolution: '0x0',
      width: 0,
      height: 0,
      dpi: 72,
      colorProfile: 'sRGB',
      isLowRes: false,
      hasBookletPdf: false,
    },
    variants: [],
    discsCount: 1,
    tracksCount: 1,
    genreTags: [],
    storageMountId: 'mount-1',
    ...overrides,
  }
}

function makeTrack(overrides: Partial<Track>): Track {
  return {
    id: 'trk-1',
    releaseId: 'rel-1',
    recordingId: 'rec-1',
    trackNumber: 1,
    discNumber: 1,
    title: 'Track 1',
    artistCredit: 'Unknown Artist',
    durationSeconds: 240,
    filePath: '/music/01.flac',
    fileSize: 1000,
    storageMountId: 'mount-1',
    sidecarStatus: 'synced',
    modifiedTimestamp: '2026-01-01T00:00:00Z',
    checksumValid: true,
    accurateRipConfidence: 0,
    sampleRateStr: '44.1 kHz / 16-bit',
    format: 'FLAC',
    credits: [],
    masterReleaseId: 'rel-1',
    ...overrides,
  }
}

test('deriveCanonicalArtistsFromCatalog excludes placeholders, keeps release.artistCredit out of Performer, and prefers structured credits', () => {
  const releases: Release[] = [
    makeRelease({
      id: 'rel-ost',
      masterReleaseId: 'rel-ost',
      title: 'Roja',
      artistCredit: 'A. R. Rahman',
      composerName: 'A. R. Rahman',
    }),
    makeRelease({
      id: 'rel-va',
      masterReleaseId: 'rel-va',
      title: 'Hits Collection',
      artistCredit: 'Various Artists',
    }),
  ]
  const tracks: Track[] = [
    makeTrack({
      id: 'trk-1',
      releaseId: 'rel-ost',
      title: 'Chinna Chinna Aasai',
      artistCredit: 'Minmini',
      composerName: 'A. R. Rahman',
      credits: [
        { personId: 'art_minmini', personName: 'Minmini', role: 'Performer' as CreditRole },
        { personId: 'art_rahman', personName: 'A. R. Rahman', role: 'Composer' as CreditRole },
        { personId: 'art_rahman', personName: 'A. R. Rahman', role: 'AlbumArtist' as CreditRole },
      ],
    }),
    makeTrack({
      id: 'trk-2',
      releaseId: 'rel-va',
      title: 'Mystery Track',
      artistCredit: 'Unknown Artist',
    }),
  ]

  const summaries = deriveCanonicalArtistsFromCatalog(releases, tracks)
  const names = summaries.map((s) => s.name)
  assert.ok(!names.includes('Unknown Artist'))
  assert.ok(!names.includes('Various Artists'))

  const rahman = summaries.find((s) => s.name === 'A. R. Rahman')
  assert.ok(rahman)
  assert.equal(rahman.id, 'art_rahman')
  assert.ok(rahman.roles.includes('Composer'))
  assert.ok(!rahman.roles.includes('Performer'))

  const minmini = summaries.find((s) => s.name === 'Minmini')
  assert.ok(minmini)
  assert.equal(minmini.id, 'art_minmini')
  assert.deepEqual(minmini.roles, ['Performer'])
})

test('deriveCanonicalArtistDetailFromCatalog uses exact token/artistId matching without substring false positives', () => {
  const releases: Release[] = [
    makeRelease({
      id: 'rel-1',
      masterReleaseId: 'rel-1',
      title: 'Thalapathi',
      artistCredit: 'Ilaiyaraaja',
      composerName: 'Ilaiyaraaja',
    }),
    makeRelease({
      id: 'rel-2',
      masterReleaseId: 'rel-2',
      title: 'Manorama Classics',
      artistCredit: 'Manorama',
    }),
  ]
  const tracks: Track[] = [
    makeTrack({
      id: 'trk-mano',
      releaseId: 'rel-1',
      title: 'Sundari',
      artistCredit: 'Mano, S. Janaki',
      composerName: 'Ilaiyaraaja',
    }),
    makeTrack({
      id: 'trk-manorama',
      releaseId: 'rel-2',
      title: 'Comedy Song',
      artistCredit: 'Manorama',
    }),
    makeTrack({
      id: 'trk-raaja',
      releaseId: 'rel-1',
      title: 'Raaja Solo',
      artistCredit: 'Raaja',
      composerName: 'Ilaiyaraaja',
    }),
  ]

  const manoDetail = deriveCanonicalArtistDetailFromCatalog('Mano', releases, tracks)
  assert.ok(manoDetail)
  assert.deepEqual(
    manoDetail.appearingTracks.map((t) => t.trackId),
    ['trk-mano'],
  )
  assert.deepEqual(
    manoDetail.discography.map((r) => r.id),
    ['rel-1'],
  )
  assert.deepEqual(manoDetail.appearingTracks[0].coArtists, ['S. Janaki'])

  const raajaDetail = deriveCanonicalArtistDetailFromCatalog('Raaja', releases, tracks)
  assert.ok(raajaDetail)
  assert.deepEqual(
    raajaDetail.appearingTracks.map((t) => t.trackId),
    ['trk-raaja'],
  )
})

import { expect, test, vi } from 'vitest'
import { createEngineClient } from '../services/engineClient'
import { loadEnrichmentReview } from '../services/enrichmentReview'

const album = { releaseId: 'release-a', field: 'album', status: 'no_match', reason: null }
const track = { ...album, trackId: 'public-token', field: 'track_artist',
  status: 'needs_review', reason: 'ambiguous_credit' }

test('R3 pins subsequent pages to the first snapshot and rejects mixed revisions', async () => {
  const listEnrichmentReview = vi.fn()
    .mockResolvedValueOnce({ items: [album], nextOffset: 1, snapshotId: 'first' })
    .mockResolvedValueOnce({ items: [track], nextOffset: null, snapshotId: 'second' })
  await expect(loadEnrichmentReview({ listEnrichmentReview }, new AbortController().signal))
    .rejects.toThrow('changed during loading')
  expect(listEnrichmentReview).toHaveBeenLastCalledWith({ offset: 1, limit: 200, snapshotId: 'first' })
})

test.each(['http://127.0.0.1:19400', 'https://headless.invalid'])(
  'reads only the scoped v2 review pages on %s', async baseUrl => {
    const profile = { baseUrl, engineId: 'engine', libraryId: 'library', label: 'fixture', pairingToken: 'test' }
    const calls: unknown[] = []
    const client = createEngineClient(profile, async (target, body) => {
      expect(target.baseUrl).toBe(baseUrl)
      calls.push(body)
      return { ok: true, data: body.offset === 0
        ? { items: [album], nextOffset: 1 }
        : { items: [track], nextOffset: null } }
    })
    expect(await loadEnrichmentReview(client, new AbortController().signal)).toEqual([album, track])
    expect(calls).toEqual([0, 1].map(offset => ({
      protocolVersion: 2, engineId: 'engine', libraryId: 'library',
      operation: 'enrichment.review.list', limit: 200, offset,
    })))
  })

test('R3 a playback or library transition suppresses late replies and further reads', async () => {
  const abort = new AbortController()
  const listEnrichmentReview = vi.fn(async () => {
    abort.abort()
    return { items: [album], nextOffset: 1 }
  })
  for (let attempt = 0; attempt < 2; attempt++) {
    await expect(loadEnrichmentReview({ listEnrichmentReview }, abort.signal))
      .rejects.toMatchObject({ name: 'AbortError' })
  }
  expect(listEnrichmentReview).toHaveBeenCalledTimes(1)
})

test.each(['offline', 'rate_limited', 'transport_busy', 'unsupported_operation'])(
  'R3 %s discards partial data without polling and allows an explicit retry', async reason => {
    const listEnrichmentReview = vi.fn()
      .mockResolvedValueOnce({ items: [album], nextOffset: 1 })
      .mockRejectedValueOnce(new Error(reason))
      .mockResolvedValueOnce({ items: [track], nextOffset: null })
    const read = () => loadEnrichmentReview({ listEnrichmentReview }, new AbortController().signal)
    await expect(read()).rejects.toThrow(reason)
    expect(listEnrichmentReview).toHaveBeenCalledTimes(2)
    await expect(read()).resolves.toEqual([track])
    expect(listEnrichmentReview.mock.calls[2][0].offset).toBe(0)
  })

test.each([{ items: [], nextOffset: 1 }, { items: [album], nextOffset: 0 },
  { items: [album], nextOffset: 2 }, { items: [{ ...album, field: null }], nextOffset: null }])(
  'rejects malformed or non-progressing engine pages', async page => {
    const listEnrichmentReview = vi.fn().mockResolvedValue(page)
    await expect(loadEnrichmentReview({ listEnrichmentReview }, new AbortController().signal))
      .rejects.toThrow('Invalid enrichment review')
    expect(listEnrichmentReview).toHaveBeenCalledTimes(1)
  })

import type { EnrichmentReviewItem } from '../core/coreProtocol'
import type { EngineClient } from './engineClient'

// One bounded request at a time. A transport transition or scope change must
// discard the entire partial result, even if the last RPC was already in flight.
export async function loadEnrichmentReview(
  client: Pick<EngineClient, 'listEnrichmentReview'>,
  signal: AbortSignal,
): Promise<EnrichmentReviewItem[]> {
  const items: EnrichmentReviewItem[] = []
  const limit = 200
  let offset = 0
  let snapshotId: string | undefined
  for (;;) {
    signal.throwIfAborted()
    const page = await client.listEnrichmentReview({ offset, limit, snapshotId })
    signal.throwIfAborted()
    if (offset === 0) snapshotId = page?.snapshotId
    if (snapshotId !== page?.snapshotId || (snapshotId !== undefined &&
      (typeof snapshotId !== 'string' || !snapshotId || snapshotId.length > 256))) {
      throw new Error('Enrichment review changed during loading')
    }
    if (!Array.isArray(page?.items) || page.items.length > limit ||
      page.items.some(row => !row || typeof row.releaseId !== 'string' || !row.releaseId ||
        typeof row.field !== 'string' || typeof row.status !== 'string' ||
        (row.trackId != null && typeof row.trackId !== 'string') ||
        (row.reason != null && typeof row.reason !== 'string'))) {
      throw new Error('Invalid enrichment review response')
    }
    items.push(...page.items)
    if (page.nextOffset === null) return items
    if (!page.items.length || page.nextOffset !== offset + page.items.length) {
      throw new Error('Invalid enrichment review cursor')
    }
    offset = page.nextOffset
  }
}

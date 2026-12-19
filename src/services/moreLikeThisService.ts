import type { Track } from '../core/types'
import { postRecommendationService } from './recommendationSettings'

export interface SimilarTrackItem {
  id: string
  title: string
  album?: string | null
  composer?: string | null
  singers?: string[]
  release_id?: string | null
  format?: string | null
  edition?: string | null
  seconds?: number | null
  score?: number
  reasons?: string[]
  is_dsd?: boolean
  is_pggb?: boolean
  preferred_dsd_used?: boolean
}

export interface SimilarPreviewResponse {
  library: string
  as_of: string
  results: SimilarTrackItem[]
  ranking_source?: string
  notice?: string
  suggestion?: string
}

export interface FetchMoreLikeThisParams {
  host: string
  seedTrackId: string
  libraryId: string
  excludeTrackIds: string[]
  limit?: number
  signal?: AbortSignal
}

export async function fetchMoreLikeThis({
  host,
  seedTrackId,
  libraryId,
  excludeTrackIds,
  limit = 5,
  signal,
}: FetchMoreLikeThisParams): Promise<SimilarPreviewResponse> {
  const data = await postRecommendationService<SimilarPreviewResponse>(host, 'query', {
    signal,
    body: JSON.stringify({
      version: 1,
      mode: 'similar',
      seed: seedTrackId,
      library: libraryId,
      exclude: excludeTrackIds,
      limit,
      prefer_dsd: true,
    }),
  })
  if (data.library && data.library !== libraryId) {
    throw new Error('Library mismatch. Check your Recommendation Engine connection.')
  }
  return data
}

export function resolveAppendableSimilarTracks(
  items: readonly SimilarTrackItem[],
  catalogById: ReadonlyMap<string, Track>,
  queuedTrackIds: ReadonlySet<string>,
): Track[] {
  const seen = new Set<string>()
  const resolved: Track[] = []
  for (const item of items) {
    if (!item.id || seen.has(item.id) || queuedTrackIds.has(item.id)) continue
    const track = catalogById.get(item.id)
    if (!track) continue
    seen.add(item.id)
    resolved.push(track)
  }
  return resolved
}

export function isSimilarTrackDsd(item: SimilarTrackItem, liveTrack?: Track): boolean {
  if (item.is_dsd) return true
  const formatUpper = (item.format || liveTrack?.format || '').toUpperCase()
  return formatUpper.includes('DSD') || formatUpper === 'DSF' || formatUpper === 'DFF'
}

export function buildSimilarExcludeIds(
  queuedTrackIds: readonly string[],
  seenTrackIds: ReadonlySet<string>,
): string[] {
  const combined = new Set<string>(queuedTrackIds)
  for (const id of seenTrackIds) {
    if (id) combined.add(id)
  }
  return Array.from(combined)
}

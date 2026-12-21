import { buildSparseDecisionChanges, makeDecisionIdempotencyKey, type SparseDecisionAlbumInput } from '../core/curateDecisionSafety'
import type { EngineEnrichmentAlbumDetail } from '../core/coreProtocol'
import type { EngineClient } from './engineClient'

export class CuratePartialSaveError extends Error {
  readonly savedDetail: EngineEnrichmentAlbumDetail
  constructor(savedDetail: EngineEnrichmentAlbumDetail, cause: unknown) {
    super(`Metadata was saved, but artwork was not saved. Retry artwork: ${String(cause)}`)
    this.name = 'CuratePartialSaveError'
    this.savedDetail = savedDetail
  }
}

/**
 * Save explicit metadata decisions first, then an optional isolated artwork
 * update. Artwork remains a separate engine transaction. The caller retains
 * the draft and can retry if either step fails.
 */
export async function saveCurateSelection(
  engine: Pick<EngineClient, 'saveEnrichmentDecisions' | 'applyEnrichmentAlbumAction'>,
  album: SparseDecisionAlbumInput,
  detail: EngineEnrichmentAlbumDetail | null,
  explicitArtworkUrl?: string,
): Promise<{ detail: EngineEnrichmentAlbumDetail | null; artworkSaved: boolean }> {
  if (!detail || detail.releaseId.replace(/^core_rel_/, '') !== album.id.replace(/^core_rel_/, ''))
    throw new Error('Album evidence has not loaded. Reopen this album and retry.')
  if (!detail.decisionRevision || !detail.sourceSignature)
    throw new Error('The Playback Engine did not provide decision evidence. Update the engine and retry.')
  if ((album.decisionRevision && detail.decisionRevision !== album.decisionRevision) ||
      (album.sourceSignature && detail.sourceSignature !== album.sourceSignature))
    throw new Error('Album evidence changed. Reopen the album and review your selections before retrying.')
  const revision = detail.decisionRevision
  const signature = detail.sourceSignature
  const changes = buildSparseDecisionChanges(album, detail.overlays)
  let saved: EngineEnrichmentAlbumDetail | null = null
  if (changes.length) {
    saved = await engine.saveEnrichmentDecisions({
      releaseId: album.id,
      expectedRevision: revision,
      sourceSignature: signature,
      idempotencyKey: makeDecisionIdempotencyKey(album.id, revision, changes),
      changes,
    })
  }
  if (explicitArtworkUrl) {
    try {
      saved = await engine.applyEnrichmentAlbumAction({
        releaseId: album.id, action: 'save_overlay', fields: {}, tracks: [],
        coverArtUrl: explicitArtworkUrl,
      })
    } catch (error) {
      if (saved) throw new CuratePartialSaveError(saved, error)
      throw new Error(`Artwork was not saved: ${String(error)}`)
    }
  }
  return { detail: saved, artworkSaved: Boolean(explicitArtworkUrl) }
}

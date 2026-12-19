import React, { useEffect, useMemo, useRef, useState } from 'react'
import { ArrowLeft, Check, Disc3, ListPlus, RefreshCw, Settings } from 'lucide-react'
import type { Release, Track } from '../../core/types'
import {
  buildSimilarExcludeIds,
  fetchMoreLikeThis,
  isSimilarTrackDsd,
  resolveAppendableSimilarTracks,
  type SimilarPreviewResponse,
  type SimilarTrackItem,
} from '../../services/moreLikeThisService'
import { readRecommendationHost } from '../../services/recommendationSettings'
import { EngineArtworkImg } from '../common/EngineArtworkImg'

export interface SanctuaryMoreLikeThisPanelProps {
  seedTrackId: string
  seedTitle: string
  libraryId: string
  queuedTrackIds: string[]
  catalogTracks: Track[]
  catalogReleases: Release[]
  onAddToQueue: (tracks: Track[]) => void | Promise<void>
  onBack: () => void
  onOpenSettings?: () => void
  onTriggerToast?: (message: string) => void
  initialHost?: string
}

export const SanctuaryMoreLikeThisPanel: React.FC<SanctuaryMoreLikeThisPanelProps> = ({
  seedTrackId,
  seedTitle,
  libraryId,
  queuedTrackIds,
  catalogTracks,
  catalogReleases,
  onAddToQueue,
  onBack,
  onOpenSettings,
  onTriggerToast,
  initialHost,
}) => {
  const [loading, setLoading] = useState(true)
  const [error, setError] = useState<string | null>(null)
  const [preview, setPreview] = useState<SimilarPreviewResponse | null>(null)
  const [addedIds, setAddedIds] = useState<Set<string>>(() => new Set())
  const [busyIds, setBusyIds] = useState<Set<string>>(() => new Set())
  const [addingAll, setAddingAll] = useState(false)
  const [refreshTick, setRefreshTick] = useState(0)

  const queuedTrackIdsRef = useRef<string[]>(queuedTrackIds)
  useEffect(() => {
    queuedTrackIdsRef.current = queuedTrackIds
  }, [queuedTrackIds])

  const seenTrackIdsRef = useRef<Set<string>>(new Set())
  const prevSeedKeyRef = useRef<string>(`${libraryId}:${seedTrackId}`)

  const host = useMemo(() => {
    const configured = initialHost?.trim() || readRecommendationHost()
    return configured.replace(/\/+$/, '')
  }, [initialHost, refreshTick])

  const catalogById = useMemo(() => {
    const map = new Map<string, Track>()
    for (const track of catalogTracks) {
      map.set(track.id, track)
    }
    return map
  }, [catalogTracks])

  const releaseById = useMemo(() => {
    const map = new Map<string, Release>()
    for (const release of catalogReleases) {
      map.set(release.id, release)
    }
    return map
  }, [catalogReleases])

  const liveQueueTrackIdSet = useMemo(() => new Set(queuedTrackIds), [queuedTrackIds])

  const combinedQueuedIds = useMemo(() => {
    const set = new Set<string>(liveQueueTrackIdSet)
    for (const id of addedIds) set.add(id)
    return set
  }, [liveQueueTrackIdSet, addedIds])

  useEffect(() => {
    const seedKey = `${libraryId}:${seedTrackId}`
    if (prevSeedKeyRef.current !== seedKey) {
      prevSeedKeyRef.current = seedKey
      seenTrackIdsRef.current.clear()
    }

    if (!host) {
      setLoading(false)
      setPreview(null)
      setError('Set your Recommendation Engine IP address in Settings.')
      return
    }

    const controller = new AbortController()
    setLoading(true)
    setError(null)

    const excludeTrackIds = buildSimilarExcludeIds(
      queuedTrackIdsRef.current,
      seenTrackIdsRef.current,
    )

    fetchMoreLikeThis({
      host,
      seedTrackId,
      libraryId,
      excludeTrackIds,
      limit: 5,
      signal: controller.signal,
    })
      .then(async (data) => {
        if (controller.signal.aborted) return
        if (data.results.length === 0 && seenTrackIdsRef.current.size > 0) {
          seenTrackIdsRef.current.clear()
          const wrapped = await fetchMoreLikeThis({
            host,
            seedTrackId,
            libraryId,
            excludeTrackIds: queuedTrackIdsRef.current,
            limit: 5,
            signal: controller.signal,
          })
          if (controller.signal.aborted) return
          setPreview(wrapped)
          setLoading(false)
          return
        }
        setPreview(data)
        setLoading(false)
      })
      .catch((err) => {
        if (controller.signal.aborted) return
        setError(err instanceof Error ? err.message : 'Recommendation Engine is unavailable.')
        setLoading(false)
      })

    return () => controller.abort()
  }, [host, seedTrackId, libraryId, refreshTick])

  function handleRefresh() {
    if (preview?.results) {
      for (const item of preview.results) {
        if (item.id) seenTrackIdsRef.current.add(item.id)
      }
    }
    setRefreshTick((n) => n + 1)
  }

  async function handleAppend(itemsToAppend: SimilarTrackItem[]) {
    const resolvedTracks = resolveAppendableSimilarTracks(
      itemsToAppend,
      catalogById,
      combinedQueuedIds,
    )
    if (resolvedTracks.length === 0) return

    const isSingle = resolvedTracks.length === 1
    if (isSingle) {
      const targetId = resolvedTracks[0].id
      setBusyIds((prev) => new Set(prev).add(targetId))
    } else {
      setAddingAll(true)
    }

    try {
      await onAddToQueue(resolvedTracks)
      setAddedIds((prev) => {
        const next = new Set(prev)
        for (const t of resolvedTracks) next.add(t.id)
        return next
      })
      onTriggerToast?.(
        isSingle
          ? `Added "${resolvedTracks[0].title}" to queue`
          : `Added ${resolvedTracks.length} songs to queue`,
      )
    } catch {
      onTriggerToast?.('Could not add to queue. Playback preserved.')
    } finally {
      if (isSingle) {
        const targetId = resolvedTracks[0].id
        setBusyIds((prev) => {
          const next = new Set(prev)
          next.delete(targetId)
          return next
        })
      } else {
        setAddingAll(false)
      }
    }
  }

  const items = preview?.results ?? []
  const remainingUnqueuedItems = items.filter(
    (item) => !combinedQueuedIds.has(item.id) && catalogById.has(item.id),
  )

  return (
    <section
      aria-label="More Like This"
      className="max-w-lg w-full rounded-2xl bg-black/40 backdrop-blur-xl border border-white/15 p-5 shadow-[0_24px_60px_rgba(0,0,0,0.45)] flex flex-col gap-3 max-h-[460px]"
    >
      {/* Header */}
      <div className="flex items-center justify-between gap-3 shrink-0">
        <div className="flex items-center gap-2.5 min-w-0">
          <button
            type="button"
            onClick={onBack}
            aria-label="Back to track details"
            className="w-8 h-8 rounded-full bg-white/[0.08] hover:bg-white/[0.16] border border-white/15 flex items-center justify-center text-white/85 hover:text-white transition-colors cursor-pointer shrink-0 focus-visible:outline-2 focus-visible:outline-white focus-visible:outline-offset-2"
          >
            <ArrowLeft className="w-4 h-4" aria-hidden="true" />
          </button>
          <div className="min-w-0">
            <h2 className="text-base font-semibold text-white tracking-tight leading-tight">
              More Like This
            </h2>
            <p className="text-xs text-white/60 truncate">
              Based on {seedTitle}
            </p>
          </div>
        </div>

        <button
          type="button"
          onClick={handleRefresh}
          disabled={loading}
          aria-label="Refresh recommendations"
          title="Refresh recommendations"
          className="w-8 h-8 rounded-full bg-white/[0.08] hover:bg-white/[0.16] border border-white/15 flex items-center justify-center text-white/75 hover:text-white disabled:opacity-40 transition-colors cursor-pointer shrink-0 focus-visible:outline-2 focus-visible:outline-white focus-visible:outline-offset-2"
        >
          <RefreshCw className="w-3.5 h-3.5" aria-hidden="true" />
        </button>
      </div>

      {/* Body */}
      <div className="flex-1 overflow-y-auto pr-1 space-y-2 min-h-0">
        {preview?.notice && (
          <div className="rounded-xl bg-white/[0.06] border border-white/10 px-3 py-2 text-xs text-white/75">
            {preview.notice}
          </div>
        )}

        {loading && (
          <div className="flex flex-col gap-2.5 py-1" aria-busy="true" aria-label="Loading related songs">
            {[0, 1, 2, 3, 4].map((idx) => (
              <div key={idx} className="flex items-center gap-3 py-1">
                <div className="w-11 h-11 rounded-lg bg-white/[0.08] border border-white/10 shrink-0" />
                <div className="flex-1 min-w-0 space-y-1.5">
                  <div className="h-3.5 w-3/4 rounded bg-white/[0.1]" />
                  <div className="h-2.5 w-1/2 rounded bg-white/[0.06]" />
                </div>
                <div className="w-9 h-9 rounded-full bg-white/[0.08] shrink-0" />
              </div>
            ))}
          </div>
        )}

        {!loading && error && (
          <div className="rounded-xl bg-white/[0.05] border border-white/10 p-4 text-center space-y-3">
            <p className="text-sm text-white/90 font-medium">{error}</p>
            <div className="flex items-center justify-center gap-2">
              <button
                type="button"
                onClick={() => setRefreshTick((n) => n + 1)}
                className="px-3.5 py-1.5 rounded-lg bg-white/[0.1] hover:bg-white/[0.18] border border-white/15 text-xs font-medium text-white transition-colors cursor-pointer focus-visible:outline-2 focus-visible:outline-white focus-visible:outline-offset-2"
              >
                Retry
              </button>
              {onOpenSettings && (
                <button
                  type="button"
                  onClick={onOpenSettings}
                  className="px-3.5 py-1.5 rounded-lg bg-[#D4AF37]/15 hover:bg-[#D4AF37]/25 border border-[#D4AF37]/40 text-xs font-medium text-[#D4AF37] flex items-center gap-1.5 transition-colors cursor-pointer focus-visible:outline-2 focus-visible:outline-[#D4AF37] focus-visible:outline-offset-2"
                >
                  <Settings className="w-3.5 h-3.5" aria-hidden="true" />
                  <span>Settings</span>
                </button>
              )}
            </div>
          </div>
        )}

        {!loading && !error && items.length === 0 && (
          <div className="rounded-xl bg-white/[0.05] border border-white/10 p-4 text-center">
            <p className="text-sm text-white/75">
              {preview?.suggestion || 'No related songs found for this track yet.'}
            </p>
          </div>
        )}

        {!loading && !error && items.length > 0 && (
          <ul className="divide-y divide-white/[0.08]" aria-label="Related songs">
            {items.map((item) => {
              const liveTrack = catalogById.get(item.id)
              const liveRelease = liveTrack?.releaseId ? releaseById.get(liveTrack.releaseId) : undefined
              const artworkSrc =
                liveRelease?.coverArtUrl ||
                liveRelease?.artwork?.frontCoverUrl ||
                (item.release_id ? `cadence-art://${item.release_id}` : undefined)
              const albumLabel = item.album || liveRelease?.title || ''
              const composerLabel =
                item.composer ||
                liveTrack?.composerName ||
                (item.singers && item.singers.length > 0 ? item.singers.join(', ') : '') ||
                liveTrack?.artistCredit ||
                ''
              const isDsd = isSimilarTrackDsd(item, liveTrack)
              const isQueued = combinedQueuedIds.has(item.id)
              const isBusy = busyIds.has(item.id)
              const isMissing = !liveTrack

              return (
                <li key={item.id} className="flex items-center gap-3 py-2.5 first:pt-1 last:pb-1">
                  <div className="w-11 h-11 rounded-lg overflow-hidden bg-white/[0.06] border border-white/10 shrink-0 flex items-center justify-center">
                    <EngineArtworkImg
                      src={artworkSrc}
                      alt={albumLabel || item.title}
                      className="w-full h-full object-cover"
                      fallback={<Disc3 className="w-5 h-5 text-white/40" aria-hidden="true" />}
                    />
                  </div>

                  <div className="min-w-0 flex-1">
                    <div className="flex items-center gap-1.5 min-w-0">
                      <p className="text-sm font-medium text-white truncate leading-snug">
                        {item.title}
                      </p>
                      {isDsd && (
                        <span className="px-1.5 py-0.5 rounded bg-[#D4AF37]/15 border border-[#D4AF37]/30 text-[9px] font-mono font-bold text-[#D4AF37] shrink-0">
                          DSD
                        </span>
                      )}
                    </div>
                    {(albumLabel || composerLabel) && (
                      <p className="text-xs text-white/60 truncate mt-0.5">
                        {[albumLabel, composerLabel].filter(Boolean).join(' · ')}
                      </p>
                    )}
                  </div>

                  <button
                    type="button"
                    disabled={isQueued || isBusy || isMissing || addingAll}
                    onClick={() => void handleAppend([item])}
                    aria-label={
                      isQueued
                        ? `${item.title} added to queue`
                        : isMissing
                          ? `${item.title} unavailable in catalog`
                          : `Add ${item.title} to queue`
                    }
                    title={
                      isQueued
                        ? 'In queue'
                        : isMissing
                          ? 'Unavailable in catalog'
                          : 'Add to queue'
                    }
                    className={`w-9 h-9 rounded-full flex items-center justify-center shrink-0 transition-colors cursor-pointer disabled:cursor-default focus-visible:outline-2 focus-visible:outline-white focus-visible:outline-offset-2 ${
                      isQueued
                        ? 'bg-[#D4AF37]/15 border border-[#D4AF37]/40 text-[#D4AF37]'
                        : 'bg-white/[0.08] hover:bg-white/[0.16] border border-white/15 text-[#D4AF37] disabled:opacity-40'
                    }`}
                  >
                    {isQueued ? (
                      <Check className="w-4 h-4" aria-hidden="true" />
                    ) : (
                      <ListPlus className="w-4 h-4" aria-hidden="true" />
                    )}
                  </button>
                </li>
              )
            })}
          </ul>
        )}
      </div>

      {/* Add All Footer */}
      {!loading && !error && remainingUnqueuedItems.length > 1 && (
        <button
          type="button"
          disabled={addingAll}
          onClick={() => void handleAppend(remainingUnqueuedItems)}
          className="w-full py-2 rounded-xl bg-white/[0.08] hover:bg-white/[0.16] border border-white/15 text-xs font-semibold text-white transition-colors cursor-pointer disabled:opacity-50 shrink-0 focus-visible:outline-2 focus-visible:outline-white focus-visible:outline-offset-2"
        >
          {addingAll
            ? 'Adding to queue…'
            : `Add all ${remainingUnqueuedItems.length} to queue`}
        </button>
      )}
    </section>
  )
}

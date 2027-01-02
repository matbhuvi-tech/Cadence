import React, { useEffect, useMemo, useRef, useState } from 'react'
import { ArrowLeft, Check, Disc3, ListPlus, RefreshCw, Settings } from 'lucide-react'
import type { Release, Track } from '../../core/types'
import {
  buildLocalMoreLikeThisMatches,
  buildSimilarExcludeIds,
  extractSeedComposerOrAlbumArtist,
  extractSeedTrackArtists,
  fetchMoreLikeThis,
  isSimilarTrackDsd,
  orderArtistsForPicker,
  resolveAppendableSimilarTracks,
  type MoreLikeThisTab,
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
  initialTab?: MoreLikeThisTab
  initialSelectedArtist?: string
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
  initialTab = 'sound',
  initialSelectedArtist,
}) => {
  const [activeTab, setActiveTab] = useState<MoreLikeThisTab>(initialTab)
  const [selectedArtistState, setSelectedArtistState] = useState<{
    seedKey: string
    artist: string
  } | null>(() =>
    initialSelectedArtist
      ? { seedKey: `${libraryId}:${seedTrackId}`, artist: initialSelectedArtist }
      : null,
  )
  const [soundLoading, setSoundLoading] = useState(true)
  const [soundError, setSoundError] = useState<string | null>(null)
  const [soundPreview, setSoundPreview] = useState<SimilarPreviewResponse | null>(null)
  const [addedIds, setAddedIds] = useState<Set<string>>(() => new Set())
  const [busyIds, setBusyIds] = useState<Set<string>>(() => new Set())
  const [addingAll, setAddingAll] = useState(false)
  const [soundRefreshTick, setSoundRefreshTick] = useState(0)
  const [localSeen, setLocalSeen] = useState<{
    seedKey: string
    artistByKey: Record<string, string[]>
    composer: string[]
    queuedSnapshot: string[]
  }>({
    seedKey: `${libraryId}:${seedTrackId}`,
    artistByKey: {},
    composer: [],
    queuedSnapshot: queuedTrackIds,
  })

  const queuedTrackIdsRef = useRef<string[]>(queuedTrackIds)
  useEffect(() => {
    queuedTrackIdsRef.current = queuedTrackIds
  }, [queuedTrackIds])

  const soundSeenTrackIdsRef = useRef<Set<string>>(new Set())
  const tabButtonRefs = useRef<Record<MoreLikeThisTab, HTMLButtonElement | null>>({
    sound: null,
    artist: null,
    composer: null,
  })
  const seedKey = `${libraryId}:${seedTrackId}`
  const prevSeedKeyRef = useRef<string>(seedKey)

  const host = useMemo(() => {
    const configured = initialHost?.trim() || readRecommendationHost()
    return configured.replace(/\/+$/, '')
  }, [initialHost, soundRefreshTick])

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

  const seedTrack = catalogById.get(seedTrackId)
  const seedRelease = seedTrack?.releaseId ? releaseById.get(seedTrack.releaseId) : undefined

  const seedArtists = useMemo(() => extractSeedTrackArtists(seedTrack), [seedTrack])
  const seedComposerFilter = useMemo(
    () => extractSeedComposerOrAlbumArtist(seedTrack, seedRelease),
    [seedTrack, seedRelease],
  )
  const orderedSeedArtists = useMemo(
    () => orderArtistsForPicker(seedArtists, seedComposerFilter),
    [seedArtists, seedComposerFilter],
  )
  const activeArtist =
    selectedArtistState?.seedKey === seedKey &&
    orderedSeedArtists.includes(selectedArtistState.artist)
      ? selectedArtistState.artist
      : (orderedSeedArtists[0] ?? '')
  const activeArtistKey = activeArtist.trim().toLowerCase()
  const hasArtistFilter = orderedSeedArtists.length > 0
  const hasComposerFilter = seedComposerFilter !== null

  const liveQueueTrackIdSet = useMemo(() => new Set(queuedTrackIds), [queuedTrackIds])

  const combinedQueuedIds = useMemo(() => {
    const set = new Set<string>(liveQueueTrackIdSet)
    for (const id of addedIds) set.add(id)
    return set
  }, [liveQueueTrackIdSet, addedIds])

  // Reset per-seed state when the seed track or library changes.
  useEffect(() => {
    if (prevSeedKeyRef.current !== seedKey) {
      prevSeedKeyRef.current = seedKey
      soundSeenTrackIdsRef.current.clear()
      setActiveTab(initialTab)
      setSelectedArtistState(
        initialSelectedArtist ? { seedKey, artist: initialSelectedArtist } : null,
      )
      setAddedIds(new Set())
      setLocalSeen({
        seedKey,
        artistByKey: {},
        composer: [],
        queuedSnapshot: queuedTrackIdsRef.current,
      })
    }
  }, [seedKey, initialTab, initialSelectedArtist])

  useEffect(() => {
    if (!host) {
      setSoundLoading(false)
      setSoundPreview(null)
      setSoundError('Set your Recommendation Engine IP address in Settings.')
      return
    }

    const controller = new AbortController()
    setSoundLoading(true)
    setSoundError(null)

    const excludeTrackIds = buildSimilarExcludeIds(
      queuedTrackIdsRef.current,
      soundSeenTrackIdsRef.current,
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
        if (data.results.length === 0 && soundSeenTrackIdsRef.current.size > 0) {
          soundSeenTrackIdsRef.current.clear()
          const wrapped = await fetchMoreLikeThis({
            host,
            seedTrackId,
            libraryId,
            excludeTrackIds: queuedTrackIdsRef.current,
            limit: 5,
            signal: controller.signal,
          })
          if (controller.signal.aborted) return
          setSoundPreview(wrapped)
          setSoundLoading(false)
          return
        }
        setSoundPreview(data)
        setSoundLoading(false)
      })
      .catch((err) => {
        if (controller.signal.aborted) return
        setSoundError(err instanceof Error ? err.message : 'Recommendation Engine is unavailable.')
        setSoundLoading(false)
      })

    return () => controller.abort()
  }, [host, seedTrackId, libraryId, soundRefreshTick])

  const localPreview = useMemo(() => {
    if (activeTab === 'sound') return null
    const isSameSeed = localSeen.seedKey === seedKey
    const activeSeen =
      activeTab === 'artist'
        ? isSameSeed
          ? (localSeen.artistByKey[activeArtistKey] ?? [])
          : []
        : isSameSeed
          ? localSeen.composer
          : []
    const baseQueued = isSameSeed ? localSeen.queuedSnapshot : queuedTrackIds
    const selectedArtist = activeTab === 'artist' ? activeArtist : undefined
    const excludeTrackIds = buildSimilarExcludeIds(baseQueued, new Set(activeSeen))
    const initial = buildLocalMoreLikeThisMatches({
      tab: activeTab,
      seedTrack,
      seedRelease,
      catalogTracks,
      catalogReleases,
      excludeTrackIds,
      selectedArtist,
      limit: 5,
    })
    if (initial.results.length === 0 && activeSeen.length > 0) {
      return buildLocalMoreLikeThisMatches({
        tab: activeTab,
        seedTrack,
        seedRelease,
        catalogTracks,
        catalogReleases,
        excludeTrackIds: baseQueued,
        selectedArtist,
        limit: 5,
      })
    }
    return initial
  }, [
    activeTab,
    activeArtist,
    activeArtistKey,
    localSeen,
    seedKey,
    queuedTrackIds,
    seedTrack,
    seedRelease,
    catalogTracks,
    catalogReleases,
  ])

  const preview = activeTab === 'sound' ? soundPreview : localPreview
  const loading = activeTab === 'sound' ? soundLoading : false
  const error = activeTab === 'sound' ? soundError : null

  function handleRefresh() {
    if (activeTab === 'sound') {
      if (soundPreview?.results) {
        for (const item of soundPreview.results) {
          if (item.id) soundSeenTrackIdsRef.current.add(item.id)
        }
      }
      setSoundRefreshTick((n) => n + 1)
      return
    }

    const shownIds = (localPreview?.results ?? []).map((item) => item.id).filter(Boolean)
    const selectedArtist = activeTab === 'artist' ? activeArtist : undefined
    setLocalSeen((prev) => {
      const prevArtistByKey = prev.seedKey === seedKey ? prev.artistByKey : {}
      const prevComposer = prev.seedKey === seedKey ? prev.composer : []
      const currentSeen =
        activeTab === 'artist' ? (prevArtistByKey[activeArtistKey] ?? []) : prevComposer
      const nextSeen = Array.from(new Set([...currentSeen, ...shownIds]))
      const nextCheck = buildLocalMoreLikeThisMatches({
        tab: activeTab,
        seedTrack,
        seedRelease,
        catalogTracks,
        catalogReleases,
        excludeTrackIds: buildSimilarExcludeIds(queuedTrackIds, new Set(nextSeen)),
        selectedArtist,
        limit: 5,
      })
      const wrappedSeen = nextCheck.results.length === 0 && nextSeen.length > 0 ? [] : nextSeen
      if (activeTab === 'artist') {
        return {
          seedKey,
          artistByKey: { ...prevArtistByKey, [activeArtistKey]: wrappedSeen },
          composer: prevComposer,
          queuedSnapshot: queuedTrackIds,
        }
      }
      return {
        seedKey,
        artistByKey: prevArtistByKey,
        composer: wrappedSeen,
        queuedSnapshot: queuedTrackIds,
      }
    })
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

  const tabs: Array<{
    id: MoreLikeThisTab
    label: string
    disabled: boolean
    title: string
  }> = [
    {
      id: 'sound',
      label: 'For You',
      disabled: false,
      title: 'Songs you might also like',
    },
    {
      id: 'artist',
      label: 'Artist',
      disabled: !hasArtistFilter,
      title: hasArtistFilter
        ? `Artist: ${orderedSeedArtists.join(', ')}`
        : 'No track artist metadata on this track',
    },
    {
      id: 'composer',
      label: 'Composer',
      disabled: !hasComposerFilter,
      title: seedComposerFilter
        ? `${seedComposerFilter.source === 'composer' ? 'Composer' : 'Album Artist'}: ${seedComposerFilter.names.join(', ')}`
        : 'No composer or album artist metadata on this track',
    },
  ]

  function selectTab(tabId: MoreLikeThisTab) {
    setActiveTab(tabId)
    if (tabId !== 'sound') {
      setLocalSeen((prev) => ({
        seedKey,
        artistByKey: prev.seedKey === seedKey ? prev.artistByKey : {},
        composer: prev.seedKey === seedKey ? prev.composer : [],
        queuedSnapshot: queuedTrackIds,
      }))
    }
  }

  function handleTabKeyDown(event: React.KeyboardEvent<HTMLButtonElement>, currentIndex: number) {
    const enabledIndices = tabs
      .map((tab, idx) => (tab.disabled ? -1 : idx))
      .filter((idx) => idx >= 0)
    if (enabledIndices.length === 0) return

    let targetIndex: number | undefined
    if (event.key === 'ArrowRight') {
      const pos = enabledIndices.indexOf(currentIndex)
      targetIndex = enabledIndices[(pos + 1) % enabledIndices.length]
    } else if (event.key === 'ArrowLeft') {
      const pos = enabledIndices.indexOf(currentIndex)
      targetIndex = enabledIndices[(pos - 1 + enabledIndices.length) % enabledIndices.length]
    } else if (event.key === 'Home') {
      targetIndex = enabledIndices[0]
    } else if (event.key === 'End') {
      targetIndex = enabledIndices[enabledIndices.length - 1]
    }

    if (targetIndex === undefined) return
    event.preventDefault()
    const nextTab = tabs[targetIndex]
    if (!nextTab) return
    selectTab(nextTab.id)
    tabButtonRefs.current[nextTab.id]?.focus()
  }

  return (
    <section
      aria-label="More Like This"
      className="max-w-lg w-full rounded-2xl bg-black/40 backdrop-blur-xl border border-white/15 p-5 shadow-[0_24px_60px_rgba(0,0,0,0.45)] flex flex-col gap-3 max-h-[545px]"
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
          disabled={activeTab === 'sound' && soundLoading}
          aria-label="Refresh recommendations"
          title="Refresh recommendations"
          className="w-8 h-8 rounded-full bg-white/[0.08] hover:bg-white/[0.16] border border-white/15 flex items-center justify-center text-white/75 hover:text-white disabled:opacity-40 transition-colors cursor-pointer shrink-0 focus-visible:outline-2 focus-visible:outline-white focus-visible:outline-offset-2"
        >
          <RefreshCw className="w-3.5 h-3.5" aria-hidden="true" />
        </button>
      </div>

      {/* Segmented Tabs — matches Listen | Curate segmented control */}
      <div
        role="tablist"
        aria-label="Recommendation filter"
        className="grid grid-cols-3 p-0.5 rounded-[9px] bg-black/40 border border-white/[0.08] shadow-inner shrink-0"
      >
        {tabs.map((tab, index) => {
          const isActive = activeTab === tab.id
          return (
            <button
              key={tab.id}
              ref={(el) => {
                tabButtonRefs.current[tab.id] = el
              }}
              type="button"
              role="tab"
              aria-selected={isActive}
              tabIndex={isActive ? 0 : -1}
              disabled={tab.disabled}
              title={tab.title}
              onClick={() => {
                if (tab.disabled) return
                selectTab(tab.id)
              }}
              onKeyDown={(event) => handleTabKeyDown(event, index)}
              className={`px-2.5 py-1 rounded-[7px] text-[12px] font-medium transition-all flex items-center justify-center truncate focus-visible:outline-2 focus-visible:outline-white focus-visible:outline-offset-2 ${
                isActive
                  ? 'bg-white/[0.12] text-white shadow-sm border border-white/[0.08] cursor-pointer'
                  : tab.disabled
                    ? 'text-[#8E8E93] border border-transparent opacity-40 cursor-not-allowed hover:text-[#8E8E93]'
                    : 'text-[#8E8E93] hover:text-[#EDEDED] border border-transparent cursor-pointer'
              }`}
            >
              <span className="truncate">{tab.label}</span>
            </button>
          )
        })}
      </div>

      {/* Artist Picker Sub-Tabs */}
      {activeTab === 'artist' && orderedSeedArtists.length > 1 && (
        <div
          role="radiogroup"
          aria-label="Filter by artist"
          className="flex items-center gap-1.5 min-w-0 shrink-0"
        >
          <span className="text-[11px] font-medium text-white/50 shrink-0">Pick:</span>
          <div className="flex items-center gap-1.5 overflow-x-auto min-w-0 py-0.5">
            {orderedSeedArtists.map((artist) => {
              const isSelected = artist === activeArtist
              return (
                <button
                  key={artist}
                  type="button"
                  role="radio"
                  aria-checked={isSelected}
                  onClick={() => {
                    setSelectedArtistState({ seedKey, artist })
                    setLocalSeen((prev) => ({
                      seedKey,
                      artistByKey: prev.seedKey === seedKey ? prev.artistByKey : {},
                      composer: prev.seedKey === seedKey ? prev.composer : [],
                      queuedSnapshot: queuedTrackIds,
                    }))
                  }}
                  className={`px-2.5 py-0.5 rounded-full text-[11px] font-medium transition-colors flex items-center gap-1.5 shrink-0 cursor-pointer focus-visible:outline-2 focus-visible:outline-white focus-visible:outline-offset-2 ${
                    isSelected
                      ? 'bg-[#D4AF37]/15 text-[#F3D77A] border border-[#D4AF37]/40'
                      : 'bg-white/[0.06] hover:bg-white/[0.12] text-white/70 hover:text-white border border-white/10'
                  }`}
                >
                  {isSelected && (
                    <span className="w-1.5 h-1.5 rounded-full bg-[#D4AF37] shrink-0" aria-hidden="true" />
                  )}
                  <span>{artist}</span>
                </button>
              )
            })}
          </div>
        </div>
      )}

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
                onClick={() => setSoundRefreshTick((n) => n + 1)}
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
              const artistLabel =
                (item.singers && item.singers.length > 0 ? item.singers.join(', ') : '') ||
                liveTrack?.artistCredit ||
                ''
              const composerLabel = item.composer || liveTrack?.composerName || artistLabel
              const creditLabel = activeTab === 'artist' ? (artistLabel || composerLabel) : composerLabel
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
                    {(albumLabel || creditLabel) && (
                      <div
                        className="flex items-center gap-1 min-w-0 text-xs text-white/60 mt-0.5"
                        title={[albumLabel, creditLabel].filter(Boolean).join(' · ')}
                      >
                        {albumLabel && creditLabel ? (
                          <>
                            <span className="min-w-0 truncate">{albumLabel}</span>
                            <span className="shrink-0" aria-hidden="true">·</span>
                            <span className="shrink-0 max-w-[48%] truncate">{creditLabel}</span>
                          </>
                        ) : (
                          <span className="truncate">{albumLabel || creditLabel}</span>
                        )}
                      </div>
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

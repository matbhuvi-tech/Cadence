import React, { useEffect, useMemo, useRef, useState } from 'react';
import { ArrowLeft, Check, Disc3, ListPlus, Pause, Play, RefreshCw, Settings } from 'lucide-react';
import type { CoreSnapshot } from '../../services/coreRemoteClient';
import type { QueueSessionOptions, QueueSessionResult } from '../../hooks/useRemoteSocket';
import type { EngineKind, PlaybackStatus } from '../../types/remote';
import { getArtworkUrl } from '../../services/api';
import { validateCachedMix } from '../../services/cachedMixes';
import {
  buildLocalMoreLikeThisMatches,
  extractSeedComposerOrAlbumArtist,
  extractSeedTrackArtists,
  orderArtistsForPicker,
  type MobileSimilarPreviewResponse,
  type MobileSimilarTrackItem,
  type MoreLikeThisTab,
} from '../../services/moreLikeThisFilters';
import { postRecommendation, readRecommendationHost } from '../../services/recommendationSettings';

export type SimilarTrackItem = MobileSimilarTrackItem;
type SimilarPreviewResponse = MobileSimilarPreviewResponse;

export interface MoreLikeThisViewProps {
  seedTrackId: string;
  seedTitle: string;
  snapshot: CoreSnapshot;
  status: PlaybackStatus;
  token: string;
  baseUrl?: string;
  engineKind?: EngineKind;
  getArtworkVersion?: (releaseId: string) => number | undefined;
  initialHost?: string;
  submitSession?: (
    snapshot: CoreSnapshot,
    ids: string[],
    options?: QueueSessionOptions
  ) => Promise<QueueSessionResult>;
  enqueue?: (
    snapshot: CoreSnapshot,
    ids: string[],
    options?: QueueSessionOptions
  ) => Promise<boolean>;
  onBack: () => void;
  onPlayPause: () => void;
  onOpenSettings?: () => void;
  onTriggerToast?: (message: string) => void;
}

/** Isolated progress bar so 1 Hz playback ticks never re-render the 5-item recommendation list. */
const IsolatedMiniProgress: React.FC<{ status: PlaybackStatus }> = ({ status }) => {
  const [pos, setPos] = useState<number>(status.positionSecs);
  const anchorRef = useRef({ pos: status.positionSecs, at: performance.now() });

  useEffect(() => {
    anchorRef.current = { pos: status.positionSecs, at: performance.now() };
    setPos(status.positionSecs);
  }, [status.positionSecs, status.isPlaying, status.isPaused, status.currentFile]);

  useEffect(() => {
    if (!status.isPlaying || status.isPaused) return;
    anchorRef.current = { pos: status.positionSecs, at: performance.now() };
    const tick = () => {
      const elapsed = Math.max(0, (performance.now() - anchorRef.current.at) / 1000);
      setPos(Math.min(status.durationSecs || Number.POSITIVE_INFINITY, anchorRef.current.pos + elapsed));
    };
    let timer: number | undefined;
    const onVis = () => {
      if (document.visibilityState === 'visible') {
        tick();
        if (timer === undefined) timer = window.setInterval(tick, 1000);
      } else if (timer !== undefined) {
        window.clearInterval(timer);
        timer = undefined;
      }
    };
    onVis();
    document.addEventListener('visibilitychange', onVis);
    return () => {
      if (timer !== undefined) window.clearInterval(timer);
      document.removeEventListener('visibilitychange', onVis);
    };
  }, [status.isPlaying, status.isPaused, status.durationSecs, status.currentFile]);

  const pct = status.durationSecs > 0 ? Math.min(100, Math.max(0, (pos / status.durationSecs) * 100)) : 0;

  return (
    <div className="relative mt-1.5 h-1 w-full rounded-full bg-zinc-800 overflow-hidden">
      <div
        className="h-full rounded-full bg-[#D4AF37]"
        style={{ width: `${pct}%` }}
      />
    </div>
  );
};

export const MoreLikeThisView: React.FC<MoreLikeThisViewProps> = ({
  seedTrackId,
  seedTitle,
  snapshot,
  status,
  token,
  baseUrl,
  engineKind,
  getArtworkVersion,
  initialHost,
  submitSession,
  enqueue,
  onBack,
  onPlayPause,
  onOpenSettings,
  onTriggerToast,
}) => {
  const [activeTab, setActiveTab] = useState<MoreLikeThisTab>('sound');
  const [selectedArtistState, setSelectedArtistState] = useState<{
    seedKey: string;
    artist: string;
  } | null>(null);
  const [soundLoading, setSoundLoading] = useState<boolean>(true);
  const [soundError, setSoundError] = useState<string | null>(null);
  const [soundPreview, setSoundPreview] = useState<SimilarPreviewResponse | null>(null);
  const [queuedIds, setQueuedIds] = useState<Set<string>>(() => new Set());
  const [busyIds, setBusyIds] = useState<Set<string>>(() => new Set());
  const [addingAll, setAddingAll] = useState<boolean>(false);
  const [soundRefreshTick, setSoundRefreshTick] = useState<number>(0);

  const seedKey = `${snapshot.libraryId}:${seedTrackId}`;
  const liveQueueTrackIdList = useMemo(
    () => snapshot.queue.entries.map((e) => e.trackId),
    [snapshot.queue.entries]
  );

  const [localSeen, setLocalSeen] = useState<{
    seedKey: string;
    artistByKey: Record<string, string[]>;
    composer: string[];
    queuedSnapshot: string[];
  }>(() => ({
    seedKey,
    artistByKey: {},
    composer: [],
    queuedSnapshot: liveQueueTrackIdList,
  }));

  const submittingKeysRef = useRef<Set<string>>(new Set());
  const commandIdsRef = useRef<Map<string, string>>(new Map());
  const soundSeenTrackIdsRef = useRef<Set<string>>(new Set());
  const tabButtonRefs = useRef<Record<MoreLikeThisTab, HTMLButtonElement | null>>({
    sound: null,
    artist: null,
    composer: null,
  });
  const prevSeedKeyRef = useRef<string>(seedKey);

  const host = useMemo(() => {
    const configured = initialHost?.trim() || readRecommendationHost();
    return configured.replace(/\/+$/, '');
  }, [initialHost, soundRefreshTick]);

  // Index live catalog tracks by ID for artwork releaseId & composer enrichment
  const catalogById = useMemo(() => {
    const map = new Map<string, CoreSnapshot['catalog']['tracks'][number]>();
    for (const t of snapshot.catalog.tracks) {
      map.set(t.id, t);
    }
    return map;
  }, [snapshot.catalog.tracks]);

  const seedTrack = catalogById.get(seedTrackId);
  const seedArtists = useMemo(() => extractSeedTrackArtists(seedTrack), [seedTrack]);
  const seedComposerFilter = useMemo(
    () => extractSeedComposerOrAlbumArtist(seedTrack),
    [seedTrack]
  );
  const orderedSeedArtists = useMemo(
    () => orderArtistsForPicker(seedArtists, seedComposerFilter),
    [seedArtists, seedComposerFilter]
  );
  const activeArtist =
    selectedArtistState?.seedKey === seedKey &&
    orderedSeedArtists.includes(selectedArtistState.artist)
      ? selectedArtistState.artist
      : (orderedSeedArtists[0] ?? '');
  const activeArtistKey = activeArtist.trim().toLowerCase();
  const hasArtistFilter = orderedSeedArtists.length > 0;
  const hasComposerFilter = seedComposerFilter !== null;

  const liveQueueTrackIds = useMemo(
    () => new Set(liveQueueTrackIdList),
    [liveQueueTrackIdList]
  );

  // Reset per-seed state when the seed track or library changes
  useEffect(() => {
    if (prevSeedKeyRef.current !== seedKey) {
      prevSeedKeyRef.current = seedKey;
      soundSeenTrackIdsRef.current.clear();
      setActiveTab('sound');
      setSelectedArtistState(null);
      setQueuedIds(new Set());
      setLocalSeen({
        seedKey,
        artistByKey: {},
        composer: [],
        queuedSnapshot: liveQueueTrackIdList,
      });
    }
  }, [seedKey, liveQueueTrackIdList]);

  // Fetch 5 related songs for the pinned seedTrackId (For You tab)
  useEffect(() => {
    if (!host) {
      setSoundLoading(false);
      setSoundPreview(null);
      setSoundError('Set your Recommendation Engine IP address in Settings.');
      return;
    }

    const controller = new AbortController();
    setSoundLoading(true);
    setSoundError(null);

    const queueIds = snapshot.queue.entries.map((e) => e.trackId);
    const excludeIds = Array.from(new Set([...queueIds, ...soundSeenTrackIdsRef.current]));

    const querySimilar = async (exclude: string[]): Promise<SimilarPreviewResponse> => {
      const typed = await postRecommendation<SimilarPreviewResponse>(host, 'query', {
        signal: controller.signal,
        timeoutMs: 60000,
        body: JSON.stringify({
          version: 1,
          mode: 'similar',
          seed: seedTrackId,
          library: snapshot.libraryId,
          exclude,
          limit: 5,
          prefer_dsd: true,
        }),
      });
      if (typed.library && typed.library !== snapshot.libraryId) {
        throw new Error('Library mismatch. Check your Recommendation Engine connection.');
      }
      return typed;
    };

    querySimilar(excludeIds)
      .then(async (data) => {
        if (controller.signal.aborted) return;
        if ((data.results?.length ?? 0) === 0 && soundSeenTrackIdsRef.current.size > 0) {
          soundSeenTrackIdsRef.current.clear();
          const wrapped = await querySimilar(queueIds);
          if (controller.signal.aborted) return;
          setSoundPreview(wrapped);
          setSoundLoading(false);
          return;
        }
        setSoundPreview(data);
        setSoundLoading(false);
      })
      .catch((err) => {
        if (controller.signal.aborted) return;
        setSoundError(err instanceof Error ? err.message : 'Recommendation Engine is unavailable.');
        setSoundLoading(false);
      });

    return () => controller.abort();
    // Pinned on seedTrackId + libraryId + manual soundRefreshTick so playback advances do not reset the list
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [host, seedTrackId, snapshot.libraryId, soundRefreshTick]);

  const localPreview = useMemo(() => {
    if (activeTab === 'sound') return null;
    const isSameSeed = localSeen.seedKey === seedKey;
    const activeSeen =
      activeTab === 'artist'
        ? isSameSeed
          ? (localSeen.artistByKey[activeArtistKey] ?? [])
          : []
        : isSameSeed
          ? localSeen.composer
          : [];
    const baseQueued = isSameSeed ? localSeen.queuedSnapshot : liveQueueTrackIdList;
    const selectedArtist = activeTab === 'artist' ? activeArtist : undefined;
    const excludeTrackIds = Array.from(new Set([...baseQueued, ...activeSeen]));
    const initial = buildLocalMoreLikeThisMatches({
      tab: activeTab,
      seedTrack,
      catalogTracks: snapshot.catalog.tracks,
      excludeTrackIds,
      selectedArtist,
      limit: 5,
    });
    if (initial.results.length === 0 && activeSeen.length > 0) {
      return buildLocalMoreLikeThisMatches({
        tab: activeTab,
        seedTrack,
        catalogTracks: snapshot.catalog.tracks,
        excludeTrackIds: baseQueued,
        selectedArtist,
        limit: 5,
      });
    }
    return initial;
  }, [
    activeTab,
    activeArtist,
    activeArtistKey,
    localSeen,
    seedKey,
    liveQueueTrackIdList,
    seedTrack,
    snapshot.catalog.tracks,
  ]);

  const preview = activeTab === 'sound' ? soundPreview : localPreview;
  const loading = activeTab === 'sound' ? soundLoading : false;
  const error = activeTab === 'sound' ? soundError : null;

  function handleRefresh() {
    if (activeTab === 'sound') {
      if (soundPreview?.results) {
        for (const item of soundPreview.results) {
          if (item.id) soundSeenTrackIdsRef.current.add(item.id);
        }
      }
      setSoundRefreshTick((n) => n + 1);
      return;
    }

    const shownIds = (localPreview?.results ?? []).map((item) => item.id).filter(Boolean);
    const selectedArtist = activeTab === 'artist' ? activeArtist : undefined;
    setLocalSeen((prev) => {
      const prevArtistByKey = prev.seedKey === seedKey ? prev.artistByKey : {};
      const prevComposer = prev.seedKey === seedKey ? prev.composer : [];
      const currentSeen =
        activeTab === 'artist' ? (prevArtistByKey[activeArtistKey] ?? []) : prevComposer;
      const nextSeen = Array.from(new Set([...currentSeen, ...shownIds]));
      const nextCheck = buildLocalMoreLikeThisMatches({
        tab: activeTab,
        seedTrack,
        catalogTracks: snapshot.catalog.tracks,
        excludeTrackIds: Array.from(new Set([...liveQueueTrackIdList, ...nextSeen])),
        selectedArtist,
        limit: 5,
      });
      const wrappedSeen = nextCheck.results.length === 0 && nextSeen.length > 0 ? [] : nextSeen;
      if (activeTab === 'artist') {
        return {
          seedKey,
          artistByKey: { ...prevArtistByKey, [activeArtistKey]: wrappedSeen },
          composer: prevComposer,
          queuedSnapshot: liveQueueTrackIdList,
        };
      }
      return {
        seedKey,
        artistByKey: prevArtistByKey,
        composer: wrappedSeen,
        queuedSnapshot: liveQueueTrackIdList,
      };
    });
  }

  // Escape key navigates back to Now Playing
  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        e.preventDefault();
        onBack();
      }
    };
    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, [onBack]);

  function getStableCommandId(key: string): string {
    const existing = commandIdsRef.current.get(key);
    if (existing) return existing;
    const id = `mlt_${Date.now().toString(36)}_${Math.random().toString(36).slice(2, 8)}`;
    commandIdsRef.current.set(key, id);
    return id;
  }

  async function appendTrackIds(tracks: SimilarTrackItem[], batchKey: string) {
    if ((!submitSession && !enqueue) || tracks.length === 0) return;
    if (submittingKeysRef.current.has(batchKey)) return;

    const validation = validateCachedMix(
      {
        tracks: tracks.map((t) => ({
          id: t.id,
          title: t.title,
          album: t.album ?? undefined,
          reasons: t.reasons ?? [],
        })),
      },
      snapshot.catalog.tracks,
      snapshot.queue.entries.map((e) => e.trackId)
    );

    const ids = validation.appendableTracks.map((t) => t.id);
    if (ids.length === 0) {
      setQueuedIds((prev) => {
        const next = new Set(prev);
        for (const t of tracks) next.add(t.id);
        return next;
      });
      return;
    }

    submittingKeysRef.current.add(batchKey);
    const commandId = getStableCommandId(`${snapshot.revision}:${batchKey}:${ids.join(',')}`);
    if (ids.length === 1) {
      setBusyIds((prev) => new Set(prev).add(ids[0]));
    } else {
      setAddingAll(true);
    }

    try {
      let ok = false;
      let errMsg: string | undefined;
      if (submitSession) {
        const res = await submitSession(snapshot, ids, { mode: 'append', commandId });
        ok = res.ok;
        errMsg = res.error;
      } else if (enqueue) {
        ok = await enqueue(snapshot, ids, { mode: 'append', commandId });
      }
      if (ok) {
        setQueuedIds((prev) => {
          const next = new Set(prev);
          for (const id of ids) next.add(id);
          return next;
        });
        commandIdsRef.current.delete(`${snapshot.revision}:${batchKey}:${ids.join(',')}`);
        onTriggerToast?.(
          ids.length === 1
            ? `Added "${tracks[0].title}" to queue`
            : `Added ${ids.length} songs to queue`
        );
      } else {
        onTriggerToast?.(errMsg || 'Could not append to queue. Playback preserved.');
      }
    } catch {
      onTriggerToast?.('Could not append to queue. Playback preserved.');
    } finally {
      submittingKeysRef.current.delete(batchKey);
      if (ids.length === 1) {
        setBusyIds((prev) => {
          const next = new Set(prev);
          next.delete(ids[0]);
          return next;
        });
      } else {
        setAddingAll(false);
      }
    }
  }

  const items = preview?.results ?? [];
  const remainingUnqueued = items.filter((item) => !queuedIds.has(item.id) && !liveQueueTrackIds.has(item.id));

  const stream = status.streamInfo;
  const miniTitle = stream?.title || (status.currentFile ? status.currentFile.split(/[/\\]/).pop() : seedTitle);
  const miniOutput = status.activeDevice ? status.activeDevice.replace(/^\[.*?\]\s*/, '') : 'Cadence';
  const miniArtworkId = stream?.releaseId || status.currentFile || '';
  const miniArtworkUrl = miniArtworkId
    ? getArtworkUrl(miniArtworkId, token, baseUrl, engineKind, getArtworkVersion?.(miniArtworkId))
    : '';

  const tabs: Array<{
    id: MoreLikeThisTab;
    label: string;
    disabled: boolean;
    title: string;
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
  ];

  function selectTab(tabId: MoreLikeThisTab) {
    setActiveTab(tabId);
    if (tabId !== 'sound') {
      setLocalSeen((prev) => ({
        seedKey,
        artistByKey: prev.seedKey === seedKey ? prev.artistByKey : {},
        composer: prev.seedKey === seedKey ? prev.composer : [],
        queuedSnapshot: liveQueueTrackIdList,
      }));
    }
  }

  function handleTabKeyDown(event: React.KeyboardEvent<HTMLButtonElement>, currentIndex: number) {
    const enabledIndices = tabs
      .map((tab, idx) => (tab.disabled ? -1 : idx))
      .filter((idx) => idx >= 0);
    if (enabledIndices.length === 0) return;

    let targetIndex: number | undefined;
    if (event.key === 'ArrowRight') {
      const pos = enabledIndices.indexOf(currentIndex);
      targetIndex = enabledIndices[(pos + 1) % enabledIndices.length];
    } else if (event.key === 'ArrowLeft') {
      const pos = enabledIndices.indexOf(currentIndex);
      targetIndex = enabledIndices[(pos - 1 + enabledIndices.length) % enabledIndices.length];
    } else if (event.key === 'Home') {
      targetIndex = enabledIndices[0];
    } else if (event.key === 'End') {
      targetIndex = enabledIndices[enabledIndices.length - 1];
    }

    if (targetIndex === undefined) return;
    event.preventDefault();
    const nextTab = tabs[targetIndex];
    if (!nextTab) return;
    selectTab(nextTab.id);
    tabButtonRefs.current[nextTab.id]?.focus();
  }

  return (
    <div
      role="dialog"
      aria-modal="true"
      aria-label="More Like This"
      className="flex-1 flex flex-col justify-between bg-[#0B0C0F] text-zinc-100 max-w-md mx-auto w-full h-full select-none overflow-hidden"
    >
      {/* Top Bar */}
      <header className="flex items-center justify-between px-3 pt-3 pb-2 shrink-0">
        <button
          type="button"
          onClick={onBack}
          aria-label="Back to Now Playing"
          className="min-w-[44px] min-h-[44px] rounded-full flex items-center justify-center text-zinc-200 hover:text-white hover:bg-zinc-800/60 active:scale-95 transition-all"
        >
          <ArrowLeft className="w-6 h-6" />
        </button>
        <h1 className="text-lg font-semibold tracking-tight text-zinc-100">More Like This</h1>
        <button
          type="button"
          onClick={handleRefresh}
          disabled={activeTab === 'sound' && soundLoading}
          aria-label="Refresh recommendations"
          className="min-w-[44px] min-h-[44px] rounded-full flex items-center justify-center text-zinc-400 hover:text-white hover:bg-zinc-800/60 disabled:opacity-40 active:scale-95 transition-all"
        >
          <RefreshCw className="w-4 h-4" />
        </button>
      </header>

      {/* Segmented Tabs & Artist Picker */}
      <div className="px-4 pb-2 space-y-2 shrink-0">
        <div
          role="tablist"
          aria-label="Recommendation filter"
          className="grid grid-cols-3 p-0.5 rounded-[10px] bg-zinc-950/80 border border-white/[0.08] shadow-inner"
        >
          {tabs.map((tab, index) => {
            const isActive = activeTab === tab.id;
            return (
              <button
                key={tab.id}
                ref={(el) => {
                  tabButtonRefs.current[tab.id] = el;
                }}
                type="button"
                role="tab"
                aria-selected={isActive}
                tabIndex={isActive ? 0 : -1}
                disabled={tab.disabled}
                title={tab.title}
                onClick={() => {
                  if (tab.disabled) return;
                  selectTab(tab.id);
                }}
                onKeyDown={(event) => handleTabKeyDown(event, index)}
                className={`min-h-[36px] px-2.5 py-1.5 rounded-[8px] text-xs font-medium transition-all flex items-center justify-center truncate focus-visible:outline-2 focus-visible:outline-white focus-visible:outline-offset-2 ${
                  isActive
                    ? 'bg-white/[0.12] text-white shadow-sm border border-white/[0.08]'
                    : tab.disabled
                      ? 'text-zinc-500 border border-transparent opacity-40 cursor-not-allowed'
                      : 'text-zinc-400 hover:text-zinc-200 border border-transparent'
                }`}
              >
                <span className="truncate">{tab.label}</span>
              </button>
            );
          })}
        </div>

        {activeTab === 'artist' && orderedSeedArtists.length > 1 && (
          <div
            role="radiogroup"
            aria-label="Filter by artist"
            className="flex items-center gap-1.5 min-w-0"
          >
            <span className="text-[11px] font-medium text-zinc-500 shrink-0">Pick:</span>
            <div className="flex items-center gap-1.5 overflow-x-auto no-scrollbar min-w-0 py-0.5">
              {orderedSeedArtists.map((artist) => {
                const isSelected = artist === activeArtist;
                return (
                  <button
                    key={artist}
                    type="button"
                    role="radio"
                    aria-checked={isSelected}
                    onClick={() => {
                      setSelectedArtistState({ seedKey, artist });
                      setLocalSeen((prev) => ({
                        seedKey,
                        artistByKey: prev.seedKey === seedKey ? prev.artistByKey : {},
                        composer: prev.seedKey === seedKey ? prev.composer : [],
                        queuedSnapshot: liveQueueTrackIdList,
                      }));
                    }}
                    className={`min-h-[32px] px-3 py-1 rounded-full text-xs font-medium transition-colors flex items-center gap-1.5 shrink-0 focus-visible:outline-2 focus-visible:outline-white focus-visible:outline-offset-2 ${
                      isSelected
                        ? 'bg-[#D4AF37]/15 text-[#F3D77A] border border-[#D4AF37]/40'
                        : 'bg-zinc-900/90 hover:bg-zinc-800 text-zinc-400 hover:text-zinc-200 border border-zinc-800'
                    }`}
                  >
                    {isSelected && (
                      <span
                        className="w-1.5 h-1.5 rounded-full bg-[#D4AF37] shrink-0"
                        aria-hidden="true"
                      />
                    )}
                    <span>{artist}</span>
                  </button>
                );
              })}
            </div>
          </div>
        )}
      </div>

      {/* Main Content */}
      <div className="flex-1 overflow-y-auto px-4 pb-3 no-scrollbar">
        {preview?.notice && (
          <div className="mb-3 rounded-xl bg-zinc-900/90 border border-zinc-800 px-3 py-2 text-xs text-zinc-400">
            {preview.notice}
          </div>
        )}

        {loading && (
          <div className="flex flex-col gap-3.5 py-2" aria-busy="true" aria-label="Loading related songs">
            {[0, 1, 2, 3, 4].map((idx) => (
              <div key={idx} className="flex items-center gap-3.5 py-1">
                <div className="w-14 h-14 rounded-xl bg-zinc-900 border border-zinc-800/80 shrink-0" />
                <div className="flex-1 min-w-0 space-y-2">
                  <div className="h-4 w-3/4 rounded bg-zinc-900" />
                  <div className="h-3 w-1/2 rounded bg-zinc-900/80" />
                  <div className="h-3 w-2/5 rounded bg-zinc-900/60" />
                </div>
                <div className="w-11 h-11 rounded-full bg-zinc-900 shrink-0" />
              </div>
            ))}
          </div>
        )}

        {!loading && error && (
          <div className="mt-6 rounded-2xl bg-zinc-900/80 border border-zinc-800 p-5 text-center space-y-3">
            <p className="text-sm text-zinc-200 font-medium">{error}</p>
            <div className="flex items-center justify-center gap-2 pt-1">
              <button
                type="button"
                onClick={() => setSoundRefreshTick((n) => n + 1)}
                className="min-h-[44px] px-4 rounded-xl bg-zinc-800 hover:bg-zinc-700 text-xs font-semibold text-zinc-100"
              >
                Retry
              </button>
              {onOpenSettings && (
                <button
                  type="button"
                  onClick={onOpenSettings}
                  className="min-h-[44px] px-4 rounded-xl bg-[#D4AF37]/15 border border-[#D4AF37]/40 text-xs font-semibold text-[#D4AF37] flex items-center gap-1.5"
                >
                  <Settings className="w-3.5 h-3.5" />
                  <span>Settings</span>
                </button>
              )}
            </div>
          </div>
        )}

        {!loading && !error && items.length === 0 && (
          <div className="mt-6 rounded-2xl bg-zinc-900/80 border border-zinc-800 p-5 text-center">
            <p className="text-sm text-zinc-300">
              {preview?.suggestion || 'No related songs found for this track yet.'}
            </p>
          </div>
        )}

        {!loading && !error && items.length > 0 && (
          <>
            <ul className="flex flex-col divide-y divide-zinc-900/80" aria-label="Related songs">
              {items.map((item) => {
                const liveTrack = catalogById.get(item.id);
                const releaseId = item.release_id || liveTrack?.releaseId || '';
                const artworkUrl = releaseId
                  ? getArtworkUrl(releaseId, token, baseUrl, engineKind, getArtworkVersion?.(releaseId))
                  : '';
                const albumLabel = item.album || liveTrack?.album || '';
                const artistLabel =
                  (item.singers && item.singers.length > 0 ? item.singers.join(', ') : '') ||
                  liveTrack?.artist ||
                  '';
                const composerLabel = item.composer || liveTrack?.composerName || artistLabel;
                const creditLabel =
                  activeTab === 'artist' ? artistLabel || composerLabel : composerLabel;
                const formatUpper = (item.format || liveTrack?.format || '').toUpperCase();
                const isDsd =
                  Boolean(item.is_dsd) ||
                  formatUpper.includes('DSD') ||
                  formatUpper === 'DSF' ||
                  formatUpper === 'DFF';
                const isQueued = queuedIds.has(item.id) || liveQueueTrackIds.has(item.id);
                const isBusy = busyIds.has(item.id);

                return (
                  <li
                    key={item.id}
                    className="flex items-center gap-3.5 py-3"
                  >
                    {/* Album Artwork */}
                    <div className="w-14 h-14 rounded-xl overflow-hidden bg-zinc-900 border border-zinc-800/80 shrink-0 flex items-center justify-center">
                      {artworkUrl ? (
                        <img
                          src={artworkUrl}
                          alt={albumLabel || item.title}
                          loading="lazy"
                          className="w-full h-full object-cover"
                        />
                      ) : (
                        <Disc3 className="w-6 h-6 text-zinc-600" />
                      )}
                    </div>

                    {/* Title, Album, Composer */}
                    <div className="min-w-0 flex-1">
                      <div className="flex items-center gap-1.5">
                        <p className="text-[15px] font-semibold text-zinc-100 truncate leading-snug">
                          {item.title}
                        </p>
                        {isDsd && (
                          <span className="px-1.5 py-0.5 rounded bg-[#D4AF37]/15 border border-[#D4AF37]/30 text-[9px] font-mono font-bold text-[#D4AF37] shrink-0">
                            DSD
                          </span>
                        )}
                      </div>
                      {albumLabel && (
                        <p className="text-xs text-zinc-400 truncate mt-0.5">
                          {albumLabel}
                        </p>
                      )}
                      {creditLabel && (
                        <p className="text-xs text-zinc-500 truncate mt-0.5">
                          {creditLabel}
                        </p>
                      )}
                    </div>

                    {/* Append to Queue Button */}
                    <button
                      type="button"
                      disabled={isQueued || isBusy || addingAll}
                      onClick={() => void appendTrackIds([item], `single:${item.id}`)}
                      aria-label={
                        isQueued
                          ? `${item.title} added to queue`
                          : `Add ${item.title} to queue`
                      }
                      className={`w-11 h-11 rounded-full flex items-center justify-center shrink-0 transition-all active:scale-95 ${
                        isQueued
                          ? 'bg-[#D4AF37]/15 border border-[#D4AF37]/40 text-[#D4AF37]'
                          : 'bg-[#171920] hover:bg-[#1F222B] border border-zinc-800/90 text-[#D4AF37] disabled:opacity-50'
                      }`}
                    >
                      {isQueued ? (
                        <Check className="w-5 h-5" />
                      ) : (
                        <ListPlus className="w-5 h-5" />
                      )}
                    </button>
                  </li>
                );
              })}
            </ul>

            {remainingUnqueued.length > 1 && (
              <div className="pt-3 pb-1">
                <button
                  type="button"
                  disabled={addingAll}
                  onClick={() => void appendTrackIds(remainingUnqueued, `all:${seedTrackId}`)}
                  className="w-full min-h-[44px] rounded-xl bg-[#171920] hover:bg-[#1F222B] border border-zinc-800/90 text-xs font-semibold text-zinc-200 disabled:opacity-50 active:scale-[0.99] transition-all"
                >
                  {addingAll
                    ? 'Adding to queue…'
                    : `Add all ${remainingUnqueued.length} to queue`}
                </button>
              </div>
            )}
          </>
        )}
      </div>

      {/* Persistent Bottom Mini-Player Bar */}
      <div className="px-4 pb-4 pt-2 shrink-0">
        <div
          onClick={onBack}
          role="button"
          tabIndex={0}
          onKeyDown={(e) => {
            if (e.key === 'Enter' || e.key === ' ') {
              e.preventDefault();
              onBack();
            }
          }}
          className="rounded-2xl bg-[#15171D] border border-zinc-800/90 px-3 py-2.5 flex items-center gap-3 cursor-pointer active:scale-[0.99] transition-transform"
        >
          <div className="w-11 h-11 rounded-lg overflow-hidden bg-zinc-900 border border-zinc-800 shrink-0 flex items-center justify-center">
            {miniArtworkUrl ? (
              <img
                src={miniArtworkUrl}
                alt={miniTitle || 'Now Playing'}
                className="w-full h-full object-cover"
              />
            ) : (
              <Disc3 className="w-5 h-5 text-[#D4AF37]" />
            )}
          </div>

          <div className="min-w-0 flex-1">
            <p className="text-xs font-semibold text-zinc-100 truncate">{miniTitle}</p>
            <p className="text-[11px] text-zinc-400 truncate">{miniOutput}</p>
            <IsolatedMiniProgress status={status} />
          </div>

          <button
            type="button"
            onClick={(e) => {
              e.stopPropagation();
              onPlayPause();
            }}
            aria-label={status.isPlaying && !status.isPaused ? 'Pause' : 'Play'}
            className="w-11 h-11 rounded-full flex items-center justify-center text-zinc-100 hover:bg-zinc-800/70 active:scale-95 shrink-0"
          >
            {status.isPlaying && !status.isPaused ? (
              <Pause className="w-5 h-5 fill-current" />
            ) : (
              <Play className="w-5 h-5 fill-current translate-x-0.5" />
            )}
          </button>
        </div>
      </div>
    </div>
  );
};

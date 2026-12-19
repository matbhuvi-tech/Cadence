import React, { useEffect, useMemo, useRef, useState } from 'react';
import { ArrowLeft, Check, Disc3, ListPlus, Pause, Play, RefreshCw, Settings } from 'lucide-react';
import type { CoreSnapshot } from '../../services/coreRemoteClient';
import type { QueueSessionOptions, QueueSessionResult } from '../../hooks/useRemoteSocket';
import type { EngineKind, PlaybackStatus } from '../../types/remote';
import { getArtworkUrl } from '../../services/api';
import { validateCachedMix } from '../../services/cachedMixes';
import { readRecommendationHost } from '../../services/recommendationSettings';

export interface SimilarTrackItem {
  id: string;
  title: string;
  album?: string | null;
  composer?: string | null;
  singers?: string[];
  release_id?: string | null;
  format?: string | null;
  edition?: string | null;
  seconds?: number | null;
  score?: number;
  reasons?: string[];
  is_dsd?: boolean;
  is_pggb?: boolean;
  preferred_dsd_used?: boolean;
}

interface SimilarPreviewResponse {
  library: string;
  as_of: string;
  results: SimilarTrackItem[];
  ranking_source?: string;
  notice?: string;
  suggestion?: string;
}

export interface MoreLikeThisViewProps {
  seedTrackId: string;
  seedTitle: string;
  snapshot: CoreSnapshot;
  status: PlaybackStatus;
  token: string;
  baseUrl?: string;
  engineKind?: EngineKind;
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
  initialHost,
  submitSession,
  enqueue,
  onBack,
  onPlayPause,
  onOpenSettings,
  onTriggerToast,
}) => {
  const [loading, setLoading] = useState<boolean>(true);
  const [error, setError] = useState<string | null>(null);
  const [preview, setPreview] = useState<SimilarPreviewResponse | null>(null);
  const [queuedIds, setQueuedIds] = useState<Set<string>>(() => new Set());
  const [busyIds, setBusyIds] = useState<Set<string>>(() => new Set());
  const [addingAll, setAddingAll] = useState<boolean>(false);
  const [refreshTick, setRefreshTick] = useState<number>(0);

  const submittingKeysRef = useRef<Set<string>>(new Set());
  const commandIdsRef = useRef<Map<string, string>>(new Map());
  const seenTrackIdsRef = useRef<Set<string>>(new Set());
  const prevSeedKeyRef = useRef<string>(`${snapshot.libraryId}:${seedTrackId}`);

  const host = useMemo(() => {
    const configured = initialHost?.trim() || readRecommendationHost();
    return configured.replace(/\/+$/, '');
  }, [initialHost, refreshTick]);

  // Index live catalog tracks by ID for artwork releaseId & composer enrichment
  const catalogById = useMemo(() => {
    const map = new Map<string, CoreSnapshot['catalog']['tracks'][number]>();
    for (const t of snapshot.catalog.tracks) {
      map.set(t.id, t);
    }
    return map;
  }, [snapshot.catalog.tracks]);

  const liveQueueTrackIds = useMemo(
    () => new Set(snapshot.queue.entries.map((e) => e.trackId)),
    [snapshot.queue.entries]
  );

  // Fetch 5 related songs for the pinned seedTrackId
  useEffect(() => {
    const seedKey = `${snapshot.libraryId}:${seedTrackId}`;
    if (prevSeedKeyRef.current !== seedKey) {
      prevSeedKeyRef.current = seedKey;
      seenTrackIdsRef.current.clear();
    }

    if (!host) {
      setLoading(false);
      setPreview(null);
      setError('Set your Recommendation Engine IP address in Settings.');
      return;
    }

    const controller = new AbortController();
    setLoading(true);
    setError(null);

    const queuedIds = snapshot.queue.entries.map((e) => e.trackId);
    const excludeIds = Array.from(new Set([...queuedIds, ...seenTrackIdsRef.current]));

    const querySimilar = async (exclude: string[]): Promise<SimilarPreviewResponse> => {
      const resp = await fetch(`${host}/v1/query`, {
        method: 'POST',
        signal: controller.signal,
        credentials: 'omit',
        redirect: 'error',
        referrerPolicy: 'no-referrer',
        headers: { 'Content-Type': 'application/json' },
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
      const data = await resp.json().catch(() => ({}));
      if (!resp.ok) {
        throw new Error(typeof data.error === 'string' ? data.error : 'Could not load related songs.');
      }
      const typed = data as SimilarPreviewResponse;
      if (typed.library && typed.library !== snapshot.libraryId) {
        throw new Error('Library mismatch. Check your Recommendation Engine connection.');
      }
      return typed;
    };

    querySimilar(excludeIds)
      .then(async (data) => {
        if (controller.signal.aborted) return;
        if ((data.results?.length ?? 0) === 0 && seenTrackIdsRef.current.size > 0) {
          seenTrackIdsRef.current.clear();
          const wrapped = await querySimilar(queuedIds);
          if (controller.signal.aborted) return;
          setPreview(wrapped);
          setLoading(false);
          return;
        }
        setPreview(data);
        setLoading(false);
      })
      .catch((err) => {
        if (controller.signal.aborted) return;
        setError(err instanceof Error ? err.message : 'Recommendation Engine is unavailable.');
        setLoading(false);
      });

    return () => controller.abort();
    // Pinned on seedTrackId + libraryId + manual refreshTick so playback advances do not reset the list
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [host, seedTrackId, snapshot.libraryId, refreshTick]);

  function handleRefresh() {
    if (preview?.results) {
      for (const item of preview.results) {
        if (item.id) seenTrackIdsRef.current.add(item.id);
      }
    }
    setRefreshTick((n) => n + 1);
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
  const miniArtworkUrl = miniArtworkId ? getArtworkUrl(miniArtworkId, token, baseUrl, engineKind) : '';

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
          disabled={loading}
          aria-label="Refresh recommendations"
          className="min-w-[44px] min-h-[44px] rounded-full flex items-center justify-center text-zinc-400 hover:text-white hover:bg-zinc-800/60 disabled:opacity-40 active:scale-95 transition-all"
        >
          <RefreshCw className="w-4 h-4" />
        </button>
      </header>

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
                onClick={() => setRefreshTick((n) => n + 1)}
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
                  ? getArtworkUrl(releaseId, token, baseUrl, engineKind)
                  : '';
                const albumLabel = item.album || liveTrack?.album || '';
                const composerLabel =
                  item.composer ||
                  liveTrack?.composerName ||
                  (item.singers && item.singers.length > 0 ? item.singers.join(', ') : '') ||
                  liveTrack?.artist ||
                  '';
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
                      {composerLabel && (
                        <p className="text-xs text-zinc-500 truncate mt-0.5">
                          {composerLabel}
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

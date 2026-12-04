import React, { useEffect, useMemo, useState } from 'react';
import { Trash2, Disc3, Clock, X, Volume2, Pause, Play, AlertCircle } from 'lucide-react';
import type { RemoteQueue, PlaybackStatus } from '../../types/remote';

interface QueueViewProps {
  queue: RemoteQueue;
  status: PlaybackStatus;
  conflictMessage?: string | null;
  pendingEntryId?: string | null;
  isLoadingTrack?: boolean;
  onClose?: () => void;
  onClearConflict?: () => void;
  onResumePlayback?: () => void;
  onJumpToIndex: (index: number, queueEntryId?: string) => void;
  onRemoveFromQueue: (index: number, trackId?: string, queueEntryId?: string) => Promise<boolean> | boolean | void;
  onRemoveAlbum?: (ids: string[]) => Promise<boolean> | boolean | void;
  onClearQueue: () => void;
}

function formatDuration(seconds: number): string {
  if (!seconds || isNaN(seconds)) return '0:00';
  const mins = Math.floor(seconds / 60);
  const secs = Math.floor(seconds % 60);
  return `${mins}:${secs < 10 ? '0' : ''}${secs}`;
}

export const QueueView: React.FC<QueueViewProps> = ({
  queue,
  status,
  conflictMessage,
  pendingEntryId,
  isLoadingTrack,
  onClose,
  onClearConflict,
  onResumePlayback,
  onJumpToIndex,
  onRemoveFromQueue,
  onRemoveAlbum,
  onClearQueue,
}) => {
  const [removing, setRemoving] = useState<{ keys: string[]; revision: number } | null>(null);
  const [removeError, setRemoveError] = useState<string | null>(null);
  useEffect(() => {
    if (!onClose) return;
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        e.preventDefault();
        onClose();
      }
    };
    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, [onClose]);
  useEffect(() => {
    if (!removing) return;
    if (conflictMessage || (queue.revision !== removing.revision && !queue.items.some(item => removing.keys.includes(item.queueEntryId || item.id)))) {
      setRemoving(null);
      return;
    }
    const timeout = window.setTimeout(() => { setRemoving(null); setRemoveError('Could not confirm removal. Check the queue and try again.'); }, 10000);
    return () => window.clearTimeout(timeout);
  }, [removing, queue, conflictMessage]);
  const isPlaybackActive = (status.isPlaying || status.isPaused || isLoadingTrack) && Boolean(status.currentFile);
  const upcomingCount = isPlaybackActive && queue.items.length > 0 ? queue.items.length - 1 : queue.items.length;
  const totalDurationSecs = queue.items.reduce((acc, t) => acc + (t.durationSecs || 0), 0);
  const groups = useMemo(() => {
    const result = new Map<number, typeof queue.items>();
    for (let start = 0; start < queue.items.length;) {
      let end = start + 1;
      while (end < queue.items.length && queue.items[end].album === queue.items[start].album) end++;
      if (end - start > 1) result.set(start, queue.items.slice(start, end));
      start = end;
    }
    return result;
  }, [queue.items]);

  return (
    <div className="flex-1 flex flex-col overflow-hidden bg-[#0D0E11]">
      {/* Header Deck */}
      <div className="flex flex-col p-4 border-b border-zinc-800/60 bg-[#0D0E11]/80 backdrop-blur-sm shrink-0 gap-3">
        <div className="flex items-center justify-between">
          <div>
            <h2 className="text-sm font-semibold text-zinc-100">Playback Queue</h2>
            <p className="text-[11px] text-zinc-500 font-mono">
              {isPlaybackActive ? (
                <>
                  {upcomingCount} upcoming {upcomingCount === 1 ? 'track' : 'tracks'}
                  {totalDurationSecs > 0 && ` • ${formatDuration(totalDurationSecs)}`}
                </>
              ) : (
                <>
                  {queue.items.length} {queue.items.length === 1 ? 'track' : 'tracks'}
                  {totalDurationSecs > 0 && ` • ${formatDuration(totalDurationSecs)}`}
                </>
              )}
            </p>
          </div>

          <div className="flex items-center space-x-2">
            {queue.items.length > 0 && (
              <button
                type="button"
                onClick={onClearQueue}
                className="min-h-[44px] flex items-center space-x-1.5 px-3 py-1.5 rounded-xl bg-zinc-900 border border-zinc-800 text-zinc-400 hover:text-rose-400 text-xs active:scale-95 transition-all"
              >
                <Trash2 className="w-3.5 h-3.5" />
                <span>Clear</span>
              </button>
            )}
            {onClose && (
              <button
                type="button"
                onClick={onClose}
                aria-label="Close Up Next"
                className="min-h-[44px] px-3 py-1.5 rounded-xl bg-zinc-800 hover:bg-zinc-700 text-zinc-200 text-xs font-medium"
              >
                Done
              </button>
            )}
          </div>
        </div>

        {/* Stopped State Resume Action Deck */}
        {!isPlaybackActive && !pendingEntryId && !isLoadingTrack && queue.items.length > 0 && onResumePlayback && (
          <div className="flex items-center justify-between p-2.5 rounded-xl bg-amber-500/10 border border-amber-500/20">
            <div className="flex items-center space-x-2">
              <span className="w-2 h-2 rounded-full bg-zinc-500" />
              <span className="text-xs font-medium text-amber-200">
                Playback Stopped • Ready to resume
              </span>
            </div>
            <button
              onClick={onResumePlayback}
              className="flex items-center space-x-1.5 px-3 py-1 rounded-lg bg-amber-500 text-black font-semibold text-xs active:scale-95 transition-transform"
            >
              <Play className="w-3.5 h-3.5 fill-black" />
              <span>Resume</span>
            </button>
          </div>
        )}

        {/* Conflict Warning Banner */}
        {removeError && <p role="alert" className="text-xs text-rose-300">{removeError}</p>}
        {conflictMessage && (
          <div className="flex items-center justify-between p-2.5 rounded-xl bg-rose-500/10 border border-rose-500/30 text-rose-300 text-xs">
            <div role="status" className="flex items-center space-x-2 min-w-0">
              <AlertCircle className="w-4 h-4 shrink-0 text-rose-400" />
              <span>{conflictMessage}</span>
            </div>
            {onClearConflict && (
              <button
                onClick={onClearConflict}
                className="ml-2 min-h-12 px-2 rounded bg-zinc-800 text-zinc-300 hover:text-white"
              >
                Dismiss
              </button>
            )}
          </div>
        )}
      </div>

      {/* Queue List */}
      <div className="flex-1 overflow-y-auto p-3 space-y-1.5 pb-28">
        {queue.items.length === 0 ? (
          <div className="flex flex-col items-center justify-center py-24 text-center px-6">
            <Disc3 className="w-12 h-12 text-zinc-700 stroke-[1.2] mb-2" />
            <p className="text-sm font-medium text-zinc-400">Queue is empty</p>
            <p className="text-xs text-zinc-600 mt-1">
              Browse the catalog to enqueue bit-perfect tracks or full albums
            </p>
          </div>
        ) : (
          queue.items.map((item, idx) => {
            const isCurrent =
              isPlaybackActive &&
              ((status.currentQueueEntryId && item.queueEntryId === status.currentQueueEntryId) ||
                (!status.currentQueueEntryId && idx === queue.currentIndex));
            const isActivelyPlaying = isCurrent && status.isPlaying && !status.isPaused;
            const isPaused = isCurrent && status.isPaused;
            const isPending = pendingEntryId ? item.queueEntryId === pendingEntryId : isCurrent && isLoadingTrack;
            const isRemoving = removing?.keys.includes(item.queueEntryId || item.id);
            const group = groups.get(idx) || [];
            const albumIds = group.filter(entry => entry.queueEntryId && entry.queueEntryId !== (status.currentQueueEntryId || queue.currentQueueEntryId || (isPlaybackActive ? queue.items[queue.currentIndex]?.queueEntryId : undefined))).map(entry => entry.queueEntryId!);

            return (
              <React.Fragment key={item.queueEntryId || `${item.id}-${idx}`}>
              {group.length > 1 && albumIds.length > 0 && onRemoveAlbum && <div className="flex items-center justify-between px-2 pt-2 text-xs text-zinc-400"><span className="truncate">{item.album}</span><button type="button" aria-label={`Remove upcoming ${item.album} tracks`} disabled={Boolean(removing)} className="min-h-12 px-2 text-rose-300 disabled:opacity-50" onClick={() => { setRemoveError(null); setRemoving({ keys: albumIds, revision: queue.revision }); void Promise.resolve(onRemoveAlbum(albumIds)).then(ok => { if (ok === false) { setRemoving(null); setRemoveError('Could not remove album tracks. Try again.'); } }).catch(() => { setRemoving(null); setRemoveError('Could not remove album tracks. Try again.'); }); }}>Remove album</button></div>}
              <div
                key={item.queueEntryId || `${item.id}-${idx}`}
                className={`flex items-center justify-between p-3 rounded-2xl border transition-all ${
                  isCurrent
                    ? 'bg-amber-500/10 border-amber-500/40 text-[#D4AF37] shadow-sm'
                    : 'bg-zinc-900/40 border-zinc-800/60 text-zinc-300 hover:bg-zinc-800/40'
                }`}
              >
                {/* Clickable body to jump to track */}
                <button
                  type="button"
                  onClick={() => onJumpToIndex(idx, item.queueEntryId)}
                  aria-current={isCurrent || undefined}
                  className="flex items-center space-x-3 flex-1 min-w-0 min-h-12 cursor-pointer text-left"
                >
                  <div className="w-6 flex items-center justify-center shrink-0">
                    {isActivelyPlaying ? (
                      <Volume2 className="w-4 h-4 text-[#D4AF37]" />
                    ) : isPaused ? (
                      <Pause className="w-4 h-4 text-[#D4AF37]" />
                    ) : (
                      <span className="text-xs font-mono text-zinc-500">{isPlaybackActive ? idx : idx + 1}</span>
                    )}
                  </div>

                  <div className="truncate flex-1">
                    <p
                      className={`text-xs font-semibold truncate ${
                        isCurrent ? 'text-[#D4AF37]' : 'text-zinc-200'
                      }`}
                    >
                      {item.title}
                    </p>
                    <p className="text-[11px] text-zinc-400 truncate mt-0.5">
                      {isRemoving ? <span role="status">Removing…</span> : isPending ? <span role="status">Starting track…</span> : (
                        <>{item.artist} • <span className="text-zinc-500">{item.album}</span></>
                      )}
                    </p>
                  </div>
                </button>

                {/* Track Format Badge & Controls */}
                <div className="flex items-center space-x-2 pl-2 shrink-0">
                  {item.isHighRes && (
                    <span className="px-1.5 py-0.5 rounded bg-zinc-800 text-[9px] font-mono font-bold text-amber-400 border border-amber-500/20">
                      HI-RES
                    </span>
                  )}
                  <span className="text-[11px] font-mono text-zinc-500 flex items-center space-x-1">
                    <Clock className="w-3 h-3 text-zinc-600" />
                    <span>{formatDuration(item.durationSecs)}</span>
                  </span>
                  <button
                    onClick={() => {
                      setRemoveError(null);
                      setRemoving({ keys: [item.queueEntryId || item.id], revision: queue.revision });
                      void Promise.resolve(onRemoveFromQueue(idx, item.id, item.queueEntryId)).then(ok => {
                        if (ok === false) { setRemoving(null); setRemoveError('Could not remove track. Check the connection and try again.'); }
                      }).catch(() => { setRemoving(null); setRemoveError('Could not remove track. Check the connection and try again.'); });
                    }}
                    disabled={Boolean(removing)}
                    className="min-h-12 min-w-12 flex items-center justify-center rounded-lg text-zinc-500 hover:text-rose-400 hover:bg-zinc-800 active:scale-95 disabled:opacity-50"
                    title="Remove from queue"
                  >
                    <X className="w-3.5 h-3.5" />
                  </button>
                </div>
              </div>
              </React.Fragment>
            );
          })
        )}
      </div>
    </div>
  );
};


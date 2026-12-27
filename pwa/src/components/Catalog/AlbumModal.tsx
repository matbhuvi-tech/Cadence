import React, { useState, useEffect, useRef, useMemo } from 'react';
import {
  X,
  Play,
  Plus,
  ListPlus,
  Disc3,
  AlertTriangle,
  Volume2,
  Pause,
  Check,
} from 'lucide-react';
import type { DbRelease, DbTrack, AlbumVersionSummary, EngineKind } from '../../types/remote';
import { fetchTracks, getArtworkUrl } from '../../services/api';

export interface AlbumDetailPaneProps {
  release: DbRelease;
  token: string;
  baseUrl?: string;
  engineKind?: EngineKind;
  getArtworkVersion?: (releaseId: string) => number | undefined;
  preloadedTracks?: DbTrack[];
  activeTrackPath?: string | null;
  isPlaybackPlaying?: boolean;
  onClose?: () => void;
  closeOnPlay?: boolean;
  onPlayRelease: (releaseId: string) => Promise<boolean> | boolean | void;
  onQueueRelease: (releaseId: string, playNext?: boolean) => Promise<boolean> | boolean | void;
  onPlayTrack: (filePath: string) => Promise<boolean> | boolean | void;
  onPlayTrackInRelease?: (releaseId: string, trackId: string) => Promise<boolean> | boolean | void;
  onQueueTrack: (filePath: string, playNext?: boolean) => Promise<boolean> | boolean | void;
  onTriggerToast?: (message: string, onUndo?: () => void) => void;
  getLastCommandError?: () => string | null;
  className?: string;
}

interface AlbumModalProps extends Omit<AlbumDetailPaneProps, 'release' | 'closeOnPlay'> {
  release: DbRelease | null;
  onClose: () => void;
}

function formatDuration(seconds: number): string {
  if (!seconds) return '0:00';
  const mins = Math.floor(seconds / 60);
  const secs = Math.floor(seconds % 60);
  return `${mins}:${secs < 10 ? '0' : ''}${secs}`;
}

function formatVersionLabel(version: AlbumVersionSummary): string {
  const parts: string[] = [];
  if (version.releaseYear) parts.push(String(version.releaseYear));
  if (version.formatSummary) parts.push(version.formatSummary);
  if (version.avgDrScore) parts.push(`DR${version.avgDrScore}`);
  return parts.length > 0 ? parts.join(' • ') : version.title;
}

export const AlbumDetailPane: React.FC<AlbumDetailPaneProps> = ({
  release,
  token,
  baseUrl,
  engineKind,
  getArtworkVersion,
  preloadedTracks,
  activeTrackPath = null,
  isPlaybackPlaying = false,
  onClose,
  closeOnPlay = false,
  onPlayRelease,
  onQueueRelease,
  onPlayTrack,
  onQueueTrack,
  onTriggerToast,
  getLastCommandError,
  className = '',
}) => {
  const [activeReleaseId, setActiveReleaseId] = useState<string>(release.id);
  const [tracks, setTracks] = useState<DbTrack[]>([]);
  const [loading, setLoading] = useState<boolean>(true);
  const [error, setError] = useState<string | null>(null);
  const [acceptedTrack, setAcceptedTrack] = useState<{ trackId: string; nonce: number } | null>(null);
  const [queuedTrackId, setQueuedTrackId] = useState<string | null>(null);
  const acceptTimerRef = useRef<number | null>(null);
  const queueFeedbackTimerRef = useRef<number | null>(null);
  const acceptNonceRef = useRef<number>(0);

  const versions = release.versions || [];

  useEffect(() => {
    return () => {
      if (acceptTimerRef.current !== null) {
        window.clearTimeout(acceptTimerRef.current);
      }
      if (queueFeedbackTimerRef.current !== null) {
        window.clearTimeout(queueFeedbackTimerRef.current);
      }
    };
  }, []);

  // Determine active release id upon release change
  useEffect(() => {
    const defaultVer = (release.versions || []).find((v) => v.isDefault);
    setActiveReleaseId(defaultVer ? defaultVer.releaseId : release.id);
    setAcceptedTrack(null);
    setQueuedTrackId(null);
  }, [release]);

  // Fetch tracks whenever activeReleaseId changes (or use preloaded Core tracks)
  useEffect(() => {
    if (!activeReleaseId) return;
    if (engineKind === 'core' && preloadedTracks) {
      setTracks(preloadedTracks);
      setLoading(false);
      setError(null);
      setAcceptedTrack(null);
      setQueuedTrackId(null);
      return;
    }
    let cancelled = false;
    setLoading(true);
    setError(null);
    setAcceptedTrack(null);
    setQueuedTrackId(null);
    fetchTracks(token, activeReleaseId, baseUrl)
      .then((data) => {
        if (cancelled) return;
        setTracks(data);
        setLoading(false);
      })
      .catch((err) => {
        if (cancelled) return;
        setError('Failed to load tracklist.');
        setLoading(false);
        console.error(err);
      });
    return () => {
      cancelled = true;
    };
  }, [activeReleaseId, token, baseUrl, engineKind, preloadedTracks]);

  const sortedTracks = useMemo(() => {
    return [...tracks].sort(
      (a, b) =>
        (a.discNumber ?? 1) - (b.discNumber ?? 1) ||
        (a.trackNumber ?? 0) - (b.trackNumber ?? 0)
    );
  }, [tracks]);

  const hasMultipleDiscs = useMemo(() => {
    const discs = new Set(sortedTracks.map((t) => t.discNumber ?? 1));
    return discs.size > 1;
  }, [sortedTracks]);

  const activeVersion = versions.find((v) => v.releaseId === activeReleaseId);
  const isSelectedOffline = activeVersion ? !activeVersion.isOnline : false;
  const artId = activeReleaseId || release.id;
  const artworkUrl =
    (!activeReleaseId || activeReleaseId === release.id) && release.hasCoverArt === false
      ? ''
      : getArtworkUrl(artId, token, baseUrl, engineKind, getArtworkVersion?.(artId));

  const dispatchRemoteAction = async (
    action: () => Promise<boolean> | boolean | void,
    failureMessage: string,
    onSuccess?: () => void
  ): Promise<boolean> => {
    const result = await action();
    if (result !== false) {
      onSuccess?.();
      return true;
    }
    if (onTriggerToast) {
      onTriggerToast(getLastCommandError?.() || failureMessage);
    }
    return false;
  };

  const handlePlayTrack = (track: DbTrack) => {
    if (acceptTimerRef.current !== null) {
      window.clearTimeout(acceptTimerRef.current);
    }
    const nextNonce = ++acceptNonceRef.current;
    setAcceptedTrack({ trackId: track.id, nonce: nextNonce });
    acceptTimerRef.current = window.setTimeout(() => {
      setAcceptedTrack((current) => (current?.nonce === nextNonce ? null : current));
      acceptTimerRef.current = null;
    }, 750);

    void dispatchRemoteAction(
      () => onPlayTrack(track.filePath),
      'Unable to reach Cadence to start track playback.'
    ).then((ok) => {
      if (!ok) {
        setAcceptedTrack((current) => (current?.nonce === nextNonce ? null : current));
      }
    });
  };

  const handleQueueTrack = (track: DbTrack) => {
    if (queueFeedbackTimerRef.current !== null) {
      window.clearTimeout(queueFeedbackTimerRef.current);
    }
    setQueuedTrackId(track.id);
    queueFeedbackTimerRef.current = window.setTimeout(() => {
      setQueuedTrackId((current) => (current === track.id ? null : current));
      queueFeedbackTimerRef.current = null;
    }, 750);

    void dispatchRemoteAction(
      () => onQueueTrack(track.filePath, false),
      'Unable to reach Cadence to add track to queue.'
    ).then((ok) => {
      if (!ok) {
        setQueuedTrackId((current) => (current === track.id ? null : current));
      }
    });
  };

  const handlePlayAlbum = () => {
    if (isSelectedOffline) return;
    void dispatchRemoteAction(
      () => onPlayRelease(activeReleaseId),
      'Unable to reach Cadence to start playback.',
      () => {
        if (onTriggerToast) {
          onTriggerToast(`▶ Playing ${release.title} • Previous queue preserved`);
        }
        if (closeOnPlay) {
          onClose?.();
        }
      }
    );
  };

  return (
    <div className={`bg-[#121418] flex flex-col overflow-hidden ${className}`}>
      {/* Header Bar */}
      <div className="flex items-center justify-between p-4 border-b border-zinc-800/80 shrink-0">
        <div className="flex items-center space-x-3 min-w-0">
          <div className="w-12 h-12 rounded-lg bg-zinc-900 border border-zinc-800 overflow-hidden shrink-0">
            {artworkUrl ? (
              <img
                src={artworkUrl}
                alt={release.title}
                className="w-full h-full object-cover"
                onError={(e) => {
                  (e.currentTarget as HTMLElement).style.display = 'none';
                }}
              />
            ) : (
              <div className="w-full h-full flex items-center justify-center text-zinc-700">
                <Disc3 className="w-6 h-6" />
              </div>
            )}
          </div>
          <div className="min-w-0">
            <h3 className="font-semibold text-zinc-100 text-sm truncate">{release.title}</h3>
            <p className="text-xs text-zinc-400 truncate">
              {release.artistCredit}
              {release.releaseYear ? ` • ${release.releaseYear}` : ''}
            </p>
          </div>
        </div>
        {onClose && (
          <button
            type="button"
            onClick={onClose}
            aria-label="Close album details"
            className="min-w-[44px] min-h-[44px] -mr-1 rounded-full bg-zinc-800/80 flex items-center justify-center text-zinc-400 hover:text-white focus-visible:outline-2 focus-visible:outline-[#D4AF37] focus-visible:outline-offset-2 shrink-0"
          >
            <X className="w-4 h-4" />
          </button>
        )}
      </div>

      {/* Segmented Version Carousel (if multiple versions exist) */}
      {versions.length > 1 && (
        <div className="px-4 py-2.5 bg-zinc-950/60 border-b border-zinc-800/50 flex flex-col gap-1.5 shrink-0">
          <div className="flex items-center justify-between text-[11px] font-mono text-zinc-400">
            <span className="font-semibold text-zinc-300">Editions ({versions.length})</span>
            <span className="text-[10px] text-zinc-500">Mastering Integrity</span>
          </div>
          <div className="flex items-center space-x-2 overflow-x-auto no-scrollbar py-1">
            {versions.map((ver) => {
              const isSelected = ver.releaseId === activeReleaseId;
              return (
                <button
                  type="button"
                  key={ver.releaseId}
                  onClick={() => setActiveReleaseId(ver.releaseId)}
                  aria-pressed={isSelected}
                  className={`flex items-center space-x-1.5 px-3 py-1.5 rounded-xl text-xs font-mono shrink-0 transition-all ${
                    isSelected
                      ? 'bg-[#D4AF37]/20 border border-[#D4AF37] text-[#D4AF37] font-semibold shadow-sm'
                      : 'bg-zinc-900/80 border border-zinc-800 text-zinc-400 hover:text-zinc-200'
                  }`}
                >
                  {!ver.isOnline && (
                    <AlertTriangle className="w-3 h-3 text-rose-400 shrink-0" />
                  )}
                  <span>{formatVersionLabel(ver)}</span>
                  {ver.isDefault && (
                    <span className="px-1 py-0.2 rounded bg-amber-500/30 text-[9px] font-bold text-amber-300">
                      MASTER
                    </span>
                  )}
                </button>
              );
            })}
          </div>
        </div>
      )}

      {/* Offline Warning Banner */}
      {isSelectedOffline && (
        <div className="mx-4 my-2 p-2.5 rounded-xl bg-rose-500/10 border border-rose-500/30 flex items-center space-x-2 text-rose-300 text-xs shrink-0">
          <AlertTriangle className="w-4 h-4 shrink-0 text-rose-400" />
          <div className="flex-1">
            <p className="font-semibold">Drive Offline</p>
            <p className="text-[10px] text-rose-400">
              Storage drive is disconnected. Select an available online edition above.
            </p>
          </div>
        </div>
      )}

      {/* Action Row */}
      <div className="flex flex-wrap items-center gap-2 px-4 py-3 border-b border-zinc-800/50 shrink-0">
        <button
          type="button"
          onClick={handlePlayAlbum}
          disabled={isSelectedOffline}
          className="flex-1 min-h-[44px] flex items-center justify-center space-x-2 py-2.5 px-4 rounded-xl bg-[#D4AF37] text-zinc-950 font-semibold text-xs active:scale-95 transition-all disabled:opacity-40 disabled:cursor-not-allowed"
        >
          <Play className="w-3.5 h-3.5 fill-current" />
          <span>Play Album</span>
        </button>
        <button
          type="button"
          onClick={() =>
            void dispatchRemoteAction(
              () => onQueueRelease(activeReleaseId, true),
              'Unable to reach Cadence to queue album next.'
            )
          }
          disabled={isSelectedOffline}
          className="min-h-[44px] flex items-center justify-center space-x-1.5 py-2.5 px-3 rounded-xl bg-zinc-800 hover:bg-zinc-700 text-zinc-200 text-xs active:scale-95 transition-all disabled:opacity-40 disabled:cursor-not-allowed"
        >
          <ListPlus className="w-3.5 h-3.5" />
          <span>Play Next</span>
        </button>
        <button
          type="button"
          onClick={() =>
            void dispatchRemoteAction(
              () => onQueueRelease(activeReleaseId, false),
              'Unable to reach Cadence to add album to queue.'
            )
          }
          disabled={isSelectedOffline}
          className="min-h-[44px] flex items-center justify-center space-x-1.5 py-2.5 px-3 rounded-xl bg-zinc-800 hover:bg-zinc-700 text-zinc-200 text-xs active:scale-95 transition-all disabled:opacity-40 disabled:cursor-not-allowed"
        >
          <Plus className="w-3.5 h-3.5" />
          <span>Add to Queue</span>
        </button>
      </div>

      {/* Track List */}
      <div className="flex-1 overflow-y-auto p-2 space-y-0.5">
        {loading ? (
          <div className="flex flex-col items-center justify-center py-12 text-zinc-500">
            <Disc3 className="w-8 h-8 animate-spin text-[#D4AF37]" />
            <span className="text-xs mt-2">Loading tracks...</span>
          </div>
        ) : error ? (
          <div className="p-6 text-center text-rose-400 text-xs">{error}</div>
        ) : sortedTracks.length === 0 ? (
          <div className="p-6 text-center text-zinc-500 text-xs">No tracks in this release</div>
        ) : (
          sortedTracks.map((track, idx) => {
            const discNumber = track.discNumber ?? 1;
            const prevDiscNumber = idx > 0 ? (sortedTracks[idx - 1].discNumber ?? 1) : null;
            const showDiscHeader = hasMultipleDiscs && discNumber !== prevDiscNumber;

            const isAccepted = acceptedTrack?.trackId === track.id;
            const isCurrentTrack = Boolean(
              activeTrackPath && track.filePath === activeTrackPath
            );
            const isHighlighted = isAccepted || isCurrentTrack;
            const isQueued = queuedTrackId === track.id;

            return (
              <React.Fragment key={track.id}>
                {showDiscHeader && (
                  <div className="px-3 pt-3 pb-1 text-[11px] font-mono font-semibold uppercase tracking-wider text-zinc-400 border-b border-zinc-800/50">
                    Disc {discNumber}
                  </div>
                )}
                <div
                  data-track-id={track.id}
                  data-track-accepted={isAccepted ? 'true' : 'false'}
                  data-track-active={isCurrentTrack ? 'true' : 'false'}
                  className={`relative overflow-hidden flex items-center justify-between px-3 py-2.5 rounded-xl transition-colors duration-200 ${
                    isHighlighted
                      ? 'bg-amber-500/12 ring-1 ring-inset ring-amber-500/35'
                      : 'hover:bg-zinc-800/40'
                  }`}
                >
                  {isAccepted && (
                    <span
                      key={acceptedTrack.nonce}
                      aria-hidden="true"
                      className="track-accept-sweep pointer-events-none absolute inset-0 rounded-xl"
                    />
                  )}

                  <button
                    type="button"
                    onClick={() => handlePlayTrack(track)}
                    className="relative flex items-center space-x-3 flex-1 min-w-0 min-h-[40px] py-0.5 text-left cursor-pointer rounded-lg active:scale-[0.985] transition-transform duration-150 focus-visible:outline-2 focus-visible:outline-[#D4AF37] focus-visible:outline-offset-2"
                  >
                    <span className="relative w-6 h-6 flex items-center justify-center shrink-0">
                      {isAccepted ? (
                        <>
                          <span
                            key={`ring-${acceptedTrack.nonce}`}
                            aria-hidden="true"
                            className="track-accept-ring pointer-events-none absolute inset-0 rounded-full border border-[#D4AF37]/75"
                          />
                          <span
                            key={`badge-${acceptedTrack.nonce}`}
                            className="track-accept-pop relative flex h-6 w-6 items-center justify-center rounded-full bg-[#D4AF37] text-zinc-950 shadow-sm"
                          >
                            <Play className="w-3 h-3 fill-current ml-0.5" />
                          </span>
                        </>
                      ) : isCurrentTrack ? (
                        isPlaybackPlaying ? (
                          <Volume2 className="w-4 h-4 text-[#D4AF37]" />
                        ) : (
                          <Pause className="w-3.5 h-3.5 text-[#D4AF37]" />
                        )
                      ) : (
                        <span className="text-xs font-mono text-zinc-500">
                          {track.trackNumber ?? idx + 1}
                        </span>
                      )}
                    </span>
                    <div className="min-w-0 flex-1">
                      <p
                        className={`text-sm leading-snug line-clamp-2 break-words transition-colors duration-200 ${
                          isHighlighted
                            ? 'text-[#D4AF37] font-semibold'
                            : 'text-zinc-200 font-medium'
                        }`}
                      >
                        {track.title}
                      </p>
                      <p className="text-xs text-zinc-400 line-clamp-2 break-words mt-0.5">{track.artistCredit}</p>
                    </div>
                  </button>

                  <div className="relative flex items-center space-x-2 pl-2 shrink-0">
                    <span className="text-[11px] font-mono text-zinc-400 flex items-center space-x-1">
                      <span>{formatDuration(track.durationSecs)}</span>
                    </span>
                    <button
                      type="button"
                      onClick={() => handleQueueTrack(track)}
                      className="min-w-[40px] min-h-[40px] flex items-center justify-center rounded-lg text-zinc-400 hover:text-[#D4AF37] hover:bg-zinc-800 active:scale-95 transition-transform duration-150 focus-visible:outline-2 focus-visible:outline-[#D4AF37] focus-visible:outline-offset-2"
                      title="Add to Queue"
                      aria-label={`Add ${track.title} to queue`}
                    >
                      {isQueued ? (
                        <Check className="w-4 h-4 text-[#D4AF37] track-accept-pop" />
                      ) : (
                        <Plus className="w-4 h-4" />
                      )}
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

export const AlbumModal: React.FC<AlbumModalProps> = ({
  release,
  onClose,
  ...rest
}) => {
  useEffect(() => {
    if (!release) return;
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        e.preventDefault();
        onClose();
      }
    };
    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, [release, onClose]);

  if (!release) return null;

  return (
    <div
      role="dialog"
      aria-modal="true"
      aria-label={release.title}
      className="fixed inset-0 z-50 bg-black/80 backdrop-blur-sm flex flex-col justify-end sm:justify-center sm:items-center animate-in fade-in duration-200"
    >
      <AlbumDetailPane
        release={release}
        onClose={onClose}
        closeOnPlay
        className="w-full sm:max-w-xl border-t sm:border border-zinc-800 rounded-t-3xl sm:rounded-3xl max-h-[85vh] shadow-2xl"
        {...rest}
      />
    </div>
  );
};

import React, { useMemo } from 'react';
import { Disc3, Heart, ListMusic, Play, RefreshCw, Sparkles } from 'lucide-react';
import type { DbRelease, EngineKind, PlaybackStatus, RemoteQueue } from '../../types/remote';
import { getArtworkUrl } from '../../services/api';

interface HomeViewProps {
  releases: DbRelease[];
  recentReleaseIds: string[];
  status: PlaybackStatus;
  queue: RemoteQueue;
  token: string;
  baseUrl?: string;
  engineKind?: EngineKind;
  getArtworkVersion?: (releaseId: string) => number | undefined;
  loading: boolean;
  loadError: string | null;
  catalogAvailable: boolean;
  catalogIncomplete: boolean;
  onRetry: () => void;
  onOpenRelease: (release: DbRelease) => void;
  onOpenNowPlaying: () => void;
  onOpenQueue: () => void;
  onOpenLibrary: () => void;
  savedMixesCount?: number;
  onOpenSavedMixes?: () => void;
  onManageFolders?: () => void;
}

interface ShelfProps {
  title: string;
  subtitle?: string;
  items: DbRelease[];
  token: string;
  baseUrl?: string;
  engineKind?: EngineKind;
  getArtworkVersion?: (releaseId: string) => number | undefined;
  onOpenRelease: (release: DbRelease) => void;
}

const ReleaseShelf: React.FC<ShelfProps> = ({
  title,
  subtitle,
  items,
  token,
  baseUrl,
  engineKind,
  getArtworkVersion,
  onOpenRelease,
}) => {
  if (items.length === 0) return null;

  return (
    <section className="flex flex-col gap-2.5">
      <div className="flex items-baseline justify-between px-4">
        <h2 className="text-sm font-semibold text-zinc-100">{title}</h2>
        {subtitle && <span className="text-[11px] text-zinc-500">{subtitle}</span>}
      </div>
      <div className="flex gap-3 overflow-x-auto px-4 pb-1 no-scrollbar">
        {items.map((release) => {
          const artUrl = release.hasCoverArt === false
            ? ''
            : getArtworkUrl(release.id, token, baseUrl, engineKind, getArtworkVersion?.(release.id));
          const versionCount = release.versions?.length ?? 0;
          return (
            <button
              type="button"
              key={release.id}
              onClick={() => onOpenRelease(release)}
              className="group w-36 sm:w-40 shrink-0 flex flex-col text-left rounded-xl overflow-hidden active:scale-[0.98] focus-visible:outline-2 focus-visible:outline-[#D4AF37] focus-visible:outline-offset-2"
            >
              <div className="aspect-square w-full bg-zinc-900 relative overflow-hidden">
                {artUrl ? (
                  <img
                    src={artUrl}
                    alt={release.title}
                    loading="lazy"
                    className="w-full h-full object-cover"
                    onError={(e) => {
                      (e.currentTarget as HTMLElement).style.display = 'none';
                    }}
                  />
                ) : null}
                <div className="absolute inset-0 -z-10 flex items-center justify-center bg-zinc-950 text-zinc-700">
                  <Disc3 className="w-9 h-9 stroke-[1.2]" />
                </div>
              </div>
              <div className="py-2 flex flex-col w-full">
                <h3 className="text-xs font-semibold text-zinc-200 truncate group-hover:text-[#D4AF37] transition-colors">
                  {release.title}
                </h3>
                <p className="text-[11px] text-zinc-400 truncate mt-0.5">{release.artistCredit}</p>
                <div className="flex items-center justify-between mt-1 text-[10px] font-mono text-zinc-500">
                  <span>{release.releaseYear || ''}</span>
                  {versionCount > 1 && (
                    <span className="text-amber-300">{versionCount} editions</span>
                  )}
                </div>
              </div>
            </button>
          );
        })}
      </div>
    </section>
  );
};

export const HomeView: React.FC<HomeViewProps> = ({
  releases,
  recentReleaseIds,
  status,
  queue,
  token,
  baseUrl,
  engineKind,
  getArtworkVersion,
  loading,
  loadError,
  catalogAvailable,
  catalogIncomplete,
  onRetry,
  onOpenRelease,
  onOpenNowPlaying,
  onOpenQueue,
  onOpenLibrary,
  savedMixesCount = 0,
  onOpenSavedMixes,
  onManageFolders,
}) => {
  const releaseById = useMemo(
    () => new Map(releases.map((rel) => [rel.id, rel])),
    [releases]
  );

  const recentReleases = useMemo(
    () =>
      recentReleaseIds
        .map((id) => releaseById.get(id))
        .filter((rel): rel is DbRelease => Boolean(rel)),
    [recentReleaseIds, releaseById]
  );

  const favoriteReleases = useMemo(
    () => releases.filter((rel) => rel.isFavorite).slice(0, 12),
    [releases]
  );

  const activeArtist = status.streamInfo?.artist?.trim() || '';
  const activeReleaseId = status.streamInfo?.releaseId || '';
  const moreByActiveArtist = useMemo(() => {
    if (!activeArtist) return [];
    const target = activeArtist.toLowerCase();
    return releases
      .filter(
        (rel) =>
          rel.id !== activeReleaseId &&
          (rel.artistCredit.toLowerCase().includes(target) ||
            (rel.composerName || '').toLowerCase().includes(target))
      )
      .slice(0, 12);
  }, [activeArtist, activeReleaseId, releases]);

  const newestReleases = useMemo(
    () =>
      [...releases]
        .sort((a, b) => (b.releaseYear || 0) - (a.releaseYear || 0) || a.title.localeCompare(b.title))
        .slice(0, 12),
    [releases]
  );

  const hasSessionCard = Boolean(
    status.isPlaying || status.isPaused || status.currentFile || queue.items.length > 0
  );

  return (
    <div className="flex min-h-0 flex-1 flex-col overflow-y-auto bg-[#0D0E11] py-4 pb-28 gap-6">
      <div className="px-4 flex items-center justify-between gap-3">
        <div>
          <h1 className="text-lg font-bold tracking-tight text-zinc-100">Home</h1>
          <p className="text-xs text-zinc-400">
            {releases.length > 0
              ? `${releases.length} ${releases.length === 1 ? 'album' : 'albums'} ready`
              : 'Your listening room'}
          </p>
        </div>
        <div className="flex items-center gap-2 shrink-0">
          {savedMixesCount > 0 && onOpenSavedMixes && (
            <button
              type="button"
              onClick={onOpenSavedMixes}
              className="min-h-[44px] px-3 rounded-xl bg-zinc-900 border border-[#D4AF37]/40 hover:bg-zinc-800 text-xs font-medium text-[#D4AF37]"
            >
              Saved mixes ({savedMixesCount})
            </button>
          )}
          <button
            type="button"
            onClick={onOpenLibrary}
            className="min-h-[44px] px-3.5 rounded-xl bg-zinc-900 border border-zinc-800 hover:bg-zinc-800 text-xs font-medium text-zinc-200"
          >
            Browse Library
          </button>
        </div>
      </div>

      {/* Session / Up Next Card */}
      {hasSessionCard && (
        <section className="px-4">
          <div className="rounded-2xl bg-zinc-900/70 p-4 flex flex-wrap items-center justify-between gap-3">
            <div className="min-w-[12rem] flex-1">
              <p className="text-[11px] font-mono uppercase tracking-wider text-[#D4AF37]">
                {status.isPlaying && !status.isPaused
                  ? 'Now Playing'
                  : status.isPaused
                  ? 'Paused'
                  : 'Waiting in Up Next'}
              </p>
              <p className="text-sm font-semibold text-zinc-100 truncate mt-0.5">
                {status.streamInfo?.title ||
                  queue.items[0]?.title ||
                  'Ready to resume playback'}
              </p>
              <p className="text-xs text-zinc-400 truncate">
                {status.streamInfo?.artist ||
                  queue.items[0]?.artist ||
                  `${queue.items.length} queued`}
              </p>
            </div>
            <div className="flex items-center gap-2 shrink-0">
              {(status.isPlaying || status.isPaused || status.currentFile) && (
                <button
                  type="button"
                  onClick={onOpenNowPlaying}
                  className="min-h-[44px] px-3.5 rounded-xl bg-[#D4AF37] text-zinc-950 text-xs font-semibold flex items-center gap-1.5"
                >
                  <Play className="w-3.5 h-3.5 fill-current" />
                  <span>Now Playing</span>
                </button>
              )}
              <button
                type="button"
                onClick={onOpenQueue}
                className="min-h-[44px] px-3.5 rounded-xl bg-zinc-800 hover:bg-zinc-700 text-zinc-100 text-xs font-medium flex items-center gap-1.5"
              >
                <ListMusic className="w-3.5 h-3.5" />
                <span>Up Next ({queue.items.length})</span>
              </button>
            </div>
          </div>
        </section>
      )}

      {!catalogAvailable ? (
        <p role="status" className="py-16 text-center text-sm text-zinc-400 px-4">
          Connect to load the library.
        </p>
      ) : loading && releases.length === 0 ? (
        <div className="flex flex-col items-center justify-center py-20 text-zinc-500">
          <RefreshCw className="w-8 h-8 animate-spin text-[#D4AF37]" />
          <span role="status" className="text-xs mt-3">
            Loading catalog…
          </span>
        </div>
      ) : loadError && releases.length === 0 ? (
        <div className="flex flex-col items-center justify-center py-16 text-center px-4">
          <p role="alert" className="text-sm text-rose-300">
            {loadError}
          </p>
          <button
            type="button"
            onClick={onRetry}
            className="mt-3 min-h-[44px] rounded-xl border border-zinc-700 px-4 py-2 text-xs text-zinc-200 hover:bg-zinc-800"
          >
            Try again
          </button>
        </div>
      ) : releases.length === 0 ? (
        <div className="flex flex-col items-center justify-center py-16 text-center px-4">
          <Disc3 className="w-12 h-12 text-zinc-700 stroke-[1.2] mb-2" />
          <p className="text-sm font-medium text-zinc-400">This engine has no music yet</p>
          {onManageFolders ? (
            <>
              <p className="text-xs text-zinc-500 mt-1">
                Add a watched music folder on this core to scan your library.
              </p>
              <button
                type="button"
                onClick={onManageFolders}
                className="mt-4 min-h-[44px] px-4 rounded-xl bg-[#D4AF37] text-zinc-950 text-xs font-bold hover:bg-[#e1be4c] transition-colors"
              >
                Add Music Folder
              </button>
            </>
          ) : (
            <p className="text-xs text-zinc-600 mt-1">Add music from Cadence Desktop.</p>
          )}
        </div>
      ) : (
        <>
          <ReleaseShelf
            title="Recently Opened"
            subtitle="Opened on this device"
            items={recentReleases}
            token={token}
            baseUrl={baseUrl}
            engineKind={engineKind}
            getArtworkVersion={getArtworkVersion}
            onOpenRelease={onOpenRelease}
          />

          {favoriteReleases.length > 0 && (
            <ReleaseShelf
              title="Favorites"
              subtitle="Starred releases"
              items={favoriteReleases}
              token={token}
              baseUrl={baseUrl}
              engineKind={engineKind}
              getArtworkVersion={getArtworkVersion}
              onOpenRelease={onOpenRelease}
            />
          )}

          {moreByActiveArtist.length > 0 && (
            <ReleaseShelf
              title={`More from ${activeArtist}`}
              subtitle="Based on current track"
              items={moreByActiveArtist}
              token={token}
              baseUrl={baseUrl}
              engineKind={engineKind}
              getArtworkVersion={getArtworkVersion}
              onOpenRelease={onOpenRelease}
            />
          )}

          <ReleaseShelf
            title="Library Highlights"
            subtitle="By release year"
            items={newestReleases}
            token={token}
            baseUrl={baseUrl}
            engineKind={engineKind}
            getArtworkVersion={getArtworkVersion}
            onOpenRelease={onOpenRelease}
          />

          {recentReleases.length === 0 && favoriteReleases.length === 0 && (
            <div className="px-4">
              <div className="rounded-2xl bg-zinc-900/40 border border-zinc-800/60 p-4 flex items-center gap-3 text-xs text-zinc-400">
                {releases.some((r) => r.isFavorite) ? (
                  <Heart className="w-4 h-4 text-rose-400 shrink-0" />
                ) : (
                  <Sparkles className="w-4 h-4 text-[#D4AF37] shrink-0" />
                )}
                <span>
                  Open albums in Library or Search to build your Recently Opened shelf here.
                </span>
              </div>
            </div>
          )}

          {(loadError || catalogIncomplete) && !loading && (
            <div className="px-4">
              <p role="alert" className="text-xs text-rose-300">
                The library could not be fully loaded. Shelves may be incomplete.
              </p>
              <button
                type="button"
                onClick={onRetry}
                className="mt-2 min-h-[44px] rounded-xl border border-zinc-700 px-4 py-2 text-xs text-zinc-200"
              >
                Try again
              </button>
            </div>
          )}
        </>
      )}
    </div>
  );
};

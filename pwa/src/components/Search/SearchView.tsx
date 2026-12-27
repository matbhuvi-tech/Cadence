import React, { useMemo, useState } from 'react';
import {
  Disc3,
  ListPlus,
  MoreHorizontal,
  Play,
  Plus,
  RefreshCw,
  Search,
  User,
} from 'lucide-react';
import type { DbRelease, DbTrack, EngineKind } from '../../types/remote';
import { getArtworkUrl } from '../../services/api';

export type SearchScope = 'all' | 'songs' | 'albums' | 'artists';

interface SearchViewProps {
  releases: DbRelease[];
  coreTracksByRelease?: Map<string, DbTrack[]>;
  engineKind?: EngineKind;
  getArtworkVersion?: (releaseId: string) => number | undefined;
  token: string;
  baseUrl?: string;
  loading: boolean;
  loadError: string | null;
  catalogAvailable: boolean;
  catalogIncomplete: boolean;
  query: string;
  onChangeQuery: (q: string) => void;
  scope: SearchScope;
  onChangeScope: (scope: SearchScope) => void;
  onRetry: () => void;
  onOpenRelease: (release: DbRelease) => void;
  onOpenArtistInLibrary: (artist: string) => void;
  onPlayTrack: (filePath: string) => Promise<boolean> | boolean | void;
  onQueueTrack: (filePath: string, playNext?: boolean) => Promise<boolean> | boolean | void;
  onTriggerToast?: (message: string, onUndo?: () => void) => void;
  getLastCommandError?: () => string | null;
}

interface SongHit {
  track: DbTrack;
  release: DbRelease;
}

interface ArtistHit {
  name: string;
  albumCount: number;
}

export const SearchView: React.FC<SearchViewProps> = ({
  releases,
  coreTracksByRelease,
  engineKind,
  getArtworkVersion,
  token,
  baseUrl,
  loading,
  loadError,
  catalogAvailable,
  catalogIncomplete,
  query,
  onChangeQuery,
  scope,
  onChangeScope,
  onRetry,
  onOpenRelease,
  onOpenArtistInLibrary,
  onPlayTrack,
  onQueueTrack,
  onTriggerToast,
  getLastCommandError,
}) => {
  const [expandedSongId, setExpandedSongId] = useState<string | null>(null);
  const trimmedQuery = query.trim().toLowerCase();

  const releaseById = useMemo(
    () => new Map(releases.map((r) => [r.id, r])),
    [releases]
  );

  const matchingSongs = useMemo<SongHit[]>(() => {
    if (!trimmedQuery || !coreTracksByRelease) return [];
    const hits: SongHit[] = [];
    for (const [releaseId, tracks] of coreTracksByRelease.entries()) {
      const release = releaseById.get(releaseId);
      if (!release) continue;
      for (const track of tracks) {
        if (
          track.title.toLowerCase().includes(trimmedQuery) ||
          track.artistCredit.toLowerCase().includes(trimmedQuery) ||
          track.albumTitle.toLowerCase().includes(trimmedQuery)
        ) {
          hits.push({ track, release });
          if (hits.length >= 60) return hits;
        }
      }
    }
    return hits;
  }, [coreTracksByRelease, releaseById, trimmedQuery]);

  const matchingAlbums = useMemo<DbRelease[]>(() => {
    if (!trimmedQuery) return [];
    return releases
      .filter(
        (rel) =>
          rel.title.toLowerCase().includes(trimmedQuery) ||
          rel.artistCredit.toLowerCase().includes(trimmedQuery) ||
          (rel.composerName || '').toLowerCase().includes(trimmedQuery)
      )
      .slice(0, 60);
  }, [releases, trimmedQuery]);

  const matchingArtists = useMemo<ArtistHit[]>(() => {
    if (!trimmedQuery) return [];
    const counts = new Map<string, number>();
    for (const rel of releases) {
      const candidates = [
        rel.artistCredit,
        rel.composerName,
        ...(rel.trackFacets || []).map((t) => t.performer),
        ...(rel.trackFacets || []).map((t) => t.composer),
      ];
      const seenInRelease = new Set<string>();
      for (const raw of candidates) {
        const name = raw?.trim();
        if (!name || !name.toLowerCase().includes(trimmedQuery)) continue;
        const key = name.toLowerCase();
        if (seenInRelease.has(key)) continue;
        seenInRelease.add(key);
        counts.set(name, (counts.get(name) || 0) + 1);
      }
    }
    return Array.from(counts.entries())
      .map(([name, albumCount]) => ({ name, albumCount }))
      .sort((a, b) => b.albumCount - a.albumCount || a.name.localeCompare(b.name))
      .slice(0, 40);
  }, [releases, trimmedQuery]);

  const showSongs = scope === 'all' || scope === 'songs';
  const showAlbums = scope === 'all' || scope === 'albums';
  const showArtists = scope === 'all' || scope === 'artists';

  const visibleSongsCount = showSongs ? matchingSongs.length : 0;
  const visibleAlbumsCount = showAlbums ? matchingAlbums.length : 0;
  const visibleArtistsCount = showArtists ? matchingArtists.length : 0;
  const totalVisibleMatches = visibleSongsCount + visibleAlbumsCount + visibleArtistsCount;

  const handleSongAction = async (
    action: () => Promise<boolean> | boolean | void,
    successMessage: string,
    failureMessage: string
  ) => {
    const ok = await action();
    if (ok !== false) {
      onTriggerToast?.(successMessage);
    } else {
      onTriggerToast?.(getLastCommandError?.() || failureMessage);
    }
  };

  return (
    <div className="flex min-h-0 flex-1 flex-col overflow-hidden bg-[#0D0E11]">
      <div className="px-4 pt-3 pb-2 shrink-0 flex flex-col gap-2.5 border-b border-zinc-800/60">
        <h1 className="text-lg font-bold tracking-tight text-zinc-100">Search</h1>

        <div className="relative flex items-center">
          <Search className="w-4 h-4 text-zinc-500 absolute left-3 pointer-events-none" />
          <input
            type="search"
            aria-label="Search library"
            placeholder="Search songs, albums, artists..."
            value={query}
            onChange={(e) => onChangeQuery(e.target.value)}
            className="w-full min-h-[44px] bg-zinc-900/90 border border-zinc-800 rounded-xl pl-9 pr-10 py-2 text-xs text-zinc-100 placeholder-zinc-500 focus:outline-none focus:border-[#D4AF37]/60"
          />
          {query && (
            <button
              type="button"
              onClick={() => onChangeQuery('')}
              aria-label="Clear search"
              className="absolute right-1 min-w-[40px] min-h-[40px] flex items-center justify-center text-base text-zinc-400 hover:text-zinc-200"
            >
              ×
            </button>
          )}
        </div>

        {/* Scope Pills */}
        <div className="flex items-center gap-2 overflow-x-auto no-scrollbar">
          {(
            [
              { id: 'all', label: 'All' },
              { id: 'songs', label: 'Songs' },
              { id: 'albums', label: 'Albums' },
              { id: 'artists', label: 'Artists' },
            ] as { id: SearchScope; label: string }[]
          ).map((item) => {
            const active = scope === item.id;
            return (
              <button
                type="button"
                key={item.id}
                onClick={() => onChangeScope(item.id)}
                aria-pressed={active}
                className={`min-h-[48px] px-3 text-xs font-medium border-b-2 shrink-0 ${
                  active
                    ? 'border-[#D4AF37] text-[#D4AF37] font-semibold'
                    : 'border-transparent text-zinc-400 hover:text-white'
                }`}
              >
                {item.label}
              </button>
            );
          })}
        </div>
      </div>

      {/* Results Body */}
      <div className="min-h-0 flex-1 overflow-y-auto px-4 py-3 pb-28 space-y-6">
        {!catalogAvailable ? (
          <p role="status" className="py-16 text-center text-sm text-zinc-400">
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
          <div className="flex flex-col items-center justify-center py-16 text-center">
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
          <div className="flex flex-col items-center justify-center py-16 text-center">
            <Disc3 className="w-12 h-12 text-zinc-700 stroke-[1.2] mb-2" />
            <p className="text-sm font-medium text-zinc-400">This engine has no music yet</p>
            <p className="text-xs text-zinc-600 mt-1">Add music from Cadence Desktop.</p>
          </div>
        ) : !trimmedQuery ? (
          <div className="py-12 text-center">
            <p className="text-sm font-medium text-zinc-300">Find any song, album, or artist</p>
            <p className="text-xs text-zinc-500 mt-1">
              {engineKind === 'core'
                ? `Searching across ${releases.length} albums`
                : `Searching across ${releases.length} loaded albums`}
            </p>
          </div>
        ) : totalVisibleMatches === 0 ? (
          <div className="flex flex-col items-center justify-center py-16 text-center">
            <Disc3 className="w-12 h-12 text-zinc-700 stroke-[1.2] mb-2" />
            <p className="text-sm font-medium text-zinc-400">
              {loading
                ? 'Searching loaded albums…'
                : loadError || catalogIncomplete
                ? 'Results may be incomplete'
                : 'No matches found'}
            </p>
            {scope === 'songs' && !coreTracksByRelease && !loading && (
              <p className="text-xs text-zinc-500 mt-1 max-w-xs">
                Switch to Albums or All to open a recording and play individual tracks.
              </p>
            )}
            {(loadError || catalogIncomplete) && !loading && (
              <button
                type="button"
                onClick={onRetry}
                className="mt-3 min-h-[44px] rounded-xl border border-zinc-700 px-4 py-2 text-xs text-zinc-200"
              >
                Try again
              </button>
            )}
          </div>
        ) : (
          <>
            {/* Songs Section */}
            {showSongs && matchingSongs.length > 0 && (
              <section className="space-y-2">
                <h2 className="text-xs font-semibold uppercase tracking-wider text-zinc-400 border-b border-zinc-800/70 pb-1.5">
                  Songs
                </h2>
                <div className="space-y-1.5">
                  {matchingSongs.map(({ track, release }) => {
                    const isExpanded = expandedSongId === track.id;
                    const discLabel =
                      track.discNumber && track.discNumber > 1
                        ? `Disc ${track.discNumber}, track ${track.trackNumber ?? '?'}`
                        : track.trackNumber
                        ? `Track ${track.trackNumber}`
                        : '';
                    return (
                      <div
                        key={track.id}
                        className="rounded-xl bg-zinc-900/45 border border-zinc-800/60 overflow-hidden"
                      >
                        <div className="flex items-center justify-between px-2.5 py-2 gap-2">
                          <button
                            type="button"
                            onClick={() =>
                              void handleSongAction(
                                () => onPlayTrack(track.filePath),
                                `Playing ${track.title}`,
                                'Unable to reach Cadence to start track playback.'
                              )
                            }
                            className="flex items-center gap-3 flex-1 min-w-0 min-h-[44px] text-left rounded-lg focus-visible:outline-2 focus-visible:outline-[#D4AF37] focus-visible:outline-offset-2"
                          >
                            <Play className="w-4 h-4 text-[#D4AF37] shrink-0 fill-current" />
                            <div className="min-w-0 flex-1">
                              <p className="text-xs font-semibold text-zinc-100 truncate">
                                {track.title}
                              </p>
                              <p className="text-[11px] text-zinc-400 truncate">
                                {track.artistCredit} · {release.title}
                              </p>
                              <p className="text-[10px] font-mono text-zinc-500 truncate">
                                {[release.releaseYear, discLabel].filter(Boolean).join(' · ')}
                              </p>
                            </div>
                          </button>
                          <button
                            type="button"
                            onClick={() =>
                              setExpandedSongId((prev) => (prev === track.id ? null : track.id))
                            }
                            aria-label={`More actions for ${track.title}`}
                            aria-expanded={isExpanded}
                            className="min-w-[44px] min-h-[44px] flex items-center justify-center rounded-lg text-zinc-400 hover:text-zinc-100 hover:bg-zinc-800 shrink-0"
                          >
                            <MoreHorizontal className="w-4 h-4" />
                          </button>
                        </div>

                        {isExpanded && (
                          <div className="flex flex-wrap items-center gap-2 px-3 py-2 bg-zinc-950/70 border-t border-zinc-800/60">
                            <button
                              type="button"
                              onClick={() => {
                                setExpandedSongId(null);
                                void handleSongAction(
                                  () => onQueueTrack(track.filePath, true),
                                  `Queued ${track.title} next`,
                                  'Unable to queue track next.'
                                );
                              }}
                              className="min-h-[44px] px-3 rounded-lg bg-zinc-800 hover:bg-zinc-700 text-xs text-zinc-100 flex items-center gap-1.5"
                            >
                              <ListPlus className="w-3.5 h-3.5" />
                              <span>Play next</span>
                            </button>
                            <button
                              type="button"
                              onClick={() => {
                                setExpandedSongId(null);
                                void handleSongAction(
                                  () => onQueueTrack(track.filePath, false),
                                  `Added ${track.title} to end of queue`,
                                  'Unable to add track to queue.'
                                );
                              }}
                              className="min-h-[44px] px-3 rounded-lg bg-zinc-800 hover:bg-zinc-700 text-xs text-zinc-100 flex items-center gap-1.5"
                            >
                              <Plus className="w-3.5 h-3.5" />
                              <span>Add to end</span>
                            </button>
                            <button
                              type="button"
                              onClick={() => {
                                setExpandedSongId(null);
                                onOpenRelease(release);
                              }}
                              className="min-h-[44px] px-3 rounded-lg bg-[#D4AF37]/15 border border-[#D4AF37]/30 text-xs text-[#D4AF37] font-medium"
                            >
                              Go to album
                            </button>
                          </div>
                        )}
                      </div>
                    );
                  })}
                </div>
              </section>
            )}

            {/* Albums Section */}
            {showAlbums && matchingAlbums.length > 0 && (
              <section className="space-y-2">
                <h2 className="text-xs font-semibold uppercase tracking-wider text-zinc-400 border-b border-zinc-800/70 pb-1.5">
                  Albums
                </h2>
                <div className="space-y-1.5">
                  {matchingAlbums.map((release) => {
                    const artUrl = release.hasCoverArt === false
                      ? ''
                      : getArtworkUrl(release.id, token, baseUrl, engineKind, getArtworkVersion?.(release.id));
                    const editions = release.versions?.length ?? 0;
                    return (
                      <button
                        type="button"
                        key={release.id}
                        onClick={() => onOpenRelease(release)}
                        className="w-full min-h-[56px] flex items-center gap-3 p-2 rounded-xl bg-zinc-900/45 border border-zinc-800/60 hover:border-[#D4AF37]/40 text-left transition-colors"
                      >
                        <div className="w-11 h-11 rounded-lg bg-zinc-900 border border-zinc-800 overflow-hidden shrink-0 flex items-center justify-center">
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
                          ) : (
                            <Disc3 className="w-5 h-5 text-zinc-700" />
                          )}
                        </div>
                        <div className="min-w-0 flex-1">
                          <p className="text-xs font-semibold text-zinc-100 truncate">
                            {release.title}
                          </p>
                          <p className="text-[11px] text-zinc-400 truncate">
                            {release.artistCredit}
                            {release.releaseYear ? ` · ${release.releaseYear}` : ''}
                          </p>
                        </div>
                        {editions > 1 && (
                          <span className="px-2 py-0.5 rounded bg-zinc-800 text-[10px] font-mono text-amber-300 shrink-0">
                            {editions} editions
                          </span>
                        )}
                      </button>
                    );
                  })}
                </div>
              </section>
            )}

            {/* Artists & Composers Section */}
            {showArtists && matchingArtists.length > 0 && (
              <section className="space-y-2">
                <h2 className="text-xs font-semibold uppercase tracking-wider text-zinc-400 border-b border-zinc-800/70 pb-1.5">
                  Artists &amp; Composers
                </h2>
                <div className="space-y-1.5">
                  {matchingArtists.map((artist) => (
                    <button
                      type="button"
                      key={artist.name}
                      onClick={() => onOpenArtistInLibrary(artist.name)}
                      className="w-full min-h-[48px] flex items-center justify-between px-3 py-2 rounded-xl bg-zinc-900/45 border border-zinc-800/60 hover:border-[#D4AF37]/40 text-left"
                    >
                      <div className="flex items-center gap-2.5 min-w-0">
                        <User className="w-4 h-4 text-[#D4AF37] shrink-0" />
                        <span className="text-xs font-medium text-zinc-100 truncate">
                          {artist.name}
                        </span>
                      </div>
                      <span className="text-[11px] font-mono text-zinc-400 shrink-0">
                        {artist.albumCount} {artist.albumCount === 1 ? 'album' : 'albums'}
                      </span>
                    </button>
                  ))}
                </div>
              </section>
            )}

            {(loading || loadError || catalogIncomplete) && (
              <div className="pt-2">
                {loading && (
                  <p role="status" className="text-xs text-zinc-400">
                    Loading more albums…
                  </p>
                )}
                {(loadError || catalogIncomplete) && !loading && (
                  <div>
                    <p role="alert" className="text-xs text-rose-300">
                      The library could not be fully loaded. Results may be incomplete.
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
              </div>
            )}
          </>
        )}
      </div>
    </div>
  );
};

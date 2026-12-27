import React, { useState, useEffect, useMemo } from 'react';
import { Search, Disc3, RefreshCw, User, X, Play, Plus } from 'lucide-react';
import type { DbRelease, DbTrack, EngineKind } from '../../types/remote';
import { getArtworkUrl } from '../../services/api';
import { useCatalogData, type SharedCatalogState } from '../../hooks/useCatalogData';
import { FacetShelf } from './FacetShelf';
import {
  CatalogFacets,
  SortBy,
  filterAndSortReleases,
  getAvailableGenres,
  getAvailableLanguages,
} from './catalogFilters';
import { AlbumDetailPane, AlbumModal } from './AlbumModal';

import { MobileTracks, type AiFallbackTrack, type SearchPage } from './MobileTracks';

type BrowseBy = 'tracks' | 'albums' | 'artists' | 'composers' | 'performers';

const EMPTY_DIRECTORY: { name: string; count: number }[] = [];

interface CatalogViewProps {
  askMusic?: (query: string) => React.ReactNode;
  searchPage?: SearchPage;
  searchQuery?: string;
  onSearchQueryChange?: (q: string) => void;
  aiMatchedTrackIds?: ReadonlySet<string> | null;
  aiFallbackTracks?: AiFallbackTrack[];
  aiFilterVersion?: number;
  sortBy?: SortBy;
  onChangeSortBy?: (sort: SortBy) => void;
  onSubmitNaturalSearch?: (query: string) => void;
  resultSelection?: (ids: string[], play: boolean) => Promise<boolean>;
  loadFullCatalog?: () => Promise<void>;
  token: string;
  baseUrl?: string;
  engineKind?: EngineKind;
  getArtworkVersion?: (releaseId: string) => number | undefined;
  sharedCatalog?: SharedCatalogState;
  coreReleases?: DbRelease[];
  coreCatalogAvailable?: boolean;
  coreCatalogIncomplete?: boolean;
  coreCatalogLoading?: boolean;
  coreTracksByRelease?: Map<string, DbTrack[]>;
  onRefreshCoreCatalog?: () => Promise<void> | void;
  activeTrackPath?: string | null;
  isPlaybackPlaying?: boolean;
  selectedRelease?: DbRelease | null;
  onSelectRelease?: (release: DbRelease | null) => void;
  artistFilter?: string | null;
  onChangeArtistFilter?: (artist: string | null) => void;
  onPlayRelease: (releaseId: string) => Promise<boolean> | boolean | void;
  onQueueRelease: (releaseId: string, playNext?: boolean) => Promise<boolean> | boolean | void;
  onPlayTrack: (filePath: string) => Promise<boolean> | boolean | void;
  onPlayTrackInRelease?: (releaseId: string, trackId: string) => Promise<boolean> | boolean | void;
  onQueueTrack: (filePath: string, playNext?: boolean) => Promise<boolean> | boolean | void;
  onTriggerToast?: (message: string, onUndo?: () => void) => void;
  getLastCommandError?: () => string | null;
  onManageFolders?: () => void;
}

function useIsWideLayout(): boolean {
  const [isWide, setIsWide] = useState<boolean>(() => {
    if (typeof window === 'undefined' || typeof window.matchMedia !== 'function') {
      return false;
    }
    return window.matchMedia('(min-width: 1024px)').matches;
  });

  useEffect(() => {
    if (typeof window === 'undefined' || typeof window.matchMedia !== 'function') {
      return;
    }
    const mql = window.matchMedia('(min-width: 1024px)');
    const onChange = () => setIsWide(mql.matches);
    onChange();
    if (typeof mql.addEventListener === 'function') {
      mql.addEventListener('change', onChange);
      return () => mql.removeEventListener('change', onChange);
    }
    return undefined;
  }, []);

  return isWide;
}

export const CatalogView: React.FC<CatalogViewProps> = ({
  token,
  baseUrl,
  engineKind,
  getArtworkVersion,
  sharedCatalog,
  coreReleases,
  coreCatalogAvailable = true,
  coreCatalogIncomplete = false,
  coreCatalogLoading = false,
  coreTracksByRelease,
  onRefreshCoreCatalog,
  activeTrackPath = null,
  isPlaybackPlaying = false,
  selectedRelease: controlledSelectedRelease,
  onSelectRelease, askMusic, searchPage, searchQuery: controlledSearchQuery, onSearchQueryChange,
  aiMatchedTrackIds = null, aiFallbackTracks, aiFilterVersion = 0,
  sortBy: controlledSortBy, onChangeSortBy, onSubmitNaturalSearch,
  loadFullCatalog, resultSelection,
  artistFilter: controlledArtistFilter,
  onChangeArtistFilter,
  onPlayRelease,
  onQueueRelease,
  onPlayTrack,
  onPlayTrackInRelease,
  onQueueTrack,
  onTriggerToast,
  getLastCommandError,
  onManageFolders,
}) => {
  const isCoreMode = engineKind === 'core';
  const localCatalog = useCatalogData({
    enabled: !sharedCatalog,
    token,
    baseUrl,
    engineKind,
    coreReleases,
    coreCatalogAvailable,
    coreCatalogIncomplete,
    coreCatalogLoading,
    onRefreshCoreCatalog,
  });
  const catalog = sharedCatalog ?? localCatalog;

  const {
    cacheKey,
    releases,
    loading: catalogLoading,
    loadError,
    loadedCount,
    catalogAvailable,
    catalogIncomplete,
    refresh: loadData,
    recordOpenedRelease,
  } = catalog;

  const [browseBy, setBrowseBy] = useState<BrowseBy>('albums');
  const [selectedPerformer, setSelectedPerformer] = useState<string | null>(null);
  const [trackAction, setTrackAction] = useState<{ key: string; pending: boolean; message: string; error: boolean } | null>(null);
  const [internalSearchQuery, setInternalSearchQuery] = useState<string>('');
  const searchQuery = controlledSearchQuery !== undefined ? controlledSearchQuery : internalSearchQuery;
  const setSearchQuery = onSearchQueryChange ?? setInternalSearchQuery;
  const beforeSearch = React.useRef<BrowseBy>('albums');
  const [loadingFull, setLoadingFull] = useState(false);
  const changeSearch = (value: string) => {
    if (value.trim() && !searchQuery.trim()) {
      beforeSearch.current = browseBy;
      if (engineKind !== 'core' || coreTracksByRelease || searchPage) setBrowseBy('tracks');
      setSelectedPerformer(null);
    } else if (!value.trim() && searchQuery.trim()) setBrowseBy(beforeSearch.current);
    setSearchQuery(value);
  };
  const [facets, setFacets] = useState<CatalogFacets>({});
  const [internalSortBy, setInternalSortBy] = useState<SortBy>('year_desc');
  const sortBy = controlledSortBy !== undefined ? controlledSortBy : internalSortBy;
  const setSortBy = onChangeSortBy ?? setInternalSortBy;
  const [isFilterShelfOpen, setIsFilterShelfOpen] = useState<boolean>(false);

  useEffect(() => {
    if (aiFilterVersion > 0) {
      setBrowseBy('tracks');
      setSelectedPerformer(null);
      setFacets({});
    }
  }, [aiFilterVersion]);
  const [internalSelectedRelease, setInternalSelectedRelease] = useState<DbRelease | null>(null);
  const [internalArtistFilter, setInternalArtistFilter] = useState<string | null>(null);
  const [visibleCount, setVisibleCount] = useState(100);
  const isWideLayout = useIsWideLayout();

  const selectedRelease =
    controlledSelectedRelease !== undefined ? controlledSelectedRelease : internalSelectedRelease;
  const setSelectedRelease = (rel: DbRelease | null) => {
    if (rel) {
      recordOpenedRelease(rel.id);
    }
    if (onSelectRelease) {
      onSelectRelease(rel);
    } else {
      setInternalSelectedRelease(rel);
    }
  };

  const artistFilter =
    controlledArtistFilter !== undefined ? controlledArtistFilter : internalArtistFilter;
  const setArtistFilter = (artist: string | null) => {
    if (onChangeArtistFilter) {
      onChangeArtistFilter(artist);
    } else {
      setInternalArtistFilter(artist);
    }
  };

  useEffect(() => {
    setSelectedPerformer(null);
    if (controlledSelectedRelease === undefined) {
      setInternalSelectedRelease(null);
    }
  }, [cacheKey, controlledSelectedRelease]);

  const availableLanguages = useMemo(() => getAvailableLanguages(releases), [releases]);
  const availableGenres = useMemo(() => getAvailableGenres(releases), [releases]);
  const availableEras = useMemo(
    () =>
      [
        ...new Set(
          releases.map((r) =>
            r.releaseYear && r.releaseYear > 0
              ? `${Math.floor(r.releaseYear / 10) * 10}s`
              : 'Unknown year'
          )
        ),
      ].sort((a, b) => a.localeCompare(b)),
    [releases]
  );
  const availableComposers = useMemo(
    () =>
      [
        ...new Set(
          releases.flatMap((r) =>
            [r.composerName, ...(r.trackFacets || []).map((t) => t.composer)]
              .map((name) => name?.trim())
              .filter((name): name is string => Boolean(name))
          )
        ),
      ].sort((a, b) => a.localeCompare(b)),
    [releases]
  );
  const availablePerformers = useMemo(
    () =>
      [
        ...new Set(
          releases.flatMap((r) =>
            (r.trackFacets || []).flatMap((t) =>
              (t.performer || '')
                .split(/\s*(?:;|\s&\s|\s feat\.?\s|\s featuring\s)\s*/i)
                .map((name) => name.trim())
                .filter(Boolean)
            )
          )
        ),
      ].sort((a, b) => a.localeCompare(b)),
    [releases]
  );

  const albumArtistDirectory = useMemo(() => {
    const counts = new Map<string, number>();
    for (const r of releases) {
      const name = r.artistCredit?.trim();
      if (!name) continue;
      counts.set(name, (counts.get(name) || 0) + 1);
    }
    return Array.from(counts.entries())
      .map(([name, count]) => ({ name, count }))
      .sort((a, b) => a.name.localeCompare(b.name));
  }, [releases]);

  const composerDirectory = useMemo(() => {
    const counts = new Map<string, number>();
    for (const r of releases) {
      const names = new Set(
        [r.composerName, ...(r.trackFacets || []).map((t) => t.composer)]
          .map((n) => n?.trim())
          .filter((n): n is string => Boolean(n))
      );
      for (const name of names) {
        counts.set(name, (counts.get(name) || 0) + 1);
      }
    }
    return Array.from(counts.entries())
      .map(([name, count]) => ({ name, count }))
      .sort((a, b) => a.name.localeCompare(b.name));
  }, [releases]);

  const performerDirectory = useMemo(() => {
    const counts = new Map<string, number>();
    for (const r of releases) {
      const names = new Set(
        (r.trackFacets || []).flatMap((t) =>
          (t.performer || '')
            .split(/\s*(?:;|\s&\s|\s feat\.?\s|\s featuring\s)\s*/i)
            .map((name) => name.trim())
            .filter(Boolean)
        )
      );
      for (const name of names) {
        counts.set(name, (counts.get(name) || 0) + 1);
      }
    }
    return Array.from(counts.entries())
      .map(([name, count]) => ({ name, count }))
      .sort((a, b) => a.name.localeCompare(b.name));
  }, [releases]);

  // Filter, search, and sort (matching desktop defaults: Year Newest First)
  const filteredReleases = useMemo(() => {
    if (browseBy !== 'albums') return [];
    const base = filterAndSortReleases(releases, searchQuery, facets, sortBy);
    if (!artistFilter) return base;
    const target = artistFilter.trim().toLowerCase();
    return base.filter(
      (r) =>
        r.artistCredit.trim().toLowerCase() === target ||
        (r.composerName || '').trim().toLowerCase() === target ||
        (r.trackFacets || []).some(
          (t) =>
            (t.performer || '').toLowerCase().includes(target) ||
            (t.composer || '').trim().toLowerCase() === target
        )
    );
  }, [browseBy, releases, searchQuery, facets, sortBy, artistFilter]);

  useEffect(() => {
    setVisibleCount(100);
  }, [searchQuery, facets, sortBy, artistFilter, releases]);

  const activeDirectory =
    browseBy === 'artists'
      ? albumArtistDirectory
      : browseBy === 'composers'
      ? composerDirectory
      : browseBy === 'performers'
      ? performerDirectory
      : EMPTY_DIRECTORY;

  const filteredDirectory = useMemo(() => {
    const q = searchQuery.trim().toLowerCase();
    if (!q) return activeDirectory;
    return activeDirectory.filter((item) => item.name.toLowerCase().includes(q));
  }, [activeDirectory, searchQuery]);

  const performerTracks = useMemo(() => {
    if (!selectedPerformer || !coreTracksByRelease) return [];
    const target = selectedPerformer.toLocaleLowerCase();
    return Array.from(coreTracksByRelease.values()).flat().filter((track) =>
      track.artistCredit.split(/\s*(?:;|\s&\s|\s feat\.?\s|\s featuring\s)\s*/i)
        .some((name) => name.trim().toLocaleLowerCase() === target)
    );
  }, [selectedPerformer, coreTracksByRelease]);

  const runTrackAction = async (track: DbTrack, action: 'play' | 'queue' | 'next') => {
    const key = `${track.releaseId}-${track.id}`;
    setTrackAction({ key, pending: true, message: action === 'play' ? 'Sending play request…' : 'Adding to queue…', error: false });
    try {
      const result = await (action === 'play' ? onPlayTrack(track.filePath) : onQueueTrack(track.filePath, action === 'next'));
      const failed = result === false;
      if (failed) {
        setTrackAction((current) => current?.key === key ? {
          key, pending: false, error: true,
          message: getLastCommandError?.() || `Unable to ${action === 'play' ? 'play track' : 'add track to queue'}.`,
        } : current);
      } else {
        setTrackAction((current) => current?.key === key ? null : current);
        onTriggerToast?.(action === 'play' ? `Play request accepted: ${track.title}` : `Added ${track.title} to queue`);
      }
    } catch {
      setTrackAction((current) => current?.key === key ? { key, pending: false, error: true, message: `Unable to ${action === 'play' ? 'play track' : 'add track to queue'}.` } : current);
    }
  };

  const showMasterDetail = isWideLayout && Boolean(selectedRelease);

  return (
    <div
      className={`flex min-h-0 flex-1 overflow-hidden bg-[#0D0E11] ${
        showMasterDetail ? 'lg:grid lg:grid-cols-[minmax(320px,1fr)_minmax(380px,1.05fr)]' : 'flex-col'
      }`}
    >
      <div className="flex min-h-0 flex-1 flex-col overflow-hidden">
        {/* Library Search & Browse-By Controls */}
        <div className="p-3 pb-1.5 shrink-0 flex flex-col gap-2">
          <div className="relative flex items-center">
            <Search className="w-4 h-4 text-zinc-500 absolute left-3 pointer-events-none" />
            <input
              type="search"
              id="remote-library-search" aria-label="Search library" placeholder="Search tracks, albums, artists…"
              value={searchQuery}
              onChange={(e) => changeSearch(e.target.value)}
              onKeyDown={e => {
                if (e.key === 'Escape') changeSearch('');
                if (e.key === 'Enter' && !e.nativeEvent.isComposing && e.keyCode !== 229 && searchQuery.trim() && onSubmitNaturalSearch) {
                  e.preventDefault();
                  onSubmitNaturalSearch(searchQuery.trim());
                }
              }}
              className="min-h-12 w-full bg-zinc-900/90 border border-zinc-800 rounded-xl pl-9 pr-28 py-2 text-xs text-zinc-100 placeholder-zinc-500 focus:outline-none focus:border-[#D4AF37]/60"
            />
            <div className="absolute right-2 flex items-center gap-1">
              {askMusic?.(searchQuery)}
              {searchQuery && (
                <button
                  type="button"
                  onClick={() => changeSearch('')}
                  aria-label="Clear search"
                  className="min-w-12 min-h-12 text-sm text-zinc-500 hover:text-zinc-300"
                >
                  ×
                </button>
              )}
              {!searchQuery && <button
                type="button"
                onClick={() => loadData(true)}
                disabled={catalogLoading}
                aria-label="Refresh catalog"
                className="min-w-12 min-h-12 grid place-items-center rounded-lg p-1.5 text-zinc-500 hover:text-zinc-200 disabled:opacity-50"
              >
                <RefreshCw className={`h-3.5 w-3.5 ${catalogLoading ? 'animate-spin' : ''}`} />
              </button>}
            </div>
          </div>

          <div className="flex items-center gap-1.5 overflow-x-auto no-scrollbar">
            {(
              [
                { id: 'albums', label: 'Albums' },
                { id: 'artists', label: 'Artists' },
                { id: 'composers', label: 'Composers' },
                { id: 'tracks', label: 'Tracks' },
                { id: 'performers', label: 'Performers' },
              ] as { id: BrowseBy; label: string }[]
            ).map((item) => {
              const active = browseBy === item.id;
              return (
                <button
                  type="button"
                  key={item.id}
                  onClick={() => { setSelectedPerformer(null); setBrowseBy(item.id); }}
                  aria-pressed={active}
                  className={`min-h-12 px-2 rounded-full text-xs font-medium whitespace-nowrap transition-colors ${
                    active
                      ? 'bg-[#D4AF37]/20 border border-[#D4AF37]/50 text-[#D4AF37]'
                      : 'bg-zinc-900/70 border border-zinc-800 text-zinc-400 hover:text-zinc-200'
                  }`}
                >
                  {item.label}
                </button>
              );
            })}
          </div>
        </div>

        {/* Favorites, Filter Shelf & Sort Controls (Albums view) */}
        {browseBy === 'albums' && (
          <>
            <FacetShelf
              facets={facets}
              onChangeFacets={setFacets}
              sortBy={sortBy}
              onChangeSortBy={setSortBy}
              availableLanguages={availableLanguages}
              availableGenres={availableGenres}
              availableEras={availableEras}
              availableComposers={availableComposers}
              availablePerformers={availablePerformers}
              isFilterShelfOpen={isFilterShelfOpen}
              onToggleFilterShelf={() => setIsFilterShelfOpen((prev) => !prev)}
            />
            {artistFilter && (
              <div className="flex items-center gap-2 px-3 py-1.5 border-b border-zinc-800/50 bg-zinc-950/40 shrink-0">
                <button
                  type="button"
                  onClick={() => setArtistFilter(null)}
                  className="inline-flex items-center gap-1.5 px-2.5 py-1 rounded-full bg-[#D4AF37]/15 border border-[#D4AF37]/40 text-[#D4AF37] text-[11px] font-mono"
                >
                  <span>Artist: {artistFilter}</span>
                  <X className="w-3 h-3" />
                </button>
              </div>
            )}
          </>
        )}

        {searchPage && loadFullCatalog && <button disabled={loadingFull} className="px-3 min-h-12 text-xs text-amber-200"
          onClick={async () => { setLoadingFull(true); try { await loadFullCatalog() } finally { setLoadingFull(false) } }}>
          {loadingFull ? 'Loading full library…' : 'Tracks searches the full library · Load all albums'}
        </button>}
        {browseBy === 'tracks' ? <>
          {trackAction?.error && <p role="alert" className="px-3 text-rose-300">{trackAction.message}</p>}
          <MobileTracks key={searchQuery} query={searchQuery} token={token} baseUrl={baseUrl} engineKind={engineKind}
            getArtworkVersion={getArtworkVersion}
            releases={releases} tracks={coreTracksByRelease} searchPage={searchPage} incomplete={catalogIncomplete}
            aiMatchedTrackIds={aiMatchedTrackIds} aiFallbackTracks={aiFallbackTracks} sortBy={sortBy}
            resultSelection={resultSelection} onToast={onTriggerToast}
            open={setSelectedRelease} act={runTrackAction} pending={trackAction?.pending} active={activeTrackPath} />
        </> : (
        <div className="min-h-0 flex-1 overflow-y-auto px-3 pt-2 pb-28">
          {isCoreMode && !catalogAvailable ? (
            <p role="status" className="py-20 text-center text-sm text-zinc-400">
              Connect to load the library.
            </p>
          ) : catalogLoading && releases.length === 0 ? (
            <div className="flex flex-col items-center justify-center py-24 text-zinc-500">
              <RefreshCw className="w-8 h-8 animate-spin text-[#D4AF37]" />
              <span role="status" className="text-xs mt-3">
                Loading catalog… {loadedCount > 0 && `${loadedCount} albums loaded`}
              </span>
            </div>
          ) : loadError && releases.length === 0 ? (
            <div className="flex flex-col items-center justify-center py-20 text-center px-4">
              <p role="alert" className="text-sm text-rose-300">
                {loadError}
              </p>
              <button
                type="button"
                onClick={() => loadData(true)}
                className="mt-3 rounded-xl border border-zinc-700 px-4 py-2 text-xs text-zinc-200 hover:bg-zinc-800"
              >
                Try again
              </button>
            </div>
          ) : browseBy === 'performers' && selectedPerformer ? (
            <section aria-label={`Tracks by ${selectedPerformer}`}>
              <button type="button" onClick={() => setSelectedPerformer(null)} className="min-h-12 text-sm text-[#D4AF37]">← Performers</button>
              <h1 className="text-xl font-semibold text-zinc-100 break-words">{selectedPerformer}</h1>
              <p className="mt-1 mb-4 text-xs text-zinc-400">{performerTracks.length} {performerTracks.length === 1 ? 'track' : 'tracks'}{catalogIncomplete ? ' · Library may be incomplete' : ''}</p>
              {performerTracks.length === 0 ? <p className="text-sm text-zinc-400">No matching tracks found in the loaded library.</p> : performerTracks.map((track) => (
                <div key={`${track.releaseId}-${track.id}`} className="flex items-center gap-2 border-b border-zinc-800/60 py-2">
                  <button type="button" aria-label={`Play ${track.title}`} disabled={Boolean(trackAction?.pending)} onClick={() => { void runTrackAction(track, 'play'); }} className="flex min-h-12 min-w-0 flex-1 items-center gap-3 rounded-lg px-2 text-left hover:bg-zinc-800/60 active:bg-zinc-700/60 focus-visible:outline-2 focus-visible:outline-[#D4AF37] disabled:opacity-60">
                    <Play aria-hidden="true" className="h-4 w-4 shrink-0 fill-current text-[#D4AF37]" />
                    <span className="min-w-0 flex-1">
                    <span className="block text-sm font-medium text-zinc-100 break-words">{track.title}</span>
                    <span className="block text-xs text-zinc-400 break-words">{track.albumTitle} · {track.artistCredit}</span>
                    {trackAction?.key === `${track.releaseId}-${track.id}` && <span role={trackAction.error ? 'alert' : 'status'} className={`block mt-1 text-xs ${trackAction.error ? 'text-rose-300' : 'text-[#D4AF37]'}`}>{trackAction.message}</span>}
                    </span>
                  </button>
                  <button type="button" aria-label={`Add ${track.title} to queue`} disabled={Boolean(trackAction?.pending)} onClick={() => { void runTrackAction(track, 'queue'); }} className="flex min-h-12 min-w-12 items-center justify-center rounded-lg text-zinc-400 hover:bg-zinc-800/60 hover:text-white active:bg-zinc-700/60 focus-visible:outline-2 focus-visible:outline-[#D4AF37] disabled:opacity-60"><Plus aria-hidden="true" className="h-5 w-5" /></button>
                </div>
              ))}
            </section>
          ) : browseBy !== 'albums' ? (
            filteredDirectory.length === 0 ? (
              <div className="flex flex-col items-center justify-center py-20 text-center px-4">
                <User className="w-10 h-10 text-zinc-700 mb-2" />
                <p className="text-sm font-medium text-zinc-400">
                  {releases.length === 0 ? 'This engine has no music yet' : `No ${browseBy} found`}
                </p>
                {releases.length === 0 && onManageFolders && (
                  <button
                    type="button"
                    onClick={onManageFolders}
                    className="mt-4 min-h-[44px] px-4 rounded-xl bg-[#D4AF37] text-zinc-950 text-xs font-bold hover:bg-[#e1be4c] transition-colors"
                  >
                    Add Music Folder
                  </button>
                )}
              </div>
            ) : (
              <div className="grid grid-cols-1 sm:grid-cols-2 xl:grid-cols-3 gap-x-5">
                {filteredDirectory.slice(0, 200).map((item) => (
                  <button
                    type="button"
                    key={item.name}
                    onClick={() => {
                      if (browseBy === 'composers') {
                        setFacets((prev) => ({ ...prev, composer: item.name }));
                      } else if (browseBy === 'performers' && isCoreMode && coreTracksByRelease) {
                        setSelectedPerformer(item.name);
                        return;
                      } else if (browseBy === 'performers') {
                        setFacets((prev) => ({ ...prev, performer: item.name }));
                        onTriggerToast?.('Track browsing is unavailable for this engine; showing matching albums.');
                      } else {
                        setArtistFilter(item.name);
                      }
                      setBrowseBy('albums');
                    }}
                    className="w-full min-h-[72px] flex items-center gap-3 border-b border-zinc-800/60 px-1 py-3 text-left hover:bg-zinc-900/50 focus-visible:outline-2 focus-visible:outline-[#D4AF37] focus-visible:outline-offset-2"
                  >
                    <span aria-hidden="true" className="flex h-11 w-11 shrink-0 items-center justify-center rounded-full bg-zinc-800 text-base font-medium text-[#D4AF37]">
                      {item.name.trim().charAt(0).toLocaleUpperCase()}
                    </span>
                    <span className="min-w-0 flex-1">
                      <span className="block break-words text-sm font-medium leading-snug text-zinc-100">{item.name}</span>
                      <span className="mt-1 block text-xs text-zinc-400">{item.count} {item.count === 1 ? 'album' : 'albums'}</span>
                    </span>
                  </button>
                ))}
              </div>
            )
          ) : filteredReleases.length === 0 ? (
            <div className="flex flex-col items-center justify-center py-20 text-center px-4">
              <Disc3 className="w-12 h-12 text-zinc-700 stroke-[1.2] mb-2" />
              <p className="text-sm font-medium text-zinc-400">
                {catalogLoading
                  ? 'Searching loaded albums…'
                  : loadError || catalogIncomplete
                  ? 'Results may be incomplete'
                  : releases.length === 0
                  ? 'This engine has no music yet'
                  : 'No releases found'}
              </p>
              {!catalogLoading && !loadError && !catalogIncomplete && (
                releases.length === 0 && onManageFolders ? (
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
                  <p className="text-xs text-zinc-600 mt-1">
                    {releases.length === 0
                      ? 'Add music from Cadence Desktop.'
                      : 'Try clearing your filters or search terms'}
                  </p>
                )
              )}
            </div>
          ) : (
            <div
              className={`grid gap-3 ${
                showMasterDetail ? 'grid-cols-2' : 'grid-cols-2 sm:grid-cols-3'
              }`}
            >
              {filteredReleases.slice(0, visibleCount).map((release) => {
                const artUrl = release.hasCoverArt === false
                  ? ''
                  : getArtworkUrl(release.id, token, baseUrl, engineKind, getArtworkVersion?.(release.id));
                const versionCount = release.versions ? release.versions.length : 0;
                const isSelected = selectedRelease?.id === release.id;
                return (
                  <button
                    type="button"
                    key={release.id}
                    onClick={() => setSelectedRelease(release)}
                    className={`group flex flex-col text-left bg-zinc-900/40 rounded-2xl overflow-hidden cursor-pointer active:scale-[0.98] transition-all border ${
                      isSelected
                        ? 'border-[#D4AF37] ring-1 ring-[#D4AF37]/40'
                        : 'border-zinc-800/60 hover:border-[#D4AF37]/40'
                    }`}
                  >
                    <div className="aspect-square w-full bg-zinc-900 relative overflow-hidden">
                      {artUrl ? (
                        <img
                          src={artUrl}
                          alt={release.title}
                          loading="lazy"
                          className="w-full h-full object-cover transition-transform group-hover:scale-105 duration-300"
                          onError={(e) => {
                            (e.currentTarget as HTMLElement).style.display = 'none';
                          }}
                        />
                      ) : null}
                      <div className="absolute inset-0 -z-10 flex items-center justify-center bg-zinc-950 text-zinc-700">
                        <Disc3 className="w-10 h-10 stroke-[1.2]" />
                      </div>
                    </div>
                    <div className="p-2.5 flex flex-col">
                      <h4 className="text-xs font-semibold text-zinc-200 truncate group-hover:text-[#D4AF37] transition-colors">
                        {release.title}
                      </h4>
                      <p className="text-[11px] text-zinc-400 truncate mt-0.5">
                        {release.artistCredit}
                      </p>
                      <div className="flex items-center justify-between mt-1">
                        {release.releaseYear ? (
                          <span className="text-[10px] font-mono text-zinc-600">
                            {release.releaseYear}
                          </span>
                        ) : (
                          <span />
                        )}
                        {versionCount > 1 && (
                          <span className="px-1.5 py-0.2 rounded bg-zinc-800/90 border border-zinc-700/60 text-[9px] font-mono text-amber-300">
                            {versionCount} Versions
                          </span>
                        )}
                      </div>
                    </div>
                  </button>
                );
              })}
              {visibleCount < filteredReleases.length && (
                <button
                  type="button"
                  onClick={() => setVisibleCount((count) => count + 100)}
                  className="col-span-full min-h-12 rounded-xl border border-zinc-700 text-sm text-zinc-200"
                >
                  Show more albums ({filteredReleases.length - visibleCount} remaining)
                </button>
              )}
            </div>
          )}
          {releases.length > 0 && catalogLoading && (
            <p role="status" className="py-3 text-xs text-zinc-400">
              Loading more albums… {!isCoreMode && `${loadedCount} loaded`}
            </p>
          )}
          {releases.length > 0 && loadError && (
            <div className="py-3">
              <p role="alert" className="text-sm text-rose-300">
                {loadError} Results may be incomplete.
              </p>
              <button
                type="button"
                onClick={() => loadData(true)}
                className="mt-3 rounded-xl border border-zinc-700 px-4 py-2 text-xs text-zinc-200"
              >
                Try again
              </button>
            </div>
          )}
          {isCoreMode && catalogIncomplete && !searchPage && !catalogLoading && (
            <div className="py-3">
              <p role="alert" className="text-sm text-rose-300">
                The library could not be fully loaded. Results may be incomplete.
              </p>
              <button
                type="button"
                onClick={() => loadData(true)}
                className="mt-3 rounded-xl border border-zinc-700 px-4 py-2 text-xs text-zinc-200"
              >
                Try again
              </button>
            </div>
          )}
        </div>)}
      </div>

      {/* Tablet Inline Master-Detail Pane (>= lg) */}
      {showMasterDetail && selectedRelease && (
        <aside
          aria-label={`Album details: ${selectedRelease.title}`}
          className="hidden lg:flex lg:min-h-0 lg:flex-col border-l border-zinc-800/70 bg-[#121418] overflow-hidden"
        >
          <AlbumDetailPane
            release={selectedRelease}
            token={token}
            baseUrl={baseUrl}
            engineKind={engineKind}
            getArtworkVersion={getArtworkVersion}
            preloadedTracks={
              isCoreMode ? coreTracksByRelease?.get(selectedRelease.id) : undefined
            }
            activeTrackPath={activeTrackPath}
            isPlaybackPlaying={isPlaybackPlaying}
            onClose={() => setSelectedRelease(null)}
            onPlayRelease={onPlayRelease}
            onQueueRelease={onQueueRelease}
            onPlayTrack={onPlayTrack}
            onPlayTrackInRelease={onPlayTrackInRelease}
            onQueueTrack={onQueueTrack}
            onTriggerToast={onTriggerToast}
            getLastCommandError={getLastCommandError}
            className="flex-1 min-h-0"
          />
        </aside>
      )}

      {/* Mobile / Narrow Viewport Album Detail Modal (< lg) */}
      {!isWideLayout && (
        <AlbumModal
          release={selectedRelease}
          token={token}
          baseUrl={baseUrl}
          engineKind={engineKind}
          getArtworkVersion={getArtworkVersion}
          preloadedTracks={
            selectedRelease && isCoreMode
              ? coreTracksByRelease?.get(selectedRelease.id)
              : undefined
          }
          activeTrackPath={activeTrackPath}
          isPlaybackPlaying={isPlaybackPlaying}
          onClose={() => setSelectedRelease(null)}
          onPlayRelease={onPlayRelease}
          onQueueRelease={onQueueRelease}
          onPlayTrack={onPlayTrack}
          onPlayTrackInRelease={onPlayTrackInRelease}
          onQueueTrack={onQueueTrack}
          onTriggerToast={onTriggerToast}
          getLastCommandError={getLastCommandError}
        />
      )}
    </div>
  );
};

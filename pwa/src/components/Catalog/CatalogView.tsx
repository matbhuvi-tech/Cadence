import React, { useState, useEffect, useMemo, useRef } from 'react';
import { Search, Disc3, RefreshCw } from 'lucide-react';
import type { DbRelease, DbTrack, EngineKind } from '../../types/remote';
import { fetchReleases, getArtworkUrl } from '../../services/api';
import { buildProfileCacheKey } from '../../services/serverProfiles';
import { FacetShelf } from './FacetShelf';
import {
  CatalogFacets,
  SortBy,
  filterAndSortReleases,
  getAvailableGenres,
  getAvailableLanguages,
} from './catalogFilters';
import { AlbumModal } from './AlbumModal';

const releaseCache = new Map<string, DbRelease[]>();

interface CatalogViewProps {
  token: string;
  baseUrl?: string;
  engineKind?: EngineKind;
  coreReleases?: DbRelease[];
  coreCatalogAvailable?: boolean;
  coreCatalogIncomplete?: boolean;
  coreCatalogLoading?: boolean;
  coreTracksByRelease?: Map<string, DbTrack[]>;
  onRefreshCoreCatalog?: () => Promise<void> | void;
  activeTrackPath?: string | null;
  isPlaybackPlaying?: boolean;
  onPlayRelease: (releaseId: string) => Promise<boolean> | boolean | void;
  onQueueRelease: (releaseId: string, playNext?: boolean) => Promise<boolean> | boolean | void;
  onPlayTrack: (filePath: string) => Promise<boolean> | boolean | void;
  onPlayTrackInRelease?: (releaseId: string, trackId: string) => Promise<boolean> | boolean | void;
  onQueueTrack: (filePath: string, playNext?: boolean) => Promise<boolean> | boolean | void;
  onTriggerToast?: (message: string, onUndo?: () => void) => void;
}

export const CatalogView: React.FC<CatalogViewProps> = ({
  token,
  baseUrl,
  engineKind,
  coreReleases,
  coreCatalogAvailable = true,
  coreCatalogIncomplete = false,
  coreCatalogLoading = false,
  coreTracksByRelease,
  onRefreshCoreCatalog,
  activeTrackPath = null,
  isPlaybackPlaying = false,
  onPlayRelease,
  onQueueRelease,
  onPlayTrack,
  onPlayTrackInRelease,
  onQueueTrack,
  onTriggerToast,
}) => {
  const isCoreMode = engineKind === 'core';
  const cacheKey = buildProfileCacheKey(baseUrl || '', token);
  const [releases, setReleases] = useState<DbRelease[]>(() =>
    isCoreMode ? coreReleases ?? [] : releaseCache.get(cacheKey) ?? []
  );
  const [loading, setLoading] = useState<boolean>(!isCoreMode);
  const catalogLoading = loading || (isCoreMode && coreCatalogLoading);
  const [searchQuery, setSearchQuery] = useState<string>('');
  const [facets, setFacets] = useState<CatalogFacets>({});
  const [sortBy, setSortBy] = useState<SortBy>('year_desc');
  const [isFilterShelfOpen, setIsFilterShelfOpen] = useState<boolean>(false);
  const [selectedRelease, setSelectedRelease] = useState<DbRelease | null>(null);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [loadedCount, setLoadedCount] = useState(0);
  const [visibleCount, setVisibleCount] = useState(100);
  const loadGeneration = useRef(0);

  const loadData = (force = false) => {
    if (isCoreMode) {
      if (force && onRefreshCoreCatalog) {
        setLoading(true);
        void Promise.resolve(onRefreshCoreCatalog()).finally(() => setLoading(false));
      }
      return;
    }
    const cached = releaseCache.get(cacheKey);
    if (!force && cached) {
      setReleases(cached);
      setLoading(false);
      return;
    }
    setLoading(true);
    setLoadError(null);
    const generation = ++loadGeneration.current;
    setLoadedCount(0);
    setReleases([]);
    const loadPages = async () => {
      const data: DbRelease[] = [];
      const pageSize = 200;
      for (;;) {
        if (generation !== loadGeneration.current) return;
        if (document.hidden) throw new Error('Catalog loading paused while the app was hidden');
        const page = await fetchReleases(token, pageSize, data.length, baseUrl);
        if (generation !== loadGeneration.current) return;
        data.push(...page);
        setLoadedCount(data.length);
        setReleases([...data]);
        if (page.length < pageSize) break;
      }
      if (generation === loadGeneration.current) {
        releaseCache.set(cacheKey, data);
        setReleases(data);
        setLoading(false);
      }
    };
    void loadPages().catch((err) => {
        if (generation !== loadGeneration.current) return;
        console.error('Failed to load catalog:', err);
        setLoadError(document.hidden ? 'Catalog loading paused. Refresh to continue.' : 'The catalog could not be loaded. Check the connection and try again.');
        setLoading(false);
      });
  };

  useEffect(() => {
    if (isCoreMode) {
      setReleases(coreReleases ?? []);
      setLoading(false);
      setLoadError(null);
    }
  }, [isCoreMode, coreReleases]);

  useEffect(() => {
    setSelectedRelease(null);
    if (!isCoreMode) {
      loadData();
    }
    return () => { loadGeneration.current++; };
  }, [cacheKey, isCoreMode]);

  const availableLanguages = useMemo(() => getAvailableLanguages(releases), [releases]);
  const availableGenres = useMemo(() => getAvailableGenres(releases), [releases]);
  const availableEras = useMemo(() => [...new Set(releases.map(r => r.releaseYear && r.releaseYear > 0 ? `${Math.floor(r.releaseYear / 10) * 10}s` : 'Unknown year'))].sort((a, b) => a.localeCompare(b)), [releases]);
  const availableComposers = useMemo(() => [...new Set(releases.flatMap(r => [r.composerName, ...(r.trackFacets || []).map(t => t.composer)].map(name => name?.trim()).filter((name): name is string => Boolean(name))) )].sort((a, b) => a.localeCompare(b)), [releases]);
  const availablePerformers = useMemo(() => [...new Set(releases.flatMap(r => (r.trackFacets || []).flatMap(t => (t.performer || '').split(/\s*(?:;|\s&\s|\s feat\.?\s|\s featuring\s)\s*/i).map(name => name.trim()).filter(Boolean))))].sort((a, b) => a.localeCompare(b)), [releases]);

  // Filter, search, and sort (matching desktop defaults: Year Newest First)
  const filteredReleases = useMemo(
    () => filterAndSortReleases(releases, searchQuery, facets, sortBy),
    [releases, searchQuery, facets, sortBy],
  );
  useEffect(() => { setVisibleCount(100); }, [searchQuery, facets, sortBy, releases]);

  return (
    <div className="flex min-h-0 flex-1 flex-col overflow-hidden bg-[#0D0E11]">
      {/* Search Input */}
      <div className="p-3 pb-1 shrink-0">
        <div className="relative flex items-center">
          <Search className="w-4 h-4 text-zinc-500 absolute left-3 pointer-events-none" />
          <input
            type="search"
            placeholder="Search albums or artists..."
            value={searchQuery}
            onChange={(e) => setSearchQuery(e.target.value)}
            className="w-full bg-zinc-900/90 border border-zinc-800 rounded-xl pl-9 pr-9 py-2 text-xs text-zinc-100 placeholder-zinc-500 focus:outline-none focus:border-[#D4AF37]/60"
          />
          <div className="absolute right-2 flex items-center gap-1">
            {searchQuery && (
              <button
                type="button"
                onClick={() => setSearchQuery('')}
                aria-label="Clear search"
                className="px-1 text-sm text-zinc-500 hover:text-zinc-300"
              >
                ×
              </button>
            )}
            <button
              type="button"
              onClick={() => loadData(true)}
              disabled={loading}
              aria-label="Refresh catalog"
              className="rounded-lg p-1.5 text-zinc-500 hover:text-zinc-200 disabled:opacity-50"
            >
              <RefreshCw className={`h-3.5 w-3.5 ${loading ? 'animate-spin' : ''}`} />
            </button>
          </div>
        </div>
      </div>

      {/* Favorites, Filter Shelf & Sort Controls */}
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

      {/* Album Grid */}
      <div className="min-h-0 flex-1 overflow-y-auto px-3 pb-28">
        {isCoreMode && !coreCatalogAvailable ? (
          <p role="status" className="py-20 text-center text-sm text-zinc-400">Connect to load the library.</p>
        ) : catalogLoading && releases.length === 0 ? (
          <div className="flex flex-col items-center justify-center py-24 text-zinc-500">
            <RefreshCw className="w-8 h-8 animate-spin text-[#D4AF37]" />
            <span role="status" className="text-xs mt-3">Loading catalog… {loadedCount > 0 && `${loadedCount} albums loaded`}</span>
          </div>
        ) : loadError && releases.length === 0 ? (
          <div className="flex flex-col items-center justify-center py-20 text-center px-4">
            <p role="alert" className="text-sm text-rose-300">{loadError}</p>
            <button type="button" onClick={() => loadData(true)} className="mt-3 rounded-xl border border-zinc-700 px-4 py-2 text-xs text-zinc-200 hover:bg-zinc-800">Try again</button>
          </div>
        ) : filteredReleases.length === 0 ? (
          <div className="flex flex-col items-center justify-center py-20 text-center px-4">
            <Disc3 className="w-12 h-12 text-zinc-700 stroke-[1.2] mb-2" />
            <p className="text-sm font-medium text-zinc-400">{catalogLoading ? 'Searching loaded albums…' : loadError || coreCatalogIncomplete ? 'Results may be incomplete' : releases.length === 0 ? 'This engine has no music yet' : 'No releases found'}</p>
            {!catalogLoading && !loadError && !coreCatalogIncomplete && <p className="text-xs text-zinc-600 mt-1">{releases.length === 0 ? 'Add music from Cadence Desktop.' : 'Try clearing your filters or search terms'}</p>}
          </div>
        ) : (
          <div className="grid grid-cols-2 sm:grid-cols-3 gap-3">
            {filteredReleases.slice(0, visibleCount).map((release) => {
              const artUrl = getArtworkUrl(release.id, token, baseUrl, engineKind);
              const versionCount = release.versions ? release.versions.length : 0;
              return (
                <button
                  type="button"
                  key={release.id}
                  onClick={() => setSelectedRelease(release)}
                  className="group flex flex-col text-left bg-zinc-900/40 border border-zinc-800/60 rounded-2xl overflow-hidden cursor-pointer hover:border-[#D4AF37]/40 active:scale-[0.98] transition-all"
                >
                  <div className="aspect-square w-full bg-zinc-900 relative overflow-hidden">
                    <img
                      src={artUrl}
                      alt={release.title}
                      loading="lazy"
                      className="w-full h-full object-cover transition-transform group-hover:scale-105 duration-300"
                      onError={(e) => {
                        (e.currentTarget as HTMLElement).style.display = 'none';
                      }}
                    />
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
            {visibleCount < filteredReleases.length && <button type="button" onClick={() => setVisibleCount(count => count + 100)} className="col-span-full min-h-12 rounded-xl border border-zinc-700 text-sm text-zinc-200">Show more albums ({filteredReleases.length - visibleCount} remaining)</button>}
          </div>
        )}
        {releases.length > 0 && catalogLoading && <p role="status" className="py-3 text-xs text-zinc-400">Loading more albums… {!isCoreMode && `${loadedCount} loaded`}</p>}
        {releases.length > 0 && loadError && <div className="py-3"><p role="alert" className="text-sm text-rose-300">{loadError} Results may be incomplete.</p><button type="button" onClick={() => loadData(true)} className="mt-3 rounded-xl border border-zinc-700 px-4 py-2 text-xs text-zinc-200">Try again</button></div>}
        {isCoreMode && coreCatalogIncomplete && !catalogLoading && <div className="py-3"><p role="alert" className="text-sm text-rose-300">The library could not be fully loaded. Results may be incomplete.</p><button type="button" onClick={() => loadData(true)} className="mt-3 rounded-xl border border-zinc-700 px-4 py-2 text-xs text-zinc-200">Try again</button></div>}
      </div>

      {/* Album Detail Modal */}
      <AlbumModal
        release={selectedRelease}
        token={token}
        baseUrl={baseUrl}
        engineKind={engineKind}
        preloadedTracks={selectedRelease && isCoreMode ? coreTracksByRelease?.get(selectedRelease.id) : undefined}
        activeTrackPath={activeTrackPath}
        isPlaybackPlaying={isPlaybackPlaying}
        onClose={() => setSelectedRelease(null)}
        onPlayRelease={onPlayRelease}
        onQueueRelease={onQueueRelease}
        onPlayTrack={onPlayTrack}
        onPlayTrackInRelease={onPlayTrackInRelease}
        onQueueTrack={onQueueTrack}
        onTriggerToast={onTriggerToast}
      />
    </div>
  );
};


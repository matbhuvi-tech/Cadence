import { useCallback, useEffect, useRef, useState } from 'react';
import type { DbRelease, EngineKind } from '../types/remote';
import { fetchReleases } from '../services/api';
import { buildProfileCacheKey } from '../services/serverProfiles';

const releaseCache = new Map<string, DbRelease[]>();
const RECENT_RELEASES_PREFIX = 'cadence_recent_releases:';
const MAX_RECENT_RELEASES = 12;

export interface SharedCatalogState {
  cacheKey: string;
  releases: DbRelease[];
  loading: boolean;
  loadError: string | null;
  loadedCount: number;
  catalogAvailable: boolean;
  catalogIncomplete: boolean;
  refresh: (force?: boolean) => void;
  recentReleaseIds: string[];
  recordOpenedRelease: (releaseId: string) => void;
}

interface UseCatalogDataOptions {
  enabled?: boolean;
  token: string;
  baseUrl?: string;
  engineKind?: EngineKind;
  coreReleases?: DbRelease[];
  coreCatalogAvailable?: boolean;
  coreCatalogIncomplete?: boolean;
  coreCatalogLoading?: boolean;
  onRefreshCoreCatalog?: () => Promise<void> | void;
}

function readRecentReleaseIds(cacheKey: string): string[] {
  if (typeof localStorage === 'undefined') return [];
  try {
    const raw = localStorage.getItem(`${RECENT_RELEASES_PREFIX}${cacheKey}`);
    if (!raw) return [];
    const parsed = JSON.parse(raw);
    if (!Array.isArray(parsed)) return [];
    return parsed
      .filter((id): id is string => typeof id === 'string' && id.trim().length > 0)
      .slice(0, MAX_RECENT_RELEASES);
  } catch {
    return [];
  }
}

function writeRecentReleaseIds(cacheKey: string, ids: string[]): void {
  if (typeof localStorage === 'undefined') return;
  try {
    localStorage.setItem(`${RECENT_RELEASES_PREFIX}${cacheKey}`, JSON.stringify(ids));
  } catch {
    // storage quota errors are non-fatal
  }
}

export function useCatalogData({
  enabled = true,
  token,
  baseUrl,
  engineKind,
  coreReleases,
  coreCatalogAvailable = true,
  coreCatalogIncomplete = false,
  coreCatalogLoading = false,
  onRefreshCoreCatalog,
}: UseCatalogDataOptions): SharedCatalogState {
  const isCoreMode = engineKind === 'core';
  const cacheKey = buildProfileCacheKey(baseUrl || '', token);

  const [releases, setReleases] = useState<DbRelease[]>(() =>
    !enabled ? [] : isCoreMode ? coreReleases ?? [] : releaseCache.get(cacheKey) ?? []
  );
  const [loading, setLoading] = useState<boolean>(enabled && !isCoreMode);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [loadedCount, setLoadedCount] = useState<number>(0);
  const [recentReleaseIds, setRecentReleaseIds] = useState<string[]>(() =>
    readRecentReleaseIds(cacheKey)
  );
  const loadGeneration = useRef(0);
  const onRefreshCoreCatalogRef = useRef(onRefreshCoreCatalog);

  useEffect(() => {
    onRefreshCoreCatalogRef.current = onRefreshCoreCatalog;
  }, [onRefreshCoreCatalog]);

  const refresh = useCallback(
    (force = false) => {
      if (isCoreMode) {
        if (force && onRefreshCoreCatalogRef.current) {
          setLoading(true);
          void Promise.resolve(onRefreshCoreCatalogRef.current()).finally(() => setLoading(false));
        }
        return;
      }

      const cached = releaseCache.get(cacheKey);
      if (!force && cached) {
        setReleases(cached);
        setLoadedCount(cached.length);
        setLoading(false);
        setLoadError(null);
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
          if (typeof document !== 'undefined' && document.hidden) {
            throw new Error('Catalog loading paused while the app was hidden');
          }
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
        setLoadError(
          typeof document !== 'undefined' && document.hidden
            ? 'Catalog loading paused. Refresh to continue.'
            : 'The catalog could not be loaded. Check the connection and try again.'
        );
        setLoading(false);
      });
    },
    [baseUrl, cacheKey, isCoreMode, token]
  );

  useEffect(() => {
    if (!enabled) return;
    if (isCoreMode) {
      setReleases(coreReleases ?? []);
      setLoadedCount((coreReleases ?? []).length);
      setLoading(false);
      setLoadError(null);
    }
  }, [enabled, isCoreMode, coreReleases]);

  useEffect(() => {
    if (!enabled) return;
    setRecentReleaseIds(readRecentReleaseIds(cacheKey));
  }, [enabled, cacheKey]);

  useEffect(() => {
    if (!enabled) return;
    if (!isCoreMode) {
      refresh(false);
    }
    return () => {
      loadGeneration.current++;
    };
  }, [enabled, cacheKey, isCoreMode, refresh]);

  const recordOpenedRelease = useCallback(
    (releaseId: string) => {
      const trimmed = releaseId.trim();
      if (!trimmed) return;
      setRecentReleaseIds((prev) => {
        const next = [trimmed, ...prev.filter((id) => id !== trimmed)].slice(0, MAX_RECENT_RELEASES);
        writeRecentReleaseIds(cacheKey, next);
        return next;
      });
    },
    [cacheKey]
  );

  return {
    cacheKey,
    releases,
    loading: loading || (isCoreMode && coreCatalogLoading),
    loadError,
    loadedCount,
    catalogAvailable: isCoreMode ? coreCatalogAvailable : true,
    catalogIncomplete: isCoreMode ? coreCatalogIncomplete : Boolean(loadError),
    refresh,
    recentReleaseIds,
    recordOpenedRelease,
  };
}

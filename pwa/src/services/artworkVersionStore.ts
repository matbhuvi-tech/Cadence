import type { CoreArtworkChangesPage } from './coreRemoteClient';

const STORAGE_KEY_PREFIX = 'cadence_artwork_sync:';
const MAX_RELEASE_VERSIONS = 500;

export interface ArtworkSyncState {
  databaseId: string | null;
  offset: number;
  resetVersion: number;
  releaseVersions: Record<string, number>;
}

export const EMPTY_ARTWORK_SYNC_STATE: ArtworkSyncState = {
  databaseId: null,
  offset: 0,
  resetVersion: 0,
  releaseVersions: {},
};

function buildStorageKey(engineId: string, libraryId: string): string {
  return `${STORAGE_KEY_PREFIX}${engineId}:${libraryId}`;
}

function stripCoreReleasePrefix(id: string): string {
  return id.replace(/^core_rel_/, '');
}

export function loadArtworkSyncState(engineId: string, libraryId: string): ArtworkSyncState {
  if (!engineId || !libraryId || typeof localStorage === 'undefined') {
    return { ...EMPTY_ARTWORK_SYNC_STATE, releaseVersions: {} };
  }
  try {
    const raw = localStorage.getItem(buildStorageKey(engineId, libraryId));
    if (!raw) return { ...EMPTY_ARTWORK_SYNC_STATE, releaseVersions: {} };
    const parsed = JSON.parse(raw) as Partial<ArtworkSyncState>;
    const databaseId =
      typeof parsed.databaseId === 'string' && parsed.databaseId.trim()
        ? parsed.databaseId
        : null;
    const offset =
      typeof parsed.offset === 'number' && Number.isSafeInteger(parsed.offset) && parsed.offset >= 0
        ? parsed.offset
        : 0;
    const resetVersion =
      typeof parsed.resetVersion === 'number' &&
      Number.isSafeInteger(parsed.resetVersion) &&
      parsed.resetVersion >= 0
        ? parsed.resetVersion
        : 0;
    const releaseVersions: Record<string, number> = {};
    if (parsed.releaseVersions && typeof parsed.releaseVersions === 'object' && !Array.isArray(parsed.releaseVersions)) {
      for (const [k, v] of Object.entries(parsed.releaseVersions)) {
        if (typeof v === 'number' && Number.isSafeInteger(v) && v >= 0) {
          releaseVersions[k] = v;
        }
      }
    }
    return { databaseId, offset, resetVersion, releaseVersions };
  } catch {
    return { ...EMPTY_ARTWORK_SYNC_STATE, releaseVersions: {} };
  }
}

export function saveArtworkSyncState(
  engineId: string,
  libraryId: string,
  state: ArtworkSyncState
): void {
  if (!engineId || !libraryId || typeof localStorage === 'undefined') return;
  try {
    localStorage.setItem(buildStorageKey(engineId, libraryId), JSON.stringify(state));
  } catch {
    // Non-fatal: storage may be disabled or full
  }
}

export function applyArtworkChangesPage(
  state: ArtworkSyncState,
  page: CoreArtworkChangesPage
): { state: ArtworkSyncState; changed: boolean } {
  // Initial sync: adopt the engine's current high-water mark so any previously
  // cached WebView images are invalidated if the database already recorded changes.
  if (state.databaseId === null) {
    return {
      state: {
        databaseId: page.databaseId,
        offset: page.highWater,
        resetVersion: page.highWater,
        releaseVersions: {},
      },
      changed: page.highWater > 0 || state.databaseId !== page.databaseId,
    };
  }

  // Gap or database identity change: force all cached URLs to advance version.
  if (page.gap || state.databaseId !== page.databaseId) {
    const nextReset = Math.max(state.resetVersion + 1, page.highWater);
    return {
      state: {
        databaseId: page.databaseId,
        offset: page.highWater,
        resetVersion: nextReset,
        releaseVersions: {},
      },
      changed: true,
    };
  }

  // Normal incremental page.
  const releaseVersions: Record<string, number> = { ...state.releaseVersions };
  let nextOffset = state.offset;
  let resetVersion = state.resetVersion;
  let changed = false;

  if (page.changes.length === 0) {
    nextOffset = Math.max(nextOffset, page.highWater);
    return {
      state: {
        databaseId: state.databaseId,
        offset: nextOffset,
        resetVersion,
        releaseVersions,
      },
      changed: false,
    };
  }

  for (const c of page.changes) {
    if (c.offset > nextOffset) {
      nextOffset = c.offset;
    }
    if (c.kind === 'release' || c.kind === 'track') {
      const cleanId = stripCoreReleasePrefix(c.id);
      releaseVersions[cleanId] = c.offset;
      changed = true;
    }
  }

  const keys = Object.keys(releaseVersions);
  if (keys.length > MAX_RELEASE_VERSIONS) {
    const sorted = keys
      .map((k) => [k, releaseVersions[k]] as const)
      .sort((a, b) => a[1] - b[1]);
    const dropCount = sorted.length - MAX_RELEASE_VERSIONS;
    let maxDroppedOffset = 0;
    for (let i = 0; i < dropCount; i++) {
      const [key, off] = sorted[i];
      if (off > maxDroppedOffset) {
        maxDroppedOffset = off;
      }
      delete releaseVersions[key];
    }
    resetVersion = Math.max(resetVersion, maxDroppedOffset);
  }

  return {
    state: {
      databaseId: state.databaseId,
      offset: nextOffset,
      resetVersion,
      releaseVersions,
    },
    changed,
  };
}

export function resolveArtworkVersion(
  state: ArtworkSyncState | null | undefined,
  releaseId: string
): number | undefined {
  if (!state) return undefined;
  const cleanId = stripCoreReleasePrefix(releaseId);
  const specific = state.releaseVersions[cleanId];
  if (specific !== undefined) {
    return specific;
  }
  return state.resetVersion > 0 ? state.resetVersion : undefined;
}

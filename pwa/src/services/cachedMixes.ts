import type { CoreCatalogTrack } from './coreRemoteClient';

export type CachedMixTrack = {
  id: string;
  title: string;
  album?: string;
  seconds?: number | null;
  reasons: string[];
};

export type CachedMix = {
  id: string;
  libraryId: string;
  label: string;
  savedAt: string;
  asOf: string;
  knownSeconds: number;
  targetSeconds?: number;
  tracks: CachedMixTrack[];
};

export type CachedMixValidation = {
  validTracks: CachedMixTrack[];
  staleTracks: CachedMixTrack[];
  alreadyQueuedIds: string[];
  appendableTracks: CachedMixTrack[];
};

const STORAGE_KEY = 'cadence_cached_mixes_v1';
const MAX_CACHED_MIXES_PER_LIBRARY = 12;

function readAll(): CachedMix[] {
  try {
    const raw = window.localStorage.getItem(STORAGE_KEY);
    if (!raw) return [];
    const parsed = JSON.parse(raw);
    if (!Array.isArray(parsed)) return [];
    return parsed.filter(
      (item): item is CachedMix =>
        Boolean(item) &&
        typeof item === 'object' &&
        typeof item.id === 'string' &&
        typeof item.libraryId === 'string' &&
        typeof item.label === 'string' &&
        Array.isArray(item.tracks)
    );
  } catch {
    return [];
  }
}

function writeAll(mixes: CachedMix[]): void {
  try {
    window.localStorage.setItem(STORAGE_KEY, JSON.stringify(mixes));
  } catch {
    // Ignore storage quota or private browsing errors.
  }
}

export function loadCachedMixes(libraryId: string): CachedMix[] {
  return readAll().filter((m) => m.libraryId === libraryId);
}

export function saveCachedMix(mix: Omit<CachedMix, 'id' | 'savedAt'>): CachedMix {
  const all = readAll();
  const entry: CachedMix = {
    ...mix,
    id: `mix_${Date.now().toString(36)}_${Math.random().toString(36).slice(2, 7)}`,
    savedAt: new Date().toISOString(),
  };
  const sameLib = all.filter(
    (m) =>
      m.libraryId === mix.libraryId &&
      !(m.label === mix.label && m.tracks.map((t) => t.id).join(',') === mix.tracks.map((t) => t.id).join(','))
  );
  const otherLibs = all.filter((m) => m.libraryId !== mix.libraryId);
  const nextSameLib = [entry, ...sameLib].slice(0, MAX_CACHED_MIXES_PER_LIBRARY);
  writeAll([...nextSameLib, ...otherLibs]);
  return entry;
}

export function deleteCachedMix(libraryId: string, mixId: string): CachedMix[] {
  const all = readAll().filter((m) => !(m.libraryId === libraryId && m.id === mixId));
  writeAll(all);
  return all.filter((m) => m.libraryId === libraryId);
}

export function validateCachedMix(
  mix: Pick<CachedMix, 'tracks'>,
  catalogTracks: Pick<CoreCatalogTrack, 'id' | 'title'>[],
  queuedTrackIds: string[] = []
): CachedMixValidation {
  const catalogById = new Map(catalogTracks.map((t) => [t.id, t]));
  const queued = new Set(queuedTrackIds);
  const validTracks: CachedMixTrack[] = [];
  const staleTracks: CachedMixTrack[] = [];
  const alreadyQueuedIds: string[] = [];
  const appendableTracks: CachedMixTrack[] = [];

  for (const track of mix.tracks) {
    const live = catalogById.get(track.id);
    if (!live || live.title !== track.title) {
      staleTracks.push(track);
      continue;
    }
    validTracks.push(track);
    if (queued.has(track.id)) {
      alreadyQueuedIds.push(track.id);
    } else {
      appendableTracks.push(track);
    }
  }

  return { validTracks, staleTracks, alreadyQueuedIds, appendableTracks };
}

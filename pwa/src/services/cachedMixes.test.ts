import { beforeEach, describe, expect, it } from 'vitest';
import {
  deleteCachedMix,
  loadCachedMixes,
  saveCachedMix,
  validateCachedMix,
} from './cachedMixes';

describe('cachedMixes', () => {
  beforeEach(() => {
    window.localStorage.clear();
  });

  it('persists, deduplicates, and caps mixes per library', () => {
    for (let i = 0; i < 15; i++) {
      saveCachedMix({
        libraryId: 'lib-1',
        label: `Mix ${i}`,
        asOf: '2026-12-15',
        knownSeconds: 3600,
        tracks: [{ id: `t-${i}`, title: `Track ${i}`, reasons: ['Match'] }],
      });
    }
    const loaded = loadCachedMixes('lib-1');
    expect(loaded).toHaveLength(12);
    expect(loaded[0].label).toBe('Mix 14');

    const afterDelete = deleteCachedMix('lib-1', loaded[0].id);
    expect(afterDelete).toHaveLength(11);
  });

  it('validates cached mixes against live NAS catalog and flags stale tracks', () => {
    const result = validateCachedMix(
      {
        tracks: [
          { id: 't1', title: 'Song One', reasons: ['Favourite'] },
          { id: 't2', title: 'Song Two', reasons: ['Same decade'] },
          { id: 't3', title: 'Deleted Song', reasons: ['Shared composer'] },
        ],
      },
      [
        { id: 't1', title: 'Song One' },
        { id: 't2', title: 'Song Two' },
      ],
      ['t1']
    );

    expect(result.validTracks.map((t) => t.id)).toEqual(['t1', 't2']);
    expect(result.staleTracks.map((t) => t.id)).toEqual(['t3']);
    expect(result.alreadyQueuedIds).toEqual(['t1']);
    expect(result.appendableTracks.map((t) => t.id)).toEqual(['t2']);
  });
});

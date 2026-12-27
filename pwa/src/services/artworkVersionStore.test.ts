import { describe, expect, it } from 'vitest';
import {
  EMPTY_ARTWORK_SYNC_STATE,
  applyArtworkChangesPage,
  resolveArtworkVersion,
} from './artworkVersionStore';
import { getArtworkUrl } from './api';
import { projectCoreCatalogToReleases } from './coreRemoteClient';

describe('artworkVersionStore', () => {
  it('sets resetVersion to highWater on initial sync and resolves that version', () => {
    const res = applyArtworkChangesPage(EMPTY_ARTWORK_SYNC_STATE, {
      databaseId: 'db_1',
      lowWater: 1,
      highWater: 42,
      gap: false,
      changes: [],
    });

    expect(res.changed).toBe(true);
    expect(res.state).toEqual({
      databaseId: 'db_1',
      offset: 42,
      resetVersion: 42,
      releaseVersions: {},
    });
    expect(resolveArtworkVersion(res.state, 'rel_abc')).toBe(42);
    expect(resolveArtworkVersion(res.state, 'core_rel_abc')).toBe(42);
  });

  it('updates only changed releases on incremental artwork.changes pages', () => {
    const base = {
      databaseId: 'db_1',
      offset: 10,
      resetVersion: 10,
      releaseVersions: {},
    };

    const res = applyArtworkChangesPage(base, {
      databaseId: 'db_1',
      lowWater: 1,
      highWater: 12,
      gap: false,
      changes: [
        { offset: 11, kind: 'release', id: 'core_rel_one' },
        { offset: 12, kind: 'artist', id: 'art_1' },
      ],
    });

    expect(res.changed).toBe(true);
    expect(res.state.offset).toBe(12);
    expect(resolveArtworkVersion(res.state, 'one')).toBe(11);
    expect(resolveArtworkVersion(res.state, 'core_rel_one')).toBe(11);
    expect(resolveArtworkVersion(res.state, 'two')).toBe(10);
  });

  it('bumps resetVersion and clears releaseVersions on gap or databaseId change', () => {
    const base = {
      databaseId: 'db_1',
      offset: 25,
      resetVersion: 20,
      releaseVersions: { rel_a: 25 },
    };

    const onGap = applyArtworkChangesPage(base, {
      databaseId: 'db_1',
      lowWater: 50,
      highWater: 60,
      gap: true,
      changes: [],
    });
    expect(onGap.changed).toBe(true);
    expect(onGap.state.resetVersion).toBe(60);
    expect(onGap.state.releaseVersions).toEqual({});
    expect(resolveArtworkVersion(onGap.state, 'rel_a')).toBe(60);

    const onNewDb = applyArtworkChangesPage(base, {
      databaseId: 'db_2',
      lowWater: 1,
      highWater: 3,
      gap: false,
      changes: [],
    });
    expect(onNewDb.changed).toBe(true);
    expect(onNewDb.state.databaseId).toBe('db_2');
    expect(onNewDb.state.resetVersion).toBe(21);
    expect(onNewDb.state.releaseVersions).toEqual({});
  });

  it('caps releaseVersions at 500 entries and bumps resetVersion for dropped entries', () => {
    const releaseVersions: Record<string, number> = {};
    for (let i = 1; i <= 500; i++) {
      releaseVersions[`rel_${i}`] = i;
    }
    const base = {
      databaseId: 'db_1',
      offset: 500,
      resetVersion: 0,
      releaseVersions,
    };

    const res = applyArtworkChangesPage(base, {
      databaseId: 'db_1',
      lowWater: 1,
      highWater: 502,
      gap: false,
      changes: [
        { offset: 501, kind: 'release', id: 'rel_501' },
        { offset: 502, kind: 'release', id: 'rel_502' },
      ],
    });

    expect(Object.keys(res.state.releaseVersions)).toHaveLength(500);
    expect(res.state.releaseVersions.rel_1).toBeUndefined();
    expect(res.state.releaseVersions.rel_2).toBeUndefined();
    expect(res.state.releaseVersions.rel_502).toBe(502);
    expect(res.state.resetVersion).toBe(2);
    expect(resolveArtworkVersion(res.state, 'rel_1')).toBe(2);
  });
});

describe('getArtworkUrl versioning', () => {
  it('appends v= in Core mode with and without token while preserving unversioned URLs', () => {
    expect(getArtworkUrl('core_rel_abc', 'tok99', 'https://nas:4040', 'core')).toBe(
      'https://nas:4040/v1/artwork/abc?token=tok99'
    );
    expect(getArtworkUrl('core_rel_abc', '', 'https://nas:4040', 'core')).toBe(
      'https://nas:4040/v1/artwork/abc'
    );
    expect(getArtworkUrl('core_rel_abc', 'tok99', 'https://nas:4040', 'core', 17)).toBe(
      'https://nas:4040/v1/artwork/abc?token=tok99&v=17'
    );
    expect(getArtworkUrl('core_rel_abc', '', 'https://nas:4040', 'core', '17')).toBe(
      'https://nas:4040/v1/artwork/abc?v=17'
    );
  });
});

describe('projectCoreCatalogToReleases hasCoverArt', () => {
  it('sets hasCoverArt to true, false, or undefined per release', () => {
    const projected = projectCoreCatalogToReleases([
      { id: 't1', title: 'A', artist: 'X', album: 'WithArt', durationSeconds: 10, releaseId: 'r1', hasCoverArt: false },
      { id: 't2', title: 'B', artist: 'X', album: 'WithArt', durationSeconds: 10, releaseId: 'r1', hasCoverArt: true },
      { id: 't3', title: 'C', artist: 'X', album: 'NoArt', durationSeconds: 10, releaseId: 'r2', hasCoverArt: false },
      { id: 't4', title: 'D', artist: 'X', album: 'Unknown', durationSeconds: 10, releaseId: 'r3' },
    ]);

    const byId = new Map(projected.releases.map((r) => [r.id, r]));
    expect(byId.get('r1')?.hasCoverArt).toBe(true);
    expect(byId.get('r2')?.hasCoverArt).toBe(false);
    expect(byId.get('r3')?.hasCoverArt).toBeUndefined();
  });
});

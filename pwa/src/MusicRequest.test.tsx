import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { MusicRequest } from './MusicRequest';
import { saveCachedMix } from './services/cachedMixes';
import type { CoreSnapshot } from './services/coreRemoteClient';

function makeSnapshot(overrides?: Partial<CoreSnapshot>): CoreSnapshot {
  return {
    protocolVersion: 1,
    engineId: 'nas-1',
    libraryId: 'lib-tamil',
    revision: 7,
    ready: true,
    output: { id: 'upnp-1', label: 'RS130', kind: 'upnp', available: true },
    playback: {
      activity: 'playing',
      positionSeconds: 42,
      durationSeconds: 240,
      owner: 'core',
      takeoverRequired: false,
    },
    queue: {
      currentEntryId: 'e0',
      repeat: 'off',
      shuffle: false,
      entries: [{ entryId: 'e0', trackId: 't0' }],
    },
    catalog: {
      revision: 3,
      totalTracks: 3,
      nextCursor: null,
      tracks: [
        { id: 't0', title: 'Current Track', artist: 'SPB', album: 'Film 0', durationSeconds: 240, trackNumber: 1, discNumber: 1 },
        { id: 't1', title: 'Song One', artist: 'SPB', album: 'Film 1', durationSeconds: 1800, trackNumber: 1, discNumber: 1 },
        { id: 't2', title: 'Song Two', artist: 'Janaki', album: 'Film 2', durationSeconds: 1800, trackNumber: 2, discNumber: 1 },
      ],
    },
    ...overrides,
  } as CoreSnapshot;
}

describe('MusicRequest Phase 4 session delivery', () => {
  beforeEach(() => {
    window.localStorage.clear();
    // jsdom HTMLDialogElement polyfill
    HTMLDialogElement.prototype.showModal = vi.fn(function (this: HTMLDialogElement) {
      this.setAttribute('open', '');
    });
    HTMLDialogElement.prototype.close = vi.fn(function (this: HTMLDialogElement) {
      this.removeAttribute('open');
    });
  });

  afterEach(() => {
    vi.restoreAllMocks();
  });

  it('allows reusing a cached mix directly on NAS when Windows is offline and flags stale tracks', async () => {
    saveCachedMix({
      libraryId: 'lib-tamil',
      label: '60-min Ilaiyaraaja mix',
      asOf: '2026-12-15',
      knownSeconds: 3600,
      targetSeconds: 3600,
      tracks: [
        { id: 't1', title: 'Song One', album: 'Film 1', seconds: 1800, reasons: ['Explicit favourite'] },
        { id: 't2', title: 'Song Two', album: 'Film 2', seconds: 1800, reasons: ['Same decade (1985)'] },
        { id: 'stale-9', title: 'Deleted Song', album: 'Old Album', seconds: 240, reasons: ['Shared composer'] },
      ],
    });

    const submitSession = vi.fn().mockResolvedValue({
      ok: true,
      mode: 'append',
      submittedCount: 2,
      staleTrackIds: [],
      duplicateTrackIds: [],
      commandId: 'sess_1',
    });

    render(<MusicRequest snapshot={makeSnapshot()} submitSession={submitSession} />);

    fireEvent.click(screen.getByRole('button', { name: /Ask for music/i }));
    // Windows is NOT paired; open Saved mixes directly
    fireEvent.click(screen.getByText(/Saved mixes \(1\)/i));
    fireEvent.click(screen.getByText(/60-min Ilaiyaraaja mix/i));

    // Stale track is reported clearly
    expect(screen.getByRole('alert').textContent).toContain('1 stale track(s) removed from NAS: Deleted Song');

    // Default action is Add 2 to queue (only valid tracks)
    fireEvent.click(screen.getByRole('button', { name: 'Add 2 to queue' }));
    await waitFor(() => {
      expect(submitSession).toHaveBeenCalledTimes(1);
    });
    expect(submitSession).toHaveBeenCalledWith(
      expect.objectContaining({ revision: 7 }),
      ['t1', 't2'],
      expect.objectContaining({ mode: 'append', commandId: expect.any(String) })
    );
  });

  it('requires explicit confirmation for Replace queue and reuses commandId on retry after failure', async () => {
    saveCachedMix({
      libraryId: 'lib-tamil',
      label: 'Evening 60m',
      asOf: '2026-12-15',
      knownSeconds: 3600,
      tracks: [
        { id: 't1', title: 'Song One', album: 'Film 1', seconds: 1800, reasons: ['Match'] },
        { id: 't2', title: 'Song Two', album: 'Film 2', seconds: 1800, reasons: ['Match'] },
      ],
    });

    const submitSession = vi
      .fn()
      .mockResolvedValueOnce({
        ok: false,
        mode: 'replace',
        submittedCount: 0,
        staleTrackIds: [],
        duplicateTrackIds: [],
        commandId: 'x',
        error: 'Connection lost. Existing playback preserved.',
      })
      .mockResolvedValueOnce({
        ok: true,
        mode: 'replace',
        submittedCount: 2,
        staleTrackIds: [],
        duplicateTrackIds: [],
        commandId: 'x',
      });

    render(<MusicRequest snapshot={makeSnapshot()} submitSession={submitSession} />);

    fireEvent.click(screen.getByRole('button', { name: /Ask for music/i }));
    fireEvent.click(screen.getByText(/Saved mixes \(1\)/i));
    fireEvent.click(screen.getByText(/Evening 60m/i));

    // First click on Replace queue does NOT submit immediately — asks for explicit confirmation
    fireEvent.click(screen.getByRole('button', { name: 'Replace queue' }));
    expect(submitSession).not.toHaveBeenCalled();

    // Confirm replace — first attempt fails transiently
    fireEvent.click(screen.getByRole('button', { name: 'Confirm replace' }));
    await waitFor(() => expect(submitSession).toHaveBeenCalledTimes(1));
    const firstCmdId = submitSession.mock.calls[0][2].commandId;

    // Retry confirm replace — must send the EXACT same commandId so NAS deduplicates idempotently
    fireEvent.click(screen.getByRole('button', { name: 'Confirm replace' }));
    await waitFor(() => expect(submitSession).toHaveBeenCalledTimes(2));
    expect(submitSession.mock.calls[1][2].commandId).toBe(firstCmdId);
    expect(submitSession.mock.calls[1][2].mode).toBe('replace');
  });
});

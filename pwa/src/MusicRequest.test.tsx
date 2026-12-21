import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { MusicRequest, shouldAutoExecutePreview, type Preview } from './MusicRequest';
import { saveCachedMix } from './services/cachedMixes';
import type { CoreSnapshot } from './services/coreRemoteClient';

const mockVoiceState = vi.hoisted(() => ({
  onAudioReady: null as null | ((pcm: ArrayBuffer, signal: AbortSignal) => Promise<void>),
}));

vi.mock('./hooks/useHoldToTalkVoice', () => ({
  useHoldToTalkVoice: ({
    onAudioReady,
  }: {
    onAudioReady: (pcm: ArrayBuffer, signal: AbortSignal) => Promise<void>;
  }) => {
    mockVoiceState.onAudioReady = onAudioReady;
    return {
      mode: 'latched',
      isRecording: true,
      isBusy: true,
      onMicPointerDown: vi.fn(),
      onMicPointerUp: vi.fn(),
      startLatched: vi.fn(),
      finishRecording: () => {
        if (mockVoiceState.onAudioReady) {
          void mockVoiceState.onAudioReady(new ArrayBuffer(64), new AbortController().signal);
        }
      },
      cancel: vi.fn(),
    };
  },
}));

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

describe('MusicRequest 2-state Ask Cadence UX & offline mixes', () => {
  beforeEach(() => {
    window.localStorage.clear();
    mockVoiceState.onAudioReady = null;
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

    fireEvent.click(screen.getByRole('button', { name: /Ask Cadence/i }));
    fireEvent.click(screen.getByText(/Saved mixes \(1\)/i));
    fireEvent.click(screen.getByText(/60-min Ilaiyaraaja mix/i));

    expect(screen.getByRole('alert').textContent).toContain('1 stale track(s) removed from NAS: Deleted Song');

    fireEvent.click(screen.getByRole('button', { name: 'Add 2 to queue' }));
    await waitFor(() => expect(submitSession).toHaveBeenCalledTimes(1));
    expect(submitSession).toHaveBeenCalledWith(
      expect.objectContaining({ revision: 7 }),
      ['t1', 't2'],
      expect.objectContaining({ mode: 'append', commandId: expect.any(String) }),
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

    fireEvent.click(screen.getByRole('button', { name: /Ask Cadence/i }));
    fireEvent.click(screen.getByText(/Saved mixes \(1\)/i));
    fireEvent.click(screen.getByText(/Evening 60m/i));

    fireEvent.click(screen.getByRole('button', { name: 'Replace queue' }));
    expect(submitSession).not.toHaveBeenCalled();

    fireEvent.click(screen.getByRole('button', { name: 'Confirm replace' }));
    await waitFor(() => expect(submitSession).toHaveBeenCalledTimes(1));
    const firstCmdId = submitSession.mock.calls[0][2].commandId;

    fireEvent.click(screen.getByRole('button', { name: 'Confirm replace' }));
    await waitFor(() => expect(submitSession).toHaveBeenCalledTimes(2));
    expect(submitSession.mock.calls[1][2].commandId).toBe(firstCmdId);
    expect(submitSession.mock.calls[1][2].mode).toBe('replace');
  });

  it('prompts to open Settings when no Recommendation IP is saved', () => {
    const onOpenSettings = vi.fn();
    render(<MusicRequest snapshot={makeSnapshot()} onOpenSettings={onOpenSettings} />);

    fireEvent.click(screen.getByRole('button', { name: /Ask Cadence/i }));

    expect(screen.getByText(/Set your Recommendation Engine IP address in Settings/i)).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Open Settings' }));
    expect(onOpenSettings).toHaveBeenCalledTimes(1);
  });

  it('launches clean 2-state Listening without Settings, Change IP, lib hash, or Auto dropdown', async () => {
    window.localStorage.setItem('cadence.recommendation.host.v1', 'https://192.168.1.50:8443');
    const fetchSpy = vi.spyOn(globalThis, 'fetch').mockResolvedValue(
      new Response(JSON.stringify({ library: 'lib-tamil', voice: true }), {
        status: 200,
        headers: { 'Content-Type': 'application/json' },
      }),
    );

    render(<MusicRequest snapshot={makeSnapshot()} onOpenSettings={vi.fn()} />);
    fireEvent.click(screen.getByRole('button', { name: /Ask Cadence/i }));

    await waitFor(() => expect(screen.getByText('Listening...')).toBeInTheDocument());
    expect(screen.queryByRole('button', { name: /Settings/i })).not.toBeInTheDocument();
    expect(screen.queryByText(/Change IP/i)).not.toBeInTheDocument();
    expect(screen.queryByText(/Mixed speech/i)).not.toBeInTheDocument();
    expect(screen.queryByText('lib-tamil')).not.toBeInTheDocument();
    const headers = (fetchSpy.mock.calls[0]?.[1]?.headers ?? {}) as Record<string, string>;
    expect(headers.Authorization).toBeUndefined();
  });

  it('auto-executes direct_track, replaces search filter, and wires Undo + Not this? toast', async () => {
    window.localStorage.setItem('cadence.recommendation.host.v1', 'https://192.168.1.50:8443');
    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
      const url = String(input);
      if (url.endsWith('/v1/pair')) {
        return new Response(JSON.stringify({ library: 'lib-tamil', voice: true }), {
          status: 200,
          headers: { 'Content-Type': 'application/json' },
        });
      }
      if (url.endsWith('/v1/transcribe')) {
        return new Response(JSON.stringify({ transcript: 'Play Song One from Film 1' }), {
          status: 200,
          headers: { 'Content-Type': 'application/json' },
        });
      }
      return new Response(
        JSON.stringify({
          library: 'lib-tamil',
          as_of: '2026-12-21',
          action: 'play_now',
          parse_kind: 'song_from_film',
          resolution_mode: 'direct_track',
          confidence_tier: 'high',
          confidence_score: 0.95,
          interpretation: { mode: 'search', title: 'Song One', film: 'Film 1' },
          results: [{ id: 't1', title: 'Song One', album: 'Film 1', seconds: 1800, edition_badge: 'DSD64', reasons: ['title: Song One'] }],
          alternatives: [],
        }),
        { status: 200, headers: { 'Content-Type': 'application/json' } },
      );
    });

    const submitSession = vi.fn().mockResolvedValue({
      ok: true,
      mode: 'play_now',
      submittedCount: 1,
      staleTrackIds: [],
      duplicateTrackIds: [],
      commandId: 'play_1',
    });
    const onTriggerToast = vi.fn();
    const onApplySearchFilter = vi.fn();

    render(
      <MusicRequest
        snapshot={makeSnapshot()}
        submitSession={submitSession}
        onApplySearchFilter={onApplySearchFilter}
        onTriggerToast={onTriggerToast}
      />,
    );

    fireEvent.click(screen.getByRole('button', { name: /Ask Cadence/i }));
    fireEvent.click(await screen.findByRole('button', { name: 'Tap to finish' }));

    await waitFor(() => expect(submitSession).toHaveBeenCalledTimes(1));
    expect(onApplySearchFilter).toHaveBeenCalledWith(
      expect.objectContaining({
        query: 'Play Song One from Film 1',
        sortBy: 'year_desc',
        trackIds: ['t1'],
      }),
    );
    expect(onTriggerToast).toHaveBeenCalledTimes(1);
    expect(onTriggerToast.mock.calls[0][0]).toContain('Playing Song One');
    onTriggerToast.mock.calls[0][1]();
    await waitFor(() => expect(submitSession).toHaveBeenCalledTimes(2));
    expect(submitSession.mock.calls[1][1]).toEqual(['t0']);
  });

  it('sends X-Language: en and populates search bar on empty results or query parse errors', async () => {
    window.localStorage.setItem('cadence.recommendation.host.v1', 'https://192.168.1.50:8443');
    const fetchSpy = vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
      const url = String(input);
      if (url.endsWith('/v1/pair')) {
        return new Response(JSON.stringify({ library: 'lib-tamil', voice: true }), {
          status: 200,
          headers: { 'Content-Type': 'application/json' },
        });
      }
      if (url.endsWith('/v1/transcribe')) {
        return new Response(JSON.stringify({ transcript: 'some song not matched' }), {
          status: 200,
          headers: { 'Content-Type': 'application/json' },
        });
      }
      return new Response(JSON.stringify({ error: 'Unrecognized words' }), {
        status: 400,
        headers: { 'Content-Type': 'application/json' },
      });
    });

    const onApplySearchFilter = vi.fn();
    render(
      <MusicRequest
        snapshot={makeSnapshot()}
        onApplySearchFilter={onApplySearchFilter}
      />,
    );

    fireEvent.click(screen.getByRole('button', { name: /Ask Cadence/i }));
    fireEvent.click(await screen.findByRole('button', { name: 'Tap to finish' }));

    await waitFor(() => expect(onApplySearchFilter).toHaveBeenCalledTimes(1));
    const transcribeCall = fetchSpy.mock.calls.find(([url]) => String(url).endsWith('/v1/transcribe'));
    expect((transcribeCall?.[1]?.headers as Record<string, string>)?.['X-Language']).toBe('en');
    expect(onApplySearchFilter).toHaveBeenCalledWith(
      expect.objectContaining({
        query: 'some song not matched',
        trackIds: [],
        sortBy: 'year_desc',
      }),
    );
  });

  it('routes multi-album browse_results to search filter without hijacking playback', async () => {
    window.localStorage.setItem('cadence.recommendation.host.v1', 'https://192.168.1.50:8443');
    const browseResp: Preview = {
      library: 'lib-tamil',
      as_of: '2026-12-21',
      action: 'play_now',
      parse_kind: 'facets',
      resolution_mode: 'browse_results',
      confidence_tier: 'high',
      confidence_score: 0.96,
      interpretation: { mode: 'search', composer: 'Sai Abhyankar', sort: 'latest' },
      results: [
        { id: 't1', title: 'Song One', album: 'Karuppu', seconds: 1800, reasons: ['Latest (2026)'] },
        { id: 't2', title: 'Song Two', album: 'Single', seconds: 1800, reasons: ['Sai Abhyankar'] },
      ],
      alternatives: [],
    };
    expect(shouldAutoExecutePreview(browseResp)).toBe(false);

    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
      const url = String(input);
      if (url.endsWith('/v1/pair')) {
        return new Response(JSON.stringify({ library: 'lib-tamil', voice: true }), {
          status: 200,
          headers: { 'Content-Type': 'application/json' },
        });
      }
      if (url.endsWith('/v1/transcribe')) {
        return new Response(JSON.stringify({ transcript: 'latest songs by Sai Abhyankar' }), {
          status: 200,
          headers: { 'Content-Type': 'application/json' },
        });
      }
      return new Response(JSON.stringify(browseResp), {
        status: 200,
        headers: { 'Content-Type': 'application/json' },
      });
    });

    const submitSession = vi.fn();
    const onApplySearchFilter = vi.fn();

    render(
      <MusicRequest
        snapshot={makeSnapshot()}
        submitSession={submitSession}
        onApplySearchFilter={onApplySearchFilter}
      />,
    );

    fireEvent.click(screen.getByRole('button', { name: /Ask Cadence/i }));
    fireEvent.click(await screen.findByRole('button', { name: 'Tap to finish' }));

    await waitFor(() => expect(onApplySearchFilter).toHaveBeenCalledTimes(1));
    expect(onApplySearchFilter).toHaveBeenCalledWith(
      expect.objectContaining({
        query: 'latest songs by Sai Abhyankar',
        sortBy: 'year_desc',
        trackIds: ['t1', 't2'],
      }),
    );
    expect(submitSession).not.toHaveBeenCalled();
  });
});

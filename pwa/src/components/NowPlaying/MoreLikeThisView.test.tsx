import { render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { MoreLikeThisView } from './MoreLikeThisView';
import type { CoreSnapshot } from '../../services/coreRemoteClient';
import type { PlaybackStatus } from '../../types/remote';

function makeSnapshot(): CoreSnapshot {
  return {
    engineId: 'eng-1',
    libraryId: 'lib_tamil',
    revision: 12,
    catalog: {
      revision: 12,
      nextCursor: null,
      tracks: [
        {
          id: 'trk_seed',
          title: 'Aval Appadi Ondrum',
          artist: 'Vineeth Sreenivasan',
          album: 'Angadi Theru',
          composerName: 'G.V. Prakash Kumar',
          durationSeconds: 240,
          releaseId: 'rel_seed',
          format: 'WAV',
        },
        {
          id: 'trk_1_dsd',
          title: 'Nenjukkul Peidhidum',
          artist: 'Hariharan',
          album: 'Vaaranam Aayiram',
          composerName: 'Harris Jayaraj',
          durationSeconds: 368,
          releaseId: 'rel_va',
          format: 'DSF',
        },
        {
          id: 'trk_2_wav',
          title: 'Munbe Vaa',
          artist: 'Shreya Ghoshal',
          album: 'Sillunu Oru Kaadhal',
          composerName: 'A.R. Rahman',
          durationSeconds: 359,
          releaseId: 'rel_sok',
          format: 'WAV',
        },
      ],
    },
    queue: {
      entries: [{ entryId: 'e1', trackId: 'trk_seed' }],
      currentEntryId: 'e1',
      repeat: 'off',
      shuffle: false,
    },
    playback: {
      activity: 'playing',
      positionSeconds: 102,
    },
    output: {
      id: 'rose-67',
      label: 'ROSE-67',
      transport: 'upnp',
    },
  };
}

function makeStatus(): PlaybackStatus {
  return {
    isPlaying: true,
    isPaused: false,
    positionSecs: 102,
    durationSecs: 240,
    volume: 100,
    purityMode: true,
    isBitPerfect: true,
    activeDevice: '[UPnP] ROSE-67',
    currentFile: 'trk_seed',
    streamInfo: {
      filePath: '/music/seed.dsf',
      title: 'Aval Appadi Ondrum',
      artist: 'G.V. Prakash Kumar',
      album: 'Angadi Theru',
      releaseId: 'rel_seed',
      format: 'DSF',
      sampleRate: 11289600,
      bitDepth: 1,
      durationSecs: 240,
      isHighRes: true,
    },
  };
}

describe('MoreLikeThisView', () => {
  const originalFetch = globalThis.fetch;

  beforeEach(() => {
    vi.restoreAllMocks();
  });

  afterEach(() => {
    globalThis.fetch = originalFetch;
  });

  it('loads related songs with artwork, album, composer, DSD badge, and appends idempotently', async () => {
    const user = userEvent.setup();
    const fetchMock = vi.fn().mockResolvedValue({
      ok: true,
      json: async () => ({
        library: 'lib_tamil',
        as_of: '2026-12-18T00:00:00Z',
        ranking_source: 'audio_index_v1',
        results: [
          {
            id: 'trk_1_dsd',
            title: 'Nenjukkul Peidhidum',
            album: 'Vaaranam Aayiram',
            composer: 'Harris Jayaraj',
            release_id: 'rel_va',
            format: 'DSF',
            is_dsd: true,
            preferred_dsd_used: true,
            seconds: 368,
            reasons: ['Acoustic match', 'Preferred DSD edition'],
          },
          {
            id: 'trk_2_wav',
            title: 'Munbe Vaa',
            album: 'Sillunu Oru Kaadhal',
            composer: 'A.R. Rahman',
            release_id: 'rel_sok',
            format: 'WAV',
            is_dsd: false,
            preferred_dsd_used: false,
            seconds: 359,
            reasons: ['Acoustic match'],
          },
        ],
      }),
    });
    globalThis.fetch = fetchMock as unknown as typeof fetch;

    const submitSession = vi.fn().mockResolvedValue({ ok: true });
    const onBack = vi.fn();
    const onPlayPause = vi.fn();

    render(
      <MoreLikeThisView
        seedTrackId="trk_seed"
        seedTitle="Aval Appadi Ondrum"
        snapshot={makeSnapshot()}
        status={makeStatus()}
        token="tok"
        baseUrl="https://core.local"
        engineKind="core"
        initialHost="https://192.168.1.50:8443"
        submitSession={submitSession}
        onBack={onBack}
        onPlayPause={onPlayPause}
      />
    );

    await waitFor(() => {
      expect(screen.getByText('Nenjukkul Peidhidum')).toBeInTheDocument();
    });

    // Verify request payload requested prefer_dsd=true and pinned seed
    expect(fetchMock).toHaveBeenCalledTimes(1);
    const [, init] = fetchMock.mock.calls[0];
    const reqBody = JSON.parse(init.body as string);
    expect(reqBody).toMatchObject({
      version: 1,
      mode: 'similar',
      seed: 'trk_seed',
      library: 'lib_tamil',
      limit: 5,
      prefer_dsd: true,
    });

    expect(screen.getByText('Vaaranam Aayiram')).toBeInTheDocument();
    expect(screen.getByText('Harris Jayaraj')).toBeInTheDocument();
    expect(screen.getByText('DSD')).toBeInTheDocument();
    expect(screen.getByText('Munbe Vaa')).toBeInTheDocument();
    expect(screen.getByText('A.R. Rahman')).toBeInTheDocument();

    // Append first song; second click must be disabled (no duplicate append)
    const addBtn = screen.getByRole('button', { name: 'Add Nenjukkul Peidhidum to queue' });
    await user.click(addBtn);
    expect(submitSession).toHaveBeenCalledTimes(1);
    expect(submitSession.mock.calls[0][1]).toEqual(['trk_1_dsd']);
    expect(submitSession.mock.calls[0][2]).toMatchObject({ mode: 'append' });

    const queuedBtn = screen.getByRole('button', { name: 'Nenjukkul Peidhidum added to queue' });
    expect(queuedBtn).toBeDisabled();

    // Mini-player & Back button
    expect(screen.getByText('ROSE-67')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Back to Now Playing' }));
    expect(onBack).toHaveBeenCalledTimes(1);
  });

  it('fails closed on library mismatch', async () => {
    globalThis.fetch = vi.fn().mockResolvedValue({
      ok: true,
      json: async () => ({
        library: 'lib_wrong',
        as_of: '2026-12-18T00:00:00Z',
        results: [],
      }),
    }) as unknown as typeof fetch;

    render(
      <MoreLikeThisView
        seedTrackId="trk_seed"
        seedTitle="Aval Appadi Ondrum"
        snapshot={makeSnapshot()}
        status={makeStatus()}
        token="tok"
        initialHost="https://192.168.1.50:8443"
        onBack={vi.fn()}
        onPlayPause={vi.fn()}
      />
    );

    await waitFor(() => {
      expect(screen.getByText(/Library mismatch/i)).toBeInTheDocument();
    });
  });

  it('excludes previously shown songs when Refresh is clicked and wraps when exhausted', async () => {
    const user = userEvent.setup();
    const fetchMock = vi
      .fn()
      .mockResolvedValueOnce({
        ok: true,
        json: async () => ({
          library: 'lib_tamil',
          as_of: '2026-12-18T00:00:00Z',
          results: [{ id: 'trk_1_dsd', title: 'Nenjukkul Peidhidum', album: 'Vaaranam Aayiram' }],
        }),
      })
      .mockResolvedValueOnce({
        ok: true,
        json: async () => ({
          library: 'lib_tamil',
          as_of: '2026-12-18T00:00:00Z',
          results: [{ id: 'trk_2', title: 'Munbe Vaa', album: 'Sillunu Oru Kaadhal' }],
        }),
      })
      .mockResolvedValueOnce({
        ok: true,
        json: async () => ({
          library: 'lib_tamil',
          as_of: '2026-12-18T00:00:00Z',
          results: [],
        }),
      })
      .mockResolvedValueOnce({
        ok: true,
        json: async () => ({
          library: 'lib_tamil',
          as_of: '2026-12-18T00:00:00Z',
          results: [{ id: 'trk_1_dsd', title: 'Nenjukkul Peidhidum', album: 'Vaaranam Aayiram' }],
        }),
      });
    globalThis.fetch = fetchMock as unknown as typeof fetch;

    render(
      <MoreLikeThisView
        seedTrackId="trk_seed"
        seedTitle="Aval Appadi Ondrum"
        snapshot={makeSnapshot()}
        status={makeStatus()}
        token="tok"
        initialHost="https://192.168.1.50:8443"
        onBack={vi.fn()}
        onPlayPause={vi.fn()}
      />
    );

    await screen.findByText('Nenjukkul Peidhidum');
    await user.click(screen.getByRole('button', { name: 'Refresh recommendations' }));
    await screen.findByText('Munbe Vaa');

    const secondBody = JSON.parse(String(fetchMock.mock.calls[1][1].body));
    expect(secondBody.exclude).toContain('trk_1_dsd');

    await user.click(screen.getByRole('button', { name: 'Refresh recommendations' }));
    await screen.findByText('Nenjukkul Peidhidum');

    const thirdBody = JSON.parse(String(fetchMock.mock.calls[2][1].body));
    expect(thirdBody.exclude).toContain('trk_1_dsd');
    expect(thirdBody.exclude).toContain('trk_2');

    const fourthBody = JSON.parse(String(fetchMock.mock.calls[3][1].body));
    expect(fourthBody.exclude).not.toContain('trk_1_dsd');
    expect(fourthBody.exclude).not.toContain('trk_2');
  });
});

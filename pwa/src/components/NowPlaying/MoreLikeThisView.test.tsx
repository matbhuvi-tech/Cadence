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

  it('switches between For You, Artist (with Pick pills), and Composer without re-fetching For You', async () => {
    const user = userEvent.setup();
    const fetchMock = vi.fn().mockResolvedValue({
      ok: true,
      json: async () => ({
        library: 'lib_tamil',
        as_of: '2026-12-18T00:00:00Z',
        results: [
          {
            id: 'trk_rec',
            title: 'Engine Pick',
            album: 'Soundtrack X',
            composer: 'Composer X',
            release_id: 'rel_x',
            format: 'FLAC',
          },
        ],
      }),
    });
    globalThis.fetch = fetchMock as unknown as typeof fetch;

    const snap: CoreSnapshot = {
      ...makeSnapshot(),
      catalog: {
        revision: 12,
        nextCursor: null,
        tracks: [
          {
            id: 'trk_seed',
            title: 'Chola Chola',
            artist: 'A. R. Rahman, Sathya Prakash, V.M. Mahalingam',
            album: 'Ponniyin Selvan Part - 1 (Original Motion Picture Soundtrack)',
            composerName: 'A. R. Rahman',
            durationSeconds: 219,
            releaseId: 'rel_ps1',
            format: 'DSF',
          },
          {
            id: 'trk_sathya',
            title: 'Sathya Solo',
            artist: 'Sathya Prakash',
            album: 'Album Sathya',
            composerName: 'Other Composer',
            durationSeconds: 240,
            releaseId: 'rel_s',
            format: 'FLAC',
          },
          {
            id: 'trk_raathu',
            title: 'Raathu Raasan',
            artist: 'Sai Abhyankkar, V.M. Mahalingam',
            album: 'Karrupu',
            composerName: 'Sai Abhyankkar',
            durationSeconds: 210,
            releaseId: 'rel_k',
            format: 'DSF',
          },
          {
            id: 'trk_arr',
            title: 'Roja Jaaneman',
            artist: 'S. P. Balasubrahmanyam',
            album: 'Roja',
            composerName: 'AR Rahman',
            durationSeconds: 290,
            releaseId: 'rel_r',
            format: 'DSF',
          },
        ],
      },
    };

    render(
      <MoreLikeThisView
        seedTrackId="trk_seed"
        seedTitle="Chola Chola"
        snapshot={snap}
        status={makeStatus()}
        token="tok"
        initialHost="https://192.168.1.50:8443"
        onBack={vi.fn()}
        onPlayPause={vi.fn()}
      />
    );

    await screen.findByText('Engine Pick');
    expect(screen.getByRole('tablist', { name: 'Recommendation filter' })).toBeInTheDocument();
    expect(screen.getByRole('tab', { name: 'For You' })).toHaveAttribute('aria-selected', 'true');
    expect(fetchMock).toHaveBeenCalledTimes(1);

    // Switch to Artist tab: Pick pills order non-composer singers ahead of composer
    await user.click(screen.getByRole('tab', { name: 'Artist' }));
    const radios = screen.getAllByRole('radio');
    expect(radios.map((r) => r.textContent)).toEqual([
      'Sathya Prakash',
      'V.M. Mahalingam',
      'A. R. Rahman',
    ]);
    expect(radios[0]).toHaveAttribute('aria-checked', 'true');
    expect(screen.getByText('Sathya Solo')).toBeInTheDocument();
    expect(screen.queryByText('Raathu Raasan')).not.toBeInTheDocument();
    // Shows matched artist on row credit line, not Other Composer
    expect(screen.queryByText('Other Composer')).not.toBeInTheDocument();

    // Tap V.M. Mahalingam pill
    await user.click(screen.getByRole('radio', { name: 'V.M. Mahalingam' }));
    expect(screen.getByText('Raathu Raasan')).toBeInTheDocument();
    expect(screen.queryByText('Sathya Solo')).not.toBeInTheDocument();
    expect(screen.getByText('V.M. Mahalingam, Sai Abhyankkar')).toBeInTheDocument();

    // Switch to Composer tab: matches A. R. Rahman / AR Rahman via normalized key
    await user.click(screen.getByRole('tab', { name: 'Composer' }));
    expect(screen.getByText('Roja Jaaneman')).toBeInTheDocument();
    expect(screen.queryByText('Raathu Raasan')).not.toBeInTheDocument();

    // Return to For You: cached result persists with zero extra fetch
    await user.click(screen.getByRole('tab', { name: 'For You' }));
    expect(screen.getByText('Engine Pick')).toBeInTheDocument();
    expect(fetchMock).toHaveBeenCalledTimes(1);
  });

  it('omits Pick pills for single-artist seed and falls back to albumArtist on Composer tab', async () => {
    const user = userEvent.setup();
    globalThis.fetch = vi.fn().mockResolvedValue({
      ok: true,
      json: async () => ({ library: 'lib_tamil', as_of: '2026-12-18T00:00:00Z', results: [] }),
    }) as unknown as typeof fetch;

    const snap: CoreSnapshot = {
      ...makeSnapshot(),
      catalog: {
        revision: 12,
        nextCursor: null,
        tracks: [
          {
            id: 'trk_seed',
            title: 'Time',
            artist: 'David Gilmour',
            album: 'Dark Side of the Moon',
            albumArtist: 'Pink Floyd',
            durationSeconds: 410,
            releaseId: 'rel_dsotm',
            format: 'DSF',
          },
          {
            id: 'trk_aa',
            title: 'Wish You Were Here',
            artist: 'Roger Waters',
            album: 'Wish You Were Here',
            albumArtist: 'Pink Floyd',
            durationSeconds: 334,
            releaseId: 'rel_wywh',
            format: 'DSF',
          },
        ],
      },
    };

    render(
      <MoreLikeThisView
        seedTrackId="trk_seed"
        seedTitle="Time"
        snapshot={snap}
        status={makeStatus()}
        token="tok"
        initialHost="https://192.168.1.50:8443"
        onBack={vi.fn()}
        onPlayPause={vi.fn()}
      />
    );

    await user.click(screen.getByRole('tab', { name: 'Artist' }));
    expect(screen.queryByRole('radiogroup')).not.toBeInTheDocument();

    await user.click(screen.getByRole('tab', { name: 'Composer' }));
    expect(screen.getAllByText('Wish You Were Here').length).toBeGreaterThanOrEqual(1);
  });

  it('cycles unseen tracks on local Composer refresh without calling /v1/query', async () => {
    const user = userEvent.setup();
    const fetchMock = vi.fn().mockResolvedValue({
      ok: true,
      json: async () => ({ library: 'lib_tamil', as_of: '2026-12-18T00:00:00Z', results: [] }),
    });
    globalThis.fetch = fetchMock as unknown as typeof fetch;

    const extraTracks = Array.from({ length: 7 }, (_, i) => ({
      id: `trk_c_${i}`,
      title: `Track ${i}`,
      artist: 'Singer',
      album: `Album ${i}`,
      composerName: 'A. R. Rahman',
      durationSeconds: 200,
      releaseId: `rel_${i}`,
      format: 'FLAC',
    }));
    const snap: CoreSnapshot = {
      ...makeSnapshot(),
      catalog: {
        revision: 12,
        nextCursor: null,
        tracks: [
          {
            id: 'trk_seed',
            title: 'Seed',
            artist: 'Seed Singer',
            album: 'Seed Album',
            composerName: 'A. R. Rahman',
            durationSeconds: 200,
            releaseId: 'rel_seed',
            format: 'FLAC',
          },
          ...extraTracks,
        ],
      },
    };

    render(
      <MoreLikeThisView
        seedTrackId="trk_seed"
        seedTitle="Seed"
        snapshot={snap}
        status={makeStatus()}
        token="tok"
        initialHost="https://192.168.1.50:8443"
        onBack={vi.fn()}
        onPlayPause={vi.fn()}
      />
    );

    await user.click(screen.getByRole('tab', { name: 'Composer' }));
    const firstBatch = screen.getAllByRole('listitem').map((el) => el.textContent);
    expect(firstBatch).toHaveLength(5);

    await user.click(screen.getByRole('button', { name: 'Refresh recommendations' }));
    const secondBatch = screen.getAllByRole('listitem').map((el) => el.textContent);
    expect(secondBatch).toHaveLength(2);
    for (const row of secondBatch) {
      expect(firstBatch).not.toContain(row);
    }
    expect(fetchMock).toHaveBeenCalledTimes(1);
  });
});

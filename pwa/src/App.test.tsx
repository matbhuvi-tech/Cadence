import { render, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import App from './App';
import type { CoreSnapshot } from './services/coreRemoteClient';

const mockPlayRelease = vi.fn().mockResolvedValue(true);
const mockQueueRelease = vi.fn().mockResolvedValue(true);
const mockPlayTrack = vi.fn().mockResolvedValue(true);
const mockQueueTrack = vi.fn().mockResolvedValue(true);
const mockPlayPause = vi.fn();

const coreSnapshot: CoreSnapshot = {
  engineId: 'engine-1',
  libraryId: 'lib-1',
  revision: 1,
  catalog: {
    revision: 1,
    nextCursor: null,
    tracks: [
      {
        id: 'trk-1',
        releaseId: 'rel-goldberg',
        title: 'Variation 01',
        artist: 'Glenn Gould',
        album: 'Goldberg Variations',
        albumArtist: 'Glenn Gould',
        releaseYear: 1981,
        discNumber: 1,
        trackNumber: 2,
        durationSeconds: 185,
        format: 'FLAC',
        edition: '1981 edition',
      },
      {
        id: 'trk-2',
        releaseId: 'rel-goldberg',
        title: 'Variation 02',
        artist: 'Glenn Gould',
        album: 'Goldberg Variations',
        albumArtist: 'Glenn Gould',
        releaseYear: 1981,
        discNumber: 2,
        trackNumber: 1,
        durationSeconds: 210,
        format: 'FLAC',
        edition: '1981 edition',
      },
      {
        id: 'trk-3',
        releaseId: 'rel-bluetrain',
        title: 'Blue Train',
        artist: 'John Coltrane',
        album: 'Blue Train',
        albumArtist: 'John Coltrane',
        releaseYear: 1957,
        discNumber: 1,
        trackNumber: 1,
        durationSeconds: 640,
        format: 'DSF',
      },
    ],
  },
  queue: {
    entries: [{ entryId: 'q1', trackId: 'trk-3' }],
    currentEntryId: 'q1',
    repeat: 'off',
    shuffle: false,
  },
  playback: {
    activity: 'playing',
    positionSeconds: 12,
  },
  output: {
    id: 'out-1',
    label: 'Listening Room',
    transport: 'upnp',
  },
};

vi.mock('./hooks/useRemoteSocket', () => ({
  useRemoteSocket: () => ({
    activeProfile: {
      id: 'core-1',
      label: 'Listening Room Core',
      baseUrl: 'http://192.168.1.50:9100',
      port: 9100,
      token: 'tok',
      engineKind: 'core',
      engineId: 'engine-1',
      libraryId: 'lib-1',
    },
    baseUrl: 'http://192.168.1.50:9100',
    token: 'tok',
    setToken: vi.fn(),
    selectServerProfile: vi.fn(),
    clearServerProfile: vi.fn(),
    leaveCoreAndClear: vi.fn().mockResolvedValue(true),
    trustObservedCertificate: vi.fn(),
    coreSnapshot,
    coreCatalogTracks: coreSnapshot.catalog.tracks,
    outputLabel: 'Listening Room',
    lockScreenControls: true,
    setLockScreenControls: vi.fn(),
    status: {
      isPlaying: true,
      isPaused: false,
      currentFile: 'trk-3',
      currentQueueEntryId: 'q1',
      positionSecs: 12,
      durationSecs: 640,
      volume: 1,
      purityMode: true,
      isBitPerfect: true,
      activeDevice: 'Listening Room',
      streamInfo: {
        filePath: 'trk-3',
        releaseId: 'rel-bluetrain',
        title: 'Blue Train',
        artist: 'John Coltrane',
        album: 'Blue Train',
        durationSecs: 640,
        format: 'DSF',
        isHighRes: true,
      },
    },
    queue: {
      items: [
        {
          queueEntryId: 'q1',
          id: 'trk-3',
          releaseId: 'rel-bluetrain',
          title: 'Blue Train',
          artist: 'John Coltrane',
          album: 'Blue Train',
          filePath: 'trk-3',
          durationSecs: 640,
          format: 'DSF',
          isHighRes: true,
        },
      ],
      currentIndex: 0,
      currentQueueEntryId: 'q1',
      repeatMode: 'off',
      isShuffle: false,
      revision: 1,
    },
    isConnected: true,
    isConnecting: false,
    error: null,
    connectionDiagnostic: null,
    runDiagnostics: vi.fn().mockResolvedValue({
      network: {
        isWifi: true,
        isCellular: false,
        isVpn: false,
        localIpv4s: ['192.168.1.20'],
        isBatteryOptimized: false,
        notificationsEnabled: true,
      },
      probe: null,
      diagnostic: null,
    }),
    probeAlternateEndpoints: vi.fn().mockResolvedValue(false),
    retryConnection: vi.fn(),
    outputDevices: [],
    isLoadingDevices: false,
    isChangingDevice: false,
    deviceError: null,
    canRefreshOutputs: false,
    conflictEvent: null,
    setConflictEvent: vi.fn(),
    pendingCoreJump: null,
    deviceUnavailableEvent: null,
    setDeviceUnavailableEvent: vi.fn(),
    refreshOutputDevices: vi.fn(),
    changeOutputDevice: vi.fn(),
    playPause: mockPlayPause,
    nextTrack: vi.fn(),
    prevTrack: vi.fn(),
    seek: vi.fn(),
    setVolume: vi.fn(),
    togglePurity: vi.fn(),
    playTrack: mockPlayTrack,
    playRelease: mockPlayRelease,
    playTrackInRelease: vi.fn(),
    queueTrack: mockQueueTrack,
    queueRelease: mockQueueRelease,
    jumpToQueueIndex: vi.fn(),
    removeFromQueue: vi.fn(),
    removeAlbum: vi.fn(),
    clearQueue: vi.fn(),
  }),
}));

vi.mock('./hooks/useMediaSession', () => ({
  useMediaSession: vi.fn(),
}));

describe('App navigation, search round-trip, and safety guarantees', () => {
  afterEach(() => vi.restoreAllMocks());
  beforeEach(() => {
    localStorage.clear();
    mockPlayRelease.mockClear();
    mockQueueRelease.mockClear();
    mockPlayTrack.mockClear();
    mockQueueTrack.mockClear();
    mockPlayPause.mockClear();
  });

  it('defaults to Library, navigates Home/Library/Search without unsolicited playback, and preserves Search state across Up Next', async () => {
    // Exercise the phone dialog, not the >=1024px inline tablet details pane.
    vi.spyOn(window, 'matchMedia').mockImplementation(query => ({
      media: query, matches: false, onchange: null, addListener: vi.fn(), removeListener: vi.fn(),
      addEventListener: vi.fn(), removeEventListener: vi.fn(), dispatchEvent: vi.fn(),
    }));
    const user = userEvent.setup();
    render(<App />);

    // Default screen is Library with albums visible
    const bottomNav = screen.getAllByRole('navigation', { name: 'Primary navigation' })[1];
    expect(within(bottomNav).getByRole('button', { name: 'Library' })).toHaveAttribute('aria-current', 'page');
    expect((await screen.findAllByText('Goldberg Variations (1981 edition)')).length).toBeGreaterThan(0);

    // Navigate to Search
    await user.click(within(bottomNav).getByRole('button', { name: 'Search' }));

    const searchInput = screen.getByLabelText('Search library');
    await user.type(searchInput, 'Variation 01');
    expect(await screen.findByText('Variation 01')).toBeInTheDocument();

    // Open More -> Go to album -> zero playback commands sent
    await user.click(screen.getByRole('button', { name: 'More actions for Variation 01' }));
    await user.click(screen.getByRole('button', { name: 'Go to album' }));

    const dialog = await screen.findByRole('dialog', { name: 'Goldberg Variations (1981 edition)' });
    expect(within(dialog).getByText('Disc 1')).toBeInTheDocument();
    expect(within(dialog).getByText('Disc 2')).toBeInTheDocument();
    expect(mockPlayRelease).not.toHaveBeenCalled();
    expect(mockPlayTrack).not.toHaveBeenCalled();
    expect(mockPlayPause).not.toHaveBeenCalled();

    // Play Next sends only queueRelease(..., true)
    await user.click(within(dialog).getByRole('button', { name: 'Play Next' }));
    expect(mockQueueRelease).toHaveBeenCalledWith('rel-goldberg', true);

    // Open Up Next from TopHeader and inspect queue
    await user.click(within(screen.getByRole('banner')).getByRole('button', { name: /Up Next/i }));
    expect(screen.getByText('Playback Queue')).toBeInTheDocument();

    // Close Up Next with Escape and verify Search query + result + album are preserved
    await user.keyboard('{Escape}');
    expect(screen.queryByText('Playback Queue')).not.toBeInTheDocument();
    expect(screen.getByLabelText('Search library')).toHaveValue('Variation 01');
    expect(screen.getByRole('dialog', { name: 'Goldberg Variations (1981 edition)' })).toBeInTheDocument();

    // Switch to Home and verify Recently Opened shelf includes Goldberg Variations
    await user.click(within(bottomNav).getByRole('button', { name: 'Home' }));
    expect(screen.getByText('Recently Opened')).toBeInTheDocument();
    expect(screen.getAllByText('Goldberg Variations (1981 edition)').length).toBeGreaterThan(0);

    // Still zero unsolicited play commands from switching tabs
    expect(mockPlayRelease).not.toHaveBeenCalled();
    expect(mockPlayTrack).not.toHaveBeenCalled();
    expect(mockPlayPause).not.toHaveBeenCalled();
  });
});

import { render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import type { Track } from '../../core/types'
import { acoustIdService } from '../../services/acoustidService'
import { ambientCurationService, type AmbientCurationState } from '../../services/ambientCurationService'
import { tauriBridge, type PlaybackStatePayload } from '../../services/tauriBridge'
import { DEFERRED_FINGERPRINT_MESSAGE, GranularCreditMatrix } from './GranularCreditMatrix'

const mockAudioState = {
  isPlaying: false,
  isPaused: false,
  isLoadingTrack: false,
}

vi.mock('../../context/AudioPlayerContext', () => ({
  useOptionalAudioPlayer: () => mockAudioState,
}))

function makeTrack(overrides: Partial<Track> = {}): Track {
  return {
    id: 'trk-1',
    releaseId: 'rel-1',
    recordingId: 'rec-1',
    trackNumber: 1,
    discNumber: 1,
    title: 'Test Track',
    artistCredit: 'Test Artist',
    composerName: 'Test Composer',
    durationSeconds: 240,
    filePath: 'D:/Music/Test Album/01 Test Track.flac',
    fileSize: 30_000_000,
    storageMountId: 'mount-1',
    sidecarStatus: 'synced',
    modifiedTimestamp: '2026-01-01T00:00:00Z',
    checksumValid: true,
    accurateRipConfidence: 0,
    sampleRateStr: '44.1kHz / 16-bit',
    format: 'FLAC',
    credits: [],
    masterReleaseId: 'rel-1',
    releaseTitle: 'Test Album',
    ...overrides,
  }
}

function makePlaybackStatus(overrides: Partial<PlaybackStatePayload> = {}): PlaybackStatePayload {
  return {
    isPlaying: false,
    isPaused: false,
    currentFile: null,
    positionSecs: 0,
    durationSecs: 0,
    volume: 1,
    playbackState: 'Stopped',
    purityMode: false,
    isBitPerfect: false,
    ...overrides,
  }
}

function makeAmbientState(state: AmbientCurationState['state']): AmbientCurationState {
  return {
    state,
    completed: 0,
    total: 0,
    pending: 0,
    nextInQueue: [],
  }
}

describe('GranularCreditMatrix & acoustIdService playback guards', () => {
  beforeEach(() => {
    mockAudioState.isPlaying = false
    mockAudioState.isPaused = false
    mockAudioState.isLoadingTrack = false

    vi.spyOn(ambientCurationService, 'getState').mockReturnValue(makeAmbientState('complete'))
    vi.spyOn(ambientCurationService, 'subscribe').mockImplementation((listener) => {
      listener(makeAmbientState('complete'))
      return () => {}
    })
    vi.spyOn(tauriBridge, 'getPlaybackStatus').mockResolvedValue(makePlaybackStatus())
    vi.spyOn(tauriBridge, 'getTrackFingerprint').mockResolvedValue(null)
    vi.spyOn(tauriBridge, 'dbGetCachedAcoustid').mockResolvedValue(null)
    vi.spyOn(tauriBridge, 'dbCacheAcoustidResult').mockResolvedValue(undefined)
    vi.spyOn(tauriBridge, 'dbUpdateTrackProvenance').mockResolvedValue(undefined)
  })

  afterEach(() => {
    vi.restoreAllMocks()
  })

  it('never calls getTrackFingerprint from useEffect when audio is playing', async () => {
    mockAudioState.isPlaying = true
    const track = makeTrack()

    render(<GranularCreditMatrix track={track} onAddCredit={vi.fn()} />)

    await Promise.resolve()
    expect(tauriBridge.getTrackFingerprint).not.toHaveBeenCalled()
  })

  it('never calls getTrackFingerprint from useEffect when audio is paused or cooling down', async () => {
    mockAudioState.isPaused = true
    const pausedTrack = makeTrack({ id: 'trk-paused' })
    const { unmount } = render(<GranularCreditMatrix track={pausedTrack} onAddCredit={vi.fn()} />)

    await Promise.resolve()
    expect(tauriBridge.getTrackFingerprint).not.toHaveBeenCalled()
    unmount()

    mockAudioState.isPaused = false
    vi.spyOn(ambientCurationService, 'getState').mockReturnValue(makeAmbientState('cooldown'))
    vi.spyOn(ambientCurationService, 'subscribe').mockImplementation((listener) => {
      listener(makeAmbientState('cooldown'))
      return () => {}
    })

    const cooldownTrack = makeTrack({ id: 'trk-cooldown' })
    render(<GranularCreditMatrix track={cooldownTrack} onAddCredit={vi.fn()} />)

    await Promise.resolve()
    expect(tauriBridge.getTrackFingerprint).not.toHaveBeenCalled()
  })

  it('reads existing cached fingerprint provenance during playback without calling getTrackFingerprint', async () => {
    mockAudioState.isPlaying = true
    vi.spyOn(tauriBridge, 'dbGetCachedAcoustid').mockResolvedValue([
      '11111111-1111-1111-1111-111111111111',
      'Cached Master Album',
      1999,
      0.95,
    ])

    const track = makeTrack({ acoustidFingerprint: 'AQAA-cached-fp' })
    render(<GranularCreditMatrix track={track} onAddCredit={vi.fn()} />)

    await waitFor(() => {
      expect(screen.getByText('Cached Master Album')).toBeInTheDocument()
    })
    expect(tauriBridge.getTrackFingerprint).not.toHaveBeenCalled()
  })

  it('shows inline deferred status on manual Verify click during playback without calling resolveTrackProvenance', async () => {
    mockAudioState.isPlaying = true
    const resolveSpy = vi.spyOn(acoustIdService, 'resolveTrackProvenance').mockResolvedValue(null)
    const user = userEvent.setup()
    const track = makeTrack()

    render(<GranularCreditMatrix track={track} onAddCredit={vi.fn()} />)

    await user.click(screen.getByRole('button', { name: 'Verify' }))

    expect(resolveSpy).not.toHaveBeenCalled()
    expect(tauriBridge.getTrackFingerprint).not.toHaveBeenCalled()
    expect(screen.getByRole('status')).toHaveTextContent(DEFERRED_FINGERPRINT_MESSAGE)
  })

  it('shows inline deferred status on manual Verify click during cooldown even when backend status reports cooldown', async () => {
    vi.spyOn(ambientCurationService, 'getState').mockReturnValue(makeAmbientState('cooldown'))
    vi.spyOn(ambientCurationService, 'subscribe').mockImplementation((listener) => {
      listener(makeAmbientState('cooldown'))
      return () => {}
    })

    const resolveSpy = vi.spyOn(acoustIdService, 'resolveTrackProvenance').mockResolvedValue(null)
    const user = userEvent.setup()
    const track = makeTrack({ originalAlbum: 'Existing Album', originalYear: 2001 })

    render(<GranularCreditMatrix track={track} onAddCredit={vi.fn()} />)

    await user.click(screen.getByRole('button', { name: 'Re-verify' }))

    expect(resolveSpy).not.toHaveBeenCalled()
    expect(tauriBridge.getTrackFingerprint).not.toHaveBeenCalled()
    expect(screen.getByRole('status')).toHaveTextContent(DEFERRED_FINGERPRINT_MESSAGE)
  })

  it('allows fingerprinting and passes AbortSignal when transport is completely idle', async () => {
    const getFpSpy = vi
      .spyOn(tauriBridge, 'getTrackFingerprint')
      .mockResolvedValue(['AQAA-idle-fp', 240])
    const resolveSpy = vi.spyOn(acoustIdService, 'resolveTrackProvenance').mockResolvedValue({
      fingerprint: 'AQAA-idle-fp',
      duration: 240,
      canonicalTitle: 'Idle Master Album',
      canonicalYear: 2005,
      source: 'musicbrainz_api',
      isCurrentAlbumMaster: false,
    })

    const user = userEvent.setup()
    const track = makeTrack()

    render(<GranularCreditMatrix track={track} onAddCredit={vi.fn()} />)

    await waitFor(() => {
      expect(getFpSpy).toHaveBeenCalledWith('trk-1')
    })

    await user.click(screen.getByRole('button', { name: 'Verify' }))

    await waitFor(() => {
      expect(resolveSpy).toHaveBeenCalledWith(track, true, expect.any(AbortSignal))
      expect(screen.getByText('Idle Master Album')).toBeInTheDocument()
    })
  })

  it('acoustIdService.resolveTrackProvenance skips getTrackFingerprint and network fetch during playback/paused/cooldown even with forceOnDemand', async () => {
    const fetchSpy = vi.spyOn(globalThis, 'fetch').mockResolvedValue(new Response('{}', { status: 200 }))
    const track = makeTrack()

    // Playing
    vi.spyOn(tauriBridge, 'getPlaybackStatus').mockResolvedValue(
      makePlaybackStatus({ isPlaying: true, playbackState: 'Playing' })
    )
    expect(await acoustIdService.resolveTrackProvenance(track, true)).toBeNull()
    expect(tauriBridge.getTrackFingerprint).not.toHaveBeenCalled()
    expect(fetchSpy).not.toHaveBeenCalled()

    // Paused
    vi.spyOn(tauriBridge, 'getPlaybackStatus').mockResolvedValue(
      makePlaybackStatus({ isPaused: true, playbackState: 'Paused' })
    )
    expect(await acoustIdService.resolveTrackProvenance(track, true)).toBeNull()
    expect(tauriBridge.getTrackFingerprint).not.toHaveBeenCalled()
    expect(fetchSpy).not.toHaveBeenCalled()

    // Cooldown
    vi.spyOn(tauriBridge, 'getPlaybackStatus').mockResolvedValue(makePlaybackStatus())
    vi.spyOn(ambientCurationService, 'getState').mockReturnValue(makeAmbientState('cooldown'))
    expect(await acoustIdService.resolveTrackProvenance(track, true)).toBeNull()
    expect(tauriBridge.getTrackFingerprint).not.toHaveBeenCalled()
    expect(fetchSpy).not.toHaveBeenCalled()
  })

  it('acoustIdService.resolveTrackProvenance skips network calls when fingerprint is cached but transport is playing', async () => {
    const fetchSpy = vi.spyOn(globalThis, 'fetch').mockResolvedValue(new Response('{}', { status: 200 }))
    vi.spyOn(tauriBridge, 'getPlaybackStatus').mockResolvedValue(
      makePlaybackStatus({ isPlaying: true, playbackState: 'Playing' })
    )

    const track = makeTrack({ acoustidFingerprint: 'AQAA-already-cached' })
    const res = await acoustIdService.resolveTrackProvenance(track, true)

    expect(res).toBeNull()
    expect(tauriBridge.getTrackFingerprint).not.toHaveBeenCalled()
    expect(fetchSpy).not.toHaveBeenCalled()
  })

  it('acoustIdService.resolveTrackProvenance respects pre-aborted AbortSignal', async () => {
    const fetchSpy = vi.spyOn(globalThis, 'fetch').mockResolvedValue(new Response('{}', { status: 200 }))
    const controller = new AbortController()
    controller.abort()

    const track = makeTrack()
    const res = await acoustIdService.resolveTrackProvenance(track, true, controller.signal)

    expect(res).toBeNull()
    expect(tauriBridge.getTrackFingerprint).not.toHaveBeenCalled()
    expect(fetchSpy).not.toHaveBeenCalled()
  })
})

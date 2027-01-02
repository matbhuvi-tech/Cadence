import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { beforeEach, expect, test, vi } from 'vitest'
import type { EnrichmentReviewPage, EngineEnrichmentAlbumSummary } from '../../core/coreProtocol'
import { reviewFixture } from '../../test/enrichmentReviewFixture'
import { UnifiedCurateCockpit, type AlbumWorkItem } from './UnifiedCurateCockpit'
import { albumChoices } from './albumChoices'
import type { CachedEnrichmentProposal } from './AutoEnrichmentPanel'
import { saveUiCurateDraft } from '../../services/engineCurateBridge'
import type { EngineEnrichmentAlbumDetail } from '../../core/coreProtocol'

const { controller, audioPlayerMock } = vi.hoisted(() => ({
  controller: {
    state: { activeProfile: { engineId: 'test', libraryId: 'synthetic' } },
    coreRefreshCatalog: vi.fn(async () => {}),
    subscribeEngineEvents: () => () => {},
    engineClient: {
      getEnrichmentStatus: vi.fn(async () => null),
      listEnrichmentAlbums: vi.fn(async (): Promise<EngineEnrichmentAlbumSummary[]> => []),
      listEnrichmentReview: vi.fn(async (): Promise<EnrichmentReviewPage> => ({ items: [], nextOffset: null })),
      getEnrichmentAlbumDetail: vi.fn(async (): Promise<EngineEnrichmentAlbumDetail | null> => null),
      saveEnrichmentDecisions: vi.fn(),
      applyEnrichmentAlbumAction: vi.fn(),
      saveCurateDraft: vi.fn(),
      dryRunCurateDraft: vi.fn(),
      approveCurateDraft: vi.fn(),
    },
  },
  audioPlayerMock: {
    current: null as null | {
      currentTrack: { id: string } | null
      isPlaying: boolean
      isPaused: boolean
      pendingPlay: { track: { id: string } } | null
      playTrack: ReturnType<typeof vi.fn>
      togglePlayPause: ReturnType<typeof vi.fn>
    },
  },
}))
vi.mock('../../context/EngineControllerContext', async importOriginal => ({
  ...await importOriginal<typeof import('../../context/EngineControllerContext')>(),
  useOptionalEngineController: () => controller,
}))
vi.mock('../../context/AudioPlayerContext', async importOriginal => ({
  ...await importOriginal<typeof import('../../context/AudioPlayerContext')>(),
  useOptionalAudioPlayer: () => audioPlayerMock.current,
}))

beforeEach(() => {
  localStorage.clear()
  vi.clearAllMocks()
  audioPlayerMock.current = null
  controller.engineClient.listEnrichmentAlbums.mockResolvedValue([])
  controller.engineClient.listEnrichmentReview.mockResolvedValue({ items: [], nextOffset: null })
})

test.each(['btn-stage-next', 'btn-commit-album'])('%s submits an explicit title edit', async buttonId => {
  const { tracks, releases, raw } = reviewFixture()
  const fileTracks = raw.map(track => ({ ...track, filePath: `C:/fixture/${track.id}.flac`, storageMountId: 'disk', format: 'FLAC' as const }))
  const detail = {
    releaseId: 'r0', rawTitle: 'Fixture 00', rawArtist: 'Ensemble', rawAlbumArtist: 'Ensemble',
    rawYear: 2004, rawComposer: 'Composer', rawGenre: 'Soundtrack', status: 'needs_review',
    provider: null, externalReleaseId: null, distance: null, runnerUpDistance: null,
    vetoes: [], proposal: null, overlays: [], tracks: fileTracks.filter(t => t.releaseId === 'r0').map(t => ({
      trackId: t.id, title: t.title, artist: t.artistCredit,
    })), artworkStatus: null, artworkSource: null, artworkWidth: null, artworkHeight: null,
    artworkTrace: [], userActions: [], decisionRevision: 'rev', sourceSignature: 'sig',
  } as unknown as EngineEnrichmentAlbumDetail
  controller.engineClient.getEnrichmentAlbumDetail.mockResolvedValue(detail)
  controller.engineClient.saveEnrichmentDecisions.mockResolvedValue(detail)
  controller.engineClient.saveCurateDraft.mockResolvedValue({ revision: 1 })
  controller.engineClient.dryRunCurateDraft.mockResolvedValue({ applyAvailable: true, readOnly: false, approvalHash: 'hash' })
  controller.engineClient.approveCurateDraft.mockResolvedValue({ jobId: 'job', draftId: 'curate_r0-1', status: 'approved_waiting_idle' })
  Object.assign(controller.engineClient, { listCurateDrafts: vi.fn().mockResolvedValue([]) })
  const showToast = vi.fn()
  render(<UnifiedCurateCockpit tracks={tracks} rawTracks={fileTracks} releases={releases} showToast={showToast} onBackToLibrary={vi.fn()} />)
  const cell = await screen.findByTestId('track-cell-1-selected')
  fireEvent.click(within(cell).getByTitle('Edit Title'))
  fireEvent.change(within(cell).getByPlaceholderText('Edit title'), { target: { value: 'Correct title' } })
  fireEvent.click(within(cell).getByText('Save'))
  fireEvent.click(screen.getByTestId(buttonId))
  await waitFor(() => expect(controller.engineClient.saveEnrichmentDecisions).toHaveBeenCalled())
  expect(controller.engineClient.saveEnrichmentDecisions.mock.calls[0][0].changes).toEqual([
    { trackId: 'r0-1', field: 'track_title', operation: 'set', value: 'Correct title' },
  ])
  if (buttonId === 'btn-commit-album') {
    await waitFor(() => expect(controller.engineClient.saveCurateDraft).toHaveBeenCalled())
    expect(controller.engineClient.saveCurateDraft.mock.calls[0][0].changes).toEqual([
      { field: 'title', before: 'Track 2', after: 'Correct title' },
    ])
    expect(controller.engineClient.dryRunCurateDraft).toHaveBeenCalled()
    expect(controller.engineClient.approveCurateDraft).toHaveBeenCalled()
  } else {
    expect(controller.engineClient.saveCurateDraft).not.toHaveBeenCalled()
  }
})

test('an Apple performer selection survives a changed catalog baseline', async () => {
  const { tracks, releases, raw } = reviewFixture()
  const detail = {
    releaseId: 'r0', rawTitle: 'Fixture 00', rawArtist: 'Ensemble', rawAlbumArtist: 'Ensemble',
    rawYear: 2004, rawComposer: 'Composer', rawGenre: 'Soundtrack', status: 'needs_review',
    provider: 'apple_music', vetoes: [], overlays: [], tracks: [],
    proposal: { provider: 'apple_music', tracks: [{ localTrackId: 'r0-0', candidateTitle: 'Overture', candidateArtist: 'Selected Singer' }] },
    artworkStatus: null, artworkSource: null, artworkTrace: [], userActions: [],
    decisionRevision: 'rev', sourceSignature: 'sig',
  } as unknown as EngineEnrichmentAlbumDetail
  controller.engineClient.getEnrichmentAlbumDetail.mockResolvedValue(detail)
  const props = { tracks, rawTracks: raw, releases, showToast: vi.fn(), onBackToLibrary: vi.fn() }
  const view = render(<UnifiedCurateCockpit {...props} />)
  const apple = await screen.findByTestId('track-cell-0-apple')
  await waitFor(() => expect(apple).toHaveTextContent('Selected Singer'))
  fireEvent.click(apple)
  expect(screen.getByTestId('track-cell-0-selected')).toHaveTextContent('Selected Singer')
  const changed = raw.map(track => track.id === 'r0-1' ? { ...track, title: 'Changed on disk' } : track)
  view.rerender(<UnifiedCurateCockpit {...props} rawTracks={changed} />)
  await waitFor(() => expect(screen.getByTestId('track-cell-0-selected')).toHaveTextContent('Selected Singer'))
})

function openCockpit() {
  const { tracks, releases, raw } = reviewFixture()
  return render(<UnifiedCurateCockpit tracks={tracks} rawTracks={raw} releases={releases}
    showToast={vi.fn()} onBackToLibrary={vi.fn()} />)
}

test('legacy engine opens the synthetic review rail and search narrows visible album IDs', async () => {
  controller.engineClient.listEnrichmentReview.mockRejectedValue(new Error('unsupported_operation'))
  openCockpit()
  await waitFor(() => expect(screen.getAllByTestId('curate-album-item')).toHaveLength(23))
  expect(await screen.findByText(/detailed field review unavailable/i)).toBeInTheDocument()
  const search = screen.getByRole('searchbox', { name: 'Search filtered albums' })
  fireEvent.change(search, { target: { value: 'Fixture 17' } })
  await waitFor(() => expect(screen.getAllByTestId('curate-album-item')).toHaveLength(1))
  const row = screen.getByTestId('curate-album-item')
  expect(row).toHaveAttribute('data-album-id', 'r17')
  fireEvent.click(row)
  expect(row).toHaveAttribute('aria-pressed', 'true')
})

test('field dispositions and search use the same rail, counts and selection', async () => {
  controller.engineClient.listEnrichmentReview.mockResolvedValue({ items: [
    { releaseId: 'r0', trackId: 'r0-0', field: 'track_artist', status: 'needs_review', reason: 'ambiguous_credit' },
    { releaseId: 'r2', trackId: 'r2-0', field: 'track_title', status: 'needs_review', reason: 'ambiguous_title' },
    { releaseId: 'r17', field: 'album', status: 'failed', reason: 'provider_error' },
  ], nextOffset: null })
  openCockpit()
  const filters = screen.getByRole('group', { name: 'Enrichment Filter' })
  const artist = within(filters).getByRole('button', { name: 'Artist review' })
  await waitFor(() => expect(artist).toBeEnabled())
  fireEvent.click(artist)
  await waitFor(() => expect(screen.getAllByTestId('curate-album-item')).toHaveLength(1))
  expect(screen.getByTestId('curate-album-item')).toHaveAttribute('data-album-id', 'r0')
  expect(screen.getByText('1 album • 1 affected track')).toBeInTheDocument()
  fireEvent.change(screen.getByRole('searchbox'), { target: { value: 'Fixture 17' } })
  expect(await screen.findByText(/no albums match the current filters/i)).toBeInTheDocument()
  expect(artist).toHaveAttribute('aria-pressed', 'true')
  fireEvent.click(artist)
  fireEvent.click(within(filters).getByRole('button', { name: 'Failed' }))
  await waitFor(() => expect(screen.getByTestId('curate-album-item')).toHaveAttribute('data-album-id', 'r17'))
  expect(screen.getByText('1 album • 0 affected tracks')).toBeInTheDocument()
})

test('unavailable field projection preserves the album fallback and allows explicit retry', async () => {
  controller.engineClient.listEnrichmentReview.mockRejectedValueOnce(new Error('unsupported_operation'))
  controller.engineClient.listEnrichmentAlbums.mockResolvedValue([
    { releaseId: 'r17', status: 'no_match' } as EngineEnrichmentAlbumSummary,
  ])
  openCockpit()
  expect(await screen.findByText(/detailed field review unavailable/i)).toBeInTheDocument()
  const filters = screen.getByRole('group', { name: 'Enrichment Filter' })
  const artist = within(filters).getByRole('button', { name: 'Artist review' })
  expect(artist).toBeDisabled()
  fireEvent.click(within(filters).getByRole('button', { name: 'No match' }))
  await waitFor(() => expect(screen.getByTestId('curate-album-item')).toHaveAttribute('data-album-id', 'r17'))
  fireEvent.click(within(filters).getByRole('button', { name: 'Retry review' }))
  await waitFor(() => expect(artist).toBeEnabled())
  expect(controller.engineClient.listEnrichmentReview).toHaveBeenCalledTimes(2)
  expect(await screen.findByText(/no albums match the current filters/i)).toBeInTheDocument()
})

test('status queue keyboard traversal, skip and resume use the visible album IDs', async () => {
  controller.engineClient.listEnrichmentReview.mockResolvedValue({ items: [
    { releaseId: 'r2', trackId: 'r2-0', field: 'track_artist', status: 'needs_review', reason: null },
    { releaseId: 'r17', trackId: 'r17-0', field: 'track_artist', status: 'needs_review', reason: null },
  ], nextOffset: null })
  openCockpit()
  const artist = screen.getByRole('button', { name: 'Artist review' })
  await waitFor(() => expect(artist).toBeEnabled())
  fireEvent.click(artist)
  await waitFor(() => expect(screen.getAllByTestId('curate-album-item')).toHaveLength(2))
  const [first, second] = screen.getAllByTestId('curate-album-item')
  expect(first).toHaveAttribute('data-album-id', 'r2')
  expect(second).toHaveAttribute('data-album-id', 'r17')
  fireEvent.click(first)
  fireEvent.keyDown(window, { ctrlKey: true, key: ']' })
  expect(second).toHaveAttribute('aria-pressed', 'true')
  fireEvent.keyDown(window, { ctrlKey: true, key: '[' })
  expect(first).toHaveAttribute('aria-pressed', 'true')
  fireEvent.click(screen.getByRole('button', { name: /^Skip$/ }))
  expect(second).toHaveAttribute('aria-pressed', 'true')
  fireEvent.click(screen.getByRole('button', { name: /^Skip$/ }))
  expect(screen.getByText('2 skipped')).toBeInTheDocument()
  fireEvent.click(screen.getByRole('button', { name: 'Resume queue' }))
  expect(first).toHaveAttribute('aria-pressed', 'true')
  expect(screen.getByText('0 skipped')).toBeInTheDocument()
})

test('R2 restores a non-first selection after the saved status projection arrives', async () => {
  controller.engineClient.listEnrichmentReview.mockResolvedValue({ items: ['r2', 'r17'].map(releaseId => ({
    releaseId, trackId: releaseId + '-0', field: 'track_artist', status: 'needs_review', reason: null,
  })), nextOffset: null })
  const first = openCockpit()
  const artist = screen.getByRole('button', { name: 'Artist review' })
  await waitFor(() => expect(artist).toBeEnabled())
  fireEvent.click(artist)
  fireEvent.click(screen.getAllByTestId('curate-album-item')[1])
  first.unmount()
  openCockpit()
  await waitFor(() => expect(screen.getAllByTestId('curate-album-item')).toHaveLength(2))
  const restored = screen.getAllByTestId('curate-album-item')[1]
  expect(restored).toHaveAttribute('data-album-id', 'r17')
  expect(restored).toHaveAttribute('aria-pressed', 'true')
})

test('playback cancels an in-flight projection and suppresses further page reads', async () => {
  const { tracks, releases, raw } = reviewFixture()
  const props = { tracks, rawTracks: raw, releases, showToast: vi.fn(), onBackToLibrary: vi.fn() }
  let resolvePage!: (page: EnrichmentReviewPage) => void
  controller.engineClient.listEnrichmentReview.mockImplementationOnce(() => new Promise(resolve => { resolvePage = resolve }))
  const view = render(<UnifiedCurateCockpit {...props} isPlaying={false} />)
  await waitFor(() => expect(controller.engineClient.listEnrichmentReview).toHaveBeenCalledTimes(1))
  view.rerender(<UnifiedCurateCockpit {...props} isPlaying />)
  await act(async () => resolvePage({ items: [
    { releaseId: 'r2', trackId: 'r2-0', field: 'track_artist', status: 'needs_review', reason: null },
  ], nextOffset: 1 }))
  expect(controller.engineClient.listEnrichmentReview).toHaveBeenCalledTimes(1)
  expect(screen.getByRole('button', { name: 'Artist review' })).toBeDisabled()
  expect(screen.getAllByTestId('curate-album-item')).toHaveLength(23)
  vi.useFakeTimers()
  try {
    view.rerender(<UnifiedCurateCockpit {...props} isPlaying={false} />)
    await act(async () => vi.advanceTimersByTimeAsync(29_999))
    expect(controller.engineClient.listEnrichmentReview).toHaveBeenCalledTimes(1)
    await act(async () => vi.advanceTimersByTimeAsync(1))
    expect(screen.getByRole('button', { name: 'Artist review' })).toBeEnabled()
    expect(controller.engineClient.listEnrichmentReview).toHaveBeenCalledTimes(2)
    expect(controller.engineClient.listEnrichmentReview).toHaveBeenLastCalledWith({ offset: 0, limit: 200 })
  } finally {
    vi.useRealTimers()
  }
})

test('Stop Playback button replaces Bus Silent badge and unlocks Curate immediately without cooldown', async () => {
  const { tracks, releases, raw } = reviewFixture()
  const onStopPlayback = vi.fn(async () => {})
  const showToast = vi.fn()
  const props = { tracks, rawTracks: raw, releases, showToast, onBackToLibrary: vi.fn(), onStopPlayback }
  const view = render(<UnifiedCurateCockpit {...props} isPlaying />)
  const stopBtn = await screen.findByTestId('btn-stop-playback')
  expect(stopBtn).toHaveTextContent('Stop Playback')
  expect(screen.getByTestId('btn-stage-next')).toBeDisabled()
  expect(screen.getByTestId('btn-stage-next')).toHaveAttribute(
    'title',
    'Stop playback to load album evidence before saving',
  )
  expect(screen.getByTestId('btn-commit-album')).toBeDisabled()
  expect(screen.getByTestId('btn-commit-album')).toHaveAttribute(
    'title',
    'Stop playback to load album evidence before committing',
  )
  fireEvent.click(stopBtn)
  await waitFor(() => expect(onStopPlayback).toHaveBeenCalledTimes(1))
  expect(showToast).toHaveBeenCalledWith('Playback stopped — Curate is ready.')
  view.rerender(<UnifiedCurateCockpit {...props} isPlaying={false} />)
  expect(screen.queryByTestId('curate-transport-cooldown')).not.toBeInTheDocument()
  expect(screen.getByText('Engine Idle')).toBeInTheDocument()
  expect(screen.getByTestId('btn-stage-next')).toBeEnabled()
  expect(screen.getByTestId('btn-commit-album')).toBeEnabled()
})

test('Bus Cooldown (30s) displays after stopping and re-enables Stage/Commit after 30s', async () => {
  const { tracks, releases, raw } = reviewFixture()
  const props = { tracks, rawTracks: raw, releases, showToast: vi.fn(), onBackToLibrary: vi.fn() }
  const view = render(<UnifiedCurateCockpit {...props} isPlaying />)
  await screen.findByTestId('btn-stage-next')
  vi.useFakeTimers()
  try {
    view.rerender(<UnifiedCurateCockpit {...props} isPlaying={false} />)
    expect(screen.getByTestId('curate-transport-cooldown')).toHaveTextContent('Bus Cooldown (30s)')
    expect(screen.getByTestId('btn-stage-next')).toBeDisabled()
    expect(screen.getByTestId('btn-commit-album')).toBeDisabled()
    await act(async () => vi.advanceTimersByTimeAsync(29_999))
    expect(screen.getByTestId('curate-transport-cooldown')).toBeInTheDocument()
    expect(screen.getByTestId('btn-commit-album')).toBeDisabled()
    await act(async () => vi.advanceTimersByTimeAsync(1))
    expect(screen.getByText('Engine Idle')).toBeInTheDocument()
    expect(screen.getByTestId('btn-stage-next')).toBeEnabled()
    expect(screen.getByTestId('btn-commit-album')).toBeEnabled()
  } finally {
    vi.useRealTimers()
  }
})

test('idle Commit Album fetches album evidence on demand when detail has not loaded yet', async () => {
  const { tracks, releases, raw } = reviewFixture()
  const fileTracks = raw.map(track => ({
    ...track,
    filePath: `C:/fixture/${track.id}.flac`,
    storageMountId: 'disk',
    format: 'FLAC' as const,
  }))
  const detail = {
    releaseId: 'r0',
    rawTitle: 'Fixture 00',
    rawArtist: 'Ensemble',
    rawAlbumArtist: 'Ensemble',
    rawYear: 2004,
    rawComposer: 'Composer',
    rawGenre: 'Soundtrack',
    status: 'needs_review',
    provider: null,
    externalReleaseId: null,
    distance: null,
    runnerUpDistance: null,
    vetoes: [],
    proposal: null,
    overlays: [],
    tracks: fileTracks.filter(t => t.releaseId === 'r0').map(t => ({
      trackId: t.id,
      title: t.title,
      artist: t.artistCredit,
    })),
    artworkStatus: null,
    artworkSource: null,
    artworkWidth: null,
    artworkHeight: null,
    artworkTrace: [],
    userActions: [],
    decisionRevision: 'rev',
    sourceSignature: 'sig',
  } as unknown as EngineEnrichmentAlbumDetail
  let resolveInitialDetail!: (value: EngineEnrichmentAlbumDetail | null) => void
  controller.engineClient.getEnrichmentAlbumDetail
    .mockImplementationOnce(() => new Promise(resolve => { resolveInitialDetail = resolve }))
    .mockResolvedValueOnce(detail)
  controller.engineClient.saveEnrichmentDecisions.mockResolvedValue(detail)
  controller.engineClient.saveCurateDraft.mockResolvedValue({ revision: 1 })
  controller.engineClient.dryRunCurateDraft.mockResolvedValue({
    applyAvailable: true,
    readOnly: false,
    approvalHash: 'hash',
  })
  controller.engineClient.approveCurateDraft.mockResolvedValue({
    jobId: 'job',
    draftId: 'curate_r0-1',
    status: 'approved_waiting_idle',
  })
  Object.assign(controller.engineClient, { listCurateDrafts: vi.fn().mockResolvedValue([]) })
  const showToast = vi.fn()
  render(
    <UnifiedCurateCockpit
      tracks={tracks}
      rawTracks={fileTracks}
      releases={releases}
      showToast={showToast}
      onBackToLibrary={vi.fn()}
    />,
  )
  const cell = await screen.findByTestId('track-cell-1-selected')
  fireEvent.click(within(cell).getByTitle('Edit Title'))
  fireEvent.change(within(cell).getByPlaceholderText('Edit title'), { target: { value: 'On demand title' } })
  fireEvent.click(within(cell).getByText('Save'))
  fireEvent.click(screen.getByTestId('btn-commit-album'))
  await waitFor(() => expect(controller.engineClient.saveEnrichmentDecisions).toHaveBeenCalled())
  expect(controller.engineClient.getEnrichmentAlbumDetail.mock.calls.length).toBeGreaterThanOrEqual(2)
  expect(controller.engineClient.getEnrichmentAlbumDetail.mock.invocationCallOrder[1])
    .toBeLessThan(controller.engineClient.saveEnrichmentDecisions.mock.invocationCallOrder[0])
  expect(showToast).not.toHaveBeenCalledWith(expect.stringContaining('Album evidence has not loaded'))
  await act(async () => resolveInitialDetail(null))
})

test('overlay-merged catalog refresh does not flash Local metadata changed alert for anchored album', async () => {
  const { tracks, releases, raw } = reviewFixture()
  const rawAlbumTracks = raw.filter(t => t.releaseId === 'r0')
  const detail = {
    releaseId: 'r0',
    rawTitle: 'Fixture 00',
    rawArtist: 'Ensemble',
    rawAlbumArtist: 'Ensemble',
    rawYear: 2004,
    rawComposer: 'Composer',
    rawGenre: 'Soundtrack',
    status: 'needs_review',
    provider: 'wikimedia',
    externalReleaseId: null,
    distance: 0.06,
    runnerUpDistance: null,
    vetoes: [],
    proposal: null,
    overlays: [
      {
        entityType: 'track',
        entityId: 'r0-0',
        fieldName: 'track_artist',
        valueText: 'Auto Singer',
        origin: 'auto',
      },
    ],
    tracks: rawAlbumTracks.map(t => ({
      trackId: t.id,
      title: t.title,
      artist: t.artistCredit,
    })),
    artworkStatus: null,
    artworkSource: null,
    artworkWidth: null,
    artworkHeight: null,
    artworkTrace: [],
    userActions: [],
    decisionRevision: 'rev-1',
    sourceSignature: 'sig-1',
  } as unknown as EngineEnrichmentAlbumDetail
  controller.engineClient.getEnrichmentAlbumDetail.mockResolvedValue(detail)
  const props = { tracks, rawTracks: raw, releases, showToast: vi.fn(), onBackToLibrary: vi.fn() }
  const view = render(<UnifiedCurateCockpit {...props} />)

  const cell = await screen.findByTestId('track-cell-1-selected')
  await waitFor(() => expect(screen.getByTestId('track-cell-0-selected')).toHaveTextContent('Auto Singer'))
  fireEvent.click(within(cell).getByTitle('Edit Title'))
  fireEvent.change(within(cell).getByPlaceholderText('Edit title'), { target: { value: 'Manual Title' } })
  fireEvent.click(within(cell).getByText('Save'))
  expect(screen.getByTestId('track-cell-1-selected')).toHaveTextContent('Manual Title')

  // Simulate a catalog.changed refresh delivering overlay-merged values from the engine.
  const overlayMergedReleases = releases.map(rel =>
    rel.id === 'r0' ? { ...rel, title: 'Overlay Merged Album Title' } : rel,
  )
  const overlayMergedRawTracks = raw.map(track =>
    track.id === 'r0-0' ? { ...track, artistCredit: 'Auto Singer' } : track,
  )
  await act(async () => {
    view.rerender(
      <UnifiedCurateCockpit
        {...props}
        releases={overlayMergedReleases}
        rawTracks={overlayMergedRawTracks}
      />,
    )
  })

  expect(screen.queryByText(/Local metadata changed since this draft was saved/i)).not.toBeInTheDocument()
  expect(screen.getByTestId('track-cell-1-selected')).toHaveTextContent('Manual Title')
  expect(screen.getByTestId('track-cell-0-selected')).toHaveTextContent('Auto Singer')
})

test('album journey finds a song and stages only the connected Wikimedia credit', async () => {
  const { tracks, releases, raw } = reviewFixture()
  const detail = {
    releaseId: 'r0',
    rawTitle: 'Fixture 00',
    rawArtist: 'Ensemble',
    status: 'needs_review',
    proposal: null,
    overlays: [],
    vetoes: [],
    artworkTrace: [],
    userActions: [],
    decisionRevision: 'rev',
    sourceSignature: 'sig',
    tracks: raw
      .filter((t) => t.releaseId === 'r0')
      .map((t) => ({
        trackId: t.id,
        title: t.title,
        artist: t.artistCredit,
        wikimediaCredit:
          t.id === 'r0-7'
            ? {
                trackId: t.id,
                title: t.title,
                artist: 'Guest singer',
                sourceUrl: 'https://en.wikipedia.org/wiki/Example',
              }
            : undefined,
      })),
  } as unknown as EngineEnrichmentAlbumDetail
  controller.engineClient.getEnrichmentAlbumDetail.mockResolvedValue(detail)
  controller.engineClient.saveEnrichmentDecisions.mockResolvedValue({ ...detail, lastDecisionId: 'new' })
  const props = {
    albumFirst: true,
    tracks,
    rawTracks: raw,
    releases,
    showToast: vi.fn(),
    onBackToLibrary: vi.fn(),
  }
  const view = render(<UnifiedCurateCockpit {...props} />)
  fireEvent.change(screen.getByRole('searchbox'), { target: { value: 'Overture' } })
  fireEvent.click(await screen.findByText('Fixture 00'))
  await waitFor(() => expect(controller.engineClient.getEnrichmentAlbumDetail).toHaveBeenCalled())
  expect(screen.queryByText(/Wikimedia \d+\//)).toBeNull()
  view.rerender(<UnifiedCurateCockpit {...props} recommendationPaired />)
  fireEvent.click(await screen.findByText(/Wikimedia 1\//))
  expect(controller.engineClient.saveEnrichmentDecisions).not.toHaveBeenCalled()
  fireEvent.click(screen.getByRole('button', { name: 'Apply 1 change' }))
  await waitFor(() => expect(controller.engineClient.saveEnrichmentDecisions).toHaveBeenCalled())
  expect(controller.engineClient.saveEnrichmentDecisions.mock.calls[0][0].changes).toEqual([
    { trackId: 'r0-7', field: 'track_artist', operation: 'set', value: 'Guest singer', selectionSource: 'wikimedia' },
  ])
  await screen.findByText(/Fixture 00 saved in Cadence/)
  expect(controller.engineClient.approveCurateDraft).not.toHaveBeenCalled()
})

test('source preview keeps manual choices and leaves absent and inferred credits alone', async () => {
  const { tracks, releases, raw } = reviewFixture()
  const detail = {
    releaseId: 'r0',
    status: 'needs_review',
    rawTitle: 'Fixture 00',
    rawArtist: 'Ensemble',
    decisionRevision: '1',
    sourceSignature: 'sig',
    artworkTrace: [],
    userActions: [],
    overlays: [],
    vetoes: [],
    tracks: raw
      .filter((t) => t.releaseId === 'r0')
      .map((t) => ({ trackId: t.id, title: t.title, artist: t.artistCredit })),
    proposal: {
      provider: 'apple_music',
      album: 'Deluxe',
      year: 2005,
      tracks: [
        { localTrackId: 'r0-0', candidateArtist: 'Do not infer', creditProvenance: 'release_inferred' },
        { localTrackId: 'r0-1', candidateTitle: 'New movement', candidateArtist: '   ' },
      ],
    },
  } as unknown as EngineEnrichmentAlbumDetail
  controller.engineClient.getEnrichmentAlbumDetail.mockResolvedValue(detail)
  const view = render(
    <UnifiedCurateCockpit
      albumFirst
      initialSelectedAlbumId="r0"
      tracks={tracks}
      rawTracks={raw}
      releases={releases}
      showToast={vi.fn()}
      onBackToLibrary={vi.fn()}
    />,
  )
  await screen.findByRole('button', { name: /Apple Music \d+\// })
  fireEvent.click(screen.getByRole('button', { name: 'Album title album' }))
  fireEvent.change(screen.getByLabelText('Edit Album title'), { target: { value: 'My edition' } })
  fireEvent.click(screen.getByRole('button', { name: 'Apply' }))
  fireEvent.click(screen.getByRole('button', { name: /Apple Music \d+\// }))
  expect(controller.engineClient.saveEnrichmentDecisions).not.toHaveBeenCalled()
  fireEvent.click(screen.getByText('Undo last edit'))
  expect(screen.queryByText('New movement')).toBeNull()
  fireEvent.click(screen.getByRole('button', { name: /Apple Music \d+\// }))
  expect(screen.getAllByText('My edition').length).toBeGreaterThan(0)
  expect(screen.getByText('New movement')).toBeTruthy()
  expect(screen.getByText('2005')).toBeTruthy()
  expect(screen.queryByText('Do not infer')).toBeNull()
  expect(controller.engineClient.saveEnrichmentDecisions).not.toHaveBeenCalled()

  // Compare sources matrix allows cherry-picking back to Local
  fireEvent.click(screen.getByRole('button', { name: 'Compare sources' }))
  const localTitleBtn = screen.getByRole('button', { name: 'Fixture 00' })
  expect(localTitleBtn.getAttribute('aria-pressed')).toBe('false')
  fireEvent.click(localTitleBtn)
  expect(screen.getByRole('button', { name: 'Fixture 00' }).getAttribute('aria-pressed')).toBe('true')
  fireEvent.click(screen.getByRole('button', { name: 'Compare sources' }))

  // Find another match expands inline (no nested modal dialog)
  const findMatchBtn = screen.getByRole('button', { name: 'Find another match' })
  fireEvent.click(findMatchBtn)
  expect(screen.queryByRole('dialog')).toBeNull()
  expect(findMatchBtn.getAttribute('aria-expanded')).toBe('true')
  expect(screen.getByLabelText('Album link')).toBeTruthy()
  expect(screen.getByLabelText('Album')).toBeTruthy()
  expect(screen.getByLabelText('Composer')).toBeTruthy()
  expect(screen.getByLabelText('Year')).toBeTruthy()
  expect(screen.getByRole('button', { name: 'Search providers' })).toBeTruthy()
  expect(screen.getByText('New movement')).toBeTruthy()
  fireEvent.click(findMatchBtn)
  expect(findMatchBtn.getAttribute('aria-expanded')).toBe('false')
  expect(screen.queryByLabelText('Album link')).toBeNull()
  view.unmount()
})

test('source strip switches values between providers while preserving manual edits', async () => {
  const { tracks, releases, raw } = reviewFixture()
  const detail = {
    releaseId: 'r0',
    status: 'needs_review',
    rawTitle: 'Fixture 00',
    rawArtist: 'Ensemble',
    rawYear: 2004,
    decisionRevision: '1',
    sourceSignature: 'sig',
    artworkTrace: [],
    userActions: [],
    overlays: [],
    vetoes: [],
    tracks: raw
      .filter((t) => t.releaseId === 'r0')
      .map((t) => ({ trackId: t.id, title: t.title, artist: t.artistCredit })),
    proposal: {
      provider: 'apple_music',
      album: 'Apple Edition',
      year: 2005,
      tracks: [
        { localTrackId: 'r0-0', candidateTitle: 'Apple Track One', candidateArtist: 'Apple Singer' },
      ],
    },
  } as unknown as EngineEnrichmentAlbumDetail
  controller.engineClient.getEnrichmentAlbumDetail.mockResolvedValue(detail)
  const view = render(
    <UnifiedCurateCockpit
      albumFirst
      initialSelectedAlbumId="r0"
      tracks={tracks}
      rawTracks={raw}
      releases={releases}
      showToast={vi.fn()}
      onBackToLibrary={vi.fn()}
      recommendationPaired
    />,
  )
  await screen.findByRole('button', { name: /Apple Music \d+\// })
  // Make a manual edit to Album title
  fireEvent.click(screen.getByRole('button', { name: 'Album title album' }))
  fireEvent.change(screen.getByLabelText('Edit Album title'), { target: { value: 'Manual Title' } })
  fireEvent.click(screen.getByRole('button', { name: 'Apply' }))

  // Clicking Apple Music applies Apple year/track while preserving Manual Title
  fireEvent.click(screen.getByRole('button', { name: /Apple Music \d+\// }))
  expect(screen.getAllByText('Manual Title').length).toBeGreaterThan(0)
  expect(screen.getByText('2005')).toBeTruthy()
  expect(screen.getByText('Apple Track One')).toBeTruthy()

  // Clicking Cadence reverts non-manual provider fields back to Cadence baseline while preserving Manual Title
  fireEvent.click(screen.getByRole('button', { name: /Cadence \d+\// }))
  expect(screen.getAllByText('Manual Title').length).toBeGreaterThan(0)
  expect(screen.queryByText('2005')).toBeNull()
  expect(screen.queryByText('Apple Track One')).toBeNull()
  expect(screen.queryByText('Apple Singer')).toBeNull()
  expect(screen.getByText('2004')).toBeTruthy()
  expect(screen.getByText(raw.find((t) => t.id === 'r0-0')!.title)).toBeTruthy()

  // Clicking Apple Music again re-applies Apple fields while preserving Manual Title
  fireEvent.click(screen.getByRole('button', { name: /Apple Music \d+\// }))
  expect(screen.getAllByText('Manual Title').length).toBeGreaterThan(0)
  expect(screen.getByText('2005')).toBeTruthy()
  expect(screen.getByText('Apple Track One')).toBeTruthy()
  expect(controller.engineClient.saveEnrichmentDecisions).not.toHaveBeenCalled()
  view.unmount()
})
test('clicking Original in inline track editor applies raw file tag over a saved overlay', async () => {
  const { tracks, releases, raw } = reviewFixture()
  const rawWithArtist = raw.map((t) =>
    t.id === 'r0-0' ? { ...t, artistCredit: 'Raw File Singer' } : t,
  )
  const tracksWithArtist = tracks.map((t) =>
    t.id === 'r0-0' ? { ...t, artistCredit: 'Raw File Singer' } : t,
  )
  const detail = {
    releaseId: 'r0',
    status: 'needs_review',
    rawTitle: 'Fixture 00',
    rawArtist: 'Ensemble',
    rawYear: 2004,
    decisionRevision: '1',
    sourceSignature: 'sig',
    artworkTrace: [],
    userActions: [],
    overlays: [
      {
        entityType: 'track',
        entityId: 'r0-0',
        fieldName: 'track_artist',
        valueText: 'Overlay Singer',
        origin: 'auto',
      },
    ],
    vetoes: [],
    tracks: rawWithArtist
      .filter((t) => t.releaseId === 'r0')
      .map((t) => ({ trackId: t.id, title: t.title, artist: t.artistCredit })),
    proposal: {
      provider: 'apple_music',
      tracks: [{ localTrackId: 'r0-0', candidateArtist: 'Overlay Singer' }],
    },
  } as unknown as EngineEnrichmentAlbumDetail
  controller.engineClient.getEnrichmentAlbumDetail.mockResolvedValue(detail)
  const view = render(
    <UnifiedCurateCockpit
      albumFirst
      initialSelectedAlbumId="r0"
      tracks={tracksWithArtist}
      rawTracks={rawWithArtist}
      releases={releases}
      showToast={vi.fn()}
      onBackToLibrary={vi.fn()}
    />,
  )
  await screen.findByRole('button', { name: /Apple Music \d+\// })
  fireEvent.click(screen.getByRole('button', { name: 'All tracks (8)' }))
  fireEvent.click(screen.getByRole('button', { name: 'Edit track 1' }))
  fireEvent.click(screen.getByRole('button', { name: /Original.*Raw File Singer/ }))
  expect(screen.getByText('Raw File Singer')).toBeTruthy()
  expect((screen.getByRole('button', { name: 'Apply 1 change' }) as HTMLButtonElement).disabled).toBe(false)
  view.unmount()
})

test('editing first track on an album with zero initial changes keeps all tracks visible', async () => {
  const { tracks, releases, raw } = reviewFixture()
  const rawWithArtists = raw.map((t) =>
    t.releaseId === 'r0' && !t.artistCredit ? { ...t, artistCredit: 'Existing Singer' } : t,
  )
  const tracksWithArtists = tracks.map((t) =>
    t.releaseId === 'r0' && !t.artistCredit ? { ...t, artistCredit: 'Existing Singer' } : t,
  )
  const detail = {
    releaseId: 'r0',
    status: 'needs_review',
    rawTitle: 'Fixture 00',
    rawArtist: 'Ensemble',
    rawYear: 2004,
    decisionRevision: '1',
    sourceSignature: 'sig',
    artworkTrace: [],
    userActions: [],
    overlays: [],
    vetoes: [],
    tracks: rawWithArtists
      .filter((t) => t.releaseId === 'r0')
      .map((t) => ({ trackId: t.id, title: t.title, artist: t.artistCredit })),
    proposal: null,
  } as unknown as EngineEnrichmentAlbumDetail
  controller.engineClient.getEnrichmentAlbumDetail.mockResolvedValue(detail)
  const view = render(
    <UnifiedCurateCockpit
      albumFirst
      initialSelectedAlbumId="r0"
      tracks={tracksWithArtists}
      rawTracks={rawWithArtists}
      releases={releases}
      showToast={vi.fn()}
      onBackToLibrary={vi.fn()}
    />,
  )
  // Default tab should be All tracks (8) with Changed (0)
  await screen.findByRole('button', { name: 'Changed (0)' })
  expect(screen.getByRole('button', { name: 'All tracks (8)' })).toBeTruthy()
  expect(screen.getByRole('button', { name: 'Edit track 1' })).toBeTruthy()
  expect(screen.getByRole('button', { name: 'Edit track 2' })).toBeTruthy()

  // Edit track 1
  fireEvent.click(screen.getByRole('button', { name: 'Edit track 1' }))
  fireEvent.change(screen.getByLabelText('Edit Track artist'), { target: { value: 'Edited Singer' } })
  fireEvent.click(screen.getByRole('button', { name: 'Apply' }))

  // Changed increments to 1, and track 2 remains visible
  expect(screen.getByRole('button', { name: 'Changed (1)' })).toBeTruthy()
  expect(screen.getByText('Edited Singer')).toBeTruthy()
  expect(screen.getByRole('button', { name: 'Edit track 2' })).toBeTruthy()

  // Switching to Changed (1) shows only the changed track and hides empty state confusion
  fireEvent.click(screen.getByRole('button', { name: 'Changed (1)' }))
  expect(screen.queryByRole('button', { name: 'Edit track 2' })).toBeNull()
  expect(screen.getByRole('button', { name: 'Edit track 1' })).toBeTruthy()
  view.unmount()
})

test('album browsing does not read details while playback is busy', async () => {
  const { tracks, releases, raw } = reviewFixture()
  render(
    <UnifiedCurateCockpit
      isPlaying
      albumFirst
      tracks={tracks}
      rawTracks={raw}
      releases={releases}
      showToast={vi.fn()}
      onBackToLibrary={vi.fn()}
    />,
  )
  fireEvent.click(screen.getByText('All albums'))
  fireEvent.click(await screen.findByText('Fixture 00'))
  fireEvent.click(await screen.findByText('Find another match'))
  expect((screen.getByRole('button', { name: 'Search providers' }) as HTMLButtonElement).disabled).toBe(true)
  expect(controller.engineClient.getEnrichmentAlbumDetail).not.toHaveBeenCalled()
  expect(controller.engineClient.listEnrichmentReview).not.toHaveBeenCalled()
})

test('album review displays full root-level folder path and falls back to track filePath', async () => {
  const { tracks, releases, raw } = reviewFixture()
  const fullFolder = 'E:\\Music\\Tamil\\Devendhran\\Uzhaithu Vazha Vendum'
  const releasesWithFolder = releases.map((r) =>
    r.id === 'r0' ? { ...r, folderPath: fullFolder } : r,
  )
  const rawWithFolder = raw.map((t) =>
    t.releaseId === 'r0' ? { ...t, folderPath: fullFolder } : t,
  )
  const view1 = render(
    <UnifiedCurateCockpit
      albumFirst
      initialSelectedAlbumId="r0"
      tracks={tracks}
      rawTracks={rawWithFolder}
      releases={releasesWithFolder}
      showToast={vi.fn()}
      onBackToLibrary={vi.fn()}
    />,
  )
  const folderEl1 = await screen.findByTestId('album-review-folder-path')
  expect(folderEl1.textContent).toBe(fullFolder)
  expect(folderEl1.getAttribute('title')).toBe(fullFolder)
  view1.unmount()

  const derivedFolder = '/mnt/nas/Tamil/Devendhran/Uzhaithu Vazha Vendum'
  const releasesWithoutFolder = releases.map((r) =>
    r.id === 'r0' ? { ...r, folderPath: undefined } : r,
  )
  const rawWithFilePath = raw.map((t) =>
    t.releaseId === 'r0'
      ? { ...t, folderPath: undefined, filePath: `${derivedFolder}/01.wav` }
      : t,
  )
  const view2 = render(
    <UnifiedCurateCockpit
      albumFirst
      initialSelectedAlbumId="r0"
      tracks={tracks}
      rawTracks={rawWithFilePath}
      releases={releasesWithoutFolder}
      showToast={vi.fn()}
      onBackToLibrary={vi.fn()}
    />,
  )
  const folderEl2 = await screen.findByTestId('album-review-folder-path')
  expect(folderEl2.textContent).toBe(derivedFolder)
  expect(folderEl2.getAttribute('title')).toBe(derivedFolder)
  view2.unmount()
})

test('stale saved draft baseline does not block Apply button in album review', async () => {
  const { tracks, releases, raw } = reviewFixture()
  const rawAlbumTracks = raw.filter((t) => t.releaseId === 'r0')
  saveUiCurateDraft(
    'r0',
    {
      version: 1,
      baseline: 'stale-baseline-that-does-not-match',
      staged: false,
      fields: {
        albumTitle: { selected: 'Updated Album Title', userOverridden: true, source: 'local_fallback', confidence: 1 },
        albumArtist: { selected: 'Ensemble', source: 'local_fallback', confidence: 1 },
        composer: { selected: 'Composer', source: 'local_fallback', confidence: 1 },
        year: { selected: 2004, source: 'local_fallback', confidence: 1 },
        coverArt: { selected: '', source: 'local_fallback', confidence: 1 },
        genre: { selected: 'Soundtrack', source: 'local_fallback', confidence: 1 },
      },
      tracks: rawAlbumTracks.map((t) => ({
        trackId: t.id,
        matchedTitle: t.title,
        matchedArtists: t.artistCredit || '',
        source: 'local_fallback',
        confidence: 1,
      })),
    },
    'test',
    'synthetic',
  )
  const detail = {
    releaseId: 'r0',
    status: 'needs_review',
    rawTitle: 'Fixture 00',
    rawArtist: 'Ensemble',
    rawAlbumArtist: 'Ensemble',
    rawYear: 2004,
    rawComposer: 'Composer',
    rawGenre: 'Soundtrack',
    decisionRevision: 'rev-1',
    sourceSignature: 'sig-1',
    artworkTrace: [],
    userActions: [],
    overlays: [],
    vetoes: [],
    tracks: rawAlbumTracks.map((t) => ({ trackId: t.id, title: t.title, artist: t.artistCredit })),
    proposal: null,
  } as unknown as EngineEnrichmentAlbumDetail
  controller.engineClient.getEnrichmentAlbumDetail.mockResolvedValue(detail)

  const view = render(
    <UnifiedCurateCockpit
      albumFirst
      initialSelectedAlbumId="r0"
      tracks={tracks}
      rawTracks={raw}
      releases={releases}
      showToast={vi.fn()}
      onBackToLibrary={vi.fn()}
    />,
  )

  const applyBtn = (await screen.findByRole('button', { name: /Apply \d+ changes?/i })) as HTMLButtonElement
  await waitFor(() => expect(applyBtn.disabled).toBe(false))
  expect(screen.queryByText(/Resolve draft in Advanced/i)).toBeNull()
  view.unmount()
})

test('Apple Music then Apply preserves six split movements and saves only previewed album changes', async () => {
  const { releases, raw } = reviewFixture()
  const tracks = raw.slice(0, 6).map((t, i) => ({ ...t, title: 'Alli Arjuna Movement ' + (i + 1), artistCredit: 'Unknown Artist' }))
  const detail = {
    releaseId: 'r0', status: 'needs_review', rawTitle: 'Fixture 00', rawArtist: 'Ensemble',
    decisionRevision: '1', sourceSignature: 'sig', artworkTrace: [], userActions: [], overlays: [], vetoes: [],
    tracks: tracks.map(t => ({ trackId: t.id, title: t.title, artist: t.artistCredit })),
    proposal: {
      provider: 'apple_music', album: 'Deluxe',
      tracks: tracks.map(t => ({ localTrackId: t.id, candidateTitle: 'Alli Arjuna', candidateArtist: 'Combined cast' })),
    },
  } as unknown as EngineEnrichmentAlbumDetail
  controller.engineClient.getEnrichmentAlbumDetail.mockResolvedValue(detail)
  controller.engineClient.saveEnrichmentDecisions.mockResolvedValue({ ...detail, lastDecisionId: 'new' })
  render(<UnifiedCurateCockpit albumFirst initialSelectedAlbumId="r0" tracks={tracks} rawTracks={tracks}
    releases={releases} showToast={vi.fn()} onBackToLibrary={vi.fn()} />)
  fireEvent.click(await screen.findByRole('button', { name: /Apple Music \d+\// }))
  expect(screen.getByText(/Shared recording or duration conflict/)).toBeTruthy()
  for (const track of tracks) expect(screen.getByText(track.title)).toBeTruthy()
  fireEvent.click(screen.getByRole('button', { name: 'Apply 1 change' }))
  await waitFor(() => expect(controller.engineClient.saveEnrichmentDecisions).toHaveBeenCalled())
  expect(controller.engineClient.saveEnrichmentDecisions.mock.calls[0][0].changes).toEqual([
    { field: 'album', value: 'Deluxe', operation: 'set', selectionSource: 'apple' },
  ])
})

test('a rescan cannot substitute another open review', async () => {
  const { tracks, releases, raw } = reviewFixture()
  controller.engineClient.getEnrichmentAlbumDetail.mockResolvedValue(null)
  const props = { albumFirst: true, initialSelectedAlbumId: 'r0', tracks, rawTracks: raw, releases,
    showToast: vi.fn(), onBackToLibrary: vi.fn() }
  const view = render(<UnifiedCurateCockpit {...props} />)
  await screen.findByRole('button', { name: 'Album title album' })
  view.rerender(<UnifiedCurateCockpit {...props} tracks={tracks.slice(8)} rawTracks={raw.slice(8)}
    releases={releases.slice(1)} />)
  await screen.findByText(/Album unavailable after refresh/)
  expect(screen.queryByRole('button', { name: 'Album title album' })).toBeNull()
  view.rerender(<UnifiedCurateCockpit {...props} />)
  await screen.findByRole('button', { name: 'Album title album' })
  expect(screen.getAllByText('Fixture 00').length).toBeGreaterThan(0)
})

test('filename titles preview before Apply and preserve credits', async () => {
  const { releases, raw } = reviewFixture()
  const tracks = raw.slice(0, 2).map((t, i) => ({ ...t, fileName: i ? 'Part.2.wav' : 'Part.1.wav', artistCredit: 'Singer' }))
  const detail = { releaseId: 'r0', rawTitle: 'Fixture 00', rawArtist: 'Ensemble', decisionRevision: 'r',
    sourceSignature: 's', overlays: [], vetoes: [], userActions: [], artworkTrace: [],
    tracks: tracks.map(t => ({ trackId: t.id, title: t.title, artist: t.artistCredit })) } as unknown as EngineEnrichmentAlbumDetail
  controller.engineClient.getEnrichmentAlbumDetail.mockResolvedValue(detail)
  controller.engineClient.saveEnrichmentDecisions.mockResolvedValue(detail)
  render(<UnifiedCurateCockpit albumFirst initialSelectedAlbumId="r0" tracks={tracks} rawTracks={tracks}
    releases={releases} showToast={vi.fn()} onBackToLibrary={vi.fn()} />)
  fireEvent.click(await screen.findByRole('button', { name: 'Use filenames as track titles' }))
  expect(await screen.findByText('Part.1')).toBeTruthy()
  expect(controller.engineClient.saveEnrichmentDecisions).not.toHaveBeenCalled()
  fireEvent.click(screen.getByRole('button', { name: 'Apply 2 changes' }))
  await waitFor(() => expect(controller.engineClient.saveEnrichmentDecisions).toHaveBeenCalled())
  expect(controller.engineClient.saveEnrichmentDecisions.mock.calls[0][0].changes).toEqual(tracks.map((t,i) =>
    ({ trackId: t.id, field: 'track_title', operation: 'set', value: 'Part.' + (i+1), selectionSource: 'filename' })))
})

test('filename titles preserve manual edits, punctuation, Unicode and missing filenames', async () => {
  const { releases, raw } = reviewFixture()
  const names = ['01 - கண்ணா (Live).FLAC', 'Part.2.mix.wav', 'No extension', 'ignored.wav']
  const tracks = raw.slice(0, 5).map((t, i) => ({
    ...t, fileName: names[i], filePath: i === 4 ? t.id : t.filePath, artistCredit: 'Singer',
  }))
  const detail = { releaseId: 'r0', rawTitle: 'Fixture 00', rawArtist: 'Ensemble', decisionRevision: 'r',
    sourceSignature: 's', overlays: [], vetoes: [], userActions: [], artworkTrace: [],
    tracks: tracks.map(t => ({ trackId: t.id, title: t.title, artist: t.artistCredit })) } as unknown as EngineEnrichmentAlbumDetail
  controller.engineClient.getEnrichmentAlbumDetail.mockResolvedValue(detail)
  controller.engineClient.saveEnrichmentDecisions.mockResolvedValue(detail)
  render(<UnifiedCurateCockpit albumFirst initialSelectedAlbumId="r0" tracks={tracks} rawTracks={tracks}
    releases={releases} showToast={vi.fn()} onBackToLibrary={vi.fn()} />)
  fireEvent.click(await screen.findByRole('button', { name: 'Edit track 4' }))
  fireEvent.click(screen.getByRole('button', { name: 'Track title' }))
  fireEvent.change(screen.getByLabelText('Edit Track title'), { target: { value: 'My corrected title' } })
  fireEvent.click(screen.getByRole('button', { name: 'Apply' }))
  fireEvent.click(screen.getByRole('button', { name: 'Use filenames as track titles' }))
  expect(screen.getByText('My corrected title')).toBeTruthy()
  expect(screen.getByRole('button', { name: 'Apply 4 changes' })).toBeTruthy()
  fireEvent.click(screen.getByRole('button', { name: 'Apply 4 changes' }))
  await waitFor(() => expect(controller.engineClient.saveEnrichmentDecisions).toHaveBeenCalled())
  expect(controller.engineClient.saveEnrichmentDecisions.mock.calls[0][0].changes).toEqual([
    { trackId: tracks[0].id, field: 'track_title', operation: 'set', value: '01 - கண்ணா (Live)', selectionSource: 'filename' },
    { trackId: tracks[1].id, field: 'track_title', operation: 'set', value: 'Part.2.mix', selectionSource: 'filename' },
    { trackId: tracks[2].id, field: 'track_title', operation: 'set', value: 'No extension', selectionSource: 'filename' },
    { trackId: tracks[3].id, field: 'track_title', operation: 'set', value: 'My corrected title', selectionSource: 'manual' },
  ])
})

test('Album Review inline play button plays single track and toggles pause', async () => {
  const { tracks, releases, raw } = reviewFixture()
  const playTrack = vi.fn<(track: { id: string }, queue: { id: string }[], release?: { id: string }) => Promise<void>>(async () => {})
  const togglePlayPause = vi.fn(async () => {})
  audioPlayerMock.current = {
    currentTrack: null,
    isPlaying: false,
    isPaused: false,
    pendingPlay: null,
    playTrack,
    togglePlayPause,
  }
  const view = render(
    <UnifiedCurateCockpit
      albumFirst
      initialSelectedAlbumId="r0"
      tracks={tracks}
      rawTracks={raw}
      releases={releases}
      showToast={vi.fn()}
      onBackToLibrary={vi.fn()}
    />,
  )
  fireEvent.click(await screen.findByRole('button', { name: /All tracks/i }))
  const playBtn = await screen.findByTestId('album-review-play-r0-0')
  expect(playBtn).toHaveAttribute('aria-label', 'Play track 1')
  fireEvent.click(playBtn)
  await waitFor(() => expect(playTrack).toHaveBeenCalledTimes(1))
  const [playedTrack, playedQueue, playedRelease] = playTrack.mock.calls[0]
  expect(playedTrack.id).toBe('r0-0')
  expect(playedQueue).toHaveLength(1)
  expect(playedQueue[0].id).toBe('r0-0')
  expect(playedRelease?.id).toBe('r0')

  // Once playing the same track, clicking toggles pause in place.
  audioPlayerMock.current = {
    ...audioPlayerMock.current,
    currentTrack: { id: 'r0-0' },
    isPlaying: true,
  }
  view.rerender(
    <UnifiedCurateCockpit
      albumFirst
      isPlaying
      initialSelectedAlbumId="r0"
      tracks={tracks}
      rawTracks={raw}
      releases={releases}
      showToast={vi.fn()}
      onBackToLibrary={vi.fn()}
    />,
  )
  const pauseBtn = await screen.findByTestId('album-review-play-r0-0')
  expect(pauseBtn).toHaveAttribute('aria-label', 'Pause track 1')
  fireEvent.click(pauseBtn)
  await waitFor(() => expect(togglePlayPause).toHaveBeenCalledTimes(1))
})

test('Apply changes succeeds during playback when album evidence is loaded without extra reads', async () => {
  const { tracks, releases, raw } = reviewFixture()
  const detail = {
    releaseId: 'r0', rawTitle: 'Fixture 00', rawArtist: 'Ensemble', rawAlbumArtist: 'Ensemble',
    rawYear: 2004, rawComposer: 'Composer', rawGenre: 'Soundtrack', status: 'needs_review',
    provider: null, externalReleaseId: null, distance: null, runnerUpDistance: null,
    vetoes: [], proposal: null, overlays: [], tracks: raw.filter(t => t.releaseId === 'r0').map(t => ({
      trackId: t.id, title: t.title, artist: t.artistCredit,
    })), artworkStatus: null, artworkSource: null, artworkWidth: null, artworkHeight: null,
    artworkTrace: [], userActions: [], decisionRevision: 'rev', sourceSignature: 'sig',
  } as unknown as EngineEnrichmentAlbumDetail
  controller.engineClient.getEnrichmentAlbumDetail.mockResolvedValue(detail)
  controller.engineClient.saveEnrichmentDecisions.mockResolvedValue(detail)
  const showToast = vi.fn()
  const props = {
    albumFirst: true,
    initialSelectedAlbumId: 'r0',
    tracks,
    rawTracks: raw,
    releases,
    showToast,
    onBackToLibrary: vi.fn(),
  }
  const view = render(<UnifiedCurateCockpit {...props} isPlaying={false} />)
  await waitFor(() => expect(controller.engineClient.getEnrichmentAlbumDetail).toHaveBeenCalledTimes(1))

  // Start playback after evidence is loaded.
  view.rerender(<UnifiedCurateCockpit {...props} isPlaying />)
  fireEvent.click(await screen.findByRole('button', { name: /All tracks/i }))
  fireEvent.click(await screen.findByRole('button', { name: 'Edit track 1' }))
  fireEvent.click(screen.getByRole('button', { name: 'Track title' }))
  fireEvent.change(screen.getByLabelText('Edit Track title'), { target: { value: 'Auditioned Title' } })
  fireEvent.click(screen.getByRole('button', { name: 'Apply' }))
  const applyBtn = screen.getByRole('button', { name: 'Apply 1 change' })
  expect(applyBtn).toBeEnabled()
  fireEvent.click(applyBtn)

  await waitFor(() => expect(controller.engineClient.saveEnrichmentDecisions).toHaveBeenCalledTimes(1))
  expect(controller.engineClient.getEnrichmentAlbumDetail).toHaveBeenCalledTimes(1)
  expect(controller.coreRefreshCatalog).not.toHaveBeenCalled()
  expect(showToast).toHaveBeenCalledWith(expect.stringContaining('syncs after playback stops'))
})

test('Commit Album queues commit during playback without extra detail or catalog reads', async () => {
  const { tracks, releases, raw } = reviewFixture()
  const fileTracks = raw.map(track => ({ ...track, filePath: `C:/fixture/${track.id}.flac`, storageMountId: 'disk', format: 'FLAC' as const }))
  const detail = {
    releaseId: 'r0', rawTitle: 'Fixture 00', rawArtist: 'Ensemble', rawAlbumArtist: 'Ensemble',
    rawYear: 2004, rawComposer: 'Composer', rawGenre: 'Soundtrack', status: 'needs_review',
    provider: null, externalReleaseId: null, distance: null, runnerUpDistance: null,
    vetoes: [], proposal: null, overlays: [], tracks: fileTracks.filter(t => t.releaseId === 'r0').map(t => ({
      trackId: t.id, title: t.title, artist: t.artistCredit,
    })), artworkStatus: null, artworkSource: null, artworkWidth: null, artworkHeight: null,
    artworkTrace: [], userActions: [], decisionRevision: 'rev', sourceSignature: 'sig',
  } as unknown as EngineEnrichmentAlbumDetail
  controller.engineClient.getEnrichmentAlbumDetail.mockResolvedValue(detail)
  controller.engineClient.saveEnrichmentDecisions.mockResolvedValue(detail)
  controller.engineClient.saveCurateDraft.mockResolvedValue({ revision: 1 })
  controller.engineClient.dryRunCurateDraft.mockResolvedValue({ applyAvailable: true, readOnly: false, approvalHash: 'hash' })
  controller.engineClient.approveCurateDraft.mockResolvedValue({ jobId: 'job', draftId: 'curate_r0-1', status: 'approved_waiting_idle' })
  const showToast = vi.fn()
  const props = { tracks, rawTracks: fileTracks, releases, showToast, onBackToLibrary: vi.fn() }
  const view = render(<UnifiedCurateCockpit {...props} isPlaying={false} />)
  await waitFor(() => expect(controller.engineClient.getEnrichmentAlbumDetail).toHaveBeenCalledTimes(1))

  view.rerender(<UnifiedCurateCockpit {...props} isPlaying />)
  const cell = await screen.findByTestId('track-cell-1-selected')
  fireEvent.click(within(cell).getByTitle('Edit Title'))
  fireEvent.change(within(cell).getByPlaceholderText('Edit title'), { target: { value: 'Queued Title' } })
  fireEvent.click(within(cell).getByText('Save'))
  const commitBtn = screen.getByTestId('btn-commit-album')
  expect(commitBtn).toBeEnabled()
  fireEvent.click(commitBtn)

  await waitFor(() => expect(controller.engineClient.approveCurateDraft).toHaveBeenCalledTimes(1))
  expect(controller.engineClient.getEnrichmentAlbumDetail).toHaveBeenCalledTimes(1)
  expect(controller.coreRefreshCatalog).not.toHaveBeenCalled()
  expect(showToast).toHaveBeenCalledWith(expect.stringContaining('after playback stops and 30s cooldown'))
})

test('albumChoices never renders valid overlay -> Unknown Artist / raw tag inversion', () => {
  const { releases, raw } = reviewFixture()
  const baseTrack = raw[0]
  const album = {
    id: 'boys',
    folderName: '/Boys',
    currentTitle: 'Boys',
    confidenceScore: 0.9,
    rawRelease: releases[0],
    rawTracks: [baseTrack],
    albumTitle: { local: 'Boys', selected: 'Boys', confidence: 0.9, source: 'local_fallback' },
    albumArtist: { local: 'Unknown Artist', selected: 'Unknown Artist', confidence: 0.3, source: 'local_fallback' },
    composer: { local: '', selected: '', confidence: 0.4, source: 'local_fallback' },
    year: { local: 2003, selected: 2003, confidence: 0.9, source: 'local_fallback' },
    genre: { local: '', selected: '', confidence: 0.4, source: 'local_fallback' },
    coverArt: { local: '', selected: '', confidence: 0.3, source: 'local_fallback' },
    tracks: [
      {
        trackId: baseTrack.id,
        trackNumber: 1,
        localTitle: 'Boom Boom -Shakakhan',
        localArtists: 'Unknown Artist',
        matchedTitle: 'Boom Boom -Shakakhan',
        matchedArtists: 'Unknown Artist',
        confidence: 0.9,
        source: 'local_fallback',
      },
    ],
  } as unknown as AlbumWorkItem
  const detail = {
    releaseId: 'boys',
    overlays: [
      { entityType: 'release', entityId: 'boys', fieldName: 'album_artist', valueText: 'A.R. Rahman' },
      { entityType: 'release', entityId: 'boys', fieldName: 'composer', valueText: 'A.R. Rahman' },
      { entityType: 'release', entityId: 'boys', fieldName: 'genre', valueText: 'Tamil' },
      { entityType: 'track', entityId: baseTrack.id, fieldName: 'track_title', valueText: 'Boom Boom' },
      { entityType: 'track', entityId: baseTrack.id, fieldName: 'track_artist', valueText: 'Udit Narayan & Sadhana Sargam' },
    ],
    tracks: [],
  } as unknown as EngineEnrichmentAlbumDetail
  const rows = albumChoices(album, null, null, detail)
  const byKey = (key: string) => rows.find(r => r.key === key)!
  expect(byKey('albumArtist').value).toBe('A.R. Rahman')
  expect(byKey('composer').value).toBe('A.R. Rahman')
  expect(byKey('genre').value).toBe('Tamil')
  expect(byKey('title').value).toBe('Boom Boom')
  expect(byKey('artists').value).toBe('Udit Narayan & Sadhana Sargam')
})

test('albumChoices excludes AI repeated medley singers on shared-conflict tracks, but keeps standalone tracks', () => {
  const { releases, raw } = reviewFixture()
  const t1 = { ...raw[0], id: 'm1', title: 'Kanna Kanna', artistCredit: 'Unknown Artist' }
  const t2 = { ...raw[1], id: 'm2', title: 'Vandhanam Vandhanam', artistCredit: 'Unknown Artist' }
  const t3 = { ...raw[2], id: 's1', title: 'Solo One', artistCredit: 'Unknown Artist' }
  const t4 = { ...raw[3], id: 's2', title: 'Solo Two', artistCredit: 'Unknown Artist' }
  const makeTrack = (t: typeof t1, idx: number, conflicted: boolean) => ({
    trackId: t.id,
    trackNumber: idx + 1,
    localTitle: t.title,
    localArtists: 'Unknown Artist',
    matchedTitle: t.title,
    matchedArtists: 'Unknown Artist',
    appleTitle: conflicted ? 'Alli Arjuna' : t.title,
    appleArtists: conflicted ? 'Haricharan, Bela Shende' : 'Solo Singer',
    aiTitle: t.title,
    aiArtists: conflicted ? 'Haricharan, Bela Shende' : 'Solo Singer',
    confidence: 0.7,
    source: 'local_fallback',
  })
  const album = {
    id: 'kt',
    folderName: '/KT',
    currentTitle: 'Kaaviyathalaivan',
    confidenceScore: 0.9,
    rawRelease: releases[0],
    rawTracks: [t1, t2, t3, t4],
    albumTitle: { local: 'Kaaviyathalaivan', selected: 'Kaaviyathalaivan', confidence: 0.9, source: 'local_fallback' },
    albumArtist: { local: 'A. R. Rahman', selected: 'A. R. Rahman', confidence: 0.9, source: 'local_fallback' },
    composer: { local: 'A. R. Rahman', selected: 'A. R. Rahman', confidence: 0.9, source: 'local_fallback' },
    year: { local: 2014, selected: 2014, confidence: 0.9, source: 'local_fallback' },
    genre: { local: 'Tamil', selected: 'Tamil', confidence: 0.9, source: 'local_fallback' },
    coverArt: { local: '', selected: '', confidence: 0.3, source: 'local_fallback' },
    tracks: [
      makeTrack(t1, 0, true),
      makeTrack(t2, 1, true),
      makeTrack(t3, 2, false),
      makeTrack(t4, 3, false),
    ],
  } as unknown as AlbumWorkItem
  const rows = albumChoices(album, null, null, null)
  const artistsRow = (id: string) => rows.find(r => r.trackId === id && r.key === 'artists')!
  expect(artistsRow('m1').options.apple).toBeUndefined()
  expect(artistsRow('m1').options.ai).toBeUndefined()
  expect(artistsRow('m1').heldProvider).toBe('ai')
  expect(artistsRow('m2').options.ai).toBeUndefined()
  expect(artistsRow('s1').options.ai).toBe('Solo Singer')
  expect(artistsRow('s2').options.ai).toBe('Solo Singer')
})

test('albumChoices populates Wikimedia release-level options when cached provider is wikimedia', () => {
  const { releases, raw } = reviewFixture()
  const album = {
    id: 'eok',
    folderName: '/EOK',
    currentTitle: 'Enga Ooru kaval Karan',
    confidenceScore: 0.9,
    rawRelease: releases[0],
    rawTracks: [raw[0]],
    albumTitle: { local: 'Enga Ooru kaval Karan', selected: 'Enga Ooru kaval Karan', confidence: 0.9, source: 'local_fallback' },
    albumArtist: { local: 'Ilaiyaraaja', selected: 'Ilaiyaraaja', confidence: 0.9, source: 'local_fallback' },
    composer: { local: 'Ilaiyaraaja', selected: 'Ilaiyaraaja', confidence: 0.9, source: 'local_fallback' },
    year: { local: 1988, selected: 1988, confidence: 0.9, source: 'local_fallback' },
    genre: { local: '', selected: '', confidence: 0.4, source: 'local_fallback' },
    coverArt: { local: '', selected: '', confidence: 0.3, source: 'local_fallback' },
    tracks: [],
  } as unknown as AlbumWorkItem
  const cached: CachedEnrichmentProposal = {
    releaseId: 'eok',
    status: 'needs_review',
    provider: 'wikimedia',
    albumTitle: 'Enga Ooru Kavakkaran',
    albumArtist: 'Ilaiyaraaja',
    composer: 'Ilaiyaraaja',
    year: 1988,
    genre: 'Tamil Film Soundtrack',
    reviewReleaseFields: [],
    tracksById: new Map(),
  }
  const rows = albumChoices(album, cached, null, null)
  const byKey = (key: string) => rows.find(r => r.key === key)!
  expect(byKey('albumTitle').options.wikimedia).toBe('Enga Ooru Kavakkaran')
  expect(byKey('albumArtist').options.wikimedia).toBe('Ilaiyaraaja')
  expect(byKey('composer').options.wikimedia).toBe('Ilaiyaraaja')
  expect(byKey('year').options.wikimedia).toBe('1988')
  expect(byKey('genre').options.wikimedia).toBe('Tamil Film Soundtrack')
})

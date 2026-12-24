import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { beforeEach, expect, test, vi } from 'vitest'
import type { EnrichmentReviewPage, EngineEnrichmentAlbumSummary } from '../../core/coreProtocol'
import { reviewFixture } from '../../test/enrichmentReviewFixture'
import { UnifiedCurateCockpit } from './UnifiedCurateCockpit'
import type { EngineEnrichmentAlbumDetail } from '../../core/coreProtocol'

const { controller } = vi.hoisted(() => ({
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
}))
vi.mock('../../context/EngineControllerContext', async importOriginal => ({
  ...await importOriginal<typeof import('../../context/EngineControllerContext')>(),
  useOptionalEngineController: () => controller,
}))

beforeEach(() => {
  localStorage.clear()
  vi.clearAllMocks()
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
    'Stop playback to unlock Curate (Bus Silent protects active/paused playback)',
  )
  expect(screen.getByTestId('btn-commit-album')).toBeDisabled()
  expect(screen.getByTestId('btn-commit-album')).toHaveAttribute(
    'title',
    'Stop playback to unlock Curate (Bus Silent protects active/paused playback)',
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
  expect(screen.queryByText(/Wikimedia · 1/)).toBeNull()
  view.rerender(<UnifiedCurateCockpit {...props} recommendationPaired />)
  fireEvent.click(await screen.findByText(/Wikimedia · 1/))
  expect(controller.engineClient.saveEnrichmentDecisions).not.toHaveBeenCalled()
  fireEvent.click(screen.getByText('Use Wikimedia'))
  fireEvent.click(screen.getByText('Review changes'))
  fireEvent.click(screen.getByText('Save in Cadence'))
  await waitFor(() => expect(controller.engineClient.saveEnrichmentDecisions).toHaveBeenCalled())
  expect(controller.engineClient.saveEnrichmentDecisions.mock.calls[0][0].changes).toEqual([
    { trackId: 'r0-7', field: 'track_artist', operation: 'set', value: 'Guest singer' },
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
  await screen.findByRole('button', { name: /Apple Music ·/ })
  fireEvent.click(screen.getByRole('button', { name: 'Album title album' }))
  fireEvent.change(screen.getByLabelText('Edit Album title'), { target: { value: 'My edition' } })
  fireEvent.click(screen.getByRole('button', { name: 'Apply' }))
  fireEvent.click(screen.getByRole('button', { name: /Apple Music ·/ }))
  fireEvent.click(screen.getByText('Use Apple Music'))
  fireEvent.click(screen.getByText('Undo last edit'))
  expect(screen.queryByText('New movement')).toBeNull()
  fireEvent.click(screen.getByRole('button', { name: /Apple Music ·/ }))
  fireEvent.click(screen.getByText('Use Apple Music'))
  fireEvent.click(screen.getByText('Review changes'))
  expect(screen.getAllByText('My edition').length).toBeGreaterThan(0)
  expect(screen.getByText('New movement')).toBeTruthy()
  expect(screen.getByText('2005')).toBeTruthy()
  expect(screen.queryByText('Do not infer')).toBeNull()
  expect(controller.engineClient.saveEnrichmentDecisions).not.toHaveBeenCalled()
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
  expect((screen.getByText('Search providers') as HTMLButtonElement).disabled).toBe(true)
  expect(controller.engineClient.getEnrichmentAlbumDetail).not.toHaveBeenCalled()
  expect(controller.engineClient.listEnrichmentReview).not.toHaveBeenCalled()
})

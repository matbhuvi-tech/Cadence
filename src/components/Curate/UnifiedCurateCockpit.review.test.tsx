import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { beforeEach, expect, test, vi } from 'vitest'
import type { EnrichmentReviewPage, EngineEnrichmentAlbumSummary } from '../../core/coreProtocol'
import { reviewFixture } from '../../test/enrichmentReviewFixture'
import { UnifiedCurateCockpit } from './UnifiedCurateCockpit'

const { controller } = vi.hoisted(() => ({
  controller: {
    state: { activeProfile: { engineId: 'test', libraryId: 'synthetic' } },
    subscribeEngineEvents: () => () => {},
    engineClient: {
      getEnrichmentStatus: vi.fn(async () => null),
      listEnrichmentAlbums: vi.fn(async (): Promise<EngineEnrichmentAlbumSummary[]> => []),
      listEnrichmentReview: vi.fn(async (): Promise<EnrichmentReviewPage> => ({ items: [], nextOffset: null })),
      getEnrichmentAlbumDetail: vi.fn(async () => null),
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

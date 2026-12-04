import { render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { expect, it, vi } from 'vitest'
import { CatalogView } from './CatalogView'
import { fetchReleases } from '../../services/api'
vi.mock('../../services/api', () => ({ fetchReleases: vi.fn(), fetchTracks: vi.fn(), getArtworkUrl: () => '' }))

it('loads and searches albums beyond the first 2,000 releases', async () => {
  const albums = Array.from({ length: 2051 }, (_, i) => ({ id: `${i}`, title: `Album ${i}`, artistCredit: 'Artist', folderPath: '', folderName: '', isCompilation: false, hasDsd: false, hasHighRes: false, hasFlac: true }))
  vi.mocked(fetchReleases).mockImplementation(async (_token, limit = 150, offset = 0) => albums.slice(offset, offset + limit))
  render(<CatalogView token="paging-test" onPlayRelease={vi.fn()} onQueueRelease={vi.fn()} onPlayTrack={vi.fn()} onQueueTrack={vi.fn()} />)
  await waitFor(() => expect(fetchReleases).toHaveBeenCalledTimes(11))
  await userEvent.type(screen.getByPlaceholderText(/search/i), 'Album 2050')
  expect(await screen.findByText('Album 2050')).toBeInTheDocument()
})

it('shows the first page while a later page loads and preserves it on failure', async () => {
  const albums = Array.from({ length: 200 }, (_, i) => ({ id: `${i}`, title: `Partial Album ${i}`, artistCredit: 'Artist', folderPath: '', folderName: '', isCompilation: false, hasDsd: false, hasHighRes: false, hasFlac: true }))
  let failPage!: (reason: Error) => void
  vi.mocked(fetchReleases).mockImplementation((_token, _limit, offset) => offset === 0
    ? Promise.resolve(albums)
    : new Promise((_resolve, reject) => { failPage = reject }))
  render(<CatalogView token="partial-test" onPlayRelease={vi.fn()} onQueueRelease={vi.fn()} onPlayTrack={vi.fn()} onQueueTrack={vi.fn()} />)
  expect(await screen.findByText('Partial Album 0')).toBeInTheDocument()
  expect(screen.getByText(/loading more albums/i)).toBeInTheDocument()
  failPage(new Error('offline'))
  expect(await screen.findByRole('alert')).toHaveTextContent(/could not be loaded/i)
  expect(screen.getByText('Partial Album 0')).toBeInTheDocument()
  expect(screen.getByRole('button', { name: /try again/i })).toBeInTheDocument()
})

it('does not show an old engine page after switching catalogs', async () => {
  let finishOld!: (albums: never[]) => void
  vi.mocked(fetchReleases).mockImplementation((token) => token === 'old-engine'
    ? new Promise(resolve => { finishOld = resolve })
    : Promise.resolve([{ id: 'new', title: 'New engine album', artistCredit: 'Artist', folderPath: '', folderName: '', isCompilation: false, hasDsd: false, hasHighRes: false, hasFlac: true }]))
  const props = { onPlayRelease: vi.fn(), onQueueRelease: vi.fn(), onPlayTrack: vi.fn(), onQueueTrack: vi.fn() }
  const view = render(<CatalogView token="old-engine" {...props} />)
  await waitFor(() => expect(finishOld).toBeDefined())
  view.rerender(<CatalogView token="new-engine" {...props} />)
  expect(await screen.findByText('New engine album')).toBeInTheDocument()
  finishOld([])
  await waitFor(() => expect(screen.getByText('New engine album')).toBeInTheDocument())
})

it('distinguishes an empty library from a search with no matches', async () => {
  vi.mocked(fetchReleases).mockResolvedValueOnce([])
  const props = { onPlayRelease: vi.fn(), onQueueRelease: vi.fn(), onPlayTrack: vi.fn(), onQueueTrack: vi.fn() }
  render(<CatalogView token="empty-library" {...props} />)
  expect(await screen.findByText(/this engine has no music yet/i)).toBeInTheDocument()
})

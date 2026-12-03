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

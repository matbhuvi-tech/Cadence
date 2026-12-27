import { render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { expect, it, vi } from 'vitest'
import { CatalogView } from './CatalogView'
import { fetchReleases, getArtworkUrl } from '../../services/api'
vi.mock('../../services/api', () => ({ fetchReleases: vi.fn(), fetchTracks: vi.fn(), getArtworkUrl: vi.fn(() => '') }))

it('opens matching performer tracks and plays or queues the chosen track', async () => {
  const user = userEvent.setup()
  const play = vi.fn().mockResolvedValue(true)
  const queue = vi.fn().mockResolvedValue(true)
  const toast = vi.fn()
  const release = { id: 'r', title: 'Soundtrack', artistCredit: 'Various', folderPath: '', folderName: '', isCompilation: false, hasDsd: false, hasHighRes: false, hasFlac: true, trackFacets: [{ performer: 'Singer & Guest' }, { performer: 'Another' }] }
  const track = (id: string, title: string, artistCredit: string) => ({ id, releaseId: 'r', filePath: id, fileName: id, title, artistCredit, albumTitle: 'Soundtrack', durationSecs: 120, format: 'FLAC', hasEmbeddedArt: false, isOnline: true })
  render(<CatalogView token="performer-view" engineKind="core" coreReleases={[release]} coreTracksByRelease={new Map([['r', [track('t1', 'First Song', 'Singer & Guest'), track('t2', 'Other Song', 'Another')]]])} onPlayRelease={vi.fn()} onQueueRelease={vi.fn()} onPlayTrack={play} onQueueTrack={queue} onTriggerToast={toast} />)
  await user.click(screen.getByRole('button', { name: 'Performers' }))
  await user.click(screen.getByRole('button', { name: /Singer 1 album/ }))
  expect(screen.getByText('First Song')).toBeInTheDocument()
  expect(screen.queryByText('Other Song')).not.toBeInTheDocument()
  await user.click(screen.getByRole('button', { name: 'Play First Song' }))
  expect(play).toHaveBeenCalledWith('t1')
  await waitFor(() => expect(toast).toHaveBeenCalledWith('Play request accepted: First Song'))
  expect(screen.queryByText('Play request accepted')).not.toBeInTheDocument()
  await user.click(screen.getByRole('button', { name: 'Add First Song to queue' }))
  expect(queue).toHaveBeenCalledWith('t1', false)
  await waitFor(() => expect(toast).toHaveBeenCalledWith('Added First Song to queue'))
  play.mockResolvedValueOnce(false)
  await user.click(screen.getByRole('button', { name: 'Play First Song' }))
  expect(await screen.findByRole('alert')).toHaveTextContent('Unable to play track.')
  play.mockRejectedValueOnce(new Error('offline'))
  await user.click(screen.getByRole('button', { name: 'Play First Song' }))
  expect(await screen.findByRole('alert')).toHaveTextContent('Unable to play track.')
  await user.click(screen.getByRole('button', { name: '← Performers' }))
  expect(screen.getByRole('button', { name: /Singer 1 album/ })).toBeInTheDocument()
})

it('loads and searches albums beyond the first 2,000 releases', async () => {
  const albums = Array.from({ length: 2051 }, (_, i) => ({ id: `${i}`, title: `Album ${i}`, artistCredit: 'Artist', folderPath: '', folderName: '', isCompilation: false, hasDsd: false, hasHighRes: false, hasFlac: true }))
  vi.mocked(fetchReleases).mockImplementation(async (_token, limit = 150, offset = 0) => albums.slice(offset, offset + limit))
  render(<CatalogView token="paging-test" onPlayRelease={vi.fn()} onQueueRelease={vi.fn()} onPlayTrack={vi.fn()} onQueueTrack={vi.fn()} />)
  await waitFor(() => expect(fetchReleases).toHaveBeenCalledTimes(11))
  await userEvent.type(screen.getByPlaceholderText(/search/i), 'Album 2050')
  await userEvent.click(screen.getByRole('button', {name: 'Albums'}))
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
  const { unmount } = render(<CatalogView token="empty-library" {...props} />)
  expect(await screen.findByText(/this engine has no music yet/i)).toBeInTheDocument()
  unmount()

  vi.mocked(fetchReleases).mockResolvedValueOnce([
    { id: '1', title: 'Blue Train', artistCredit: 'John Coltrane', folderPath: '', folderName: '', isCompilation: false, hasDsd: false, hasHighRes: false, hasFlac: true },
  ])
  render(<CatalogView token="populated-library" {...props} />)
  expect(await screen.findByText('Blue Train')).toBeInTheDocument()
  await userEvent.type(screen.getByPlaceholderText(/search/i), 'Nonexistent Album')
  await userEvent.click(screen.getByRole('button', {name: 'Albums'}))
  expect(await screen.findByText('No releases found')).toBeInTheDocument()
})

it('shows connect prompt when Core catalog is unavailable and incomplete notice on Core search miss', async () => {
  const props = { onPlayRelease: vi.fn(), onQueueRelease: vi.fn(), onPlayTrack: vi.fn(), onQueueTrack: vi.fn() }
  const { rerender } = render(
    <CatalogView
      token="core-disconnected"
      engineKind="core"
      coreCatalogAvailable={false}
      coreReleases={[]}
      {...props}
    />
  )
  expect(screen.getByText('Connect to load the library.')).toBeInTheDocument()
  expect(screen.queryByText(/this engine has no music yet/i)).not.toBeInTheDocument()
  expect(screen.queryByText('No releases found')).not.toBeInTheDocument()

  rerender(
    <CatalogView
      token="core-incomplete"
      engineKind="core"
      coreCatalogAvailable={true}
      coreCatalogIncomplete={true}
      coreCatalogLoading={false}
      coreReleases={[
        { id: 'c1', title: 'Kind of Blue', artistCredit: 'Miles Davis', folderPath: '', folderName: '', isCompilation: false, hasDsd: false, hasHighRes: false, hasFlac: true },
      ]}
      {...props}
    />
  )
  await userEvent.type(screen.getByPlaceholderText(/search/i), 'Nonexistent Core Album')
  expect(await screen.findByText('Results may be incomplete')).toBeInTheDocument()
  expect(screen.queryByText('No releases found')).not.toBeInTheDocument()
})

it('shows matches beyond 60 in grouped Tracks, preserving play and queue targets', async () => {
  const release = {id:'r',title:'Soundtrack',artistCredit:'Composer',folderPath:'',folderName:'',isCompilation:false,hasDsd:false,hasHighRes:false,hasFlac:true}
  const tracks = Array.from({length:150},(_,i)=>({id:String(i),releaseId:'r',filePath:String(i),fileName:'x',title:'Song '+i,artistCredit:'S.Janaki',albumTitle:'Soundtrack',durationSecs:120,format:'FLAC',hasEmbeddedArt:true,isOnline:true}))
  const play = vi.fn(), queue = vi.fn()
  render(<CatalogView token="large" engineKind="core" coreReleases={[release]} coreTracksByRelease={new Map([['r',tracks]])}
    onPlayRelease={vi.fn()} onQueueRelease={vi.fn()} onPlayTrack={play} onQueueTrack={queue} />)
  const field = screen.getByLabelText('Search library')
  await userEvent.type(field,'S. Jana')
  expect(screen.getByText('150 tracks')).toBeInTheDocument()
  expect(screen.getAllByRole('button',{name:/^Play Song/}).length).toBeLessThan(35)
  await userEvent.click(screen.getByRole('button',{name:'Collapse all'}))
  expect(screen.queryByText('Song 0')).toBeNull()
  await userEvent.click(screen.getByRole('button',{name:'Expand all'}))
  await userEvent.clear(field)
  expect(screen.getByRole('button',{name:'Albums'})).toHaveAttribute('aria-pressed','true')
  await userEvent.type(field,'Song 149')
  await userEvent.click(screen.getByRole('button',{name:'Play Song 149'}))
  await userEvent.click(screen.getByRole('button',{name:'Queue Song 149'}))
  expect(play).toHaveBeenCalledWith('149')
  expect(queue).toHaveBeenCalledWith('149',false)
})

it('passes artwork version to getArtworkUrl and suppresses img when hasCoverArt is false', () => {
  vi.mocked(getArtworkUrl).mockImplementation(
    (id, token, baseUrl, engineKind, version) =>
      engineKind === 'core'
        ? `${baseUrl || ''}/v1/artwork/${id}?token=${token}${version !== undefined ? `&v=${version}` : ''}`
        : ''
  )
  const releases = [
    { id: 'rel_with', title: 'With Cover', artistCredit: 'Artist', folderPath: '', folderName: '', isCompilation: false, hasDsd: false, hasHighRes: false, hasFlac: true, hasCoverArt: true },
    { id: 'rel_none', title: 'No Cover', artistCredit: 'Artist', folderPath: '', folderName: '', isCompilation: false, hasDsd: false, hasHighRes: false, hasFlac: true, hasCoverArt: false },
  ]
  render(
    <CatalogView
      token="tok"
      baseUrl="https://nas:4040"
      engineKind="core"
      coreReleases={releases}
      getArtworkVersion={(id) => (id === 'rel_with' ? 77 : undefined)}
      onPlayRelease={vi.fn()}
      onQueueRelease={vi.fn()}
      onPlayTrack={vi.fn()}
      onQueueTrack={vi.fn()}
    />
  )
  const withImg = screen.getByRole('img', { name: 'With Cover' })
  expect(withImg).toHaveAttribute('src', 'https://nas:4040/v1/artwork/rel_with?token=tok&v=77')
  expect(screen.queryByRole('img', { name: 'No Cover' })).toBeNull()
})

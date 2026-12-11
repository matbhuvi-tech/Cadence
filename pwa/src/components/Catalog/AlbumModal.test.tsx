import { render, screen } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { expect, it, vi } from 'vitest'
import { AlbumModal } from './AlbumModal'

it('plays only the selected track when an album track is tapped', async () => {
  const playTrack = vi.fn()
  const playAlbumTrack = vi.fn()
  const release = { id: 'r', title: 'Album', artistCredit: 'Artist', folderPath: '', folderName: '', isCompilation: false, hasDsd: false, hasHighRes: false, hasFlac: true }
  const track = { id: 't', releaseId: 'r', filePath: 't', fileName: 'song.flac', title: 'Song', artistCredit: 'Artist', albumTitle: 'Album', durationSecs: 60, format: 'FLAC', hasEmbeddedArt: false, isOnline: true }
  render(<AlbumModal release={release} token="x" engineKind="core" preloadedTracks={[track]} onClose={vi.fn()} onPlayRelease={vi.fn()} onQueueRelease={vi.fn()} onPlayTrack={playTrack} onPlayTrackInRelease={playAlbumTrack} onQueueTrack={vi.fn()} />)
  await userEvent.click(await screen.findByText('Song'))
  expect(playTrack).toHaveBeenCalledWith('t')
  expect(playAlbumTrack).not.toHaveBeenCalled()
})

it('groups multi-disc tracks under Disc headings and closes on Escape', async () => {
  const onClose = vi.fn()
  const release = { id: 'goldberg', title: 'Goldberg Variations', artistCredit: 'Glenn Gould', folderPath: '', folderName: '', isCompilation: false, hasDsd: false, hasHighRes: false, hasFlac: true }
  const tracks = [
    { id: 't1', releaseId: 'goldberg', filePath: 't1', fileName: 'aria.flac', title: 'Aria', artistCredit: 'Glenn Gould', albumTitle: 'Goldberg Variations', discNumber: 1, trackNumber: 1, durationSecs: 210, format: 'FLAC', hasEmbeddedArt: false, isOnline: true },
    { id: 't2', releaseId: 'goldberg', filePath: 't2', fileName: 'var02.flac', title: 'Variation 02', artistCredit: 'Glenn Gould', albumTitle: 'Goldberg Variations', discNumber: 2, trackNumber: 1, durationSecs: 210, format: 'FLAC', hasEmbeddedArt: false, isOnline: true },
  ]
  render(<AlbumModal release={release} token="x" engineKind="core" preloadedTracks={tracks} onClose={onClose} onPlayRelease={vi.fn()} onQueueRelease={vi.fn()} onPlayTrack={vi.fn()} onQueueTrack={vi.fn()} />)
  expect(await screen.findByText('Disc 1')).toBeInTheDocument()
  expect(screen.getByText('Disc 2')).toBeInTheDocument()
  await userEvent.keyboard('{Escape}')
  expect(onClose).toHaveBeenCalledTimes(1)
})

it('toasts the specific command error from getLastCommandError instead of the generic unreachable fallback', async () => {
  const onTriggerToast = vi.fn()
  const onPlayRelease = vi.fn().mockResolvedValue(false)
  const getLastCommandError = vi
    .fn()
    .mockReturnValue('No UPnP renderer is selected or available. Choose an output device first.')
  const release = {
    id: 'r',
    title: 'Album',
    artistCredit: 'Artist',
    folderPath: '',
    folderName: '',
    isCompilation: false,
    hasDsd: false,
    hasHighRes: false,
    hasFlac: true,
  }
  const track = {
    id: 't',
    releaseId: 'r',
    filePath: 't',
    fileName: 'song.flac',
    title: 'Song',
    artistCredit: 'Artist',
    albumTitle: 'Album',
    durationSecs: 60,
    format: 'FLAC',
    hasEmbeddedArt: false,
    isOnline: true,
  }
  render(
    <AlbumModal
      release={release}
      token="x"
      engineKind="core"
      preloadedTracks={[track]}
      onClose={vi.fn()}
      onPlayRelease={onPlayRelease}
      onQueueRelease={vi.fn()}
      onPlayTrack={vi.fn()}
      onQueueTrack={vi.fn()}
      onTriggerToast={onTriggerToast}
      getLastCommandError={getLastCommandError}
    />
  )
  await userEvent.click(await screen.findByText('Play Album'))
  expect(onPlayRelease).toHaveBeenCalledWith('r')
  expect(onTriggerToast).toHaveBeenCalledWith(
    'No UPnP renderer is selected or available. Choose an output device first.'
  )
})

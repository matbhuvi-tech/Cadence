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

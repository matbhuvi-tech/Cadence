import { describe, expect, it, vi, beforeEach } from 'vitest'
import { render, screen } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { OmniCommandBar } from './OmniCommandBar'
import { graphEngine } from '../../core/graphEngine'
import type { Release, Track } from '../../core/types'

const sampleRelease: Release = {
  id: 'rel-12b',
  masterReleaseId: 'mr-12b',
  title: '12 B (Original Motion Picture Soundtrack)',
  artistCredit: 'Harris Jayaraj',
  composerName: 'Harris Jayaraj',
  folderPath: 'D:/Music/12B',
  folderName: '12B',
  releaseYear: 2001,
  originalYear: 2001,
  label: 'Sony Music',
  catalogNumber: 'CAT-12B',
  mediaFormat: 'WAV',
  country: 'IN',
  matrixRunout: '',
  artwork: {
    frontCoverUrl: '',
    resolution: '1000x1000px',
    width: 1000,
    height: 1000,
    dpi: 72,
    colorProfile: 'sRGB',
    isLowRes: false,
    hasBookletPdf: false,
  },
  variants: [],
  discsCount: 1,
  tracksCount: 2,
  genreTags: [],
  storageMountId: 'mount-1',
  isCompilation: false,
}

const sampleTracks: Track[] = [
  {
    id: 'trk-poove',
    releaseId: 'rel-12b',
    recordingId: 'rec-poove',
    masterReleaseId: 'mr-12b',
    title: 'Poove Vai Pesum Pothu',
    artistCredit: 'Mahalakshmi Iyer & Harish Raghavendra',
    composerName: 'Harris Jayaraj',
    albumTitle: '12 B (Original Motion Picture Soundtrack)',
    trackNumber: 1,
    discNumber: 1,
    durationSeconds: 240,
    format: 'WAV',
    sampleRateStr: '44.1 kHz',
    bitDepth: 16,
    filePath: 'D:/Music/12B/01.wav',
    fileName: '01.wav',
    fileSize: 42_000_000,
    storageMountId: 'mount-1',
    sidecarStatus: 'synced',
    modifiedTimestamp: '2026-01-01T00:00:00Z',
    checksumValid: true,
    accurateRipConfidence: 10,
    credits: [],
  },
]

describe('OmniCommandBar (Cadence Spotlight)', () => {
  beforeEach(() => {
    graphEngine.loadCustomLibrary({
      tracks: sampleTracks,
      releases: [sampleRelease],
      works: [],
      auditIssues: [],
      storageMounts: [],
    })
  })

  it('opens view on row click without starting playback, and plays on Play button or Shift+Enter', async () => {
    const user = userEvent.setup()
    const onClose = vi.fn()
    const onSelectEntity = vi.fn()
    const onPlayEntity = vi.fn()

    render(
      <OmniCommandBar
        isOpen
        onClose={onClose}
        commands={[]}
        initialQuery="12 B"
        onSelectEntity={onSelectEntity}
        onPlayEntity={onPlayEntity}
      />,
    )

    await user.click(await screen.findByText('12 B (Original Motion Picture Soundtrack)'))
    expect(onSelectEntity).toHaveBeenCalledWith(expect.objectContaining({ type: 'album', id: 'rel-12b' }))
    expect(onPlayEntity).not.toHaveBeenCalled()
    expect(onClose).toHaveBeenCalledTimes(1)

    onClose.mockClear()
    onSelectEntity.mockClear()

    await user.click(screen.getByRole('button', { name: 'Play 12 B (Original Motion Picture Soundtrack)' }))
    expect(onPlayEntity).toHaveBeenCalledWith(expect.objectContaining({ type: 'album', id: 'rel-12b' }))
    expect(onSelectEntity).not.toHaveBeenCalled()
    expect(onClose).toHaveBeenCalledTimes(1)

    onClose.mockClear()
    onPlayEntity.mockClear()

    await user.keyboard('{Shift>}{Enter}{/Shift}')
    expect(onPlayEntity).toHaveBeenCalledWith(expect.objectContaining({ type: 'album', id: 'rel-12b' }))
    expect(onClose).toHaveBeenCalledTimes(1)

    onClose.mockClear()
    onPlayEntity.mockClear()

    const input = screen.getByRole('textbox')
    await user.clear(input)
    await user.type(input, 'Poove')

    await user.click(await screen.findByRole('button', { name: 'Play Poove Vai Pesum Pothu' }))
    expect(onPlayEntity).toHaveBeenCalledWith(expect.objectContaining({ type: 'track', id: 'trk-poove' }))
    expect(onSelectEntity).not.toHaveBeenCalled()
    expect(onClose).toHaveBeenCalledTimes(1)
  })
})

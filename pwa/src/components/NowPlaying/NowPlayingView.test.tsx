import { render, screen } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { describe, expect, it, vi } from 'vitest'
import { NowPlayingView } from './NowPlayingView'
import type { PlaybackStatus } from '../../types/remote'

function makeStatus(overrides: Partial<PlaybackStatus> = {}): PlaybackStatus {
  return {
    isPlaying: true,
    isPaused: false,
    positionSecs: 65,
    durationSecs: 245,
    volume: 100,
    purityMode: true,
    isBitPerfect: true,
    activeDevice: '[WASAPI Exclusive] Chord Hugo 2',
    currentFile: '/music/KindOfBlue/01-SoWhat.flac',
    streamInfo: {
      title: 'So What',
      artist: 'Miles Davis',
      album: 'Kind of Blue',
      format: 'FLAC',
      sampleRate: 96000,
      bitDepth: 24,
    },
    ...overrides,
  } as PlaybackStatus
}

describe('NowPlayingView', () => {
  it('renders signal chain metadata and invokes transport, purity, and output device callbacks', async () => {
    const user = userEvent.setup()
    const onPlayPause = vi.fn()
    const onNextTrack = vi.fn()
    const onPrevTrack = vi.fn()
    const onTogglePurity = vi.fn()
    const onChangeOutputDevice = vi.fn()
    const onRefreshOutputDevices = vi.fn()

    render(
      <NowPlayingView
        status={makeStatus()}
        token="4829"
        onPlayPause={onPlayPause}
        onNextTrack={onNextTrack}
        onPrevTrack={onPrevTrack}
        onSeek={vi.fn()}
        onVolumeChange={vi.fn()}
        onTogglePurity={onTogglePurity}
        outputDevices={['[WASAPI Exclusive] Chord Hugo 2', '[UPnP] HiFi Rose RS130']}
        isLoadingDevices={false}
        isChangingDevice={false}
        deviceError={null}
        onChangeOutputDevice={onChangeOutputDevice}
        onRefreshOutputDevices={onRefreshOutputDevices}
      />,
    )

    expect(screen.getByText('So What')).toBeInTheDocument()
    expect(screen.getByText('Miles Davis')).toBeInTheDocument()
    expect(screen.getByText(/Chord Hugo 2 · Purity on/)).toBeVisible()
    const details = screen.getByText('Playback details').closest('details')!
    expect(details).not.toHaveAttribute('open')
    await user.click(screen.getByText('Playback details'))
    expect(details).toHaveAttribute('open')
    expect(screen.getByText('PURITY (0dB)')).toBeVisible()

    await user.click(screen.getByRole('button', { name: 'Pause' }))
    await user.click(screen.getByRole('button', { name: 'Next Track' }))
    await user.click(screen.getByRole('button', { name: 'Previous Track' }))
    expect(onPlayPause).toHaveBeenCalledTimes(1)
    expect(onNextTrack).toHaveBeenCalledTimes(1)
    expect(onPrevTrack).toHaveBeenCalledTimes(1)

    await user.click(screen.getByRole('button', { name: /Purity Mode \(0 dB\): ON/i }))
    expect(onTogglePurity).toHaveBeenCalledWith(false)

    await user.selectOptions(screen.getByLabelText('Output device'), '[UPnP] HiFi Rose RS130')
    expect(onChangeOutputDevice).toHaveBeenCalledWith('[UPnP] HiFi Rose RS130')

    await user.click(screen.getByRole('button', { name: 'Refresh output devices' }))
    expect(onRefreshOutputDevices).toHaveBeenCalledTimes(1)
    expect(screen.getByRole('slider', { name: 'Playback position' })).toBeInTheDocument()
  })

  it('locks output switching while actively streaming to a UPnP renderer', async () => {
    const user = userEvent.setup()
    render(
      <NowPlayingView
        status={makeStatus({
          isPlaying: true,
          activeDevice: '[UPnP] HiFi Rose RS130',
        })}
        token="4829"
        onPlayPause={vi.fn()}
        onNextTrack={vi.fn()}
        onPrevTrack={vi.fn()}
        onSeek={vi.fn()}
        onVolumeChange={vi.fn()}
        onTogglePurity={vi.fn()}
        outputDevices={['[UPnP] HiFi Rose RS130', '[WASAPI Exclusive] Chord Hugo 2']}
        isLoadingDevices={false}
        isChangingDevice={false}
        deviceError={null}
        onChangeOutputDevice={vi.fn()}
        onRefreshOutputDevices={vi.fn()}
      />,
    )

    await user.click(screen.getByText('Playback details'))
    expect(screen.queryByLabelText('Output device')).not.toBeInTheDocument()
    expect(screen.getByText(/Stop playback before switching UPnP renderers/i)).toBeInTheDocument()
  })

  it('closes NowPlayingView on Escape when onClose is provided', async () => {
    const user = userEvent.setup()
    const onClose = vi.fn()
    render(
      <NowPlayingView
        status={makeStatus()}
        token="4829"
        onClose={onClose}
        onPlayPause={vi.fn()}
        onNextTrack={vi.fn()}
        onPrevTrack={vi.fn()}
        onSeek={vi.fn()}
        onVolumeChange={vi.fn()}
        onTogglePurity={vi.fn()}
        outputDevices={[]}
        isLoadingDevices={false}
        isChangingDevice={false}
        deviceError={null}
        onChangeOutputDevice={vi.fn()}
        onRefreshOutputDevices={vi.fn()}
      />,
    )
    await user.keyboard('{Escape}')
    expect(onClose).toHaveBeenCalledTimes(1)
  })

  it('renders More Like This button and invokes callback when tapped', async () => {
    const user = userEvent.setup()
    const onOpenMoreLikeThis = vi.fn()
    render(
      <NowPlayingView
        status={makeStatus()}
        token="4829"
        onOpenMoreLikeThis={onOpenMoreLikeThis}
        onPlayPause={vi.fn()}
        onNextTrack={vi.fn()}
        onPrevTrack={vi.fn()}
        onSeek={vi.fn()}
        onVolumeChange={vi.fn()}
        onTogglePurity={vi.fn()}
        outputDevices={[]}
        isLoadingDevices={false}
        isChangingDevice={false}
        deviceError={null}
        onChangeOutputDevice={vi.fn()}
        onRefreshOutputDevices={vi.fn()}
      />,
    )
    await user.click(screen.getByRole('button', { name: 'More Like This' }))
    expect(onOpenMoreLikeThis).toHaveBeenCalledTimes(1)
  })
})


it('stops its progress timer while the phone is hidden', () => {
  vi.useFakeTimers()
  const visibility = vi.spyOn(document, 'visibilityState', 'get').mockReturnValue('visible')
  const clear = vi.spyOn(window, 'clearInterval')
  const view = render(<NowPlayingView status={makeStatus()} token="x" onPlayPause={vi.fn()} onNextTrack={vi.fn()} onPrevTrack={vi.fn()} onSeek={vi.fn()} onVolumeChange={vi.fn()} onTogglePurity={vi.fn()} outputDevices={[]} isLoadingDevices={false} isChangingDevice={false} deviceError={null} onChangeOutputDevice={vi.fn()} onRefreshOutputDevices={vi.fn()} />)
  visibility.mockReturnValue('hidden')
  document.dispatchEvent(new Event('visibilitychange'))
  expect(clear).toHaveBeenCalled()
  view.unmount()
  visibility.mockRestore()
  clear.mockRestore()
  vi.useRealTimers()
})

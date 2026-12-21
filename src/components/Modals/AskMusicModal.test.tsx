import { fireEvent, render, screen, waitFor } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { AskMusicModal, shouldAutoExecutePreview, type PreviewResponse } from './AskMusicModal'
import type { Track } from '../../core/types'

function makeTrack(id: string, title: string, album: string): Track {
  return {
    id,
    title,
    album,
    artist: 'SPB',
    releaseId: `rel_${id}`,
    filePath: `/music/${id}.dsf`,
    format: 'DSD',
    sampleRate: 2822400,
    bitDepth: 1,
    durationSecs: 308,
    trackNumber: 1,
    discNumber: 1,
  } as unknown as Track
}

const mockVoiceState = vi.hoisted(() => ({
  onAudioReady: null as null | ((pcm: ArrayBuffer, signal: AbortSignal) => Promise<void>),
}))

vi.mock('../../hooks/useHoldToTalkVoice', () => ({
  useHoldToTalkVoice: ({
    onAudioReady,
  }: {
    onAudioReady: (pcm: ArrayBuffer, signal: AbortSignal) => Promise<void>
  }) => {
    mockVoiceState.onAudioReady = onAudioReady
    return {
      mode: 'latched',
      isRecording: true,
      isBusy: true,
      onMicPointerDown: vi.fn(),
      onMicPointerUp: vi.fn(),
      startLatched: vi.fn(),
      finishRecording: () => {
        if (mockVoiceState.onAudioReady) {
          void mockVoiceState.onAudioReady(new ArrayBuffer(64), new AbortController().signal)
        }
      },
      cancel: vi.fn(),
    }
  },
}))

describe('AskMusicModal 2-state Ask Cadence UX', () => {
  beforeEach(() => {
    mockVoiceState.onAudioReady = null
    window.localStorage.setItem('cadence.recommendation.host.v1', 'https://192.168.1.50:8443')
    HTMLDialogElement.prototype.showModal = vi.fn(function (this: HTMLDialogElement) {
      this.setAttribute('open', '')
    })
    HTMLDialogElement.prototype.close = vi.fn(function (this: HTMLDialogElement) {
      this.removeAttribute('open')
    })
  })

  afterEach(() => {
    window.localStorage.clear()
    vi.restoreAllMocks()
  })

  it('launches directly into Listening without Settings, Change IP, lib hash, or Auto dropdown', async () => {
    vi.spyOn(globalThis, 'fetch').mockResolvedValue(
      new Response(JSON.stringify({ library: 'lib-1', voice: true }), {
        status: 200,
        headers: { 'Content-Type': 'application/json' },
      }),
    )

    render(
      <AskMusicModal
        isOpen
        onClose={vi.fn()}
        onOpenSettings={vi.fn()}
        libraryId="lib-1"
        catalogTracks={[makeTrack('baasha_dsd', 'Magale En Magale', 'Baasha')]}
        onAddToQueue={vi.fn()}
      />,
    )

    expect(await screen.findByText('Listening...')).toBeInTheDocument()
    expect(screen.getByText("Tell me what you'd like to hear")).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Tap to finish' })).toBeInTheDocument()
    expect(screen.queryByRole('button', { name: /Settings/i })).not.toBeInTheDocument()
    expect(screen.queryByText(/Change IP/i)).not.toBeInTheDocument()
    expect(screen.queryByText(/Mixed speech/i)).not.toBeInTheDocument()
    expect(screen.queryByText('lib-1')).not.toBeInTheDocument()
  })

  it('transitions Listening -> Understanding, auto-plays direct_track, and replaces the search bar filter', async () => {
    const highResp: PreviewResponse = {
      library: 'lib-1',
      as_of: '2026-12-21',
      action: 'play_now',
      parse_kind: 'song_from_film',
      resolution_mode: 'direct_track',
      confidence_tier: 'high',
      confidence_score: 0.94,
      interpretation: { mode: 'search', title: 'Magale En Magale', film: 'Baasha' },
      results: [
        {
          id: 'baasha_dsd',
          title: 'Magale En Magale',
          album: 'Baasha',
          edition_badge: 'DSD64',
          reasons: ['title: Magale En Magale', 'DSD64'],
        },
      ],
      other_editions: [
        {
          id: 'baasha_flac',
          title: 'Magale En Magale',
          album: 'Baasha',
          edition_badge: 'FLAC',
          reasons: ['Alternate edition'],
        },
      ],
      alternatives: [],
    }

    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
      const url = String(input)
      if (url.endsWith('/v1/pair')) {
        return new Response(JSON.stringify({ library: 'lib-1', voice: true }), {
          status: 200,
          headers: { 'Content-Type': 'application/json' },
        })
      }
      if (url.endsWith('/v1/transcribe')) {
        return new Response(JSON.stringify({ transcript: 'Play Magale from Baasha' }), {
          status: 200,
          headers: { 'Content-Type': 'application/json' },
        })
      }
      return new Response(JSON.stringify(highResp), {
        status: 200,
        headers: { 'Content-Type': 'application/json' },
      })
    })

    const onAutoExecuted = vi.fn()
    const onApplySearchFilter = vi.fn()
    const onClose = vi.fn()

    render(
      <AskMusicModal
        isOpen
        onClose={onClose}
        libraryId="lib-1"
        catalogTracks={[
          makeTrack('baasha_dsd', 'Magale En Magale', 'Baasha'),
          makeTrack('baasha_flac', 'Magale En Magale', 'Baasha'),
        ]}
        onApplySearchFilter={onApplySearchFilter}
        onAddToQueue={vi.fn()}
        onPlayNow={vi.fn()}
        onPlayNext={vi.fn()}
        onAutoExecuted={onAutoExecuted}
      />,
    )

    const finishBtn = await screen.findByRole('button', { name: 'Tap to finish' })
    fireEvent.click(finishBtn)

    await waitFor(() => expect(onApplySearchFilter).toHaveBeenCalledTimes(1))
    expect(onApplySearchFilter).toHaveBeenCalledWith(
      expect.objectContaining({
        query: 'Play Magale from Baasha',
        sortBy: 'year_desc',
        trackIds: ['baasha_dsd', 'baasha_flac'],
      }),
    )
    expect(onAutoExecuted).toHaveBeenCalledTimes(1)
    expect(onAutoExecuted.mock.calls[0][0].tracks[0].id).toBe('baasha_dsd')
    expect(onClose).toHaveBeenCalled()
  })

  it('does NOT auto-play multi-album "latest songs by Sai Abhyankar"; routes to Album-Grouped filter instead', async () => {
    const browseResp: PreviewResponse = {
      library: 'lib-1',
      as_of: '2026-12-21',
      action: 'play_now',
      parse_kind: 'facets',
      resolution_mode: 'browse_results',
      confidence_tier: 'high',
      confidence_score: 0.96,
      interpretation: { mode: 'search', composer: 'Sai Abhyankar', sort: 'latest' },
      results: [
        { id: 'karuppu_1', title: 'God Mode', album: 'Karuppu', reasons: ['Latest (2026)'] },
        { id: 'aasa_kooda', title: 'Aasa Kooda', album: 'Aasa Kooda - Single', reasons: ['Sai Abhyankar'] },
      ],
      other_editions: [],
      alternatives: [],
    }
    expect(shouldAutoExecutePreview(browseResp)).toBe(false)

    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
      const url = String(input)
      if (url.endsWith('/v1/pair')) {
        return new Response(JSON.stringify({ library: 'lib-1', voice: true }), {
          status: 200,
          headers: { 'Content-Type': 'application/json' },
        })
      }
      if (url.endsWith('/v1/transcribe')) {
        return new Response(JSON.stringify({ transcript: 'latest songs by Sai Abhyankar' }), {
          status: 200,
          headers: { 'Content-Type': 'application/json' },
        })
      }
      return new Response(JSON.stringify(browseResp), {
        status: 200,
        headers: { 'Content-Type': 'application/json' },
      })
    })

    const onAutoExecuted = vi.fn()
    const onPlayNow = vi.fn()
    const onApplySearchFilter = vi.fn()

    render(
      <AskMusicModal
        isOpen
        onClose={vi.fn()}
        libraryId="lib-1"
        catalogTracks={[
          makeTrack('karuppu_1', 'God Mode', 'Karuppu'),
          makeTrack('aasa_kooda', 'Aasa Kooda', 'Aasa Kooda - Single'),
        ]}
        onApplySearchFilter={onApplySearchFilter}
        onAddToQueue={vi.fn()}
        onPlayNow={onPlayNow}
        onAutoExecuted={onAutoExecuted}
      />,
    )

    fireEvent.click(await screen.findByRole('button', { name: 'Tap to finish' }))
    await waitFor(() => expect(onApplySearchFilter).toHaveBeenCalledTimes(1))
    expect(onApplySearchFilter).toHaveBeenCalledWith(
      expect.objectContaining({
        query: 'latest songs by Sai Abhyankar',
        sortBy: 'year_desc',
        trackIds: ['karuppu_1', 'aasa_kooda'],
      }),
    )
    expect(onAutoExecuted).not.toHaveBeenCalled()
    expect(onPlayNow).not.toHaveBeenCalled()
  })

  it('sends X-Language: en and populates search bar on empty results or query parse errors', async () => {
    const fetchSpy = vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
      const url = String(input)
      if (url.endsWith('/v1/pair')) {
        return new Response(JSON.stringify({ library: 'lib-1', voice: true }), {
          status: 200,
          headers: { 'Content-Type': 'application/json' },
        })
      }
      if (url.endsWith('/v1/transcribe')) {
        return new Response(JSON.stringify({ transcript: 'unknown movie song' }), {
          status: 200,
          headers: { 'Content-Type': 'application/json' },
        })
      }
      return new Response(JSON.stringify({ error: 'Unrecognized words' }), {
        status: 400,
        headers: { 'Content-Type': 'application/json' },
      })
    })

    const onApplySearchFilter = vi.fn()
    const onClose = vi.fn()
    render(
      <AskMusicModal
        isOpen
        onClose={onClose}
        libraryId="lib-1"
        catalogTracks={[makeTrack('t1', 'Song', 'Album')]}
        onApplySearchFilter={onApplySearchFilter}
        onAddToQueue={vi.fn()}
      />,
    )

    fireEvent.click(await screen.findByRole('button', { name: 'Tap to finish' }))
    await waitFor(() => expect(onApplySearchFilter).toHaveBeenCalledTimes(1))

    const transcribeCall = fetchSpy.mock.calls.find(([url]) => String(url).endsWith('/v1/transcribe'))
    expect((transcribeCall?.[1]?.headers as Record<string, string>)?.['X-Language']).toBe('en')
    expect(onApplySearchFilter).toHaveBeenCalledWith(
      expect.objectContaining({
        query: 'unknown movie song',
        trackIds: [],
        sortBy: 'year_desc',
      }),
    )
    expect(onClose).toHaveBeenCalled()
  })

  it('renders 1-tap disambiguation choices when reopened from Not this?', () => {
    const initialResult: PreviewResponse = {
      library: 'lib-1',
      as_of: '2026-12-21',
      action: 'play_now',
      confidence_tier: 'medium',
      choose_one: true,
      interpretation: { mode: 'search', title: 'Roja' },
      results: [
        { id: 'roja_1', title: 'Roja', album: 'Roja OST', edition_badge: 'DSD64', reasons: ['title: Roja'] },
        { id: 'roja_2', title: 'Roja', album: 'Other Classic', edition_badge: 'FLAC', reasons: ['title: Roja'] },
      ],
      other_editions: [],
      alternatives: [],
    }
    const onPlayNow = vi.fn()

    render(
      <AskMusicModal
        isOpen
        initialResult={initialResult}
        onClose={vi.fn()}
        libraryId="lib-1"
        catalogTracks={[
          makeTrack('roja_1', 'Roja', 'Roja OST'),
          makeTrack('roja_2', 'Roja', 'Other Classic'),
        ]}
        onAddToQueue={vi.fn()}
        onPlayNow={onPlayNow}
      />,
    )

    fireEvent.click(screen.getByText(/Other Classic/i))
    expect(onPlayNow).toHaveBeenCalledTimes(1)
    expect(onPlayNow.mock.calls[0][0][0].id).toBe('roja_2')
  })
})

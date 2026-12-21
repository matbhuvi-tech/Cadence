import { fireEvent, render, screen, waitFor } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { AskMusicModal, type PreviewResponse } from './AskMusicModal'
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

describe('AskMusicModal v2 voice UX', () => {
  beforeEach(() => {
    window.localStorage.setItem('cadence.recommendation.host.v1', 'https://192.168.1.50:8443')
  })

  afterEach(() => {
    window.localStorage.clear()
    vi.restoreAllMocks()
  })

  it('auto-executes HIGH-confidence play_now immediately without radio buttons or confirmation', async () => {
    const highResp: PreviewResponse = {
      library: 'lib-1',
      as_of: '2026-12-21',
      action: 'play_now',
      confidence_tier: 'high',
      confidence_score: 0.94,
      interpretation: { mode: 'search', title: 'Magale En Magale', film: 'Baasha' },
      results: [
        {
          id: 'baasha_dsd',
          title: 'Magale En Magale',
          album: 'Baasha',
          edition_badge: 'DSD64',
          reasons: ['title: Magale En Magale', 'Film match: Baasha (0.91)', 'DSD64'],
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
      return new Response(JSON.stringify(highResp), {
        status: 200,
        headers: { 'Content-Type': 'application/json' },
      })
    })

    const onAutoExecuted = vi.fn()
    const onClose = vi.fn()

    render(
      <AskMusicModal
        isOpen
        initialText="Play Magale from Batha."
        onClose={onClose}
        libraryId="lib-1"
        queuedTrackIds={[]}
        catalogTracks={[
          makeTrack('baasha_dsd', 'Magale En Magale', 'Baasha'),
          makeTrack('baasha_flac', 'Magale En Magale', 'Baasha'),
        ]}
        onAddToQueue={vi.fn()}
        onPlayNow={vi.fn()}
        onPlayNext={vi.fn()}
        onAutoExecuted={onAutoExecuted}
      />,
    )

    await waitFor(() => expect(screen.getByRole('button', { name: 'Hold to talk' })).toBeInTheDocument())
    fireEvent.click(screen.getByRole('button', { name: 'Go' }))

    await waitFor(() => expect(onAutoExecuted).toHaveBeenCalledTimes(1))
    expect(onAutoExecuted.mock.calls[0][0].action).toBe('play_now')
    expect(onAutoExecuted.mock.calls[0][0].tracks[0].id).toBe('baasha_dsd')
    expect(onAutoExecuted.mock.calls[0][0].label).toContain('DSD64')
    expect(onClose).toHaveBeenCalled()
  })

  it('renders 1-tap disambiguation cards and other editions when reopened from Not this?', async () => {
    vi.spyOn(globalThis, 'fetch').mockResolvedValue(
      new Response(JSON.stringify({ library: 'lib-1', voice: true }), {
        status: 200,
        headers: { 'Content-Type': 'application/json' },
      }),
    )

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
        queuedTrackIds={[]}
        catalogTracks={[
          makeTrack('roja_1', 'Roja', 'Roja OST'),
          makeTrack('roja_2', 'Roja', 'Other Classic'),
        ]}
        onAddToQueue={vi.fn()}
        onPlayNow={onPlayNow}
      />,
    )

    await waitFor(() => expect(screen.getByRole('button', { name: 'Hold to talk' })).toBeInTheDocument())
    expect(screen.queryByRole('radio')).not.toBeInTheDocument()
    fireEvent.click(screen.getByText(/Other Classic/i))
    expect(onPlayNow).toHaveBeenCalledTimes(1)
    expect(onPlayNow.mock.calls[0][0][0].id).toBe('roja_2')
  })
})

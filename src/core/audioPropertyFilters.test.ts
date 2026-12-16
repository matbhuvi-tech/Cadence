import { describe, expect, it } from 'vitest'
import { matchesAudioProperties } from './audioPropertyFilters'
import type { Track } from './types'

const pcm = { format: 'FLAC', bitDepth: 24, sampleRate: 96000, sampleRateStr: '24/96' } as Track
const dsd = { format: 'DSD', bitDepth: 1, sampleRate: 11289600, sampleRateStr: 'DSD256' } as Track

describe('audio property filters', () => {
  it('combines file format, encoding, bit depth and sample rate on the same track', () => {
    expect(matchesAudioProperties(pcm, { format: 'FLAC', encoding: 'PCM', bitDepth: 24, sampleRate: 96000 })).toBe(true)
    expect(matchesAudioProperties(pcm, { format: 'FLAC', encoding: 'PCM', bitDepth: 16 })).toBe(false)
    expect(matchesAudioProperties(dsd, { encoding: 'DSD', sampleRate: 11289600 })).toBe(true)
    expect(matchesAudioProperties(dsd, { encoding: 'PCM' })).toBe(false)
    expect(matchesAudioProperties({ ...pcm, bitDepth: undefined }, { bitDepth: 24 })).toBe(false)
  })
})

it('applies separate audio properties through the catalog filter', async () => {
  const { graphEngine } = await import('./graphEngine')
  const { mockTracks } = await import('./mockCatalog')
  const source = [
    { ...mockTracks[0], id: 'pcm', format: 'FLAC' as const, bitDepth: 24, sampleRate: 96000, sampleRateStr: '24/96' },
    { ...mockTracks[0], id: 'dsd', format: 'DSD' as const, bitDepth: 1, sampleRate: 11289600, sampleRateStr: 'DSD256' },
  ]
  expect(graphEngine.filterTracks({ searchQuery: '', formatFilter: 'FLAC', encodingFilter: 'PCM', bitDepthFilter: 24, sampleRateFilter: 96000 }, source, []).map(track => track.id)).toEqual(['pcm'])
  expect(graphEngine.filterTracks({ searchQuery: '', encodingFilter: 'DSD', sampleRateFilter: 96000 }, source, [])).toEqual([])
})

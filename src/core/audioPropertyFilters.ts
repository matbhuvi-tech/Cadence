import type { Track } from './types'
import { matchesFormat } from './taxonomyUtils'

export interface AudioPropertySelection {
  format?: string
  encoding?: 'PCM' | 'DSD'
  bitDepth?: number
  sampleRate?: number
}

export function matchesAudioProperties(track: Track, selected: AudioPropertySelection): boolean {
  if (selected.format && !matchesFormat(track, selected.format)) return false
  if (selected.encoding) {
    const format = (track.format || '').toUpperCase()
    const isDsd = matchesFormat(track, 'DSD')
    const isPcm = !isDsd && ['WAV', 'FLAC', 'AIFF', 'ALAC', 'PCM', 'AIF'].includes(format)
    if (selected.encoding === 'DSD' ? !isDsd : !isPcm) return false
  }
  if (selected.bitDepth !== undefined && track.bitDepth !== selected.bitDepth) return false
  if (selected.sampleRate !== undefined && track.sampleRate !== selected.sampleRate) return false
  return true
}

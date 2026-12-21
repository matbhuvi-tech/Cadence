import { act, renderHook } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { useHoldToTalkVoice } from './useHoldToTalkVoice'

class FakeMediaRecorder {
  state: 'inactive' | 'recording' = 'inactive'
  mimeType = 'audio/webm'
  stream: MediaStream
  ondataavailable: ((e: { data: Blob }) => void) | null = null
  onstop: (() => void) | null = null
  onerror: (() => void) | null = null
  static instances: FakeMediaRecorder[] = []

  constructor(stream: MediaStream) {
    this.stream = stream
    FakeMediaRecorder.instances.push(this)
  }

  start() {
    this.state = 'recording'
    this.ondataavailable?.({ data: new Blob([new Uint8Array([1, 2, 3, 4])], { type: 'audio/webm' }) })
  }

  stop() {
    if (this.state === 'inactive') return
    this.state = 'inactive'
    this.onstop?.()
  }
}

describe('useHoldToTalkVoice', () => {
  const stopTrack = vi.fn()

  beforeEach(() => {
    vi.useFakeTimers()
    FakeMediaRecorder.instances = []
    stopTrack.mockReset()
    Object.defineProperty(window, 'MediaRecorder', {
      configurable: true,
      writable: true,
      value: FakeMediaRecorder,
    })
    Object.defineProperty(window, 'AudioContext', {
      configurable: true,
      writable: true,
      value: undefined,
    })
    Object.defineProperty(window, 'OfflineAudioContext', {
      configurable: true,
      writable: true,
      value: class FakeOfflineAudioContext {
        async decodeAudioData() {
          return {
            getChannelData: () => new Float32Array([0.1, -0.1, 0.2]),
          }
        }
      },
    })
    Object.defineProperty(navigator, 'mediaDevices', {
      configurable: true,
      value: {
        getUserMedia: vi.fn().mockResolvedValue({
          getTracks: () => [{ stop: stopTrack }],
        }),
      },
    })
  })

  afterEach(() => {
    vi.useRealTimers()
    vi.restoreAllMocks()
  })

  it('stops and submits immediately on release after holding >= 350ms', async () => {
    const onAudioReady = vi.fn().mockResolvedValue(undefined)
    const onError = vi.fn()
    const { result } = renderHook(() => useHoldToTalkVoice({ onAudioReady, onError }))

    await act(async () => {
      result.current.onMicPointerDown()
      await Promise.resolve()
    })
    expect(result.current.mode).toBe('holding')

    await act(async () => {
      vi.advanceTimersByTime(450)
      result.current.onMicPointerUp()
      await Promise.resolve()
      await Promise.resolve()
    })

    expect(onAudioReady).toHaveBeenCalledTimes(1)
    expect(onAudioReady.mock.calls[0][0]).toBeInstanceOf(ArrayBuffer)
    expect(stopTrack).toHaveBeenCalled()
    expect(onError).not.toHaveBeenCalled()
    expect(result.current.mode).toBe('idle')
  })

  it('latches on quick tap (< 350ms) and finishes on second tap', async () => {
    const onAudioReady = vi.fn().mockResolvedValue(undefined)
    const onError = vi.fn()
    const { result } = renderHook(() => useHoldToTalkVoice({ onAudioReady, onError }))

    await act(async () => {
      result.current.onMicPointerDown()
      await Promise.resolve()
    })
    await act(async () => {
      vi.advanceTimersByTime(120)
      result.current.onMicPointerUp()
    })

    expect(result.current.mode).toBe('latched')
    expect(onAudioReady).not.toHaveBeenCalled()

    await act(async () => {
      result.current.onMicPointerDown()
      await Promise.resolve()
      await Promise.resolve()
    })

    expect(onAudioReady).toHaveBeenCalledTimes(1)
    expect(result.current.mode).toBe('idle')
  })

  it('aborts cleanly and stops mic tracks on cancel', async () => {
    const onAudioReady = vi.fn().mockResolvedValue(undefined)
    const onError = vi.fn()
    const { result } = renderHook(() => useHoldToTalkVoice({ onAudioReady, onError }))

    await act(async () => {
      result.current.onMicPointerDown()
      await Promise.resolve()
    })
    act(() => {
      result.current.cancel()
    })

    expect(result.current.mode).toBe('idle')
    expect(onAudioReady).not.toHaveBeenCalled()
    expect(stopTrack).toHaveBeenCalled()
  })
})

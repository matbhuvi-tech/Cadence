import { useCallback, useEffect, useRef, useState } from 'react'

export const HOLD_THRESHOLD_MS = 350
export const MAX_RECORDING_MS = 15_000

export type VoiceRecordingMode = 'idle' | 'starting' | 'holding' | 'latched' | 'processing'

export async function encodePcm16k(blob: Blob): Promise<ArrayBuffer> {
  if (!blob.size || blob.size > 2_000_000) {
    throw new Error('Try a shorter recording.')
  }
  const decoder = new OfflineAudioContext(1, 1, 16000)
  const audio = await decoder.decodeAudioData(await blob.arrayBuffer())
  const samples = audio.getChannelData(0).subarray(0, 240_000)
  return Int16Array.from(samples, (x) => Math.max(-1, Math.min(1, x)) * 32767).buffer
}

async function waitForMicReady(stream: MediaStream, signal: AbortSignal): Promise<void> {
  if (typeof window === 'undefined' || typeof window.AudioContext !== 'function') return
  let ctx: AudioContext | null = null
  try {
    ctx = new window.AudioContext()
    const source = ctx.createMediaStreamSource(stream)
    const analyser = ctx.createAnalyser()
    analyser.fftSize = 256
    source.connect(analyser)
    const buf = new Float32Array(analyser.fftSize)
    const deadline = Date.now() + 1000
    while (!signal.aborted && Date.now() < deadline) {
      analyser.getFloatTimeDomainData(buf)
      if (buf.some((v) => Math.abs(v) > 1e-4)) break
      await new Promise<void>((resolve) => {
        const id = window.setTimeout(resolve, 40)
        signal.addEventListener(
          'abort',
          () => {
            clearTimeout(id)
            resolve()
          },
          { once: true },
        )
      })
    }
  } catch {
    // Fall back to immediate recording if AudioContext probing is unavailable.
  } finally {
    ctx?.close().catch(() => {})
  }
}

export interface UseHoldToTalkVoiceOptions {
  onAudioReady: (pcm16k: ArrayBuffer, signal: AbortSignal) => Promise<void>
  onError: (message: string) => void
  maxDurationMs?: number
  holdThresholdMs?: number
}

/**
 * Shared Hold-to-Talk primary + Quick-Tap toggle fallback microphone controller.
 * - Pressing & holding >= 350ms stops & sends immediately on release (0ms trailing wait).
 * - Quick-tapping (< 350ms) latches into Listening mode; tap again to finish (15s safety cap).
 * - Audiophile hygiene: zero continuous AudioContext / VAD / rAF timers while idle or recording.
 */
export function useHoldToTalkVoice({
  onAudioReady,
  onError,
  maxDurationMs = MAX_RECORDING_MS,
  holdThresholdMs = HOLD_THRESHOLD_MS,
}: UseHoldToTalkVoiceOptions) {
  const [mode, setMode] = useState<VoiceRecordingMode>('idle')
  const modeRef = useRef<VoiceRecordingMode>('idle')
  const pressStartMsRef = useRef<number>(0)
  const pendingStopOnStartRef = useRef<boolean>(false)
  const pointerActiveRef = useRef<boolean>(false)
  const activeAbortRef = useRef<AbortController | null>(null)
  const recorderRef = useRef<MediaRecorder | null>(null)
  const capTimerRef = useRef<number | undefined>(undefined)

  const onAudioReadyRef = useRef(onAudioReady)
  const onErrorRef = useRef(onError)
  useEffect(() => {
    onAudioReadyRef.current = onAudioReady
    onErrorRef.current = onError
  }, [onAudioReady, onError])

  const updateMode = useCallback((next: VoiceRecordingMode) => {
    modeRef.current = next
    setMode(next)
  }, [])

  const clearCapTimer = useCallback(() => {
    if (capTimerRef.current !== undefined) {
      window.clearTimeout(capTimerRef.current)
      capTimerRef.current = undefined
    }
  }, [])

  const stopRecorderAndStream = useCallback((skipOnStop: boolean) => {
    clearCapTimer()
    const mic = recorderRef.current
    if (!mic) return
    if (skipOnStop) {
      mic.onstop = null
    }
    if (mic.state !== 'inactive') {
      try {
        mic.stop()
      } catch {
        // Ignore already-stopped MediaRecorder errors.
      }
    }
    if (skipOnStop) {
      mic.stream.getTracks().forEach((t) => t.stop())
      recorderRef.current = null
    }
  }, [clearCapTimer])

  const cancel = useCallback(() => {
    pointerActiveRef.current = false
    pendingStopOnStartRef.current = false
    activeAbortRef.current?.abort()
    activeAbortRef.current = null
    stopRecorderAndStream(true)
    updateMode('idle')
  }, [stopRecorderAndStream, updateMode])

  useEffect(() => {
    return () => {
      cancel()
    }
  }, [cancel])

  const startCapture = useCallback(async () => {
    if (modeRef.current !== 'idle') return
    if (!navigator.mediaDevices?.getUserMedia || typeof window.MediaRecorder !== 'function') {
      onErrorRef.current('Microphone unavailable. Type your request instead.')
      return
    }
    const ctrl = new AbortController()
    activeAbortRef.current = ctrl
    pendingStopOnStartRef.current = false
    updateMode('starting')
    try {
      const stream = await navigator.mediaDevices.getUserMedia({ audio: true })
      ctrl.signal.addEventListener(
        'abort',
        () => stream.getTracks().forEach((t) => t.stop()),
        { once: true },
      )
      if (ctrl.signal.aborted) {
        stream.getTracks().forEach((t) => t.stop())
        return
      }
      await waitForMicReady(stream, ctrl.signal)
      if (ctrl.signal.aborted) {
        stream.getTracks().forEach((t) => t.stop())
        return
      }
      const mic = new window.MediaRecorder(stream)
      recorderRef.current = mic
      const chunks: Blob[] = []
      mic.ondataavailable = (e) => {
        if (e.data && e.data.size > 0) chunks.push(e.data)
      }
      mic.onerror = () => {
        if (!ctrl.signal.aborted) {
          onErrorRef.current('Recording failed. Type your request instead.')
          cancel()
        }
      }
      mic.onstop = async () => {
        clearCapTimer()
        stream.getTracks().forEach((t) => t.stop())
        recorderRef.current = null
        if (ctrl.signal.aborted) return
        updateMode('processing')
        try {
          const blob = new Blob(chunks, { type: mic.mimeType || 'audio/webm' })
          const pcm = await encodePcm16k(blob)
          ctrl.signal.throwIfAborted()
          await onAudioReadyRef.current(pcm, ctrl.signal)
        } catch (err) {
          if (!ctrl.signal.aborted) {
            onErrorRef.current(
              err instanceof Error ? err.message : 'Request failed. Try typing instead.',
            )
          }
        } finally {
          if (activeAbortRef.current === ctrl) {
            activeAbortRef.current = null
          }
          if (!ctrl.signal.aborted) {
            updateMode('idle')
          }
        }
      }
      mic.start()
      capTimerRef.current = window.setTimeout(() => {
        if (recorderRef.current?.state === 'recording') {
          recorderRef.current.stop()
        }
      }, maxDurationMs)

      if (pendingStopOnStartRef.current) {
        pendingStopOnStartRef.current = false
        stopRecorderAndStream(false)
      } else if (pointerActiveRef.current) {
        updateMode('holding')
      } else {
        updateMode('latched')
      }
    } catch (err) {
      if (!ctrl.signal.aborted) {
        onErrorRef.current(
          err instanceof Error ? err.message : 'Microphone unavailable. Type your request instead.',
        )
        cancel()
      }
    }
  }, [cancel, clearCapTimer, maxDurationMs, stopRecorderAndStream, updateMode])

  const startLatched = useCallback(() => {
    if (modeRef.current !== 'idle') return;
    pointerActiveRef.current = false;
    pendingStopOnStartRef.current = false;
    void startCapture();
  }, [startCapture]);

  const finishRecording = useCallback(() => {
    pointerActiveRef.current = false
    if (modeRef.current === 'starting') {
      pendingStopOnStartRef.current = true
      return
    }
    if (modeRef.current === 'holding' || modeRef.current === 'latched') {
      stopRecorderAndStream(false)
    }
  }, [stopRecorderAndStream])

  const onMicPointerDown = useCallback(() => {
    if (modeRef.current === 'processing') return
    if (modeRef.current === 'latched') {
      // Second tap finishes latched recording immediately.
      finishRecording()
      return
    }
    if (modeRef.current !== 'idle') return
    pointerActiveRef.current = true
    pressStartMsRef.current = Date.now()
    void startCapture()
  }, [finishRecording, startCapture])

  const onMicPointerUp = useCallback(() => {
    if (!pointerActiveRef.current) return
    pointerActiveRef.current = false
    const heldMs = Date.now() - pressStartMsRef.current
    if (heldMs >= holdThresholdMs) {
      finishRecording()
    } else if (modeRef.current === 'holding') {
      updateMode('latched')
    }
  }, [finishRecording, holdThresholdMs, updateMode])

  // Ensure releasing anywhere on screen finishes Hold-to-Talk (thumb drift tolerance).
  useEffect(() => {
    const handleGlobalUp = () => {
      if (pointerActiveRef.current) {
        onMicPointerUp()
      }
    }
    const handleGlobalCancel = () => {
      if (pointerActiveRef.current) {
        cancel()
      }
    }
    window.addEventListener('pointerup', handleGlobalUp)
    window.addEventListener('mouseup', handleGlobalUp)
    window.addEventListener('pointercancel', handleGlobalCancel)
    return () => {
      window.removeEventListener('pointerup', handleGlobalUp)
      window.removeEventListener('mouseup', handleGlobalUp)
      window.removeEventListener('pointercancel', handleGlobalCancel)
    }
  }, [cancel, onMicPointerUp])

  return {
    mode,
    isRecording: mode === 'starting' || mode === 'holding' || mode === 'latched',
    isBusy: mode !== 'idle',
    onMicPointerDown,
    onMicPointerUp,
    startLatched,
    finishRecording,
    cancel,
  }
}

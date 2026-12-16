import { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import { Mic, Search, Square, X, Plus, RefreshCw, Settings } from 'lucide-react'
import type { Track } from '../../core/types'
import {
  formatRecommendationHostDisplay,
  postRecommendationService,
  readRecommendationHost,
} from '../../services/recommendationSettings'

type RecTrack = {
  id: string
  title: string
  album?: string
  reasons: string[]
}

type Freshness = {
  catalogue?: { library: string; revision: number; track_count: number; as_of: string }
  history?: { committed_seq: number; coverage_status: string; as_of?: string | null }
}

type PreviewResponse = {
  library: string
  as_of: string
  results: RecTrack[]
  interpretation: Record<string, unknown>
  alternatives: string[]
  notice?: string
  suggestion?: string
  choose_one?: boolean
  freshness?: Freshness
}

export interface AskMusicModalProps {
  initialText?: string
  isOpen: boolean
  onClose: () => void
  onOpenSettings?: () => void
  libraryId: string
  currentTrackId?: string
  queuedTrackIds: string[]
  catalogTracks: Track[]
  onAddToQueue: (tracks: Track[]) => void
}

async function encodePcm16k(blob: Blob): Promise<ArrayBuffer> {
  if (!blob.size || blob.size > 2_000_000) {
    throw new Error('Try a shorter recording.')
  }
  const decoder = new OfflineAudioContext(1, 1, 16000)
  const audio = await decoder.decodeAudioData(await blob.arrayBuffer())
  const samples = audio.getChannelData(0).subarray(0, 240_000)
  return Int16Array.from(samples, (x) => Math.max(-1, Math.min(1, x)) * 32767).buffer
}

async function waitForMicReady(stream: MediaStream, signal: AbortSignal): Promise<void> {
  if (typeof window.AudioContext !== 'function') return
  let ctx: AudioContext | null = null
  try {
    ctx = new window.AudioContext()
    const source = ctx.createMediaStreamSource(stream)
    const analyser = ctx.createAnalyser()
    analyser.fftSize = 256
    source.connect(analyser)
    const buf = new Float32Array(analyser.fftSize)
    const deadline = Date.now() + 1500
    while (!signal.aborted && Date.now() < deadline) {
      analyser.getFloatTimeDomainData(buf)
      if (buf.some((v) => Math.abs(v) > 1e-4)) break
      await new Promise<void>((resolve) => {
        const id = window.setTimeout(resolve, 50)
        signal.addEventListener('abort', () => { clearTimeout(id); resolve() }, { once: true })
      })
    }
  } catch {
    // Fall back to immediate recording if AudioContext probing is unsupported.
  } finally {
    ctx?.close().catch(() => {})
  }
}

export function AskMusicModal({
  initialText = '',
  isOpen,
  onClose,
  onOpenSettings,
  libraryId,
  currentTrackId,
  queuedTrackIds,
  catalogTracks,
  onAddToQueue,
}: AskMusicModalProps) {
  const [host, setHost] = useState(() => readRecommendationHost())
  const [pair, setPair] = useState<{ library: string; voice: boolean } | null>(null)
  const [text, setText] = useState('')
  const [language, setLanguage] = useState('')
  const [busy, setBusy] = useState('')
  const [message, setMessage] = useState('')
  const [result, setResult] = useState<PreviewResponse | null>(null)
  const [choice, setChoice] = useState('')

  const activeRef = useRef<AbortController | null>(null)
  const recorderRef = useRef<MediaRecorder | null>(null)
  const timeoutRef = useRef<number | undefined>(undefined)

  const catalogById = useMemo(
    () => new Map(catalogTracks.map((t) => [t.id, t])),
    [catalogTracks],
  )

  const cancelOperation = useCallback(() => {
    activeRef.current?.abort()
    activeRef.current = null
    window.clearTimeout(timeoutRef.current)
    const mic = recorderRef.current
    if (mic) {
      mic.onstop = null
      if (mic.state !== 'inactive') mic.stop()
      mic.stream.getTracks().forEach((t) => t.stop())
      recorderRef.current = null
    }
    setBusy('')
  }, [])

  const begin = useCallback((label: string): AbortSignal => {
    cancelOperation()
    setMessage('')
    setResult(null)
    setChoice('')
    setBusy(label)
    const ctrl = new AbortController()
    activeRef.current = ctrl
    return ctrl.signal
  }, [cancelOperation])

  const fail = useCallback((signal: AbortSignal, err: unknown) => {
    if (!signal.aborted) {
      setMessage(err instanceof Error ? err.message : 'Request failed. Try typing instead.')
      cancelOperation()
    }
  }, [cancelOperation])

  const connectWithHost = useCallback(async (targetHost: string) => {
    const signal = begin('Connecting…')
    try {
      const data = await postRecommendationService<{ library: string; voice?: boolean }>(
        targetHost,
        'pair',
        { signal },
      )
      setPair({ library: data.library, voice: Boolean(data.voice) })
      cancelOperation()
    } catch (err) {
      setPair(null)
      fail(signal, err)
    }
  }, [begin, cancelOperation, fail])

  useEffect(() => {
    if (isOpen) {
      const configuredHost = readRecommendationHost()
      setHost(configuredHost)
      setText(initialText)
      setResult(null)
      setChoice('')
      setMessage('')
      if (configuredHost) {
        void connectWithHost(configuredHost)
      } else {
        setPair(null)
      }
    } else {
      cancelOperation()
    }
    return () => cancelOperation()
  }, [isOpen, initialText, connectWithHost, cancelOperation])

  async function postWindows<T = Record<string, unknown>>(
    path: 'pair' | 'query' | 'transcribe',
    signal: AbortSignal,
    body?: string | ArrayBuffer,
  ): Promise<T> {
    if (!host.trim()) {
      throw new Error('Set your Recommendation Engine IP address in Settings.')
    }
    return postRecommendationService<T>(host, path, {
      signal,
      language: path === 'transcribe' && language ? language : undefined,
      body,
    })
  }

  async function handlePreview(overrideText?: string) {
    const queryText = (overrideText ?? text).trim()
    if (!pair || !queryText) return
    const signal = begin('Searching…')
    try {
      const sameLibrary = pair.library === libraryId
      const data = await postWindows<PreviewResponse>(
        'query',
        signal,
        JSON.stringify({
          version: 1,
          text: queryText,
          current: sameLibrary ? currentTrackId : undefined,
          exclude: sameLibrary ? queuedTrackIds : [],
        }),
      )
      setResult(data)
      if (data.library !== pair.library) {
        setPair((prev) => (prev ? { ...prev, library: data.library } : prev))
      }
      cancelOperation()
    } catch (err) {
      fail(signal, err)
    }
  }

  async function handleRecord() {
    const signal = begin('Waiting for microphone…')
    try {
      if (!navigator.mediaDevices?.getUserMedia || !window.MediaRecorder) {
        throw new Error('Microphone unavailable. Type your request instead.')
      }
      const stream = await navigator.mediaDevices.getUserMedia({ audio: true })
      signal.addEventListener('abort', () => stream.getTracks().forEach((t) => t.stop()), { once: true })
      if (signal.aborted) {
        stream.getTracks().forEach((t) => t.stop())
        return
      }
      setBusy('Starting microphone…')
      await waitForMicReady(stream, signal)
      if (signal.aborted) {
        stream.getTracks().forEach((t) => t.stop())
        return
      }
      const mic = new MediaRecorder(stream)
      recorderRef.current = mic
      const chunks: Blob[] = []
      mic.ondataavailable = (e) => chunks.push(e.data)
      mic.onerror = () => fail(signal, new Error('Recording failed. Type your request.'))
      mic.onstop = async () => {
        window.clearTimeout(timeoutRef.current)
        stream.getTracks().forEach((t) => t.stop())
        setBusy('Transcribing…')
        try {
          const blob = new Blob(chunks, { type: mic.mimeType })
          const pcm = await encodePcm16k(blob)
          signal.throwIfAborted()
          const data = await postWindows<{ transcript?: string }>('transcribe', signal, pcm)
          setText(data.transcript || '')
          setMessage(
            data.transcript
              ? 'Check or edit the transcript, then preview.'
              : 'No speech detected. Try typing.',
          )
          cancelOperation()
        } catch (err) {
          fail(signal, err)
        }
      }
      mic.start()
      setBusy('Recording')
      timeoutRef.current = window.setTimeout(() => {
        if (mic.state === 'recording') mic.stop()
      }, 15_000)
    } catch (err) {
      fail(signal, err)
    }
  }

  if (!isOpen) return null

  const sameLibrary = Boolean(pair && pair.library === libraryId)
  const selectedRecs = result?.results.filter((t) => !result.choose_one || choice === t.id) ?? []
  const resolvedTracks = selectedRecs
    .map((t) => catalogById.get(t.id))
    .filter((t): t is Track => Boolean(t))
  const canEnqueue =
    sameLibrary && selectedRecs.length > 0 && resolvedTracks.length === selectedRecs.length

  return (
    <div
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/70 backdrop-blur-xs p-4"
      role="dialog"
      aria-modal="true"
      aria-label="Ask for music"
    >
      <div className="w-full max-w-xl rounded-2xl bg-[#16171C] border border-white/[0.08] text-[#EDEDED] shadow-2xl overflow-hidden flex flex-col max-h-[85vh]">
        {/* Header */}
        <div className="flex items-center justify-between px-5 py-4 border-b border-white/[0.06]">
          <div className="flex items-center gap-2.5">
            <Mic className="w-4 h-4 text-[#D4AF37]" />
            <h2 className="text-sm font-semibold tracking-tight">Ask for music</h2>
            {pair && (
              <span className="text-[11px] px-2 py-0.5 rounded-full bg-white/[0.06] text-[#A1A1AA]">
                {sameLibrary ? pair.library : `${pair.library} · Preview only`}
              </span>
            )}
          </div>
          <div className="flex items-center gap-1.5">
            {onOpenSettings && (
              <button
                type="button"
                onClick={onOpenSettings}
                aria-label="Recommendation Engine Settings"
                title="Recommendation Engine Settings"
                className="inline-flex items-center gap-1 rounded-lg px-2 py-1 text-xs text-[#A1A1AA] hover:text-white hover:bg-white/[0.06] transition-colors cursor-pointer"
              >
                <Settings className="w-3.5 h-3.5" />
                <span>Settings</span>
              </button>
            )}
            <button
              onClick={onClose}
              aria-label="Close Ask for music"
              className="p-1.5 rounded-lg text-[#8E8E93] hover:text-white hover:bg-white/[0.06] transition-colors cursor-pointer"
            >
              <X className="w-4 h-4" />
            </button>
          </div>
        </div>

        {/* Body */}
        <div className="p-5 space-y-4 overflow-y-auto">
          {!host ? (
            <div className="space-y-3 rounded-xl border border-white/[0.08] bg-black/30 p-4">
              <p className="text-sm font-medium text-white">Recommendation Engine not configured</p>
              <p className="text-xs text-[#A1A1AA]">
                Set the IP address of your Windows Recommendation PC in Settings to search by text or voice.
              </p>
              {onOpenSettings && (
                <button
                  type="button"
                  onClick={onOpenSettings}
                  className="inline-flex items-center gap-1.5 rounded-xl bg-[#D4AF37] text-black px-4 py-2 text-xs font-semibold hover:bg-[#E0BE52] cursor-pointer"
                >
                  <Settings className="w-3.5 h-3.5" />
                  Open Settings
                </button>
              )}
            </div>
          ) : !pair ? (
            <div className="space-y-3 rounded-xl border border-white/[0.08] bg-black/30 p-4">
              <div className="flex items-center justify-between text-xs text-[#A1A1AA]">
                <span>Recommendation PC: {formatRecommendationHostDisplay(host)}</span>
              </div>
              {busy ? (
                <div className="flex items-center gap-2 text-xs text-[#D4AF37]" role="status">
                  <RefreshCw className="w-3.5 h-3.5 animate-spin" />
                  <span>{busy}</span>
                </div>
              ) : (
                <div className="flex flex-wrap items-center gap-2">
                  <button
                    type="button"
                    onClick={() => void connectWithHost(host)}
                    className="inline-flex items-center gap-1.5 rounded-xl bg-[#D4AF37] text-black px-4 py-2 text-xs font-semibold hover:bg-[#E0BE52] cursor-pointer"
                  >
                    <RefreshCw className="w-3.5 h-3.5" />
                    Retry
                  </button>
                  {onOpenSettings && (
                    <button
                      type="button"
                      onClick={onOpenSettings}
                      className="inline-flex items-center gap-1.5 rounded-xl bg-white/[0.06] hover:bg-white/[0.10] border border-white/[0.08] px-3.5 py-2 text-xs font-medium text-[#EDEDED] cursor-pointer"
                    >
                      <Settings className="w-3.5 h-3.5" />
                      Open Settings
                    </button>
                  )}
                </div>
              )}
            </div>
          ) : (
            <div className="space-y-3">
              <div className="flex items-center justify-between text-xs text-[#8E8E93]">
                <span>Voice or text search against {formatRecommendationHostDisplay(host)}</span>
                {onOpenSettings && (
                  <button
                    type="button"
                    onClick={onOpenSettings}
                    className="text-[#A1A1AA] hover:text-white underline cursor-pointer"
                  >
                    Change IP
                  </button>
                )}
              </div>

              <textarea
                aria-label="Music request"
                rows={2}
                maxLength={512}
                value={text}
                disabled={Boolean(busy)}
                onChange={(e) => {
                  setText(e.target.value)
                  setResult(null)
                  setMessage('')
                }}
                onKeyDown={(e) => {
                  if (e.key === 'Enter' && !e.shiftKey) {
                    e.preventDefault()
                    void handlePreview()
                  }
                }}
                placeholder="e.g. SPB and Janaki duet songs, மௌன ராகம், Ilaiyaraaja 1980s melody songs"
                className="w-full rounded-xl bg-black/40 border border-white/[0.08] px-3 py-2.5 text-sm resize-none focus:outline-none focus:border-[#D4AF37]/60"
              />

              <div className="flex flex-wrap items-center gap-2">
                {pair.voice && !busy && (
                  <>
                    <select
                      aria-label="Spoken language"
                      value={language}
                      onChange={(e) => setLanguage(e.target.value)}
                      className="rounded-xl bg-black/40 border border-white/[0.08] px-3 py-2 text-xs text-[#EDEDED]"
                    >
                      <option value="">Auto · Mixed speech</option>
                      <option value="ta">தமிழ்</option>
                      <option value="en">English</option>
                    </select>
                    <button
                      onClick={handleRecord}
                      className="inline-flex items-center gap-1.5 rounded-xl bg-white/[0.06] hover:bg-white/[0.10] border border-white/[0.08] px-3.5 py-2 text-xs font-medium cursor-pointer"
                    >
                      <Mic className="w-3.5 h-3.5 text-[#D4AF37]" />
                      Record
                    </button>
                  </>
                )}

                {busy ? (
                  <div className="flex items-center gap-2 text-xs text-[#D4AF37]" role="status">
                    <RefreshCw className="w-3.5 h-3.5 animate-spin" />
                    <span>{busy}</span>
                    {busy === 'Recording' && (
                      <button
                        onClick={() => {
                          if (recorderRef.current?.state === 'recording') recorderRef.current.stop()
                        }}
                        className="inline-flex items-center gap-1 rounded-lg bg-[#D4AF37] text-black px-3 py-1 font-medium cursor-pointer"
                      >
                        <Square className="w-3 h-3" />
                        Finish
                      </button>
                    )}
                    <button
                      onClick={cancelOperation}
                      className="rounded-lg bg-white/[0.08] text-[#EDEDED] px-2.5 py-1 cursor-pointer"
                    >
                      Cancel
                    </button>
                  </div>
                ) : (
                  <button
                    onClick={() => void handlePreview()}
                    disabled={!text.trim()}
                    className="ml-auto inline-flex items-center gap-1.5 rounded-xl bg-[#D4AF37] text-black px-4 py-2 text-xs font-semibold hover:bg-[#E0BE52] disabled:opacity-40 cursor-pointer"
                  >
                    <Search className="w-3.5 h-3.5" />
                    Preview
                  </button>
                )}
              </div>
            </div>
          )}

          {message && (
            <p role="status" className="text-xs text-[#D4AF37]">
              {message}
            </p>
          )}

          {result && (
            <div className="space-y-3 pt-2 border-t border-white/[0.06]">
              <div className="text-[11px] text-[#8E8E93] flex flex-wrap gap-x-2 gap-y-1">
                <span>As of {result.as_of}</span>
                {Object.entries(result.interpretation)
                  .filter(([k, v]) => k !== 'exclude' && Boolean(v) && (!Array.isArray(v) || v.length > 0))
                  .map(([k, v]) => (
                    <span key={k} className="px-1.5 py-0.5 rounded bg-white/[0.05] text-[#D4D4D8]">
                      {k}: {Array.isArray(v) ? v.join(', ') : String(v)}
                    </span>
                  ))}
              </div>

              {(result.notice || result.suggestion) && (
                <p className="text-xs text-amber-300/90">
                  {result.notice} {result.suggestion}
                </p>
              )}

              {result.alternatives.length > 0 && (
                <div className="flex flex-wrap gap-2">
                  {result.alternatives.map((alt) => (
                    <button
                      key={alt}
                      onClick={() => {
                        setText(alt)
                        void handlePreview(alt)
                      }}
                      className="rounded-lg bg-white/[0.06] hover:bg-white/[0.12] border border-white/[0.08] px-2.5 py-1.5 text-xs cursor-pointer"
                    >
                      Try {alt}
                    </button>
                  ))}
                </div>
              )}

              {result.choose_one && (
                <p className="text-xs text-[#D4AF37]">Multiple matches found — choose one recording:</p>
              )}

              <div className="divide-y divide-white/[0.06] max-h-60 overflow-y-auto">
                {result.results.map((t) => (
                  <label key={t.id} className="flex items-start gap-2.5 py-2.5 text-sm cursor-pointer">
                    {result.choose_one && (
                      <input
                        type="radio"
                        name="ask-music-choice"
                        checked={choice === t.id}
                        onChange={() => setChoice(t.id)}
                        className="mt-1 accent-[#D4AF37]"
                      />
                    )}
                    <div className="min-w-0 flex-1">
                      <div className="font-medium truncate">
                        {t.title}
                        {t.album ? <span className="text-[#8E8E93] font-normal"> · {t.album}</span> : null}
                      </div>
                      <div className="text-[11px] text-[#8E8E93]">{t.reasons.join(' · ')}</div>
                    </div>
                  </label>
                ))}
              </div>

              {selectedRecs.length > 0 && (
                <div className="pt-2 flex items-center justify-between gap-3">
                  {canEnqueue ? (
                    <button
                      onClick={() => {
                        onAddToQueue(resolvedTracks)
                        setMessage(`Added ${resolvedTracks.length} track${resolvedTracks.length === 1 ? '' : 's'} to queue.`)
                        setResult(null)
                      }}
                      className="inline-flex items-center gap-1.5 rounded-xl bg-[#D4AF37] text-black px-4 py-2 text-xs font-semibold hover:bg-[#E0BE52] cursor-pointer"
                    >
                      <Plus className="w-3.5 h-3.5" />
                      Add {resolvedTracks.length} to queue
                    </button>
                  ) : (
                    <p className="text-xs text-[#8E8E93]">
                      {sameLibrary
                        ? 'Some tracks are not in the current engine catalogue. Refresh or re-sync.'
                        : 'Preview only — Windows catalogue does not match the active NAS library yet.'}
                    </p>
                  )}
                </div>
              )}
            </div>
          )}
        </div>
      </div>
    </div>
  )
}

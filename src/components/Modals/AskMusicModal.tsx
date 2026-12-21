import { useCallback, useEffect, useId, useMemo, useRef, useState } from 'react'
import { CheckCircle2, Mic, Play, RefreshCw, Settings, Sparkles, Square, X } from 'lucide-react'
import type { Track } from '../../core/types'
import {
  postRecommendationService,
  readRecommendationHost,
  readRecommendationVoiceLanguage,
} from '../../services/recommendationSettings'
import { useHoldToTalkVoice } from '../../hooks/useHoldToTalkVoice'

export type RecTrack = {
  id: string
  title: string
  album?: string
  film?: string
  seconds?: number | null
  format?: string | null
  sample_rate?: number | null
  bit_depth?: number | null
  edition_badge?: string
  reasons: string[]
}

export type VoiceAction = 'play_now' | 'play_next' | 'queue_append' | 'find'
export type ConfidenceTier = 'high' | 'medium' | 'low'
export type ResolutionMode =
  | 'direct_track'
  | 'direct_album'
  | 'curated_session'
  | 'browse_results'
  | 'empty'

export type PreviewResponse = {
  library: string
  as_of: string
  transcript?: string
  action?: VoiceAction
  parse_kind?: string
  resolution_mode?: ResolutionMode
  confidence_tier?: ConfidenceTier
  confidence_score?: number
  parser?: string
  results: RecTrack[]
  other_editions?: RecTrack[]
  interpretation: Record<string, unknown>
  alternatives: string[]
  notice?: string
  suggestion?: string
  choose_one?: boolean
  resolved_from?: { spoken_title?: string; spoken_film?: string }
  asr?: { language?: string | null; language_prob?: number; low_confidence?: boolean }
}

export function shouldAutoExecutePreview(data: PreviewResponse): boolean {
  const action = data.action ?? 'play_now'
  if (action === 'find' || data.choose_one) return false
  if (data.confidence_tier !== 'high' || !data.results.length) return false
  if (data.resolution_mode) {
    return (
      data.resolution_mode === 'direct_track' ||
      data.resolution_mode === 'direct_album' ||
      data.resolution_mode === 'curated_session'
    )
  }
  const interp = data.interpretation ?? {}
  if (
    data.results.length === 1 &&
    (data.parse_kind === 'exact_title' ||
      data.parse_kind === 'song_from_film' ||
      data.parse_kind === 'grounded_entity' ||
      Boolean(interp.title))
  ) {
    return true
  }
  if (data.parse_kind === 'songs_from_film') {
    const albums = new Set(data.results.map((r) => (r.album || '').trim().toLowerCase()))
    if (albums.size === 1) return true
  }
  const interpMode = String(interp.mode || '')
  return (
    interpMode === 'mix' ||
    interpMode === 'similar' ||
    interpMode === 'rediscover' ||
    interpMode === 'recommend' ||
    Boolean(interp.seconds) ||
    Boolean(interp.limit)
  )
}

export interface AskMusicModalProps {
  initialText?: string
  initialResult?: PreviewResponse | null
  isOpen: boolean
  onClose: () => void
  onOpenSettings?: () => void
  libraryId: string
  currentTrackId?: string
  catalogTracks: Track[]
  onApplySearchFilter?: (info: {
    query: string
    response: PreviewResponse
    trackIds: string[]
    sortBy: 'year_desc'
  }) => void
  onAddToQueue: (tracks: Track[]) => void
  onPlayNow?: (tracks: Track[]) => void
  onPlayNext?: (tracks: Track[]) => void
  onAutoExecuted?: (info: {
    action: VoiceAction
    label: string
    tracks: Track[]
    response: PreviewResponse
  }) => void
}

type OverlayPhase = 'connecting' | 'listening' | 'understanding' | 'error' | 'choices'

const WAVEFORM_BARS = [
  { x: 10, y: 26, h: 12 },
  { x: 18, y: 20, h: 24 },
  { x: 26, y: 14, h: 36 },
  { x: 34, y: 22, h: 20 },
  { x: 42, y: 10, h: 44 },
  { x: 50, y: 18, h: 28 },
  { x: 58, y: 14, h: 36 },
  { x: 66, y: 22, h: 20 },
  { x: 74, y: 26, h: 12 },
]

function isNotFoundError(err: unknown): boolean {
  const msg = err instanceof Error ? err.message : String(err)
  return /\b404\b|not found/i.test(msg)
}

export function AskMusicModal({
  initialText = '',
  initialResult = null,
  isOpen,
  onClose,
  onOpenSettings,
  libraryId,
  currentTrackId,
  catalogTracks,
  onApplySearchFilter,
  onAddToQueue,
  onPlayNow,
  onPlayNext,
  onAutoExecuted,
}: AskMusicModalProps) {
  const titleId = useId()
  const dialogRef = useRef<HTMLDialogElement>(null)
  const activeRef = useRef<AbortController | null>(null)
  const autoStartedRef = useRef(false)

  const [host, setHost] = useState(() => readRecommendationHost())
  const [pair, setPair] = useState<{ library: string; voice: boolean } | null>(null)
  const [phase, setPhase] = useState<OverlayPhase>('listening')
  const [transcript, setTranscript] = useState('')
  const [errorMessage, setErrorMessage] = useState('')
  const [choiceResult, setChoiceResult] = useState<PreviewResponse | null>(null)

  const catalogById = useMemo(
    () => new Map(catalogTracks.map((t) => [t.id, t])),
    [catalogTracks],
  )

  const resolveCatalogTracks = useCallback(
    (recs: RecTrack[]) =>
      recs.map((t) => catalogById.get(t.id)).filter((t): t is Track => Boolean(t)),
    [catalogById],
  )

  const finalizeResolution = useCallback(
    (data: PreviewResponse, activePairLibrary: string, spokenText: string) => {
      const effectiveQuery = (data.transcript || spokenText || initialText || '').trim()
      const allIds = Array.from(
        new Set([
          ...data.results.map((r) => r.id),
          ...(data.other_editions ?? []).map((e) => e.id),
        ]),
      )

      // Every resolved voice request replaces the active filter in the original search bar.
      if (effectiveQuery && onApplySearchFilter) {
        onApplySearchFilter({
          query: effectiveQuery,
          response: data,
          trackIds: allIds,
          sortBy: 'year_desc',
        })
      }

      const sameLib = (data.library || activePairLibrary) === libraryId
      const action: VoiceAction = data.action ?? 'play_now'
      const resolved = resolveCatalogTracks(data.results)
      const canAutoExecute =
        sameLib &&
        shouldAutoExecutePreview(data) &&
        resolved.length > 0 &&
        resolved.length === data.results.length &&
        (action === 'queue_append' ||
          (action === 'play_next' && Boolean(onPlayNext)) ||
          (action === 'play_now' && Boolean(onPlayNow)))

      if (canAutoExecute) {
        const primary = data.results[0]
        const label =
          data.results.length === 1
            ? `${primary.title}${primary.album ? ` · ${primary.album}` : ''}${primary.edition_badge ? ` (${primary.edition_badge})` : ''}`
            : `${data.results.length} tracks${primary.album ? ` · ${primary.album}` : ''}`
        if (onAutoExecuted) {
          onAutoExecuted({ action, label, tracks: resolved, response: data })
        } else if (action === 'play_now' && onPlayNow) {
          onPlayNow(resolved)
        } else if (action === 'play_next' && onPlayNext) {
          onPlayNext(resolved)
        } else {
          onAddToQueue(resolved)
        }
      }

      onClose()
    },
    [
      initialText,
      libraryId,
      onAddToQueue,
      onApplySearchFilter,
      onAutoExecuted,
      onClose,
      onPlayNext,
      onPlayNow,
      resolveCatalogTracks,
    ],
  )

  const handleVoiceAudioReady = useCallback(
    async (pcm: ArrayBuffer, signal: AbortSignal) => {
      if (!pair || !host.trim()) {
        setErrorMessage('Recommendation Engine is not configured.')
        setPhase('error')
        return
      }
      setPhase('understanding')
      setTranscript('')
      setErrorMessage('')
      const language = readRecommendationVoiceLanguage()
      const sameLibrary = pair.library === libraryId

      let data: PreviewResponse
      let spoken = ''
      try {
        const asr = await postRecommendationService<{ transcript?: string }>(host, 'transcribe', {
          signal,
          language: language || undefined,
          body: pcm,
        })
        signal.throwIfAborted()
        spoken = (asr.transcript || '').trim()
        if (!spoken) {
          setErrorMessage("Didn't catch that. Tap the mic to try again.")
          setPhase('error')
          return
        }
        setTranscript(spoken)
        try {
          data = await postRecommendationService<PreviewResponse>(host, 'query', {
            signal,
            body: JSON.stringify({
              version: 1,
              text: spoken,
              current: sameLibrary ? currentTrackId : undefined,
              exclude: [],
            }),
          })
          signal.throwIfAborted()
        } catch (queryErr) {
          if (signal.aborted) return
          data = {
            library: pair.library,
            as_of: new Date().toISOString().slice(0, 10),
            transcript: spoken,
            action: 'find',
            resolution_mode: 'empty',
            confidence_tier: 'low',
            confidence_score: 0,
            results: [],
            other_editions: [],
            interpretation: {},
            alternatives: [],
            suggestion: queryErr instanceof Error ? queryErr.message : undefined,
          }
        }
      } catch (err) {
        if (signal.aborted) return
        if (!isNotFoundError(err)) {
          setErrorMessage(
            err instanceof Error ? err.message : 'Could not process voice request.',
          )
          setPhase('error')
          return
        }
        // Fallback for older / mock servers exposing only /v1/voice-query
        data = await postRecommendationService<PreviewResponse>(host, 'voice-query', {
          signal,
          language: language || undefined,
          currentTrackId: sameLibrary ? currentTrackId : undefined,
          excludeTrackIds: [],
          body: pcm,
        })
        signal.throwIfAborted()
        spoken = (data.transcript || '').trim()
        if (spoken) {
          setTranscript(spoken)
        }
      }

      finalizeResolution(data, pair.library, spoken)
    },
    [currentTrackId, finalizeResolution, host, libraryId, pair],
  )

  const handleVoiceError = useCallback((msg: string) => {
    setErrorMessage(msg)
    setPhase('error')
  }, [])

  const voice = useHoldToTalkVoice({
    onAudioReady: handleVoiceAudioReady,
    onError: handleVoiceError,
  })

  const cancelAll = useCallback(() => {
    activeRef.current?.abort()
    activeRef.current = null
    voice.cancel()
  }, [voice.cancel])

  const beginListening = useCallback(() => {
    setErrorMessage('')
    setTranscript('')
    setChoiceResult(null)
    setPhase('listening')
    voice.startLatched()
  }, [voice.startLatched])

  const connectAndListen = useCallback(
    async (targetHost: string) => {
      cancelAll()
      setErrorMessage('')
      setTranscript('')
      setPhase('connecting')
      const ctrl = new AbortController()
      activeRef.current = ctrl
      try {
        const data = await postRecommendationService<{ library: string; voice?: boolean }>(
          targetHost,
          'pair',
          { signal: ctrl.signal },
        )
        if (ctrl.signal.aborted) return
        activeRef.current = null
        setPair({ library: data.library, voice: Boolean(data.voice) })
        if (!data.voice) {
          setErrorMessage('Voice recognition is disabled on this Recommendation Engine.')
          setPhase('error')
          return
        }
        setPhase('listening')
        voice.startLatched()
      } catch (err) {
        if (ctrl.signal.aborted) return
        activeRef.current = null
        setPair(null)
        setErrorMessage(
          err instanceof Error ? err.message : 'Could not reach Recommendation Engine.',
        )
        setPhase('error')
      }
    },
    [cancelAll, voice.startLatched],
  )

  // Manage native `<dialog>` top-layer lifecycle cleanly.
  useEffect(() => {
    const dialog = dialogRef.current
    if (!dialog) return
    if (isOpen) {
      if (!dialog.open && typeof dialog.showModal === 'function') {
        dialog.showModal()
      }
    } else if (dialog.open && typeof dialog.close === 'function') {
      dialog.close()
    }
  }, [isOpen])

  // Fallback outside click-to-dismiss only where HTMLDialogElement `closedby` is unsupported.
  useEffect(() => {
    const dialog = dialogRef.current
    if (!dialog || !isOpen || 'closedBy' in HTMLDialogElement.prototype) return
    let pressedOutside = false
    const isOutside = (e: PointerEvent) => {
      const r = dialog.getBoundingClientRect()
      return e.clientX < r.left || e.clientX > r.right || e.clientY < r.top || e.clientY > r.bottom
    }
    const onPointerDown = (e: PointerEvent) => {
      pressedOutside = isOutside(e)
    }
    const onPointerUp = (e: PointerEvent) => {
      if (pressedOutside && isOutside(e)) dialog.close()
      pressedOutside = false
    }
    dialog.addEventListener('pointerdown', onPointerDown)
    dialog.addEventListener('pointerup', onPointerUp)
    return () => {
      dialog.removeEventListener('pointerdown', onPointerDown)
      dialog.removeEventListener('pointerup', onPointerUp)
    }
  }, [isOpen])

  // Launch directly into State 1 — Listening when opened without `initialResult`.
  useEffect(() => {
    if (!isOpen) {
      autoStartedRef.current = false
      cancelAll()
      return
    }
    if (autoStartedRef.current) return
    autoStartedRef.current = true

    const configuredHost = readRecommendationHost()
    setHost(configuredHost)

    if (initialResult) {
      setChoiceResult(initialResult)
      setTranscript(initialResult.transcript || initialText)
      setPhase('choices')
      return
    }
    if (!configuredHost) {
      setPair(null)
      setErrorMessage('Set your Recommendation Engine IP address in Settings.')
      setPhase('error')
      return
    }
    void connectAndListen(configuredHost)
  }, [isOpen, initialResult, initialText, cancelAll, connectAndListen])

  const handleClose = useCallback(() => {
    cancelAll()
    onClose()
  }, [cancelAll, onClose])

  const playSingleCard = (rec: RecTrack) => {
    const resolved = resolveCatalogTracks([rec])
    if (!resolved.length) return
    if (onPlayNow) {
      onPlayNow(resolved)
    } else {
      onAddToQueue(resolved)
    }
    handleClose()
  }

  if (!isOpen) return null

  const hasChoices =
    phase === 'choices' &&
    choiceResult &&
    (choiceResult.results.length > 0 || (choiceResult.other_editions?.length ?? 0) > 0)

  return (
    <dialog
      ref={dialogRef}
      aria-labelledby={titleId}
      onClose={handleClose}
      {...({ closedby: 'any' } as Record<string, unknown>)}
      className="cadence-modal m-auto w-[min(23rem,calc(100vw-2rem))] rounded-3xl border border-white/[0.08] bg-[#121317] p-0 text-[#F4F4F5] shadow-2xl backdrop:bg-black/75"
    >
      <div className="flex flex-col">
        {/* Minimal Header: Ask Cadence + Close */}
        <div className="flex items-center justify-between px-5 pt-4 pb-2">
          <h1 id={titleId} className="text-sm font-medium tracking-tight text-zinc-200">
            Ask Cadence
          </h1>
          <button
            type="button"
            onClick={handleClose}
            aria-label="Close Ask Cadence"
            className="rounded-full p-1.5 text-zinc-400 hover:bg-white/[0.08] hover:text-white transition-colors cursor-pointer"
          >
            <X className="h-4 w-4" />
          </button>
        </div>

        {/* Body */}
        <div className="px-6 pt-4 pb-8 flex flex-col items-center text-center min-h-[19rem] justify-center">
          {phase === 'connecting' && (
            <div className="flex flex-col items-center gap-3 py-6" role="status">
              <div className="h-14 w-14 rounded-full bg-[#241F13] flex items-center justify-center text-[#D4AF37]">
                <RefreshCw className="h-6 w-6 animate-spin" />
              </div>
              <p className="text-sm font-medium text-zinc-200">Connecting…</p>
            </div>
          )}

          {phase === 'listening' && (
            <div className="flex flex-col items-center gap-5 w-full">
              <div className="relative flex items-center justify-center h-36 w-36 rounded-full bg-[#1C1A15]">
                <div className="flex items-center justify-center h-28 w-28 rounded-full bg-[#2A2518]">
                  <svg
                    width="88"
                    height="64"
                    viewBox="0 0 88 64"
                    aria-hidden="true"
                    className="block"
                  >
                    {WAVEFORM_BARS.map((bar) => (
                      <rect
                        key={bar.x}
                        x={bar.x}
                        y={bar.y}
                        width="4"
                        height={bar.h}
                        rx="2"
                        fill="#D4AF37"
                      />
                    ))}
                  </svg>
                </div>
              </div>

              <div className="space-y-1">
                <p className="text-xl font-semibold tracking-tight text-white">Listening...</p>
                <p className="text-xs text-zinc-400">Tell me what you&apos;d like to hear</p>
              </div>

              <div className="flex flex-col items-center gap-2 pt-2">
                <button
                  type="button"
                  autoFocus
                  aria-label="Tap to finish"
                  onClick={() => {
                    if (voice.isRecording) {
                      voice.finishRecording()
                    } else {
                      voice.startLatched()
                    }
                  }}
                  className="h-12 w-12 rounded-full bg-[#D4AF37] text-[#111216] hover:bg-[#E0BE52] flex items-center justify-center shadow-lg transition-colors cursor-pointer"
                >
                  <Square className="h-4 w-4 stroke-[2.2]" />
                </button>
                <span className="text-xs text-zinc-400">Tap to finish</span>
              </div>
            </div>
          )}

          {phase === 'understanding' && (
            <div className="flex flex-col items-center gap-5 w-full py-2" role="status">
              <div className="flex items-center justify-center h-16 w-16 rounded-full bg-[#2A2415] text-[#D4AF37]">
                <Sparkles className="h-7 w-7" />
              </div>

              <div className="space-y-2 max-w-[18rem]">
                <p className="text-xl font-semibold tracking-tight text-white">
                  Finding your music
                </p>
                {transcript && (
                  <p className="text-sm text-zinc-200 leading-snug">
                    &ldquo;{transcript}&rdquo;
                  </p>
                )}
                <p className="text-xs text-zinc-400 pt-1">Searching your collection...</p>
              </div>

              <div className="inline-flex items-center gap-1.5 text-xs font-medium text-[#D4AF37] pt-3">
                <CheckCircle2 className="h-4 w-4" />
                <span>Voice captured</span>
              </div>
            </div>
          )}

          {phase === 'error' && (
            <div className="flex flex-col items-center gap-4 py-4 w-full">
              <div className="flex items-center justify-center h-14 w-14 rounded-full bg-[#2A2415] text-[#D4AF37]">
                <Mic className="h-6 w-6" />
              </div>
              <p role="alert" className="text-sm text-zinc-200 max-w-[17rem] leading-relaxed">
                {errorMessage || 'Could not complete voice request.'}
              </p>
              <div className="flex flex-wrap items-center justify-center gap-2 pt-1">
                {pair?.voice && (
                  <button
                    type="button"
                    onClick={beginListening}
                    className="inline-flex items-center gap-1.5 rounded-full bg-[#D4AF37] px-5 py-2.5 text-xs font-semibold text-[#111216] hover:bg-[#E0BE52] cursor-pointer"
                  >
                    <Mic className="h-3.5 w-3.5" />
                    Tap to try again
                  </button>
                )}
                {host && !pair && (
                  <button
                    type="button"
                    onClick={() => void connectAndListen(host)}
                    className="inline-flex items-center gap-1.5 rounded-full bg-[#D4AF37] px-5 py-2.5 text-xs font-semibold text-[#111216] hover:bg-[#E0BE52] cursor-pointer"
                  >
                    <RefreshCw className="h-3.5 w-3.5" />
                    Retry
                  </button>
                )}
                {(!host || !pair) && onOpenSettings && (
                  <button
                    type="button"
                    onClick={() => {
                      handleClose()
                      onOpenSettings()
                    }}
                    className="inline-flex items-center gap-1.5 rounded-full bg-white/[0.08] hover:bg-white/[0.12] px-4 py-2.5 text-xs font-medium text-zinc-100 cursor-pointer"
                  >
                    <Settings className="h-3.5 w-3.5" />
                    Open Settings
                  </button>
                )}
              </div>
            </div>
          )}

          {hasChoices && choiceResult && (
            <div className="w-full text-left space-y-3">
              {transcript && (
                <p className="text-xs text-zinc-400 truncate">
                  Matches for &ldquo;{transcript}&rdquo;
                </p>
              )}
              <div className="space-y-1.5 max-h-60 overflow-y-auto">
                {[...choiceResult.results, ...(choiceResult.other_editions ?? [])].map((rec) => {
                  const inCatalog = catalogById.has(rec.id)
                  return (
                    <button
                      key={rec.id}
                      type="button"
                      disabled={!inCatalog}
                      onClick={() => playSingleCard(rec)}
                      className="w-full flex items-center gap-2.5 rounded-xl border border-white/[0.06] bg-white/[0.03] hover:bg-white/[0.08] px-3 py-2.5 text-left transition-colors cursor-pointer disabled:opacity-50"
                    >
                      <Play className="h-3.5 w-3.5 text-[#D4AF37] fill-current shrink-0" />
                      <div className="min-w-0 flex-1">
                        <div className="text-sm font-medium text-zinc-100 truncate">
                          {rec.title}
                        </div>
                        <div className="text-[11px] text-zinc-400 truncate">
                          {[rec.album, rec.edition_badge].filter(Boolean).join(' · ')}
                        </div>
                      </div>
                    </button>
                  )
                })}
              </div>
            </div>
          )}
        </div>
      </div>
    </dialog>
  )
}

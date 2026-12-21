import { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import { Mic, Search, Square, X, Plus, Play, ListPlus, RefreshCw, Settings, ChevronDown } from 'lucide-react'
import type { Track } from '../../core/types'
import {
  formatRecommendationHostDisplay,
  postRecommendationService,
  readRecommendationHost,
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

export type PreviewResponse = {
  library: string
  as_of: string
  transcript?: string
  action?: VoiceAction
  parse_kind?: string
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

export interface AskMusicModalProps {
  initialText?: string
  initialResult?: PreviewResponse | null
  isOpen: boolean
  onClose: () => void
  onOpenSettings?: () => void
  libraryId: string
  currentTrackId?: string
  queuedTrackIds: string[]
  catalogTracks: Track[]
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

function formatDuration(seconds?: number | null): string {
  if (!seconds || seconds <= 0) return ''
  const mins = Math.floor(seconds / 60)
  const secs = Math.floor(seconds % 60)
  return `${mins}:${String(secs).padStart(2, '0')}`
}

export function AskMusicModal({
  initialText = '',
  initialResult = null,
  isOpen,
  onClose,
  onOpenSettings,
  libraryId,
  currentTrackId,
  queuedTrackIds,
  catalogTracks,
  onAddToQueue,
  onPlayNow,
  onPlayNext,
  onAutoExecuted,
}: AskMusicModalProps) {
  const [host, setHost] = useState(() => readRecommendationHost())
  const [pair, setPair] = useState<{ library: string; voice: boolean } | null>(null)
  const [text, setText] = useState('')
  const [language, setLanguage] = useState('')
  const [showLanguagePicker, setShowLanguagePicker] = useState(false)
  const [busy, setBusy] = useState('')
  const [message, setMessage] = useState('')
  const [result, setResult] = useState<PreviewResponse | null>(null)
  const [showOtherEditions, setShowOtherEditions] = useState(false)

  const activeRef = useRef<AbortController | null>(null)

  const catalogById = useMemo(
    () => new Map(catalogTracks.map((t) => [t.id, t])),
    [catalogTracks],
  )

  const resolveCatalogTracks = useCallback(
    (recs: RecTrack[]) =>
      recs.map((t) => catalogById.get(t.id)).filter((t): t is Track => Boolean(t)),
    [catalogById],
  )

  const handleResolvedResponse = useCallback(
    (data: PreviewResponse, activePairLibrary: string, fromVoice: boolean) => {
      if (data.transcript) {
        setText(data.transcript)
      }
      if (data.library && data.library !== activePairLibrary) {
        setPair((prev) => (prev ? { ...prev, library: data.library } : prev))
      }

      const sameLib = (data.library || activePairLibrary) === libraryId
      const action: VoiceAction = data.action ?? (fromVoice ? 'play_now' : 'find')
      const tier: ConfidenceTier =
        data.confidence_tier ??
        (data.results.length === 0 ? 'low' : data.choose_one ? 'medium' : 'high')
      const resolved = resolveCatalogTracks(data.results)

      // Immediate auto-play / queue for HIGH-confidence actionable matches
      const canAutoExecute =
        sameLib &&
        tier === 'high' &&
        action !== 'find' &&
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
        setResult(null)
        onClose()
        return
      }

      setShowOtherEditions(false)
      setResult(data)
    },
    [libraryId, onAddToQueue, onAutoExecuted, onClose, onPlayNext, onPlayNow, resolveCatalogTracks],
  )

  const handleVoiceAudioReady = useCallback(
    async (pcm: ArrayBuffer, signal: AbortSignal) => {
      if (!pair || !host.trim()) {
        throw new Error('Recommendation Engine is not paired.')
      }
      setBusy('Listening & matching…')
      setMessage('')
      const sameLibrary = pair.library === libraryId
      const data = await postRecommendationService<PreviewResponse>(host, 'voice-query', {
        signal,
        language: language || undefined,
        currentTrackId: sameLibrary ? currentTrackId : undefined,
        excludeTrackIds: sameLibrary ? queuedTrackIds : [],
        body: pcm,
      })
      setBusy('')
      handleResolvedResponse(data, pair.library, true)
    },
    [currentTrackId, handleResolvedResponse, host, language, libraryId, pair, queuedTrackIds],
  )

  const handleVoiceError = useCallback((msg: string) => {
    setBusy('')
    setMessage(msg)
  }, [])

  const voice = useHoldToTalkVoice({
    onAudioReady: handleVoiceAudioReady,
    onError: handleVoiceError,
  })

  const cancelOperation = useCallback(() => {
    activeRef.current?.abort()
    activeRef.current = null
    voice.cancel()
    setBusy('')
  }, [voice.cancel])

  const begin = useCallback(
    (label: string): AbortSignal => {
      cancelOperation()
      setMessage('')
      setResult(null)
      setShowOtherEditions(false)
      setBusy(label)
      const ctrl = new AbortController()
      activeRef.current = ctrl
      return ctrl.signal
    },
    [cancelOperation],
  )

  const fail = useCallback(
    (signal: AbortSignal, err: unknown) => {
      if (!signal.aborted) {
        setMessage(err instanceof Error ? err.message : 'Request failed. Try typing instead.')
        cancelOperation()
      }
    },
    [cancelOperation],
  )

  const connectWithHost = useCallback(
    async (targetHost: string) => {
      const signal = begin('Connecting…')
      try {
        const data = await postRecommendationService<{ library: string; voice?: boolean }>(
          targetHost,
          'pair',
          { signal },
        )
        setPair({ library: data.library, voice: Boolean(data.voice) })
        setBusy('')
        activeRef.current = null
      } catch (err) {
        setPair(null)
        fail(signal, err)
      }
    },
    [begin, fail],
  )

  useEffect(() => {
    if (isOpen) {
      const configuredHost = readRecommendationHost()
      setHost(configuredHost)
      setText(initialResult?.transcript || initialText)
      setResult(initialResult ?? null)
      setShowOtherEditions(Boolean(initialResult?.other_editions?.length))
      setMessage('')
      if (configuredHost) {
        if (!initialResult) {
          void connectWithHost(configuredHost)
        } else {
          // Keep pair fresh silently when reopening from "Not this?" toast
          postRecommendationService<{ library: string; voice?: boolean }>(configuredHost, 'pair')
            .then((data) => setPair({ library: data.library, voice: Boolean(data.voice) }))
            .catch(() => {})
        }
      } else {
        setPair(null)
      }
    } else {
      cancelOperation()
    }
    return () => cancelOperation()
  }, [isOpen, initialText, initialResult, connectWithHost, cancelOperation])

  async function handlePreview(overrideText?: string) {
    const queryText = (overrideText ?? text).trim()
    if (!pair || !queryText) return
    const signal = begin('Matching…')
    try {
      const sameLibrary = pair.library === libraryId
      const data = await postRecommendationService<PreviewResponse>(host, 'query', {
        signal,
        body: JSON.stringify({
          version: 1,
          text: queryText,
          current: sameLibrary ? currentTrackId : undefined,
          exclude: sameLibrary ? queuedTrackIds : [],
        }),
      })
      setBusy('')
      activeRef.current = null
      handleResolvedResponse(data, pair.library, false)
    } catch (err) {
      fail(signal, err)
    }
  }

  function playSingleCard(rec: RecTrack) {
    const resolved = resolveCatalogTracks([rec])
    if (!resolved.length) return
    if (onPlayNow) {
      onPlayNow(resolved)
    } else {
      onAddToQueue(resolved)
    }
    onClose()
  }

  function queueSingleCard(rec: RecTrack) {
    const resolved = resolveCatalogTracks([rec])
    if (!resolved.length) return
    onAddToQueue(resolved)
    setMessage(`Added ${rec.title} to queue.`)
  }

  if (!isOpen) return null

  const sameLibrary = Boolean(pair && pair.library === libraryId)
  const effectiveBusy = busy || (voice.mode === 'processing' ? 'Listening & matching…' : '')
  const micLabel =
    voice.mode === 'starting'
      ? 'Starting mic…'
      : voice.mode === 'holding'
        ? 'Listening… Release to play'
        : voice.mode === 'latched'
          ? 'Listening… Tap to finish'
          : 'Hold to talk'
  const otherEditions = result?.other_editions ?? []

  return (
    <div
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/70 backdrop-blur-xs p-4"
      role="dialog"
      aria-modal="true"
      aria-label="Ask for music"
      onKeyDown={(e) => {
        if (e.key === 'Escape') {
          if (voice.isRecording) {
            voice.cancel()
          } else {
            onClose()
          }
        }
      }}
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
              type="button"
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
                Set the IP address of your Windows Recommendation PC in Settings to use voice or text search.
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
              {effectiveBusy ? (
                <div className="flex items-center gap-2 text-xs text-[#D4AF37]" role="status">
                  <RefreshCw className="w-3.5 h-3.5 animate-spin" />
                  <span>{effectiveBusy}</span>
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
              {/* Primary Hold-to-Talk Voice Control */}
              {pair.voice && (
                <div className="flex items-center gap-2">
                  <button
                    type="button"
                    aria-label={micLabel}
                    aria-pressed={voice.isRecording}
                    disabled={Boolean(effectiveBusy && !voice.isRecording)}
                    onPointerDown={(e) => {
                      e.preventDefault()
                      voice.onMicPointerDown()
                    }}
                    onPointerUp={(e) => {
                      e.preventDefault()
                      voice.onMicPointerUp()
                    }}
                    onPointerCancel={() => voice.cancel()}
                    onKeyDown={(e) => {
                      if ((e.key === ' ' || e.key === 'Enter') && !e.repeat) {
                        e.preventDefault()
                        voice.onMicPointerDown()
                      }
                    }}
                    onKeyUp={(e) => {
                      if (e.key === ' ' || e.key === 'Enter') {
                        e.preventDefault()
                        voice.onMicPointerUp()
                      }
                    }}
                    className={`flex-1 flex items-center justify-center gap-2 rounded-xl px-4 py-3 text-sm font-semibold select-none touch-none transition-colors cursor-pointer disabled:opacity-50 ${
                      voice.isRecording
                        ? 'bg-amber-400 text-black'
                        : 'bg-[#D4AF37] text-black hover:bg-[#E0BE52]'
                    }`}
                  >
                    {voice.isRecording ? <Square className="w-4 h-4 fill-current" /> : <Mic className="w-4 h-4" />}
                    <span>{micLabel}</span>
                  </button>
                  {voice.isRecording ? (
                    <button
                      type="button"
                      onClick={() => voice.cancel()}
                      className="rounded-xl bg-white/[0.08] hover:bg-white/[0.12] px-3.5 py-3 text-xs font-medium text-[#EDEDED] cursor-pointer"
                    >
                      Cancel
                    </button>
                  ) : (
                    <button
                      type="button"
                      onClick={() => setShowLanguagePicker((v) => !v)}
                      aria-expanded={showLanguagePicker}
                      aria-label="Spoken language override"
                      className="inline-flex items-center gap-1 rounded-xl bg-white/[0.06] hover:bg-white/[0.10] border border-white/[0.08] px-3 py-3 text-xs text-[#D4D4D8] cursor-pointer"
                    >
                      <span>{language === 'ta' ? 'தமிழ்' : language === 'en' ? 'EN' : 'Auto'}</span>
                      <ChevronDown className="w-3.5 h-3.5" />
                    </button>
                  )}
                </div>
              )}

              {pair.voice && showLanguagePicker && !voice.isRecording && (
                <div className="flex items-center gap-2 text-xs">
                  <span className="text-[#8E8E93]">Speech hint:</span>
                  <select
                    aria-label="Spoken language"
                    value={language}
                    onChange={(e) => setLanguage(e.target.value)}
                    className="rounded-lg bg-black/40 border border-white/[0.08] px-2.5 py-1.5 text-xs text-[#EDEDED]"
                  >
                    <option value="">Auto · Mixed speech</option>
                    <option value="ta">தமிழ்</option>
                    <option value="en">English</option>
                  </select>
                </div>
              )}

              <div className="flex items-end gap-2">
                <textarea
                  aria-label="Music request"
                  rows={1}
                  maxLength={512}
                  value={text}
                  disabled={Boolean(effectiveBusy || voice.isRecording)}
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
                  placeholder="Or type: Play Magale from Baasha, 80s SPB duets…"
                  className="flex-1 rounded-xl bg-black/40 border border-white/[0.08] px-3 py-2.5 text-sm resize-none focus:outline-none focus:border-[#D4AF37]/60"
                />
                <button
                  type="button"
                  onClick={() => void handlePreview()}
                  disabled={!text.trim() || Boolean(effectiveBusy || voice.isRecording)}
                  className="inline-flex items-center gap-1.5 rounded-xl bg-white/[0.08] hover:bg-white/[0.14] border border-white/[0.08] px-3.5 py-2.5 text-xs font-medium disabled:opacity-40 cursor-pointer shrink-0"
                >
                  <Search className="w-3.5 h-3.5" />
                  Go
                </button>
              </div>

              {effectiveBusy && (
                <div className="flex items-center gap-2 text-xs text-[#D4AF37]" role="status">
                  <RefreshCw className="w-3.5 h-3.5 animate-spin" />
                  <span>{effectiveBusy}</span>
                  <button
                    type="button"
                    onClick={cancelOperation}
                    className="ml-auto rounded-lg bg-white/[0.08] text-[#EDEDED] px-2.5 py-1 cursor-pointer"
                  >
                    Cancel
                  </button>
                </div>
              )}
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
                {result.confidence_tier && (
                  <span className="px-1.5 py-0.5 rounded bg-white/[0.08] text-[#EDEDED] capitalize">
                    {result.confidence_tier} match
                  </span>
                )}
                {Object.entries(result.interpretation)
                  .filter(([k, v]) => k !== 'exclude' && k !== 'version' && Boolean(v) && (!Array.isArray(v) || v.length > 0))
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
                      type="button"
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

              {result.results.length > 0 && (
                <div className="space-y-1.5 max-h-64 overflow-y-auto">
                  {result.results.map((t) => {
                    const inCatalog = catalogById.has(t.id)
                    return (
                      <div
                        key={t.id}
                        className="flex items-center gap-2 rounded-xl border border-white/[0.06] bg-white/[0.02] hover:bg-white/[0.06] px-3 py-2.5 transition-colors"
                      >
                        <button
                          type="button"
                          disabled={!sameLibrary || !inCatalog}
                          onClick={() => playSingleCard(t)}
                          className="min-w-0 flex-1 text-left flex items-center gap-2.5 cursor-pointer disabled:opacity-50"
                        >
                          <Play className="w-3.5 h-3.5 text-[#D4AF37] shrink-0 fill-current" />
                          <div className="min-w-0 flex-1">
                            <div className="text-sm font-medium truncate flex items-center gap-2">
                              <span className="truncate">{t.title}</span>
                              {t.edition_badge && (
                                <span className="text-[10px] font-mono px-1.5 py-0.5 rounded bg-[#D4AF37]/15 text-[#D4AF37] border border-[#D4AF37]/30 shrink-0">
                                  {t.edition_badge}
                                </span>
                              )}
                            </div>
                            <div className="text-[11px] text-[#8E8E93] truncate">
                              {[t.album, formatDuration(t.seconds), ...t.reasons].filter(Boolean).join(' · ')}
                            </div>
                          </div>
                        </button>
                        {sameLibrary && inCatalog && (
                          <button
                            type="button"
                            aria-label={`Queue ${t.title}`}
                            title="Add to queue"
                            onClick={() => queueSingleCard(t)}
                            className="p-2 rounded-lg bg-white/[0.06] hover:bg-white/[0.12] text-[#D4D4D8] cursor-pointer shrink-0"
                          >
                            <ListPlus className="w-3.5 h-3.5" />
                          </button>
                        )}
                      </div>
                    )
                  })}
                </div>
              )}

              {otherEditions.length > 0 && (
                <div className="pt-1 border-t border-white/[0.06]">
                  <button
                    type="button"
                    onClick={() => setShowOtherEditions((v) => !v)}
                    className="text-xs text-[#A1A1AA] hover:text-white cursor-pointer"
                  >
                    {showOtherEditions ? 'Hide' : 'Show'} other editions ({otherEditions.length})
                  </button>
                  {showOtherEditions && (
                    <div className="mt-2 space-y-1.5">
                      {otherEditions.map((ed) => {
                        const inCatalog = catalogById.has(ed.id)
                        return (
                          <button
                            key={ed.id}
                            type="button"
                            disabled={!sameLibrary || !inCatalog}
                            onClick={() => playSingleCard(ed)}
                            className="w-full flex items-center justify-between gap-2 rounded-lg border border-white/[0.06] bg-black/25 hover:bg-white/[0.06] px-3 py-2 text-left text-xs cursor-pointer disabled:opacity-50"
                          >
                            <span className="truncate">
                              {ed.title}
                              {ed.album ? <span className="text-[#8E8E93]"> · {ed.album}</span> : null}
                            </span>
                            {ed.edition_badge && (
                              <span className="font-mono text-[10px] px-1.5 py-0.5 rounded bg-white/[0.06] text-[#D4D4D8] shrink-0">
                                {ed.edition_badge}
                              </span>
                            )}
                          </button>
                        )
                      })}
                    </div>
                  )}
                </div>
              )}

              {result.results.length > 1 && sameLibrary && (
                <div className="pt-2 flex items-center gap-2">
                  <button
                    type="button"
                    onClick={() => {
                      const resolved = resolveCatalogTracks(result.results)
                      if (resolved.length > 0) {
                        if (onPlayNow) {
                          onPlayNow(resolved)
                        } else {
                          onAddToQueue(resolved)
                        }
                        onClose()
                      }
                    }}
                    className="inline-flex items-center gap-1.5 rounded-xl bg-[#D4AF37] text-black px-4 py-2 text-xs font-semibold hover:bg-[#E0BE52] cursor-pointer"
                  >
                    <Play className="w-3.5 h-3.5 fill-current" />
                    Play all ({result.results.length})
                  </button>
                  <button
                    type="button"
                    onClick={() => {
                      const resolved = resolveCatalogTracks(result.results)
                      if (resolved.length > 0) {
                        onAddToQueue(resolved)
                        setMessage(`Added ${resolved.length} tracks to queue.`)
                        setResult(null)
                      }
                    }}
                    className="inline-flex items-center gap-1.5 rounded-xl bg-white/[0.08] hover:bg-white/[0.12] px-4 py-2 text-xs font-medium cursor-pointer"
                  >
                    <Plus className="w-3.5 h-3.5" />
                    Add all to queue
                  </button>
                </div>
              )}
            </div>
          )}
        </div>
      </div>
    </div>
  )
}

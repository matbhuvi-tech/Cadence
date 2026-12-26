import React, { useEffect, useId, useRef, useState } from 'react'
import { invoke } from '@tauri-apps/api/core'
import { Activity, KeyRound, Server, Settings, SlidersHorizontal, Sparkles, X } from 'lucide-react'
import type { CatalogProblemSummary, PrioritySettings } from '../../core/curatePriorities'
import { DebugDiagnosticsPanel } from '../CommandBar/DebugDiagnosticsPanel'
import { CuratePrioritySettingsForm } from '../Curate/CuratePriorityPopover'
import { GeminiConfigForm } from '../GeminiSetupScreen'
import { PlaybackEnginePanel } from './PlaybackEnginePanel'
import { useOptionalEngineController } from '../../context/EngineControllerContext'
import {
  formatRecommendationHostDisplay,
  postRecommendationService,
  readRecommendationHost,
  readRecommendationToken,
  readRecommendationVoiceLanguage,
  writeRecommendationHost,
  writeRecommendationVoiceLanguage,
  type RecommendationVoiceLanguage,
} from '../../services/recommendationSettings'
import { LocalRecommendationManager } from './LocalRecommendationManager'
import {
  DEFAULT_ARTWORK_MEMORY_ENTRIES,
  MAX_ARTWORK_MEMORY_ENTRIES,
  MIN_ARTWORK_MEMORY_ENTRIES,
  clampArtworkMemoryEntries,
  readStoredArtworkMemoryEntries,
  writeStoredArtworkMemoryEntries,
} from '../../services/engineClient'

export type CadenceSettingsTab = 'diagnostics' | 'engine' | 'recommendation' | 'priorities' | 'gemini'

interface CadenceSettingsModalProps {
  isOpen: boolean
  onClose: () => void
  initialTab?: CadenceSettingsTab
  prioritySettings: PrioritySettings
  prioritySummary: CatalogProblemSummary
  onSavePrioritySettings: (settings: PrioritySettings) => void
  onGeminiSaved?: () => void
  onGeminiRemoved?: () => void
}

const TABS: Array<{ id: CadenceSettingsTab; label: string; icon: React.ComponentType<{ className?: string }> }> = [
  { id: 'diagnostics', label: 'Diagnostics & Debug Logs', icon: Activity },
  { id: 'engine', label: 'Playback Engine', icon: Server },
  { id: 'recommendation', label: 'Recommendation Engine', icon: Sparkles },
  { id: 'priorities', label: 'Priority Settings', icon: SlidersHorizontal },
  { id: 'gemini', label: 'Gemini API Key', icon: KeyRound },
]

/**
 * Unified always-accessible Cadence Settings dialog built with native `<dialog>` top-layer semantics.
 */
export const CadenceSettingsModal: React.FC<CadenceSettingsModalProps> = ({
  isOpen,
  onClose,
  initialTab = 'diagnostics',
  prioritySettings,
  prioritySummary,
  onSavePrioritySettings,
  onGeminiSaved,
  onGeminiRemoved,
}) => {
  const baseId = useId()
  const titleId = `${baseId}-title`
  const dialogRef = useRef<HTMLDialogElement>(null)
  const tabRefs = useRef<Record<CadenceSettingsTab, HTMLButtonElement | null>>({
    diagnostics: null,
    engine: null,
    recommendation: null,
    priorities: null,
    gemini: null,
  })
  const [activeTab, setActiveTab] = useState<CadenceSettingsTab>(initialTab)
  const [pacerEnabled, setPacerEnabled] = useState<boolean>(true)
  const engine = useOptionalEngineController()
  const [artworkCapacityInput, setArtworkCapacityInput] = useState<number>(() =>
    engine?.artworkMemoryCapacity ?? readStoredArtworkMemoryEntries(),
  )
  const [recSavedOrigin, setRecSavedOrigin] = useState<string>(() => readRecommendationHost())
  const [recHostInput, setRecHostInput] = useState<string>(() =>
    formatRecommendationHostDisplay(readRecommendationHost()),
  )
  const [recTesting, setRecTesting] = useState(false)
  const [recTokenInput, setRecTokenInput] = useState('')
  const [recStatus, setRecStatus] = useState<{ kind: 'success' | 'error'; text: string } | null>(null)
  const [voiceLanguage, setVoiceLanguage] = useState<RecommendationVoiceLanguage>(() =>
    readRecommendationVoiceLanguage(),
  )

  useEffect(() => {
    if (isOpen) {
      setArtworkCapacityInput(engine?.artworkMemoryCapacity ?? readStoredArtworkMemoryEntries())
      const saved = readRecommendationHost()
      setRecSavedOrigin(saved)
      setRecHostInput(formatRecommendationHostDisplay(saved))
      setRecTokenInput('')
      setVoiceLanguage(readRecommendationVoiceLanguage())
      setRecStatus(null)
    }
  }, [isOpen, engine?.artworkMemoryCapacity])

  const handleSaveAndTestRecommendation = async (e: React.FormEvent) => {
    e.preventDefault()
    if (!recHostInput.trim()) {
      setRecStatus({ kind: 'error', text: 'Enter an IP address or host first.' })
      return
    }
    let origin = ''
    try {
      origin = writeRecommendationHost(recHostInput, recTokenInput)
    } catch (err) {
      setRecStatus({
        kind: 'error',
        text: err instanceof Error ? err.message : 'Invalid IP address or host.',
      })
      return
    }
    setRecSavedOrigin(origin)
    setRecTokenInput('')
    setRecHostInput(formatRecommendationHostDisplay(origin))
    setRecTesting(true)
    setRecStatus(null)
    try {
      const data = await postRecommendationService<{ library?: string }>(origin, 'pair')
      setRecStatus({
        kind: 'success',
        text: `Connected · Library: ${data.library || 'ready'} (${origin})`,
      })
    } catch (err) {
      setRecStatus({
        kind: 'error',
        text: err instanceof Error ? err.message : 'Saved address, but connection check failed.',
      })
    } finally {
      setRecTesting(false)
    }
  }

  const handleUseLocalEngine = async (origin: string) => {
    let normalized = origin
    try {
      normalized = writeRecommendationHost(origin)
    } catch (err) {
      setRecStatus({
        kind: 'error',
        text: err instanceof Error ? err.message : 'Invalid local engine address.',
      })
      return
    }
    setRecSavedOrigin(normalized)
    setRecHostInput(formatRecommendationHostDisplay(normalized))
    setRecTesting(true)
    setRecStatus(null)
    try {
      const data = await postRecommendationService<{ library?: string }>(normalized, 'pair')
      setRecStatus({
        kind: 'success',
        text: `Connected · Library: ${data.library || 'ready'} (${normalized})`,
      })
    } catch (err) {
      setRecStatus({
        kind: 'error',
        text: err instanceof Error ? err.message : 'Saved address, but connection check failed.',
      })
    } finally {
      setRecTesting(false)
    }
  }

  const handleClearRecommendation = () => {
    writeRecommendationHost('')
    setRecSavedOrigin('')
    setRecHostInput('')
    setRecTokenInput('')
    setRecStatus(null)
  }

  const applyArtworkCapacity = (nextValue: number) => {
    const clamped = clampArtworkMemoryEntries(nextValue)
    setArtworkCapacityInput(clamped)
    if (engine) {
      engine.setArtworkMemoryCapacity(clamped)
    } else {
      writeStoredArtworkMemoryEntries(clamped)
    }
  }

  useEffect(() => {
    if (!isOpen || activeTab !== 'engine') return
    invoke<boolean>('get_upnp_pacer_enabled')
      .then((val) => setPacerEnabled(Boolean(val)))
      .catch(() => {})
  }, [isOpen, activeTab])

  useEffect(() => {
    if (isOpen) {
      setActiveTab(initialTab)
    }
  }, [isOpen, initialTab])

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
      if (pressedOutside && isOutside(e)) {
        dialog.close()
      }
      pressedOutside = false
    }

    dialog.addEventListener('pointerdown', onPointerDown)
    dialog.addEventListener('pointerup', onPointerUp)
    return () => {
      dialog.removeEventListener('pointerdown', onPointerDown)
      dialog.removeEventListener('pointerup', onPointerUp)
    }
  }, [isOpen])

  const selectTabByIndex = (idx: number) => {
    const bounded = (idx + TABS.length) % TABS.length
    const nextTab = TABS[bounded].id
    setActiveTab(nextTab)
    const button = tabRefs.current[nextTab]
    button?.focus()
    button?.scrollIntoView?.({ block: 'nearest', inline: 'nearest' })
  }

  return (
    <dialog
      ref={dialogRef}
      aria-labelledby={titleId}
      onClose={onClose}
      {...({ closedby: 'any' } as Record<string, unknown>)}
      className="cadence-modal m-auto w-[min(46rem,calc(100vw-2rem))] max-h-[85vh] rounded-2xl border border-white/[0.12] bg-[#101218] p-0 text-white shadow-2xl"
    >
      {isOpen && (
        <div className="flex max-h-[85vh] flex-col overflow-hidden">
          <div className="flex items-center justify-between border-b border-white/[0.08] bg-[#141720] px-6 py-4 shrink-0">
            <div className="flex items-center gap-3">
              <div className="flex h-9 w-9 items-center justify-center rounded-xl border border-[#D4AF37]/30 bg-[#D4AF37]/10 text-[#D4AF37]">
                <Settings className="h-4.5 w-4.5" />
              </div>
              <div>
                <h1 id={titleId} className="text-base font-semibold tracking-wide text-white">
                  Cadence Settings
                </h1>
                <p className="text-xs text-white/50">
                  Diagnostics, playback engine, recommendation IP, priorities, and Gemini configuration
                </p>
              </div>
            </div>
            <button
              type="button"
              aria-label="Close Cadence Settings"
              onClick={onClose}
              className="rounded-lg p-1.5 text-white/50 hover:bg-white/[0.08] hover:text-white transition-colors cursor-pointer"
            >
              <X className="h-5 w-5" />
            </button>
          </div>

          <div
            role="tablist"
            aria-label="Cadence Settings sections"
            className="flex flex-nowrap overflow-x-auto border-b border-white/[0.08] bg-[#12141B] px-6 shrink-0"
          >
            {TABS.map((tab, idx) => {
              const Icon = tab.icon
              const selected = activeTab === tab.id
              return (
                <button
                  key={tab.id}
                  ref={(el) => {
                    tabRefs.current[tab.id] = el
                  }}
                  id={`${baseId}-tab-${tab.id}`}
                  type="button"
                  role="tab"
                  aria-selected={selected}
                  tabIndex={selected ? 0 : -1}
                  onClick={() => setActiveTab(tab.id)}
                  onKeyDown={(e) => {
                    if (e.key === 'ArrowRight') {
                      e.preventDefault()
                      selectTabByIndex(idx + 1)
                    } else if (e.key === 'ArrowLeft') {
                      e.preventDefault()
                      selectTabByIndex(idx - 1)
                    } else if (e.key === 'Home') {
                      e.preventDefault()
                      selectTabByIndex(0)
                    } else if (e.key === 'End') {
                      e.preventDefault()
                      selectTabByIndex(TABS.length - 1)
                    }
                  }}
                  className={`cadence-settings-tab flex-none flex items-center gap-2 px-4 py-3 text-xs font-medium transition-colors cursor-pointer whitespace-nowrap ${
                    selected ? 'text-[#D4AF37]' : 'text-white/60 hover:text-white'
                  }`}
                >
                  <Icon className="h-3.5 w-3.5 shrink-0" />
                  <span>{tab.label}</span>
                </button>
              )
            })}
          </div>

          <div className="flex-1 overflow-y-auto px-6 py-5">
            <div
              role="tabpanel"
              aria-labelledby={`${baseId}-tab-diagnostics`}
              hidden={activeTab !== 'diagnostics'}
            >
              <div className="rounded-xl border border-white/[0.08] bg-black/35 p-4">
                <h2 className="mb-1 text-sm font-semibold text-white">Help &amp; Troubleshooting</h2>
                <p className="mb-4 text-xs text-white/50">
                  Diagnose playback, library, or connection problems, inspect system health, and share redacted reports with Cadence Support.
                </p>
                <DebugDiagnosticsPanel isActive={isOpen && activeTab === 'diagnostics'} />
              </div>
            </div>

            <div
              role="tabpanel"
              aria-labelledby={`${baseId}-tab-engine`}
              hidden={activeTab !== 'engine'}
            >
              <PlaybackEnginePanel />
              <div className="mt-4 flex items-center justify-between gap-4 rounded-xl border border-white/[0.08] bg-black/35 p-4">
                <div>
                  <h3 className="text-sm font-semibold text-white">UPnP Stream Pacer</h3>
                  <p className="mt-0.5 text-xs text-white/50">
                    Pace UPnP audio delivery to match real-time playback. Disable to stream unpaced via TCP flow control (useful for testing Wi-Fi buffer behavior).
                  </p>
                </div>
                <button
                  type="button"
                  role="switch"
                  aria-checked={pacerEnabled}
                  onClick={() => {
                    const next = !pacerEnabled
                    setPacerEnabled(next)
                    invoke<boolean>('set_upnp_pacer_enabled', { enabled: next })
                      .then((val) => setPacerEnabled(Boolean(val)))
                      .catch(() => setPacerEnabled(!next))
                  }}
                  className={`relative inline-flex h-6 w-11 shrink-0 cursor-pointer items-center rounded-full border transition-colors ${
                    pacerEnabled
                      ? 'border-amber-400/50 bg-amber-500/80'
                      : 'border-white/15 bg-white/10'
                  }`}
                >
                  <span
                    className={`inline-block h-4 w-4 transform rounded-full bg-white transition-transform ${
                      pacerEnabled ? 'translate-x-6' : 'translate-x-1'
                    }`}
                  />
                </button>
              </div>
              <div className="mt-4 flex flex-wrap items-center justify-between gap-4 rounded-xl border border-white/[0.08] bg-black/35 p-4">
                <div className="min-w-[200px] flex-1">
                  <h3 className="text-sm font-semibold text-white">Desktop Artwork Memory Cache</h3>
                  <p className="mt-0.5 text-xs text-white/50">
                    Maximum album and artist covers kept decoded in desktop memory (default {DEFAULT_ARTWORK_MEMORY_ENTRIES.toLocaleString()} entries, range {MIN_ARTWORK_MEMORY_ENTRIES}–{MAX_ARTWORK_MEMORY_ENTRIES.toLocaleString()}).
                  </p>
                </div>
                <div className="flex items-center gap-2">
                  {[512, 1024, 2048, 4096].map((preset) => (
                    <button
                      key={preset}
                      type="button"
                      onClick={() => applyArtworkCapacity(preset)}
                      className={`rounded-lg border px-2.5 py-1 text-xs font-medium transition-colors cursor-pointer ${
                        artworkCapacityInput === preset
                          ? 'border-[#D4AF37]/60 bg-[#D4AF37]/15 text-[#D4AF37]'
                          : 'border-white/10 bg-white/[0.04] text-white/70 hover:bg-white/[0.08] hover:text-white'
                      }`}
                    >
                      {preset}
                    </button>
                  ))}
                  <input
                    type="number"
                    aria-label="Desktop Artwork Memory Cache capacity"
                    min={MIN_ARTWORK_MEMORY_ENTRIES}
                    max={MAX_ARTWORK_MEMORY_ENTRIES}
                    step={128}
                    value={artworkCapacityInput}
                    onChange={(e) => {
                      const val = Number(e.target.value)
                      if (Number.isFinite(val)) {
                        setArtworkCapacityInput(val)
                      }
                    }}
                    onBlur={() => applyArtworkCapacity(artworkCapacityInput)}
                    onKeyDown={(e) => {
                      if (e.key === 'Enter') {
                        applyArtworkCapacity(artworkCapacityInput)
                      }
                    }}
                    className="w-20 rounded-lg border border-white/15 bg-black/50 px-2.5 py-1 text-right text-xs text-white focus:border-[#D4AF37]/60 focus:outline-none"
                  />
                </div>
              </div>
            </div>

            <div
              role="tabpanel"
              aria-labelledby={`${baseId}-tab-recommendation`}
              hidden={activeTab !== 'recommendation'}
              className="space-y-4"
            >
              <div className="rounded-xl border border-white/[0.08] bg-black/35 p-4">
                <h2 className="mb-1 text-sm font-semibold text-white">Recommendation Engine</h2>
                <p className="mb-4 text-xs text-white/50">
                  Connect to a Recommendation Engine by IP address.
                </p>
                <form onSubmit={(e) => void handleSaveAndTestRecommendation(e)} className="space-y-3">
                  <div>
                    <label
                      htmlFor={`${baseId}-rec-host`}
                      className="mb-1.5 block text-xs font-medium text-white/80"
                    >
                      IP address
                    </label>
                    <input
                      id={`${baseId}-rec-host`}
                      aria-label="Recommendation Engine IP address"
                      type="text"
                      value={recHostInput}
                      disabled={recTesting}
                      onChange={(e) => {
                        setRecHostInput(e.target.value)
                        setRecTokenInput('')
                        setRecStatus(null)
                      }}
                      placeholder="192.168.1.50"
                      className="w-full rounded-xl border border-white/15 bg-black/50 px-3 py-2 text-sm text-white placeholder:text-white/35 focus:border-[#D4AF37]/60 focus:outline-none"
                    />
                    <p className="mt-1.5 text-[11px] text-white/45">
                      Enter the LAN IP address (defaults to https://&lt;ip&gt;:8443) or a full HTTPS origin.
                      {recSavedOrigin ? ` Saved: ${recSavedOrigin}` : ''}
                    </p>
                  </div>

                  <div>
                    <label htmlFor={`${baseId}-rec-token`} className="mb-1.5 block text-xs font-medium text-white/80">Query token (if required)</label>
                    <input id={`${baseId}-rec-token`} aria-label="Recommendation Engine query token" type="password" autoComplete="off" value={recTokenInput} disabled={recTesting} onChange={(e) => setRecTokenInput(e.target.value)} placeholder={readRecommendationToken(recSavedOrigin) ? 'Token saved for this address' : 'Enter query token'} className="w-full rounded-xl border border-white/15 bg-black/50 px-3 py-2 text-sm text-white" />
                    <p className="mt-1.5 text-[11px] text-white/45">Saved on this device and used only for this engine address.</p>
                  </div>

                  <div className="flex flex-wrap items-center gap-2">
                    <button
                      type="submit"
                      disabled={recTesting || !recHostInput.trim()}
                      className="rounded-xl bg-[#D4AF37] px-4 py-2 text-xs font-semibold text-black transition-colors hover:bg-[#E0BE52] disabled:opacity-40 cursor-pointer"
                    >
                      {recTesting ? 'Testing connection…' : 'Save & Test Connection'}
                    </button>
                    {recSavedOrigin && (
                      <button
                        type="button"
                        disabled={recTesting}
                        onClick={handleClearRecommendation}
                        className="rounded-xl border border-white/15 bg-white/[0.05] px-3.5 py-2 text-xs font-medium text-white/80 transition-colors hover:bg-white/[0.10] cursor-pointer"
                      >
                        Clear
                      </button>
                    )}
                  </div>

                  {recStatus && (
                    <p
                      role="status"
                      className={`text-xs ${
                        recStatus.kind === 'success' ? 'text-emerald-300' : 'text-amber-300'
                      }`}
                    >
                      {recStatus.text}
                    </p>
                  )}
                </form>

                <div className="mt-4 border-t border-white/[0.08] pt-4">
                  <label
                    htmlFor={`${baseId}-voice-lang`}
                    className="mb-1 block text-xs font-medium text-white/80"
                  >
                    Voice Recognition Language
                  </label>
                  <p className="mb-2 text-[11px] text-white/45">
                    Voice requests are transcribed in English (Latin script) to match library tags and movie names.
                  </p>
                  <select
                    id={`${baseId}-voice-lang`}
                    aria-label="Spoken language"
                    value={voiceLanguage}
                    disabled
                    onChange={(e) => setVoiceLanguage(writeRecommendationVoiceLanguage(e.target.value))}
                    className="w-full rounded-xl border border-white/15 bg-black/50 px-3 py-2 text-xs text-white/80 disabled:opacity-80 focus:border-[#D4AF37]/60 focus:outline-none"
                  >
                    <option value="en">English (Latin script)</option>
                  </select>
                </div>
              </div>
              <LocalRecommendationManager
                active={isOpen && activeTab === 'recommendation'}
                onUseEngineAddress={(origin) => void handleUseLocalEngine(origin)}
              />
            </div>

            <div
              role="tabpanel"
              aria-labelledby={`${baseId}-tab-priorities`}
              hidden={activeTab !== 'priorities'}
            >
              <div className="rounded-xl border border-white/[0.08] bg-black/35 p-4">
                <h2 className="mb-1 text-sm font-semibold text-white">Priority Settings</h2>
                <p className="mb-3 text-xs text-white/50">
                  Assign urgency tiers for Curate metadata issue detection and album ranking.
                </p>
                <CuratePrioritySettingsForm
                  key={isOpen && activeTab === 'priorities' ? 'priorities-open' : 'priorities-closed'}
                  settings={prioritySettings}
                  summary={prioritySummary}
                  onSave={onSavePrioritySettings}
                />
              </div>
            </div>

            <div
              role="tabpanel"
              aria-labelledby={`${baseId}-tab-gemini`}
              hidden={activeTab !== 'gemini'}
            >
              <div className="rounded-xl border border-white/[0.08] bg-black/35 p-4">
                <h2 className="mb-1 text-sm font-semibold text-white">Gemini API Key &amp; Model</h2>
                <p className="mb-4 text-xs text-white/50">
                  Manage the encrypted Gemini API key and model used for musicology enrichment and album provenance.
                </p>
                <GeminiConfigForm
                  isConfigured
                  compact
                  onConfigured={() => onGeminiSaved?.()}
                  onRemoved={onGeminiRemoved}
                />
              </div>
            </div>
          </div>
        </div>
      )}
    </dialog>
  )
}


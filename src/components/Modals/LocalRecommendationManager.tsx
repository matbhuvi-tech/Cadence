import React, { useCallback, useEffect, useState } from 'react'
import {
  fetchLocalRecommendationCert,
  fetchLocalRecommendationStatus,
  installLocalRecommendationAddon,
  restartLocalRecommendationEngine,
  rotateLocalRecommendationToken,
  updateLocalRecommendationConfig,
  type LocalRecPack,
  type LocalRecStatus,
} from '../../services/recommendationSetupService'

export interface LocalRecommendationManagerProps {
  active: boolean
  onUseEngineAddress?: (origin: string) => void
}

function downloadTextFile(filename: string, contents: string) {
  const blob = new Blob([contents], { type: 'application/x-pem-file' })
  const url = URL.createObjectURL(blob)
  const a = document.createElement('a')
  a.href = url
  a.download = filename
  document.body.appendChild(a)
  a.click()
  document.body.removeChild(a)
  URL.revokeObjectURL(url)
}

export const LocalRecommendationManager: React.FC<LocalRecommendationManagerProps> = ({
  active,
  onUseEngineAddress,
}) => {
  const [status, setStatus] = useState<LocalRecStatus | null>(null)
  const [loading, setLoading] = useState(false)
  const [unavailable, setUnavailable] = useState(false)
  const [tokenVisible, setTokenVisible] = useState(false)
  const [originsInput, setOriginsInput] = useState('')
  const [maskInput, setMaskInput] = useState('')
  const [quotaInput, setQuotaInput] = useState('4096')
  const [llmUrlInput, setLlmUrlInput] = useState('')
  const [llmModelInput, setLlmModelInput] = useState('')
  const [busyAction, setBusyAction] = useState<string | null>(null)
  const [feedback, setFeedback] = useState<{ kind: 'success' | 'error'; text: string } | null>(null)

  const syncFieldsFromStatus = useCallback((data: LocalRecStatus, force = false) => {
    setOriginsInput((prev) => (force || !prev ? (data.config.origins || []).join(', ') : prev))
    setMaskInput((prev) =>
      force || !prev
        ? data.config.mask != null
          ? `0x${Number(data.config.mask).toString(16)}`
          : ''
        : prev,
    )
    setQuotaInput((prev) =>
      force || prev === '4096' ? String(data.config.audio_stage_quota_mib || 4096) : prev,
    )
    setLlmUrlInput((prev) => (force || !prev ? String(data.config.llm_url || '') : prev))
    setLlmModelInput((prev) => (force || !prev ? String(data.config.llm_model || '') : prev))
  }, [])

  const loadStatus = useCallback(
    async (refreshHw = false, forceFields = false) => {
      setLoading(true)
      const data = await fetchLocalRecommendationStatus(refreshHw)
      setLoading(false)
      if (!data) {
        setStatus(null)
        setUnavailable(true)
        return
      }
      setUnavailable(false)
      setStatus(data)
      syncFieldsFromStatus(data, forceFields)
    },
    [syncFieldsFromStatus],
  )

  // Fetch once when tab becomes active; never poll while idle.
  useEffect(() => {
    if (!active) return
    void loadStatus(true, true)
  }, [active, loadStatus])

  const anyRunning = Boolean(status?.packs.some((p) => p.job?.state === 'running'))

  // Bounded 2s status refresh strictly while a user-initiated AI pack install is running.
  useEffect(() => {
    if (!active || !anyRunning) return
    const timer = window.setInterval(() => {
      void loadStatus(false, false)
    }, 2000)
    return () => window.clearInterval(timer)
  }, [active, anyRunning, loadStatus])

  const copyText = async (value: string, label: string) => {
    try {
      await navigator.clipboard.writeText(value)
      setFeedback({ kind: 'success', text: `Copied ${label}.` })
    } catch {
      setFeedback({ kind: 'error', text: `Could not copy ${label}.` })
    }
  }

  const handleSaveOrigins = async () => {
    const origins = originsInput
      .split(',')
      .map((s) => s.trim())
      .filter(Boolean)
    setBusyAction('origins')
    setFeedback(null)
    try {
      await updateLocalRecommendationConfig({ origins })
      await restartLocalRecommendationEngine()
      setFeedback({ kind: 'success', text: 'Saved allowed origins. Restarting local engine…' })
    } catch (err) {
      setFeedback({
        kind: 'error',
        text: err instanceof Error ? err.message : 'Failed saving allowed origins.',
      })
    } finally {
      setBusyAction(null)
    }
  }

  const handleSaveAdvanced = async () => {
    const patch: {
      mask?: string
      audio_stage_quota_mib?: number
      llm_url?: string
      llm_model?: string | null
    } = {
      audio_stage_quota_mib: Number(quotaInput || 4096),
      llm_url: llmUrlInput.trim(),
      llm_model: llmModelInput.trim() || null,
    }
    if (maskInput.trim()) patch.mask = maskInput.trim()
    setBusyAction('advanced')
    setFeedback(null)
    try {
      await updateLocalRecommendationConfig(patch)
      await restartLocalRecommendationEngine()
      setFeedback({ kind: 'success', text: 'Saved advanced settings. Restarting local engine…' })
    } catch (err) {
      setFeedback({
        kind: 'error',
        text: err instanceof Error ? err.message : 'Failed saving advanced settings.',
      })
    } finally {
      setBusyAction(null)
    }
  }

  const handleRotateToken = async () => {
    setBusyAction('rotate')
    setFeedback(null)
    try {
      await rotateLocalRecommendationToken()
      setTokenVisible(true)
      setFeedback({
        kind: 'success',
        text: 'Ingest token rotated. Update your Playback Engine with the new token.',
      })
      await loadStatus(false, true)
    } catch (err) {
      setFeedback({
        kind: 'error',
        text: err instanceof Error ? err.message : 'Failed rotating ingest token.',
      })
    } finally {
      setBusyAction(null)
    }
  }

  const handleDownloadCert = async () => {
    setBusyAction('cert')
    setFeedback(null)
    try {
      const pem = await fetchLocalRecommendationCert()
      downloadTextFile('server.pem', pem)
      setFeedback({ kind: 'success', text: 'Downloaded server.pem.' })
    } catch (err) {
      setFeedback({
        kind: 'error',
        text: err instanceof Error ? err.message : 'Failed downloading certificate.',
      })
    } finally {
      setBusyAction(null)
    }
  }

  const handleRestart = async () => {
    setBusyAction('restart')
    setFeedback(null)
    try {
      await restartLocalRecommendationEngine()
      setFeedback({ kind: 'success', text: 'Restart requested for local Recommendation Engine.' })
    } catch (err) {
      setFeedback({
        kind: 'error',
        text: err instanceof Error ? err.message : 'Failed restarting engine.',
      })
    } finally {
      setBusyAction(null)
    }
  }

  const handleInstallPack = async (packId: LocalRecPack['id']) => {
    setBusyAction(`install:${packId}`)
    setFeedback(null)
    try {
      await installLocalRecommendationAddon(packId)
      setFeedback({ kind: 'success', text: `Started setup for ${packId}.` })
      await loadStatus(false, false)
    } catch (err) {
      setFeedback({
        kind: 'error',
        text: err instanceof Error ? err.message : `Failed starting setup for ${packId}.`,
      })
    } finally {
      setBusyAction(null)
    }
  }

  if (unavailable) {
    return (
      <div className="rounded-xl border border-white/[0.08] bg-black/35 p-4">
        <div className="flex items-center justify-between gap-3">
          <div>
            <h3 className="text-sm font-semibold text-white">Local Engine &amp; AI Models</h3>
            <p className="mt-0.5 text-xs text-white/50">
              Local Recommendation Engine not detected on this PC (127.0.0.1:8444). Install or
              start Cadence Recommendation Engine to manage AI models here.
            </p>
          </div>
          <button
            type="button"
            disabled={loading}
            onClick={() => void loadStatus(true, true)}
            className="shrink-0 rounded-xl border border-white/15 bg-white/[0.05] px-3 py-1.5 text-xs font-medium text-white/85 transition-colors hover:bg-white/[0.10] disabled:opacity-40 cursor-pointer"
          >
            {loading ? 'Checking…' : 'Retry'}
          </button>
        </div>
      </div>
    )
  }

  if (!status) {
    return (
      <div className="rounded-xl border border-white/[0.08] bg-black/35 p-4 text-xs text-white/55">
        Checking local Recommendation Engine (127.0.0.1:8444)…
      </div>
    )
  }

  const hw = status.hardware
  const gpuText = hw.gpu.present
    ? `${hw.gpu.name || 'NVIDIA GPU'}${hw.gpu.vram_mib ? ` (${Math.round(hw.gpu.vram_mib / 1024)} GB)` : ''}`
    : 'Not detected (CPU mode)'
  const memDiskText = `${hw.ram_gib != null ? `${hw.ram_gib} GB RAM` : 'RAM ?'} · ${
    hw.disk_free_gib != null ? `${hw.disk_free_gib} GB free` : 'Disk ?'
  }`
  const llmLabel = hw.ollama.backend === 'openai' ? 'Local LLM (OpenAI)' : 'Ollama'
  const ollamaText = hw.ollama.running
    ? `Running (${hw.ollama.models.length} models)`
    : hw.ollama.installed
      ? 'Installed (not running)'
      : 'Not installed'
  const wslText = hw.wsl.essentia_ready
    ? 'Ubuntu-24.04 + Essentia ready'
    : hw.wsl.ubuntu_installed
      ? 'Ubuntu-24.04 ready'
      : hw.wsl.available
        ? 'WSL2 present (needs Ubuntu)'
        : 'Not installed'

  return (
    <div className="space-y-4">
      {/* Local Engine Pairing & Actions */}
      <div className="rounded-xl border border-white/[0.08] bg-black/35 p-4 space-y-3">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <div>
            <h3 className="text-sm font-semibold text-white">Local Engine &amp; Pairing</h3>
            <p className="text-xs text-white/50">
              Manage the Recommendation Engine running on this PC (127.0.0.1:8444).
            </p>
          </div>
          <div className="flex items-center gap-2">
            <button
              type="button"
              disabled={loading}
              onClick={() => void loadStatus(true, false)}
              className="rounded-lg border border-white/15 bg-white/[0.05] px-2.5 py-1.5 text-[11px] font-medium text-white/80 hover:bg-white/[0.10] disabled:opacity-40 cursor-pointer"
            >
              {loading ? 'Refreshing…' : 'Refresh'}
            </button>
            <button
              type="button"
              disabled={busyAction !== null}
              onClick={() => void handleRestart()}
              className="rounded-lg bg-[#D4AF37] px-2.5 py-1.5 text-[11px] font-semibold text-black hover:bg-[#E0BE52] disabled:opacity-40 cursor-pointer"
            >
              Restart Engine
            </button>
          </div>
        </div>

        <div className="grid gap-2 sm:grid-cols-2">
          <div className="rounded-lg border border-white/[0.07] bg-black/40 p-2.5">
            <div className="text-[10px] uppercase tracking-wider text-white/45">Engine Address</div>
            <div className="mt-1 font-mono text-xs text-white break-all">{status.engine_url}</div>
          </div>
          <div className="rounded-lg border border-white/[0.07] bg-black/40 p-2.5">
            <div className="text-[10px] uppercase tracking-wider text-white/45">Ingest Token</div>
            <div className="mt-1 font-mono text-xs text-white break-all">
              {tokenVisible
                ? status.ingest_token || 'Not generated'
                : status.ingest_token
                  ? '••••••••••••••••'
                  : 'Not set'}
            </div>
          </div>
        </div>

        <div className="flex flex-wrap gap-2">
          {onUseEngineAddress && status.engine_url && (
            <button
              type="button"
              onClick={() => onUseEngineAddress(status.engine_url)}
              className="rounded-lg bg-[#D4AF37]/20 border border-[#D4AF37]/40 px-2.5 py-1.5 text-[11px] font-semibold text-[#F0C97A] hover:bg-[#D4AF37]/30 cursor-pointer"
            >
              Use This PC
            </button>
          )}
          <button
            type="button"
            onClick={() => void copyText(status.engine_url, 'address')}
            className="rounded-lg border border-white/15 bg-white/[0.05] px-2.5 py-1.5 text-[11px] font-medium text-white/80 hover:bg-white/[0.10] cursor-pointer"
          >
            Copy Address
          </button>
          <button
            type="button"
            onClick={() => setTokenVisible((v) => !v)}
            className="rounded-lg border border-white/15 bg-white/[0.05] px-2.5 py-1.5 text-[11px] font-medium text-white/80 hover:bg-white/[0.10] cursor-pointer"
          >
            {tokenVisible ? 'Hide Token' : 'Show Token'}
          </button>
          <button
            type="button"
            disabled={!status.ingest_token}
            onClick={() => void copyText(status.ingest_token, 'ingest token')}
            className="rounded-lg border border-white/15 bg-white/[0.05] px-2.5 py-1.5 text-[11px] font-medium text-white/80 hover:bg-white/[0.10] disabled:opacity-40 cursor-pointer"
          >
            Copy Token
          </button>
          <button
            type="button"
            disabled={busyAction !== null}
            onClick={() => void handleRotateToken()}
            className="rounded-lg border border-white/15 bg-white/[0.05] px-2.5 py-1.5 text-[11px] font-medium text-white/80 hover:bg-white/[0.10] disabled:opacity-40 cursor-pointer"
          >
            Rotate Token
          </button>
          <button
            type="button"
            disabled={busyAction !== null}
            onClick={() => void handleDownloadCert()}
            className="rounded-lg border border-white/15 bg-white/[0.05] px-2.5 py-1.5 text-[11px] font-medium text-white/80 hover:bg-white/[0.10] disabled:opacity-40 cursor-pointer"
          >
            Download server.pem
          </button>
        </div>

        <div>
          <label className="mb-1 block text-[11px] font-medium text-white/75">
            Allowed Playback Engine / Remote Origins
          </label>
          <div className="flex flex-wrap gap-2">
            <input
              type="text"
              value={originsInput}
              onChange={(e) => setOriginsInput(e.target.value)}
              placeholder="https://localhost, https://192.168.1.10:4040"
              className="min-w-[200px] flex-1 rounded-lg border border-white/15 bg-black/50 px-3 py-1.5 text-xs text-white placeholder:text-white/35 focus:border-[#D4AF37]/60 focus:outline-none"
            />
            <button
              type="button"
              disabled={busyAction !== null}
              onClick={() => void handleSaveOrigins()}
              className="rounded-lg border border-white/15 bg-white/[0.08] px-3 py-1.5 text-xs font-medium text-white hover:bg-white/[0.14] disabled:opacity-40 cursor-pointer"
            >
              Save &amp; Restart
            </button>
          </div>
        </div>

        {feedback && (
          <p
            role="status"
            className={`text-xs ${
              feedback.kind === 'success' ? 'text-emerald-300' : 'text-amber-300'
            }`}
          >
            {feedback.text}
          </p>
        )}
      </div>

      {/* Hardware Readiness */}
      <div className="rounded-xl border border-white/[0.08] bg-black/35 p-4">
        <h3 className="mb-2.5 text-sm font-semibold text-white">Hardware Readiness</h3>
        <div className="grid gap-2 sm:grid-cols-2">
          <div className="rounded-lg border border-white/[0.07] bg-black/40 p-2.5">
            <div className="text-[10px] uppercase tracking-wider text-white/45">NVIDIA GPU</div>
            <div className="mt-1 text-xs font-medium text-white">{gpuText}</div>
          </div>
          <div className="rounded-lg border border-white/[0.07] bg-black/40 p-2.5">
            <div className="text-[10px] uppercase tracking-wider text-white/45">
              Memory / Disk Free
            </div>
            <div className="mt-1 text-xs font-medium text-white">{memDiskText}</div>
          </div>
          <div className="rounded-lg border border-white/[0.07] bg-black/40 p-2.5">
            <div className="text-[10px] uppercase tracking-wider text-white/45">{llmLabel}</div>
            <div className="mt-1 text-xs font-medium text-white">{ollamaText}</div>
          </div>
          <div className="rounded-lg border border-white/[0.07] bg-black/40 p-2.5">
            <div className="text-[10px] uppercase tracking-wider text-white/45">WSL2 (Essentia)</div>
            <div className="mt-1 text-xs font-medium text-white">{wslText}</div>
          </div>
        </div>
      </div>

      {/* AI Capabilities */}
      <div className="rounded-xl border border-white/[0.08] bg-black/35 p-4 space-y-2.5">
        <h3 className="text-sm font-semibold text-white">AI Capabilities</h3>
        {status.packs.map((pack) => {
          const jobState = pack.job?.state || 'idle'
          const isRunning = jobState === 'running'
          const badgeClass = pack.installed
            ? 'border-emerald-400/35 bg-emerald-400/10 text-emerald-300'
            : jobState === 'failed'
              ? 'border-red-400/35 bg-red-400/10 text-red-300'
              : 'border-amber-400/35 bg-amber-400/10 text-amber-300'
          const badgeLabel = pack.installed
            ? 'Installed'
            : isRunning
              ? 'Installing…'
              : jobState === 'action_required'
                ? 'Action Needed'
                : jobState === 'failed'
                  ? 'Failed'
                  : 'Not Installed'

          return (
            <div
              key={pack.id}
              className="rounded-lg border border-white/[0.07] bg-black/40 p-3 space-y-2"
            >
              <div className="flex flex-wrap items-start justify-between gap-2">
                <div className="min-w-0 flex-1">
                  <div className="flex flex-wrap items-center gap-2">
                    <span className="text-xs font-semibold text-white">{pack.title}</span>
                    <span className={`rounded-full border px-2 py-0.5 text-[10px] font-semibold ${badgeClass}`}>
                      {badgeLabel}
                    </span>
                  </div>
                  <p className="mt-1 text-[11.5px] text-white/60">{pack.description}</p>
                  <p className="mt-0.5 text-[11px] text-white/40">
                    {pack.size_hint} · {pack.requirements}
                  </p>
                </div>
                {pack.can_install && (
                  <button
                    type="button"
                    disabled={isRunning || busyAction === `install:${pack.id}`}
                    onClick={() => void handleInstallPack(pack.id)}
                    className={`shrink-0 rounded-lg px-3 py-1.5 text-xs font-semibold transition-colors disabled:opacity-45 cursor-pointer ${
                      pack.installed
                        ? 'border border-white/15 bg-white/[0.06] text-white/85 hover:bg-white/[0.12]'
                        : 'bg-[#D4AF37] text-black hover:bg-[#E0BE52]'
                    }`}
                  >
                    {isRunning ? 'Installing…' : pack.installed ? 'Reinstall / Verify' : 'Install'}
                  </button>
                )}
              </div>
              {pack.job?.logs && pack.job.logs.length > 0 && (
                <pre className="max-h-36 overflow-auto rounded-lg border border-white/[0.07] bg-[#0a0b0e] p-2 font-mono text-[10.5px] text-slate-300 whitespace-pre-wrap">
                  {pack.job.logs.join('\n')}
                </pre>
              )}
            </div>
          )
        })}
      </div>

      {/* Advanced Settings & Logs */}
      <details className="rounded-xl border border-white/[0.08] bg-black/35 p-4">
        <summary className="cursor-pointer text-xs font-medium text-white/75 hover:text-white">
          Advanced Settings &amp; Engine Logs
        </summary>
        <div className="mt-3 space-y-3">
          <div className="grid gap-3 sm:grid-cols-2">
            <div>
              <label className="mb-1 block text-[11px] text-white/70">
                CPU Affinity Mask (excludes Core 0 &amp; 1)
              </label>
              <input
                type="text"
                value={maskInput}
                onChange={(e) => setMaskInput(e.target.value)}
                className="w-full rounded-lg border border-white/15 bg-black/50 px-3 py-1.5 font-mono text-xs text-white focus:border-[#D4AF37]/60 focus:outline-none"
              />
            </div>
            <div>
              <label className="mb-1 block text-[11px] text-white/70">
                Audio Staging Quota (MiB)
              </label>
              <input
                type="number"
                min={256}
                step={256}
                value={quotaInput}
                onChange={(e) => setQuotaInput(e.target.value)}
                className="w-full rounded-lg border border-white/15 bg-black/50 px-3 py-1.5 text-xs text-white focus:border-[#D4AF37]/60 focus:outline-none"
              />
            </div>
            <div>
              <label htmlFor="local-llm-url" className="mb-1 block text-[11px] text-white/70">
                Local LLM Endpoint
              </label>
              <input
                id="local-llm-url"
                type="text"
                value={llmUrlInput}
                onChange={(e) => setLlmUrlInput(e.target.value)}
                placeholder="http://127.0.0.1:11434 or http://127.0.0.1:47831/v1"
                className="w-full rounded-lg border border-white/15 bg-black/50 px-3 py-1.5 font-mono text-xs text-white placeholder:text-white/35 focus:border-[#D4AF37]/60 focus:outline-none"
              />
            </div>
            <div>
              <label htmlFor="local-llm-model" className="mb-1 block text-[11px] text-white/70">
                Local LLM Model
              </label>
              <input
                id="local-llm-model"
                type="text"
                value={llmModelInput}
                onChange={(e) => setLlmModelInput(e.target.value)}
                placeholder="e.g. qwen4-35b-a3b-gsq-rco-iq3_s"
                className="w-full rounded-lg border border-white/15 bg-black/50 px-3 py-1.5 font-mono text-xs text-white placeholder:text-white/35 focus:border-[#D4AF37]/60 focus:outline-none"
              />
            </div>
          </div>
          <button
            type="button"
            disabled={busyAction !== null}
            onClick={() => void handleSaveAdvanced()}
            className="rounded-lg border border-white/15 bg-white/[0.08] px-3 py-1.5 text-xs font-medium text-white hover:bg-white/[0.14] disabled:opacity-40 cursor-pointer"
          >
            Save Advanced &amp; Restart
          </button>
          <pre className="max-h-40 overflow-auto rounded-lg border border-white/[0.07] bg-[#0a0b0e] p-2.5 font-mono text-[10.5px] text-slate-300 whitespace-pre-wrap">
            {status.log_tail || 'No log output yet.'}
          </pre>
        </div>
      </details>
    </div>
  )
}

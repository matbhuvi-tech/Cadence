import { EnrichmentStatusPage } from './EnrichmentStatusPage'
import React, { useCallback, useEffect, useState } from 'react'
import {
  Clock,
  FolderPlus,
  HardDrive,
  Image as ImageIcon,
  Network,
  Pause,
  RefreshCw,
  RotateCw,
  Sparkles,
  X,
} from 'lucide-react'
import { StorageMount, WatchedFolder } from '../../core/types'
import type {
  EngineEnrichmentStatus,
  EngineFolderRecord,
  EngineNetworkShareRecord,
  EngineScanStatus,
  EngineSmbSupportStatus,
  RootEnrichmentProgress,
} from '../../core/coreProtocol'
import { formatEngineScanSummary } from '../../core/scanStatus'
import { useOptionalEngineController } from '../../context/EngineControllerContext'
import { StorageFolderRow } from './StorageFolderRow'
import { AddMusicFolderModal } from './AddMusicFolderModal'
import { NetworkConnectionsModal } from './NetworkConnectionsModal'

interface StorageManagerModalProps {
  onReview?: () => void
  isOpen: boolean
  onClose: () => void
  mounts: StorageMount[]
  watchedFolders: WatchedFolder[]
  totalTracksCount: number
  isCoreEngineActive?: boolean
  activeEngineLabel?: string
  onSwitchToLocalEngine?: () => void
  onRefreshLibrary: () => void
  onTriggerScan: (folderPath: string, forceFull?: boolean) => void
  onToggleMountLock: (mountId: string) => void
  onToggleMountStatus: (mountId: string, currentStatus: string) => void
  showToast: (msg: string) => void
}

export function findRootEnrichmentProgress(
  status: EngineEnrichmentStatus | null,
  folderId: string,
): RootEnrichmentProgress | null {
  return status?.roots.find((r) => r.folderId === folderId) ?? null
}

export function humanizeScanError(rawMessage: string): {
  summary: string
  detail: string
} {
  const lower = rawMessage.toLowerCase()
  if (lower.includes('timestamp segment is too short') || lower.includes('invalid timestamp')) {
    return {
      summary: 'Malformed date/timestamp tag in audio file',
      detail: rawMessage,
    }
  }
  if (lower.includes('does not contain a "data" chunk')) {
    return {
      summary: 'Corrupt or incomplete WAV file (missing PCM audio data chunk) — skipped',
      detail: rawMessage,
    }
  }
  if (
    lower.includes('symlinks are not authorized') ||
    lower.includes('too many levels of symbolic links')
  ) {
    return {
      summary: 'Symbolic link skipped for security',
      detail: rawMessage,
    }
  }
  return {
    summary: rawMessage,
    detail: '',
  }
}

export type RootScanState = 'scanning' | 'queued' | 'deferred' | 'unscanned' | 'idle'

export function getRootScanState(
  folder: Pick<EngineFolderRecord, 'id' | 'lastScannedAt'>,
  scanStatus: EngineScanStatus | null,
): RootScanState {
  if (scanStatus?.status === 'running' && scanStatus.folderId === folder.id) {
    return scanStatus.deferred ? 'deferred' : 'scanning'
  }
  if (
    (scanStatus?.status === 'queued' || scanStatus?.status === 'running') &&
    (scanStatus.folderId === folder.id ||
      scanStatus.roots?.some((r) => r.id === folder.id))
  ) {
    if (scanStatus.status === 'queued') {
      return scanStatus.deferred ? 'deferred' : 'queued'
    }
    return 'queued'
  }
  if (folder.lastScannedAt === null) {
    return 'unscanned'
  }
  return 'idle'
}

export function formatRootEnrichmentHeadline(
  rootProgress: RootEnrichmentProgress,
  scanState: RootScanState,
  processed?: number,
): {
  headline: string
  showArtPercent: boolean
  barPercent: number
  barTone: 'emerald' | 'gold' | 'neutral'
} {
  if (rootProgress.totalAlbums === 0) {
    switch (scanState) {
      case 'scanning':
        return {
          headline:
            processed && processed > 0
              ? `Scanning subfolders… (${processed.toLocaleString()} items checked) · 0 albums indexed yet`
              : 'Scanning subfolders… · 0 albums indexed yet',
          showArtPercent: false,
          barPercent: 0,
          barTone: 'neutral',
        }
      case 'queued':
        return {
          headline: 'Scan queued · Waiting to index subfolders',
          showArtPercent: false,
          barPercent: 0,
          barTone: 'neutral',
        }
      case 'deferred':
        return {
          headline: 'Scan paused during playback/cooldown · 0 albums indexed yet',
          showArtPercent: false,
          barPercent: 0,
          barTone: 'neutral',
        }
      case 'unscanned':
        return {
          headline: 'Not scanned yet · Run Quick Rescan to index subfolders',
          showArtPercent: false,
          barPercent: 0,
          barTone: 'neutral',
        }
      default:
        return {
          headline: 'No albums indexed (0 albums)',
          showArtPercent: false,
          barPercent: 0,
          barTone: 'neutral',
        }
    }
  }

  const pct = Math.max(0, Math.min(100, rootProgress.coveragePercent))
  return {
    headline: `Albums checked ${pct}% (${rootProgress.coveredAlbums}/${rootProgress.totalAlbums} albums)`,
    showArtPercent: true,
    barPercent: pct,
    barTone: pct >= 100 ? 'emerald' : 'gold',
  }
}

export function formatEnrichmentStateLabel(status: EngineEnrichmentStatus): string {
  switch (status.state) {
    case 'active':
      return 'Active'
    case 'cooldown':
      return `Cooldown${status.cooldownRemainingSecs ? ` (${status.cooldownRemainingSecs}s)` : ''}`
    case 'paused_playback':
      return 'Paused (Playback)'
    case 'user_paused':
      return 'Paused'
    case 'disabled':
      return 'Disabled'
    case 'complete':
      return 'Complete'
    default:
      return status.state
  }
}

function getEnrichmentCardBadgeLabel(status: EngineEnrichmentStatus): string {
  if (status.state === 'paused_playback') return 'Paused during playback'
  return formatEnrichmentStateLabel(status)
}

export const StorageManagerModal: React.FC<StorageManagerModalProps> = ({
  isOpen,
  onClose, onReview,
  watchedFolders,
  totalTracksCount,
  activeEngineLabel = 'Playback Engine',
  onRefreshLibrary,
  showToast,
}) => {
  const engine = useOptionalEngineController()
  const engineClient = engine?.engineClient ?? null

  const [showFlow, setShowFlow] = useState(false)
  useEffect(() => { setShowFlow(false) }, [isOpen, engineClient])
  const [engineFolders, setEngineFolders] = useState<EngineFolderRecord[]>([])
  const [scanStatus, setScanStatus] = useState<EngineScanStatus | null>(null)
  const [smbSupport, setSmbSupport] = useState<EngineSmbSupportStatus | null>(null)
  const [smbShares, setSmbShares] = useState<EngineNetworkShareRecord[]>([])
  const [enrichmentStatus, setEnrichmentStatus] = useState<EngineEnrichmentStatus | null>(null)
  const [isUpdatingEnrichment, setIsUpdatingEnrichment] = useState(false)
  const [isManualRefreshing, setIsManualRefreshing] = useState(false)

  const [expandedFolderIds, setExpandedFolderIds] = useState<Set<string>>(() => new Set())
  const [isAddFolderOpen, setIsAddFolderOpen] = useState(false)
  const [networkModalMode, setNetworkModalMode] = useState<'closed' | 'manage' | 'add'>('closed')

  const refreshEngineStorage = useCallback(
    async ({
      notifyOnFolderError = false,
      showSpinner = false,
    }: { notifyOnFolderError?: boolean; showSpinner?: boolean } = {}) => {
      if (!engineClient) return
      if (showSpinner) setIsManualRefreshing(true)
      try {
        const [foldersRes, status, support, shares, enrichment] = await Promise.all([
          engineClient
            .listFolders()
            .then((folders) => ({ ok: true as const, folders }))
            .catch((err: any) => ({
              ok: false as const,
              error: err?.message || 'Could not refresh watched folders.',
            })),
          engineClient.getScanStatus().catch(() => null),
          engineClient.getSmbStatus().catch(() => null),
          engineClient.listSmbShares().catch(() => []),
          engineClient.getEnrichmentStatus().catch(() => null),
        ])
        if (foldersRes.ok) {
          setEngineFolders(foldersRes.folders)
        } else {
          setEngineFolders((prev) => {
            if (prev.length > 0) return prev
            if (enrichment && enrichment.roots.length > 0) {
              return enrichment.roots.map((r) => ({
                id: r.folderId,
                path: r.path,
                displayName: r.displayName,
                scanMode: 'auto_idle',
                lastScannedAt: null,
                trackCount: 0,
                online: true,
              }))
            }
            return prev
          })
          if (notifyOnFolderError) {
            showToast(foldersRes.error)
          }
        }
        setScanStatus(status)
        setSmbSupport(support)
        setSmbShares(shares)
        setEnrichmentStatus(enrichment)
      } finally {
        if (showSpinner) setIsManualRefreshing(false)
      }
    },
    [engineClient, showToast],
  )

  useEffect(() => {
    setEngineFolders([])
    setScanStatus(null)
    setSmbSupport(null)
    setSmbShares([])
    setEnrichmentStatus(null)
    setExpandedFolderIds(new Set())
    setIsAddFolderOpen(false)
    setNetworkModalMode('closed')
  }, [engineClient])

  useEffect(() => {
    if (isOpen && engineClient) {
      void refreshEngineStorage()
    }
  }, [isOpen, engineClient, refreshEngineStorage])

  useEffect(() => {
    if (!isOpen || !engine || showFlow) return
    let refreshTimer: ReturnType<typeof setTimeout> | null = null
    const scheduleRefresh = () => {
      if (refreshTimer !== null) clearTimeout(refreshTimer)
      refreshTimer = setTimeout(() => {
        refreshTimer = null
        void refreshEngineStorage()
      }, 300)
    }
    const unsub = engine.subscribeEngineEvents((ev) => {
      if (ev.event === 'scan.progress' && ev.data && typeof ev.data === 'object') {
        const next = ev.data as unknown as EngineScanStatus
        if (typeof next.status !== 'string') return
        const isTerminal = next.status === 'completed' || next.status === 'failed'
        const processed = typeof next.processed === 'number' ? next.processed : 0
        if (isTerminal || processed <= 1 || processed % 25 === 0) {
          setScanStatus(next)
        }
        if (isTerminal) {
          scheduleRefresh()
          onRefreshLibrary()
        } else if (processed > 0 && processed % 100 === 0) {
          scheduleRefresh()
        }
      } else if (ev.event === 'catalog.changed' || ev.event === 'enrichment.updated') {
        scheduleRefresh()
      }
    })
    return () => {
      if (refreshTimer !== null) clearTimeout(refreshTimer)
      unsub()
    }
  }, [showFlow, isOpen, engine, refreshEngineStorage, onRefreshLibrary])

  if (!isOpen) return null
  if (showFlow && engineClient) return <EnrichmentStatusPage onReview={onReview} client={engineClient} onBack={() => setShowFlow(false)} onClose={onClose} />

  const handleToggleFolderExpand = (folderId: string) => {
    setExpandedFolderIds((prev) => {
      const next = new Set(prev)
      if (next.has(folderId)) {
        next.delete(folderId)
      } else {
        next.add(folderId)
      }
      return next
    })
  }

  const handleToggleEnrichmentPause = async () => {
    if (!engineClient || !enrichmentStatus) return
    setIsUpdatingEnrichment(true)
    try {
      const next = await engineClient.controlEnrichment({
        action: enrichmentStatus.userPaused ? 'resume' : 'pause',
      })
      setEnrichmentStatus(next)
      showToast(
        next.userPaused
          ? 'Auto-Enrichment paused.'
          : 'Auto-Enrichment resumed (runs when idle).',
      )
    } catch (err: any) {
      showToast(err?.message || 'Could not update Auto-Enrichment state.')
    } finally {
      setIsUpdatingEnrichment(false)
    }
  }

  const handleRerunEnrichment = async (folderId?: string) => {
    if (!engineClient) return
    setIsUpdatingEnrichment(true)
    try {
      const next = await engineClient.controlEnrichment(
        folderId
          ? { action: 'rerun_root', folderId }
          : { action: 'rerun_missing' },
      )
      setEnrichmentStatus(next)
      showToast(
        folderId
          ? 'Queued root for background Auto-Enrichment (idle/cooldown gated).'
          : 'Queued unresolved albums for background Auto-Enrichment.',
      )
    } catch (err: any) {
      showToast(err?.message || 'Could not queue Auto-Enrichment.')
    } finally {
      setIsUpdatingEnrichment(false)
    }
  }

  const handleScanFolder = async (folderId?: string, forceFull = false) => {
    if (!engineClient) return
    try {
      const next = await engineClient.scanFolders({ folderId, forceFull })
      setScanStatus(next)
      showToast(forceFull ? 'Full rescan queued on Engine.' : 'Quick rescan queued on Engine.')
      onRefreshLibrary()
    } catch (err: any) {
      showToast(err?.message || 'Could not queue Engine scan.')
    }
  }

  const handleRemoveFolder = async (folderId: string, displayName: string) => {
    if (!engineClient) return
    if (!confirm(`Remove watched folder "${displayName}" from Engine monitoring?`)) return
    try {
      await engineClient.removeFolder(folderId)
      showToast(`Removed watched folder "${displayName}"`)
      setExpandedFolderIds((prev) => {
        const next = new Set(prev)
        next.delete(folderId)
        return next
      })
      await refreshEngineStorage()
      onRefreshLibrary()
    } catch (err: any) {
      showToast(err?.message || 'Could not remove folder.')
    }
  }

  const displayedFolders: EngineFolderRecord[] =
    engineFolders.length > 0
      ? engineFolders
      : watchedFolders.map((wf) => ({
          id: wf.id,
          path: wf.folderPath,
          displayName: wf.displayName,
          scanMode: wf.scanMode,
          lastScannedAt: wf.lastScannedTimestamp ?? null,
          trackCount: wf.trackCount ?? 0,
          online: true,
        }))

  const isConnected = Boolean(engineClient)
  const canManageNetwork = smbSupport?.supported !== false || smbShares.length > 0
  const isEnrichmentPaused =
    enrichmentStatus?.state === 'paused_playback' ||
    enrichmentStatus?.state === 'user_paused' ||
    enrichmentStatus?.state === 'cooldown'

  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center p-5 bg-[#0D0E10]/75 backdrop-blur-[2px]">
      <div
        role="dialog"
        aria-modal="true"
        aria-labelledby="storage-manager-title"
        className="w-full max-w-5xl max-h-[88vh] rounded-lg border border-[#4D4637] bg-[#1B1C1E] shadow-2xl flex flex-col text-[#E3E2E4] overflow-hidden"
      >
        {/* Header */}
        <div className="px-6 py-4 border-b border-[#4D4637] bg-[#1B1C1E] flex flex-wrap items-center justify-between gap-4">
          <div className="space-y-1 min-w-0">
            <h1
              id="storage-manager-title"
              className="text-[20px] leading-7 font-semibold tracking-[-0.025em] text-[#E3E2E4]"
            >
              Engine Storage &amp; Library Folders
            </h1>
            <div className="flex flex-wrap items-center gap-2 text-[13px] leading-[18px] text-[#D0C5B1]">
              <span
                className={`w-2 h-2 rounded-full shrink-0 ${
                  isConnected ? 'bg-[#4ADE80]' : 'bg-amber-400'
                }`}
              />
              <span>
                Active Engine:{' '}
                <strong className="font-medium text-[#E3E2E4]">{activeEngineLabel}</strong>
                {' · '}
                <span className={`font-medium ${isConnected ? 'text-[#4ADE80]' : 'text-amber-300'}`}>
                  {isConnected ? 'Connected' : 'Disconnected'}
                </span>
              </span>
              {engine?.state.musicReadOnly === true && (
                <>
                  <span aria-hidden="true">·</span>
                  <span
                    className="font-medium text-amber-300 cursor-help underline decoration-amber-400/40 decoration-dotted underline-offset-2"
                    title="Curate tag writing requires mounting the media volume read-write (:rw), setting CADENCE_MUSIC_READ_ONLY=false, and granting UID/GID 568:568 write access on the Engine host."
                  >
                    Read-Only Media Mount
                  </span>
                </>
              )}
            </div>
          </div>

          <div className="flex items-center gap-2.5 shrink-0">
            <button
              type="button"
              onClick={() => {
                void refreshEngineStorage({ notifyOnFolderError: true, showSpinner: true })
                onRefreshLibrary()
              }}
              disabled={isManualRefreshing || !engineClient}
              className="px-3 py-1.5 rounded border border-[#4D4637] bg-[#1F2022] hover:bg-[#292A2C] text-[13px] leading-[18px] font-medium text-[#E3E2E4] flex items-center gap-1.5 transition-colors cursor-pointer disabled:opacity-40"
            >
              <RefreshCw className={`w-4 h-4 ${isManualRefreshing ? 'animate-spin' : ''}`} />
              <span>Refresh</span>
            </button>
            <button
              type="button"
              onClick={() => void handleScanFolder(undefined, false)}
              disabled={!engineClient || displayedFolders.length === 0}
              className="px-3.5 py-1.5 rounded bg-[#E6C15A] hover:bg-[#FFDE87] text-[#241A00] text-[13px] leading-[18px] font-semibold flex items-center gap-1.5 transition-colors cursor-pointer disabled:opacity-40"
            >
              <RotateCw className="w-4 h-4" />
              <span>Scan all</span>
            </button>
            <div className="px-1">
              <div className="w-px h-5 bg-[#4D4637]" />
            </div>
            <button
              type="button"
              onClick={onClose}
              aria-label="Close modal"
              className="w-8 h-8 rounded flex items-center justify-center text-[#D0C5B1] hover:text-[#E3E2E4] hover:bg-[#1F2022] transition-colors cursor-pointer"
            >
              <X className="w-5 h-5" />
            </button>
          </div>
        </div>

        {/* Body */}
        <div className="flex-1 overflow-y-auto bg-[#121315] p-6 space-y-6">
          {scanStatus?.status === 'failed' && (scanStatus.errors?.length ?? 0) > 0 && (
            <details className="rounded-lg border border-rose-400/30 bg-rose-950/20 px-4 py-3 text-[12px]">
              <summary className="cursor-pointer font-medium text-rose-200">
                View retained error details ({scanStatus.errors?.length})
              </summary>
              <ul className="mt-2 max-h-40 space-y-2 overflow-y-auto text-[#D0C5B1]">
                {scanStatus.errors?.map((error, index) => {
                  const path = typeof error === 'string' ? null : error.path
                  const message = typeof error === 'string' ? error : error.message
                  const formatted = humanizeScanError(message)
                  return (
                    <li key={`${path ?? 'error'}-${index}`} className="break-all">
                      <span className="text-rose-200">{formatted.summary}</span>
                      {formatted.detail && (
                        <div className="mt-0.5 font-mono text-[10px] text-[#D0C5B1]/70">
                          {formatted.detail}
                        </div>
                      )}
                      {path && (
                        <div className="mt-0.5 font-mono text-[10px] text-[#D0C5B1]/80">{path}</div>
                      )}
                    </li>
                  )
                })}
              </ul>
            </details>
          )}

          {/* 4-Up Status Summary Cards */}
          <section
            aria-label="Library and enrichment status summary"
            className="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-4 gap-3"
          >
            {/* Card 1: Indexed Tracks */}
            <div className="rounded-lg border border-[#4D4637] bg-[#1B1C1E] p-3.5 flex flex-col justify-between gap-4">
              <div className="flex items-center justify-between gap-2">
                <span className="text-[11px] leading-[14px] font-medium uppercase tracking-[0.05em] text-[#D0C5B1]">
                  Indexed Tracks
                </span>
                <HardDrive className="w-4 h-4 text-[#D0C5B1] shrink-0" />
              </div>
              <div className="flex flex-wrap items-baseline gap-2">
                <span className="text-[18px] leading-6 font-semibold tracking-[-0.01em] text-[#E3E2E4]">
                  {totalTracksCount.toLocaleString()}
                </span>
                <span className="text-[13px] leading-[18px] text-[#D0C5B1]">
                  across {displayedFolders.length}{' '}
                  {displayedFolders.length === 1 ? 'music folder' : 'music folders'}
                </span>
              </div>
            </div>

            {/* Card 2: Last Scan */}
            <div className="rounded-lg border border-[#4D4637] bg-[#1B1C1E] p-3.5 flex flex-col justify-between gap-4">
              <div className="flex items-center justify-between gap-2">
                <span className="text-[11px] leading-[14px] font-medium uppercase tracking-[0.05em] text-[#D0C5B1]">
                  Last Scan
                </span>
                <Clock className="w-4 h-4 text-[#D0C5B1] shrink-0" />
              </div>
              <div className="text-[13px] leading-[18px] font-medium text-[#E3E2E4]">
                {scanStatus ? formatEngineScanSummary(scanStatus) : 'Idle'}
                {scanStatus?.deferred && (
                  <span className="font-normal text-[#CAB787]">
                    {' '}· paused during playback/cooldown
                  </span>
                )}
              </div>
            </div>

            {/* Card 3: Album Enrichment */}
            <div
              data-testid="storage-enrichment-telemetry"
              className="rounded-lg border border-[#4D4637] bg-[#1B1C1E] p-3.5 flex flex-col justify-between gap-2"
            >
              <div className="flex items-start justify-between gap-2">
                <span className="text-[11px] leading-[14px] font-medium uppercase tracking-[0.05em] text-[#D0C5B1]">
                  Album Enrichment
                </span>
                {enrichmentStatus ? (
                  <span
                    className={`inline-flex items-center gap-1 px-2 py-0.5 rounded-[2px] text-[11px] leading-[14px] font-medium shrink-0 ${
                      isEnrichmentPaused
                        ? 'bg-[#564822] text-[#CAB787]'
                        : enrichmentStatus.state === 'complete'
                          ? 'bg-[#1F2022] border border-[#4D4637] text-[#4ADE80]'
                          : 'bg-[#1F2022] border border-[#4D4637] text-[#D0C5B1]'
                    }`}
                  >
                    {isEnrichmentPaused && <Pause className="w-3 h-3 shrink-0" />}
                    <span>{getEnrichmentCardBadgeLabel(enrichmentStatus)}</span>
                  </span>
                ) : (
                  <Sparkles className="w-4 h-4 text-[#D0C5B1] shrink-0" />
                )}
              </div>
              {engineClient && <button type="button" onClick={() => setShowFlow(true)} className="self-start text-xs text-[#E6C361] hover:underline">View enrichment status →</button>}
              <div className="space-y-1.5">
                <div className="flex flex-wrap items-center justify-between gap-2">
                  <span className="text-[14px] leading-5 font-semibold text-[#E3E2E4]">
                    {enrichmentStatus
                      ? enrichmentStatus.totalAlbums === 0
                        ? '0 / 0'
                        : `${enrichmentStatus.coveredAlbums.toLocaleString()} / ${enrichmentStatus.totalAlbums.toLocaleString()}`
                      : '—'}
                  </span>
                  {enrichmentStatus && (
                    <div className="flex items-center gap-1.5">
                      <button
                        type="button"
                        onClick={() => void handleToggleEnrichmentPause()}
                        disabled={isUpdatingEnrichment || !engineClient}
                        className="px-2 py-0.5 rounded-[2px] border border-[#4D4637] bg-[#1F2022] hover:bg-[#292A2C] text-[11px] leading-[14px] font-medium text-[#D0C5B1] cursor-pointer disabled:opacity-40"
                      >
                        {enrichmentStatus.userPaused ? 'Resume' : 'Pause'}
                      </button>
                      {(enrichmentStatus.pendingAlbums > 0 ||
                        enrichmentStatus.failedAlbums > 0) && (
                        <button
                          type="button"
                          onClick={() => void handleRerunEnrichment()}
                          disabled={isUpdatingEnrichment || !engineClient}
                          className="px-2 py-0.5 rounded-[2px] border border-[#4D4637] bg-[#1F2022] hover:bg-[#292A2C] text-[11px] leading-[14px] font-medium text-[#FFDE87] cursor-pointer disabled:opacity-40"
                        >
                          Run missing
                        </button>
                      )}
                    </div>
                  )}
                </div>
                {enrichmentStatus?.providerGates?.some(gate => gate.circuit !== 'closed') && (
                  <details className="text-[12px] leading-5 text-[#D0C5B1]">
                    <summary className="cursor-pointer">Provider retries</summary>
                    {enrichmentStatus.providerGates.filter(gate => gate.circuit !== 'closed').map(gate => {
                      const reasons: Record<string, string> = {
                        interrupted_request: 'Interrupted request',
                        rate_limited: 'Rate limit',
                        daily_quota: 'Daily quota reached',
                        model_fallback: 'Trying another model',
                        service_unavailable: 'Service unavailable',
                        provider_retry: 'Provider retry delay',
                        transient_error: 'Temporary failure',
                        recovery_probe: 'Checking recovery',
                        legacy_cooldown: 'Previous cooldown',
                      }
                      const retry = gate.circuit === 'half_open' ? 'Ready to check when idle'
                        : gate.retryAt ? 'Retry after ' + new Date(gate.retryAt * 1000).toLocaleString()
                        : 'Retry in ' + (gate.retryAfterSecs ?? 0) + 's'
                      return (
                        <div key={gate.provider} className="mt-1">
                          <strong>{gate.provider}</strong> · {reasons[gate.cooldownReason ?? ''] ?? 'Cooldown'}
                          <div>{retry}</div>
                        </div>
                      )
                    })}
                  </details>
                )}
                {enrichmentStatus?.currentAlbumTitle && (
                  <div
                    className="text-[11px] leading-[14px] text-[#D0C5B1] truncate"
                    title={enrichmentStatus.currentAlbumTitle}
                  >
                    Enriching: {enrichmentStatus.currentAlbumTitle}
                  </div>
                )}
              </div>
            </div>

            {/* Card 4: Artwork & Portraits */}
            <div className="rounded-lg border border-[#4D4637] bg-[#1B1C1E] p-3.5 flex flex-col justify-between gap-4">
              <div className="flex items-center justify-between gap-2">
                <span className="text-[11px] leading-[14px] font-medium uppercase tracking-[0.05em] text-[#D0C5B1]">
                  Artwork &amp; Portraits
                </span>
                <ImageIcon className="w-4 h-4 text-[#D0C5B1] shrink-0" />
              </div>
              <div className="text-[13px] leading-[18px] text-[#E3E2E4]">
                {enrichmentStatus ? (
                  <>
                    Artist portraits {(enrichmentStatus.artistArtworkCovered ?? 0).toLocaleString()}{' '}
                    / {(enrichmentStatus.totalArtists ?? 0).toLocaleString()}
                    {enrichmentStatus.artworkPendingItems > 0 && (
                      <span className="text-[#D0C5B1]">
                        {' '}· {enrichmentStatus.artworkPendingItems.toLocaleString()} covers queued
                      </span>
                    )}
                  </>
                ) : (
                  <span className="text-[#D0C5B1]">—</span>
                )}
              </div>
            </div>
          </section>

          {/* Music Folders Section */}
          <section className="space-y-3">
            <div className="flex flex-wrap items-center justify-between gap-3">
              <div className="space-y-0.5">
                <div className="flex flex-wrap items-center gap-2.5">
                  <h2 className="text-[16px] leading-[22px] font-semibold text-[#E3E2E4]">
                    Music folders
                  </h2>
                  <span className="px-2 py-0.5 rounded-[2px] border border-[#4D4637] bg-[#1F2022] text-[11px] leading-[14px] font-medium text-[#D0C5B1]">
                    {displayedFolders.length}
                  </span>
                  {canManageNetwork && (
                    <>
                      <span className="text-[#4D4637]" aria-hidden="true">
                        ·
                      </span>
                      <button
                        type="button"
                        onClick={() => setNetworkModalMode('manage')}
                        disabled={!engineClient}
                        className="inline-flex items-center gap-1 text-[12px] leading-4 font-medium text-[#D9C594] hover:text-[#FFDE87] transition-colors cursor-pointer disabled:opacity-40"
                      >
                        <Network className="w-[15px] h-[15px]" />
                        <span>Manage network connections</span>
                      </button>
                    </>
                  )}
                </div>
                <p className="text-[13px] leading-[18px] text-[#D0C5B1]">
                  Removing a network mount warns if multiple library folders depend on it without
                  deleting files.
                </p>
              </div>

              <button
                type="button"
                onClick={() => setIsAddFolderOpen(true)}
                disabled={!engineClient}
                className="px-3.5 py-1.5 rounded bg-[#E6C15A] hover:bg-[#FFDE87] disabled:opacity-40 text-[#241A00] text-[13px] leading-[18px] font-semibold flex items-center gap-1.5 transition-colors cursor-pointer shrink-0"
              >
                <FolderPlus className="w-4 h-4" />
                <span>Add music folder</span>
              </button>
            </div>

            {displayedFolders.length === 0 ? (
              <div className="rounded-lg border border-dashed border-[#4D4637] bg-[#1B1C1E] p-8 text-center text-[13px] text-[#D0C5B1]">
                No Engine library folders added yet. Click &ldquo;Add music folder&rdquo; to select
                music roots on {activeEngineLabel}.
              </div>
            ) : (
              <div className="rounded-lg border border-[#4D4637] bg-[#1B1C1E] divide-y divide-[#4D4637] overflow-hidden">
                {displayedFolders.map((folder) => {
                  const rootProgress = findRootEnrichmentProgress(enrichmentStatus, folder.id)
                  const rootScanState = getRootScanState(folder, scanStatus)
                  const progressDisplay = rootProgress
                    ? formatRootEnrichmentHeadline(
                        rootProgress,
                        rootScanState,
                        scanStatus?.folderId === folder.id ? scanStatus.processed : undefined,
                      )
                    : null
                  return (
                    <StorageFolderRow
                      key={folder.id}
                      folder={folder}
                      smbShares={smbShares}
                      rootProgress={rootProgress}
                      rootScanState={rootScanState}
                      progressHeadline={progressDisplay?.headline ?? null}
                      isExpanded={expandedFolderIds.has(folder.id)}
                      disabled={!engineClient}
                      isUpdatingEnrichment={isUpdatingEnrichment}
                      onToggleExpand={() => handleToggleFolderExpand(folder.id)}
                      onQuickRescan={() => void handleScanFolder(folder.id, false)}
                      onFullRescan={() => void handleScanFolder(folder.id, true)}
                      onReenrich={() => void handleRerunEnrichment(folder.id)}
                      onRemove={() => void handleRemoveFolder(folder.id, folder.displayName)}
                    />
                  )
                })}
              </div>
            )}
          </section>
        </div>
      </div>

      {/* Nested Add Music Folder Overlay */}
      {engineClient && (
        <AddMusicFolderModal
          isOpen={isAddFolderOpen}
          engineClient={engineClient}
          smbShares={smbShares}
          smbSupported={smbSupport?.supported !== false}
          showToast={showToast}
          onClose={() => setIsAddFolderOpen(false)}
          onFolderAdded={() => {
            void refreshEngineStorage()
            onRefreshLibrary()
          }}
          onOpenAddNetworkShare={() => {
            setIsAddFolderOpen(false)
            setNetworkModalMode('add')
          }}
        />
      )}

      {/* Nested Network Connections Overlay */}
      {engineClient && (
        <NetworkConnectionsModal
          isOpen={networkModalMode !== 'closed'}
          initialShowAddForm={networkModalMode === 'add'}
          engineClient={engineClient}
          smbSupport={smbSupport}
          smbShares={smbShares}
          folders={displayedFolders}
          showToast={showToast}
          onClose={() => setNetworkModalMode('closed')}
          onChanged={() => {
            void refreshEngineStorage()
          }}
          onShareMounted={() => {
            setNetworkModalMode('closed')
            setIsAddFolderOpen(true)
          }}
        />
      )}
    </div>
  )
}

import React, { useCallback, useEffect, useState } from 'react'
import {
  X,
  HardDrive,
  FolderPlus,
  RotateCw,
  RefreshCw,
  Trash2,
  Folder,
  Server,
  Clock,
  Sparkles,
  Pause,
  Play,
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
import { EngineFolderBrowser } from '../Engine/EngineFolderBrowser'
import { formatEngineDisplayPath, isSmbBackedPath } from '../../utils/enginePathDisplay'

interface StorageManagerModalProps {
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

export const StorageManagerModal: React.FC<StorageManagerModalProps> = ({
  isOpen,
  onClose,
  watchedFolders,
  totalTracksCount,
  activeEngineLabel = 'Playback Engine',
  onRefreshLibrary,
  showToast,
}) => {
  const engine = useOptionalEngineController()
  const engineClient = engine?.engineClient ?? null

  const [engineFolders, setEngineFolders] = useState<EngineFolderRecord[]>([])
  const [scanStatus, setScanStatus] = useState<EngineScanStatus | null>(null)
  const [smbSupport, setSmbSupport] = useState<EngineSmbSupportStatus | null>(null)
  const [smbShares, setSmbShares] = useState<EngineNetworkShareRecord[]>([])
  const [enrichmentStatus, setEnrichmentStatus] = useState<EngineEnrichmentStatus | null>(null)
  const [isUpdatingEnrichment, setIsUpdatingEnrichment] = useState(false)
  const [isLoading, setIsLoading] = useState(false)
  const [isAddingFolder, setIsAddingFolder] = useState(false)
  const [isAddingSmb, setIsAddingSmb] = useState(false)
  const [isMountingSmb, setIsMountingSmb] = useState(false)
  const [smbServer, setSmbServer] = useState('')
  const [smbShare, setSmbShare] = useState('')
  const [smbUsername, setSmbUsername] = useState('')
  const [smbPassword, setSmbPassword] = useState('')
  const [smbVersion, setSmbVersion] = useState('auto')
  const [smbReadOnly, setSmbReadOnly] = useState(true)
  const [smbDisplayName, setSmbDisplayName] = useState('')
  const [smbError, setSmbError] = useState<string | null>(null)

  const refreshEngineStorage = useCallback(async (notifyOnFolderError = false) => {
    if (!engineClient) return
    setIsLoading(true)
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
              scanMode: 'manual',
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
      setIsLoading(false)
    }
  }, [engineClient, showToast])

  useEffect(() => {
    setEngineFolders([])
    setScanStatus(null)
    setSmbSupport(null)
    setSmbShares([])
    setEnrichmentStatus(null)
    setIsAddingFolder(false)
    setIsAddingSmb(false)
    setSmbError(null)
  }, [engineClient])

  useEffect(() => {
    if (isOpen && engineClient) {
      void refreshEngineStorage()
    }
  }, [isOpen, engineClient, refreshEngineStorage])

  useEffect(() => {
    if (!isOpen || !engine) return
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
  }, [isOpen, engine, refreshEngineStorage, onRefreshLibrary])

  if (!isOpen) return null

  const handleToggleEnrichmentPause = async () => {
    if (!engineClient || !enrichmentStatus) return
    setIsUpdatingEnrichment(true)
    try {
      const next = await engineClient.controlEnrichment({
        action: enrichmentStatus.userPaused ? 'resume' : 'pause',
      })
      setEnrichmentStatus(next)
      showToast(next.userPaused ? 'Auto-Enrichment paused.' : 'Auto-Enrichment resumed (runs when idle).')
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

  const handleToggleScanMode = async (folder: EngineFolderRecord) => {
    if (!engineClient) return
    const nextMode: 'auto_idle' | 'manual' =
      folder.scanMode === 'auto_idle' ? 'manual' : 'auto_idle'
    try {
      await engineClient.updateFolder({ folderId: folder.id, scanMode: nextMode })
      showToast(
        nextMode === 'auto_idle'
          ? `"${folder.displayName}" set to Auto (Idle) sync.`
          : `"${folder.displayName}" set to Manual scan.`,
      )
      await refreshEngineStorage()
    } catch (err: any) {
      showToast(err?.message || 'Could not update folder sync mode.')
    }
  }

  const handleRemoveFolder = async (folderId: string, displayName: string) => {
    if (!engineClient) return
    if (!confirm(`Remove watched folder "${displayName}" from Engine monitoring?`)) return
    try {
      await engineClient.removeFolder(folderId)
      showToast(`Removed watched folder "${displayName}"`)
      await refreshEngineStorage()
      onRefreshLibrary()
    } catch (err: any) {
      showToast(err?.message || 'Could not remove folder.')
    }
  }

  const handleMountSmb = async (e: React.FormEvent) => {
    e.preventDefault()
    if (!engineClient || !smbServer.trim() || !smbShare.trim()) return
    setIsMountingSmb(true)
    setSmbError(null)
    try {
      const mounted = await engineClient.addSmbShare({
        server: smbServer.trim(),
        share: smbShare.trim(),
        username: smbUsername.trim() || undefined,
        password: smbPassword || undefined,
        smbVersion,
        readOnly: smbReadOnly,
        displayName: smbDisplayName.trim() || undefined,
      })
      showToast(`Mounted SMB share "${mounted.displayName}".`)
      setSmbServer('')
      setSmbShare('')
      setSmbUsername('')
      setSmbPassword('')
      setSmbDisplayName('')
      setSmbError(null)
      setIsAddingSmb(false)
      setIsAddingFolder(true)
      await refreshEngineStorage()
    } catch (err: any) {
      const msg = err?.message || 'Failed to mount SMB share.'
      setSmbError(msg)
      showToast(msg)
    } finally {
      setIsMountingSmb(false)
    }
  }

  const handleRemoveSmb = async (shareId: string, name: string) => {
    if (!engineClient) return
    if (!confirm(`Unmount and remove SMB share "${name}"?`)) return
    try {
      await engineClient.removeSmbShare(shareId)
      showToast(`Unmounted SMB share "${name}".`)
      await refreshEngineStorage()
    } catch (err: any) {
      showToast(err?.message || 'Could not remove SMB share.')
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

  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center p-4 bg-black/80 backdrop-blur-md">
      <div className="w-full max-w-4xl max-h-[85vh] rounded-2xl border border-white/[0.12] bg-[#0E1017] shadow-2xl flex flex-col text-white overflow-hidden">
        {/* Header */}
        <div className="px-6 py-4 border-b border-white/[0.08] flex items-center justify-between bg-[#12151E]">
          <div className="flex items-center gap-3">
            <div className="w-9 h-9 rounded-xl bg-[#D4AF37]/15 border border-[#D4AF37]/30 flex items-center justify-center text-[#D4AF37]">
              <HardDrive className="w-5 h-5" />
            </div>
            <div>
              <h2 className="text-base font-semibold tracking-wide">
                Engine Storage & Library Folders
              </h2>
              <p className="text-xs text-white/55">
                Active Engine: <strong className="text-white">{activeEngineLabel}</strong>
                {engine?.state.musicReadOnly === true && (
                  <>
                    {' · '}
                    <span
                      className="font-medium text-amber-300 cursor-help underline decoration-amber-400/40 decoration-dotted underline-offset-2"
                      title="Curate tag writing requires mounting the media volume read-write (:rw), setting CADENCE_MUSIC_READ_ONLY=false, and granting UID/GID 568:568 write access on the Engine host."
                    >
                      Read-Only Media Mount
                    </span>
                  </>
                )}
              </p>
            </div>
          </div>
          <button
            type="button"
            onClick={onClose}
            className="p-1.5 rounded-lg text-white/40 hover:text-white hover:bg-white/[0.06] transition-colors cursor-pointer"
          >
            <X className="w-5 h-5" />
          </button>
        </div>

        {/* Telemetry Bar */}
        <div className="px-6 py-3 bg-white/[0.02] border-b border-white/[0.06] flex flex-wrap items-center justify-between gap-3 text-xs text-white/70">
          <div className="flex flex-wrap items-center gap-6">
            <div>
              <span className="text-white/40 mr-1.5">Indexed Tracks:</span>
              <span className="font-mono font-semibold text-[#D4AF37]">
                {totalTracksCount.toLocaleString()}
              </span>
            </div>
            <div>
              <span className="text-white/40 mr-1.5">Watched Roots:</span>
              <span className="font-mono font-semibold text-white">
                {displayedFolders.length}
              </span>
            </div>
            {scanStatus && (
              <div className="flex items-center gap-1.5">
                <Clock className="w-3.5 h-3.5 text-white/40" />
                <span className="text-white/40">Scan:</span>
                <span className="font-mono text-white">
                  {formatEngineScanSummary(scanStatus)}
                  {scanStatus.deferred ? ' · paused during playback/cooldown' : ''}
                </span>
              </div>
            )}
            {enrichmentStatus && (
              <div className="flex items-center gap-2" data-testid="storage-enrichment-telemetry">
                <Sparkles className="w-3.5 h-3.5 text-[#D4AF37]" />
                <span className="text-white/40">Albums checked:</span>
                <span className="font-mono font-semibold text-emerald-300">
                  {enrichmentStatus.totalAlbums === 0
                    ? 'No albums indexed'
                    : `${enrichmentStatus.coveragePercent}% (${enrichmentStatus.coveredAlbums}/${enrichmentStatus.totalAlbums})`}
                </span>
                <span className="px-1.5 py-0.5 rounded bg-white/[0.06] text-[10px] text-white/75">
                  {formatEnrichmentStateLabel(enrichmentStatus)}
                </span>
                {enrichmentStatus.currentAlbumTitle && (
                  <span className="text-[11px] text-white/60 truncate max-w-[200px]" title={enrichmentStatus.currentAlbumTitle}>
                    · Enriching: {enrichmentStatus.currentAlbumTitle}
                  </span>
                )}
                {(enrichmentStatus.totalArtists ?? 0) > 0 && (
                  <span className="text-[11px] text-white/55 font-mono">
                    · Artist portraits {enrichmentStatus.artistArtworkCoveragePercent ?? 0}% ({enrichmentStatus.artistArtworkCovered ?? 0}/{enrichmentStatus.totalArtists})
                  </span>
                )}
                {enrichmentStatus.artworkPendingItems > 0 && (
                  <span className="text-[11px] text-white/45 font-mono">
                    · {enrichmentStatus.artworkPendingItems.toLocaleString()} covers queued
                  </span>
                )}
                <button
                  type="button"
                  onClick={() => void handleToggleEnrichmentPause()}
                  disabled={isUpdatingEnrichment || !engineClient}
                  className="px-2 py-0.5 rounded bg-white/[0.06] hover:bg-white/[0.12] text-white/80 text-[10px] font-medium flex items-center gap-1 transition-colors cursor-pointer disabled:opacity-40"
                >
                  {enrichmentStatus.userPaused ? (
                    <>
                      <Play className="w-2.5 h-2.5" />
                      <span>Resume</span>
                    </>
                  ) : (
                    <>
                      <Pause className="w-2.5 h-2.5" />
                      <span>Pause</span>
                    </>
                  )}
                </button>
                {(enrichmentStatus.pendingAlbums > 0 || enrichmentStatus.failedAlbums > 0) && (
                  <button
                    type="button"
                    onClick={() => void handleRerunEnrichment()}
                    disabled={isUpdatingEnrichment || !engineClient}
                    className="px-2 py-0.5 rounded bg-[#D4AF37]/15 hover:bg-[#D4AF37]/25 text-[#D4AF37] text-[10px] font-medium transition-colors cursor-pointer disabled:opacity-40"
                  >
                    Run Missing
                  </button>
                )}
              </div>
            )}
          </div>

          <div className="flex items-center gap-2">
            <button
              type="button"
              onClick={() => {
                void refreshEngineStorage(true)
                onRefreshLibrary()
              }}
              disabled={isLoading || !engineClient}
              className="px-3 py-1.5 rounded-lg bg-white/[0.05] hover:bg-white/[0.1] text-white/80 font-medium text-xs flex items-center gap-1.5 transition-colors border border-white/[0.08] cursor-pointer disabled:opacity-40"
            >
              <RefreshCw className={`w-3.5 h-3.5 ${isLoading ? 'animate-spin' : ''}`} />
              <span>Refresh</span>
            </button>
            <button
              type="button"
              onClick={() => void handleScanFolder(undefined, false)}
              disabled={!engineClient || displayedFolders.length === 0}
              className="px-3 py-1.5 rounded-lg bg-white/[0.05] hover:bg-white/[0.1] text-white/80 font-medium text-xs flex items-center gap-1.5 transition-colors border border-white/[0.08] cursor-pointer disabled:opacity-40"
            >
              <RotateCw className="w-3.5 h-3.5" />
              <span>Scan All</span>
            </button>
            {smbSupport?.supported !== false && (
              <button
                type="button"
                onClick={() => setIsAddingSmb((prev) => !prev)}
                disabled={!engineClient}
                className="px-3 py-1.5 rounded-lg bg-white/[0.05] hover:bg-white/[0.1] disabled:opacity-40 text-white/85 font-medium text-xs flex items-center gap-1.5 transition-colors border border-white/[0.08] cursor-pointer"
              >
                <Server className="w-3.5 h-3.5 text-[#D4AF37]" />
                <span>{isAddingSmb ? 'Hide SMB Form' : 'Add SMB Share'}</span>
              </button>
            )}
            <button
              type="button"
              onClick={() => setIsAddingFolder((prev) => !prev)}
              disabled={!engineClient}
              className="px-3 py-1.5 rounded-lg bg-[#D4AF37] hover:bg-[#E0BE52] disabled:opacity-40 text-black font-semibold text-xs flex items-center gap-1.5 transition-all cursor-pointer"
            >
              <FolderPlus className="w-3.5 h-3.5" />
              <span>{isAddingFolder ? 'Hide Browser' : 'Browse & Add Folder'}</span>
            </button>
          </div>
        </div>

        {scanStatus?.status === 'failed' && (scanStatus.errors?.length ?? 0) > 0 && (
          <details className="border-b border-rose-400/20 bg-rose-950/20 px-6 py-3 text-xs">
            <summary className="cursor-pointer font-medium text-rose-200">
              View retained error details ({scanStatus.errors?.length})
            </summary>
            <ul className="mt-2 max-h-40 space-y-2 overflow-y-auto text-white/70">
              {scanStatus.errors?.map((error, index) => {
                const path = typeof error === 'string' ? null : error.path
                const message = typeof error === 'string' ? error : error.message
                const formatted = humanizeScanError(message)
                return (
                  <li key={`${path ?? 'error'}-${index}`} className="break-all">
                    <span className="text-rose-200">{formatted.summary}</span>
                    {formatted.detail && (
                      <div className="mt-0.5 font-mono text-[10px] text-white/45">{formatted.detail}</div>
                    )}
                    {path && <div className="mt-0.5 font-mono text-[10px] text-white/50">{path}</div>}
                  </li>
                )
              })}
            </ul>
          </details>
        )}

        {/* Body */}
        <div className="flex-1 overflow-y-auto p-6 space-y-6">
          {isAddingSmb && smbSupport?.supported !== false && engineClient && (
            <form
              onSubmit={(e) => void handleMountSmb(e)}
              className="rounded-xl border border-white/[0.08] bg-white/[0.02] p-4 space-y-3"
            >
              <div className="flex items-center justify-between">
                <h3 className="text-xs font-semibold uppercase tracking-wider text-[#D4AF37]">
                  Mount Network SMB Share
                </h3>
                <button
                  type="button"
                  onClick={() => setIsAddingSmb(false)}
                  className="text-xs text-white/50 hover:text-white cursor-pointer"
                >
                  Close
                </button>
              </div>
              {smbSupport && !smbSupport.supported && (
                <p className="text-[11px] text-amber-300/90">
                  {smbSupport.reason ||
                    'Runtime SMB mounting requires root (--user 0:0), CAP_SYS_ADMIN, CAP_DAC_READ_SEARCH, and cifs-utils.'}
                </p>
              )}
              <div className="grid grid-cols-1 sm:grid-cols-2 gap-3 text-xs">
                <input
                  type="text"
                  value={smbServer}
                  onChange={(e) => setSmbServer(e.target.value)}
                  placeholder="Server IP / Hostname (e.g. 192.168.1.10)"
                  required
                  className="rounded-lg border border-white/10 bg-black/50 px-3 py-2 text-white placeholder-white/30 font-mono focus:border-[#D4AF37]/50 focus:outline-none"
                />
                <input
                  type="text"
                  value={smbShare}
                  onChange={(e) => setSmbShare(e.target.value)}
                  placeholder="Share Name (e.g. Music/Lossless)"
                  required
                  className="rounded-lg border border-white/10 bg-black/50 px-3 py-2 text-white placeholder-white/30 font-mono focus:border-[#D4AF37]/50 focus:outline-none"
                />
                <input
                  type="text"
                  value={smbUsername}
                  onChange={(e) => setSmbUsername(e.target.value)}
                  placeholder="Username (leave blank for guest)"
                  className="rounded-lg border border-white/10 bg-black/50 px-3 py-2 text-white placeholder-white/30 focus:border-[#D4AF37]/50 focus:outline-none"
                />
                <input
                  type="password"
                  value={smbPassword}
                  onChange={(e) => setSmbPassword(e.target.value)}
                  placeholder="Password (optional)"
                  className="rounded-lg border border-white/10 bg-black/50 px-3 py-2 text-white placeholder-white/30 focus:border-[#D4AF37]/50 focus:outline-none"
                />
                <input
                  type="text"
                  value={smbDisplayName}
                  onChange={(e) => setSmbDisplayName(e.target.value)}
                  placeholder="Display Name (optional)"
                  className="rounded-lg border border-white/10 bg-black/50 px-3 py-2 text-white placeholder-white/30 focus:border-[#D4AF37]/50 focus:outline-none"
                />
                <div className="flex items-center gap-3">
                  <select
                    value={smbVersion}
                    onChange={(e) => setSmbVersion(e.target.value)}
                    aria-label="SMB Version"
                    className="rounded-lg border border-white/10 bg-black/50 px-2.5 py-2 text-white focus:border-[#D4AF37]/50 focus:outline-none"
                  >
                    {(smbSupport?.versions ?? ['auto', '3.1.1', '3.0', '2.1', '2.0', '1.0']).map(
                      (v) => (
                        <option key={v} value={v}>
                          SMB {v}
                        </option>
                      ),
                    )}
                  </select>
                  <label className="inline-flex items-center gap-1.5 text-[11px] text-white/75 cursor-pointer">
                    <input
                      type="checkbox"
                      checked={smbReadOnly}
                      onChange={(e) => setSmbReadOnly(e.target.checked)}
                      className="rounded border-white/20 bg-black/40 accent-[#D4AF37]"
                    />
                    <span>Read-Only</span>
                  </label>
                </div>
              </div>
              {smbError && (
                <div className="rounded-lg border border-red-500/30 bg-red-500/10 px-3 py-2 text-xs font-mono text-red-300 break-words">
                  {smbError}
                </div>
              )}
              <div className="flex justify-end">
                <button
                  type="submit"
                  disabled={
                    isMountingSmb ||
                    !smbServer.trim() ||
                    !smbShare.trim()
                  }
                  className="px-3.5 py-1.5 rounded-lg bg-[#D4AF37] hover:bg-[#E0BE52] disabled:opacity-40 text-black font-semibold text-xs cursor-pointer"
                >
                  {isMountingSmb ? 'Mounting…' : 'Mount SMB Share'}
                </button>
              </div>
            </form>
          )}

          {smbShares.length > 0 && (
            <div>
              <h3 className="text-xs font-semibold uppercase tracking-wider text-white/50 flex items-center gap-2 mb-3">
                <Server className="w-3.5 h-3.5" />
                <span>SMB Network Shares ({smbShares.length})</span>
              </h3>
              <div className="space-y-2">
                {smbShares.map((s) => (
                  <div
                    key={s.id}
                    className="p-3 rounded-xl border border-white/[0.06] bg-white/[0.02] flex items-center justify-between gap-4"
                  >
                    <div className="min-w-0">
                      <div className="flex items-center gap-2">
                        <span className="font-semibold text-xs text-white truncate">
                          {s.displayName}
                        </span>
                        <span
                          className={`px-1.5 py-0.5 rounded text-[10px] font-medium ${
                            s.mounted
                              ? 'bg-emerald-500/20 text-emerald-300'
                              : 'bg-amber-500/20 text-amber-300'
                          }`}
                        >
                          {s.mounted ? 'Mounted' : 'Offline'}
                        </span>
                        <span className="text-[10px] text-white/45 font-mono">
                          {s.readOnly ? 'ro' : 'rw'}
                          {s.smbVersion ? ` · SMB ${s.smbVersion}` : ''}
                        </span>
                      </div>
                      <div className="text-[11px] font-mono text-white/40 truncate">
                        //{s.server}/{s.share}
                      </div>
                    </div>
                    <button
                      type="button"
                      onClick={() => void handleRemoveSmb(s.id, s.displayName)}
                      title="Unmount and remove SMB share"
                      className="p-1.5 rounded-lg bg-white/[0.03] hover:bg-rose-500/20 hover:text-rose-300 text-white/40 transition-colors cursor-pointer"
                    >
                      <Trash2 className="w-4 h-4" />
                    </button>
                  </div>
                ))}
              </div>
            </div>
          )}

          {isAddingFolder && engineClient && (
            <div className="space-y-2">
              <div className="flex items-center justify-between">
                <h3 className="text-xs font-semibold uppercase tracking-wider text-[#D4AF37]">
                  Browse Engine Storage
                </h3>
                <button
                  type="button"
                  onClick={() => setIsAddingFolder(false)}
                  className="text-xs text-white/50 hover:text-white cursor-pointer"
                >
                  Close browser
                </button>
              </div>
              <EngineFolderBrowser
                engineClient={engineClient}
                smbShares={smbShares}
                showToast={showToast}
                onFolderAdded={() => {
                  void refreshEngineStorage()
                  onRefreshLibrary()
                }}
              />
            </div>
          )}

          <div>
            <h3 className="text-xs font-semibold uppercase tracking-wider text-white/50 flex items-center gap-2 mb-3">
              <Folder className="w-3.5 h-3.5" />
              <span>Engine Watched Roots ({displayedFolders.length})</span>
            </h3>

            {displayedFolders.length === 0 ? (
              <div className="p-6 rounded-xl border border-dashed border-white/[0.1] text-center text-white/45 text-xs">
                No Engine library folders added yet. Click &ldquo;Browse &amp; Add Folder&rdquo; to select music roots on {activeEngineLabel}.
              </div>
            ) : (
              <div className="space-y-2">
                {displayedFolders.map((f) => {
                  const rootProgress = findRootEnrichmentProgress(enrichmentStatus, f.id)
                  const rootScanState = getRootScanState(f, scanStatus)
                  const progressDisplay = rootProgress
                    ? formatRootEnrichmentHeadline(
                        rootProgress,
                        rootScanState,
                        scanStatus?.folderId === f.id ? scanStatus.processed : undefined,
                      )
                    : null
                  const barFillClass =
                    progressDisplay?.barTone === 'emerald'
                      ? 'bg-emerald-400'
                      : progressDisplay?.barTone === 'gold'
                        ? 'bg-[#D4AF37]'
                        : 'bg-white/20'
                  return (
                    <div
                      key={f.id}
                      data-testid={`watched-root-${f.id}`}
                      className={`p-3.5 rounded-xl border transition-all space-y-2.5 ${
                        !f.online
                          ? 'bg-amber-500/[0.03] border-amber-500/20 text-white/60'
                          : 'bg-white/[0.02] border-white/[0.06] hover:border-white/[0.15]'
                      }`}
                    >
                      <div className="flex items-center justify-between gap-4">
                        <div className="flex items-center gap-3 min-w-0">
                          <div className="w-8 h-8 rounded-lg flex items-center justify-center shrink-0 bg-white/[0.05] text-white/75">
                            {isSmbBackedPath(f.path, smbShares) ? (
                              <Server className="w-4 h-4" />
                            ) : (
                              <Folder className="w-4 h-4" />
                            )}
                          </div>
                          <div className="min-w-0">
                            <div className="flex items-center gap-2">
                              <span className="font-semibold text-xs text-white truncate">
                                {f.displayName}
                              </span>
                              <span
                                className={`px-1.5 py-0.5 rounded text-[10px] font-medium ${
                                  f.online
                                    ? 'bg-emerald-500/20 text-emerald-300'
                                    : 'bg-amber-500/20 text-amber-300'
                                }`}
                              >
                                {f.online ? 'Online' : 'Offline'}
                              </span>
                              {rootScanState === 'scanning' && (
                                <span className="px-1.5 py-0.5 rounded text-[10px] font-medium bg-[#D4AF37]/20 text-[#D4AF37]">
                                  Scanning…
                                </span>
                              )}
                              {rootScanState === 'queued' && (
                                <span className="px-1.5 py-0.5 rounded text-[10px] font-medium bg-white/[0.08] text-white/70">
                                  Queued
                                </span>
                              )}
                              {rootScanState === 'deferred' && (
                                <span className="px-1.5 py-0.5 rounded text-[10px] font-medium bg-amber-500/20 text-amber-300">
                                  Scan Paused
                                </span>
                              )}
                              <span className="text-[10px] text-white/45 font-mono">
                                {f.trackCount.toLocaleString()} tracks ·{' '}
                                {f.scanMode === 'auto_idle'
                                  ? 'Auto (Idle)'
                                  : f.scanMode === 'startup'
                                    ? 'On Startup'
                                    : 'Manual'}
                                {f.lastScannedAt
                                  ? ` · Scanned ${new Date(f.lastScannedAt.replace(' ', 'T') + (f.lastScannedAt.endsWith('Z') ? '' : 'Z')).toLocaleDateString()}`
                                  : ' · Never scanned'}
                              </span>
                            </div>
                            <div className="text-[11px] font-mono text-white/40 truncate">
                              {formatEngineDisplayPath(f.path, smbShares)}
                            </div>
                          </div>
                        </div>

                        <div className="flex items-center gap-2 shrink-0">
                          <button
                            type="button"
                            onClick={() => void handleToggleScanMode(f)}
                            disabled={!engineClient}
                            title="Toggle between automatic idle checks and manual-only scanning"
                            className={`px-2 py-1.5 rounded-lg text-[11px] font-medium transition-colors cursor-pointer ${
                              f.scanMode === 'auto_idle'
                                ? 'bg-emerald-500/15 text-emerald-300 hover:bg-emerald-500/25'
                                : 'bg-white/[0.05] text-white/60 hover:bg-white/[0.1] hover:text-white'
                            }`}
                          >
                            {f.scanMode === 'auto_idle' ? 'Auto (Idle)' : 'Manual'}
                          </button>
                          <button
                            type="button"
                            onClick={() => void handleRerunEnrichment(f.id)}
                            disabled={!f.online || !engineClient || isUpdatingEnrichment}
                            title="Re-run background Auto-Enrichment for this watched root"
                            className="px-2.5 py-1.5 rounded-lg bg-[#D4AF37]/10 hover:bg-[#D4AF37]/20 disabled:opacity-30 text-xs font-medium text-[#D4AF37] transition-colors flex items-center gap-1.5 cursor-pointer"
                          >
                            <Sparkles className="w-3.5 h-3.5" />
                            <span>Re-enrich</span>
                          </button>
                          <button
                            type="button"
                            onClick={() => void handleScanFolder(f.id, false)}
                            disabled={!f.online || !engineClient}
                            className="px-2.5 py-1.5 rounded-lg bg-white/[0.05] hover:bg-[#D4AF37]/15 hover:text-[#D4AF37] disabled:opacity-30 text-xs font-medium text-white/75 transition-colors flex items-center gap-1.5 cursor-pointer"
                          >
                            <RefreshCw className="w-3.5 h-3.5" />
                            <span>Quick Rescan</span>
                          </button>
                          <button
                            type="button"
                            onClick={() => void handleScanFolder(f.id, true)}
                            disabled={!f.online || !engineClient}
                            className="px-2.5 py-1.5 rounded-lg bg-white/[0.05] hover:bg-white/[0.1] disabled:opacity-30 text-xs font-medium text-white/60 hover:text-white transition-colors flex items-center gap-1 cursor-pointer"
                          >
                            <RotateCw className="w-3.5 h-3.5" />
                            <span>Full Rescan</span>
                          </button>
                          <button
                            type="button"
                            onClick={() => void handleRemoveFolder(f.id, f.displayName)}
                            disabled={!engineClient}
                            title="Remove folder from monitoring"
                            className="p-1.5 rounded-lg bg-white/[0.03] hover:bg-rose-500/20 hover:text-rose-300 text-white/40 transition-colors cursor-pointer"
                          >
                            <Trash2 className="w-4 h-4" />
                          </button>
                        </div>
                      </div>

                      {rootProgress && progressDisplay && (
                        <div
                          className="pl-11 space-y-1.5"
                          data-testid={`watched-root-progress-${f.id}`}
                        >
                          <div className="flex flex-wrap items-center justify-between gap-2 text-[11px]">
                            <div className="flex items-center gap-2">
                              <span className="font-mono font-semibold text-white">
                                {progressDisplay.headline}
                              </span>
                              {progressDisplay.showArtPercent && (
                                <span className="text-white/45 font-mono">
                                  · Art {rootProgress.artworkCoveragePercent}%
                                </span>
                              )}
                              {(rootProgress.totalArtists ?? 0) > 0 && (
                                <span className="text-white/55 font-mono">
                                  · Artist portraits {rootProgress.artistArtworkCoveragePercent ?? 0}% ({rootProgress.artistArtworkCovered ?? 0}/{rootProgress.totalArtists})
                                </span>
                              )}
                            </div>
                            {rootProgress.totalAlbums > 0 && (
                              <span className="text-[10px] font-mono text-white/50">
                                Auto: {rootProgress.autoAppliedAlbums} · Review: {rootProgress.needsReviewAlbums} · No Match: {rootProgress.noMatchAlbums} · Locked: {rootProgress.userLockedAlbums} · Pending: {rootProgress.pendingAlbums}
                                {rootProgress.failedAlbums > 0 ? ` · Retrying: ${rootProgress.failedAlbums}` : ''}
                              </span>
                            )}
                          </div>
                          <div
                            role="progressbar"
                            aria-label={`Auto-Enrich coverage for ${f.displayName}`}
                            aria-valuemin={0}
                            aria-valuemax={100}
                            aria-valuenow={progressDisplay.barPercent}
                            className="h-1.5 w-full rounded-full bg-white/10 overflow-hidden"
                          >
                            <div
                              className={`h-full rounded-full ${barFillClass}`}
                              style={{ width: `${progressDisplay.barPercent}%` }}
                            />
                          </div>
                        </div>
                      )}
                    </div>
                  )
                })}
              </div>
            )}
          </div>
        </div>

        {/* Footer */}
        <div className="px-6 py-4 bg-[#12151E] border-t border-white/[0.08] flex items-center justify-end text-xs">
          <button
            type="button"
            onClick={onClose}
            className="px-4 py-2 rounded-xl bg-white/[0.08] hover:bg-white/[0.12] text-white font-medium transition-colors cursor-pointer"
          >
            Close
          </button>
        </div>
      </div>
    </div>
  )
}

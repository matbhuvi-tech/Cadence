import React from 'react'
import { Folder, MoreHorizontal, Server } from 'lucide-react'
import type {
  EngineFolderRecord,
  EngineNetworkShareRecord,
  RootEnrichmentProgress,
} from '../../core/coreProtocol'
import { formatEngineDisplayPath, isSmbBackedPath } from '../../utils/enginePathDisplay'
import type { RootScanState } from './StorageManagerModal'

export interface StorageFolderRowProps {
  folder: EngineFolderRecord
  smbShares: readonly EngineNetworkShareRecord[]
  rootProgress: RootEnrichmentProgress | null
  rootScanState: RootScanState
  progressHeadline: string | null
  isExpanded: boolean
  disabled: boolean
  isUpdatingEnrichment: boolean
  onToggleExpand: () => void
  onQuickRescan: () => void
  onFullRescan: () => void
  onReenrich: () => void
  onRemove: () => void
}

function parseTimestampMs(raw: string): number | null {
  const trimmed = raw.trim()
  if (!trimmed) return null
  const normalized = trimmed.includes('T')
    ? trimmed
    : `${trimmed.replace(' ', 'T')}${trimmed.endsWith('Z') ? '' : 'Z'}`
  const parsed = Date.parse(normalized)
  if (Number.isNaN(parsed)) return null
  return parsed
}

export function formatRelativeScanTime(
  isoTimestamp: string | null,
  nowMs: number = Date.now(),
): string {
  if (!isoTimestamp) return 'Never scanned'
  const parsedMs = parseTimestampMs(isoTimestamp)
  if (parsedMs === null) return 'Never scanned'
  const diffMs = Math.max(0, nowMs - parsedMs)
  const diffMinutes = Math.floor(diffMs / 60_000)
  if (diffMinutes < 1) return 'Just now'
  if (diffMinutes < 60) return `${diffMinutes}m ago`
  const diffHours = Math.floor(diffMinutes / 60)
  if (diffHours < 24) return `${diffHours}h ago`
  const diffDays = Math.floor(diffHours / 24)
  if (diffDays < 7) return `${diffDays}d ago`
  if (diffDays < 30) {
    const diffWeeks = Math.floor(diffDays / 7)
    return `${diffWeeks}w ago`
  }
  return new Date(parsedMs).toLocaleDateString()
}

export const StorageFolderRow: React.FC<StorageFolderRowProps> = ({
  folder,
  smbShares,
  rootProgress,
  rootScanState,
  progressHeadline,
  isExpanded,
  disabled,
  isUpdatingEnrichment,
  onToggleExpand,
  onQuickRescan,
  onFullRescan,
  onReenrich,
  onRemove,
}) => {
  const isNetwork = isSmbBackedPath(folder.path, smbShares)
  const displayPath = formatEngineDisplayPath(folder.path, smbShares)
  const relativeScan = formatRelativeScanTime(folder.lastScannedAt)
  const parsedScanMs = folder.lastScannedAt ? parseTimestampMs(folder.lastScannedAt) : null
  const exactScanTitle = parsedScanMs !== null ? new Date(parsedScanMs).toLocaleString() : undefined

  const statusLabel = !folder.online
    ? 'Offline'
    : isNetwork
      ? 'Online (Network)'
      : 'Online'
  const statusDotClass = folder.online ? 'bg-[#4ADE80]' : 'bg-amber-400'
  const statusTextClass = folder.online ? 'text-[#4ADE80]' : 'text-amber-300'

  const albumCheckSummary =
    rootProgress && rootProgress.totalAlbums > 0
      ? `${rootProgress.coveredAlbums.toLocaleString()} / ${rootProgress.totalAlbums.toLocaleString()} albums checked`
      : progressHeadline ?? 'No albums indexed'

  const totalArtists = rootProgress?.totalArtists ?? 0
  const artistArtworkCovered = rootProgress?.artistArtworkCovered ?? 0
  const artworkSummary =
    rootProgress !== null
      ? totalArtists > 0
        ? `Covers: ${rootProgress.artworkCoveragePercent}% · Portraits: ${artistArtworkCovered.toLocaleString()} / ${totalArtists.toLocaleString()}`
        : `Covers: ${rootProgress.artworkCoveragePercent}%`
      : '—'

  const reviewCount = rootProgress?.needsReviewAlbums ?? 0
  const reviewSummary =
    rootProgress !== null
      ? `${reviewCount.toLocaleString()} ${reviewCount === 1 ? 'album needs' : 'albums need'} review`
      : '—'

  return (
    <div
      data-testid={`watched-root-${folder.id}`}
      className={
        isExpanded
          ? 'bg-[#1F2022] border-l-2 border-l-[#E6C15A] transition-colors'
          : 'bg-[#1B1C1E] hover:bg-[#1F2022]/60 transition-colors'
      }
    >
      {/* Compact Row */}
      <div
        role="button"
        tabIndex={0}
        aria-expanded={isExpanded}
        onClick={onToggleExpand}
        onKeyDown={(e) => {
          if (e.key === 'Enter' || e.key === ' ') {
            e.preventDefault()
            onToggleExpand()
          }
        }}
        className="px-4 py-3 flex items-center justify-between gap-4 cursor-pointer focus:outline-none focus-visible:ring-1 focus-visible:ring-inset focus-visible:ring-[#E6C15A]"
      >
        <div className="flex items-center gap-3 min-w-0 flex-1">
          <span
            className={`shrink-0 ${isExpanded ? 'text-[#FFDE87]' : 'text-[#D0C5B1]'}`}
            aria-hidden="true"
          >
            {isNetwork ? <Server className="w-[18px] h-[18px]" /> : <Folder className="w-[18px] h-[18px]" />}
          </span>

          <div className="min-w-0 flex-1 space-y-0.5">
            <div className="flex flex-wrap items-center gap-2.5">
              <span className="text-[14px] leading-5 font-semibold text-[#E3E2E4] truncate">
                {folder.displayName}
              </span>
              <span
                className={`inline-flex items-center gap-1.5 px-2 py-0.5 rounded-[2px] border border-[#4D4637] text-[11px] leading-[14px] font-medium tracking-[0.02em] ${
                  isExpanded ? 'bg-[#1B1C1E]' : 'bg-[#1F2022]'
                } ${statusTextClass}`}
              >
                <span className={`w-1.5 h-1.5 rounded-full ${statusDotClass}`} />
                <span>{statusLabel}</span>
              </span>
              {rootScanState === 'scanning' && (
                <span className="px-2 py-0.5 rounded-[2px] bg-[#564822] text-[11px] leading-[14px] font-medium text-[#FFDE87]">
                  Scanning…
                </span>
              )}
              {rootScanState === 'queued' && (
                <span className="px-2 py-0.5 rounded-[2px] bg-[#1F2022] border border-[#4D4637] text-[11px] leading-[14px] font-medium text-[#D0C5B1]">
                  Queued
                </span>
              )}
              {rootScanState === 'deferred' && (
                <span className="px-2 py-0.5 rounded-[2px] bg-[#564822] text-[11px] leading-[14px] font-medium text-[#CAB787]">
                  Scan Paused
                </span>
              )}
              <span className="text-[12px] leading-4 font-medium text-[#D0C5B1]">
                {folder.trackCount.toLocaleString()} tracks
              </span>
            </div>

            <div className="flex flex-wrap items-center gap-2 text-[13px] leading-[18px] text-[#D0C5B1] min-w-0">
              <span className="font-mono text-[12px] leading-4 text-[#D0C5B1] truncate max-w-[420px]" title={displayPath}>
                {displayPath}
              </span>
              <span aria-hidden="true">·</span>
              <span>Auto when idle</span>
              <span aria-hidden="true">·</span>
              <span title={exactScanTitle}>Last scan: {relativeScan}</span>
            </div>
          </div>
        </div>

        <div className="flex items-center gap-2 shrink-0">
          <button
            type="button"
            disabled={!folder.online || disabled}
            onClick={(e) => {
              e.stopPropagation()
              onQuickRescan()
            }}
            className={`px-2.5 py-1 rounded border border-[#4D4637] text-[12px] leading-4 font-medium text-[#E3E2E4] transition-colors cursor-pointer disabled:opacity-40 disabled:cursor-not-allowed ${
              isExpanded
                ? 'bg-[#1B1C1E] hover:bg-[#292A2C]'
                : 'bg-[#1F2022] hover:bg-[#292A2C]'
            }`}
          >
            Rescan
          </button>
          <button
            type="button"
            aria-expanded={isExpanded}
            aria-label={`More options for ${folder.displayName}`}
            onClick={(e) => {
              e.stopPropagation()
              onToggleExpand()
            }}
            className="w-7 h-7 rounded flex items-center justify-center text-[#D0C5B1] hover:text-[#E3E2E4] hover:bg-[#292A2C] transition-colors cursor-pointer"
          >
            <MoreHorizontal className="w-[18px] h-[18px]" />
          </button>
        </div>
      </div>

      {/* Expanded Detail Panel */}
      {isExpanded && (
        <div
          data-testid={`watched-root-details-${folder.id}`}
          className="px-11 py-3.5 bg-[#1B1C1E]/50 border-t border-[#4D4637]/60 flex flex-wrap items-center justify-between gap-4"
        >
          <div className="flex-1 min-w-[260px] grid grid-cols-1 sm:grid-cols-3 gap-4">
            <div className="space-y-0.5">
              <div className="text-[11px] leading-[14px] font-medium tracking-[0.02em] text-[#D0C5B1]">
                Album Check Progress
              </div>
              <div className="text-[13px] leading-[18px] font-medium text-[#E3E2E4]">
                {albumCheckSummary}
              </div>
            </div>
            <div className="space-y-0.5">
              <div className="text-[11px] leading-[14px] font-medium tracking-[0.02em] text-[#D0C5B1]">
                Artwork &amp; Portrait Coverage
              </div>
              <div className="text-[13px] leading-[18px] font-medium text-[#E3E2E4]">
                {artworkSummary}
              </div>
            </div>
            <div className="space-y-0.5">
              <div className="text-[11px] leading-[14px] font-medium tracking-[0.02em] text-[#D0C5B1]">
                Review Queue
              </div>
              <div
                className={`text-[13px] leading-[18px] font-medium ${
                  reviewCount > 0 ? 'text-[#FFDE87]' : 'text-[#D0C5B1]'
                }`}
              >
                {reviewSummary}
              </div>
            </div>
          </div>

          <div className="flex flex-wrap items-center gap-2 shrink-0">
            <button
              type="button"
              disabled={!folder.online || disabled}
              onClick={onFullRescan}
              className="px-2.5 py-1 rounded border border-[#4D4637] bg-[#1F2022] hover:bg-[#292A2C] text-[12px] leading-4 font-medium text-[#E3E2E4] transition-colors cursor-pointer disabled:opacity-40 disabled:cursor-not-allowed"
            >
              Full rescan
            </button>
            <button
              type="button"
              disabled={!folder.online || disabled || isUpdatingEnrichment}
              onClick={onReenrich}
              className="px-2.5 py-1 rounded border border-[#4D4637] bg-[#1F2022] hover:bg-[#292A2C] text-[12px] leading-4 font-medium text-[#E3E2E4] transition-colors cursor-pointer disabled:opacity-40 disabled:cursor-not-allowed"
            >
              Re-enrich
            </button>
            <button
              type="button"
              disabled={disabled}
              onClick={onRemove}
              className="px-2.5 py-1 rounded border border-[#4D4637] bg-[#1F2022] hover:bg-rose-500/15 text-[12px] leading-4 font-medium text-[#FFB4AB] transition-colors cursor-pointer disabled:opacity-40 disabled:cursor-not-allowed"
            >
              Remove folder
            </button>
          </div>
        </div>
      )}
    </div>
  )
}

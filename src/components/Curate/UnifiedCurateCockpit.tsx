import { canonicalGenreLabels, genreIds, genreOptions, genreParents } from '../../core/genreFacet'
/**
 * src/components/Curate/UnifiedCurateCockpit.tsx
 * Production Unified Curate & Metadata Management Cockpit (⌘2).
 * 
 * Priority-ordered album triage and metadata reconciliation.
 *
 * Features:
 * - Sequence-aware track offset alignment (e.g. #6-#10 mapped to #1-#5 for Ranga).
 * - Consensus Empty-State Invariant: leaves Selected empty when local tag is missing and external providers lack quorum.
 * - Inline manual override pencil on every tag (including custom artwork URL).
 * - Audiophile Transport Quietness Guard (yields background disk I/O when isPlaying is active).
 * - Real-time Behavioral Learning integration (remembers user spelling & delimiter corrections).
 */

import { formatEnrichmentStateLabel } from '../Modals/StorageManagerModal'
import { AlbumReview } from './AlbumReview'
import { albumChoices, adopt } from './albumChoices'
import './journey.css'
import React, { useState, useEffect, useMemo, useCallback, useRef } from 'react'
import {
  Sparkles,
  CheckCircle2,
  BookOpen,
  Volume2,
  Pause,
  Square,
  X,
  Edit2,
  Check,
  Trash2,
  Link2,
  RotateCcw,
  Search,
  ArrowLeft,
  PanelLeft,
  FileText,
  FolderOpen,
  Disc,
  Loader2,
  SlidersHorizontal,
} from 'lucide-react'
import { CurateArtworkThumbnail } from './CurateArtworkThumbnail'
import { SelectedOutputCard } from './SelectedOutputCard'
import {
  evaluateCatalogProblems, loadDismissedProblems, loadPrioritySettings,
  saveDismissedProblem, removeDismissedProblem,
  type CurateFilterState, type CurateProblemCategoryId, type CatalogProblemSummary, type PrioritySettings, type DismissedProblemsMap,
} from '../../core/curatePriorities'
import {
  Track,
  Release,
  MetadataFieldState,
  TrackCandidateState,
  LearnedRule,
  SemanticConventions,
  ConsensusFieldSource,
} from '../../core/types'
import { getCurateChange, isReconciledCurateDraft, matchesCurateConfirmation, makeCurateCommitItems, makeExplicitCurateCommitItems, projectCurateCommits, curateReviewKeys, type CurateCommitRow, type CurateValueChange } from '../../core/curateCommit'
import { stepFilteredAlbumSelection, resolvePostCommitNavigation, applyAcceptedSuggestionsToDraft, resolveStagedAlbumIds, resolveAlbumSelectionDraftState } from '../../core/curateWorkflow'
import { CurateFilterBar } from './CurateFilterBar'
import { reviewDispositions, selectCurateQueue, type ReviewDisposition } from '../../core/curateQueue'
import { CuratePartialSaveError, saveCurateSelection } from '../../services/curateSparseSave'
import { loadQueueState, queueScopeKey, saveQueueState } from '../../core/curateQueueState'
import { loadEnrichmentReview } from '../../services/enrichmentReview'
import {
  buildSparseDecisionChanges,
  makeDecisionIdempotencyKey,
  mergeDetailPreservingManualEdits,
} from '../../core/curateDecisionSafety'
import type { EnrichmentDecisionChange, EnrichmentRejectedField, EnrichmentReviewItem } from '../../core/coreProtocol'
import { CurateCommitPreviewModal, type CommitPreviewAlbumInput } from './CurateCommitPreviewModal'
import { labels } from './curateProblemLabels'
import type { EnqueueBatchPayload } from '../../types/commit'
import {
  applyCurateTrackSelection, captureCurateDraft, captureCurateBaseline, restoreCurateDraft, migrateCurateDraft, mergeCurateProposal, selectCurateTrackFields,
  type CurateDraft, type CurateDraftTrack, type CurateTrackField,
} from '../../core/curateDraft'
import { federatedResolversService, type ProviderResult } from '../../services/federatedResolvers'
import { compilationCanonicalizerService } from '../../services/compilationCanonicalizerService'
import { behavioralLearningService } from '../../services/behavioralLearningService'
import { useOptionalEngineController } from '../../context/EngineControllerContext'
import { useOptionalAudioPlayer } from '../../context/AudioPlayerContext'
import { stripCoreReleasePrefix } from '../../services/engineClient'
import type {
  EngineEnrichmentAlbumDetail,
  EngineEnrichmentAlbumSummary,
  EngineEnrichmentStatus,
} from '../../core/coreProtocol'
import {
  AutoEnrichmentHeaderStrip,
  AutoEnrichmentInspectorCard,
  extractCachedEnrichmentProposal,
  formatEnrichmentAlbumStatusBadge,
  formatProviderDisplayName,
  type CachedEnrichmentProposal,
  type CachedEnrichmentTrackProposal,
} from './AutoEnrichmentPanel'
import {
  deleteUiCurateDraft,
  getUiCurationEvidence,
  listUiCurateDrafts,
  listUiCurationEvidence,
  loadUiCurateDraft,
  rawBaselineFromEnrichmentDetail,
  saveUiCurateDraft,
  submitCurateItemsToEngine,
  type EngineRawBaseline,
} from '../../services/engineCurateBridge'
import { useCurationTrace } from '../../hooks/useCurationTrace'
import { CURATE_REFRESH_PROVIDER_BUDGET, captureTrackDecisions, curateMatchingContext, restoreAppleTrackCandidates, sourceCandidatesFromGrouping, type CurateSourceCandidate } from '../../services/curateEvidenceService'
import { SteerProgressBar } from './SteerProgressBar'
import { CurationDecisionTraceDrawer } from './CurationDecisionTraceDrawer'
import {
  cleanConsensusTitle,
  isMissingTrackArtist,
  detectLanguage,
} from '../../core/taxonomyUtils'

export interface UnifiedCurateCockpitProps {
  tracks: Track[]
  releases: Release[]
  rawTracks?: Track[]
  rawReleases?: Release[]
  summary?: CatalogProblemSummary
  prioritySettings?: PrioritySettings
  dismissedProblems?: DismissedProblemsMap
  onPrioritySettingsChange?: (settings: PrioritySettings) => void
  onDismissedProblemsChange?: (dismissals: DismissedProblemsMap) => void
  initialSelectedAlbumId?: string | null
  onReturnToAnchor?: () => void
  onBackToLibrary: () => void
  showToast: (msg: string) => void
  commitRows?: CurateCommitRow[]
  commitQueueHostRef?: React.Ref<HTMLDivElement>
  onCommitQueued?: (submittedJobs?: Array<{ jobId: string; draftId: string; trackId: string; payloadJson: string; status: string }>) => Promise<void>
  onDraftSaved?: (draft: CurateDraft) => void
  supersededCommitIds?: ReadonlySet<string>
  albumFirst?: boolean
  recommendationPaired?: boolean
  isPlaying?: boolean
  onStopPlayback?: () => void | Promise<void>
}

export interface AlbumWorkItem {
  id: string
  userOverridden?: boolean
  decisionRevision?: string
  sourceSignature?: string
  lastDecisionId?: string | null
  rejectedFields?: EnrichmentRejectedField[]
  leadTrackId?: string
  folderName: string
  currentTitle: string
  confidenceScore: number
  offsetApplied?: number
  albumTitle: MetadataFieldState<string>
  albumArtist: MetadataFieldState<string>
  composer: MetadataFieldState<string>
  year: MetadataFieldState<number | undefined>
  coverArt: MetadataFieldState<string>
  genre: MetadataFieldState<string>
  tracks: CurateDraftTrack[]
  heldTrackEdits?: CurateDraft['heldTrackEdits']
  proposal?: CurateDraft
  rawRelease?: Release
  rawTracks: Track[]
}

function captureAlbumDraft(album: AlbumWorkItem): CurateDraft {
  return captureCurateDraft(album)
}

const albumReviewFields = ['albumTitle', 'albumArtist', 'composer', 'year', 'coverArt', 'genre'] as const

function resolveAlbumFolderPath(album: AlbumWorkItem): string | undefined {
  const firstFile = album.rawTracks?.[0]?.filePath
  const fromFile = firstFile && /[\\/]/.test(firstFile)
    ? firstFile.replace(/[\\/][^\\/]+$/, '')
    : undefined
  const candidates = [
    album.rawRelease?.folderPath,
    album.rawTracks?.[0]?.folderPath,
    fromFile,
    album.folderName,
  ]
    .map((p) => p?.trim() || '')
    .filter(Boolean)
  const rooted = candidates.find((p) => /[\\/]/.test(p))
  return rooted ?? candidates[0] ?? undefined
}

const priorityChipNames: Record<string, string> = { P0: 'Critical', P1: 'High', P2: 'Medium', P3: 'Low' }

function formatAlbumDiscriminator(album: AlbumWorkItem): string | null {
  const leafFolder = album.folderName.split(/[\\/]/).filter(Boolean).pop() ?? ''
  const title = (album.albumTitle.selected || album.currentTitle || '').toLowerCase()
  const editionMatch = leafFolder.match(/[[(]([^\]()]{2,28})[\])]\s*$/)
  if (editionMatch) {
    const hint = editionMatch[1].trim()
    if (hint && !title.includes(hint.toLowerCase())) return hint
  }
  const mediaFormat = album.rawRelease?.mediaFormat?.trim()
  if (mediaFormat) return mediaFormat
  const trackFormat = album.tracks[0]?.format?.trim().toUpperCase()
  return trackFormat || null
}

function SelectedChangeNote({ change, label }: { change: CurateValueChange | null | undefined; label?: string }) {
  if (!change) return null
  return (
    <span className="block break-words text-[11px] leading-snug text-amber-200">
      {label && `${label} · `}
      {change.previous === undefined ? 'Added · No local value' : `Was: ${change.previous}`}
    </span>
  )
}

export function SelectedTrackArtistDisplay({
  matchedArtists,
  change,
}: {
  matchedArtists?: string | null
  change?: CurateValueChange | null
}) {
  if (!isMissingTrackArtist(matchedArtists)) {
    return (
      <div className="min-w-0 text-[11px] text-white/80">
        <div className="break-words">{matchedArtists}</div>
        <SelectedChangeNote change={change} />
      </div>
    )
  }
  const trimmed = matchedArtists?.trim()
  return (
    <span
      data-testid="curate-missing-track-artist-warning"
      className="text-[10px] text-amber-300 font-medium"
    >
      {trimmed
        ? `⚠️ Requires Action (Missing Artist: ${trimmed})`
        : '⚠️ Requires Action (Missing Artist)'}
    </span>
  )
}

export function applyProposalToTrack(
  trk: CurateDraftTrack,
  propTrk: CachedEnrichmentTrackProposal | undefined,
): CurateDraftTrack {
  if (!propTrk || trk.userOverridden) return trk
  const isReleaseInferredArtist =
    (propTrk.provenance ?? propTrk.creditProvenance)?.toLowerCase() === 'release_inferred'
  const candidateTitle = propTrk.proposedTitle ?? propTrk.title
  const candidateArtist = isReleaseInferredArtist
    ? undefined
    : (propTrk.proposedArtist ?? propTrk.artist)
  const updatedFields: CurateTrackField[] = []
  if (candidateTitle !== undefined) updatedFields.push('matchedTitle')
  if (candidateArtist !== undefined) updatedFields.push('matchedArtists')
  if (updatedFields.length === 0) return trk
  const nextTitle = candidateTitle ?? trk.matchedTitle
  const nextArtists = candidateArtist ?? trk.matchedArtists
  return selectCurateTrackFields(
    {
      ...trk,
      matchedTitle: nextTitle,
      matchedArtists: nextArtists,
      userOverridden: true,
      requiresHumanReview: isMissingTrackArtist(nextArtists),
      source: 'single_provider_match',
    },
    ...updatedFields,
  )
}

// Direct Wikipedia Tracklist & Metadata Resolver (100% deterministic, zero API quota)
async function resolveDirectWikipediaCandidate(inputUrl: string, signal: AbortSignal): Promise<{
  releaseTitle: string
  artistCredit: string
  composer: string
  releaseYear?: number
  genre: string
  coverArtUrl?: string
  tracks: Array<{ trackNumber: number; trackName: string; artistName?: string }>
} | null> {
  const trimmedInput = inputUrl.trim()
  const oldidMatch = trimmedInput.match(/[?&]oldid=(\d+)/i)
  let slug = trimmedInput
  const m = trimmedInput.match(/wiki\/([^#?]+)/)
  if (m) slug = m[1]
  if (!oldidMatch && !slug) return null

  try {
    let html = ''
    let rawTitle = slug
    if (oldidMatch) {
      const apiUrl = `https://en.wikipedia.org/w/api.php?action=parse&oldid=${oldidMatch[1]}&prop=text|displaytitle&format=json&formatversion=2&origin=*`
      const r = await fetch(apiUrl, { signal, redirect: 'error', headers: { 'User-Agent': 'Cadence/1.0 (Bit-Perfect Music Manager)' } })
      if (!r.ok) return null
      const data = await r.json()
      html = data?.parse?.text || ''
      rawTitle = data?.parse?.title || ''
      if (!html) return null
    } else {
      const url = `https://en.wikipedia.org/api/rest_v1/page/html/${encodeURIComponent(slug)}`
      const r = await fetch(url, { signal, redirect: 'error', headers: { 'User-Agent': 'Cadence/1.0 (Bit-Perfect Music Manager)' } })
      if (!r.ok) return null
      html = await r.text()
    }

    // 1. Parse Composer, Year, Genre, Artist & Poster from Infobox
    let composer = ''
    let releaseYear: number | undefined
    let genre = 'Film Soundtrack'
    let coverArtUrl = ''
    let releaseTitle = decodeURIComponent(rawTitle)
      .replace(/_/g, ' ')
      .replace(/\(soundtrack\)|\(film\)|\(album\)|\(\d{4}[^)]*\)/gi, '')
      .trim()

    const infoboxMatch = html.match(/<table[^>]*class=[^>]*infobox[^>]*>([\s\S]*?)<\/table>/i)
    if (infoboxMatch) {
      const boxHtml = infoboxMatch[1]

      // Extract Poster Artwork if present
      const imgMatch = boxHtml.match(/<img[^>]*src=["']([^"']+)["']/i)
      if (imgMatch) {
        let src = imgMatch[1].split('?')[0]
        if (src.startsWith('//')) src = 'https:' + src
        if (src.includes('/thumb/')) {
          src = src.replace(/\/thumb(\/archive)?\//, '$1/').replace(/\/[^\/]+$/, '')
        }
        coverArtUrl = src
      }

      // Parse infobox rows
      const trRegex = /<tr[^>]*>([\s\S]*?)<\/tr>/gi
      let trMatch: RegExpExecArray | null
      while ((trMatch = trRegex.exec(boxHtml)) !== null) {
        const tr = trMatch[1]
        const thMatch = tr.match(/<th[^>]*>([\s\S]*?)<\/th>/i)
        const tdMatch = tr.match(/<td[^>]*>([\s\S]*?)<\/td>/i)
        if (thMatch && tdMatch) {
          const thText = thMatch[1].replace(/<[^>]+>/g, '').toLowerCase().trim()
          const tdText = tdMatch[1].replace(/<[^>]+>/g, ' ').replace(/\s+/g, ' ').trim()

          if (!composer && (thText.includes('music by') || thText.includes('composer'))) {
            composer = tdText.replace(/–/g, '-')
          }
          if (!releaseYear && (thText.includes('release date') || thText.includes('released'))) {
            const y = tdText.match(/\b(19\d{2}|20\d{2})\b/)
            if (y) releaseYear = parseInt(y[1], 10)
          }
        }
      }
    }

    // Fallback release year from slug if not in infobox (e.g. Ranga_(1982_film))
    if (!releaseYear) {
      const slugYear = slug.match(/\b(19\d{2}|20\d{2})\b/)
      if (slugYear) releaseYear = parseInt(slugYear[1], 10)
    }

    // 2. Parse Tracklist tables (matching class tracklist, wikitable, or tables with song/singer headers)
    const tracks: Array<{ trackNumber: number; trackName: string; artistName?: string }> = []
    const tableRegex = /<table[^>]*>([\s\S]*?)<\/table>/gi
    let match: RegExpExecArray | null
    while ((match = tableRegex.exec(html)) !== null) {
      const tContent = match[1]
      const rows = tContent.match(/<tr[\s\S]*?<\/tr>/gi) || []
      if (rows.length < 2) continue

      let titleIdx = -1
      let singerIdx = -1
      const headerRow = rows.find((r) => /<th/i.test(r))
      if (headerRow) {
        const thCells = (headerRow.match(/<th[\s\S]*?<\/th>/gi) || []).map((c) =>
          c.replace(/<[^>]+>/g, '').toLowerCase().trim()
        )
        titleIdx = thCells.findIndex((c) => c.includes('title') || c.includes('song') || c.includes('track'))
        singerIdx = thCells.findIndex((c) => c.includes('singer') || c.includes('artist') || c.includes('performer'))
      }

      if (titleIdx === -1 && singerIdx === -1) {
        if (!match[0].includes('class="tracklist') && !match[0].includes("class='tracklist")) continue
        titleIdx = 1
        singerIdx = 2
      }

      if (titleIdx === -1) titleIdx = 0
      if (singerIdx === -1) singerIdx = 1

      let tNum = 1
      for (const row of rows) {
        const cells = (row.match(/<t[dh][\s\S]*?<\/t[dh]>/gi) || []).map((c) =>
          c.replace(/<[^>]+>/g, '').replace(/&amp;/g, '&').replace(/&#39;/g, "'").replace(/&quot;/g, '"').trim()
        )
        if (
          cells.length >= 2 &&
          !cells[0].toLowerCase().includes('no') &&
          !cells[0].toLowerCase().includes('#') &&
          !cells[0].toLowerCase().includes('total') &&
          !cells[0].toLowerCase().includes('song')
        ) {
          const title = (cells[titleIdx] || `Track ${tNum}`).replace(/^"|"$/g, '').trim()
          const singers = (cells[singerIdx] || '').replace(/\s+/g, ' ').trim()
          if (title && !title.toLowerCase().includes('song') && !title.toLowerCase().includes('title')) {
            tracks.push({
              trackNumber: tNum++,
              trackName: title,
              artistName: singers || undefined,
            })
          }
        }
      }
      if (tracks.length > 0) break // Adopt primary soundtrack tracklist table
    }

    return {
      releaseTitle,
      artistCredit: composer || 'Various Artists',
      composer: composer || 'Various Artists',
      releaseYear,
      genre,
      coverArtUrl: coverArtUrl || undefined,
      tracks,
    }
  } catch (err) {
    console.warn('[WikipediaResolver] Direct fetch error:', err)
    return null
  }
}

async function resolveDirectSpotifyCandidate(inputUrl: string): Promise<{
  releaseTitle: string
  artistCredit: string
  composer: string
  releaseYear?: number
  genre: string
  coverArtUrl?: string
  tracks: Array<{ trackNumber: number; trackName: string; artistName?: string }>
} | null> {
  const m = inputUrl.match(/album\/([a-zA-Z0-9]+)/)
  if (!m) return null
  const albumId = m[1]

  try {
    const res = await fetch(`https://open.spotify.com/embed/album/${albumId}`)
    if (!res.ok) return null
    const html = await res.text()
    const scriptMatch = html.match(/<script id="__NEXT_DATA__"[^>]*>([\s\S]*?)<\/script>/)
    if (!scriptMatch) return null
    const data = JSON.parse(scriptMatch[1])
    const entity = data?.props?.pageProps?.state?.data?.entity
    if (!entity) return null

    let rawTitle = entity.name || entity.title || ''
    let artist = 'Various Artists'
    let title = rawTitle
    if (rawTitle.includes(' - ')) {
      const parts = rawTitle.split(' - ')
      artist = parts[0].trim()
      title = parts.slice(1).join(' - ').trim()
    }

    const coverArtUrl = entity.visualIdentity?.image?.reduce((best: any, img: any) => {
      return (img.maxWidth > (best?.maxWidth || 0)) ? img : best
    }, null)?.url

    let releaseYear: number | undefined
    if (entity.releaseDate) {
      const y = String(entity.releaseDate).match(/\b(19\d{2}|20\d{2})\b/)
      if (y) releaseYear = parseInt(y[1], 10)
    }

    const tracks = (entity.trackList || []).map((t: any, idx: number) => ({
      trackNumber: idx + 1,
      trackName: t.title || `Track ${idx + 1}`,
      artistName: (t.subtitle || '').replace(/\u00a0/g, ' ').trim(),
    }))

    return {
      releaseTitle: title || rawTitle,
      artistCredit: artist,
      composer: artist,
      releaseYear,
      genre: 'Soundtrack',
      coverArtUrl,
      tracks,
    }
  } catch (err) {
    console.warn('[UnifiedCurateCockpit] Spotify embed parsing error:', err)
    return null
  }
}

function resolveDisplayFileName(
  fileName: string | undefined,
  filePath: string | undefined,
  trackId: string,
): string | undefined {
  const explicit = fileName?.trim()
  if (explicit) return explicit
  if (!filePath || filePath === trackId || /^trk-[0-9a-f]{8,}$/i.test(filePath)) {
    return undefined
  }
  return filePath.replace(/\\/g, '/').split('/').pop() || undefined
}

function extractSelectedCoverArtUrl(album: AlbumWorkItem): string | undefined {
  const raw = typeof album.coverArt.selected === 'string' ? album.coverArt.selected.trim() : ''
  if (!raw) return undefined
  if (!/^https?:\/\//i.test(raw) && !/^data:image\//i.test(raw)) return undefined
  if (!album.coverArt.userOverridden && raw === (album.coverArt.local || '').trim()) {
    return undefined
  }
  return raw
}

function buildSaveOverlayPayload(album: AlbumWorkItem) {
  const fields: Record<string, string | number | null> = {}
  const setOrEmpty = (key: string, val: unknown) => {
    const s = val === undefined || val === null ? '' : String(val).trim()
    fields[key] = s
  }
  setOrEmpty('album', album.albumTitle.selected)
  setOrEmpty('album_artist', album.albumArtist.selected)
  setOrEmpty('composer', album.composer.selected)
  setOrEmpty('year', album.year.selected ?? '')
  setOrEmpty('genre', album.genre.selected)
  const tracks = album.tracks.map((trk) => ({
    trackId: trk.trackId,
    title: trk.matchedTitle ?? '',
    artist: trk.matchedArtists ?? '',
  }))
  const coverArtUrl = extractSelectedCoverArtUrl(album)
  return { fields, tracks, coverArtUrl }
}

function anchorRawReleaseAndTracks(
  rawRelease: Release | undefined,
  rawTracks: Track[],
  detail: EngineEnrichmentAlbumDetail | null | undefined,
): { release: Release | undefined; tracks: Track[] } {
  if (!detail) {
    return { release: rawRelease, tracks: rawTracks }
  }
  const detailTracksById = new Map(detail.tracks.map((t) => [t.trackId, t]))

  const anchoredArtist = detail.rawAlbumArtist ?? detail.rawArtist ?? ''
  const release: Release | undefined = rawRelease
    ? {
        ...rawRelease,
        title: detail.rawTitle || rawRelease.title,
        artistCredit: anchoredArtist || rawRelease.artistCredit,
        composerName: detail.rawComposer ?? undefined,
        genreTags: detail.rawGenre ? [detail.rawGenre] : [],
        releaseYear: detail.rawYear ?? 0,
      }
    : undefined
  const tracks = rawTracks.map((t) => {
    const dt = detailTracksById.get(t.id)
    return {
      ...t,
      title: dt?.title ?? t.title,
      artistCredit: dt?.artist ?? t.artistCredit,
      albumArtist: dt?.albumArtist ?? (anchoredArtist || t.albumArtist),
      albumTitle: detail.rawTitle || t.albumTitle,
      composerName: detail.rawComposer ?? undefined,
      genre: detail.rawGenre ?? undefined,
      canonicalReleaseYear: dt?.releaseYear ?? detail.rawYear ?? t.canonicalReleaseYear,
    }
  })
  return { release, tracks }
}

function applyEnrichmentDetailToAlbumItem(
  album: AlbumWorkItem,
  detail: EngineEnrichmentAlbumDetail,
): AlbumWorkItem {
  const { release: anchoredRelease, tracks: anchoredTracks } = anchorRawReleaseAndTracks(
    album.rawRelease,
    album.rawTracks,
    detail,
  )
  const releaseOverlays = new Map<string, string>()
  const trackOverlays = new Map<string, Map<string, string>>()
  for (const ov of detail.overlays) {
    if (ov.valueText === null || ov.valueText === undefined) continue
    if (ov.entityType === 'release') {
      releaseOverlays.set(ov.fieldName, ov.valueText)
    } else if (ov.entityType === 'track') {
      let byField = trackOverlays.get(ov.entityId)
      if (!byField) {
        byField = new Map()
        trackOverlays.set(ov.entityId, byField)
      }
      byField.set(ov.fieldName, ov.valueText)
    }
  }
  const detailTracksById = new Map(detail.tracks.map((t) => [t.trackId, t]))
  // A staged legacy provider draft may outlive a catalogue restore. Never replay
  // the collapsed recording over distinct raw movements after the locks are gone.
  const stagedTitles = new Map<string, Set<string>>()
  for (const t of album.tracks) {
    if (!t.matchedTitle || t.source !== 'single_provider_match' || t.selectionSources?.title === 'manual') continue
    const original = detailTracksById.get(t.trackId)?.title
    if (!original) continue
    const titles = stagedTitles.get(t.matchedTitle) ?? new Set<string>()
    titles.add(original)
    stagedTitles.set(t.matchedTitle, titles)
  }
  const rawAlbumArtist = detail.rawAlbumArtist ?? detail.rawArtist ?? ''
  const rawYear = detail.rawYear ?? undefined
  const rawComposer = detail.rawComposer ?? ''
  const rawGenre = detail.rawGenre ?? ''

  const overlayYearRaw = releaseOverlays.get('year')
  const overlayYear = overlayYearRaw && /^\d{4}$/.test(overlayYearRaw.trim())
    ? parseInt(overlayYearRaw.trim(), 10)
    : undefined

  const pendingArtUrl = detail.pendingArtworkUrl?.trim() || undefined
  const cachedArtUrl =
    detail.artworkStatus === 'user_override' || detail.artworkStatus === 'found'
      ? `cadence-art://${stripCoreReleasePrefix(detail.releaseId)}`
      : undefined
  const selectedIsExternal = /^https?:\/\/|^data:image\//i.test((album.coverArt.selected || '').trim())
  const resolvedSelectedCover = pendingArtUrl
    ? (album.coverArt.userOverridden ? album.coverArt.selected : pendingArtUrl)
    : cachedArtUrl && (!album.coverArt.userOverridden || (detail.artworkStatus === 'user_override' && selectedIsExternal))
      ? cachedArtUrl
      : album.coverArt.selected

  return mergeDetailPreservingManualEdits({
    ...album,
    rawRelease: anchoredRelease,
    rawTracks: anchoredTracks,
    albumTitle: {
      ...album.albumTitle,
      local: detail.rawTitle,
      selected: album.albumTitle.userOverridden
        ? album.albumTitle.selected
        : (releaseOverlays.get('album') ?? album.albumTitle.selected),
    },
    albumArtist: {
      ...album.albumArtist,
      local: rawAlbumArtist,
      selected: album.albumArtist.userOverridden
        ? album.albumArtist.selected
        : (releaseOverlays.get('album_artist') ?? album.albumArtist.selected),
    },
    composer: {
      ...album.composer,
      local: rawComposer,
      selected: album.composer.userOverridden
        ? album.composer.selected
        : (releaseOverlays.get('composer') ?? album.composer.selected),
    },
    year: {
      ...album.year,
      local: rawYear,
      selected: album.year.userOverridden
        ? album.year.selected
        : (overlayYear ?? album.year.selected),
    },
    genre: {
      ...album.genre,
      local: rawGenre,
      selected: album.genre.userOverridden
        ? album.genre.selected
        : (releaseOverlays.get('genre') ?? album.genre.selected),
    },
    coverArt: {
      ...album.coverArt,
      selected: resolvedSelectedCover,
    },
    tracks: album.tracks.map((t) => {
      const dt = detailTracksById.get(t.trackId)
      const tOv = trackOverlays.get(t.trackId)
      const localTitle = dt?.title ?? t.localTitle
      const localArtists = dt?.artist ?? t.localArtists
      if (t.matchedTitle && t.source === 'single_provider_match' &&
          (stagedTitles.get(t.matchedTitle)?.size ?? 0) > 1 && !tOv && dt &&
          !t.selectionSources?.title && !t.selectionSources?.artists) {
        return { ...t, localTitle, localArtists, matchedTitle: localTitle, matchedArtists: localArtists,
          selectedOverrides: t.selectedOverrides?.filter(key => key !== 'matchedTitle' && key !== 'matchedArtists'),
          userOverridden: false, requiresHumanReview: true }
      }
      const overrides = new Set(t.selectedOverrides ?? [])
      const keepAll = Boolean(t.userOverridden && overrides.size === 0)
      const keepTitle = keepAll || overrides.has('matchedTitle')
      const keepArtists = keepAll || overrides.has('matchedArtists')
      return {
        ...t,
        localTitle,
        localArtists,
        matchedTitle: keepTitle ? t.matchedTitle : (tOv?.get('track_title') ?? t.matchedTitle),
        matchedArtists: keepArtists ? t.matchedArtists : (tOv?.get('track_artist') ?? t.matchedArtists),
      }
    }),
  }, detail)
}

function mergeConsensusTrackStates(
  candTracks: TrackCandidateState[] | undefined,
  currentTracks: TrackCandidateState[],
  rawTracks?: Track[]
): TrackCandidateState[] {
  if (!candTracks || candTracks.length === 0) return currentTracks
  const candidates = new Map(candTracks.map(track => [track.trackId, track]))
  const rawById = new Map(rawTracks?.map(track => [track.id, track]))
  return currentTracks.map(cur => {
    const ts = candidates.get(cur.trackId)
    if (!ts) return cur
    const raw = rawById.get(ts.trackId)
    const effectiveFilePath = ts.filePath || cur?.filePath || raw?.filePath
    const effectiveFileName = resolveDisplayFileName(
      ts.fileName || cur?.fileName || raw?.fileName,
      effectiveFilePath,
      ts.trackId,
    )
    return {
      ...ts,
      localTitle: cur.localTitle,
      localArtists: cur.localArtists,
      trackNumber: cur.trackNumber,
      originalAlbum: ts.originalAlbum ?? cur.originalAlbum,
      originalYear: ts.originalYear ?? cur.originalYear,
      provenanceSource: ts.provenanceSource ?? cur.provenanceSource,
      filePath: effectiveFilePath,
      fileName: effectiveFileName,
      format: ts.format || cur?.format || raw?.format,
      bitDepth: ts.bitDepth || cur?.bitDepth || raw?.bitDepth,
      sampleRate: ts.sampleRate || cur?.sampleRate || raw?.sampleRate,
    }
  })
}

export const UnifiedCurateCockpit: React.FC<UnifiedCurateCockpitProps> = ({
  tracks,
  releases,
  rawTracks = tracks,
  rawReleases = releases,
  summary,
  prioritySettings: settingsProp,
  dismissedProblems: dismissalsProp,
  onPrioritySettingsChange: _onPrioritySettingsChange,
  onDismissedProblemsChange,
  initialSelectedAlbumId,
  onReturnToAnchor,
  onBackToLibrary,
  showToast,
  commitRows,
  commitQueueHostRef,
  onCommitQueued,
  onDraftSaved,
  supersededCommitIds,
  albumFirst = false, recommendationPaired = false,
  isPlaying = false,
  onStopPlayback,
}) => {
  const engine = useOptionalEngineController()
  const audioPlayer = useOptionalAudioPlayer()
  const engineClient = engine?.engineClient ?? null
  const activeEngineId = engine?.state.activeProfile?.engineId
  const activeLibraryId = engine?.state.activeProfile?.libraryId
  const isEngineReadOnly = engine?.state.musicReadOnly === true
  const [localSettings] = useState(loadPrioritySettings)
  const [localDismissals, setDismissedProblems] = useState(loadDismissedProblems)
  const prioritySettings = settingsProp ?? localSettings
  const dismissedProblems = dismissalsProp ?? localDismissals
  const problemSummary = useMemo(
    () => summary ?? evaluateCatalogProblems(tracks, releases, prioritySettings, dismissedProblems),
    [summary, tracks, releases, prioritySettings, dismissedProblems],
  )
  const scopeKey = queueScopeKey(activeEngineId, activeLibraryId)
  const [initialQueueState] = useState(() => loadQueueState(scopeKey))
  const [hydratedScope, setHydratedScope] = useState(scopeKey)
  const [page, setPage] = useState<'home' | 'results' | 'album' | 'saved' | 'advanced'>(
    !albumFirst ? 'advanced' : initialSelectedAlbumId ? 'album' : 'home',
  )
  const [allAlbums, setAllAlbums] = useState(initialQueueState.allAlbums ?? false)
  const [albumType, setAlbumType] = useState(initialQueueState.albumType ?? '')
  const [savedFilter, setSavedFilter] = useState(() => loadQueueState(scopeKey + '.saved'))
  const [providerFilter, setProviderFilter] = useState(initialQueueState.provider ?? '')
  const [folder, setFolder] = useState(initialQueueState.folder ?? '')
  const [lastEdit, setLastEdit] = useState<{ before: AlbumWorkItem; after: AlbumWorkItem } | null>(null)
  const [savedTitle, setSavedTitle] = useState('')
  const [savedId, setSavedId] = useState('')
  const [matchAll, setMatchAll] = useState(initialQueueState.matchAll ?? false)
  const [laterOnly, setLaterOnly] = useState(false)
  const [limit, setLimit] = useState(60)
  const [filter, setFilter] = useState(initialQueueState.filter)
  const [showFilters, setShowFilters] = useState(() =>
    !filter.priorities.length && !filter.categories.length && !filter.selectedAlbumIdFilter,
  )
  const filterToggleRef = useRef<HTMLButtonElement>(null)
  const filterToggleLabel = showFilters ? 'Hide filter sidebar' : 'Show filter sidebar'
  const [preview, setPreview] = useState<CommitPreviewAlbumInput[] | null>(null)
  const [stagedIds, setStagedIds] = useState<ReadonlySet<string>>(new Set())
  const [enrichmentStatus, setEnrichmentStatus] = useState<EngineEnrichmentStatus | null>(null)
  const [enrichmentAlbums, setEnrichmentAlbums] = useState<EngineEnrichmentAlbumSummary[]>([])
  const [dispositions, setDispositions] = useState<ReviewDisposition[]>(initialQueueState.dispositions)
  const [search, setSearch] = useState(initialQueueState.search)
  const [reviewProjection, setReviewProjection] = useState<EnrichmentReviewItem[] | null>(null)
  const [reviewUnavailable, setReviewUnavailable] = useState(false)
  const reviewRequest = useRef<AbortController | null>(null)
  const [skippedIds, setSkippedIds] = useState<ReadonlySet<string>>(new Set())
  const [queueFinished, setQueueFinished] = useState(false)
  const [cooldown, setCooldown] = useState(false)
  const skipNextCooldownRef = useRef(false)
  useEffect(() => {
    if (isPlaying) {
      setCooldown(true)
      return
    }
    if (skipNextCooldownRef.current) {
      skipNextCooldownRef.current = false
      setCooldown(false)
      return
    }
    if (!cooldown) return
    const timer = setTimeout(() => setCooldown(false), 30_000)
    return () => clearTimeout(timer)
  }, [isPlaying, cooldown])
  const transportBusy = isPlaying || cooldown
  const [stoppingPlayback, setStoppingPlayback] = useState(false)
  const handleStopPlayback = useCallback(async () => {
    if (!onStopPlayback || stoppingPlayback) return
    setStoppingPlayback(true)
    skipNextCooldownRef.current = !albumFirst
    try {
      await onStopPlayback()
      setCooldown(albumFirst)
      showToast(albumFirst?'Playback stopped. Saving is available after 30 seconds.':'Playback stopped — Curate is ready.')
    } catch (err) {
      skipNextCooldownRef.current = false
      showToast(err instanceof Error ? err.message : 'Could not stop playback.')
    } finally {
      setStoppingPlayback(false)
    }
  }, [onStopPlayback, stoppingPlayback, showToast,albumFirst])
  const [enrichmentBusy, setEnrichmentBusy] = useState(false)
  const [enrichmentRefreshNonce, setEnrichmentRefreshNonce] = useState(0)
  const [showResolved,setShowResolved]=useState(false)
  const [cachedEnrichmentDetail, setCachedEnrichmentDetail] = useState<EngineEnrichmentAlbumDetail | null>(null)
  const cachedEnrichmentDetailRef = useRef<EngineEnrichmentAlbumDetail | null>(null)
  cachedEnrichmentDetailRef.current = cachedEnrichmentDetail

  const refreshEnrichmentState = useCallback(async () => {
    reviewRequest.current?.abort()
    if (!engineClient || transportBusy) return
    const request = new AbortController()
    reviewRequest.current = request
    const [status, list, projection] = await Promise.all([
      engineClient.getEnrichmentStatus().catch(() => null),
      engineClient.listEnrichmentAlbums({ limit: 2000 }).catch(() => []),
      loadEnrichmentReview(engineClient, request.signal).catch(() => null),
    ])
    if (request.signal.aborted || reviewRequest.current !== request) return
    if (projection !== null) setReviewProjection(projection)
    setReviewUnavailable(projection === null)
    if (status !== null) setEnrichmentStatus(status)
    setEnrichmentAlbums(list)
    setEnrichmentRefreshNonce((n) => n + 1)
  }, [engineClient, transportBusy])

  useEffect(() => {
    setCachedEnrichmentDetail(null)
    setReviewProjection(null)
    setReviewUnavailable(false)
    setEnrichmentStatus(null)
    setEnrichmentAlbums([])
    setSkippedIds(new Set())
    setQueueFinished(false)
  }, [engineClient, activeEngineId, activeLibraryId])

  useEffect(() => {
    void refreshEnrichmentState()
    return () => reviewRequest.current?.abort()
  }, [refreshEnrichmentState, activeEngineId, activeLibraryId])

  useEffect(() => {
    if (!engine || transportBusy) return
    let timer: ReturnType<typeof setTimeout> | null = null
    const unsub = engine.subscribeEngineEvents((ev) => {
      if (ev.event === 'enrichment.updated' || ev.event === 'catalog.changed') {
        if (timer !== null) clearTimeout(timer)
        timer = setTimeout(() => {
          timer = null
          void refreshEnrichmentState()
        }, 300)
      }
    })
    return () => {
      if (timer !== null) clearTimeout(timer)
      unsub()
    }
  }, [engine, refreshEnrichmentState,transportBusy])

  const enrichmentByRelease = useMemo(
    () => new Map(enrichmentAlbums.map((a) => [a.releaseId, a])),
    [enrichmentAlbums],
  )
  const albums = useMemo(() => {
    const byId = new Map(releases.map(release => [release.id, { id: release.id, title: release.title }]))
    for (const track of tracks) {
      if (!byId.has(track.releaseId)) byId.set(track.releaseId, { id: track.releaseId, title: track.albumTitle ?? '' })
    }
    return [...byId.values()]
  }, [releases, tracks])
  const reviewRecords = useMemo(() => reviewProjection ?? enrichmentAlbums.map(album => ({
    releaseId: album.releaseId, field: 'album', status: album.status, reason: null,
  })), [reviewProjection, enrichmentAlbums])
  const index = useMemo(() => {
    const text = new Map<string, string>(),
      folders = new Map<string, string>()
    if (albumFirst) {
      for (const r of releases) text.set(r.id, [r.title, r.artistCredit, r.composerName].join(' '))
      for (const t of tracks) {
        text.set(
          t.releaseId,
          [text.get(t.releaseId), t.albumTitle, t.title, t.artistCredit, t.albumArtist, t.composerName].join(' '),
        )
        if (t.filePath) folders.set(t.releaseId, t.filePath.replace(/[\\/][^\\/]+$/, ''))
      }
    }
    const compilations = new Set(releases.filter((r) => r.isCompilation).map((r) => r.id))
    return { text, folders, compilations, paths: [...new Set(folders.values())].sort() }
  }, [albumFirst, releases, tracks])
  const queue = useMemo(
    () =>
      selectCurateQueue(
        albumType || folder || providerFilter
          ? albums.filter(
              (a) =>
                (!albumType || index.compilations.has(a.id) === (albumType === 'compilation')) &&
                (!folder || index.folders.get(a.id) === folder) &&
                (!providerFilter ||
                  enrichmentByRelease.get(stripCoreReleasePrefix(a.id))?.provider === providerFilter),
            )
          : albums,
        problemSummary,
        filter,
        reviewRecords,
        dispositions,
        search,
        index.text,
        allAlbums,
        matchAll,
      ),
    [
      albums,
      problemSummary,
      filter,
      reviewRecords,
      dispositions,
      search,
      index,
      albumType,
      folder,
      allAlbums,
      providerFilter,
      enrichmentByRelease,
      matchAll,
    ],
  )
  const filteredAlbums = queue.albums
  const hasActiveFilters = Boolean(filter.priorities.length || filter.categories.length || filter.selectedAlbumIdFilter || dispositions.length || search)
  const changeFilter = (next: CurateFilterState) => {
    directSelection.current = null
    setFilter(next)
    setQueueFinished(false)
    setSkippedIds(new Set())
    const addedCategoryOrAlbum =
      next.categories.some(category => !filter.categories.includes(category)) ||
      (next.selectedAlbumIdFilter && next.selectedAlbumIdFilter !== filter.selectedAlbumIdFilter)
    if (showFilters && addedCategoryOrAlbum) {
      setShowFilters(false)
      filterToggleRef.current?.focus()
    }
  }
  const updateDismissals = (dismissals: DismissedProblemsMap) => {
    setDismissedProblems(dismissals)
    onDismissedProblemsChange?.(dismissals)
  }
  const [isRulesModalOpen, setIsRulesModalOpen] = useState(false)
  const [selectedAlbumId, setSelectedAlbumId] = useState<string | null>(initialSelectedAlbumId || initialQueueState.selectedAlbumId)
  useEffect(() => {
    if (hydratedScope === scopeKey) return
    const saved = loadQueueState(scopeKey)
    directSelection.current = saved.selectedAlbumId
    setFilter(saved.filter)
    setDispositions(saved.dispositions)
    setSearch(saved.search)
    setSelectedAlbumId(saved.selectedAlbumId)
    setProviderFilter(saved.provider??'')
    setFolder(saved.folder??'')
    setMatchAll(saved.matchAll??false)
    setAllAlbums(saved.allAlbums??false)
    setAlbumType(saved.albumType??'')
    setSavedFilter(loadQueueState(scopeKey+'.saved'))
    setLaterOnly(false);setSkippedIds(new Set());setLastUndoableDecision(null)
    if(albumFirst)setPage("home")
    setLastEdit(null)
    setHydratedScope(scopeKey)
  }, [scopeKey, hydratedScope,albumFirst])
  useEffect(() => {
    if (scopeKey !== hydratedScope) return
    saveQueueState(scopeKey, { filter, dispositions, search, selectedAlbumId, folder, provider:providerFilter, matchAll, allAlbums, albumType })
  }, [scopeKey, hydratedScope, filter, dispositions, search, selectedAlbumId,folder,providerFilter,matchAll,allAlbums,albumType])
  const [learnedRules, setLearnedRules] = useState<LearnedRule[]>(() => behavioralLearningService.getLearnedRules())
  const [conventions, setConventions] = useState<SemanticConventions>(() => behavioralLearningService.getConventions())
  const [dismissedPrompts, setDismissedPrompts] = useState<Set<string>>(new Set())


  // Steer Providers & AI Grounding State
  const [isReQueryOpen, setIsReQueryOpen] = useState(true)
  const [steerAlbum, setSteerAlbum] = useState('')
  const [steerArtist, setSteerArtist] = useState('')
  const [steerYear, setSteerYear] = useState('')
  const [steerGroundingUrl, setSteerGroundingUrl] = useState('')
  const prefilledWikiAlbumRef = useRef<string | null>(null)

  // Inline editing state
  const [editingFieldKey, setEditingFieldKey] = useState<string | null>(null)
  const [editInputValue, setEditInputValue] = useState<string>('')
  const [editingTrack, setEditingTrack] = useState<{ trackId: string; field: 'title' | 'artists' } | null>(null)
  const [trackEditValue, setTrackEditValue] = useState<string>('')

  // Commit progress state
  const [isBatchCommitting, setIsBatchCommitting] = useState(false)
  const [commitProgress, setCommitProgress] = useState<{ current: number; total: number } | null>(null)
  const [commitPreviewError, setCommitPreviewError] = useState<string | null>(null)
  const batchAbort = useRef<AbortController | null>(null)
  useEffect(() => {
    if (isPlaying) batchAbort.current?.abort()
  }, [isPlaying])
  useEffect(() => () => batchAbort.current?.abort(), [])

  // Compilation Provenance State & Abort Controller
  const [editingProvenanceTrackId, setEditingProvenanceTrackId] = useState<string | null>(null)
  const [provenanceEditFilm, setProvenanceEditFilm] = useState('')
  const [provenanceEditYear, setProvenanceEditYear] = useState('')

  // 3. Build Rich Album Work Items
  const [albumItems, setAlbumItems] = useState<Map<string, AlbumWorkItem>>(new Map())
  const railAlbums = useMemo(
    () => filteredAlbums.flatMap(({ id }) => albumItems.get(id) ?? []),
    [filteredAlbums, albumItems],
  )
  const filteredTrackCount = queue.affectedTrackCount
  const queueRowsById = useMemo(() => new Map(queue.rows.map(row => [row.album.id, row])), [queue.rows])
  const previousDraftItems = useRef(albumItems)
  const loadedDrafts = useRef(new Map<string, {
    serialized: string
    draft: CurateDraft
    restored: boolean
    pending?: Promise<void>
    saved: boolean
  }>())
  const [draftLoad, setDraftLoad] = useState<{ id: string; failed: boolean } | null>(null)
  const [draftLoadAttempt, setDraftLoadAttempt] = useState(0)
  const [draftSaveError, setDraftSaveError] = useState<string | null>(null)
  const [savedAppleEvidence, setSavedAppleEvidence] = useState<{ albumId: string; title?: string; artist?: string; composer?: string; year?: number; genre?: string; artworkUrl?: string; trackCount?: number; releaseId?: string; rejectionReason?: string; trackRows: ReturnType<typeof restoreAppleTrackCandidates> } | null>(null)
  const initialSteering = useRef<{ albumId: string; title: string; artist: string; year: string }>(undefined)
  const [stagingAlbumId, setStagingAlbumId] = useState<string | null>(null)
  const [lastUndoableDecision, setLastUndoableDecision] = useState<{
    releaseId: string
    decisionId: string
    revision: string
    title: string
  } | null>(null)
  const [undoingDecision, setUndoingDecision] = useState(false)
  const [queuingAlbumId, setQueuingAlbumId] = useState<string | null>(null)
  const [queuingProgress, setQueuingProgress] = useState<{ current: number; total: number } | null>(null)
  const recentSelfMutationIdsRef = useRef<Set<string>>(new Set())
  const lastAppliedAnchorKeyRef = useRef<string | null>(null)
  const previewRawBaselinesRef = useRef<Map<string, EngineRawBaseline>>(new Map())

  const markSelfMutatedAlbum = useCallback((albumId: string) => {
    recentSelfMutationIdsRef.current.add(albumId)
    setTimeout(() => {
      recentSelfMutationIdsRef.current.delete(albumId)
    }, 15000)
  }, [])

  // Initialize and populate album items - PRESERVES user edits across library refreshes
  useEffect(() => {
    const tracksByRelease = new Map<string, Track[]>()
    for (const track of rawTracks) {
      const releaseTracks = tracksByRelease.get(track.releaseId)
      if (releaseTracks) releaseTracks.push(track)
      else tracksByRelease.set(track.releaseId, [track])
    }
    setAlbumItems((prev) => {
      const next = new Map(prev)

      const releasesById = new Map(rawReleases.map(release => [release.id, release]))
      const cachedDetail = cachedEnrichmentDetailRef.current
      for (const albumId of new Set([...releasesById.keys(), ...tracksByRelease.keys()])) {
        const rawRel = releasesById.get(albumId)
        const rawAlbTracks = (tracksByRelease.get(albumId) ?? []).sort((a, b) => (a.trackNumber || 0) - (b.trackNumber || 0))
        const existing = next.get(albumId)
        if (existing && existing.rawRelease === rawRel && existing.rawTracks.length === rawAlbTracks.length &&
            existing.rawTracks.every((track, index) => track === rawAlbTracks[index])) continue
        const matchingDetail =
          cachedDetail && stripCoreReleasePrefix(cachedDetail.releaseId) === stripCoreReleasePrefix(albumId)
            ? cachedDetail
            : null
        const { release: rel, tracks: albTracks } = matchingDetail
          ? anchorRawReleaseAndTracks(rawRel, rawAlbTracks, matchingDetail)
          : { release: rawRel, tracks: rawAlbTracks }

        const rawTitle = rel?.title || albTracks[0]?.albumTitle || ''
        const rawComposer = rel?.composerName || albTracks.find(track => track.composerName)?.composerName || ''
        const rawArtist = albTracks.find(track => track.albumArtist)?.albumArtist || rel?.artistCredit || ''
        const rawYear = rel?.releaseYear || albTracks[0]?.canonicalReleaseYear
        const rawArt = rel?.coverArtUrl || rel?.artwork?.frontCoverUrl || ''
        const rawGenre = rel?.genreTags?.[0] || albTracks[0]?.genre || ''

        // Track candidate states
        const trackStates: TrackCandidateState[] = albTracks.map((t) => ({
          trackId: t.id,
          trackNumber: t.trackNumber || 0,
          localTitle: t.title,
          localArtists: t.artistCredit || '',
          localDuration: t.duration,
          matchedTitle: t.title,
          matchedArtists: t.artistCredit || '',
          originalAlbum: t.originalAlbum || '',
          originalYear: t.originalYear,
          provenanceSource: t.originalAlbum ? ('local_fallback' as any) : undefined,
          confidence: 0.90,
          source: 'local_fallback',
          requiresHumanReview: isMissingTrackArtist(t.artistCredit || ''),
          filePath: t.filePath,
          fileName: resolveDisplayFileName(t.fileName, t.filePath, t.id),
          format: t.format,
          bitDepth: t.bitDepth,
          sampleRate: t.sampleRate,
        }))

        const baseline: AlbumWorkItem = {
          id: albumId,
          folderName: rel?.folderPath || albTracks[0]?.folderPath || albTracks[0]?.folderName || '',
          currentTitle: rawTitle,
          confidenceScore: 0.9,
          decisionRevision: matchingDetail ? existing?.decisionRevision : undefined,
          sourceSignature: matchingDetail ? existing?.sourceSignature : undefined,
          rawRelease: rel,
          rawTracks: albTracks,
          albumTitle: {
            local: rawTitle,
            apple: undefined,
            musicbrainz: undefined,
            ai: undefined,
            selected: rawTitle,
            confidence: 0.9,
            source: 'local_fallback',
          },
          albumArtist: {
            local: rawArtist,
            apple: undefined,
            musicbrainz: undefined,
            ai: undefined,
            selected: rawArtist,
            confidence: rawArtist ? 0.9 : 0.3,
            source: 'local_fallback',
            requiresHumanReview: !rawArtist,
          },
          composer: {
            local: rawComposer,
            apple: undefined,
            musicbrainz: undefined,
            ai: undefined,
            selected: rawComposer,
            confidence: rawComposer ? 0.9 : 0.4,
            source: 'local_fallback',
          },
          year: {
            local: rawYear,
            apple: undefined,
            musicbrainz: undefined,
            ai: undefined,
            selected: rawYear,
            confidence: rawYear ? 0.9 : 0.4,
            source: 'local_fallback',
          },
          coverArt: {
            local: rawArt,
            apple: undefined,
            musicbrainz: undefined,
            ai: undefined,
            selected: rawArt,
            confidence: rawArt ? 0.9 : 0.3,
            source: 'local_fallback',
          },
          genre: {
            local: rawGenre,
            apple: undefined,
            musicbrainz: undefined,
            ai: undefined,
            selected: rawGenre,
            confidence: 0.85,
            source: 'local_fallback',
          },
          tracks: trackStates,
        }
        if (!existing) {
          next.set(albumId, baseline)
          continue
        }
        const draft = captureAlbumDraft(existing)
        const fresh = captureCurateBaseline(baseline)
        if (draft.baseline === fresh.baseline) {
          next.set(albumId, {
            ...existing,
            folderName: baseline.folderName,
            rawRelease: rel,
            rawTracks: albTracks,
          })
        } else if (draft.staged && recentSelfMutationIdsRef.current.has(albumId)) {
          next.set(albumId, {
            ...existing,
            folderName: baseline.folderName,
            rawRelease: rel,
            rawTracks: albTracks,
          })
        } else if (draft.staged || draft.tracks.some(track => track.selectedOverrides?.length) ||
          Object.values(draft.fields).some(field => field.userOverridden)) {
          next.set(albumId, restoreCurateDraft(baseline, migrateCurateDraft(draft, fresh)))
        } else {
          const preserveSelfMutatedCover =
            recentSelfMutationIdsRef.current.has(albumId) &&
            !baseline.coverArt.selected &&
            Boolean(existing.coverArt.selected)
          next.set(
            albumId,
            preserveSelfMutatedCover
              ? {
                  ...baseline,
                  coverArt: {
                    ...baseline.coverArt,
                    selected: existing.coverArt.selected,
                    source: existing.coverArt.source,
                  },
                }
              : baseline,
          )
        }
      }

      for (const id of next.keys()) {
        if (!releasesById.has(id) && !tracksByRelease.has(id)) next.delete(id)
      }
      return next
    })
  }, [rawReleases, rawTracks])

  const previousFiltered = useRef(filteredAlbums)
  const previousPrioritySettings = useRef(prioritySettings)
  const preserveSelectionOnRank = useRef(false)
  const directSelection = useRef(initialSelectedAlbumId)
  useEffect(() => {
    if (previousPrioritySettings.current !== prioritySettings) {
      previousPrioritySettings.current = prioritySettings
      preserveSelectionOnRank.current = true
      directSelection.current = selectedAlbumId
    }
  }, [prioritySettings, selectedAlbumId])
  useEffect(() => {
    directSelection.current = initialSelectedAlbumId
    if (initialSelectedAlbumId) {setSelectedAlbumId(initialSelectedAlbumId);if(albumFirst)setPage("album")}
  }, [initialSelectedAlbumId,albumFirst])
  useEffect(() => {
    if (scopeKey !== hydratedScope) return
    // Wait for the saved status facet before replacing its restored selection.
    if (engineClient && dispositions.length && reviewProjection === null && !reviewUnavailable) return
    const previous = previousFiltered.current
    previousFiltered.current = filteredAlbums
    const preserveSelection = preserveSelectionOnRank.current
    preserveSelectionOnRank.current = false
    setSelectedAlbumId(id => {
      // A queue refresh must never substitute another open review.
      if (page === 'album' && id) return id
      if (queueFinished) return null
      if (id && (preserveSelection || (directSelection.current === id && !previous.some(album => album.id === id)))) return id
      if (id && !previous.some(album => album.id === id) && !filteredAlbums.some(album => album.id === id)) {
        return filteredAlbums[0]?.id ?? null
      }
      return resolvePostCommitNavigation(previous, filteredAlbums, id)
    })
  }, [page, filteredAlbums, queueFinished, scopeKey, hydratedScope, engineClient, dispositions.length, reviewProjection, reviewUnavailable])
  const activeItem = selectedAlbumId && (page==='album'||page==='advanced') ? albumItems.get(selectedAlbumId) : undefined
  const activeItemId = activeItem?.id

  // Only the selected album needs a draft read. Resolve it before showing editable output.
  useEffect(() => {
    if (!activeItemId || !activeItem) return
    if (loadedDrafts.current.has(activeItemId)) {
      setDraftLoad({ id: activeItemId, failed: false })
      return
    }
    let cancelled = false
    Promise.resolve(loadUiCurateDraft(activeItemId, activeEngineId, activeLibraryId)).then(draft => {
      if (cancelled) return
      const initial = captureCurateDraft(activeItem)
      // Completed confirmations supersede their saved draft.
      const rows = new Map((commitRows ?? []).map(row => [row.trackId, row]))
      const completedDraft = draft && isReconciledCurateDraft(draft, rows, activeItem.rawTracks, activeItem.rawRelease)
      const restoredDraft = resolveAlbumSelectionDraftState(
        draft, captureCurateBaseline(activeItem), Boolean(completedDraft),
        Boolean(draft && matchesCurateConfirmation(draft, rows, false, activeItem.rawTracks, activeItem.rawRelease)),
      )
      const restored = restoredDraft ? restoreCurateDraft(activeItem, restoredDraft) : activeItem
      const snapshot = restoredDraft
        ? captureCurateDraft(restored)
        : initial
      if (restoredDraft) {
        setAlbumItems(prev => {
          const current = prev.get(activeItemId)
          if (!current) return prev
          return new Map(prev).set(activeItemId, restoreCurateDraft(current, restoredDraft))
        })
      }
      loadedDrafts.current.set(activeItemId, {
        serialized: JSON.stringify(snapshot),
        draft: { ...snapshot, revision: restoredDraft === draft ? draft?.revision : undefined },
        saved: true,
        restored: Boolean(restoredDraft),
      })
      if (restoredDraft?.staged) setStagedIds(previous => new Set(previous).add(activeItemId))
      setDraftLoad({ id: activeItemId, failed: false })
    }).catch(err => {
      if (cancelled) return
      console.warn('[UnifiedCurateCockpit] Draft load failed:', err)
      setDraftLoad({ id: activeItemId, failed: true })
    })
    return () => { cancelled = true }
  }, [activeItemId, draftLoadAttempt, commitRows, supersededCommitIds])

  const selectedAlbum = activeItem && draftLoad?.id === activeItem.id && !draftLoad.failed ? activeItem : null
  useEffect(() => {
    lastAppliedAnchorKeyRef.current = null
    setShowResolved(false)
    setCachedEnrichmentDetail(null)
  }, [selectedAlbum?.id])
  useEffect(() => {
    if (!selectedAlbum || !cachedEnrichmentDetail) return
    if (stripCoreReleasePrefix(cachedEnrichmentDetail.releaseId) !== stripCoreReleasePrefix(selectedAlbum.id)) {
      return
    }
    const anchorKey = JSON.stringify([
      selectedAlbum.id,
      cachedEnrichmentDetail.rawTitle,
      cachedEnrichmentDetail.rawAlbumArtist ?? cachedEnrichmentDetail.rawArtist,
      cachedEnrichmentDetail.rawComposer,
      cachedEnrichmentDetail.rawGenre,
      cachedEnrichmentDetail.rawYear,
      cachedEnrichmentDetail.decisionRevision,
      cachedEnrichmentDetail.artworkStatus,
      cachedEnrichmentDetail.artworkSource,
      cachedEnrichmentDetail.pendingArtworkUrl,
      cachedEnrichmentDetail.pendingArtworkAttempts,
      cachedEnrichmentDetail.overlays.map((o) => `${o.entityType}:${o.entityId}:${o.fieldName}:${o.valueText}`),
      cachedEnrichmentDetail.tracks.map((t) => `${t.trackId}:${t.title}:${t.artist}`),
    ])
    // A catalog refresh can rebuild the work item without changing the cached
    // evidence. Reattach its revision even when the evidence itself is unchanged.
    if (lastAppliedAnchorKeyRef.current === anchorKey &&
        selectedAlbum.decisionRevision === cachedEnrichmentDetail.decisionRevision &&
        selectedAlbum.sourceSignature === cachedEnrichmentDetail.sourceSignature) return
    lastAppliedAnchorKeyRef.current = anchorKey

    let updatedForSync: AlbumWorkItem | null = null
    setAlbumItems((prev) => {
      const current = prev.get(selectedAlbum.id)
      if (!current) return prev
      const anchored = applyEnrichmentDetailToAlbumItem(current, cachedEnrichmentDetail)
      updatedForSync = anchored
      return new Map(prev).set(selectedAlbum.id, anchored)
    })
    if (updatedForSync) {
      const state = loadedDrafts.current.get(selectedAlbum.id)
      if (state) {
        const syncedDraft = captureCurateDraft(updatedForSync)
        Object.assign(state, {
          draft: { ...syncedDraft, revision: state.draft.revision },
          serialized: JSON.stringify(syncedDraft),
        })
      }
    }
    const hasWritableTracks = selectedAlbum.tracks.some((t) => t.format !== 'DSD')
    if (hasWritableTracks && cachedEnrichmentDetail.overlays.some((o) => o.origin === 'user')) {
      setStagedIds((prev) => {
        if (prev.has(selectedAlbum.id)) return prev
        const next = new Set(prev)
        next.add(selectedAlbum.id)
        return next
      })
    }
  }, [selectedAlbum?.id, selectedAlbum?.decisionRevision, selectedAlbum?.sourceSignature, cachedEnrichmentDetail])
  const cachedProposal = useMemo(
    // Don't offer a provider selection before the display and save baseline agree.
    () => selectedAlbum && cachedEnrichmentDetail &&
      selectedAlbum.decisionRevision === cachedEnrichmentDetail.decisionRevision &&
      selectedAlbum.sourceSignature === cachedEnrichmentDetail.sourceSignature
        ? extractCachedEnrichmentProposal(selectedAlbum.id, cachedEnrichmentDetail) : null,
    [selectedAlbum?.id, selectedAlbum?.decisionRevision, selectedAlbum?.sourceSignature, cachedEnrichmentDetail],
  )
  const reviewScope=useMemo(()=>{
    const scope=new Map<string,Set<string>>()
    function add(id:string,field:string){
      const fields=scope.get(id)??new Set<string>()
      fields.add(field.replace(/^release_/,''))
      scope.set(id,fields)
    }
    if(selectedAlbum){
      for(const item of queueRowsById.get(selectedAlbum.id)?.evidence??[]){
        if(item.status==='needs_review'&&(item.field!=='album'||!cachedProposal||cachedProposal.reviewReleaseFields.includes('album')))add(item.trackId??'',item.field)
      }
      if(cachedProposal?.status==='needs_review'){
        cachedProposal.reviewReleaseFields.forEach(k=>add('',k))
        cachedProposal.tracksById.forEach((t,id)=>t.reviewFields.forEach(k=>add(id,k)))
      }
      if(!selectedAlbum.tracks.some(t=>scope.has(t.trackId))&&!Array.from(scope.get('')??[]).some(k=>['album','album_artist','year','composer','genre'].includes(k)))scope.clear()
    }
    return scope
  },[selectedAlbum,cachedProposal,queueRowsById])
  const focused=reviewScope.size>0&&!showResolved
  const showField=(key:string)=>!focused||reviewScope.get('')?.has(key)
  const isSelectedAlbumDsdOnly = Boolean(
    selectedAlbum &&
      selectedAlbum.tracks.length > 0 &&
      selectedAlbum.tracks.every((t) => t.format === 'DSD'),
  )
  const genreFilterPreview = useMemo(() => {
    if (!selectedAlbum) return null
    const current = releases.find(release => release.id === selectedAlbum.id)?.genreTags ?? []
    const selected = selectedAlbum.genre.selected
    const change = getCurateChange(selectedAlbum.genre.local, selected)
    function format(tags: string[]) {
      const labels = new Map(genreOptions([tags]).map(option => [option.id, option.label]))
      return genreIds(tags).map(id => {
        const label = labels.get(id) ?? id
        return id !== 'other' && genreParents(id).includes('other') ? 'Other / ' + label : label
      }).join(', ') || 'No genre'
    }
    return {
      current: format(current),
      pending: change && selected ? format([selected, ...current.slice(1)]) : undefined,
    }
  }, [releases, selectedAlbum])
  const selectedChanges = useMemo(() => {
    if (!selectedAlbum) return null
    const album = Object.fromEntries(albumReviewFields.map(key => [
      key, getCurateChange(selectedAlbum[key].local, selectedAlbum[key].selected),
    ])) as Record<typeof albumReviewFields[number], CurateValueChange | null>
    const baselineTracks = new Map(selectedAlbum.rawTracks.map(track => [track.id, track]))
    const tracks = new Map(selectedAlbum.tracks.map(track => {
      const local = baselineTracks.get(track.trackId)
      return [track.trackId, {
        title: getCurateChange(track.localTitle, track.matchedTitle),
        singers: getCurateChange(track.localArtists, track.matchedArtists),
        originalAlbum: getCurateChange(local?.originalAlbum, track.originalAlbum),
        originalYear: getCurateChange(local?.originalYear, track.originalYear),
      }] as const
    }))
    return {
      album, tracks,
      albumCount: Object.values(album).filter(Boolean).length,
      trackCount: Array.from(tracks.values()).filter(change => Object.values(change).some(Boolean)).length,
    }
  }, [selectedAlbum])
  const selectedTrackIds = new Set(selectedAlbum?.tracks.map(track => track.trackId))
  const selectedCommitRows = commitRows?.filter(row => selectedTrackIds.has(row.trackId) && !supersededCommitIds?.has(row.id)) ?? []
  const commitsByTrack = useMemo(() => new Map(commitRows?.filter(row => !supersededCommitIds?.has(row.id)).map(row => [row.trackId, row])), [commitRows, supersededCommitIds])
  const selectedDraft = selectedAlbum && captureAlbumDraft(selectedAlbum)
  const loadedSelection = selectedAlbum ? loadedDrafts.current.get(selectedAlbum.id) : undefined
  if (selectedDraft && loadedSelection?.serialized === JSON.stringify(selectedDraft)) {
    selectedDraft.revision = loadedSelection.draft.revision
  }
  const selectedCommitConfirmed = Boolean(selectedAlbum && selectedDraft && matchesCurateConfirmation(selectedDraft, commitsByTrack, false, selectedAlbum.rawTracks, selectedAlbum.rawRelease))
  const selectedCommitReconciled = Boolean(selectedAlbum && selectedDraft && isReconciledCurateDraft(selectedDraft, commitsByTrack, selectedAlbum.rawTracks, selectedAlbum.rawRelease))
  const selectedCommitStatuses = new Set(selectedCommitRows.map(row => row.status))
  const selectedCommitError = selectedCommitRows.find(row => row.status === 'failed' && row.errorMessage)?.errorMessage

  // Clear local draft & prevent false "Local metadata changed" banner once an album's Engine commit jobs verify
  useEffect(() => {
    if (!commitsByTrack.size) return
    const verifiedAlbumIds: string[] = []
    for (const [albumId, album] of albumItems.entries()) {
      const albumRows = album.tracks
        .map((t) => commitsByTrack.get(t.trackId))
        .filter((r): r is CurateCommitRow => Boolean(r))
      if (albumRows.length > 0 && albumRows.every((r) => r.status === 'completed')) {
        verifiedAlbumIds.push(albumId)
      }
    }
    if (!verifiedAlbumIds.length) return
    for (const albumId of verifiedAlbumIds) {
      deleteUiCurateDraft(albumId, activeEngineId, activeLibraryId)
      loadedDrafts.current.delete(albumId)
      markSelfMutatedAlbum(albumId)
    }
    setStagedIds((prev) => {
      const hasAny = verifiedAlbumIds.some((id) => prev.has(id))
      if (!hasAny) return prev
      const next = new Set(prev)
      for (const id of verifiedAlbumIds) next.delete(id)
      return next
    })
    setAlbumItems((prev) => {
      let changed = false
      const next = new Map(prev)
      for (const id of verifiedAlbumIds) {
        const cur = next.get(id)
        if (cur && cur.userOverridden) {
          next.set(id, { ...cur, userOverridden: false })
          changed = true
        }
      }
      return changed ? next : prev
    })
  }, [commitsByTrack, albumItems, activeEngineId, activeLibraryId, markSelfMutatedAlbum])

  const saveAlbumDraft = useCallback(async (album: AlbumWorkItem, requireRevision = false, renewRevision = false) => {
    const state = loadedDrafts.current.get(album.id)
    if (!state) throw new Error('The album draft has not loaded.')
    const draft = captureAlbumDraft(album)
    const serialized = JSON.stringify(draft)
    if (!renewRevision && state.serialized === serialized && (!requireRevision || state.draft.revision)) {
      const sameDraft = state.draft
      if (state.pending) {
        await state.pending
        return sameDraft
      }
      if (state.saved) return sameDraft
      draft.revision = sameDraft.revision
    }
    draft.revision ??= crypto.randomUUID()
    const prior = state.pending
    // Serialize writes per album. An older save cannot overwrite a newer edit.
    const write = (prior?.catch(() => undefined) ?? Promise.resolve())
      .then(() => {
        saveUiCurateDraft(album.id, draft, activeEngineId, activeLibraryId)
      })
    Object.assign(state, { draft, serialized, pending: write, saved: false })
    try {
      await write
      if (state.pending === write) {
        state.saved = true
        setDraftSaveError(current => current === album.id ? null : current)
      }
    } catch (err) {
      if (state.pending === write) setDraftSaveError(album.id)
      throw err
    } finally {
      if (state.pending === write) state.pending = undefined
    }
    return draft
  }, [activeEngineId, activeLibraryId])

  // Also save edits from a provider operation that finishes after the user selects another album.
  useEffect(() => {
    if(transportBusy)return
    const previous = previousDraftItems.current
    previousDraftItems.current = albumItems
    for (const id of loadedDrafts.current.keys()) {
      const album = albumItems.get(id)
      if (!album || album === previous.get(id)) continue
      void saveAlbumDraft(album).then(draft => {
        const state = loadedDrafts.current.get(album.id)
        if (state?.saved && state.draft === draft && draft.revision &&
            album.tracks.some(track => commitsByTrack.has(track.trackId))) onDraftSaved?.(draft)
      }).catch(err => console.warn('[UnifiedCurateCockpit] Draft save failed:', err))
    }
  }, [albumItems, saveAlbumDraft, commitsByTrack, onDraftSaved,transportBusy])

  // Curation Decision Trace Hook
  const {
    status: traceStatus,
    progressMessage: traceProgressMessage,
    currentPhase: traceCurrentPhase,
    trace: curationTrace,
    outcomeStatus: traceOutcomeStatus,
    isDrawerOpen: isTraceDrawerOpen,
    isResuming: isTraceResuming,
    executeFetch: executeTraceFetch,
    isRefreshing: isSteeringLoading,
    cancelRefresh,
    lastEvidenceId,
    toggleDrawer: toggleTraceDrawer,
    closeDrawer: closeTraceDrawer,
  } = useCurationTrace({
    albumId: selectedAlbum?.id,
  })

  // Evidence is independent of the editable draft. Restore the compact provider
  // identity even when a completed commit makes the old draft obsolete.
  useEffect(() => {
    const albumId = selectedAlbum?.id
    setSavedAppleEvidence(null)
    if (!albumId) return
    const runs = listUiCurationEvidence(albumId, activeEngineId, activeLibraryId)
    const current = runs.find(run => run.current)
    if (!current) return
    const run = getUiCurationEvidence(albumId, current.id, activeEngineId, activeLibraryId)
    const candidate = run?.attempts.find(attempt => attempt.provider === 'apple' && attempt.outcome === 'success')?.candidate
    const telemetry = run?.decision?.candidateTelemetry?.find(item => item.provider === 'apple')
    if (candidate && run) {
      setSavedAppleEvidence({
        ...candidate,
        albumId,
        releaseId: candidate.releaseId ?? telemetry?.releaseId,
        rejectionReason: telemetry?.rejectionReason,
        trackRows: restoreAppleTrackCandidates({ ...run, applicability: current.applicability }),
      })
    }
  }, [selectedAlbum?.id, lastEvidenceId, activeEngineId, activeLibraryId])

  useEffect(() => {
    if (selectedAlbum) {
      const title = selectedAlbum.albumTitle.selected || selectedAlbum.currentTitle || ''
      const artist = selectedAlbum.composer.selected || selectedAlbum.albumArtist.selected || ''
      const year = selectedAlbum.year.selected ? String(selectedAlbum.year.selected) : ''
      initialSteering.current = { albumId: selectedAlbum.id, title, artist, year }
      setSteerAlbum(title)
      setSteerArtist(artist)
      setSteerYear(year)
      setSteerGroundingUrl('')
      prefilledWikiAlbumRef.current = null
    }
  }, [selectedAlbum?.id])

  useEffect(() => {
    if (!selectedAlbum || !cachedEnrichmentDetail || (albumFirst&&!recommendationPaired)) return
    if (stripCoreReleasePrefix(cachedEnrichmentDetail.releaseId) !== stripCoreReleasePrefix(selectedAlbum.id)) return
    if (prefilledWikiAlbumRef.current === selectedAlbum.id) return
    const wikiUrl = cachedEnrichmentDetail.tracks
      ?.map((t) => t.wikimediaCredit?.sourceUrl ?? t.qwenCredit?.sourceUrl)
      .find((u): u is string => Boolean(u && /^https:\/\/en\.wikipedia\.org\/w\/index\.php\?oldid=\d+$/i.test(u)))
    if (wikiUrl) {
      prefilledWikiAlbumRef.current = selectedAlbum.id
      setSteerGroundingUrl((prev) => (prev.trim() ? prev : wikiUrl))
    }
  }, [selectedAlbum?.id, cachedEnrichmentDetail,albumFirst,recommendationPaired])

  const isCompilationAlbum = useMemo(() => {
    if (!selectedAlbum) return false
    const rel = selectedAlbum.rawRelease
    const g = (selectedAlbum.genre?.selected || '').toLowerCase()
    const t = (selectedAlbum.albumTitle?.selected || selectedAlbum.currentTitle || '').toLowerCase()
    return Boolean(
      rel?.isCompilation ||
      g.includes('compilation') ||
      /\b(hits\s+of|best\s+of|golden\s+hits|anthology|collection|classics)\b/i.test(t) ||
      selectedAlbum.rawTracks.some(trk => trk.isCompilation || /\(from\s+["'][^"']+["']\)/i.test(trk.title))
    )
  }, [selectedAlbum])

  const handleSelectFieldSource = (
    fieldKey: 'albumTitle' | 'albumArtist' | 'composer' | 'year' | 'coverArt' | 'genre',
    source: 'local' | 'apple' | 'musicbrainz' | 'ai',
    overrideVal?: any,
  ) => {
    if (!selectedAlbum) return
    const field = selectedAlbum[fieldKey] as MetadataFieldState<any>
    const val = overrideVal !== undefined ? overrideVal : field[source]
    if (val === undefined || val === '') return

    setAlbumItems((prev) => {
      const next = new Map(prev)
      const current = next.get(selectedAlbum.id)
      if (!current) return prev

      const updatedField: MetadataFieldState<any> = {
        ...field,
        selected: val,
        userOverridden: true,
        source: source === 'local' ? 'local_fallback' : 'single_provider_match',
        requiresHumanReview: false,
      }

      next.set(selectedAlbum.id, {
        ...current,
        [fieldKey]: updatedField,
      })
      return next
    })

    showToast(`Adopted ${source.toUpperCase()} for ${fieldKey}`)
  }

  // Save manual field edit
  const handleSaveManualField = (fieldKey: 'albumTitle' | 'albumArtist' | 'composer' | 'year' | 'coverArt' | 'genre') => {
    if (!selectedAlbum) return
    const trimmed = editInputValue.trim()
    if (!trimmed) return

    setAlbumItems((prev) => {
      const next = new Map(prev)
      const current = next.get(selectedAlbum.id)
      if (!current) return prev

      const field = current[fieldKey] as MetadataFieldState<any>
      const original = String(field.selected || '')

      const updatedField: MetadataFieldState<any> = {
        ...field,
        selected: fieldKey === 'year' ? parseInt(trimmed, 10) || undefined : trimmed,
        userOverridden: true,
        source: 'manual_override',
        requiresHumanReview: false,
      }

      // If user corrected an artist or composer spelling, teach behavioral learning engine!
      if ((fieldKey === 'albumArtist' || fieldKey === 'composer') && original && original !== trimmed) {
        const cat = fieldKey === 'albumArtist' ? 'artist' : 'composer'
        behavioralLearningService.teachRule(original, trimmed, cat)
        setLearnedRules(behavioralLearningService.getLearnedRules())
        showToast(`Learned convention: "${original}" ➔ "${trimmed}"`)
      }

      next.set(selectedAlbum.id, {
        ...current,
        [fieldKey]: updatedField,
      })
      return next
    })

    setEditingFieldKey(null)
  }

  // Select source for track title & vocalists
  const handleSelectTrack = (
    trackId: string,
    selection: { title?: string; artists?: string; source?: ConsensusFieldSource },
  ) => {
    if (!selectedAlbum) return
    setAlbumItems((prev) => {
      const next = new Map(prev)
      const current = next.get(selectedAlbum.id)
      if (!current) return prev

      const updatedTracks = current.tracks.map((t) =>
        t.trackId === trackId ? applyCurateTrackSelection(t, focused?{
          ...selection,title:reviewScope.get(trackId)?.has('track_title')?selection.title:undefined,
          artists:reviewScope.get(trackId)?.has('track_artist')?selection.artists:undefined,
        }:selection) : t,
      )

      next.set(selectedAlbum.id, { ...current, tracks: updatedTracks })
      return next
    })
  }

  // Save manual track edit
  const handleSaveManualTrack = (trackId: string, field: 'title' | 'artists') => {
    if (!selectedAlbum) return
    const trimmed = trackEditValue.trim()
    if (!trimmed) return

    setAlbumItems((prev) => {
      const next = new Map(prev)
      const current = next.get(selectedAlbum.id)
      if (!current) return prev

      const updatedTracks = current.tracks.map((t) => {
        if (t.trackId !== trackId) return t
        const orig = field === 'title' ? t.matchedTitle : t.matchedArtists
        if (field === 'artists' && orig && orig !== trimmed) {
          behavioralLearningService.teachRule(orig, trimmed, 'artist')
          setLearnedRules(behavioralLearningService.getLearnedRules())
        }
        return selectCurateTrackFields({
          ...t,
          [field === 'title' ? 'matchedTitle' : 'matchedArtists']: trimmed,
          userOverridden: true,
          source: 'manual_override' as ConsensusFieldSource,
          requiresHumanReview: false,
        }, field === 'title' ? 'matchedTitle' : 'matchedArtists')
      })

      next.set(selectedAlbum.id, { ...current, tracks: updatedTracks })
      return next
    })

    setEditingTrack(null)
    showToast(`Saved track ${field}`)
  }

  // Bulk adopt provider for all tracks
  const handleAdoptAllTracks = (source: 'apple' | 'musicbrainz' | 'ai' | 'local') => {
    if (!selectedAlbum) return
    setAlbumItems((prev) => {
      const next = new Map(prev)
      const current = next.get(selectedAlbum.id)
      if (!current) return prev

      const updatedTracks = current.tracks.map((t) => {
        const cachedTrack = cachedProposal?.tracksById.get(t.trackId)
        const cachedArtistForSource =
          (source === 'apple' || source === 'musicbrainz') && cachedProposal?.provider === source
            ? (cachedTrack?.proposedArtist ?? cachedTrack?.artist)
            : undefined
        const val = source === 'apple' ? (t.appleArtists ?? cachedArtistForSource)
          : source === 'musicbrainz' ? (t.mbArtists ?? cachedArtistForSource)
          : source === 'ai' ? t.aiArtists
          : t.localArtists
        if (val === undefined) return t

        return selectCurateTrackFields({
          ...t,
          matchedArtists: val || t.localArtists,
          source: (source === 'local' ? 'local_fallback' : (source === 'ai' ? 'ai_synthesized' : 'single_provider_match')) as ConsensusFieldSource,
          requiresHumanReview: false,
        }, 'matchedArtists')
      })

      next.set(selectedAlbum.id, { ...current, tracks: updatedTracks })
      return next
    })
    showToast(`Adopted ${source.toUpperCase()} for all tracks`)
  }

  const searchTimer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined)
  useEffect(() => {
    if (transportBusy && isSteeringLoading) cancelRefresh()
    return () => clearTimeout(searchTimer.current)
  }, [
    transportBusy,
    isSteeringLoading,
    cancelRefresh,
    selectedAlbum?.id,
    scopeKey,
    page,
    steerAlbum,
    steerArtist,
    steerYear,
    steerGroundingUrl,
  ])

  // Only an explicit request starts a lookup. Cancel stale submissions before they reach the network.
  function submitProviderSearch(event?: React.FormEvent) {
    event?.preventDefault()
    if (transportBusy || isSteeringLoading || !selectedAlbum) return
    const form = event?.currentTarget
    clearTimeout(searchTimer.current)
    searchTimer.current = setTimeout(() => {
      if (!form || form.isConnected) void handleFetchAndAnchor()
    }, 300)
  }
  // Steer Providers & Ground AI handler
  const handleFetchAndAnchor = async () => {
    if (transportBusy || !selectedAlbum || !selectedAlbum.rawRelease || isSteeringLoading) return

    showToast(`Searching providers for "${steerAlbum || selectedAlbum.currentTitle}"...`)

    try {
      let aiMasterResult: any = undefined
      let directAppleCandidate: ProviderResult | null = null
      const effective = projectCurateCommits(selectedAlbum.rawTracks, [selectedAlbum.rawRelease], selectedCommitRows)
      const localRelease = effective.releases[0]
      const consensus = await executeTraceFetch(selectedAlbum.id, {
        trigger: 'user_refresh', context: curateMatchingContext(localRelease, effective.tracks),
        confirmedCommitIds: Object.fromEntries(effective.tracks.map(track => [
          track.id, commitRows?.find(row => row.trackId === track.id)?.id ?? null,
        ])),
      }, async (signal, onProgress, record) => {
      let directWikiMaster: any = null
      const useWikipedia = steerGroundingUrl.includes('wikipedia.org')
      const useAi = !useWikipedia && Boolean(steerGroundingUrl.trim() || steerAlbum.trim())

      // 1. If user supplied a Wikipedia URL, resolve directly and deterministically (zero quota)
      if (useWikipedia) {
        directWikiMaster = await resolveDirectWikipediaCandidate(steerGroundingUrl, signal)
        signal.throwIfAborted()
        if (directWikiMaster) {
          aiMasterResult = {
            releaseTitle: directWikiMaster.releaseTitle,
            artistCredit: directWikiMaster.artistCredit,
            composer: directWikiMaster.composer,
            releaseYear: directWikiMaster.releaseYear || (Number(steerYear) || undefined),
            genre: directWikiMaster.genre || `${detectedLanguage} Film Soundtrack`,
            tracks: directWikiMaster.tracks,
          }
        }
      }

      // 2. If user supplied a grounding URL or custom search, call compilationCanonicalizerService if not already resolved
      let sourceCandidates: CurateSourceCandidate[] = []
      if (useAi) {
        try {
          const canonicalRes = await compilationCanonicalizerService.resolveCompilationSoundtracks(
            localRelease,
            effective.tracks,
            releases,
            {
              selectedAlbumSignal: signal,
              recordAttempt: record,
              referenceUrl: steerGroundingUrl.trim() || undefined,
              userSearchQuery: {
                albumTitle: steerAlbum.trim() || undefined,
                artistCredit: steerArtist.trim() || undefined,
                year: Number(steerYear) || undefined,
              },
            }
          )

          if (canonicalRes && canonicalRes.success && canonicalRes.tracks && canonicalRes.tracks.length > 0) {
            sourceCandidates = canonicalRes.tracks.flatMap(track => track.trackId && track.proposedOriginalAlbum ? [{
              localTrackId: track.trackId, title: track.proposedOriginalAlbum, year: track.proposedOriginalYear,
            }] : [])
            const firstProp = canonicalRes.tracks[0]
            const cleanRawTitle = cleanConsensusTitle(localRelease.title)
            const fallbackAlbumTitle = steerAlbum.trim() || cleanRawTitle
            const fallbackComposer = steerArtist.trim() || localRelease.composerName || localRelease.artistCredit || ''

            aiMasterResult = {
              releaseTitle: isCompilationAlbum
                ? fallbackAlbumTitle
                : (firstProp?.proposedOriginalAlbum || fallbackAlbumTitle),
              artistCredit: (firstProp as any)?.composer || (firstProp as any)?.proposedComposer || fallbackComposer,
              composer: (firstProp as any)?.composer || (firstProp as any)?.proposedComposer || fallbackComposer,
              releaseYear: (firstProp as any)?.proposedOriginalYear || (firstProp as any)?.proposedYear || (Number(steerYear) || localRelease.releaseYear),
              genre: `${detectedLanguage} Film Soundtrack`,
              tracks: canonicalRes.tracks.map((pt, idx) => ({
                trackNumber: pt.trackNumber || idx + 1,
                trackName: pt.title || (pt as any).proposedTitle || `Track ${idx + 1}`,
                artistName: (pt as any).primaryVocalists || (pt as any).proposedSingers,
              })),
            }
          }
        } catch (aiErr) {
          console.warn('[UnifiedCurateCockpit] AI Grounding note:', aiErr)
        }
      }

      // 3. If user gave an Apple Music URL, directly resolve the authentic Apple Music album & tracklist
      signal.throwIfAborted()
      const linkedAppleId = /^https:\/\/(?:music|itunes)\.apple\.com\//i.test(steerGroundingUrl.trim())
        ? steerGroundingUrl.match(/(?:album\/[^/]+\/|album\/|id=?)(\d{8,12})/)?.[1]
        : undefined
      const initial = initialSteering.current
      const savedAppleId = !steerGroundingUrl.trim() && initial?.albumId === selectedAlbum.id &&
        initial.title === steerAlbum && initial.artist === steerArtist && initial.year === steerYear &&
        savedAppleEvidence?.albumId === selectedAlbum.id && !savedAppleEvidence.rejectionReason &&
        /^\d+$/.test(savedAppleEvidence.releaseId ?? '') ? savedAppleEvidence.releaseId : undefined
      const appleId = linkedAppleId ?? savedAppleId
      if (appleId) {
        onProgress({ phase: 'querying_apple', message: 'Fetching the Apple release and tracklist…', elapsedMs: 0 })
        try {
          directAppleCandidate = await federatedResolversService.fetchItunesAlbumCandidate({
            sanitizedTitle: localRelease.title,
            sanitizedArtist: localRelease.artistCredit || '',
            trackCount: selectedAlbum.rawTracks.length,
          }, record, signal, 1, { appleReleaseId: appleId })
        } catch (appleErr) {
          signal.throwIfAborted()
          if (linkedAppleId && !aiMasterResult) throw appleErr
        }
        signal.throwIfAborted()
        if (linkedAppleId && !directAppleCandidate && !aiMasterResult) {
          throw new Error('Apple could not find the linked release.')
        }
      }

      // 3. Build steered release for federated provider resolution
      const steeredRelease: Release = {
        ...localRelease,
        title: directAppleCandidate?.releaseTitle || aiMasterResult?.releaseTitle || steerAlbum.trim() || localRelease.title,
        artistCredit: directAppleCandidate?.artistCredit || aiMasterResult?.artistCredit || steerArtist.trim() || localRelease.artistCredit,
        composerName: directAppleCandidate?.composer || aiMasterResult?.composer || steerArtist.trim() || localRelease.composerName,
        releaseYear: directAppleCandidate?.releaseYear || aiMasterResult?.releaseYear || Number(steerYear) || localRelease.releaseYear,
      }

        signal.throwIfAborted()
        const res = await federatedResolversService.resolve2of3ReleaseConsensus(
          steeredRelease,
          effective.tracks,
          false,
          aiMasterResult,
          directAppleCandidate,
          onProgress,
          signal,
          record,
          directAppleCandidate ? 0 : CURATE_REFRESH_PROVIDER_BUDGET / 2,
          CURATE_REFRESH_PROVIDER_BUDGET / 2 - Number(useWikipedia || useAi),
          true,
        )
        return { trace: res.decisionTrace, result: res, trackDecisions: captureTrackDecisions(res),
          identityMappings: res.identityMappings, sourceCandidates: sourceCandidates.length ? sourceCandidates : sourceCandidatesFromGrouping(res) }
      })

      if (!consensus) return

      // 3. Update album state with fresh candidates and grounded results
      setAlbumItems((prev) => {
        const next = new Map(prev)
        const current = next.get(selectedAlbum.id)
        if (!current) return prev

        const updated: AlbumWorkItem = {
          ...current,
          confidenceScore: consensus.confidenceScore || current.confidenceScore,
          offsetApplied: consensus.sequenceOffsetResult?.isConfidentOffset
            ? consensus.sequenceOffsetResult.detectedOffset
            : current.offsetApplied,
          albumTitle: {
            ...current.albumTitle,
            ...(consensus.albumFieldStates?.albumTitle || {}),
            ai: aiMasterResult?.releaseTitle || consensus.albumFieldStates?.albumTitle?.ai || current.albumTitle.ai,
            selected: consensus.albumFieldStates?.albumTitle?.selected ?? current.albumTitle.selected,
          },
          albumArtist: {
            ...current.albumArtist,
            ...(consensus.albumFieldStates?.albumArtist || {}),
            ai: aiMasterResult?.artistCredit || consensus.albumFieldStates?.albumArtist?.ai || current.albumArtist.ai,
            selected: consensus.albumFieldStates?.albumArtist?.selected ?? current.albumArtist.selected,
          },
          composer: {
            ...current.composer,
            ...(consensus.albumFieldStates?.composer || {}),
            ai: aiMasterResult?.composer || consensus.albumFieldStates?.composer?.ai || current.composer.ai,
            selected: consensus.albumFieldStates?.composer?.selected ?? current.composer.selected,
          },
          year: {
            ...current.year,
            ...(consensus.albumFieldStates?.releaseYear || {}),
            ai: aiMasterResult?.releaseYear || consensus.albumFieldStates?.releaseYear?.ai || current.year.ai,
            selected: consensus.albumFieldStates?.releaseYear
              ? consensus.albumFieldStates.releaseYear.selected : current.year.selected,
          },
          genre: {
            ...current.genre,
            ...(consensus.albumFieldStates?.genre || {}),
            ai: aiMasterResult?.genre || consensus.albumFieldStates?.genre?.ai || current.genre.ai,
            selected: consensus.albumFieldStates?.genre?.selected ?? current.genre.selected,
          },
          coverArt: directAppleCandidate?.coverArtUrl ? {
            ...current.coverArt,
            apple: directAppleCandidate.coverArtUrl,
            selected: consensus.albumFieldStates?.coverArt?.selected || directAppleCandidate.coverArtUrl,
          } : (consensus.albumFieldStates?.coverArt ? {
            ...current.coverArt,
            apple: consensus.albumFieldStates.coverArt.apple || current.coverArt.apple,
            musicbrainz: consensus.albumFieldStates.coverArt.musicbrainz || current.coverArt.musicbrainz,
            ai: aiMasterResult?.coverArtUrl || consensus.albumFieldStates.coverArt.ai || current.coverArt.ai,
            selected: consensus.albumFieldStates.coverArt.selected,
          } : current.coverArt),
          tracks: mergeConsensusTrackStates(consensus.trackStates, current.tracks, current.rawTracks),
        }

        const proposal = mergeCurateProposal(current, updated)
        next.set(selectedAlbum.id, {
          ...restoreCurateDraft(proposal, captureCurateDraft(current)),
          proposal: captureCurateDraft(proposal),
        })
        return next
      })

      showToast(`✓ Grounded providers with "${steerAlbum || steerGroundingUrl}"!`)
    } catch (err) {
      console.error('[UnifiedCurateCockpit] Fetch & Anchor error:', err)
      showToast('⚠️ Failed to re-query providers. Check search inputs.')
    }
  }

  const applyProposalIntoSelected = useCallback((proposal: CachedEnrichmentProposal) => {
    if (!selectedAlbum) return
    setAlbumItems((prev) => {
      const next = new Map(prev)
      const current = next.get(selectedAlbum.id)
      if (!current) return prev
      next.set(selectedAlbum.id, {
        ...current,
        albumTitle: proposal.albumTitle
          ? { ...current.albumTitle, selected: proposal.albumTitle, userOverridden: true, requiresHumanReview: false, source: 'single_provider_match' }
          : current.albumTitle,
        albumArtist: proposal.albumArtist
          ? { ...current.albumArtist, selected: proposal.albumArtist, userOverridden: true, requiresHumanReview: false, source: 'single_provider_match' }
          : current.albumArtist,
        composer: proposal.composer
          ? { ...current.composer, selected: proposal.composer, userOverridden: true, requiresHumanReview: false, source: 'single_provider_match' }
          : current.composer,
        year: proposal.year
          ? { ...current.year, selected: proposal.year, userOverridden: true, requiresHumanReview: false, source: 'single_provider_match' }
          : current.year,
        genre: proposal.genre
          ? { ...current.genre, selected: proposal.genre, userOverridden: true, requiresHumanReview: false, source: 'single_provider_match' }
          : current.genre,
        coverArt: proposal.coverArtUrl
          ? { ...current.coverArt, selected: proposal.coverArtUrl, userOverridden: true, requiresHumanReview: false, source: 'single_provider_match' }
          : current.coverArt,
        tracks: current.tracks.map((trk) => applyProposalToTrack(trk, proposal.tracksById.get(trk.trackId))),
      })
      return next
    })
    showToast(`Loaded ${formatProviderDisplayName(proposal.provider)} suggestions — review and click Stage & Next or Commit Album.`)
  }, [selectedAlbum, showToast])

  const acceptSuggestions = (overwriteProviderChoices?: boolean) => {
    if(focused){ showToast('Show all fields before applying album-wide suggestions.'); return }
    if (!selectedAlbum) return
    const shouldOverwrite = overwriteProviderChoices === true
    const apple = savedAppleEvidence?.albumId === selectedAlbum.id && !savedAppleEvidence.rejectionReason ? savedAppleEvidence : undefined
    const cached = cachedProposal
    const learned = behavioralLearningService.applySoundtrackConventions({
      composer: selectedAlbum.composer.selected,
      albumArtist: selectedAlbum.albumArtist.selected,
      genre: selectedAlbum.genre.selected,
      language: detectedLanguage,
    })
    const candidates = {
      albumTitle: apple?.title ?? cached?.albumTitle,
      albumArtist: apple?.artist ?? cached?.albumArtist ?? behavioralLearningService.applyLearnedRules(learned.albumArtist || selectedAlbum.albumArtist.selected, 'artist').value,
      composer: apple?.composer ?? cached?.composer ?? behavioralLearningService.applyLearnedRules(selectedAlbum.composer.selected, 'composer').value,
      year: apple?.year ?? cached?.year,
      genre: apple?.genre ?? cached?.genre ?? learned.genre,
      coverArt: apple?.artworkUrl ?? cached?.coverArtUrl,
    }
    const current = selectedAlbum
    const currentDraft = captureAlbumDraft(current)
    const trackSuggestions = new Map(current.proposal?.tracks.map(track => [track.trackId, track]))
    for (const track of currentDraft.tracks) {
      const saved = apple?.trackRows.get(track.trackId)
      const cachedTrack = cached?.tracksById.get(track.trackId)
      if (!trackSuggestions.has(track.trackId)) {
        if (saved && !saved.conflicted) {
          trackSuggestions.set(track.trackId, {
            ...track,
            matchedTitle: saved.title || track.matchedTitle,
            matchedArtists: saved.artist || track.matchedArtists,
          })
        } else if (cachedTrack) {
          const isReleaseInferred =
            (cachedTrack.provenance ?? cachedTrack.creditProvenance)?.toLowerCase() === 'release_inferred'
          trackSuggestions.set(track.trackId, {
            ...track,
            matchedTitle: cachedTrack.proposedTitle || cachedTrack.title || track.matchedTitle,
            matchedArtists: isReleaseInferred
              ? track.matchedArtists
              : (cachedTrack.proposedArtist || cachedTrack.artist || track.matchedArtists),
          })
        }
      }
    }
    const proposal = { ...currentDraft, ...current.proposal, tracks: [...trackSuggestions.values()] }
    const draft = applyAcceptedSuggestionsToDraft(currentDraft, proposal, candidates, {
      overwriteProviderChoices: shouldOverwrite,
      localValues: {
        albumTitle: current.albumTitle.local,
        albumArtist: current.albumArtist.local,
        composer: current.composer.local,
        year: current.year.local,
        genre: current.genre.local,
        coverArt: current.coverArt.local,
      },
    })
    const after = restoreCurateDraft(current, draft)
    if (shouldOverwrite) {
      setLastEdit({ before: current, after })
    }
    setAlbumItems(previous =>
      previous.get(current.id) === current ? new Map(previous).set(current.id, after) : previous,
    )
  }

  // Dynamically detect album language based on tags, file path, and title
  const detectedLanguage = useMemo(() => {
    if (!selectedAlbum) return 'Hindi'
    return detectLanguage({
      title: selectedAlbum.albumTitle?.selected || selectedAlbum.currentTitle,
      artistCredit: selectedAlbum.albumArtist?.selected,
      composerName: selectedAlbum.composer?.selected,
      genreTags: selectedAlbum.genre?.selected
        ? [selectedAlbum.genre.selected]
        : (selectedAlbum.genre?.local ? [selectedAlbum.genre.local] : (selectedAlbum.rawRelease?.genreTags || [])),
      filePath:
        selectedAlbum.rawRelease?.folderPath ||
        selectedAlbum.rawTracks?.[0]?.folderPath ||
        selectedAlbum.rawTracks?.[0]?.filePath,
    }) || 'Hindi'
  }, [selectedAlbum])

  // Manual edit handler for track provenance
  const handleSaveProvenance = useCallback((trackId: string) => {
    setAlbumItems(prev => {
      const next = new Map(prev)
      if (!selectedAlbum) return prev
      const cur = next.get(selectedAlbum.id)
      if (!cur) return prev
      const updatedTracks = cur.tracks.map(t => {
        if (t.trackId === trackId) {
          return selectCurateTrackFields({
            ...t,
            originalAlbum: provenanceEditFilm.trim(),
            originalYear: provenanceEditYear.trim() ? parseInt(provenanceEditYear.trim(), 10) : undefined,
            provenanceSource: 'user_override' as any,
            userOverridden: true,
          }, 'originalAlbum', 'originalYear')
        }
        return t
      })
      next.set(selectedAlbum.id, { ...cur, tracks: updatedTracks })
      return next
    })
    setEditingProvenanceTrackId(null)
  }, [selectedAlbum, provenanceEditFilm, provenanceEditYear])

  // Stage Album: saves Selected Output directly into Cadence Engine Cache (live in Listen; files untouched),
  // keeps writable PCM albums queued for Commit All (N), and advances to the next album.
  const handleStage = useCallback(async (preview?: ReturnType<typeof albumChoices>) => {
    if (!selectedAlbum || stagingAlbumId || queuingAlbumId || selectedCommitReconciled || batchAbort.current) return
    if (transportBusy && engineClient && !cachedEnrichmentDetail) {
      showToast('Stop playback to load album evidence before saving.')
      return
    }

    setStagingAlbumId(selectedAlbum.id)
    let anchoredAlbum = selectedAlbum
    const isDsdOnly = selectedAlbum.tracks.length > 0 && selectedAlbum.tracks.every(t => t.format === 'DSD')
    try {
      if (engineClient) {
        let activeDetail = cachedEnrichmentDetail
        if (!activeDetail) {
          activeDetail = await engineClient.getEnrichmentAlbumDetail(selectedAlbum.id)
          if (activeDetail && stripCoreReleasePrefix(activeDetail.releaseId) === stripCoreReleasePrefix(selectedAlbum.id)) {
            setCachedEnrichmentDetail(activeDetail)
          }
        }
        const overlayPayload = buildSaveOverlayPayload(selectedAlbum)
        if (preview) {
          const fields: Record<string, string> = { albumTitle: 'album', albumArtist: 'album_artist', title: 'track_title', artists: 'track_artist' }
          const displayed = preview.filter(row => row.explicit && row.key !== 'coverArt' && row.value.trim() !== row.original.trim())
          const patch = buildSparseDecisionChanges(selectedAlbum, activeDetail?.overlays)
          if (patch.length !== displayed.length || patch.some(change => !displayed.some(row =>
            row.trackId === change.trackId && (fields[row.key] ?? row.key) === change.field &&
            row.value.trim() === (change.value ?? '')
          ))) throw new Error('The saved fields differ from the preview. Reopen the album and review the changes.')
        }
        const { detail: savedDetail, artworkSaved } = await saveCurateSelection(
          engineClient, selectedAlbum, activeDetail,
          selectedAlbum.coverArt.userOverridden ? overlayPayload.coverArtUrl : undefined,
        )
        if (savedDetail) {
          if (savedDetail.lastDecisionId && savedDetail.decisionRevision) {
            setLastUndoableDecision({
              releaseId: selectedAlbum.id,
              decisionId: savedDetail.lastDecisionId,
              revision: savedDetail.decisionRevision,
              title: selectedAlbum.albumTitle.selected || selectedAlbum.currentTitle,
            })
          }
          anchoredAlbum = applyEnrichmentDetailToAlbumItem(selectedAlbum, savedDetail)
          markSelfMutatedAlbum(selectedAlbum.id)
          if (artworkSaved) {
            engine?.invalidateCoreArtwork?.(selectedAlbum.id)
          }
          setEnrichmentRefreshNonce((n) => n + 1)
        } else {
          showToast('No explicit changes selected — skipping without altering existing values.')
          const successor = filteredAlbums[filteredAlbums.findIndex(album => album.id === selectedAlbum.id) + 1]
          if (!successor) setQueueFinished(true)
          setSelectedAlbumId(current => current === selectedAlbum.id ? successor?.id ?? null : current)
          return
        }
      }
      if (!isDsdOnly && !isEngineReadOnly) {
        await saveAlbumDraft({ ...anchoredAlbum, userOverridden: true })
      } else {
        deleteUiCurateDraft(selectedAlbum.id, activeEngineId, activeLibraryId)
        loadedDrafts.current.delete(selectedAlbum.id)
      }
    } catch (err) {
      if (err instanceof CuratePartialSaveError) {
        setCachedEnrichmentDetail(err.savedDetail)
        setAlbumItems(prev => {
          const current = prev.get(selectedAlbum.id)
          if (!current) return prev
          const next = new Map(prev)
          next.set(selectedAlbum.id, mergeDetailPreservingManualEdits(current, err.savedDetail))
          return next
        })
        if (!transportBusy) void engine?.coreRefreshCatalog().catch(() => {})
      }
      console.warn('[UnifiedCurateCockpit] Stage cache save failed:', err)
      const message = String(err instanceof Error ? err.message : err)
      showToast(
        message.includes('transport_busy')
          ? 'This Playback Engine requires stopping playback before saving. Update the Engine to save while listening.'
          : `Could not finish saving: ${message}`,
      )
      return
    } finally {
      setStagingAlbumId(null)
    }

    setAlbumItems((prev) => {
      const next = new Map(prev)
      next.set(selectedAlbum.id, {
        ...anchoredAlbum,
        userOverridden: !isDsdOnly && !isEngineReadOnly,
      })
      return next
    })

    if (!isDsdOnly && !isEngineReadOnly) {
      setStagedIds(prev => new Set(prev).add(selectedAlbum.id))
      showToast(
        transportBusy
          ? `✓ Saved "${selectedAlbum.albumTitle.selected}" in Cadence Cache — syncs after playback stops.`
          : `✓ Staged "${selectedAlbum.albumTitle.selected}" in Cadence Cache — live in Listen & ready to commit.`,
      )
    } else {
      setStagedIds(prev => {
        if (!prev.has(selectedAlbum.id)) return prev
        const next = new Set(prev)
        next.delete(selectedAlbum.id)
        return next
      })
      showToast(
        transportBusy
          ? `✓ Saved "${selectedAlbum.albumTitle.selected}" in Cadence Cache — files untouched; syncs after playback stops.`
          : `✓ Staged "${selectedAlbum.albumTitle.selected}" in Cadence Cache (live in Listen; files untouched).`,
      )
    }

    if (engineClient && !transportBusy) {
      void engine?.coreRefreshCatalog().catch(() => {})
      void refreshEnrichmentState()
    }

    if (page === 'album') {
      setLastEdit(null)
      setSkippedIds(prev => {
        const next = new Set(prev)
        next.delete(selectedAlbum.id)
        return next
      })
      setSavedId(selectedAlbum.id)
      setSavedTitle(selectedAlbum.albumTitle.selected || selectedAlbum.currentTitle)
      setPage('saved')
    }
    const successor = filteredAlbums[filteredAlbums.findIndex(album => album.id === selectedAlbum.id) + 1]
    if (!successor) setQueueFinished(true)
    setSelectedAlbumId(current => current === selectedAlbum.id ? successor?.id ?? null : current)
  }, [
    page,selectedAlbum,
    stagingAlbumId,
    queuingAlbumId,
    selectedCommitReconciled,
    engineClient,
    isEngineReadOnly,
    saveAlbumDraft,
    activeEngineId,
    activeLibraryId,
    markSelfMutatedAlbum,
    engine,
    refreshEnrichmentState,
    filteredAlbums,
    showToast,
    cachedEnrichmentDetail,
    transportBusy,
  ])

  const activeUndoDecision = useMemo(() => {
    if (lastUndoableDecision) return lastUndoableDecision
    if (selectedAlbum?.lastDecisionId && selectedAlbum.decisionRevision) {
      return {
        releaseId: selectedAlbum.id,
        decisionId: selectedAlbum.lastDecisionId,
        revision: selectedAlbum.decisionRevision,
        title: selectedAlbum.albumTitle.selected || selectedAlbum.currentTitle,
      }
    }
    return null
  }, [lastUndoableDecision, selectedAlbum])

  const handleUndoLastDecision = useCallback(async () => {
    if (transportBusy || !activeUndoDecision || !engineClient?.undoEnrichmentDecision || undoingDecision) return
    setUndoingDecision(true)
    try {
      const restored = await engineClient.undoEnrichmentDecision({
        releaseId: activeUndoDecision.releaseId,
        expectedRevision: activeUndoDecision.revision,
        decisionId: activeUndoDecision.decisionId,
      })
      setAlbumItems((prev) => {
        const cur = prev.get(activeUndoDecision.releaseId)
        if (!cur) return prev
        const next = new Map(prev)
        next.set(activeUndoDecision.releaseId, applyEnrichmentDetailToAlbumItem(cur, restored))
        return next
      })
      setLastUndoableDecision(null)
      if(page==="saved")setPage("results")
      setEnrichmentRefreshNonce((n) => n + 1)
      void engine?.coreRefreshCatalog().catch(() => {})
      void refreshEnrichmentState()
      showToast(`Undid last saved decision for "${activeUndoDecision.title}".`)
    } catch (err) {
      showToast(`Could not undo decision: ${String(err instanceof Error ? err.message : err)}`)
    } finally {
      setUndoingDecision(false)
    }
  }, [transportBusy,page,activeUndoDecision, engineClient, undoingDecision, engine, refreshEnrichmentState, showToast])

  const markDraftsQueued = (drafts: NonNullable<EnqueueBatchPayload['curateDrafts']>) => {
    const queued = new Set(drafts.map(({ albumId }) => albumId))
    for (const { albumId, draft } of drafts) {
      const state = loadedDrafts.current.get(albumId)
      if (state && (!state.draft.revision || state.draft.revision === draft.revision)) {
        // Keep the local snapshot ordering. The native draft may round-trip
        // through a JSON object with a different property order.
        const snapshot: CurateDraft = JSON.parse(state.serialized)
        Object.assign(state, { draft, serialized: JSON.stringify({ ...snapshot, staged: false }), saved: true })
      }
    }
    setStagedIds(previous => new Set([...previous].filter(id => !queued.has(id))))
    setAlbumItems(previous => {
      const next = new Map(previous)
      for (const id of queued) {
        const album = next.get(id)
        if (album) next.set(id, { ...album, userOverridden: false })
      }
      return next
    })
  }

  // Commit Album: ensures Selected Output (including cover art) is synced into Cadence Cache,
  // then diffs staged metadata against the true raw embedded file tags and writes to disk.
  const handleCommitAlbum = async () => {
    if (!selectedAlbum || stagingAlbumId || queuingAlbumId || selectedCommitConfirmed || batchAbort.current) return
    if (transportBusy && engineClient && !cachedEnrichmentDetail) {
      showToast('Stop playback to load album evidence before committing.')
      return
    }
    setQueuingAlbumId(selectedAlbum.id)
    try {
      if (!engineClient) throw new Error('Connect to a Playback Engine to queue tag writes.')
      if (isEngineReadOnly) throw new Error('Read-Only Media Root — Tag writes disabled on this Engine.')
      if (isSelectedAlbumDsdOnly) {
        throw new Error('DSD files (.dsf/.dff) cannot have embedded tags rewritten — use Stage & Next to save in Cadence Cache.')
      }

      let activeDetail = cachedEnrichmentDetail
      if (!activeDetail) {
        activeDetail = await engineClient.getEnrichmentAlbumDetail(selectedAlbum.id)
        if (activeDetail && stripCoreReleasePrefix(activeDetail.releaseId) === stripCoreReleasePrefix(selectedAlbum.id)) {
          setCachedEnrichmentDetail(activeDetail)
        }
      }
      const overlayPayload = buildSaveOverlayPayload(selectedAlbum)
      const { detail: decisionDetail, artworkSaved } = await saveCurateSelection(
        engineClient, selectedAlbum, activeDetail,
        selectedAlbum.coverArt.userOverridden ? overlayPayload.coverArtUrl : undefined,
      )
      const savedDetail = decisionDetail ?? activeDetail
      if (!savedDetail) throw new Error('Album evidence is unavailable. Refresh and retry.')
      if (decisionDetail) markSelfMutatedAlbum(selectedAlbum.id)
      if (artworkSaved) engine?.invalidateCoreArtwork?.(selectedAlbum.id)

      const anchoredAlbum = applyEnrichmentDetailToAlbumItem(selectedAlbum, savedDetail)
      const anchoredRelease = anchoredAlbum.rawRelease
      const anchoredTracks = anchoredAlbum.rawTracks
      const rawBaseline = rawBaselineFromEnrichmentDetail(savedDetail)

      const draft = await saveAlbumDraft(anchoredAlbum, true, selectedCommitRows.some(row => row.lineageChanged))
      const items = makeExplicitCurateCommitItems(draft, anchoredTracks, anchoredRelease)

      const { submittedJobs, blockedReasons } = items.length > 0
        ? await submitCurateItemsToEngine({
            engineClient,
            items,
            tracks: anchoredTracks,
            releases: anchoredRelease ? [anchoredRelease] : rawReleases,
            rawBaseline,
            onProgress: (current, total) => setQueuingProgress({ current, total }),
          })
        : { submittedJobs: [], blockedReasons: [] }

      if (submittedJobs.length === 0 && blockedReasons.length > 0) {
        throw new Error(blockedReasons[0])
      }
      if (submittedJobs.length === 0) {
        deleteUiCurateDraft(selectedAlbum.id, activeEngineId, activeLibraryId)
        loadedDrafts.current.delete(selectedAlbum.id)
        setStagedIds(prev => {
          if (!prev.has(selectedAlbum.id)) return prev
          const next = new Set(prev)
          next.delete(selectedAlbum.id)
          return next
        })
        setEnrichmentRefreshNonce((n) => n + 1)
        void engine?.coreRefreshCatalog().catch(() => {})
        void refreshEnrichmentState()
        showToast('✓ Saved to Cadence Cache — embedded text tags on disk already match.')
        return
      }

      const drafts = [{ albumId: selectedAlbum.id, draft: { ...draft, staged: false } }]
      saveUiCurateDraft(selectedAlbum.id, drafts[0].draft, activeEngineId, activeLibraryId)
      markDraftsQueued(drafts)
      setEnrichmentRefreshNonce((n) => n + 1)
      showToast(
        transportBusy
          ? blockedReasons.length > 0
            ? `Queued ${submittedJobs.length} track(s) in Commit Queue — files update after playback stops and 30s cooldown (${blockedReasons.length} skipped: ${blockedReasons[0]}).`
            : `Queued ${submittedJobs.length} track(s) in Commit Queue — files update after playback stops and 30s cooldown.`
          : blockedReasons.length > 0
            ? `Queued ${submittedJobs.length} track(s) on Engine (${blockedReasons.length} skipped: ${blockedReasons[0]}).`
            : `Queued ${submittedJobs.length} track(s) for tag writing on Engine.`,
      )
      await onCommitQueued?.(submittedJobs)
      if (!transportBusy) {
        void engine?.coreRefreshCatalog().catch(() => {})
        void refreshEnrichmentState()
      }
    } catch (err) {
      if (err instanceof CuratePartialSaveError) {
        setCachedEnrichmentDetail(err.savedDetail)
        setAlbumItems(prev => {
          const current = prev.get(selectedAlbum.id)
          if (!current) return prev
          const next = new Map(prev)
          next.set(selectedAlbum.id, mergeDetailPreservingManualEdits(current, err.savedDetail))
          return next
        })
        if (!transportBusy) void engine?.coreRefreshCatalog().catch(() => {})
      }
      showToast(`Could not queue album: ${String(err)}`)
    } finally {
      setQueuingAlbumId(null)
      setQueuingProgress(null)
    }
  }

  // Refresh staged badges when entering Curate or returning to idle.
  useEffect(() => {
    if (isPlaying) return
    const drafts = listUiCurateDrafts(activeEngineId, activeLibraryId)
    setStagedIds(new Set(resolveStagedAlbumIds(drafts)))
  }, [isPlaying, activeEngineId, activeLibraryId])

  const previewSourceRefs = useRef<Map<string, { tracks: Track[]; release?: Release }>>(new Map())

  const openCommitPreview = async () => {
    if (stagingAlbumId || queuingAlbumId || batchAbort.current) return
    const controller = new AbortController()
    batchAbort.current = controller
    setIsBatchCommitting(true)
    setCommitPreviewError(null)
    setCommitProgress(null)
    try {
      await Promise.all([...loadedDrafts.current.values()].map(state => state.pending))
      const drafts = listUiCurateDrafts(activeEngineId, activeLibraryId)
      controller.signal.throwIfAborted()
      const ids = resolveStagedAlbumIds(drafts)
      setStagedIds(new Set(ids))
      previewRawBaselinesRef.current.clear()
      previewSourceRefs.current.clear()

      const candidates: CommitPreviewAlbumInput[] = []
      for (const albumId of ids) {
        const album = albumItems.get(albumId)
        const draft = drafts[albumId]
        if (!album) continue
        let anchoredAlbum = album
        if (engineClient && !transportBusy) {
          const detail = await engineClient.getEnrichmentAlbumDetail(albumId).catch(() => null)
          controller.signal.throwIfAborted()
          if (detail) {
            anchoredAlbum = applyEnrichmentDetailToAlbumItem(album, detail)
            const rawBaseline = rawBaselineFromEnrichmentDetail(detail)
            if (rawBaseline) {
              previewRawBaselinesRef.current.set(albumId, rawBaseline)
              previewRawBaselinesRef.current.set(stripCoreReleasePrefix(albumId), rawBaseline)
            }
          }
        }
        if (matchesCurateConfirmation(draft, commitsByTrack, false, anchoredAlbum.rawTracks, anchoredAlbum.rawRelease)) {
          continue
        }
        previewSourceRefs.current.set(albumId, {
          tracks: album.rawTracks,
          release: album.rawRelease,
        })
        candidates.push({
          albumId,
          title: anchoredAlbum.currentTitle,
          draft,
          rawTracks: anchoredAlbum.rawTracks,
          rawRelease: anchoredAlbum.rawRelease,
          currentBaseline: captureCurateBaseline(anchoredAlbum).baseline,
          lineageChanged: album.rawTracks.some(track => commitsByTrack.get(track.id)?.lineageChanged),
        })
      }
      if (candidates.length) setPreview(candidates)
      else showToast('No staged albums are ready to commit.')
    } catch (err) {
      if (!controller.signal.aborted) showToast(`Could not load staged albums: ${String(err)}`)
    } finally {
      batchAbort.current = null
      setIsBatchCommitting(false)
    }
  }

  const confirmBatch = async (eligibleAlbumIds: readonly string[]) => {
    if (!preview || batchAbort.current || stagingAlbumId || queuingAlbumId) return
    batchAbort.current = new AbortController()
    setIsBatchCommitting(true)
    setCommitPreviewError(null)
    setCommitProgress(null)
    try {
      if (!engineClient) throw new Error('Connect to a Playback Engine to queue tag writes.')
      if (isEngineReadOnly) throw new Error('Read-Only Media Root — Tag writes disabled on this Engine.')
      const items: EnqueueBatchPayload['items'] = []
      const drafts: NonNullable<EnqueueBatchPayload['curateDrafts']> = []
      const batchTracks: Track[] = []
      const batchReleases: Release[] = []
      for (const entry of preview) {
        if (!eligibleAlbumIds.includes(entry.albumId)) continue
        const album = albumItems.get(entry.albumId)
        const src = previewSourceRefs.current.get(entry.albumId)
        const tracksMatch = src ? album?.rawTracks === src.tracks : album?.rawTracks === entry.rawTracks
        const releaseMatch = src ? album?.rawRelease === src.release : album?.rawRelease === entry.rawRelease
        if (!album || !tracksMatch || !releaseMatch) {
          throw new Error('Local tags changed. Open the preview again.')
        }
        const current = loadedDrafts.current.get(entry.albumId)
        if (current?.pending || (current?.draft.revision && current.draft.revision !== entry.draft.revision)) {
          throw new Error('A staged draft changed. Open the preview again.')
        }
        if (matchesCurateConfirmation(entry.draft, commitsByTrack, false, entry.rawTracks, entry.rawRelease)) continue
        const draft = { ...entry.draft, revision: entry.draft.revision ?? crypto.randomUUID(), staged: false }
        const changed = makeExplicitCurateCommitItems(draft, entry.rawTracks, entry.rawRelease)
        if (!changed.length) continue
        markSelfMutatedAlbum(entry.albumId)
        drafts.push({ albumId: entry.albumId, draft })
        items.push(...changed)
        batchTracks.push(...entry.rawTracks)
        if (entry.rawRelease) batchReleases.push(entry.rawRelease)
      }
      if (!items.length) throw new Error('There are no tracks to commit.')
      const { submittedJobs, blockedReasons } = await submitCurateItemsToEngine({
        engineClient,
        items,
        tracks: batchTracks.length ? batchTracks : rawTracks,
        releases: batchReleases.length ? batchReleases : rawReleases,
        rawBaselineByRelease: previewRawBaselinesRef.current,
        onProgress: (current, total) => setCommitProgress({ current, total }),
      })
      if (submittedJobs.length === 0 && blockedReasons.length > 0) {
        throw new Error(blockedReasons[0])
      }
      if (submittedJobs.length === 0 && blockedReasons.length === 0) {
        throw new Error(
          'No file-tag changes are eligible for Engine file writes (cover art is stored in Cadence overlays).',
        )
      }
      for (const d of drafts) {
        saveUiCurateDraft(d.albumId, d.draft, activeEngineId, activeLibraryId)
      }
      markDraftsQueued(drafts)
      setPreview(null)
      setCommitPreviewError(null)
      setEnrichmentRefreshNonce((n) => n + 1)
      showToast(
        transportBusy
          ? blockedReasons.length > 0
            ? `Queued ${submittedJobs.length} track(s) in Commit Queue — files update after playback stops and 30s cooldown (${blockedReasons.length} skipped: ${blockedReasons[0]}).`
            : `Queued ${drafts.length} staged album(s) in Commit Queue — files update after playback stops and 30s cooldown.`
          : blockedReasons.length > 0
            ? `Queued ${submittedJobs.length} track(s) (${blockedReasons.length} skipped: ${blockedReasons[0]}).`
            : `Queued ${drafts.length} staged album(s) for tag writing on Engine.`,
      )
      await onCommitQueued?.(submittedJobs)
      if (!transportBusy) {
        void engine?.coreRefreshCatalog().catch(() => {})
        void refreshEnrichmentState()
      }
    } catch (err) {
      const message = err instanceof Error ? err.message : String(err)
      setCommitPreviewError(message)
      showToast(`Could not queue staged albums: ${message}`)
    } finally {
      batchAbort.current = null
      setIsBatchCommitting(false)
      setCommitProgress(null)
    }
  }

  // Keyboard navigation shortcuts
  useEffect(() => {
    const handleKeyDown = (e: KeyboardEvent) => {
      if ((e.metaKey || e.ctrlKey) && (e.key === '[' || e.key === ']')) {
        e.preventDefault()
        directSelection.current = null
        setQueueFinished(false)
        setSelectedAlbumId(current => stepFilteredAlbumSelection(filteredAlbums, current, e.key === '[' ? -1 : 1))
      } else if (e.key === 'Escape') {
        if (document.querySelector('[data-curate-priority-popover]:popover-open')) return
        if (preview || isTraceDrawerOpen) return
        if(page==='album'||page==='saved'){setPage('results');return}
        if(page==='results'){setPage('home');return}
        if (isRulesModalOpen) setIsRulesModalOpen(false)
        else onBackToLibrary()
      }
    }

    window.addEventListener('keydown', handleKeyDown)
    return () => window.removeEventListener('keydown', handleKeyDown)
  }, [filteredAlbums, preview, isRulesModalOpen, onBackToLibrary,page,isTraceDrawerOpen])

  // Row Renderer: Album Text Field
  const renderFieldRow = (
    fieldKey: 'albumTitle' | 'albumArtist' | 'composer' | 'year' | 'genre',
    label: string,
    fieldState: MetadataFieldState<any>
  ) => {
    const isEditing = editingFieldKey === fieldKey
    const selectedVal = fieldState.selected
    const change = selectedChanges?.album[fieldKey]
    const archivedApple = fieldKey === 'albumTitle' ? savedAppleEvidence?.title
      : fieldKey === 'albumArtist' ? savedAppleEvidence?.artist
      : fieldKey === 'composer' ? savedAppleEvidence?.composer
      : fieldKey === 'year' ? savedAppleEvidence?.year
      : fieldKey === 'genre' ? savedAppleEvidence?.genre : undefined
    const cachedApple = cachedProposal?.provider === 'apple' ? cachedProposal[fieldKey] : undefined
    const cachedMb = cachedProposal?.provider === 'musicbrainz' ? cachedProposal[fieldKey] : undefined
    const appleValue = fieldState.apple ?? cachedApple ?? archivedApple
    const mbValue = fieldState.musicbrainz ?? cachedMb
    const cachedBadgeText = cachedProposal?.status === 'needs_review'
      ? 'Suggested match · click to adopt'
      : 'Matched suggestion'
    const cachedBadgeClass = cachedProposal?.status === 'needs_review'
      ? 'text-amber-300'
      : 'text-emerald-300/80'

    return (
      <tr key={fieldKey} data-testid={`master-row-${fieldKey}`} className="hover:bg-white/[0.015] transition-colors">
        <td className="py-2.5 px-4 font-medium text-white/70">{label}</td>

        {/* Local */}
        <td
          onClick={() => handleSelectFieldSource(fieldKey, 'local')}
          data-testid={`master-cell-${fieldKey}-local`}
          className={`py-2.5 px-4 cursor-pointer transition-colors ${
            fieldState.source === 'local_fallback' ? 'bg-white/[0.04] text-white font-medium' : 'text-white/60 hover:text-white'
          }`}
        >
          {String(fieldState.local ?? '—')}
        </td>

        {/* Apple */}
        <td
          onClick={() => { if (appleValue !== undefined) handleSelectFieldSource(fieldKey, 'apple', appleValue) }}
          data-testid={`master-cell-${fieldKey}-apple`}
          className="py-2.5 px-4 cursor-pointer text-white/70 hover:text-[#D4AF37] transition-colors"
        >
          {String(appleValue ?? '—')}
          {fieldState.apple === undefined && cachedApple !== undefined ? (
            <span className={`block text-[10px] ${cachedBadgeClass}`}>{cachedBadgeText}</span>
          ) : fieldState.apple === undefined && archivedApple !== undefined ? (
            <span className="block text-[10px] text-amber-300">Saved evidence · inspect before adopting</span>
          ) : null}
        </td>

        {/* MusicBrainz */}
        <td
          onClick={() => { if (fieldState.musicbrainz !== undefined || cachedMb !== undefined) handleSelectFieldSource(fieldKey, 'musicbrainz', mbValue) }}
          data-testid={`master-cell-${fieldKey}-musicbrainz`}
          className="py-2.5 px-4 cursor-pointer text-white/60 hover:text-white transition-colors"
        >
          {String(mbValue ?? '—')}
          {fieldState.musicbrainz === undefined && cachedMb !== undefined && (
            <span className={`block text-[10px] ${cachedBadgeClass}`}>{cachedBadgeText}</span>
          )}
        </td>

        {/* Gemini AI */}
        <td
          onClick={() => handleSelectFieldSource(fieldKey, 'ai')}
          data-testid={`master-cell-${fieldKey}-ai`}
          className="py-2.5 px-4 cursor-pointer text-white/70 hover:text-cyan-300 transition-colors"
        >
          {String(fieldState.ai ?? '—')}
        </td>

        {/* Selected Output */}
        <td data-testid={`master-cell-${fieldKey}-selected`} className={`py-2.5 px-4 border-l border-white/[0.06] ${change ? 'bg-amber-500/[0.07]' : 'bg-emerald-500/[0.03]'}`}>
          {isEditing ? (
            <div className="flex items-center gap-2">
              <input
                type="text"
                aria-label={fieldKey === 'genre' ? 'Type or choose a genre' : undefined}
                list={fieldKey === 'genre' ? 'curate-genre-options' : undefined}
                placeholder={fieldKey === 'genre' ? 'Type or choose a genre' : undefined}
                value={editInputValue}
                onChange={(e) => setEditInputValue(e.target.value)}
                className="flex-1 bg-black/60 border border-emerald-400 rounded px-2 py-1 text-xs text-white focus:outline-none"
                onKeyDown={(event) => {
                  if (fieldKey !== 'genre' || event.nativeEvent.isComposing) return
                  if (event.key === 'Enter') {
                    event.preventDefault()
                    handleSaveManualField(fieldKey)
                  }
                  if (event.key === 'Escape') {
                    event.stopPropagation()
                    setEditingFieldKey(null)
                  }
                }}
                autoFocus
              />
              {fieldKey === 'genre' && (
                <datalist id="curate-genre-options">
                  {canonicalGenreLabels.map(label => <option key={label} value={label} />)}
                </datalist>
              )}
              <button
                onClick={() => handleSaveManualField(fieldKey)}
                className="p-1 rounded bg-emerald-500 text-black cursor-pointer"
                title="Save"
              >
                <Check className="w-3.5 h-3.5" />
              </button>
              <button
                onClick={() => setEditingFieldKey(null)}
                className="p-1 rounded bg-white/[0.08] text-white/60 cursor-pointer"
                title="Cancel"
              >
                <X className="w-3.5 h-3.5" />
              </button>
            </div>
          ) : (
            <div className="flex items-center justify-between gap-2 group">
              {selectedVal !== '' && selectedVal !== undefined ? (
                <div className="min-w-0">
                  <span className="block break-words font-semibold text-emerald-300">{String(selectedVal)}</span>
                  <SelectedChangeNote change={change} />
                </div>
              ) : (
                <span className="text-[11px] text-amber-300 font-medium">
                  ⚠️ Action Required (No Consensus)
                </span>
              )}
              <div className={`flex items-center gap-1 transition-opacity ${fieldKey === 'genre' ? '' : 'opacity-0 group-hover:opacity-100 group-focus-within:opacity-100'}`}>
                <button
                  onClick={() => {
                    setEditingFieldKey(fieldKey)
                    setEditInputValue(String(selectedVal || ''))
                  }}
                  className="p-1 rounded hover:bg-white/[0.08] text-white/60 hover:text-white transition-colors cursor-pointer"
                  data-testid={`btn-edit-master-${fieldKey}`}
                  title={fieldKey === 'genre' ? 'Type or choose a genre' : 'Edit manually'}
                >
                  <Edit2 className="w-3 h-3" />
                </button>
              </div>
            </div>
          )}
        </td>
      </tr>
    )
  }

  // Row Renderer: Artwork Row
  const renderArtworkRow = (fieldState: MetadataFieldState<string>) => {
    const isEditing = editingFieldKey === 'coverArt'
    const change = selectedChanges?.album.coverArt

    return (
      <tr data-testid="master-row-coverArt" className="hover:bg-white/[0.015] transition-colors">
        <td className="py-3 px-4 font-medium text-white/70">Cover Artwork</td>

        {/* Local */}
        <td
          onClick={() => {
            if (!selectedAlbum) return;
            const fallbackArt = selectedAlbum?.leadTrackId
              ? `cadence:cover://${selectedAlbum.leadTrackId}`
              : (selectedAlbum?.tracks?.[0]?.trackId ? `cadence:cover://${selectedAlbum.tracks[0].trackId}` : null);
            const effectiveArt = fieldState.local || fallbackArt;
            if (!fieldState.local && effectiveArt) {
              setAlbumItems((prev) => {
                const next = new Map(prev);
                const curr = next.get(selectedAlbum.id);
                if (curr) {
                  next.set(selectedAlbum.id, {
                    ...curr,
                    coverArt: { ...curr.coverArt, local: effectiveArt, selected: effectiveArt, source: 'local_fallback' },
                  });
                }
                return next;
              });
              showToast('Adopted LOCAL artwork');
            } else {
              handleSelectFieldSource('coverArt', 'local');
            }
          }}
          data-testid="master-cell-coverArt-local"
          className="py-3 px-4 cursor-pointer group"
        >
          {fieldState.local || (selectedAlbum?.tracks?.[0]?.trackId ? `cadence:cover://${selectedAlbum.tracks[0].trackId}` : null) ? (
            <div className="p-0.5 rounded-lg w-fit">
              <CurateArtworkThumbnail
                src={fieldState.local || (selectedAlbum?.tracks?.[0]?.trackId ? `cadence:cover://${selectedAlbum.tracks[0].trackId}` : '')}
                alt="Local Art"
                className="w-12 h-12 rounded border border-white/10 group-hover:border-emerald-500/50 transition-colors"
                fallbackLabel="No Local Art"
                testId="master-coverArt-local"
              />
              <span className="text-[9px] text-neutral-400 block mt-1">Local Tag</span>
            </div>
          ) : (
            <div className="w-12 h-12 rounded border border-white/10 bg-black/40 flex flex-col items-center justify-center text-white/30 text-[10px]">
              <Disc className="w-5 h-5 text-white/20 mb-0.5" />
              <span>None</span>
            </div>
          )}
        </td>

        {/* Apple */}
        <td
          data-testid="master-cell-coverArt-apple"
          onClick={() => {
            const savedAppleArt = savedAppleEvidence?.albumId === selectedAlbum?.id ? savedAppleEvidence?.artworkUrl : undefined
            const art = fieldState.apple || (cachedProposal?.provider === 'apple' ? cachedProposal.coverArtUrl : undefined) || savedAppleArt
            if (art) handleSelectFieldSource('coverArt', 'apple', art)
          }}
          className="py-3 px-4 cursor-pointer"
        >
          {(() => {
            const cachedAppleArt = cachedProposal?.provider === 'apple' ? cachedProposal.coverArtUrl : undefined
            const savedAppleArt = savedAppleEvidence?.albumId === selectedAlbum?.id ? savedAppleEvidence?.artworkUrl : undefined
            const appleArt = fieldState.apple || cachedAppleArt || savedAppleArt
            return appleArt ? (
              <div className="p-0.5 rounded-lg w-fit">
                <CurateArtworkThumbnail
                  src={appleArt}
                  alt="Apple Art"
                  className="w-12 h-12 rounded shadow border border-white/10"
                  fallbackLabel="Failed"
                  testId="master-coverArt-apple"
                />
                <span className="text-[9px] text-[#D4AF37] block mt-1">
                  {fieldState.apple ? '3000px HD' : cachedAppleArt ? 'Suggested Cover' : 'Saved Evidence'}
                </span>
              </div>
            ) : (
              <span className="text-white/40 text-xs">—</span>
            )
          })()}
        </td>

        {/* MusicBrainz */}
        <td
          data-testid="master-cell-coverArt-musicbrainz"
          onClick={() => {
            const art = fieldState.musicbrainz || (cachedProposal?.provider === 'musicbrainz' ? cachedProposal.coverArtUrl : undefined)
            if (art) handleSelectFieldSource('coverArt', 'musicbrainz', art)
          }}
          className="py-3 px-4 cursor-pointer"
        >
          {(() => {
            const cachedMbArt = cachedProposal?.provider === 'musicbrainz' ? cachedProposal.coverArtUrl : undefined
            const mbArt = fieldState.musicbrainz || cachedMbArt
            return mbArt ? (
              <div className="p-0.5 rounded-lg w-fit">
                <CurateArtworkThumbnail
                  src={mbArt}
                  alt="MB Art"
                  className="w-12 h-12 rounded shadow opacity-70 border border-white/10"
                  fallbackLabel="Failed"
                  testId="master-coverArt-musicbrainz"
                />
                <span className="text-[9px] text-white/50 block mt-1">
                  {fieldState.musicbrainz ? 'CAA' : 'Cover Art Archive'}
                </span>
              </div>
            ) : (
              <span className="text-white/40 text-xs">—</span>
            )
          })()}
        </td>

        {/* Gemini AI */}
        <td data-testid="master-cell-coverArt-ai" onClick={() => handleSelectFieldSource('coverArt', 'ai')} className="py-3 px-4 cursor-pointer">
          {fieldState.ai ? (
            <div className="p-0.5 rounded-lg w-fit">
              <CurateArtworkThumbnail
                src={fieldState.ai}
                alt="AI Art"
                className="w-12 h-12 rounded shadow border border-white/10"
                fallbackLabel="Failed"
                testId="master-coverArt-ai"
              />
              <span className="text-[9px] text-cyan-300 block mt-1">AI Verified</span>
            </div>
          ) : (
            <span className="text-white/40 text-xs">—</span>
          )}
        </td>

        {/* Selected Artwork */}
        <td data-testid="master-cell-coverArt-selected" className={`py-3 px-4 border-l border-white/[0.06] ${change ? 'bg-amber-500/[0.07]' : 'bg-emerald-500/[0.03]'}`}>
          {isEditing ? (
            <div className="flex flex-col gap-2">
              <input
                type="text"
                value={editInputValue}
                onChange={(e) => setEditInputValue(e.target.value)}
                placeholder="Paste Image URL (https://...)"
                className="bg-black/60 border border-emerald-400 rounded px-2.5 py-1 text-xs text-white focus:outline-none"
                autoFocus
              />
              <div className="flex items-center gap-1.5">
                <button
                  onClick={() => handleSaveManualField('coverArt')}
                  className="px-2.5 py-0.5 rounded bg-emerald-500 text-black font-semibold text-[11px] cursor-pointer"
                >
                  Save URL
                </button>
                <button
                  onClick={() => setEditingFieldKey(null)}
                  className="px-2.5 py-0.5 rounded bg-white/[0.08] text-white/60 text-[11px] cursor-pointer"
                >
                  Cancel
                </button>
              </div>
            </div>
          ) : (
            <div className="flex items-center gap-3 group">
              {fieldState.selected ? (
                <CurateArtworkThumbnail
                  src={fieldState.selected}
                  alt="Selected Art"
                  className="w-14 h-14 rounded-lg border-2 border-emerald-500/60 shadow-lg"
                  fallbackIconClassName="w-7 h-7 text-white/40"
                  fallbackLabel="No Art"
                  testId="master-coverArt-selected"
                />
              ) : (
                <div className="w-14 h-14 rounded-lg border-2 border-dashed border-amber-400/40 flex flex-col items-center justify-center text-amber-300 text-[10px] text-center p-1">
                  <Disc className="w-5 h-5 text-amber-400/50 mb-0.5" />
                  <span>No Art</span>
                </div>
              )}
              <div>
                {change && <span className="block text-[11px] text-amber-200">Cover changed</span>}
                <button
                  onClick={() => {
                    setEditingFieldKey('coverArt')
                    setEditInputValue(fieldState.selected || '')
                  }}
                  className="flex items-center gap-1 text-[11px] text-white/50 hover:text-white cursor-pointer"
                >
                  <Edit2 className="w-3 h-3" />
                  <span>Custom URL</span>
                </button>
              </div>
            </div>
          )}
        </td>
      </tr>
    )
  }

  const knownProviders = useMemo(
    () =>
      Array.from(
        new Set(
          enrichmentAlbums
            .map((a) => a.provider)
            .filter((p): p is string => !!p && (p !== 'wikimedia' || recommendationPaired)),
        ),
      ),
    [enrichmentAlbums, recommendationPaired],
  )
  useEffect(() => {
    if (!recommendationPaired && providerFilter === 'wikimedia') setProviderFilter('')
  }, [recommendationPaired, providerFilter])
  const categories = Object.keys(labels) as (keyof typeof labels)[]
  const groups = {
    'Artists & credits': [
      'missing_track_artist',
      'featured_artist_missing_from_tag',
      'track_artist_copied_from_album',
      'missing_artist_and_composer',
    ],
    'Album details': [
      'missing_release_year',
      'missing_album_genre',
      'missing_cover_art',
      'cd_rip_suffix',
      'artist_as_album_title',
    ],
    'Track details': ['missing_track_genre', 'missing_track_year', 'placeholder_track_titles'],
    'Compilations & editions': [
      'compilation_missing_original_album',
      'multi_soundtrack_missing_provenance',
      'duplicate_editions_missing_note',
    ],
  } satisfies Record<string, (keyof typeof labels)[]>
  const visibleRows = laterOnly ? queue.rows.filter((r) => skippedIds.has(r.album.id)) : queue.rows
  function resetJourney() {
    directSelection.current = null
    setQueueFinished(false)
    setFilter({ priorities: [], categories: [] })
    setDispositions([])
    setSearch('')
    setFolder('')
    setAlbumType('')
    setLaterOnly(false)
    setMatchAll(false)
    setProviderFilter('')
    setAllAlbums(false)
    setLimit(60)
  }
  return (
    <div className="flex-1 h-full min-h-0 bg-[#0E0F12] text-[#F3F4F6] flex flex-col font-sans select-none overflow-hidden">
      {albumFirst && page === 'advanced' && (
        <button className="text-amber-300 py-2" onClick={() => setPage(selectedAlbum ? 'album' : 'home')}>
          ← Return to album review
        </button>
      )}
      {page !== 'advanced' ? (
        <div className="journey flex-1 min-h-0 flex flex-col">
          <nav className="flex items-center gap-3 border-b border-white/10 p-3">
            <button onClick={onReturnToAnchor || onBackToLibrary}>← Library</button>
            <button onClick={() => setPage('home')}>Curate</button>
            {(page === 'album' || page === 'saved') && (
              <button onClick={() => setPage('results')}>Back to albums</button>
            )}
            <div className="ml-auto" ref={commitQueueHostRef} />
            {stagedIds.size > 0 && (
              <button disabled={isBatchCommitting} onClick={() => void openCommitPreview()}>
                Review file writes ({stagedIds.size})
              </button>
            )}
            <button
              onClick={() => {
                setFolder('')
                setAlbumType('')
                setProviderFilter('')
                setMatchAll(false)
                setAllAlbums(false)
                setPage('advanced')
              }}
            >
              Advanced
            </button>
          </nav>
          <div
            className="flex-1 overflow-auto"
            key={page === 'album' ? selectedAlbumId : page === 'saved' ? 'saved' : 'browse'}
          >
            <main className={page === 'album' ? 'mx-auto max-w-[1440px] px-8 pt-5' : 'mx-auto max-w-5xl px-8 pt-5'}>
              {page === 'saved' ? (
                <section className="py-16 space-y-6">
                  <h1 className="text-2xl font-semibold">{savedTitle} saved in Cadence</h1>
                  <p>Listen uses the updated details. Your audio files are unchanged.</p>
                  <div className="flex gap-3">
                    {lastUndoableDecision?.releaseId === savedId && engineClient?.undoEnrichmentDecision && (
                      <button
                        disabled={undoingDecision || transportBusy}
                        onClick={() => void handleUndoLastDecision()}
                      >
                        Undo metadata
                      </button>
                    )}
                    <button onClick={() => setPage('results')}>Return to queue</button>
                    {selectedAlbumId && !queueFinished && (
                      <button className="primary" onClick={() => setPage('album')}>
                        Review next album
                      </button>
                    )}
                  </div>
                </section>
              ) : page === 'album' ? (
                selectedAlbum ? (
                  <>
                    <AlbumReview
                      key={selectedAlbum.id}
                      rows={albumChoices(
                        selectedAlbum,
                        cachedProposal,
                        savedAppleEvidence,
                        cachedEnrichmentDetail,
                        recommendationPaired,
                      )}
                      suggest={() => acceptSuggestions(true)}
                      numbers={selectedAlbum.tracks.map((t) => t.trackNumber)}
                      busy={transportBusy}
                      history={toggleTraceDrawer}
                      reset={
                        lastEdit?.after === selectedAlbum
                          ? () => {
                              setAlbumItems((prev) =>
                                prev.get(selectedAlbum.id) === selectedAlbum
                                  ? new Map(prev).set(selectedAlbum.id, lastEdit.before)
                                  : prev,
                              )
                              setLastEdit(null)
                            }
                          : undefined
                      }
                      apply={(rows, provider, manual) => {
                        const after = adopt(selectedAlbum, rows, provider, manual)
                        setLastEdit({ before: selectedAlbum, after })
                        setAlbumItems((prev) =>
                          prev.get(selectedAlbum.id) === selectedAlbum
                            ? new Map(prev).set(selectedAlbum.id, after)
                            : prev,
                        )
                      }}
                      blocked={
                        !engineClient
                          ? 'Connect a playback engine'
                          : transportBusy && !cachedEnrichmentDetail
                            ? 'Stop playback to load album details'
                            : stagingAlbumId || queuingAlbumId || isBatchCommitting
                              ? 'Saving…'
                              : selectedCommitReconciled
                                ? 'Already saved'
                                : ''
                      }
                      activeTrackId={
                        engine?.isCoreActive
                          ? (engine.activeCoreSnapshot?.queue.currentEntryId
                              ? (engine.activeCoreSnapshot.queue.entries.find(
                                  (e) => e.entryId === engine.activeCoreSnapshot?.queue.currentEntryId,
                                )?.trackId ?? null)
                              : null)
                          : (audioPlayer?.currentTrack?.id ?? null)
                      }
                      isTrackPlaying={
                        engine?.isCoreActive
                          ? engine.activeCoreSnapshot?.playback.activity === 'playing'
                          : Boolean(audioPlayer?.isPlaying)
                      }
                      loadingTrackId={audioPlayer?.pendingPlay?.track.id ?? null}
                      onPlayTrack={(trackId) => {
                        const norm = (id?: string | null) => (id ? id.replace(/^core_trk_/, '') : '')
                        const targetNorm = norm(trackId)
                        const track = selectedAlbum.rawTracks.find(
                          (t) => t.id === trackId || norm(t.id) === targetNorm,
                        )
                        if (!track) return
                        const coreActiveTrackId = engine?.activeCoreSnapshot?.queue.currentEntryId
                          ? (engine.activeCoreSnapshot.queue.entries.find(
                              (e) => e.entryId === engine.activeCoreSnapshot?.queue.currentEntryId,
                            )?.trackId ?? null)
                          : null
                        const activeId = engine?.isCoreActive
                          ? coreActiveTrackId
                          : (audioPlayer?.currentTrack?.id ?? null)
                        const activity = engine?.isCoreActive
                          ? engine.activeCoreSnapshot?.playback.activity
                          : audioPlayer?.isPlaying
                            ? 'playing'
                            : audioPlayer?.isPaused
                              ? 'paused'
                              : 'idle'
                        if (activeId && norm(activeId) === targetNorm && (activity === 'playing' || activity === 'paused')) {
                          if (engine?.isCoreActive) {
                            void engine.coreTogglePlayPause().catch((err) => {
                              showToast(err instanceof Error ? err.message : 'Unable to toggle playback.')
                            })
                          } else if (audioPlayer) {
                            void audioPlayer.togglePlayPause().catch((err) => {
                              showToast(err instanceof Error ? err.message : 'Unable to toggle playback.')
                            })
                          }
                          return
                        }
                        if (audioPlayer) {
                          void audioPlayer.playTrack(track, [track], selectedAlbum.rawRelease).catch((err) => {
                            showToast(err instanceof Error ? err.message : 'Unable to play track.')
                          })
                        } else if (engine?.isCoreActive) {
                          void engine.corePlayTrack(track.id, [track.id]).catch((err) => {
                            showToast(err instanceof Error ? err.message : 'Unable to play track.')
                          })
                        } else {
                          showToast('Playback is unavailable.')
                        }
                      }}
                      onStopPlayback={
                        isPlaying && onStopPlayback
                          ? () => void handleStopPlayback()
                          : engine?.isCoreActive &&
                              (engine.activeCoreSnapshot?.playback.activity === 'paused' ||
                                engine.activeCoreSnapshot?.playback.activity === 'playing')
                            ? () => {
                                void engine.coreStop().catch((err) => {
                                  console.error('[Curate] Stop playback failed:', err)
                                  const message =
                                    err instanceof Error && err.message
                                      ? err.message
                                      : 'Unable to stop playback on the engine.'
                                  if (typeof window !== 'undefined' && typeof CustomEvent !== 'undefined') {
                                    window.dispatchEvent(new CustomEvent('cadence:toast', { detail: message }))
                                  }
                                })
                              }
                            : undefined
                      }
                      save={(preview) => void handleStage(preview)}
                      fetching={isSteeringLoading}
                      formatSummary={(() => {
                        const t0 = selectedAlbum.rawTracks[0]
                        if (!t0) return selectedAlbum.tracks[0]?.format?.toUpperCase() || undefined
                        const fmt = (t0.format || selectedAlbum.tracks[0]?.format || '').toUpperCase()
                        const spec = t0.sampleRateStr || (t0.bitDepth && t0.sampleRate ? `${t0.bitDepth}-bit / ${t0.sampleRate / 1000} kHz` : '')
                        return [fmt, spec].filter(Boolean).join(' ') || undefined
                      })()}
                      folderPath={resolveAlbumFolderPath(selectedAlbum)}
                      assist={
                        <form className="space-y-3" onSubmit={submitProviderSearch}>
                          <div>
                            <div className="flex items-center justify-between gap-2 mb-1">
                              <label htmlFor="curate-album-link" className="text-xs text-zinc-400">
                                Album link
                              </label>
                              <span className="text-xs text-zinc-400">
                                Apple Music, Spotify, or Wikipedia
                              </span>
                            </div>
                            <input
                              id="curate-album-link"
                              className="w-full"
                              aria-label="Album link"
                              placeholder="https://..."
                              value={steerGroundingUrl}
                              onChange={(e) => setSteerGroundingUrl(e.target.value)}
                            />
                          </div>
                          <div className="flex items-center gap-3 text-xs text-zinc-400">
                            <span className="h-px flex-1 bg-white/10" aria-hidden="true" />
                            <span>or search by metadata</span>
                            <span className="h-px flex-1 bg-white/10" aria-hidden="true" />
                          </div>
                          <div className="flex items-end gap-2 flex-wrap">
                            <div className="flex-1 min-w-[160px]">
                              <label htmlFor="curate-album-name" className="block text-xs text-zinc-400 mb-1">
                                Album
                              </label>
                              <input
                                id="curate-album-name"
                                className="w-full"
                                placeholder="Album name"
                                value={steerAlbum}
                                onChange={(e) => setSteerAlbum(e.target.value)}
                              />
                            </div>
                            <div className="flex-1 min-w-[140px]">
                              <label htmlFor="curate-album-composer" className="block text-xs text-zinc-400 mb-1">
                                Composer
                              </label>
                              <input
                                id="curate-album-composer"
                                className="w-full"
                                aria-label="Composer"
                                placeholder="Composer"
                                value={steerArtist}
                                onChange={(e) => setSteerArtist(e.target.value)}
                              />
                            </div>
                            <div className="w-24 shrink-0">
                              <label htmlFor="curate-album-year" className="block text-xs text-zinc-400 mb-1">
                                Year
                              </label>
                              <input
                                id="curate-album-year"
                                className="w-full"
                                aria-label="Year"
                                placeholder="Year"
                                value={steerYear}
                                onChange={(e) => setSteerYear(e.target.value)}
                              />
                            </div>
                            <button
                              type="submit"
                              className="primary inline-flex items-center gap-2 shrink-0"
                              disabled={
                                transportBusy ||
                                isSteeringLoading ||
                                !selectedAlbum.rawRelease ||
                                (!steerAlbum.trim() && !steerGroundingUrl.trim())
                              }
                            >
                              {isSteeringLoading && (
                                <Loader2 className="w-3.5 h-3.5 animate-spin" aria-hidden="true" />
                              )}
                              <span>
                                {isSteeringLoading
                                  ? 'Searching…'
                                  : steerGroundingUrl.trim()
                                    ? 'Resolve link'
                                    : 'Search providers'}
                              </span>
                            </button>
                          </div>
                          {(transportBusy || isSteeringLoading) && (
                            <p role="status" className="text-xs text-zinc-400">
                              {transportBusy
                                ? 'Search is available after playback and cooldown.'
                                : traceProgressMessage || 'Searching providers…'}
                            </p>
                          )}
                        </form>
                      }
                      onReviewLater={() => {
                        setSkippedIds((prev) => new Set(prev).add(selectedAlbum.id))
                        setPage('results')
                      }}
                      recovery={
                        engineClient ? (
                          <details className="mt-4">
                            <summary>Automatic matches and recovery options</summary>
                            <AutoEnrichmentInspectorCard
                              key={JSON.stringify([activeEngineId, activeLibraryId, selectedAlbum.id])}
                              transportBusy={transportBusy}
                              albumId={selectedAlbum.id}
                              engineClient={engineClient}
                              status={enrichmentStatus}
                              refreshNonce={enrichmentRefreshNonce}
                              onDetailChange={setCachedEnrichmentDetail}
                              onApplyProposal={focused?undefined:applyProposalIntoSelected}
                              onOpenHistory={toggleTraceDrawer}
                              showToast={showToast}
                              onCatalogMutated={async () => {
                                await engine?.coreRefreshCatalog()
                                await refreshEnrichmentState()
                              }}
                            />
                          </details>
                        ) : undefined
                      }
                    />
                  </>
                ) : (
                  <p role="status">
                    {draftLoad?.failed
                      ? 'Draft unavailable. Open Advanced to retry.'
                      : !activeItem
                        ? selectedAlbumId ? 'Album unavailable after refresh. Return to albums.' : 'No album selected. Return to albums.'
                        : 'Loading album…'}
                  </p>
                )
              ) : (
                <>
                  <h1 className="text-3xl font-semibold mb-5">
                    {page === 'home'
                      ? 'Curate your library'
                      : filter.categories.length === 1
                        ? labels[filter.categories[0]]
                        : allAlbums
                          ? 'All albums'
                          : 'Albums to review'}
                  </h1>
                  <div className="flex gap-2 mb-5">
                    <input
                      type="search"
                      className="flex-1"
                      placeholder="Search albums, tracks, artists or composers"
                      aria-label="Search albums, tracks, artists or composers"
                      value={search}
                      onChange={(e) => {
                        if (page === 'home') {
                          resetJourney()
                          setAllAlbums(true)
                        }
                        setSearch(e.target.value)
                        setPage('results')
                        setQueueFinished(false)
                        directSelection.current = null
                      }}
                    />
                    <button
                      onClick={() => {
                        resetJourney()
                        setAllAlbums(true)
                        setPage('results')
                      }}
                    >
                      All albums
                    </button>
                  </div>
                  {page === 'home' ? (
                    <>
                      <section className="p-6 rounded-xl bg-[#1b1c20] my-6">
                        {selectedAlbumId && albumItems.has(selectedAlbumId) && (
                          <p className="text-amber-200 mb-3">
                            Continue with {albumItems.get(selectedAlbumId)?.currentTitle}
                          </p>
                        )}
                        <h2 className="text-xl font-medium">
                          {problemSummary.totalActionableAlbums} albums with metadata issues
                        </h2>
                        <p className="my-3 text-zinc-400">
                          {enrichmentStatus
                            ? enrichmentStatus.coveredAlbums +
                              ' of ' +
                              enrichmentStatus.totalAlbums +
                              ' albums checked'
                            : 'Album checks unavailable'}{' '}
                          ·{' '}
                          {transportBusy
                            ? 'Waiting for playback and cooldown'
                            : enrichmentStatus
                              ? formatEnrichmentStateLabel(enrichmentStatus)
                              : 'Waiting for engine'}
                        </p>
                        <button className="primary" onClick={() => setPage(selectedAlbumId ? 'album' : 'results')}>
                          Continue review
                        </button>
                        <button
                          onClick={() => {
                            resetJourney()
                            setDispositions(['needs_review'])
                            setPage('results')
                          }}
                        >
                          Ready to review
                        </button>
                        <button
                          onClick={() => {
                            resetJourney()
                            setDispositions(['no_match'])
                            setPage('results')
                          }}
                        >
                          Help identify
                        </button>
                        {skippedIds.size > 0 && (
                          <button
                            onClick={() => {
                              resetJourney()
                              setAllAlbums(true)
                              setLaterOnly(true)
                              setPage('results')
                            }}
                          >
                            Review later ({skippedIds.size})
                          </button>
                        )}
                      </section>
                      <h2 className="font-semibold mb-2">Explore by issue</h2>
                      <div className="grid lg:grid-cols-2 gap-6 mt-4">
                        {Object.entries(groups).map(
                          ([name, ids]) =>
                            ids.some((id) => problemSummary.categoryCounts[id].count > 0) && (
                              <section className="rounded-xl bg-white/[0.025] p-4" key={name}>
                                <h3 className="text-amber-200 mb-2">{name}</h3>
                                {ids.map((id) => {
                                  const c = problemSummary.categoryCounts[id]
                                  return (
                                    c.count > 0 && (
                                      <button
                                        className="w-full flex justify-between gap-3 text-left border-b border-white/10"
                                        key={id}
                                        onClick={() => {
                                          resetJourney()
                                          setFilter({ categories: [id], priorities: [] })
                                          setPage('results')
                                        }}
                                      >
                                        {labels[id]}
                                        <span className="shrink-0 text-zinc-400">
                                          {c.count} {c.unit === 'releases' ? 'albums' : c.unit} ›
                                        </span>
                                      </button>
                                    )
                                  )
                                })}
                              </section>
                            ),
                        )}
                      </div>
                    </>
                  ) : (
                    <>
                      <div className="flex items-center flex-wrap gap-2">
                        <select
                          aria-label="Issue"
                          value={filter.categories[0] ?? ''}
                          onChange={(e) => {
                            const id = categories.find((c) => c === e.target.value)
                            setFilter({ priorities: [], categories: id ? [id] : [] })
                          }}
                        >
                          <option value="">All issues</option>
                          {categories.map((id) => (
                            <option key={id} value={id}>
                              {labels[id]}
                            </option>
                          ))}
                        </select>
                        <select
                          aria-label="Match status"
                          value={dispositions[0] ?? ''}
                          onChange={(e) => {
                            const d = reviewDispositions.find((d) => d === e.target.value)
                            setDispositions(d ? [d] : [])
                          }}
                        >
                          <option value="">Any status</option>
                          {reviewDispositions.map((d) => (
                            <option key={d} value={d}>
                              {d.replaceAll('_', ' ')}
                            </option>
                          ))}
                        </select>
                        {knownProviders.length > 0 && (
                          <select
                            aria-label="Album match source"
                            value={providerFilter}
                            onChange={(e) => setProviderFilter(e.target.value)}
                          >
                            <option value="">All album sources</option>
                            {knownProviders.map((p) => (
                              <option value={p} key={p}>
                                {p === 'apple' || p === 'apple_music'
                                  ? 'Apple Music'
                                  : p === 'musicbrainz'
                                    ? 'MusicBrainz'
                                    : p === 'wikimedia'
                                      ? 'Wikimedia'
                                      : p.replaceAll('_', ' ')}
                              </option>
                            ))}
                          </select>
                        )}
                        <select
                          className="max-w-56"
                          aria-label="Folder"
                          value={folder}
                          onChange={(e) => setFolder(e.target.value)}
                        >
                          <option value="">All folders</option>
                          {index.paths.map((p) => (
                            <option key={p}>{p}</option>
                          ))}
                        </select>
                        <button onClick={resetJourney}>Reset filters</button>
                        {savedFilter.albumType !== undefined && (
                          <button
                            onClick={() => {
                              resetJourney()
                              setFilter(savedFilter.filter)
                              setSearch(savedFilter.search)
                              setDispositions(savedFilter.dispositions)
                              setFolder(savedFilter.folder ?? '')
                              setAlbumType(savedFilter.albumType ?? '')
                              setProviderFilter(savedFilter.provider ?? '')
                              setMatchAll(!!savedFilter.matchAll)
                              setAllAlbums(!!savedFilter.allAlbums)
                            }}
                          >
                            Use saved filter
                          </button>
                        )}
                      </div>
                      <details className="mt-4">
                        <summary>Filters · {filter.categories.length} issues</summary>
                        <div className="rounded-lg bg-white/5 p-4 mt-3">
                          <select
                            aria-label="Album type"
                            value={albumType}
                            onChange={(e) => setAlbumType(e.target.value)}
                          >
                            <option value="">All album types</option>
                            <option value="album">Albums</option>
                            <option value="compilation">Compilations</option>
                          </select>
                          <button
                            onClick={() => {
                              const selection = {
                                filter,
                                dispositions,
                                search,
                                selectedAlbumId: null,
                                folder,
                                provider: providerFilter,
                                matchAll,
                                allAlbums,
                                albumType,
                              }
                              if (saveQueueState(scopeKey + '.saved', selection)) {
                                setSavedFilter(selection)
                                showToast('Filter saved for this library.')
                              } else showToast('Could not save this filter.')
                            }}
                          >
                            {savedFilter.albumType !== undefined ? 'Replace saved filter' : 'Save filter'}
                          </button>
                          <button aria-pressed={!matchAll} onClick={() => setMatchAll(false)}>
                            Match any
                          </button>
                          <button aria-pressed={matchAll} onClick={() => setMatchAll(true)}>
                            Match all
                          </button>
                          <div className="grid sm:grid-cols-2 gap-2 mt-4">
                            {categories.map((id) => (
                              <label key={id}>
                                <input
                                  type="checkbox"
                                  checked={filter.categories.includes(id)}
                                  onChange={(e) =>
                                    setFilter({
                                      ...filter,
                                      categories: e.target.checked
                                        ? [...filter.categories, id]
                                        : filter.categories.filter((c) => c !== id),
                                    })
                                  }
                                />{' '}
                                {labels[id]}
                              </label>
                            ))}
                          </div>
                          <button
                            className="primary mt-4"
                            onClick={(e) => {
                              const panel = e.currentTarget.closest('details')
                              if (panel) panel.open = false
                            }}
                          >
                            Show {visibleRows.length} albums
                          </button>
                        </div>
                      </details>
                      <p className="my-5 text-zinc-400">
                        {visibleRows.length} albums
                        {laterOnly ? ' · Review later' : ' · ' + queue.affectedTrackCount + ' affected tracks'}
                      </p>
                      {visibleRows.slice(0, limit).map(({ album, problems, evidence, affectedTracks }) => {
                        const item = albumItems.get(album.id)
                        return (
                          <button
                            className="flex w-full text-left gap-4 items-center border-b border-white/10"
                            key={album.id}
                            onClick={() => {
                              directSelection.current = album.id
                              setQueueFinished(false)
                              setSelectedAlbumId(album.id)
                              setPage('album')
                            }}
                          >
                            {!transportBusy && item?.coverArt.selected && (
                              <CurateArtworkThumbnail src={item.coverArt.selected} alt="" />
                            )}
                            <span className="flex-1">
                              <strong>{album.title || 'Untitled album'}</strong>
                              <small className="block text-zinc-400">
                                {item?.composer.selected || item?.albumArtist.selected || 'Unknown artist'} ·{' '}
                                {item?.tracks.length} tracks {skippedIds.has(album.id) && ' · Later'}
                              </small>
                            </span>
                            <span>
                              {problems[0] && labels[problems[0].categoryId]}{' '}
                              {affectedTracks.size > 0 && '· ' + affectedTracks.size + ' tracks'}
                            </span>
                            <span className="text-amber-200">
                              {
                                formatEnrichmentAlbumStatusBadge(
                                  evidence[0]?.status ??
                                    enrichmentByRelease.get(stripCoreReleasePrefix(album.id))?.status ??
                                    'not_evaluated',
                                ).label
                              }{' '}
                              ›
                            </span>
                          </button>
                        )
                      })}
                      {!visibleRows.length && <p>No matching albums. Try a different search or reset filters.</p>}
                      {limit < visibleRows.length && (
                        <button onClick={() => setLimit(limit + 60)}>Show more</button>
                      )}
                    </>
                  )}
                </>
              )}
            </main>
          </div>
        </div>
      ) : <>
      {/* 1. Header Navigation Bar */}
      <header className="h-14 border-b border-white/[0.08] px-6 flex items-center justify-between shrink-0 bg-[#121318]/90 backdrop-blur-md">
        <div className="flex items-center gap-3">
          <button
            onClick={onReturnToAnchor || onBackToLibrary}
            className="p-1.5 rounded-lg bg-white/[0.04] hover:bg-white/[0.08] text-white/70 hover:text-white transition-colors cursor-pointer mr-1"
            title="Return to Library (Esc)"
          >
            <ArrowLeft className="w-4 h-4" />
          </button>
          <div className="w-8 h-8 rounded-lg bg-[#D4AF37]/10 border border-[#D4AF37]/30 flex items-center justify-center text-[#D4AF37]">
            <Sparkles className="w-4 h-4" />
          </div>
          <div>
            <h1 className="text-sm font-semibold tracking-wide text-white">Curate & Metadata Cockpit</h1>
            <p className="text-[10px] text-white/50">Album metadata and artwork</p>
          </div>
        </div>

        {/* Right Action Icons */}
        <div className="flex items-center gap-2">
          {commitQueueHostRef && <div ref={commitQueueHostRef} />}
          <AutoEnrichmentHeaderStrip
            status={enrichmentStatus}
            busy={enrichmentBusy}
            onTogglePause={async () => {
              if (!engineClient || !enrichmentStatus) return
              setEnrichmentBusy(true)
              try {
                const next = await engineClient.controlEnrichment({
                  action: enrichmentStatus.userPaused ? 'resume' : 'pause',
                })
                setEnrichmentStatus(next)
                showToast(
                  next.userPaused
                    ? 'Background Auto-Enrichment paused.'
                    : 'Background Auto-Enrichment resumed (idle/cooldown gated).',
                )
              } catch (err: any) {
                showToast(err?.message || 'Could not update Auto-Enrichment state.')
              } finally {
                setEnrichmentBusy(false)
              }
            }}
          />
          {/* Audiophile Transport Status / Control */}
          {isPlaying ? (
            onStopPlayback ? (
              <button
                type="button"
                data-testid="btn-stop-playback"
                onClick={handleStopPlayback}
                disabled={stoppingPlayback}
                className="px-2.5 py-1.5 rounded-lg text-xs font-medium border transition-colors flex items-center gap-1.5 bg-amber-500/20 hover:bg-amber-500/30 text-amber-200 border-amber-500/40 cursor-pointer disabled:opacity-60"
                title="Playback is active or paused (Bus Silent — zero disk I/O). Click to stop playback and unlock Curate immediately."
              >
                <Square className="w-3 h-3 fill-current text-amber-300" />
                <span className="text-[11px]">{stoppingPlayback ? 'Stopping…' : 'Stop Playback'}</span>
              </button>
            ) : (
              <div
                className="px-2.5 py-1.5 rounded-lg text-xs font-medium border transition-colors flex items-center gap-1.5 bg-amber-500/20 text-amber-300 border-amber-500/40"
                title="Playback is active or paused (Bus Silent — zero disk I/O)."
              >
                <Volume2 className="w-3.5 h-3.5 text-amber-400" />
                <span className="text-[11px]">Playing (Bus Silent)</span>
              </div>
            )
          ) : cooldown ? (
            <div
              data-testid="curate-transport-cooldown"
              className="px-2.5 py-1.5 rounded-lg text-xs font-medium border transition-colors flex items-center gap-1.5 bg-amber-500/10 text-amber-200 border-amber-500/30"
              title="Waiting 30s after stopping playback before resuming disk I/O."
            >
              <Pause className="w-3.5 h-3.5 text-amber-300" />
              <span className="text-[11px]">Bus Cooldown (30s)</span>
            </div>
          ) : (
            <div
              className="px-2.5 py-1.5 rounded-lg text-xs font-medium border transition-colors flex items-center gap-1.5 bg-white/[0.04] text-white/60 border-white/[0.08]"
              title="Audio Engine Idle"
            >
              <Pause className="w-3.5 h-3.5" />
              <span className="text-[11px]">Engine Idle</span>
            </div>
          )}

          <button
            onClick={() => setIsRulesModalOpen(true)}
            className="px-2.5 py-1.5 rounded-lg bg-white/[0.04] hover:bg-white/[0.08] text-white/70 hover:text-white text-xs border border-white/[0.08] transition-colors flex items-center gap-1.5 cursor-pointer"
          >
            <BookOpen className="w-3.5 h-3.5 text-[#D4AF37]" />
            <span>Learned Rules ({learnedRules.length})</span>
          </button>
        </div>
      </header>

      {/* 2. Main Body Split Deck */}
      <div className="flex-1 flex overflow-hidden">
        <div className={`relative shrink-0 overflow-hidden border-r border-white/10 bg-[#121318] motion-safe:transition-[width] motion-safe:duration-200 motion-safe:ease-in-out ${showFilters ? 'w-52 xl:w-64' : 'w-9'}`}>
          <div className="relative z-10 flex h-10 items-center justify-end gap-1 border-b border-white/[0.06] px-1">
            {showFilters && <span className="mr-auto pl-2 text-xs font-semibold text-zinc-300">Filters</span>}
            {showFilters && hasActiveFilters && (
              <button
                type="button"
                aria-label="Reset Filters"
                title="Reset Filters"
                onClick={() => {
                  setDispositions([])
                  setSearch('')
                  changeFilter({ priorities: [], categories: [] })
                }}
                className="flex cursor-pointer items-center gap-1 rounded px-1.5 py-1 text-[11px] font-medium text-zinc-400 transition-colors hover:bg-white/[0.08] hover:text-white"
              >
                <RotateCcw aria-hidden="true" className="h-3 w-3" />
                <span>Reset</span>
              </button>
            )}
            <button
              ref={filterToggleRef}
              type="button"
              aria-label={filterToggleLabel}
              aria-controls="curate-filters"
              aria-expanded={showFilters}
              title={filterToggleLabel}
              className={`cursor-pointer rounded-lg p-1.5 transition-colors hover:bg-white/[0.08] hover:text-white focus-visible:outline focus-visible:outline-cyan-300 ${
                !showFilters && hasActiveFilters
                  ? 'bg-amber-400/15 text-amber-300 ring-1 ring-amber-400/30'
                  : 'text-white/70 aria-expanded:bg-white/[0.08] aria-expanded:text-white'
              }`}
              onClick={() => setShowFilters(visible => !visible)}
            >
              <PanelLeft aria-hidden="true" className="h-4 w-4" />
            </button>
          </div>
          <div inert={!showFilters}
            className={`absolute bottom-0 right-0 top-10 flex motion-safe:transition-transform motion-safe:duration-200 motion-safe:ease-in-out ${showFilters ? '' : '-translate-x-9'}`}>
            <CurateFilterBar summary={problemSummary} settings={prioritySettings} filter={filter}
              albums={albums} onFilterChange={changeFilter} hideReset />
          </div>
        </div>
        {/* Left Album Rail */}
        <aside className="w-60 border-r border-white/[0.08] bg-[#0A0B0E] flex flex-col shrink-0 xl:w-72">
          <div className="p-3 border-b border-white/[0.06] flex items-center justify-end">
            <button
              onClick={openCommitPreview}
              disabled={isBatchCommitting || Boolean(stagingAlbumId || queuingAlbumId)}
              title={
                transportBusy
                  ? 'Queue staged albums — files update after playback stops and the 30s cooldown finishes'
                  : undefined
              }
              className={`px-2.5 py-1 rounded font-semibold text-[11px] cursor-pointer transition-colors shadow-sm disabled:opacity-50 ${
                stagedIds.size > 0
                  ? 'bg-emerald-500 hover:bg-emerald-400 text-black'
                  : 'bg-white/[0.06] hover:bg-white/[0.1] text-zinc-400 border border-white/10'
              }`}
            >
              {isBatchCommitting
                ? 'Preparing queue…'
                : `Commit All (${stagedIds.size})`}
            </button>
          </div>

          <div className="shrink-0 space-y-2 border-b border-white/[0.06] px-3 py-2.5">
            <div className="flex items-start justify-between gap-2">
              <div className="min-w-0">
                <h2 className="flex items-center gap-1.5 text-xs font-semibold text-white">
                  {filter.categories.length === 1 ? (
                    <>
                      <span className="shrink-0 rounded bg-rose-500/20 px-1.5 py-0.5 text-[10px] font-bold text-rose-300">
                        {prioritySettings[filter.categories[0]]}
                      </span>
                      <span className="truncate">{labels[filter.categories[0]]}</span>
                    </>
                  ) : (
                    <span className="truncate">Albums requiring attention</span>
                  )}
                </h2>
                <p className="mt-0.5 text-[11px] text-zinc-400 tabular-nums">
                  {railAlbums.length} {railAlbums.length === 1 ? 'album' : 'albums'} • {filteredTrackCount} affected {filteredTrackCount === 1 ? 'track' : 'tracks'}
                </p>
              </div>
              {!showFilters && (
                <button
                  type="button"
                  onClick={() => setShowFilters(true)}
                  className="flex shrink-0 cursor-pointer items-center gap-1 rounded-md border border-white/15 bg-white/[0.05] px-2 py-1 text-[11px] font-medium text-zinc-200 transition-colors hover:bg-white/[0.1] hover:text-white"
                >
                  <SlidersHorizontal aria-hidden="true" className="h-3 w-3" />
                  <span>Open Filters</span>
                </button>
              )}
            </div>

            {hasActiveFilters && (
              <div className="flex flex-wrap items-center gap-1.5" aria-label="Active filters">
                {filter.priorities
                  .filter(tier => !filter.categories.some(cat => prioritySettings[cat] === tier))
                  .map(tier => (
                    <button
                      key={tier}
                      type="button"
                      onClick={() => changeFilter({ ...filter, priorities: filter.priorities.filter(p => p !== tier) })}
                      className="inline-flex items-center gap-1 rounded-full border border-rose-400/30 bg-rose-500/15 px-2 py-0.5 text-[10px] font-medium text-rose-200 transition-colors hover:bg-rose-500/25"
                    >
                      <span>{tier} · {priorityChipNames[tier] ?? tier}</span>
                      <X aria-hidden="true" className="h-2.5 w-2.5" />
                    </button>
                  ))}
                {filter.categories.map(categoryId => (
                  <button
                    key={categoryId}
                    type="button"
                    onClick={() => changeFilter({ ...filter, categories: filter.categories.filter(c => c !== categoryId) })}
                    className="inline-flex max-w-full items-center gap-1 rounded-full border border-amber-400/40 bg-amber-400/15 px-2 py-0.5 text-[10px] font-medium text-amber-200 transition-colors hover:bg-amber-400/25"
                  >
                    <span className="truncate">
                      {labels[categoryId]} ({problemSummary.categoryCounts[categoryId].count})
                    </span>
                    <X aria-hidden="true" className="h-2.5 w-2.5 shrink-0" />
                  </button>
                ))}
                {filter.selectedAlbumIdFilter && (
                  <button
                    type="button"
                    onClick={() => changeFilter({ ...filter, selectedAlbumIdFilter: undefined })}
                    className="inline-flex max-w-full items-center gap-1 rounded-full border border-cyan-400/30 bg-cyan-500/15 px-2 py-0.5 text-[10px] font-medium text-cyan-200 transition-colors hover:bg-cyan-500/25"
                  >
                    <span className="truncate">
                      {albums.find(a => a.id === filter.selectedAlbumIdFilter)?.title ?? 'Selected album'}
                    </span>
                    <X aria-hidden="true" className="h-2.5 w-2.5 shrink-0" />
                  </button>
                )}
              </div>
            )}

            {engineClient && (
              <div className="flex flex-wrap items-center gap-1" role="group" aria-label="Enrichment Filter">
                {reviewDispositions.map(key => {
                  const label = ({
                    auto_applied: 'Auto', needs_review: 'Review', user_locked: 'Locked', no_match: 'No match',
                    failed: 'Failed', pending: 'Pending', not_evaluated: 'Not evaluated', artist_review: 'Artist review',
                  })[key]
                  return (
                    <button key={key} type="button" aria-pressed={dispositions.includes(key)}
                      disabled={key === 'artist_review' && reviewProjection === null}
                      onClick={() => {
                        directSelection.current = null
                        setQueueFinished(false)
                        setSkippedIds(new Set())
                        setDispositions(current => current.includes(key) ? current.filter(value => value !== key) : [...current, key])
                      }}
                      className="px-2 py-0.5 rounded-full text-[10px] border border-white/10 text-white/70 aria-pressed:bg-amber-400/20 aria-pressed:text-amber-200 disabled:opacity-40">
                      {label}
                    </button>
                  )
                })}
                {reviewUnavailable && <p role="status" className="w-full text-[10px] text-zinc-400">Detailed field review unavailable. Showing cached or album-level information. <button type="button" disabled={isPlaying} className="text-cyan-300" onClick={() => void refreshEnrichmentState()}>Retry review</button></p>}
              </div>
            )}
            <input type="search" aria-label="Search filtered albums" value={search}
              onChange={event => {
                directSelection.current = null
                setQueueFinished(false)
                setSkippedIds(new Set())
                setSearch(event.target.value)
              }}
              placeholder="Search filtered albums..."
              className="mt-1 w-full rounded-md border border-white/15 bg-black/30 px-2 py-1 text-xs" />
            <div className="flex items-center gap-3 text-[11px] text-zinc-400">
              <button type="button" disabled={!selectedAlbumId} onClick={() => {
                if (!selectedAlbumId) return
                setSkippedIds(previous => new Set([...previous, selectedAlbumId]))
                const next = filteredAlbums[filteredAlbums.findIndex(album => album.id === selectedAlbumId) + 1]
                directSelection.current = null
                setQueueFinished(!next)
                setSelectedAlbumId(next?.id ?? null)
              }} className="text-cyan-300 disabled:text-zinc-500">Skip</button>
              <span>{skippedIds.size} skipped</span>
              {queueFinished && <button type="button" className="text-cyan-300" onClick={() => {
                setQueueFinished(false)
                setSelectedAlbumId(filteredAlbums.find(album => skippedIds.has(album.id))?.id ?? filteredAlbums[0]?.id ?? null)
                setSkippedIds(new Set())
              }}>Resume queue</button>}
            </div>
          </div>
          <div className="flex-1 overflow-y-auto divide-y divide-white/[0.04]">
            {railAlbums.map((alb) => {
              const discriminator = formatAlbumDiscriminator(alb)
              const enrichInfo = enrichmentByRelease.get(stripCoreReleasePrefix(alb.id))
              const enrichBadge =
                enrichInfo
                  ? formatEnrichmentAlbumStatusBadge(enrichInfo.status)
                  : null
              return (
                <div
                  key={alb.id}
                  data-testid="curate-album-item"
                  data-album-id={alb.id}
                  role="button"
                  tabIndex={0}
                  aria-pressed={selectedAlbumId === alb.id}
                  onClick={() => {
                    directSelection.current = null
                    setQueueFinished(false)
                    setSelectedAlbumId(alb.id)
                  }}
                  onKeyDown={event => {
                    if (event.key === 'Enter' || event.key === ' ') {
                      event.preventDefault()
                      directSelection.current = null
                    setQueueFinished(false)
                      setSelectedAlbumId(alb.id)
                    }
                  }}
                  className={`p-3.5 transition-colors cursor-pointer flex gap-3 ${
                    selectedAlbum?.id === alb.id
                      ? 'bg-white/[0.08] border-l-2 border-[#D4AF37]'
                      : 'hover:bg-white/[0.03]'
                  }`}
                >
                  <CurateArtworkThumbnail
                    src={alb.coverArt.selected || alb.coverArt.apple || alb.coverArt.local || null}
                    alt={alb.currentTitle}
                    className="w-12 h-12 rounded-lg shrink-0 border border-white/10"
                    testId={`curate-rail-cover-${alb.id}`}
                  />
                  <div className="flex-1 min-w-0">
                    <h3 className="text-xs font-medium text-white truncate">{alb.albumTitle.selected || alb.currentTitle}</h3>
                    <p className="text-[11px] text-white/50 truncate mt-0.5">
                      {alb.albumArtist.selected || 'Unknown Artist'} • {alb.year.selected || '—'}
                      {discriminator ? ` • ${discriminator}` : ''}
                    </p>
                    <div className="flex flex-wrap items-center gap-1.5 mt-1.5">
                      <span className="text-[10px] px-1.5 py-0.2 rounded bg-white/[0.06] text-white/60">
                        {alb.tracks.length} {alb.tracks.length === 1 ? 'track' : 'tracks'}
                      </span>
                      {alb.offsetApplied !== undefined && (
                        <span className="text-[10px] px-1.5 py-0.2 rounded bg-[#D4AF37]/20 text-[#D4AF37] font-mono">
                          +{alb.offsetApplied} offset
                        </span>
                      )}
                      {stagedIds.has(alb.id) && (
                        <span className="text-[9px] px-1.5 py-0.2 rounded bg-emerald-500/20 text-emerald-300 font-medium">
                          ✓ Staged
                        </span>
                      )}
                      {enrichBadge && (
                        <span className={`text-[9px] px-1.5 py-0.2 rounded border font-medium ${enrichBadge.className}`}>
                          {enrichBadge.label}
                        </span>
                      )}
                      {filter.categories.length !== 1 && queueRowsById.get(alb.id)?.problems.slice().sort((a, b) => a.priority.localeCompare(b.priority)).slice(0, 1).map(problem => (
                        <span key={problem.categoryId} title={labels[problem.categoryId]}
                          className="min-w-0 truncate rounded bg-amber-500/20 px-1.5 text-[9px] text-amber-300">
                          {problem.priority} · {labels[problem.categoryId]}
                        </span>
                      ))}
                    </div>
                  </div>
                </div>
              )
            })}

            {railAlbums.length === 0 && (
              <div className="p-8 text-center text-white/40 text-xs">
                {hasActiveFilters ? (
                  <>No albums match the current filters
                    {!!dispositions.length && <button className="block mx-auto mt-2 text-cyan-300" onClick={() => setDispositions([])}>Clear status</button>}
                    <button className="block mx-auto mt-2 text-cyan-300" onClick={() => changeFilter({ priorities: [], categories: [] })}>Reset Filters</button>
                  </>
                ) : 'No albums need curation'}
              </div>
            )}
          </div>
        </aside>

        {/* Center Reconciliation Workbench */}
        {selectedAlbum ? (
          <main className="flex-1 flex flex-col bg-[#0E0F12] overflow-y-auto p-6 space-y-6 pb-48">


            {/* Header for Active Album */}
            <div className="flex items-center justify-between gap-4 pb-4 border-b border-white/[0.08]">
              <div className="flex items-center gap-2 min-w-0 flex-1">
                {(() => {
                  const displayFolderPath =
                    selectedAlbum.rawRelease?.folderPath ||
                    selectedAlbum.rawTracks?.[0]?.folderPath ||
                    selectedAlbum.folderName
                  return (
                    <span
                      className="inline-flex items-center gap-1.5 text-[11px] font-mono px-2.5 py-1 rounded bg-white/[0.06] text-white/75 min-w-0 max-w-full select-text"
                      title={displayFolderPath}
                    >
                      <FolderOpen className="w-3.5 h-3.5 text-amber-400/75 shrink-0" />
                      <span className="truncate">{displayFolderPath}</span>
                    </span>
                  )
                })()}
              </div>

              <div className="flex items-center gap-2.5 shrink-0">
                {Boolean(problemSummary.albumProblems.get(selectedAlbum.id)?.length) && (
                  <label className="text-xs text-white/70">
                    <select aria-label="Dismiss Problem" value="" onChange={event =>
                      updateDismissals(saveDismissedProblem(selectedAlbum.id, event.target.value as CurateProblemCategoryId, selectedAlbum.rawTracks))
                    } className="rounded border border-white/10 bg-zinc-900 p-1.5">
                      <option value="" disabled>Dismiss Problem</option>
                      {problemSummary.albumProblems.get(selectedAlbum.id)?.map(problem =>
                        <option key={problem.categoryId} value={problem.categoryId}>{labels[problem.categoryId]}</option>
                      )}
                    </select>
                  </label>
                )}
                {/* Re-Query / Paste Store Link Button */}
                <button
                  onClick={() => setIsReQueryOpen(!isReQueryOpen)}
                  className={`px-3 py-1.5 rounded-lg text-xs font-medium border transition-colors flex items-center gap-1.5 cursor-pointer ${
                    isReQueryOpen
                      ? 'bg-cyan-500/20 text-cyan-300 border-cyan-500/40 shadow-sm'
                      : 'bg-white/[0.06] hover:bg-white/[0.1] text-white/80 border-white/10'
                  }`}
                  title="Toggle Steer Providers and AI Grounding bar"
                >
                  <Link2 className="w-3.5 h-3.5" />
                  <span>{isReQueryOpen ? 'Hide Query' : 'Re-Query / Paste Store Link'}</span>
                </button>

                {/* Stage Button (writes to Cadence Cache, keeps writable albums queued, and advances) */}
                {activeUndoDecision && engineClient?.undoEnrichmentDecision && (
                  <button
                    onClick={handleUndoLastDecision}
                    disabled={undoingDecision}
                    data-testid="btn-undo-last-decision"
                    className="px-2.5 py-1.5 rounded-lg bg-amber-500/15 hover:bg-amber-500/25 text-amber-200 font-medium text-xs border border-amber-400/30 transition-all cursor-pointer flex items-center gap-1 disabled:opacity-50"
                    title={`Undo last saved decision on "${activeUndoDecision.title}"`}
                  >
                    <RotateCcw className="w-3.5 h-3.5" />
                    <span>{undoingDecision ? 'Undoing…' : 'Undo'}</span>
                  </button>
                )}
                <button
                  onClick={() => void handleStage()}
                  disabled={Boolean((transportBusy && engineClient && !cachedEnrichmentDetail) || stagingAlbumId || queuingAlbumId || selectedCommitReconciled || isBatchCommitting)}
                  data-testid="btn-stage-next"
                  className="px-3.5 py-1.5 rounded-lg bg-white/[0.08] hover:bg-white/[0.12] text-white font-medium text-xs border border-white/20 transition-all cursor-pointer flex items-center gap-1.5 disabled:opacity-50"
                  title={
                    transportBusy && engineClient && !cachedEnrichmentDetail
                      ? 'Stop playback to load album evidence before saving'
                      : transportBusy
                        ? 'Save to Cadence Cache (syncs after playback stops)'
                        : 'Save to Cadence Cache (live in Listen; audio files untouched)'
                  }
                >
                  <Check className="w-3.5 h-3.5 text-emerald-400" />
                  <span>{stagingAlbumId === selectedAlbum.id ? 'Staging…' : 'Stage & Next'}</span>
                </button>

                {/* Commit staged/selected metadata directly to audio files */}
                <button
                  onClick={handleCommitAlbum}
                  disabled={Boolean((transportBusy && engineClient && !cachedEnrichmentDetail) || isEngineReadOnly || isSelectedAlbumDsdOnly || stagingAlbumId || queuingAlbumId || selectedCommitConfirmed || isBatchCommitting)}
                  data-testid="btn-commit-album"
                  className="px-4 py-1.5 rounded-lg bg-[#D4AF37] hover:bg-[#c29e2f] text-black font-semibold text-xs transition-colors cursor-pointer shadow-md flex items-center gap-1.5 disabled:opacity-50"
                  title={
                    transportBusy && engineClient && !cachedEnrichmentDetail
                      ? 'Stop playback to load album evidence before committing'
                      : isEngineReadOnly
                        ? 'Read-Only Media Root — Tag writes disabled on this Engine'
                        : isSelectedAlbumDsdOnly
                          ? 'DSD files (.dsf/.dff) cannot have embedded tags rewritten — use Stage & Next to save in Cadence Cache'
                          : transportBusy
                            ? 'Queue commit — files will be updated after playback stops and the 30s cooldown finishes'
                            : 'Write the staged/selected metadata into embedded audio file tags'
                  }
                >
                  <CheckCircle2 className="w-3.5 h-3.5" />
                  <span>
                    {queuingAlbumId
                      ? queuingProgress
                        ? `Queuing ${queuingProgress.current}/${queuingProgress.total}…`
                        : 'Queuing…'
                      : 'Commit Album'}
                  </span>
                </button>
              </div>
            </div>

            {isEngineReadOnly && (
              <div role="status" className="mx-4 rounded-xl border border-amber-500/30 bg-amber-950/30 px-4 py-2.5 text-xs text-amber-200">
                Read-Only Media Root — Tag writes disabled on this Engine. You can still stage drafts and inspect dry-run diffs; grant write access on the Engine host to write embedded tags.
              </div>
            )}

            {selectedCommitStatuses.has('failed') && (
              <div role="status" className="flex flex-wrap gap-2 px-4 text-xs text-amber-200">
                <span>{selectedCommitError || 'Tag writing failed.'}</span>
                <button className="underline" onClick={async () => {
                  await handleCommitAlbum()
                }}>Retry failed tracks</button>
              </div>
            )}
            {loadedDrafts.current.get(selectedAlbum.id)?.restored && !loadedDrafts.current.get(selectedAlbum.id)?.draft.revision && !selectedCommitConfirmed && (
              <p role="status" className="px-4 text-xs text-amber-200">
                Saved provider proposals without verified dependencies need review. Refresh evidence to evaluate them against this album.
              </p>
            )}
            {Boolean(selectedAlbum.heldTrackEdits?.length) && (
              <p role="status" className="px-4 text-xs text-amber-200">
                Some track edits are held for review because their original tracks are absent from this album.
              </p>
            )}
            {draftSaveError === selectedAlbum.id && (
              <div role="alert" className="px-4 py-3 text-xs bg-red-500/10 text-red-200">
                Curate could not save this draft.
                <button
                  className="ml-3 underline"
                  onClick={() => void saveAlbumDraft(selectedAlbum).catch(() => {})}
                >
                  Retry save
                </button>
              </div>
            )}
            {/* Steer Providers & AI Grounding Bar */}
            {isReQueryOpen && (
              <form
                onSubmit={submitProviderSearch}
                className="p-3 rounded-xl bg-black/60 border border-cyan-500/30 flex flex-wrap items-center gap-2.5 shadow-xl transition-all"
              >
                <div className="flex items-center gap-1.5 text-cyan-400 font-medium text-xs shrink-0">
                  <Search className="w-3.5 h-3.5" />
                  <span>Steer Providers:</span>
                </div>

                {/* Album Input */}
                <div className="relative w-40">
                  <input
                    type="text"
                    value={steerAlbum}
                    onChange={(e) => setSteerAlbum(e.target.value)}
                    placeholder="Album Title"
                    data-testid="input-steer-album"
                    className="w-full px-2.5 py-1.5 rounded-lg bg-white/[0.06] border border-white/10 text-white text-xs focus:outline-none focus:border-[#D4AF37]/60"
                  />
                  <span className="absolute right-2 top-2 text-[9px] font-mono text-white/40 pointer-events-none uppercase">Album</span>
                </div>

                {/* Artist / Composer Input */}
                <div className="relative w-40">
                  <input
                    type="text"
                    value={steerArtist}
                    onChange={(e) => setSteerArtist(e.target.value)}
                    placeholder="Artist / Composer"
                    data-testid="input-steer-artist"
                    className="w-full px-2.5 py-1.5 rounded-lg bg-white/[0.06] border border-white/10 text-white text-xs focus:outline-none focus:border-[#D4AF37]/60"
                  />
                  <span className="absolute right-2 top-2 text-[9px] font-mono text-white/40 pointer-events-none uppercase">Artist</span>
                </div>

                {/* Year Input */}
                <div className="relative w-24">
                  <input
                    type="text"
                    value={steerYear}
                    onChange={(e) => setSteerYear(e.target.value)}
                    placeholder="Year"
                    className="w-full px-2.5 py-1.5 rounded-lg bg-white/[0.06] border border-white/10 text-white text-xs focus:outline-none focus:border-[#D4AF37]/60"
                  />
                  <span className="absolute right-2 top-2 text-[9px] font-mono text-white/40 pointer-events-none uppercase">Year</span>
                </div>

                <span className="text-xs text-white/40 font-medium">or</span>

                {/* Grounding URL Input */}
                <div className="relative flex-1 min-w-[260px]">
                  <input
                    type="url"
                    value={steerGroundingUrl}
                    onChange={(e) => setSteerGroundingUrl(e.target.value)}
                    placeholder="Paste Wikipedia / Apple Music / Spotify / Discogs / MusicBrainz URL for AI Grounding..."
                    className="w-full pl-8 pr-3 py-1.5 rounded-lg bg-white/[0.06] border border-white/10 text-white placeholder:text-white/40 text-xs focus:outline-none focus:border-cyan-400/60"
                  />
                  <Link2 className="w-3.5 h-3.5 text-cyan-400 absolute left-2.5 top-2.5 pointer-events-none" />
                </div>

                {/* Fetch & Anchor Button */}
                <button
                  type="submit"
                  data-testid="btn-fetch-anchor"
                  disabled={isSteeringLoading || (!steerAlbum.trim() && !steerGroundingUrl.trim())}
                  className="px-4 py-1.5 rounded-lg bg-cyan-500 hover:bg-cyan-400 text-black font-semibold text-xs flex items-center gap-1.5 cursor-pointer shadow-md shadow-cyan-500/20 disabled:opacity-50 transition-all shrink-0"
                >
                  {isSteeringLoading ? (
                    <RotateCcw className="w-3.5 h-3.5 animate-spin" />
                  ) : (
                    <Sparkles className="w-3.5 h-3.5" />
                  )}
                  <span>Refresh Evidence</span>
                </button>

                <SteerProgressBar
                  phase={traceCurrentPhase}
                  message={traceProgressMessage}
                  outcomeStatus={traceOutcomeStatus}
                  isFetching={isSteeringLoading || traceStatus === 'fetching'}
                  evidenceSaveFailed={traceStatus === 'save_error'}
                  cancelled={traceStatus === 'cancelled'}
                  onCancel={isSteeringLoading ? cancelRefresh : undefined}
                  onToggleRationale={toggleTraceDrawer}
                  hasTrace={Boolean(selectedAlbum)}
                />
              </form>
            )}

            {/* Interactive Learned Rule Confirmation Banners */}
            {selectedAlbum.composer.selected &&
              selectedAlbum.albumArtist.selected !== selectedAlbum.composer.selected &&
              !dismissedPrompts.has('prompt_composer_artist') && (
                <div className="p-3 rounded-xl bg-amber-500/10 border border-amber-500/30 flex items-center justify-between animate-fade-in shadow-md">
                  <div className="flex items-center gap-2.5">
                    <Sparkles className="w-4 h-4 text-[#D4AF37] shrink-0" />
                    <div>
                      <span className="text-xs font-semibold text-white">Indian Soundtrack Rule:</span>{' '}
                      <span className="text-xs text-white/80">
                        Set Album Artist equal to Composer (<strong>{selectedAlbum.composer.selected}</strong>)?
                      </span>
                    </div>
                  </div>
                  <div className="flex items-center gap-2">
                    <button
                      onClick={() => {
                        setAlbumItems((prev) => {
                          const next = new Map(prev)
                          const curr = next.get(selectedAlbum.id)
                          if (curr) {
                            next.set(selectedAlbum.id, {
                              ...curr,
                              albumArtist: { ...curr.albumArtist, selected: curr.composer.selected, userOverridden: true },
                            })
                          }
                          return next
                        })
                        behavioralLearningService.updateConventions({ albumArtistEqualsComposerForIndianSoundtracks: true })
                        setConventions(behavioralLearningService.getConventions())
                        showToast(`✓ Learned convention: Album Artist = Composer for Indian soundtracks!`)
                      }}
                      className="px-3 py-1 rounded bg-[#D4AF37] hover:bg-[#c29e2f] text-black font-semibold text-xs cursor-pointer transition-colors shadow-sm"
                    >
                      Apply & Remember Always
                    </button>
                    <button
                      onClick={() => setDismissedPrompts((prev) => new Set(prev).add('prompt_composer_artist'))}
                      className="p-1 text-white/40 hover:text-white cursor-pointer"
                      title="Dismiss prompt"
                    >
                      <X className="w-4 h-4" />
                    </button>
                  </div>
                </div>
              )}

            {(() => {
              const targetSoundtrackGenre = `${detectedLanguage} Film Soundtrack`
              const currentGenre = selectedAlbum.genre.selected || ''
              const isSoundtrackLike =
                currentGenre.toLowerCase().includes('soundtrack') ||
                currentGenre.toLowerCase().includes('film') ||
                currentGenre.toLowerCase().includes('ost') ||
                isCompilationAlbum

              const currentGenreLower = currentGenre.toLowerCase();
              const langLower = detectedLanguage.toLowerCase();
              const alreadyMatchesLang = currentGenreLower.includes(langLower) && (currentGenreLower.includes('soundtrack') || currentGenreLower.includes('film') || currentGenreLower.includes('music'));

              if (!isSoundtrackLike || currentGenre === targetSoundtrackGenre || alreadyMatchesLang || dismissedPrompts.has('prompt_genre')) {
                return null;
              }

              return (
                <div className="p-3 rounded-xl bg-cyan-500/10 border border-cyan-500/30 flex items-center justify-between animate-fade-in shadow-md">
                  <div className="flex items-center gap-2.5">
                    <Sparkles className="w-4 h-4 text-cyan-400 shrink-0" />
                    <div>
                      <span className="text-xs font-semibold text-white">Soundtrack Genre Rule:</span>{' '}
                      <span className="text-xs text-white/80">
                        Standardize Genre as <strong>{targetSoundtrackGenre}</strong>?
                      </span>
                    </div>
                  </div>
                  <div className="flex items-center gap-2">
                    <button
                      onClick={() => {
                        setAlbumItems((prev) => {
                          const next = new Map(prev)
                          const curr = next.get(selectedAlbum.id)
                          if (curr) {
                            next.set(selectedAlbum.id, {
                              ...curr,
                              genre: { ...curr.genre, selected: targetSoundtrackGenre, userOverridden: true },
                            })
                          }
                          return next
                        })
                        behavioralLearningService.updateConventions({
                          languagePrefixedSoundtrackGenre: true,
                          defaultSoundtrackLanguage: detectedLanguage,
                        })
                        setConventions(behavioralLearningService.getConventions())
                        showToast(`✓ Learned convention: ${targetSoundtrackGenre} genre!`)
                      }}
                      className="px-3 py-1 rounded bg-cyan-500 hover:bg-cyan-400 text-black font-semibold text-xs cursor-pointer transition-colors shadow-sm"
                    >
                      Apply & Remember Always
                    </button>
                    <button
                      onClick={() => setDismissedPrompts((prev) => new Set(prev).add('prompt_genre'))}
                      className="p-1 text-white/40 hover:text-white cursor-pointer"
                      title="Dismiss prompt"
                    >
                      <X className="w-4 h-4" />
                    </button>
                  </div>
                </div>
              )
            })()}

            {engineClient && selectedAlbum && (<>
              {selectedAlbum && !!queueRowsById.get(selectedAlbum.id)?.evidence.length && (
                <section className="rounded-lg border border-white/10 p-3 space-y-2 text-xs">
                  <h3 className="font-semibold text-zinc-200">Enrichment review</h3>
                  {queueRowsById.get(selectedAlbum.id)?.evidence.map((item, index) => (
                    <div key={`${item.trackId ?? item.releaseId}-${item.field}-${index}`} className="text-zinc-300">
                      <span className="font-medium">{item.trackId ? selectedAlbum.tracks.find(track => track.trackId === item.trackId)?.localTitle ?? item.trackId : 'Album'} · {item.field.replaceAll('_', ' ')}</span>
                      <span className="block text-zinc-400">{item.status.replaceAll('_', ' ')}{item.reason ? ` · ${item.reason}` : ''}</span>
                    </div>
                  ))}
                </section>
              )}
              <AutoEnrichmentInspectorCard
                key={JSON.stringify([activeEngineId, activeLibraryId, selectedAlbum.id])}
                transportBusy={transportBusy}
                albumId={selectedAlbum.id}
                engineClient={engineClient}
                status={enrichmentStatus}
                refreshNonce={enrichmentRefreshNonce}
                onDetailChange={setCachedEnrichmentDetail}
                onApplyProposal={applyProposalIntoSelected}
                onOpenHistory={toggleTraceDrawer}
                showToast={showToast}
                onCatalogMutated={async () => {
                  await engine?.coreRefreshCatalog()
                  await refreshEnrichmentState()
                }}
              /></>
            )}

            {reviewScope.size>0&&<button className="text-sm text-[#e6c361]" onClick={()=>setShowResolved(v=>!v)}>{focused?'Showing unresolved fields · Show all':'Show unresolved fields only'}</button>}
            {(!focused || !!reviewScope.get('')?.size)&&<>
            {/* TABLE 1: Album-Level 4-Way Metadata Reconciliation Table */}
            <section className="space-y-3">
              <div className="flex items-center justify-between">
                <h2 className="text-xs font-semibold uppercase tracking-wider text-white/70">
                  1. Album-Level Master Metadata
                </h2>
                <span className="text-[11px] text-white/40">
                  Click any provider cell to adopt as Selected • Click <Edit2 className="w-3 h-3 inline text-white/60" /> to provide manual override
                </span>
              </div>

              {selectedChanges && (
                <SelectedOutputCard albumCount={selectedChanges.albumCount} trackCount={selectedChanges.trackCount} />
              )}
              <div className="rounded-xl border border-white/[0.08] overflow-hidden bg-[#121318]/40 shadow-xl">
                <table className="w-full text-left text-xs border-collapse">
                  <thead>
                    <tr className="border-b border-white/[0.08] bg-white/[0.02] text-white/40 text-[11px] font-mono">
                      <th className="py-2.5 px-4 w-32">Field</th>
                      <th className="py-2.5 px-4 w-1/5">Local File Tag</th>
                      <th className="py-2.5 px-4 w-1/5 text-[#D4AF37]">Apple Music Master</th>
                      <th className="py-2.5 px-4 w-1/5">MusicBrainz Archive</th>
                      <th className="py-2.5 px-4 w-1/5 text-cyan-400">Gemini AI Master</th>
                      <th className="py-2.5 px-4 w-1/4 text-emerald-400 font-semibold bg-emerald-500/[0.03]">
                        Selected Output
                        <button type="button" onClick={() => acceptSuggestions(false)}
                          disabled={focused||Boolean(stagingAlbumId || queuingAlbumId || isBatchCommitting)}
                          className="mt-1 block rounded border border-emerald-500/40 px-2 py-1 text-[10px] hover:bg-emerald-500/15 disabled:opacity-50">
                          Accept Suggestions
                        </button>
                      </th>
                    </tr>
                  </thead>
                  <tbody className="divide-y divide-white/[0.04]">
                    {/* Album Title */}
                    {showField('album')&&renderFieldRow('albumTitle', 'Album Title', selectedAlbum.albumTitle)}
                    {/* Album Artist */}
                    {showField('album_artist')&&renderFieldRow('albumArtist', 'Album Artist', selectedAlbum.albumArtist)}
                    {/* Composer */}
                    {showField('composer')&&renderFieldRow('composer', 'Composer', selectedAlbum.composer)}
                    {/* Release Year */}
                    {showField('year')&&renderFieldRow('year', 'Release Year', selectedAlbum.year)}
                    {/* Cover Art */}
                    {!focused&&renderArtworkRow(selectedAlbum.coverArt)}
                    {/* Genre */}
                    {showField('genre')&&renderFieldRow('genre', 'Genre', selectedAlbum.genre)}
                  </tbody>
                </table>
              </div>
            </section>

              </>}
              {!focused&&genreFilterPreview && (
                <dl className="flex flex-wrap gap-x-6 gap-y-2 rounded-lg border border-white/10 px-3 py-2 text-xs">
                  <div>
                    <dt className="text-zinc-400">Genre used in filters</dt>
                    <dd className="mt-0.5 text-zinc-100">{genreFilterPreview.current}</dd>
                  </div>
                  {genreFilterPreview.pending && (
                    <div>
                      <dt className="text-zinc-400">Genre after applying selected output</dt>
                      <dd className="mt-0.5 text-amber-200">{genreFilterPreview.pending}</dd>
                    </div>
                  )}
                </dl>
              )}

            {/* TABLE 2: Track-Level 4-Way Metadata Reconciliation Table */}
            <section className="space-y-3 pt-2">
              <div className="flex items-center justify-between">
                <div className="flex items-center gap-2">
                  <h2 className="text-xs font-semibold uppercase tracking-wider text-white/70">
                    2. Track-Level Metadata & Performers
                  </h2>
                  {selectedAlbum.offsetApplied !== undefined && (
                    <span className="text-[10px] px-2 py-0.5 rounded bg-[#D4AF37]/20 text-[#D4AF37] font-mono border border-[#D4AF37]/30">
                      Candidate Sequence Offset {selectedAlbum.offsetApplied > 0 ? `+${selectedAlbum.offsetApplied}` : selectedAlbum.offsetApplied}
                    </span>
                  )}
                </div>

                {/* Bulk Adoption Actions */}
                <div className="flex items-center gap-1.5 text-[11px]">
                  <span className="text-white/40 mr-1">Use Track Artist Credits</span>
                  <button
                    onClick={() => handleAdoptAllTracks('apple')}
                    className="px-2 py-1 rounded bg-[#D4AF37]/10 hover:bg-[#D4AF37]/20 text-[#D4AF37] border border-[#D4AF37]/30 cursor-pointer"
                  >
                    Apple Music
                  </button>
                  <button
                    onClick={() => handleAdoptAllTracks('musicbrainz')}
                    className="px-2 py-1 rounded bg-white/[0.06] hover:bg-white/[0.12] text-white/80 border border-white/15 cursor-pointer"
                  >
                    MusicBrainz
                  </button>
                  <button
                    onClick={() => handleAdoptAllTracks('ai')}
                    className="px-2 py-1 rounded bg-cyan-500/10 hover:bg-cyan-500/20 text-cyan-300 border border-cyan-500/30 cursor-pointer"
                  >
                    Gemini AI
                  </button>
                  <button
                    onClick={() => handleAdoptAllTracks('local')}
                    className="px-2 py-1 rounded bg-white/[0.04] hover:bg-white/[0.08] text-white/60 border border-white/10 cursor-pointer"
                  >
                    Reset Local
                  </button>
                </div>
              </div>

              <div className="rounded-xl border border-white/[0.08] overflow-hidden bg-[#121318]/40 shadow-xl">
                <table className="w-full text-left text-xs border-collapse">
                  <thead>
                    <tr className="border-b border-white/[0.08] bg-white/[0.02] text-white/40 text-[11px] font-mono">
                      <th className="py-2.5 px-3 w-14">#</th>
                      <th className="py-2.5 px-3 w-1/5">Local File</th>
                      <th className="py-2.5 px-3 w-1/5 text-[#D4AF37]">Apple Music Track</th>
                      <th className="py-2.5 px-3 w-1/5">MusicBrainz Track</th>
                      <th className="py-2.5 px-3 w-1/5 text-cyan-400">Gemini AI Track</th>
                      <th className="py-2.5 px-3 w-1/4 text-emerald-400 font-semibold bg-emerald-500/[0.03]">Selected Track & Singers</th>
                    </tr>
                  </thead>
                  <tbody className="divide-y divide-white/[0.04]">
                    {selectedAlbum.tracks.map((trk, idx) => {
                      const unresolved=reviewScope.get(trk.trackId)
                      if(focused&&!unresolved)return null
                      const savedAppleTrack = savedAppleEvidence?.albumId === selectedAlbum.id
                        ? savedAppleEvidence.trackRows.get(trk.trackId) : undefined
                      const cachedTrack = cachedProposal?.tracksById.get(trk.trackId)
                      const cachedAppleTitle = cachedProposal?.provider === 'apple'
                        ? (cachedTrack?.proposedTitle ?? cachedTrack?.title) : undefined
                      const cachedAppleCredit = cachedProposal?.provider === 'apple'
                        ? (cachedTrack?.proposedArtist ?? cachedTrack?.artist) : undefined
                      const hasLiveAppleTrack = Boolean(trk.appleTitle || trk.appleArtists)
                      const appleTitle = hasLiveAppleTrack ? trk.appleTitle : (cachedAppleTitle ?? savedAppleTrack?.title)
                      const appleCredit = hasLiveAppleTrack ? trk.appleArtists : (cachedAppleCredit ?? savedAppleTrack?.artist)
                      const appleConflict = trk.providerDecisions?.some(decision =>
                        decision.mapping?.provider === 'apple' && decision.mapping.status === 'conflicted') ||
                        (savedAppleTrack?.conflicted && (!hasLiveAppleTrack ||
                          (appleTitle === savedAppleTrack.title && appleCredit === savedAppleTrack.artist)))
                      const hasAppleTrack = Boolean(appleTitle || appleCredit)
                      const hasLiveMbTrack = Boolean(trk.mbTitle || trk.mbArtists)
                      const cachedMbTitle = cachedProposal?.provider === 'musicbrainz'
                        ? (cachedTrack?.proposedTitle ?? cachedTrack?.title) : undefined
                      const cachedMbCredit = cachedProposal?.provider === 'musicbrainz'
                        ? (cachedTrack?.proposedArtist ?? cachedTrack?.artist) : undefined
                      const mbTitle = hasLiveMbTrack ? trk.mbTitle : cachedMbTitle
                      const mbCredit = hasLiveMbTrack ? trk.mbArtists : cachedMbCredit
                      const isEditing = editingTrack?.trackId === trk.trackId
                      const change = selectedChanges?.tracks.get(trk.trackId)
                      const hasChange = change && Object.values(change).some(Boolean)
                      return (
                        <tr key={trk.trackId} data-testid={`track-row-${idx}`} className="hover:bg-white/[0.015] transition-colors">
                          <td className="py-3 px-3 font-mono text-white/50 text-[11px]">
                            #{trk.trackNumber}
                            {trk.sequenceOffset ? (
                              <span className="block text-[9px] text-[#D4AF37]">
                                ➔ #{trk.trackNumber - trk.sequenceOffset}
                              </span>
                            ) : null}
                          </td>

                          {/* Local Track Cell */}
                          <td
                            data-testid={`track-cell-${idx}-local`}
                            onClick={() => handleSelectTrack(trk.trackId, {
                              title: trk.localTitle,
                              artists: trk.localArtists,
                              source: 'local_fallback',
                            })}
                            className="py-3 px-3 cursor-pointer text-white/60 hover:text-white transition-colors"
                          >
                            <div className="font-medium text-white/80">{trk.localTitle}</div>
                            {focused&&<div className="text-amber-300">{Array.from(unresolved??[]).map(k=>k.replaceAll('_',' ')).join(' · ')}</div>}
                            {!focused&&cachedTrack?.lyricist&&<div className="text-zinc-400">Lyrics by {cachedTrack.lyricist}</div>}
                            <div className="text-[10px] text-white/40 font-mono">{trk.localArtists || 'Unknown'}</div>
                            {(() => {
                              const rawTrk = selectedAlbum.rawTracks?.find((t) => t.id === trk.trackId);
                              const effectiveFilePath = trk.filePath || rawTrk?.filePath;
                              const effectiveFileName = resolveDisplayFileName(
                                trk.fileName || rawTrk?.fileName,
                                effectiveFilePath,
                                trk.trackId,
                              );
                              const displayFolderPath =
                                selectedAlbum.rawRelease?.folderPath ||
                                rawTrk?.folderPath ||
                                selectedAlbum.rawTracks?.[0]?.folderPath;
                              const tooltipPath =
                                displayFolderPath && effectiveFileName
                                  ? `${displayFolderPath.replace(/[\\/]+$/, '')}${displayFolderPath.includes('\\') ? '\\' : '/'}${effectiveFileName}`
                                  : effectiveFileName || displayFolderPath || '';
                              const effectiveFormat = trk.format || rawTrk?.format;
                              const effectiveBitDepth = trk.bitDepth || rawTrk?.bitDepth;
                              const effectiveSampleRate = trk.sampleRate || rawTrk?.sampleRate;

                              if (!effectiveFileName && !(effectiveFormat || effectiveBitDepth)) return null;

                              return (
                                <div
                                  className="flex items-center gap-1.5 text-[10px] text-neutral-400 font-mono mt-1 max-w-[280px] select-text"
                                  title={tooltipPath}
                                >
                                  {effectiveFileName && (
                                    <>
                                      <FileText className="w-3 h-3 text-neutral-500 shrink-0" />
                                      <span data-testid="local-track-filename" className="truncate">{effectiveFileName}</span>
                                    </>
                                  )}
                                  {(effectiveFormat || effectiveBitDepth) && (
                                    <span className="text-[9px] text-neutral-400 border border-neutral-700 rounded px-1 shrink-0">
                                      {effectiveFormat?.toUpperCase() || ''}{effectiveBitDepth ? ` ${effectiveBitDepth}b` : ''}{effectiveSampleRate ? `/${Math.round(effectiveSampleRate / 1000)}k` : ''}
                                    </span>
                                  )}
                                </div>
                              );
                            })()}
                          </td>

                          {/* Apple Music Cell */}
                          <td
                            data-testid={`track-cell-${idx}-apple`}
                            onClick={hasAppleTrack ? () => {
                              handleSelectTrack(trk.trackId, {
                                title: appleTitle,
                                artists: appleCredit,
                                source: 'single_provider_match',
                              })
                            } : undefined}
                            className={`py-3 px-3 text-white/70 ${hasAppleTrack ? 'cursor-pointer hover:text-[#D4AF37] transition-colors' : ''}`}
                          >
                            <div className="font-medium text-white/70">{appleTitle || '—'}</div>
                            <div className="text-[10px] text-white/50 mt-0.5">{appleCredit || '—'}</div>
                            {appleConflict ? (
                              <div className="mt-1 text-[10px] text-amber-300">Conflicting match · Review needed</div>
                            ) : !hasLiveAppleTrack && Boolean(cachedAppleTitle || cachedAppleCredit) ? (
                              <div className="mt-1 text-[10px] text-amber-300">Suggested match</div>
                            ) : !hasLiveAppleTrack && savedAppleTrack && (
                              <div className="mt-1 text-[10px] text-white/50">Saved candidate</div>
                            )}
                          </td>

                          {/* MusicBrainz Cell */}
                          <td
                            data-testid={`track-cell-${idx}-musicbrainz`}
                            onClick={() => {
                              if (mbTitle || mbCredit) {
                                handleSelectTrack(trk.trackId, {
                                  title: mbTitle,
                                  artists: mbCredit,
                                  source: 'single_provider_match',
                                })
                              }
                            }}
                            className="py-3 px-3 cursor-pointer text-white/60 hover:text-white transition-colors"
                          >
                            <div className="font-medium text-white/60">
                              {mbTitle || (mbCredit ? trk.matchedTitle : '—')}
                            </div>
                            <div className="text-[10px] text-white/40 mt-0.5">
                              {mbCredit || '—'}
                            </div>
                            {!hasLiveMbTrack && Boolean(cachedMbTitle || cachedMbCredit) && (
                              <div className="mt-1 text-[10px] text-amber-300">Suggested match</div>
                            )}
                          </td>

                          {/* Gemini AI Cell */}
                          <td
                            data-testid={`track-cell-${idx}-ai`}
                            onClick={() => {
                              if (trk.aiTitle || trk.aiArtists) {
                                handleSelectTrack(trk.trackId, {
                                  title: trk.aiTitle,
                                  artists: trk.aiArtists,
                                  source: 'ai_synthesized',
                                })
                              }
                            }}
                            className="py-3 px-3 cursor-pointer text-white/70 hover:text-cyan-300 transition-colors"
                          >
                            <div className="font-medium text-cyan-300">
                              {trk.aiTitle || (trk.aiArtists ? trk.matchedTitle : '—')}
                            </div>
                            <div className="text-[10px] text-cyan-200/60 mt-0.5">
                              {trk.aiArtists
                                ? trk.aiArtists
                                : (trk.aiTitle && selectedAlbum.albumArtist.ai ? `${selectedAlbum.albumArtist.ai} (Composer)` : '—')}
                            </div>
                          </td>

                          {/* Selected Output Cell */}
                          <td data-testid={`track-cell-${idx}-selected`} className={`py-3 px-3 border-l border-white/[0.06] ${hasChange ? 'bg-amber-500/[0.07]' : 'bg-emerald-500/[0.03]'}`}>
                            {isEditing ? (
                              <div className="flex flex-col gap-1.5">
                                <input
                                  type="text"
                                  value={trackEditValue}
                                  onChange={(e) => setTrackEditValue(e.target.value)}
                                  className="w-full bg-black/60 border border-emerald-400 rounded px-2 py-1 text-xs text-white focus:outline-none"
                                  placeholder={`Edit ${editingTrack.field}`}
                                  autoFocus
                                />
                                <div className="flex justify-end gap-1">
                                  <button
                                    onClick={() => handleSaveManualTrack(trk.trackId, editingTrack.field)}
                                    className="px-2 py-0.5 rounded bg-emerald-500 text-black font-semibold text-[10px] cursor-pointer"
                                  >
                                    Save
                                  </button>
                                  <button
                                    onClick={() => setEditingTrack(null)}
                                    className="px-2 py-0.5 rounded bg-white/[0.08] text-white/60 text-[10px] cursor-pointer"
                                  >
                                    Cancel
                                  </button>
                                </div>
                              </div>
                            ) : (
                              <div className="group relative">
                                {(!focused||unresolved?.has('track_title'))&&<div className="flex items-center justify-between gap-2">
                                  <div className="min-w-0">
                                    <div className="break-words font-medium text-emerald-300">{trk.matchedTitle}</div>
                                    <SelectedChangeNote change={change?.title} />
                                  </div>
                                  <button
                                    onClick={() => {
                                      setEditingTrack({ trackId: trk.trackId, field: 'title' })
                                      setTrackEditValue(trk.matchedTitle || '')
                                    }}
                                    className="opacity-0 group-hover:opacity-100 group-focus-within:opacity-100 p-1 hover:bg-white/[0.08] rounded text-white/60 transition-opacity cursor-pointer"
                                    title="Edit Title"
                                  >
                                    <Edit2 className="w-3 h-3" />
                                  </button>
                                </div>}
                                {(!focused||unresolved?.has('track_artist'))&&<div className="flex items-center justify-between gap-2 mt-0.5">
                                  <SelectedTrackArtistDisplay
                                    matchedArtists={trk.matchedArtists}
                                    change={change?.singers}
                                  />
                                  <button
                                    onClick={() => {
                                      setEditingTrack({ trackId: trk.trackId, field: 'artists' })
                                      setTrackEditValue(trk.matchedArtists || '')
                                    }}
                                    className="opacity-0 group-hover:opacity-100 group-focus-within:opacity-100 p-1 hover:bg-white/[0.08] rounded text-white/60 transition-opacity cursor-pointer"
                                    title="Edit Singers"
                                  >
                                    <Edit2 className="w-3 h-3" />
                                  </button>
                                </div>}

                                {trk.providerDecisions?.filter(decision => decision.status === 'needs_review').map((decision, index) => (
                                  <p key={index} className="mt-1 text-[10px] text-amber-300">
                                    {decision.proposedValue} · {decision.reason}
                                  </p>
                                ))}

                                {/* Progressive Disclosure Compilation Provenance Sub-Row */}
                                {(isCompilationAlbum || change?.originalAlbum || change?.originalYear) && (
                                  <div className="mt-1 pt-1 border-t border-white/[0.04]">
                                    {editingProvenanceTrackId === trk.trackId ? (
                                      <div className="flex items-center gap-1.5 w-full">
                                        <input
                                          type="text"
                                          value={provenanceEditFilm}
                                          onChange={(e) => setProvenanceEditFilm(e.target.value)}
                                          className="flex-1 bg-black/60 border border-amber-400 rounded px-1.5 py-0.5 text-[11px] text-white focus:outline-none"
                                          placeholder="Original Film / Album"
                                          autoFocus
                                          onKeyDown={(e) => {
                                            if (e.key === 'Enter') handleSaveProvenance(trk.trackId)
                                            if (e.key === 'Escape') setEditingProvenanceTrackId(null)
                                          }}
                                        />
                                        <input
                                          type="text"
                                          value={provenanceEditYear}
                                          onChange={(e) => setProvenanceEditYear(e.target.value)}
                                          className="w-14 bg-black/60 border border-amber-400 rounded px-1.5 py-0.5 text-[11px] text-white focus:outline-none"
                                          placeholder="Year"
                                          onKeyDown={(e) => {
                                            if (e.key === 'Enter') handleSaveProvenance(trk.trackId)
                                            if (e.key === 'Escape') setEditingProvenanceTrackId(null)
                                          }}
                                        />
                                        <button
                                          onClick={() => handleSaveProvenance(trk.trackId)}
                                          className="px-1.5 py-0.5 rounded bg-amber-400 text-black font-semibold text-[10px] cursor-pointer"
                                        >
                                          ✓
                                        </button>
                                        <button
                                          onClick={() => setEditingProvenanceTrackId(null)}
                                          className="px-1.5 py-0.5 rounded bg-white/[0.08] text-white/60 text-[10px] cursor-pointer"
                                        >
                                          ✕
                                        </button>
                                      </div>
                                    ) : (
                                      <>
                                      <div className="flex items-center justify-between w-full group/prov">
                                        <div className="flex items-center gap-1.5 text-[11px]">
                                          <span className="text-[#D4AF37]/80 font-mono text-[10px]">↳ Film:</span>
                                          <span className="text-white/80 font-medium">
                                            {trk.originalAlbum || <span className="text-white/40 italic">Unassigned</span>}
                                          </span>
                                          {trk.originalYear && (
                                            <span className="text-white/40 font-mono">({trk.originalYear})</span>
                                          )}
                                          {trk.provenanceSource === 'gemini_ai' && (
                                            <span className="px-1.5 py-0.2 rounded text-[9px] bg-amber-500/15 text-amber-300 border border-amber-500/30 font-mono">
                                              ✦ AI
                                            </span>
                                          )}
                                        </div>
                                        <button
                                          onClick={() => {
                                            setEditingProvenanceTrackId(trk.trackId)
                                            setProvenanceEditFilm(trk.originalAlbum || '')
                                            setProvenanceEditYear(trk.originalYear ? String(trk.originalYear) : '')
                                          }}
                                          className="opacity-0 group-hover/prov:opacity-100 group-focus-within/prov:opacity-100 p-0.5 hover:bg-white/[0.08] rounded text-white/50 transition-opacity cursor-pointer"
                                          title="Edit Original Film & Year (Enter)"
                                        >
                                          <Edit2 className="w-2.5 h-2.5" />
                                        </button>
                                      </div>
                                      <SelectedChangeNote change={change?.originalAlbum} label="Original film" />
                                      <SelectedChangeNote change={change?.originalYear} label="Original year" />
                                      </>
                                    )}
                                  </div>
                                )}
                              </div>
                            )}
                          </td>
                        </tr>
                      )
                    })}
                  </tbody>
                </table>
              </div>
              {/* Bottom Scrolling Breathing Room Spacer */}
              <div className="h-36 pointer-events-none" />
            </section>
          </main>
        ) : (
          <div className="flex-1 flex items-center justify-center gap-3 text-white/50 text-sm">
            {activeItemId ? (
              draftLoad?.id === activeItemId && draftLoad.failed ? (
                <>
                  <span role="alert">Curate could not load the saved draft.</span>
                  <button className="underline" onClick={() => {
                    setDraftLoad(null)
                    setDraftLoadAttempt(attempt => attempt + 1)
                  }}>Retry</button>
                </>
              ) : <span role="status">Loading Selected Output…</span>
            ) : queueFinished ? 'Queue complete for this session. Resume skipped albums or reset the filters.' : 'Select an album from the left queue to begin reconciliation'}
          </div>
        )}
      </div>

      </>}
      <CurateCommitPreviewModal
        isOpen={preview !== null}
        albumsToCommit={preview ?? []}
        isTransportBusy={transportBusy}
        isCommitting={isBatchCommitting}
        commitProgress={commitProgress}
        errorMessage={commitPreviewError}
        onCancel={() => {
          if (!isBatchCommitting) {
            setPreview(null)
            setCommitPreviewError(null)
            setCommitProgress(null)
          }
        }}
        onConfirm={ids => void confirmBatch(ids)}
      />
      {/* 3. Learned Rules Modal */}
      {isRulesModalOpen && (
        <div className="fixed inset-0 z-50 bg-black/80 backdrop-blur-sm flex items-center justify-center p-6">
          <div className="w-full max-w-xl bg-[#121318] border border-white/[0.1] rounded-2xl p-6 shadow-2xl flex flex-col">
            <div className="flex items-center justify-between pb-4 border-b border-white/[0.08]">
              <div className="flex items-center gap-2">
                <BookOpen className="w-5 h-5 text-[#D4AF37]" />
                <h3 className="text-sm font-semibold text-white">Learned Library Conventions</h3>
              </div>
              <button
                onClick={() => setIsRulesModalOpen(false)}
                className="text-white/40 hover:text-white cursor-pointer"
              >
                <X className="w-5 h-5" />
              </button>
            </div>
            <p className="text-xs text-white/60 mt-2">
              Cadence learns your spelling, punctuation, and initials preferences and auto-elevates matches to Tier 1.
            </p>

            <section className="space-y-2">
              <h3 className="text-xs font-semibold text-white/70">Dismissed Problem Exemptions</h3>
              {Array.from(albumItems.values()).flatMap(album => {
                const keys = curateReviewKeys(album.id, album.rawTracks)
                const categories = (keys[1] && dismissedProblems[keys[1]]) || dismissedProblems[album.id] || []
                return categories.map(category => (
                  <div key={`${album.id}:${category}`} className="flex justify-between gap-3 text-xs text-white/70">
                    <span>{album.currentTitle} · {labels[category]}</span>
                    <button type="button" className="text-cyan-300" onClick={() =>
                      updateDismissals(removeDismissedProblem(album.id, category, album.rawTracks))
                    }>Restore</button>
                  </div>
                ))
              })}
            </section>
            {/* Automated Semantic Conventions */}
            <div className="mt-4 p-4 rounded-xl bg-white/[0.03] border border-white/[0.08] space-y-3">
              <h4 className="text-xs font-semibold text-white/80 uppercase tracking-wider">
                Automated Library Conventions
              </h4>
              <div className="flex items-center justify-between">
                <div>
                  <div className="text-xs font-medium text-white">Indian Film Soundtracks: Album Artist = Composer</div>
                  <div className="text-[11px] text-white/50">Automatically sets Album Artist to Composer (e.g. Ilaiyaraaja, A. R. Rahman)</div>
                </div>
                <input
                  type="checkbox"
                  checked={conventions.albumArtistEqualsComposerForIndianSoundtracks}
                  onChange={(e) => {
                    behavioralLearningService.updateConventions({ albumArtistEqualsComposerForIndianSoundtracks: e.target.checked })
                    setConventions(behavioralLearningService.getConventions())
                  }}
                  className="w-4 h-4 accent-[#D4AF37] cursor-pointer"
                />
              </div>

              <div className="flex items-center justify-between pt-2 border-t border-white/[0.04]">
                <div>
                  <div className="text-xs font-medium text-white">Soundtrack Genre Formatting</div>
                  <div className="text-[11px] text-white/50">Standardizes film soundtrack genres to "{conventions.defaultSoundtrackLanguage} Film Soundtrack"</div>
                </div>
                <input
                  type="checkbox"
                  checked={conventions.languagePrefixedSoundtrackGenre}
                  onChange={(e) => {
                    behavioralLearningService.updateConventions({ languagePrefixedSoundtrackGenre: e.target.checked })
                    setConventions(behavioralLearningService.getConventions())
                  }}
                  className="w-4 h-4 accent-[#D4AF37] cursor-pointer"
                />
              </div>
            </div>
            <div className="mt-4 divide-y divide-white/[0.06] max-h-72 overflow-y-auto">
              {learnedRules.map((rule) => (
                <div key={rule.id} className="py-2.5 flex items-center justify-between group">
                  <div>
                    <span className="text-xs line-through text-white/40">{rule.pattern}</span>
                    <span className="mx-2 text-[#D4AF37]">➔</span>
                    <span className="text-xs font-semibold text-emerald-300">{rule.normalizedValue}</span>
                    <span className="ml-2 text-[9px] font-mono px-1 py-0.2 rounded bg-white/[0.06] text-white/40 uppercase">
                      {rule.category}
                    </span>
                  </div>
                  <div className="flex items-center gap-3">
                    <span className="text-[10px] text-white/40">{rule.frequency} uses</span>
                    <button
                      onClick={() => {
                        behavioralLearningService.deleteRule(rule.id)
                        setLearnedRules(behavioralLearningService.getLearnedRules())
                        showToast(`Removed rule "${rule.pattern}"`)
                      }}
                      className="opacity-0 group-hover:opacity-100 p-1 text-white/40 hover:text-red-400 cursor-pointer transition-opacity"
                      title="Delete rule"
                    >
                      <Trash2 className="w-3.5 h-3.5" />
                    </button>
                  </div>
                </div>
              ))}
              {learnedRules.length === 0 && (
                <div className="py-8 text-center text-white/40 text-xs">
                  No custom normalization rules recorded yet.
                </div>
              )}
            </div>
            <div className="pt-4 border-t border-white/[0.08] flex justify-end">
              <button
                onClick={() => setIsRulesModalOpen(false)}
                className="px-4 py-1.5 rounded-lg bg-white/[0.08] text-xs font-medium text-white cursor-pointer"
              >
                Done
              </button>
            </div>
          </div>
        </div>
      )}

      <CurationDecisionTraceDrawer
        albumId={selectedAlbum?.id}
        lastEvidenceId={lastEvidenceId}
        enrichmentDetail={cachedEnrichmentDetail}
        isOpen={isTraceDrawerOpen}
        onClose={closeTraceDrawer}
        trace={curationTrace}
        onResumeFetch={() => submitProviderSearch()}
        isResuming={isTraceResuming}
      />
    </div>
  )
}
export default UnifiedCurateCockpit

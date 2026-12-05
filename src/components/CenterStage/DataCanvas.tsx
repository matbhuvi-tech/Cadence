import { GenreFilterTree } from '../common/GenreFilterTree'
import { genreOptions } from '../../core/genreFacet'
import React, { useState, useEffect, useMemo, useRef } from 'react'
import {
  Layers,
  Table,
  FolderTree,
  Search,
  Sparkles,
  ShieldAlert,
  X,
  ChevronsDown,
  ChevronsUp,
  LayoutGrid,
  Music,
  Folder,
  SlidersHorizontal,
  RotateCcw,
  FolderPlus,
  Filter,
  Heart,
} from 'lucide-react'
import { Work, Track, Release, AlbumDisplayMode, AuditIssue, CanvasViewMode } from '../../core/types'
import { AlbumCoverGrid, EntityTab, SortBy, CardSize } from './AlbumCoverGrid'
import { CatalogScopeBar, ScopeTab } from './SubToolbar/CatalogScopeBar'
import { ViewControlCluster } from './SubToolbar/ViewControlCluster'
import { useContainerBreakpoint } from '../../hooks/useContainerBreakpoint'
import { WorkMovementView } from './WorkMovementView'
import { VariantStackCard } from './VariantStackCard'
import { VirtualDataTable } from './VirtualDataTable'
import { SpreadsheetMultiEdit } from './SpreadsheetMultiEdit'
import { FolderTreeExplorer } from './FolderTreeExplorer'
import { FacetedFilters, FacetSelections } from '../LeftRail/FacetedFilters'
import { splitMultiArtistCredits, detectLanguage, extractAlbumComposers } from '../../core/taxonomyUtils'
import { groupAlbumReleases } from '../../services/albumGroupingService'
import { deriveCanonicalArtistsFromCatalog } from '../../core/libraryProjection'

export type { CanvasViewMode }

interface DataCanvasProps {
  viewMode: CanvasViewMode
  onViewModeChange: (mode: CanvasViewMode) => void
  albumDisplayMode?: AlbumDisplayMode
  onAlbumDisplayModeChange?: (mode: AlbumDisplayMode) => void
  searchQuery: string
  onSearchChange: (q: string) => void

  works: Work[]
  releases: Release[]
  tracks: Track[]
  mountAndFolderScopedTracks?: Track[]
  genreSourceReleases?: Release[]

  selectedTrackId?: string
  onSelectTrack: (trackId: string) => void
  selectedTrackIds: Set<string>
  onToggleTrackSelection: (trackId: string, isMulti: boolean) => void
  onSelectAllTracks: (selectAll: boolean) => void

  onSelectVariant: (releaseId: string, variantId: string) => void
  onInspectRelease: (releaseId: string) => void
  onCustomizeRelease?: (release: Release) => void
  onUpdateReleaseDetails?: (
    releaseId: string,
    updates: {
      title?: string
      folderName?: string
      composerName?: string
      artistCredit?: string
      releaseYear?: number
      coverArtUrl?: string
      isFavorite?: boolean
    }
  ) => void
  onOpenSidecar: (trackId: string) => void
  onApplyBatchEdits: (editsMap: Record<string, Partial<Track>>) => void

  onTriggerTwoPhaseCommit?: () => void
  onOpenBatchRuleModal?: () => void
  onOpenImportModal: () => void
  onOpenBatchDiff?: () => void
  onOpenBatchAi?: () => void
  totalLibraryTracksCount?: number
  totalLibraryReleasesCount?: number
  activeEngineLabel?: string
  isCoreEngineActive?: boolean
  onSwitchToLocalEngine?: () => void
  onResetFilters?: () => void

  activeTriageIssue?: AuditIssue
  onClearTriageFilter?: () => void
  onRemediateTriageIssue?: (issueId: string) => void

  facets?: FacetSelections
  onFacetChange?: (facets: FacetSelections) => void

  activeCoverTab?: EntityTab
  onActiveCoverTabChange?: (tab: EntityTab) => void
  selectedAlbumId?: string | null
  onSelectAlbumId?: (albumId: string | null) => void
  selectedArtist?: string | null
  onSelectArtist?: (artist: string | null) => void
  selectedComposer?: string | null
  onSelectComposer?: (composer: string | null) => void
  stagedAlbumsCount?: number
  splitReleaseIds?: Set<string>
  onToggleReleaseSplit?: (releaseId: string) => void
}

function FilterEditor({ facets, onFacetChange, closeFilters, availableLanguages, availableGenres, stagedAlbumsCount, mountAndFolderScopedTracks, tracks, genreSourceReleases }: {
  facets: FacetSelections
  onFacetChange?: (facets: FacetSelections) => void
  closeFilters: () => void
  availableLanguages: string[]
  availableGenres: ReturnType<typeof genreOptions>
  stagedAlbumsCount: number
  mountAndFolderScopedTracks?: Track[]
  tracks: Track[]
  genreSourceReleases: Release[]
}) {
  const [draftFacets, setDraftFacets] = useState<FacetSelections>(() => ({ ...facets }))
  const [showMoreFilters, setShowMoreFilters] = useState(false)
  return (
<aside id="catalog-filter-editor" aria-label="Catalog filters" className="w-[min(22rem,42%)] shrink-0 flex flex-col border-r border-white/10 bg-[#16171D] text-xs"><div className="flex-1 space-y-4 overflow-y-auto p-3">
          {/* Era Row */}
          <div className="space-y-1.5">
            <span className="block font-mono text-[10px] uppercase text-[#8E8E93] font-semibold shrink-0">
              Era:
            </span>
            <div className="flex items-center gap-1 flex-wrap">
              {['1960s', '1970s', '1980s', '1990s', '2000s', '2010s', '2020s'].map((era) => (
                <button
                  key={era}
                  autoFocus={era === '1960s'}
                  aria-pressed={draftFacets.era === era}
                  onClick={() => setDraftFacets({ ...draftFacets, era: draftFacets.era === era ? undefined : era })}
                  className={`px-2.5 py-1 rounded-full text-xs font-mono transition-all cursor-pointer ${draftFacets.era === era
                    ? 'bg-[#D4AF37] text-black font-semibold shadow-sm'
                    : 'bg-white/[0.04] hover:bg-white/[0.08] text-[#8E8E93] hover:text-white border border-white/[0.05]'
                    }`}
                >
                  {era}
                </button>
              ))}
            </div>
          </div>

          {/* Format Row */}
          <div className="space-y-1.5">
            <span className="block font-mono text-[10px] uppercase text-[#8E8E93] font-semibold shrink-0">
              Format:
            </span>
            <div className="flex items-center gap-1 flex-wrap">
              {[
                { label: '24-bit Hi-Res', val: '24-bit Hi-Res' },
                { label: 'Native DSD', val: 'DSD' },
                { label: 'WAV', val: 'WAV' },
                { label: 'FLAC', val: 'FLAC' },
                { label: 'AIFF', val: 'AIFF' },
                { label: 'ALAC', val: 'ALAC' },
              ].map((f) => {
                const isFormatActive =
                  draftFacets.format === f.val ||
                  (f.val === 'DSD' && (draftFacets.format === 'DSD256' || draftFacets.format === 'Native DSD')) ||
                  (f.val === '24-bit Hi-Res' && (draftFacets.format === 'high_res_24bit' || draftFacets.format === '24-bit Hi-Res'))
                return (
                  <button
                    key={f.val}
                    aria-pressed={isFormatActive}
                    onClick={() => setDraftFacets({ ...draftFacets, format: isFormatActive ? undefined : f.val })}
                    className={`px-2.5 py-1 rounded-full text-xs font-mono transition-all cursor-pointer ${isFormatActive
                      ? 'bg-white text-black font-semibold shadow-sm'
                      : 'bg-white/[0.04] hover:bg-white/[0.08] text-[#8E8E93] hover:text-white border border-white/[0.05]'
                      }`}
                  >
                    {f.label}
                  </button>
                )
              })}
            </div>
          </div>

          {/* Dynamic Language Row */}
          {availableLanguages.length > 0 && (
            <div className="space-y-1.5">
              <span className="block font-mono text-[10px] uppercase text-[#8E8E93] font-semibold shrink-0">
                Language:
              </span>
              <div className="flex items-center gap-1 flex-wrap">
                {availableLanguages.map((lang) => {
                  const isLangActive = draftFacets.language?.toLowerCase() === lang.toLowerCase()
                  return (
                    <button
                      key={lang}
                      aria-pressed={isLangActive}
                      onClick={() => setDraftFacets({ ...draftFacets, language: isLangActive ? undefined : lang })}
                      className={`px-2.5 py-1 rounded-full text-xs font-mono transition-all cursor-pointer ${isLangActive
                        ? 'bg-[#10B981] text-black font-semibold shadow-sm'
                        : 'bg-white/[0.04] hover:bg-white/[0.08] text-[#8E8E93] hover:text-white border border-white/[0.05]'
                        }`}
                    >
                      {lang}
                    </button>
                  )
                })}
              </div>
            </div>
          )}

          {availableGenres.length > 0 && (
            <div>
              <span className="font-mono text-[10px] uppercase text-zinc-400">Genre</span>
              <GenreFilterTree
                options={availableGenres}
                selected={draftFacets.genre}
                exact={draftFacets.genreExact}
                onSelect={genre => setDraftFacets({ ...draftFacets, genre })}
                onExactChange={genreExact => setDraftFacets({ ...draftFacets, genreExact })}
              />
            </div>
          )}

          {/* Review Status Row */}
          <div className="space-y-1.5">
            <span className="block font-mono text-[10px] uppercase text-[#8E8E93] font-semibold shrink-0">
              Review:
            </span>
            <div className="flex items-center gap-1 flex-wrap">
              <button
                onClick={() =>
                  setDraftFacets({
                    ...draftFacets,
                    reviewStatus: draftFacets.reviewStatus === 'staged' ? undefined : 'staged',
                  })
                }
                className={`px-2.5 py-1 rounded-full text-xs font-mono transition-all cursor-pointer flex items-center gap-1.5 ${draftFacets.reviewStatus === 'staged'
                  ? 'bg-amber-400 text-black font-semibold shadow-sm'
                  : 'bg-white/[0.04] hover:bg-white/[0.08] text-[#8E8E93] hover:text-white border border-white/[0.05]'
                  }`}
              >
                <span
                  className={`w-1.5 h-1.5 rounded-full ${draftFacets.reviewStatus === 'staged' ? 'bg-black' : 'bg-amber-400'
                    }`}
                />
                <span>Staged for Review ({stagedAlbumsCount})</span>
              </button>


            </div>
          </div>
          <details onToggle={event => setShowMoreFilters(event.currentTarget.open)}><summary className="cursor-pointer text-zinc-200">More filters</summary>
            {showMoreFilters && <FacetedFilters facets={draftFacets} onFacetChange={setDraftFacets} onReset={() => setDraftFacets({})} tracks={mountAndFolderScopedTracks ?? tracks} releases={genreSourceReleases} />}
          </details></div>
          <div className="flex gap-2 border-t border-white/10 p-3">
            <button type="button" onClick={closeFilters} className="rounded-lg px-3 py-2 text-white">Cancel</button>
            <button type="button" onClick={() => { onFacetChange?.(draftFacets); closeFilters() }} className="rounded-lg bg-amber-400 px-3 py-2 font-semibold text-black">Show results</button>
          </div>
        </aside>
  )
}

export const DataCanvas: React.FC<DataCanvasProps> = ({
  viewMode,
  onViewModeChange,
  albumDisplayMode = 'album_first',
  onAlbumDisplayModeChange,
  searchQuery,
  onSearchChange,
  works,
  releases,
  tracks,
  mountAndFolderScopedTracks,
  genreSourceReleases = releases,
  selectedTrackId,
  onSelectTrack,
  selectedTrackIds,
  onToggleTrackSelection,
  onSelectAllTracks,
  onSelectVariant,
  onInspectRelease,
  onCustomizeRelease,
  onUpdateReleaseDetails,
  onOpenSidecar,
  onApplyBatchEdits,
  onOpenImportModal,
  onOpenBatchDiff,
  onOpenBatchAi,
  totalLibraryTracksCount = 0,
  totalLibraryReleasesCount,
  activeEngineLabel = 'This PC',
  isCoreEngineActive = false,
  onSwitchToLocalEngine,
  activeTriageIssue,
  onClearTriageFilter,
  onRemediateTriageIssue,
  facets = {},
  onFacetChange,
  activeCoverTab: propActiveCoverTab,
  onActiveCoverTabChange,
  selectedAlbumId,
  onSelectAlbumId,
  selectedArtist,
  onSelectArtist,
  selectedComposer,
  onSelectComposer,
  stagedAlbumsCount: propStagedAlbumsCount,
  splitReleaseIds,
  onToggleReleaseSplit,
}) => {
  const [isMultiEditOpen, setIsMultiEditOpen] = useState(false)
  const [expandedReleaseIds, setExpandedReleaseIds] = useState<Set<string>>(new Set())
  const [isFilterShelfOpen, setIsFilterShelfOpen] = useState(false)
  const filterTriggerRef = useRef<HTMLButtonElement>(null)
  const closeFilters = () => { setIsFilterShelfOpen(false); filterTriggerRef.current?.focus() }
  const toggleFilters = () => {
    if (isFilterShelfOpen) closeFilters()
    else setIsFilterShelfOpen(true)
  }

  // Cover grid unified toolbar state (lifted or internal fallback)
  const [internalActiveCoverTab, setInternalActiveCoverTab] = useState<EntityTab>('albums')
  const activeCoverTab = propActiveCoverTab ?? internalActiveCoverTab
  const setActiveCoverTab = onActiveCoverTabChange ?? setInternalActiveCoverTab

  const [coverSortBy, setCoverSortBy] = useState<SortBy>('year_desc')
  const [coverCardSize, setCoverCardSize] = useState<CardSize>('standard')
  const inlineSearchInputRef = useRef<HTMLInputElement>(null)

  // Derive distinct canonical albums, artist, and composer counts with 1:1 parity
  const albumsCount = useMemo(() => {
    return groupAlbumReleases(releases, splitReleaseIds).length
  }, [releases, splitReleaseIds])

  const artistCount = useMemo(() => {
    return deriveCanonicalArtistsFromCatalog(releases, tracks, splitReleaseIds).length
  }, [releases, tracks, splitReleaseIds])

  const composerCount = useMemo(() => {
    const grouped = groupAlbumReleases(releases, splitReleaseIds)
    const tracksByRelease = new Map<string, Track[]>()
    tracks.forEach((t) => {
      const list = tracksByRelease.get(t.releaseId) || []
      list.push(t)
      tracksByRelease.set(t.releaseId, list)
    })
    const keys = new Set<string>()
    grouped.forEach((card) => {
      const cardTracks = card.constituentReleases.flatMap((r) => tracksByRelease.get(r.id) || [])
      extractAlbumComposers({
        composerName: card.masterRelease.composerName,
        artistCredit: card.masterRelease.artistCredit,
        tracks: cardTracks,
      }).forEach((entry) => keys.add(entry.key))
    })
    return keys.size
  }, [releases, tracks, splitReleaseIds])

  // Dynamically detect non-zero languages across the mount/folder catalog scope
  const availableLanguages = useMemo(() => {
    const sourceTracks = mountAndFolderScopedTracks && mountAndFolderScopedTracks.length > 0 ? mountAndFolderScopedTracks : tracks
    const langCounts = new Map<string, number>()
    const releaseMap = new Map<string, Release>()
    releases.forEach((r) => releaseMap.set(r.id, r))

    sourceTracks.forEach((t) => {
      const rel = releaseMap.get(t.releaseId)
      const detected = (
        t.language ||
        detectLanguage({
          language: t.language,
          title: t.title,
          artistCredit: t.artistCredit,
          composerName: t.composerName,
          albumTitle: rel?.title,
          genreTags: rel?.genreTags,
          folderName: t.folderName || rel?.folderName,
          filePath: t.filePath,
        })
      )
      if (detected && detected.trim() && detected.toLowerCase() !== 'unknown') {
        const norm = detected.trim()
        langCounts.set(norm, (langCounts.get(norm) || 0) + 1)
      }
    })

    return Array.from(langCounts.entries())
      .sort((a, b) => b[1] - a[1] || a[0].localeCompare(b[0]))
      .map(([lang]) => lang)
  }, [mountAndFolderScopedTracks, tracks, releases])

  const availableGenres = useMemo(() => genreOptions(
    groupAlbumReleases(genreSourceReleases, splitReleaseIds)
      .map(album => album.constituentReleases.flatMap(release => release.genreTags ?? [])),
  ), [genreSourceReleases, splitReleaseIds])

  const isAllExpanded = releases.length > 0 && releases.every((r) => expandedReleaseIds.has(r.id))

  // Keyboard shortcut listener for Filter Shelf / Inline Filter (⌘F / Ctrl+F)
  useEffect(() => {
    const handleKeyDown = (e: KeyboardEvent) => {
      if (e.key === 'Escape' && isFilterShelfOpen) { e.preventDefault(); closeFilters(); return }
      if (!e.defaultPrevented && !e.altKey && (e.metaKey || e.ctrlKey) && (e.key === 'f' || e.key === 'F')) {
        const tag = (e.target as HTMLElement)?.tagName?.toLowerCase()
        if (tag === 'input' || tag === 'textarea' || (e.target as HTMLElement)?.isContentEditable) {
          return
        }
        e.preventDefault()
        if (e.shiftKey) {
          if (!e.repeat) toggleFilters()
        } else {
          inlineSearchInputRef.current?.focus()
        }
      }
    }
    window.addEventListener('keydown', handleKeyDown)
    return () => window.removeEventListener('keydown', handleKeyDown)
  }, [isFilterShelfOpen, facets])

  const handleToggleExpandAll = () => {
    if (isAllExpanded) {
      setExpandedReleaseIds(new Set())
    } else {
      setExpandedReleaseIds(new Set(releases.map((r) => r.id)))
    }
  }

  const handleToggleExpand = (releaseId: string) => {
    setExpandedReleaseIds((prev) => {
      const next = new Set(prev)
      if (next.has(releaseId)) {
        next.delete(releaseId)
      } else {
        next.add(releaseId)
      }
      return next
    })
  }

  // Staged albums count
  const stagedAlbumsCount = useMemo(() => {
    if (propStagedAlbumsCount !== undefined) return propStagedAlbumsCount
    const set = new Set<string>()
    releases.forEach((r) => {
      if (r.artwork?.originalFrontCoverUrl) set.add(r.id)
    })
    tracks.forEach((t) => {
      if (
        t.sidecarStatus === 'uncommitted_sidecar' ||
        Boolean(t.pendingSidecarEdits && Object.keys(t.pendingSidecarEdits).length > 0)
      ) {
        if (t.releaseId) set.add(t.releaseId)
        if (t.folderName) set.add(t.folderName)
      }
    })
    return set.size
  }, [propStagedAlbumsCount, releases, tracks])

  // Active filter count and tokens
  const activeTokens = useMemo(() => {
    const tokens: { key: keyof FacetSelections | 'search'; label: string; value: string }[] = []
    if (searchQuery.trim()) {
      tokens.push({ key: 'search', label: 'Search', value: searchQuery.trim() })
    }
    if (facets.reviewStatus === 'staged') {
      tokens.push({ key: 'reviewStatus', label: 'Review', value: 'Staged for Review' })
    }
    if (facets.favoritesOnly) {
      tokens.push({ key: 'favoritesOnly', label: 'Favorites', value: 'Only' })
    }
    if (facets.era) {
      tokens.push({ key: 'era', label: 'Era', value: facets.era })
    }
    if (facets.format) {
      tokens.push({ key: 'format', label: 'Format', value: facets.format })
    }
    if (facets.mastering) {
      tokens.push({ key: 'mastering', label: 'Tier', value: facets.mastering === 'audiophile_dr14' ? 'DR14+' : facets.mastering === 'high_res_24bit' ? '24-bit Hi-Res' : facets.mastering })
    }
    if (facets.composer) {
      tokens.push({ key: 'composer', label: 'Composer', value: facets.composer })
    }
    if (facets.language) {
      tokens.push({ key: 'language', label: 'Language', value: facets.language })
    }
    if (facets.genre) {
      tokens.push({ key: 'genre', label: 'Genre', value: facets.genre })
    }
    if (facets.ensemble) {
      tokens.push({ key: 'ensemble', label: 'Performer', value: facets.ensemble })
    }
    return tokens
  }, [searchQuery, facets])

  const handleRemoveToken = (tokenKey: keyof FacetSelections | 'search') => {
    if (tokenKey === 'search') {
      onSearchChange('')
    } else if (onFacetChange) {
      const next = { ...facets }
      delete next[tokenKey]
      onFacetChange(next)
    }
  }

  const { containerRef, tier, isUltrawide } = useContainerBreakpoint<HTMLElement>()

  const selectedTracksList = tracks.filter((t) => selectedTrackIds.has(t.id))

  // View title label
  const viewTitle = useMemo(() => {
    switch (viewMode) {
      case 'cover_grid':
        return `Albums (${releases.length})`
      case 'virtual_table':
        return `All Tracks (${tracks.length})`
      case 'work_movement':
        return `Classical Works & Movements (${works.length})`
      case 'variant_stack':
        return `Pressing Stacks (${releases.length})`
      case 'folder_tree':
        return 'Physical Folder Tree'
      default:
        return 'Library'
    }
  }, [viewMode, releases.length, tracks.length, works.length])

  return (
    <main ref={containerRef} className="flex-1 min-h-0 flex flex-col h-full overflow-hidden bg-[#0C0D10] select-none">
      {/* 1. Sleek macOS Sub-Toolbar */}
      <header className="px-6 py-2.5 border-b border-white/[0.05] bg-[#121316]/70 backdrop-blur-2xl flex items-center justify-between gap-4 flex-nowrap shrink-0 z-20">
        {/* Left: View Title or Translucent Entity Switcher & Active Filter Tokens */}
        <div className="flex items-center gap-3 min-w-0 flex-1 overflow-hidden">
          {(viewMode === 'cover_grid' || viewMode === 'virtual_table') ? (
            !selectedAlbumId ? (
              <CatalogScopeBar
                activeTab={viewMode === 'virtual_table' ? 'tracks' : activeCoverTab}
                onTabChange={(tab: ScopeTab) => {
                  if (tab === 'tracks') {
                    onViewModeChange('virtual_table')
                  } else {
                    onViewModeChange('cover_grid')
                    setActiveCoverTab(tab)
                  }
                  onSelectAlbumId?.(null)
                  onSelectArtist?.(null)
                  onSelectComposer?.(null)
                }}
                albumsCount={albumsCount}
                artistsCount={artistCount}
                composersCount={composerCount}
                tracksCount={tracks.length}
              />
            ) : null
          ) : (
            <span className="font-semibold text-xs tracking-tight text-white whitespace-nowrap">
              {viewTitle}
            </span>
          )}

          {/* Decoupled In-Place Filter Input (⌘F) */}
          <div className="relative flex items-center min-w-0 shrink">
            <Search className="w-3.5 h-3.5 text-[#8E8E93] absolute left-2.5 pointer-events-none" />
            <input
              ref={inlineSearchInputRef}
              type="text"
              value={searchQuery}
              onChange={(e) => onSearchChange(e.target.value)}
              placeholder={
                viewMode === 'virtual_table'
                  ? 'Filter tracks (⌘F)...'
                  : activeCoverTab === 'artists'
                    ? 'Filter artists (⌘F)...'
                    : activeCoverTab === 'composers'
                      ? 'Filter composers (⌘F)...'
                      : 'Filter in-place (⌘F)...'
              }
              className={`pl-8 pr-7 py-1 rounded-lg bg-white/[0.04] hover:bg-white/[0.07] border border-white/[0.08] focus:border-[#D4AF37]/50 text-xs text-white placeholder:text-[#636366] focus:outline-none min-w-0 transition-all font-sans truncate ${tier === 'wide' ? 'w-44' : tier === 'compact' ? 'w-32' : 'w-24 focus:w-40'}`}
            />
            {searchQuery && (
              <button
                onClick={() => onSearchChange('')}
                className="absolute right-2 text-[#8E8E93] hover:text-white p-0.5 cursor-pointer"
                title="Clear inline filter"
              >
                <X className="w-3 h-3" />
              </button>
            )}
          </div>

          {activeTokens.length > 0 && (
            <div className="flex items-center gap-1.5 overflow-x-auto py-0.5 max-w-xl">
              <span className="text-[10px] text-[#8E8E93] font-mono whitespace-nowrap">Filtered:</span>
              {activeTokens.map((tok) => (
                <span
                  key={tok.key}
                  className="inline-flex items-center gap-1 px-2 py-0.5 rounded-full bg-white/[0.06] border border-white/[0.08] text-[10px] font-mono text-[#F5F5F7]"
                >
                  <span className="text-[#8E8E93]">{tok.label}:</span>
                  <span className="font-semibold">{tok.value}</span>
                  <button
                    onClick={() => handleRemoveToken(tok.key)}
                    className="hover:text-rose-400 p-0.5 transition-colors cursor-pointer"
                    title={`Remove ${tok.label} filter`}
                  >
                    <X className="w-2.5 h-2.5" />
                  </button>
                </span>
              ))}

              {activeTokens.some(token => token.key !== 'search') && (
                <button
                  onClick={() => onFacetChange?.({})}
                  className="text-[10px] font-mono text-[#D4AF37] hover:underline px-1.5 py-0.5 whitespace-nowrap cursor-pointer"
                >
                  Clear filters
                </button>
              )}
            </div>
          )}
        </div>

        {/* Right: Operational Tool Triggers & Filter Shelf Toggle */}
        {!selectedAlbumId && (
          <div className="flex items-center gap-3 shrink-0">
            <button
              type="button"
              onClick={() =>
                onFacetChange?.({
                  ...facets,
                  favoritesOnly: facets.favoritesOnly ? undefined : true,
                })
              }
              aria-pressed={Boolean(facets.favoritesOnly)}
              className={`flex items-center gap-1.5 px-2.5 py-1.5 rounded-lg text-xs font-semibold border transition-all cursor-pointer ${facets.favoritesOnly
                ? 'bg-[#F43F5E]/15 border-[#F43F5E]/40 text-[#FDA4AF] shadow-sm'
                : 'bg-white/[0.04] border-white/[0.08] text-[#8E8E93] hover:text-white hover:border-white/15'
                }`}
              title={facets.favoritesOnly ? 'Show all albums' : 'Filter by favorite albums'}
            >
              <Heart
                className={`w-3.5 h-3.5 ${facets.favoritesOnly ? 'text-[#F43F5E] fill-[#F43F5E]' : ''
                  }`}
              />
              <span>Favorites</span>
            </button>

            <button ref={filterTriggerRef} type="button" aria-expanded={isFilterShelfOpen} aria-controls="catalog-filter-editor" onClick={toggleFilters} className="flex items-center gap-1.5 rounded-lg border border-white/10 px-2.5 py-1.5 text-xs text-white">
              <Filter aria-hidden="true" className="w-3.5 h-3.5" /> Filters
            </button>
            <ViewControlCluster
              tier={tier}
              isFilterShelfOpen={isFilterShelfOpen}
              activeFiltersCount={activeTokens.length}
              sortBy={coverSortBy}
              onSortChange={setCoverSortBy}
              cardSize={coverCardSize}
              onCardSizeChange={setCoverCardSize}
              showCardSizeSelector={viewMode === 'cover_grid'}
            />

            {/* Display Mode Toggle (Album First vs Folder First) */}
            {(viewMode === 'virtual_table' || viewMode === 'work_movement' || viewMode === 'variant_stack') && (
              <div className="flex items-center gap-0.5 p-0.5 rounded-lg bg-white/[0.04] border border-white/[0.06]">
                <button
                  onClick={() => onAlbumDisplayModeChange?.('album_first')}
                  title="Show Metadata Album Name prominently"
                  className={`px-2 py-0.5 rounded text-[11px] font-mono transition-all cursor-pointer flex items-center gap-1 ${albumDisplayMode === 'album_first'
                    ? 'bg-white/[0.1] text-white font-medium'
                    : 'text-[#8E8E93] hover:text-white'
                    }`}
                >
                  <Music className="w-3 h-3 text-[#D4AF37]" />
                  <span className="hidden xl:inline">Album First</span>
                </button>

                <button
                  onClick={() => onAlbumDisplayModeChange?.('folder_first')}
                  title="Show Physical Folder Name prominently"
                  className={`px-2 py-0.5 rounded text-[11px] font-mono transition-all cursor-pointer flex items-center gap-1 ${albumDisplayMode === 'folder_first'
                    ? 'bg-white/[0.1] text-white font-medium'
                    : 'text-[#8E8E93] hover:text-white'
                    }`}
                >
                  <Folder className="w-3 h-3 text-cyan-400" />
                  <span className="hidden xl:inline">Folder First</span>
                </button>
              </div>
            )}

            {/* Variant Stack Expand/Collapse All Action */}
            {viewMode === 'variant_stack' && (
              <button
                onClick={handleToggleExpandAll}
                className="px-2.5 py-1 rounded-lg bg-white/[0.04] hover:bg-white/[0.08] border border-white/[0.06] text-xs font-mono text-[#8E8E93] hover:text-white transition-all flex items-center gap-1.5 cursor-pointer"
              >
                {isAllExpanded ? (
                  <>
                    <ChevronsUp className="w-3.5 h-3.5 text-[#D4AF37]" />
                    <span className="hidden xl:inline">Collapse All</span>
                  </>
                ) : (
                  <>
                    <ChevronsDown className="w-3.5 h-3.5 text-[#D4AF37]" />
                    <span className="hidden xl:inline">Expand All</span>
                  </>
                )}
              </button>
            )}
          </div>
        )}
      </header>

      {/* 3. Active Triage Anomaly Banner */}
      {activeTriageIssue && (
        <div
          data-testid="active-triage-banner"
          className="px-6 py-2 bg-[#F59E0B]/10 border-b border-[#F59E0B]/30 flex items-center justify-between gap-4 text-xs shrink-0"
        >
          <div className="flex items-center gap-2.5">
            <div className="p-1 rounded bg-[#F59E0B]/20 text-[#F59E0B]">
              <ShieldAlert className="w-4 h-4" />
            </div>
            <div className="flex items-center flex-wrap gap-x-2">
              <span className="font-bold text-white">{activeTriageIssue.title}</span>
              <span className="text-[#D4AF37] font-mono text-[11px] font-semibold">
                &bull; {tracks.length} {tracks.length === 1 ? 'track' : 'tracks'} isolated
              </span>
              <span className="text-[#8E8E93] text-[11px] hidden lg:inline">
                ({activeTriageIssue.suggestedFix})
              </span>
            </div>
          </div>

          <div className="flex items-center gap-2">
            {onRemediateTriageIssue &&
              activeTriageIssue.affectedCount > 0 &&
              activeTriageIssue.isAutoFixable !== false &&
              Boolean(activeTriageIssue.autoFixAction) && (
                <button
                  onClick={() => onRemediateTriageIssue(activeTriageIssue.id)}
                  title={activeTriageIssue.suggestedFix || 'Apply 1-Click Auto Fix to all isolated tracks'}
                  className="px-3 py-1 rounded-lg bg-[#D4AF37]/20 text-[#D4AF37] hover:bg-[#D4AF37]/30 border border-[#D4AF37]/40 text-xs font-semibold flex items-center gap-1.5 transition-all shadow-sm cursor-pointer"
                >
                  <Sparkles className="w-3.5 h-3.5" />
                  <span>{activeTriageIssue.fixActionLabel || 'Auto-Fix'}</span>
                </button>
              )}
            {onClearTriageFilter && (
              <button
                onClick={onClearTriageFilter}
                title="Clear Triage Filter & Return to Full Grid View"
                className="p-1 rounded text-[#8E8E93] hover:text-white hover:bg-white/[0.06] transition-all cursor-pointer"
              >
                <X className="w-4 h-4" />
              </button>
            )}
          </div>
        </div>
      )}

      <div className="flex min-h-0 flex-1 overflow-hidden">
      {isFilterShelfOpen && <FilterEditor facets={facets} onFacetChange={onFacetChange} closeFilters={closeFilters} availableLanguages={availableLanguages} availableGenres={availableGenres} stagedAlbumsCount={stagedAlbumsCount} mountAndFolderScopedTracks={mountAndFolderScopedTracks} tracks={tracks} genreSourceReleases={genreSourceReleases} />}

      {/* 4. Main Canvas Workspace */}
      <div className="flex-1 min-h-0 min-w-0 overflow-hidden relative pb-28">
        {tracks.length === 0 ? (
          <div className="h-full w-full flex flex-col items-center justify-center p-8 text-center select-none overflow-y-auto">
            <div className="max-w-xl w-full flex flex-col items-center bg-[#131418] border border-white/[0.06] rounded-2xl p-10 shadow-2xl relative overflow-hidden">
              {totalLibraryTracksCount > 0 ? (
                <>
                  <div className="inline-flex items-center gap-2 px-3 py-1 rounded-full bg-[#F59E0B]/10 border border-[#F59E0B]/30 text-[10px] font-mono tracking-widest text-[#F59E0B] uppercase mb-6">
                    <span className="w-1.5 h-1.5 rounded-full bg-[#F59E0B] animate-pulse" />
                    Filtered View &bull; 0 Matching Tracks
                  </div>

                  <h2 className="text-xl font-bold text-white tracking-tight mb-2">
                    No Tracks Match Current Filter
                  </h2>
                  <p className="text-xs text-[#8E8E93] leading-relaxed max-w-md mb-6">
                    Your {isCoreEngineActive ? `${activeEngineLabel} ` : ''}collection contains {totalLibraryTracksCount} audio tracks across {totalLibraryReleasesCount ?? releases.length} albums, but none match the currently active search query or taxonomy filter.
                  </p>

                  {isCoreEngineActive && (
                    <div className="mb-6 max-w-md w-full rounded-xl bg-amber-500/10 border border-amber-500/25 px-3.5 py-2.5 text-[11px] text-amber-200/90 leading-relaxed">
                      {onSwitchToLocalEngine ? (
                        <>Listen is browsing <span className="font-semibold text-white">{activeEngineLabel}</span>. Folders added via Storage Manager belong to <span className="font-semibold text-white">This PC</span>.</>
                      ) : (
                        <>Listen is browsing <span className="font-semibold text-white">{activeEngineLabel}</span> directly from the Playback Engine.</>
                      )}
                    </div>
                  )}

                  <div className="flex flex-wrap items-center justify-center gap-3">
                    {onFacetChange && activeTokens.some(token => token.key !== 'search') && (
                      <button
                        onClick={() => {
                          onFacetChange?.({})
                        }}
                        className="px-6 py-2.5 rounded-xl bg-white text-black font-semibold text-xs shadow-xl transition-all flex items-center justify-center gap-2 cursor-pointer hover:bg-white/90"
                      >
                        <RotateCcw className="w-3.5 h-3.5" />
                        <span>Clear All Filters</span>
                      </button>
                    )}
                    {isCoreEngineActive && onSwitchToLocalEngine && (
                      <button
                        onClick={onSwitchToLocalEngine}
                        className="px-5 py-2.5 rounded-xl bg-white/[0.08] hover:bg-white/[0.14] border border-white/[0.12] text-white font-semibold text-xs transition-all cursor-pointer"
                      >
                        Switch to This PC
                      </button>
                    )}
                  </div>
                </>
              ) : (
                <>
                  <div className="inline-flex items-center gap-2 px-3 py-1 rounded-full bg-white/[0.05] border border-white/[0.08] text-[10px] font-mono tracking-widest text-[#D4AF37] uppercase mb-6">
                    <span className="w-1.5 h-1.5 rounded-full bg-[#D4AF37] animate-pulse" />
                    Audiophile Library Ready
                  </div>

                  <div className="w-20 h-20 rounded-2xl bg-white/[0.04] border border-white/[0.08] flex items-center justify-center mb-6 shadow-inner">
                    <FolderPlus className="w-10 h-10 text-[#D4AF37]" />
                  </div>

                  <h2 className="text-xl font-bold text-white tracking-tight mb-2">
                    No Music Ingested Yet
                  </h2>
                  <p className="text-xs text-[#8E8E93] leading-relaxed max-w-md mb-8">
                    Connect your local high-resolution audio directory to parse DSD, FLAC, ALAC, and WAV files with bit-accurate metadata, DR metering, and sidecar safety.
                  </p>

                  <button
                    onClick={onOpenImportModal}
                    className="w-full sm:w-auto px-8 py-3 rounded-xl bg-white hover:bg-white/90 text-black font-semibold text-xs shadow-xl transition-all flex items-center justify-center gap-3 cursor-pointer"
                  >
                    <FolderPlus className="w-4 h-4 text-black" />
                    <span>Import Music Folder</span>
                    <span className="text-[10px] font-mono px-1.5 py-0.5 rounded bg-black/10 text-black/80">⌘O</span>
                  </button>
                </>
              )}
            </div>
          </div>
        ) : (
          <>
            {viewMode === 'cover_grid' && (
              <div className="w-full h-full max-w-[2560px] mx-auto flex flex-col min-h-0">
                <AlbumCoverGrid
                  releases={releases}
                  tracks={tracks}
                  selectedTrackId={selectedTrackId}
                  onSelectTrack={onSelectTrack}
                  onInspectRelease={onInspectRelease}
                  onCustomizeRelease={onCustomizeRelease}
                  onUpdateReleaseDetails={onUpdateReleaseDetails}
                  onOpenBatchDiff={onOpenBatchDiff}
                  activeTab={activeCoverTab}
                  onActiveTabChange={setActiveCoverTab}
                  sortBy={coverSortBy}
                  onSortByChange={setCoverSortBy}
                  cardSize={coverCardSize}
                  onCardSizeChange={setCoverCardSize}
                  hideSubHeader={true}
                  selectedAlbumId={selectedAlbumId}
                  onSelectAlbumId={onSelectAlbumId}
                  selectedArtist={selectedArtist}
                  onSelectArtist={onSelectArtist}
                  selectedComposer={selectedComposer}
                  onSelectComposer={onSelectComposer}
                  splitReleaseIds={splitReleaseIds}
                  onToggleReleaseSplit={onToggleReleaseSplit}
                />
              </div>
            )}

            {viewMode === 'work_movement' && (
              <WorkMovementView
                works={works}
                tracks={tracks}
                releases={releases}
                displayMode={albumDisplayMode}
                selectedTrackId={selectedTrackId}
                onSelectTrack={onSelectTrack}
                onOpenSidecar={onOpenSidecar}
                onCustomizeRelease={onCustomizeRelease}
              />
            )}

            {viewMode === 'variant_stack' && (
              <div className="flex flex-col gap-3 p-6 overflow-y-auto h-full">
                {releases.map((release) => {
                  const activeReleaseId = tracks.find((t) => t.id === selectedTrackId)?.releaseId
                  const isSelected = activeReleaseId === release.id
                  const isExpanded = expandedReleaseIds.has(release.id) || isSelected
                  return (
                    <VariantStackCard
                      key={release.id}
                      release={release}
                      isSelected={isSelected}
                      isExpanded={isExpanded}
                      onToggleExpand={handleToggleExpand}
                      displayMode={albumDisplayMode}
                      onSelectVariant={onSelectVariant}
                      onInspectRelease={onInspectRelease}
                      onCustomizeRelease={onCustomizeRelease}
                      onToggleFavorite={(relId, nextFav) =>
                        onUpdateReleaseDetails?.(relId, { isFavorite: nextFav })
                      }
                    />
                  )
                })}
              </div>
            )}

            {viewMode === 'virtual_table' && (
              <div className="w-full h-full max-w-[2000px] mx-auto flex flex-col min-h-0">
                <VirtualDataTable
                  tracks={tracks}
                  releases={releases}
                  albumDisplayMode={albumDisplayMode}
                  selectedTrackId={selectedTrackId}
                  onSelectTrack={onSelectTrack}
                  selectedTrackIds={selectedTrackIds}
                  onToggleTrackSelection={onToggleTrackSelection}
                  onSelectAll={onSelectAllTracks}
                  onOpenMultiEdit={() => setIsMultiEditOpen(true)}
                  onOpenBatchDiff={onOpenBatchDiff}
                  onOpenBatchAi={onOpenBatchAi}
                  onOpenSidecar={onOpenSidecar}
                  onCustomizeRelease={onCustomizeRelease}
                  onInspectRelease={onInspectRelease}
                  onUpdateReleaseDetails={onUpdateReleaseDetails}
                />
              </div>
            )}

            {viewMode === 'folder_tree' && (
              <FolderTreeExplorer
                tracks={tracks}
                releases={releases}
                selectedTrackId={selectedTrackId}
                onSelectTrack={onSelectTrack}
                filterQuery={searchQuery}
              />
            )}
          </>
        )}
      </div>

      </div>

      {/* Spreadsheet Multi-Edit Modal */}
      {isMultiEditOpen && (
        <SpreadsheetMultiEdit
          selectedTracks={selectedTracksList}
          onClose={() => setIsMultiEditOpen(false)}
          onApplyEdits={onApplyBatchEdits}
        />
      )}
    </main>
  )
}

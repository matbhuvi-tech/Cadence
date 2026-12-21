import React, { createContext, useCallback, useContext, useEffect, useMemo, useRef, useState } from 'react'
import type { Credit, CreditRole, Track, Release } from '../core/types'
import { useAudioPlayer } from './AudioPlayerContext'
import { tauriBridge } from '../services/tauriBridge'
import {
  createAuthenticatedHttpChannel,
  createDesktopCoreControllerStore,
  createFetchHttpCoreBridge,
  probeCoreNodeAddress,
  withHealthLatency,
  type CoreCommandInput,
  type CoreControllerState,
  type DesktopCoreControllerStore,
  type DiscoveredCoreNode,
  type HttpCoreTransportBridge,
  type SavedCoreProfile,
  type StorageLike,
} from '../services/coreControllerTransport'
import {
  createBrowserArtworkFetch,
  createEngineArtworkCache,
  createEngineClient,
  readStoredArtworkMemoryEntries,
  stripCoreReleasePrefix,
  writeStoredArtworkMemoryEntries,
  type EngineArtworkCache,
  type EngineClient,
} from '../services/engineClient'
import { synchronizeArtworkChanges, type ArtworkSyncStore } from '../services/artworkChangeSync'
import {
  CoreServiceError,
  type CoreCatalogTrack,
  type CoreRequest,
  type CoreSnapshot,
  type EngineEventRecord,
} from '../core/coreProtocol'
import {
  shouldClearPendingPlayFromSnapshot,
  type PendingPlayTarget,
} from '../core/pendingPlayState'
import type { EngineActivity } from '../core/engineSession'
import type { AudioEndpoint } from '../core/endpointRouting'

export interface CoreQueueEntryProjection {
  entryId: string
  track: Track
}

export interface EngineControllerContextValue {
  state: CoreControllerState
  isCoreActive: boolean
  isBootstrapping: boolean
  retryStartupConnection: () => Promise<void>
  cancelStartupConnection: () => void
  activeCoreSnapshot: CoreSnapshot | null
  engineClient: EngineClient | null
  coreCatalogTracks: Track[]
  coreCatalogReleases: Release[]
  coreNowPlayingTrack: Track | null
  coreQueueEntries: CoreQueueEntryProjection[]
  coreCurrentEntryIndex: number
  coreUpcomingEntries: CoreQueueEntryProjection[]
  probeAndStageAddress: (input: {
    baseUrl: string
    label?: string
    pairingToken?: string
    certFingerprint?: string
    trustInsecure?: boolean
    musicRoots?: string[]
  }) => Promise<{ ok: boolean; error?: string }>
  stageSavedProfile: (profile: SavedCoreProfile) => Promise<{ ok: boolean; error?: string }>
  discoverCores: () => Promise<DiscoveredCoreNode[]>
  updateStagedMusicRoots: (roots: string[]) => void
  cancelStaging: () => void
  activateStagedCore: () => Promise<void>
  switchToSavedCore: (profile: SavedCoreProfile) => Promise<void>
  confirmLocalToCoreSwitch: () => Promise<void>
  requestSwitchToLocal: () => Promise<void>
  confirmLeaveCore: (disposition: 'leave_core_playing' | 'stop_before_switch') => Promise<void>
  dismissSwitchPrompt: () => void
  reconnectCore: () => Promise<void>
  removeSavedCore: (engineId: string, libraryId: string) => void
  corePlayTrack: (trackId: string, queueTrackIds?: string[]) => Promise<void>
  coreTogglePlayPause: () => Promise<void>
  coreStop: (options?: { immediateIdle?: boolean }) => Promise<void>
  coreNextTrack: () => Promise<void>
  corePrevTrack: () => Promise<void>
  coreSeek: (seconds: number) => Promise<void>
  coreJumpToEntry: (entryId: string) => Promise<void>
  coreRemoveQueueEntry: (entryId: string) => Promise<void>
  coreClearUpcomingQueue: () => Promise<void>
  coreReorderQueueEntry: (fromIndex: number, toIndex: number) => Promise<void>
  coreSetModes: (repeat: 'off' | 'one' | 'all', shuffle: boolean) => Promise<void>
  coreRefreshSnapshot: () => Promise<CoreSnapshot | null>
  coreRefreshCatalog: () => Promise<void>
  resolveCoreArtworkUrl: (rawReleaseId: string) => Promise<string | null>
  getCachedCoreArtworkUrl: (rawReleaseId: string) => string | null
  getLastKnownCoreArtworkUrl: (rawReleaseId: string) => string | null
  invalidateCoreArtwork: (rawReleaseId?: string) => void
  artworkVersion: number
  artworkMemoryCapacity: number
  setArtworkMemoryCapacity: (entries: number) => void
  artistPortraits: Record<string, string>
  subscribeEngineEvents: (listener: (event: EngineEventRecord) => void) => () => void
  selectLocalEndpointWithCoreGuard: (endpoint: AudioEndpoint) => Promise<void>
  confirmRs130Takeover: () => Promise<void>
}

const EngineControllerContext = createContext<EngineControllerContextValue | null>(null)

function createSafeLocalStorage(): StorageLike | null {
  try {
    if (typeof window === 'undefined' || !window.localStorage) return null
    return {
      getItem: (k: string) => {
        try {
          return window.localStorage.getItem(k)
        } catch {
          return null
        }
      },
      setItem: (k: string, v: string) => {
        try {
          window.localStorage.setItem(k, v)
        } catch {
          // ignore restricted storage
        }
      },
    }
  } catch {
    return null
  }
}

function createDesktopHttpBridge(): HttpCoreTransportBridge {
  const fetchBridge = createFetchHttpCoreBridge()
  if (!tauriBridge.isTauri()) {
    return { ...fetchBridge, probeHealth: withHealthLatency(fetchBridge.probeHealth) }
  }
  return {
    probeHealth: withHealthLatency((profile) => tauriBridge.coreProbeEndpoint(profile)),
    async postCoreRequest(profile, req) {
      return tauriBridge.coreControlRequest(profile, req)
    },
  }
}

function normalizeCoreFormat(rawFormat?: string): Track['format'] {
  const upper = (rawFormat || '').trim().toUpperCase()
  switch (upper) {
    case 'DSD':
    case 'DSF':
    case 'DFF':
      return 'DSD'
    case 'WAV':
    case 'AIFF':
    case 'AIF':
      return 'WAV'
    case 'ALAC':
    case 'M4A':
      return 'ALAC'
    case 'AAC':
      return 'AAC'
    case 'MP3':
    case 'OGG':
      return 'MP3'
    case 'FLAC':
    default:
      return 'FLAC'
  }
}

function formatCoreSampleRateStr(
  format: Track['format'],
  sampleRate?: number,
  bitDepth?: number,
  rawFormat?: string,
): string {
  if (format === 'DSD') {
    if (sampleRate && sampleRate >= 22_000_000) return 'DSD512 (22.6 MHz)'
    if (sampleRate && sampleRate >= 11_000_000) return 'DSD256 (11.3 MHz)'
    if (sampleRate && sampleRate >= 5_500_000) return 'DSD128 (5.6 MHz)'
    if (sampleRate && sampleRate >= 2_700_000) return 'DSD64 (2.8 MHz)'
    return '1-bit DSD'
  }
  const khz = sampleRate ? `${Number((sampleRate / 1000).toFixed(1))} kHz` : ''
  const bits = bitDepth ? `${bitDepth}-bit` : ''
  const combined = [bits, khz].filter(Boolean).join(' / ')
  if (combined) return combined
  return rawFormat ? 'Core Stream' : 'Core Stream'
}

export function cleanEditionLabel(rawEdition?: string | null, albumTitle?: string | null): string {
  if (!rawEdition) return ''
  let cleaned = rawEdition
    .replace(/\b(?:lossless|flac|wav|eac|web|cd)[-\s]+rip\b/gi, ' ')
    .replace(/\bcdrip\b/gi, ' ')
    .replace(/\(\s*[-–—_:]*\s*\)|\[\s*[-–—_:]*\s*\]/g, ' ')
    .replace(/\s+/g, ' ')
    .replace(/^[\s\-–—_:]+|[\s\-–—_:]+$/g, '')
    .trim()
  if (!cleaned) return ''
  const title = albumTitle?.trim() || ''
  if (title) {
    if (cleaned.toLowerCase() === title.toLowerCase()) return ''
    if (cleaned.toLowerCase().startsWith(title.toLowerCase())) {
      const rest = cleaned.slice(title.length)
      if (!rest || /^[^a-z0-9]/i.test(rest)) {
        const stripped = rest
          .replace(/^[\s\-–—_:]+|[\s\-–—_:]+$/g, '')
          .trim()
        cleaned = stripped.replace(/^(?:\((.*)\)|\[(.*)\])$/, '$1$2').trim()
      }
    }
    if (!cleaned || cleaned.toLowerCase() === title.toLowerCase()) return ''
    if (title.toLowerCase().includes(cleaned.toLowerCase())) return ''
  }
  return cleaned
}

export function selectCatalogTracksForUi(
  hydrated: readonly CoreCatalogTrack[],
  snapshotTracks: readonly CoreCatalogTrack[],
): readonly CoreCatalogTrack[] {
  return hydrated.length > 0 && hydrated.length >= snapshotTracks.length
    ? hydrated
    : snapshotTracks
}

function mapCoreCreditRole(role: string): CreditRole {
  const trimmed = role.trim()
  const lower = trimmed.toLowerCase()
  if (lower === 'primary' || lower === 'primary_artist' || lower === 'performer') {
    return 'Performer' as CreditRole
  }
  if (lower === 'featured' || lower === 'featured_artist' || lower === 'featured performer') {
    return 'Featured' as CreditRole
  }
  if (lower === 'composer') {
    return 'Composer' as CreditRole
  }
  if (lower === 'albumartist' || lower === 'album_artist' || lower === 'album artist') {
    return 'AlbumArtist' as CreditRole
  }
  return trimmed as CreditRole
}

export function mapCoreCatalogToUi(tracks: readonly CoreCatalogTrack[]): {
  tracks: Track[]
  releases: Release[]
} {
  const nowIso = '2026-11-15T00:00:00Z'
  const releaseMap = new Map<string, { release: Release; tracks: Track[] }>()
  const uiTracks: Track[] = []

  tracks.forEach((ct) => {
    const releaseId = ct.releaseId
      ? `core_rel_${ct.releaseId}`
      : `core_rel_${ct.album.toLowerCase().replace(/[^a-z0-9]+/g, '_') || 'album'}`
    const existing = releaseMap.get(releaseId)
    const fallbackTrackNo = existing ? existing.tracks.length + 1 : 1
    const format = normalizeCoreFormat(ct.format)
    const sampleRateStr = formatCoreSampleRateStr(format, ct.sampleRate, ct.bitDepth, ct.format)
    const isHighRes =
      format === 'DSD' || (ct.sampleRate ?? 0) > 48_000 || (ct.bitDepth ?? 0) > 16
    const discNumber = ct.discNumber ?? 1
    const releaseYear = ct.releaseYear ?? 0
    const editionLabel = cleanEditionLabel(ct.edition, ct.album)
    const displayAlbumTitle = editionLabel ? `${ct.album} (${editionLabel})` : ct.album
    const displayAlbumArtist = ct.isCompilation
      ? 'Various Artists'
      : ct.albumArtist?.trim() || ct.artist

    const credits: Credit[] =
      Array.isArray(ct.credits) && ct.credits.length > 0
        ? ct.credits
            .filter((c) => Boolean(c.name?.trim()))
            .map((c) => ({
              personId: c.artistId,
              personName: c.name.trim(),
              role: mapCoreCreditRole(c.role),
            }))
        : []

    const uiTrack: Track = {
      id: ct.id,
      releaseId,
      recordingId: ct.id,
      trackNumber: ct.trackNumber ?? fallbackTrackNo,
      discNumber,
      title: ct.title,
      artistCredit: ct.artist,
      albumArtist: ct.albumArtist,
      composerName: ct.composerName ?? undefined,
      genre: ct.genreTags?.[0],
      folderName: ct.folderName ?? undefined,
      folderPath: ct.folderPath?.trim() || undefined,
      fileName: ct.fileName?.trim() || undefined,
      language: ct.language ?? undefined,
      drScore: ct.dynamicRange ?? undefined,
      lyrics: ct.lyrics ?? undefined,
      hasEmbeddedArt: ct.hasCoverArt,
      fingerprintStatus: ct.fingerprintStatus ?? undefined,
      provenanceStatus: ct.provenanceStatus ?? undefined,
      canonicalReleaseYear: ct.releaseYear,
      durationSeconds: ct.durationSeconds,
      duration: ct.durationSeconds,
      filePath: ct.id,
      fileSize: 0,
      storageMountId: 'core',
      sidecarStatus: 'synced',
      modifiedTimestamp: nowIso,
      checksumValid: true,
      accurateRipConfidence: 0,
      sampleRateStr,
      format,
      sampleRate: ct.sampleRate,
      bitDepth: ct.bitDepth,
      isHighRes,
      credits,
      masterReleaseId: releaseId,
      isOnline: true,
      albumTitle: displayAlbumTitle,
      releaseTitle: displayAlbumTitle,
    }
    uiTracks.push(uiTrack)

    const coreArtworkSentinel =
      ct.hasCoverArt && ct.releaseId ? `cadence-art://${ct.releaseId}` : ''

    if (existing) {
      existing.tracks.push(uiTrack)
      existing.release.tracksCount = existing.tracks.length
      if (discNumber > existing.release.discsCount) {
        existing.release.discsCount = discNumber
      }
      if (existing.release.releaseYear === 0 && releaseYear > 0) {
        existing.release.releaseYear = releaseYear
        existing.release.originalYear = releaseYear
      }
      if (!existing.release.folderPath && ct.folderPath?.trim()) {
        existing.release.folderPath = ct.folderPath.trim()
      }
      if (!existing.release.composerName && ct.composerName) {
        existing.release.composerName = ct.composerName
      }
      if ((!existing.release.genreTags || existing.release.genreTags.length === 0) && ct.genreTags?.length) {
        existing.release.genreTags = ct.genreTags
      }
      if (!existing.release.artwork.frontCoverUrl && coreArtworkSentinel) {
        existing.release.artwork.frontCoverUrl = coreArtworkSentinel
        existing.release.coverArtUrl = coreArtworkSentinel
      }
      if (ct.isCompilation) {
        existing.release.isCompilation = true
        existing.release.artistCredit = 'Various Artists'
      }
    } else {
      releaseMap.set(releaseId, {
        release: {
          id: releaseId,
          masterReleaseId: releaseId,
          title: displayAlbumTitle,
          folderName: ct.folderName?.trim() || editionLabel || ct.album,
          folderPath: ct.folderPath?.trim() || '',
          artistCredit: displayAlbumArtist,
          composerName: ct.composerName ?? undefined,
          releaseYear,
          originalYear: releaseYear,
          label: 'Cadence Core',
          catalogNumber: editionLabel,
          mediaFormat: 'Digital',
          country: '',
          matrixRunout: '',
          coverArtUrl: coreArtworkSentinel || undefined,
          artwork: {
            frontCoverUrl: coreArtworkSentinel,
            resolution: coreArtworkSentinel ? 'Engine Artwork' : '0x0',
            width: 0,
            height: 0,
            dpi: 72,
            colorProfile: 'sRGB',
            isLowRes: false,
            hasBookletPdf: false,
          },
          variants: [],
          discsCount: discNumber,
          tracksCount: 1,
          genreTags: ct.genreTags ?? [],
          storageMountId: 'core',
          isCompilation: Boolean(ct.isCompilation),
        },
        tracks: [uiTrack],
      })
    }
  })

  return {
    tracks: uiTracks,
    releases: Array.from(releaseMap.values()).map((entry) => entry.release),
  }
}

export const EngineControllerProvider: React.FC<{
  children: React.ReactNode
  storeOverride?: DesktopCoreControllerStore
}> = ({ children, storeOverride }) => {
  const {
    isPlaying,
    isPaused,
    stop,
    selectEndpoint,
    registerExternalPlaybackDelegate,
    pendingPlay,
    beginPendingPlay,
    finishPendingPlay,
  } = useAudioPlayer()

  const activityRef = useRef<EngineActivity>('idle')
  activityRef.current = isPlaying && !isPaused ? 'playing' : isPaused ? 'paused' : 'idle'

  const stopRef = useRef(stop)
  stopRef.current = stop

  const bridgeRef = useRef<HttpCoreTransportBridge | null>(null)
  if (!bridgeRef.current) {
    bridgeRef.current = createDesktopHttpBridge()
  }

  const storeRef = useRef<DesktopCoreControllerStore | null>(storeOverride ?? null)
  if (!storeRef.current) {
    const httpBridge = bridgeRef.current
    storeRef.current = createDesktopCoreControllerStore({
      storage: createSafeLocalStorage(),
      httpBridge,
      channelFactory: (profile) => createAuthenticatedHttpChannel(profile, httpBridge),
      discoverNodes: () => tauriBridge.discoverCoreNodes(),
      readLocalPairingEndpoint: () => tauriBridge.localCorePairingEndpoint(),
      localOwner: {
        getActivity: () => activityRef.current,
        stopAndAcknowledge: async () => {
          await stopRef.current()
          activityRef.current = 'idle'
          return true
        },
        request: async (_req: CoreRequest) => ({ ok: true, data: {} }),
      },
    })
  }

  const store = storeRef.current
  const [state, setState] = useState<CoreControllerState>(() => store.getState())
  const [isBootstrapping, setIsBootstrapping] = useState<boolean>(() => !storeOverride)
  const initialConnectionRef = useRef<Promise<void> | null>(null)
  const eventListenersRef = useRef(new Set<(event: EngineEventRecord) => void>())
  const pendingCatalogRefreshRef = useRef(false)
  const [artworkVersion, setArtworkVersion] = useState(0)
  const [artworkMemoryCapacity, setArtworkMemoryCapacityState] = useState<number>(() =>
    readStoredArtworkMemoryEntries(),
  )
  const [artistPortraitNonce, setArtistPortraitNonce] = useState(0)
  const [artistPortraits, setArtistPortraits] = useState<Record<string, string>>({})
  const initialCoreSnapActivity = state.view.session.active.kind === 'core'
    ? state.view.snapshot?.playback.activity
    : undefined
  const isTransportActiveNow =
    isPlaying ||
    isPaused ||
    initialCoreSnapActivity === 'playing' ||
    initialCoreSnapActivity === 'paused' ||
    initialCoreSnapActivity === 'loading'
  const isTransportActiveRef = useRef(isTransportActiveNow)
  isTransportActiveRef.current = isTransportActiveNow
  const wasTransportActiveRef = useRef(isTransportActiveNow)
  const cooldownUntilRef = useRef(0)
  const cooldownTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null)
  const [isCooldownActive, setIsCooldownActive] = useState(false)
  const pendingArtworkSyncRef = useRef(false)
  const syncInFlightRef = useRef<Promise<void> | null>(null)
  const syncQueuedRef = useRef(false)
  const isFullyIdleRef = useRef<() => boolean>(() => false)
  isFullyIdleRef.current = () =>
    !isTransportActiveRef.current && Date.now() >= cooldownUntilRef.current

  const artworkCacheRef = useRef<EngineArtworkCache | null>(null)
  if (!artworkCacheRef.current) {
    artworkCacheRef.current = createEngineArtworkCache({
      fetchArtwork: tauriBridge.isTauri()
        ? (target, releaseId, ifNoneMatch) =>
            tauriBridge.coreFetchArtwork(target, releaseId, ifNoneMatch)
        : createBrowserArtworkFetch(),
      maxEntries: artworkMemoryCapacity,
      isFullyIdle: () => isFullyIdleRef.current(),
      getMaxConcurrent: () => (isFullyIdleRef.current() ? 6 : 2),
      persistentStore: tauriBridge.isTauri()
        ? {
            get: (engineId, item) => tauriBridge.desktopArtworkGet(engineId, item),
            put: (engineId, item, base64, contentType, etag, expectedGeneration) =>
              tauriBridge.desktopArtworkPut(
                engineId,
                item,
                base64,
                contentType,
                etag,
                expectedGeneration,
              ),
            markFresh: (engineId, item, etag, expectedGeneration) =>
              tauriBridge.desktopArtworkMarkFresh(engineId, item, etag, expectedGeneration),
          }
        : undefined,
      onArtworkUpdated: () => {
        setArtworkVersion((v) => v + 1)
      },
    })
  }

  const setArtworkMemoryCapacity = useCallback((entries: number) => {
    const clamped = writeStoredArtworkMemoryEntries(entries)
    setArtworkMemoryCapacityState(clamped)
    artworkCacheRef.current?.setMaxEntries(clamped)
  }, [])

  useEffect(() => {
    if (isTransportActiveNow) {
      wasTransportActiveRef.current = true
      cooldownUntilRef.current = 0
      if (cooldownTimerRef.current !== null) {
        clearTimeout(cooldownTimerRef.current)
        cooldownTimerRef.current = null
      }
      setIsCooldownActive(false)
      return
    }
    if (wasTransportActiveRef.current) {
      wasTransportActiveRef.current = false
      cooldownUntilRef.current = Date.now() + 30_000
      setIsCooldownActive(true)
      if (cooldownTimerRef.current !== null) {
        clearTimeout(cooldownTimerRef.current)
      }
      cooldownTimerRef.current = setTimeout(() => {
        cooldownTimerRef.current = null
        cooldownUntilRef.current = 0
        setIsCooldownActive(false)
        setArtworkVersion((v) => v + 1)
      }, 30_000)
    }
  }, [isTransportActiveNow])

  useEffect(() => {
    return () => {
      if (cooldownTimerRef.current !== null) {
        clearTimeout(cooldownTimerRef.current)
        cooldownTimerRef.current = null
      }
    }
  }, [])

  useEffect(() => {
    setState(store.getState())
    const unsub = store.subscribe((next) => setState(next))
    return () => {
      unsub()
    }
  }, [store])

  useEffect(() => {
    if (storeOverride) {
      setIsBootstrapping(false)
      return
    }
    let mounted = true
    // Reuse the in-flight connection when Strict Mode replays this effect.
    initialConnectionRef.current ??= store.bootstrapStartupConnection()
    void initialConnectionRef.current
      .catch(() => {})
      .finally(() => {
        if (mounted) setIsBootstrapping(false)
      })
    return () => {
      mounted = false
    }
  }, [store, storeOverride])

  const isCoreActive = state.view.session.active.kind === 'core'
  const activeCoreSnapshot = isCoreActive ? state.view.snapshot : null
  const activeProfile = isCoreActive ? state.activeProfile : null
  const catalogRevision = activeCoreSnapshot?.catalog.revision ?? 0
  const activeCapabilities = state.activeDescriptor?.capabilities
  const supportsArtworkChangesRef = useRef(false)
  supportsArtworkChangesRef.current = Boolean(
    activeCapabilities?.includes('artwork.changes'),
  )

  const engineClient = useMemo(() => {
    if (!isCoreActive || !activeProfile || !bridgeRef.current) return null
    const bridge = bridgeRef.current
    return createEngineClient(activeProfile, (target, body) =>
      bridge.postCoreRequest(target, body),
    )
  }, [isCoreActive, activeProfile])

  const runArtworkChangeSync = useCallback(async () => {
    if (!isCoreActive || !activeProfile || !engineClient || !tauriBridge.isTauri()) return
    if (!isFullyIdleRef.current()) {
      pendingArtworkSyncRef.current = true
      return
    }
    if (syncInFlightRef.current) {
      syncQueuedRef.current = true
      return
    }
    const engineId = activeProfile.engineId
    const storeAdapter: ArtworkSyncStore = {
      readCursor: (id) => tauriBridge.desktopArtworkReadCursor(id),
      applyPage: async (id, update) => {
        await tauriBridge.desktopArtworkApplyPage(id, update)
        if (update.invalidateAll) {
          artworkCacheRef.current?.markStale(id)
          setArtworkVersion((v) => v + 1)
        } else if (update.changes.length > 0) {
          const keys = update.changes.map((c) =>
            c.kind === 'artist' ? `artist/${c.id}` : c.id,
          )
          artworkCacheRef.current?.markStale(id, keys)
          setArtworkVersion((v) => v + 1)
        }
      },
    }
    pendingArtworkSyncRef.current = false
    const task = (async () => {
      try {
        await synchronizeArtworkChanges({
          engineId,
          store: storeAdapter,
          fetchPage: (input) => engineClient.fetchArtworkChanges(input),
          canContinue: () => isFullyIdleRef.current(),
        })
        if (!isFullyIdleRef.current()) {
          pendingArtworkSyncRef.current = true
        }
      } catch (err) {
        if (err instanceof CoreServiceError && err.code === 'unsupported_capability') {
          pendingArtworkSyncRef.current = false
          return
        }
        pendingArtworkSyncRef.current = true
      } finally {
        syncInFlightRef.current = null
        if (syncQueuedRef.current) {
          syncQueuedRef.current = false
          if (isFullyIdleRef.current()) {
            void runArtworkChangeSync()
          } else {
            pendingArtworkSyncRef.current = true
          }
        }
      }
    })()
    syncInFlightRef.current = task
    await task
  }, [isCoreActive, activeProfile, engineClient])

  const runArtworkChangeSyncRef = useRef(runArtworkChangeSync)
  runArtworkChangeSyncRef.current = runArtworkChangeSync

  useEffect(() => {
    if (!isCoreActive || !activeProfile || !engineClient) {
      pendingArtworkSyncRef.current = false
      syncQueuedRef.current = false
      return
    }
    pendingArtworkSyncRef.current = true
    if (isFullyIdleRef.current()) {
      void runArtworkChangeSync()
    }
  }, [isCoreActive, activeProfile, engineClient, runArtworkChangeSync])

  useEffect(() => {
    if (isCoreActive && !isTransportActiveNow && !isCooldownActive && pendingArtworkSyncRef.current) {
      void runArtworkChangeSync()
    }
  }, [isCoreActive, isTransportActiveNow, isCooldownActive, runArtworkChangeSync])

  useEffect(() => {
    if (!engineClient) {
      setArtistPortraits({})
      return
    }
    let cancelled = false
    void engineClient
      .listEnrichmentArtists()
      .then((rows) => {
        if (cancelled) return
        const next: Record<string, string> = {}
        for (const row of rows) {
          const url = row.artworkUrl || (row.hasArtwork ? `cadence-artist-art://${row.id}` : '')
          if (!url) continue
          const lower = row.name.toLowerCase().trim()
          if (lower) next[lower] = url
          if (row.aliasNorm) next[row.aliasNorm] = url
        }
        setArtistPortraits(next)
      })
      .catch(() => {})
    return () => {
      cancelled = true
    }
  }, [engineClient, artistPortraitNonce])

  useEffect(() => {
    if (!isCoreActive || !activeProfile) {
      pendingCatalogRefreshRef.current = false
      artworkCacheRef.current?.clear()
      void tauriBridge.coreDisconnectEvents()
      return
    }
    if (!tauriBridge.isTauri()) return
    let cancelled = false
    let unlisten: (() => void) | undefined
    let reconnectTimer: ReturnType<typeof setTimeout> | null = null
    let catalogRefreshTimer: ReturnType<typeof setTimeout> | null = null

    const isPlaybackIdleNow = () => {
      const snapActivity = store.getState().view.snapshot?.playback.activity
      return activityRef.current === 'idle' && snapActivity !== 'playing' && snapActivity !== 'paused'
    }

    const scheduleCatalogRefresh = () => {
      if (cancelled) return
      if (!isPlaybackIdleNow()) {
        pendingCatalogRefreshRef.current = true
        return
      }
      if (catalogRefreshTimer !== null) {
        clearTimeout(catalogRefreshTimer)
      }
      catalogRefreshTimer = setTimeout(() => {
        catalogRefreshTimer = null
        if (cancelled) return
        if (!isPlaybackIdleNow()) {
          pendingCatalogRefreshRef.current = true
          return
        }
        pendingCatalogRefreshRef.current = false
        void store.refreshCatalog().catch(() => {})
      }, 400)
    }

    const scheduleSseReconnect = () => {
      if (cancelled || reconnectTimer !== null) return
      reconnectTimer = setTimeout(() => {
        reconnectTimer = null
        if (cancelled) return
        void tauriBridge
          .coreConnectEvents(activeProfile, activeProfile.engineId)
          .then(() => {
            if (!cancelled) {
              scheduleCatalogRefresh()
              pendingArtworkSyncRef.current = true
              void runArtworkChangeSyncRef.current()
            }
          })
          .catch(() => {
            scheduleSseReconnect()
          })
      }, 5000)
    }

    void tauriBridge
      .listenCoreEvents((ev) => {
        if (cancelled || ev.engineId !== activeProfile.engineId) return
        const payload = ev.payload as EngineEventRecord | null
        if (!payload || typeof payload.event !== 'string') return
        if (payload.event === 'catalog.changed') {
          if (supportsArtworkChangesRef.current) {
            pendingArtworkSyncRef.current = true
            void runArtworkChangeSyncRef.current()
          } else {
            artworkCacheRef.current?.markStale(activeProfile.engineId)
            setArtworkVersion((v) => v + 1)
          }
          setArtistPortraitNonce((n) => n + 1)
          scheduleCatalogRefresh()
        } else if (payload.event === 'enrichment.updated') {
          const data = (payload.data ?? {}) as Record<string, unknown>
          const rid = typeof data.releaseId === 'string' ? data.releaseId : undefined
          const aid = typeof data.artistId === 'string' ? data.artistId : undefined
          const act = typeof data.action === 'string' ? data.action : undefined
          if (data.artworkOutcome || act === 'save_overlay' || act === 'accept_proposal' || act === 'revert_to_file') {
            artworkCacheRef.current?.invalidate(aid ? `artist/${aid}` : rid)
            setArtworkVersion((v) => v + 1)
            if (supportsArtworkChangesRef.current) {
              pendingArtworkSyncRef.current = true
              void runArtworkChangeSyncRef.current()
            }
            if (aid) {
              setArtistPortraitNonce((n) => n + 1)
            }
          }
        } else if (payload.event === 'stream.disconnected') {
          scheduleSseReconnect()
        }
        for (const fn of eventListenersRef.current) {
          try {
            fn(payload)
          } catch {
            // ignore subscriber error
          }
        }
      })
      .then((fn) => {
        if (cancelled) fn()
        else unlisten = fn
      })

    void tauriBridge
      .coreConnectEvents(activeProfile, activeProfile.engineId)
      .catch(() => {
        scheduleSseReconnect()
      })

    return () => {
      cancelled = true
      if (reconnectTimer !== null) {
        clearTimeout(reconnectTimer)
        reconnectTimer = null
      }
      if (catalogRefreshTimer !== null) {
        clearTimeout(catalogRefreshTimer)
        catalogRefreshTimer = null
      }
      unlisten?.()
      void tauriBridge.coreDisconnectEvents()
    }
  }, [isCoreActive, activeProfile, store])

  useEffect(() => {
    if (!isCoreActive || !pendingCatalogRefreshRef.current) return
    const snapActivity = activeCoreSnapshot?.playback.activity
    if (activityRef.current === 'idle' && snapActivity !== 'playing' && snapActivity !== 'paused') {
      pendingCatalogRefreshRef.current = false
      void store.refreshCatalog().catch(() => {})
    }
  }, [isCoreActive, isPlaying, isPaused, activeCoreSnapshot?.playback.activity, store])

  useEffect(() => {
    return () => {
      artworkCacheRef.current?.clear()
    }
  }, [])

  const playIntentRef = useRef(0)

  const commitCoreQueueAndPlayRef = useRef<
    (trackId: string, queueTrackIds?: string[], forceTakeover?: boolean) => Promise<void>
  >(async () => {})

  commitCoreQueueAndPlayRef.current = async (trackId, queueTrackIds, forceTakeover = false) => {
    const intentId = ++playIntentRef.current
    const executeSequence = async (useForceTakeover: boolean) => {
      if (playIntentRef.current !== intentId) return
      const validIds = queueTrackIds && queueTrackIds.length > 0 ? queueTrackIds : null

      if (useForceTakeover) {
        const afterPlay = await store.executeCoreCommand({
          operation: 'playback.control',
          action: 'play',
          trackId,
          forceTakeover: true,
        })
        if (playIntentRef.current !== intentId || !validIds) return
        let preserved = false
        const baseTs = Date.now().toString(36)
        const entries = validIds.map((id, i) => {
          if (!preserved && id === trackId && afterPlay.queue.currentEntryId) {
            preserved = true
            return { entryId: afterPlay.queue.currentEntryId, trackId: id }
          }
          return { entryId: `qe_${baseTs}_${i}`, trackId: id }
        })
        await store.executeCoreCommand({ operation: 'queue.replace', entries })
        return
      }

      if (validIds) {
        const baseTs = Date.now().toString(36)
        const entries = validIds.map((id, i) => ({
          entryId: `qe_${baseTs}_${i}`,
          trackId: id,
        }))
        await store.executeCoreCommand({ operation: 'queue.replace', entries })
        if (playIntentRef.current !== intentId) return
      }

      await store.executeCoreCommand({
        operation: 'playback.control',
        action: 'play',
        trackId,
      })
    }

    if (!forceTakeover && store.getState().view.snapshot?.playback.takeoverRequired) {
      store.requestExternalRs130Takeover(trackId, () =>
        commitCoreQueueAndPlayRef.current(trackId, queueTrackIds, true),
      )
      return
    }

    try {
      await executeSequence(forceTakeover)
    } catch (err) {
      if (err instanceof CoreServiceError && err.code === 'takeover_required') {
        store.requestExternalRs130Takeover(trackId, () =>
          commitCoreQueueAndPlayRef.current(trackId, queueTrackIds, true),
        )
        return
      }
      throw err
    }
  }

  useEffect(() => {
    if (typeof registerExternalPlaybackDelegate !== 'function') return
    if (!isCoreActive) {
      registerExternalPlaybackDelegate(null)
      return
    }
    registerExternalPlaybackDelegate({
      playTrack: async (track, queueContext) => {
        const queueIds =
          queueContext && queueContext.length > 0 ? queueContext.map((t) => t.id) : undefined
        await commitCoreQueueAndPlayRef.current(track.id, queueIds, false)
      },
      addToQueue: async (tracksInput) => {
        const items = Array.isArray(tracksInput) ? tracksInput : [tracksInput]
        if (items.length === 0) return
        const snap = store.getState().view.snapshot
        const baseEntries = snap?.queue.entries ?? []
        const entries = [
          ...baseEntries,
          ...items.map((t, i) => ({
            entryId: `qe_${Date.now().toString(36)}_${i}`,
            trackId: t.id,
          })),
        ]
        await store.executeCoreCommand({ operation: 'queue.replace', entries })
      },
      playNext: async (tracksInput) => {
        const items = Array.isArray(tracksInput) ? tracksInput : [tracksInput]
        if (items.length === 0) return
        const snap = store.getState().view.snapshot
        const baseEntries = snap?.queue.entries ?? []
        const curIdx = baseEntries.findIndex((e) => e.entryId === snap?.queue.currentEntryId)
        const insertIdx = curIdx >= 0 ? curIdx + 1 : 0
        const added = items.map((t, i) => ({
          entryId: `qe_${Date.now().toString(36)}_next_${i}`,
          trackId: t.id,
        }))
        const entries = [
          ...baseEntries.slice(0, insertIdx),
          ...added,
          ...baseEntries.slice(insertIdx),
        ]
        await store.executeCoreCommand({ operation: 'queue.replace', entries })
      },
    })
    return () => {
      registerExternalPlaybackDelegate(null)
    }
  }, [isCoreActive, registerExternalPlaybackDelegate, store])

  const { tracks: coreCatalogTracks, releases: coreCatalogReleases } = useMemo(() => {
    if (!isCoreActive || !activeCoreSnapshot) return { tracks: [], releases: [] }
    const allTracks = selectCatalogTracksForUi(
      state.hydratedCatalogTracks,
      activeCoreSnapshot.catalog.tracks,
    )
    return mapCoreCatalogToUi(allTracks)
  }, [isCoreActive, activeCoreSnapshot?.catalog.tracks, state.hydratedCatalogTracks])

  const {
    coreNowPlayingTrack,
    coreQueueEntries,
    coreCurrentEntryIndex,
    coreUpcomingEntries,
  } = useMemo(() => {
    if (!isCoreActive || !activeCoreSnapshot) {
      return {
        coreNowPlayingTrack: null,
        coreQueueEntries: [] as CoreQueueEntryProjection[],
        coreCurrentEntryIndex: -1,
        coreUpcomingEntries: [] as CoreQueueEntryProjection[],
      }
    }
    const trackMap = new Map(coreCatalogTracks.map((t) => [t.id, t]))
    const entries: CoreQueueEntryProjection[] = []
    for (const qe of activeCoreSnapshot.queue.entries) {
      const trk = trackMap.get(qe.trackId)
      if (trk) {
        entries.push({ entryId: qe.entryId, track: trk })
      }
    }
    const curIdx = activeCoreSnapshot.queue.currentEntryId
      ? entries.findIndex((e) => e.entryId === activeCoreSnapshot.queue.currentEntryId)
      : -1
    const nowTrack = curIdx >= 0 ? entries[curIdx].track : null
    const upcoming = curIdx >= 0 ? entries.slice(curIdx + 1) : entries
    return {
      coreNowPlayingTrack: nowTrack,
      coreQueueEntries: entries,
      coreCurrentEntryIndex: curIdx,
      coreUpcomingEntries: upcoming,
    }
  }, [isCoreActive, activeCoreSnapshot?.queue.entries, activeCoreSnapshot?.queue.currentEntryId, coreCatalogTracks])

  const coreQueueEntriesRef = useRef(coreQueueEntries)
  coreQueueEntriesRef.current = coreQueueEntries
  const coreCurrentEntryIndexRef = useRef(coreCurrentEntryIndex)
  coreCurrentEntryIndexRef.current = coreCurrentEntryIndex
  const coreCatalogReleasesRef = useRef(coreCatalogReleases)
  coreCatalogReleasesRef.current = coreCatalogReleases

  useEffect(() => {
    if (!isCoreActive) return
    if (
      shouldClearPendingPlayFromSnapshot(
        pendingPlay,
        activeCoreSnapshot?.playback.activity,
        coreNowPlayingTrack?.id ?? null,
      )
    ) {
      finishPendingPlay(pendingPlay!.requestId)
    }
  }, [
    isCoreActive,
    pendingPlay,
    activeCoreSnapshot?.playback.activity,
    coreNowPlayingTrack?.id,
    finishPendingPlay,
  ])

  const resolveCoreArtworkUrl = useCallback(
    async (rawReleaseId: string): Promise<string | null> => {
      if (!isCoreActive || !activeProfile || !artworkCacheRef.current) return null
      const cacheKey = rawReleaseId.startsWith('artist/')
        ? rawReleaseId
        : stripCoreReleasePrefix(rawReleaseId)
      return artworkCacheRef.current.getOrFetch(
        activeProfile,
        cacheKey,
        catalogRevision,
      )
    },
    [isCoreActive, activeProfile, catalogRevision],
  )

  const getCachedCoreArtworkUrl = useCallback(
    (rawReleaseId: string): string | null => {
      if (!isCoreActive || !activeProfile || !artworkCacheRef.current) return null
      const cacheKey = rawReleaseId.startsWith('artist/')
        ? rawReleaseId
        : stripCoreReleasePrefix(rawReleaseId)
      return artworkCacheRef.current.getCached(
        activeProfile.engineId,
        cacheKey,
        catalogRevision,
      )
    },
    [isCoreActive, activeProfile, catalogRevision],
  )

  const getLastKnownCoreArtworkUrl = useCallback(
    (rawReleaseId: string): string | null => {
      if (!isCoreActive || !activeProfile || !artworkCacheRef.current) return null
      const cacheKey = rawReleaseId.startsWith('artist/')
        ? rawReleaseId
        : stripCoreReleasePrefix(rawReleaseId)
      return artworkCacheRef.current.getLastKnown(
        activeProfile.engineId,
        cacheKey,
      )
    },
    [isCoreActive, activeProfile],
  )

  const invalidateCoreArtwork = useCallback((rawReleaseId?: string) => {
    artworkCacheRef.current?.invalidate(rawReleaseId)
    setArtworkVersion((v) => v + 1)
  }, [])

  const subscribeEngineEvents = useCallback(
    (listener: (event: EngineEventRecord) => void) => {
      eventListenersRef.current.add(listener)
      return () => {
        eventListenersRef.current.delete(listener)
      }
    },
    [],
  )

  const value = useMemo<EngineControllerContextValue>(() => {
    const exec = async (cmd: CoreCommandInput) => {
      await store.executeCoreCommand(cmd)
    }

    return {
      state,
      isCoreActive,
      isBootstrapping,
      retryStartupConnection: () => store.bootstrapStartupConnection(),
      cancelStartupConnection: () => {
        store.cancelStartupConnection()
        setIsBootstrapping(false)
      },
      activeCoreSnapshot,
      engineClient,
      coreCatalogTracks,
      coreCatalogReleases,
      coreNowPlayingTrack,
      coreQueueEntries,
      coreCurrentEntryIndex,
      coreUpcomingEntries,
      async probeAndStageAddress(input) {
        try {
          const { profile, health } = await probeCoreNodeAddress(
            input.baseUrl,
            {
              label: input.label,
              pairingToken: input.pairingToken,
              certFingerprint: input.certFingerprint,
              trustInsecure: input.trustInsecure,
              musicRoots: input.musicRoots,
            },
            bridgeRef.current!,
          )
          return await store.stageCandidate(profile, health)
        } catch (err) {
          const msg = err instanceof Error ? err.message : 'Unable to reach Cadence Core.'
          return { ok: false, error: msg }
        }
      },
      stageSavedProfile: (profile) => store.stageCandidate(profile),
      discoverCores: () => store.discoverOnDemand(),
      updateStagedMusicRoots: (roots) => store.updateStagedMusicRoots(roots),
      cancelStaging: () => store.cancelStaging(),
      activateStagedCore: async () => {
        await store.activateStagedCore()
      },
      switchToSavedCore: async (profile) => {
        await store.switchToSavedCore(profile)
      },
      confirmLocalToCoreSwitch: async () => {
        await store.confirmLocalToCoreSwitch()
      },
      requestSwitchToLocal: async () => {
        await store.requestSwitchToLocal()
      },
      confirmLeaveCore: async (disposition) => {
        await store.confirmLeaveCore(disposition)
      },
      dismissSwitchPrompt: () => store.dismissSwitchPrompt(),
      reconnectCore: async () => {
        await store.reconnect()
      },
      removeSavedCore: (engineId, libraryId) => store.removeSavedCore(engineId, libraryId),
      corePlayTrack: async (trackId, queueTrackIds) => {
        await commitCoreQueueAndPlayRef.current(trackId, queueTrackIds, false)
      },
      coreTogglePlayPause: async () => {
        const snap = store.getState().view.snapshot
        if (!snap) return
        if (snap.playback.activity === 'playing') {
          await exec({ operation: 'playback.control', action: 'pause' })
        } else if (snap.playback.activity === 'paused') {
          await exec({ operation: 'playback.control', action: 'resume' })
        } else if (snap.queue.currentEntryId) {
          const entry = snap.queue.entries.find((e) => e.entryId === snap.queue.currentEntryId)
          if (entry) {
            await commitCoreQueueAndPlayRef.current(entry.trackId, undefined, false)
          }
        } else if (snap.catalog.tracks[0]) {
          await commitCoreQueueAndPlayRef.current(snap.catalog.tracks[0].id, undefined, false)
        }
      },
      coreStop: (options) => exec({
        operation: 'playback.control',
        action: 'stop',
        ...(options?.immediateIdle ? { immediateIdle: true } : {}),
      }),
      coreNextTrack: async () => {
        const entries = coreQueueEntriesRef.current
        const curIdx = coreCurrentEntryIndexRef.current
        const nextEntry = curIdx >= 0 && curIdx + 1 < entries.length ? entries[curIdx + 1] : null
        if (!nextEntry) {
          await exec({ operation: 'queue.control', action: 'next' })
          return
        }
        const release = nextEntry.track.releaseId
          ? coreCatalogReleasesRef.current.find((r) => r.id === nextEntry.track.releaseId) ?? null
          : null
        const reqId = beginPendingPlay({
          track: nextEntry.track,
          release,
          releaseId: release?.id ?? nextEntry.track.releaseId ?? null,
          queueEntryId: nextEntry.entryId,
        })
        if (reqId === null) return
        try {
          await exec({ operation: 'queue.control', action: 'next' })
        } finally {
          finishPendingPlay(reqId)
        }
      },
      corePrevTrack: async () => {
        const entries = coreQueueEntriesRef.current
        const curIdx = coreCurrentEntryIndexRef.current
        const prevEntry = curIdx > 0 ? entries[curIdx - 1] : null
        if (!prevEntry) {
          await exec({ operation: 'queue.control', action: 'previous' })
          return
        }
        const release = prevEntry.track.releaseId
          ? coreCatalogReleasesRef.current.find((r) => r.id === prevEntry.track.releaseId) ?? null
          : null
        const reqId = beginPendingPlay({
          track: prevEntry.track,
          release,
          releaseId: release?.id ?? prevEntry.track.releaseId ?? null,
          queueEntryId: prevEntry.entryId,
        })
        if (reqId === null) return
        try {
          await exec({ operation: 'queue.control', action: 'previous' })
        } finally {
          finishPendingPlay(reqId)
        }
      },
      coreSeek: (positionSeconds) =>
        exec({ operation: 'playback.control', action: 'seek', positionSeconds }),
      coreJumpToEntry: async (entryId) => {
        const entry = coreQueueEntriesRef.current.find((e) => e.entryId === entryId)
        if (!entry) {
          await exec({ operation: 'queue.control', action: 'jump', entryId })
          return
        }
        const release = entry.track.releaseId
          ? coreCatalogReleasesRef.current.find((r) => r.id === entry.track.releaseId) ?? null
          : null
        const reqId = beginPendingPlay({
          track: entry.track,
          release,
          releaseId: release?.id ?? entry.track.releaseId ?? null,
          queueEntryId: entry.entryId,
        })
        if (reqId === null) return
        try {
          await exec({ operation: 'queue.control', action: 'jump', entryId })
        } finally {
          finishPendingPlay(reqId)
        }
      },
      coreRemoveQueueEntry: async (entryId) => {
        const snap = store.getState().view.snapshot
        if (!snap) return
        const entries = snap.queue.entries.filter((e) => e.entryId !== entryId)
        await exec({ operation: 'queue.replace', entries })
      },
      coreClearUpcomingQueue: async () => {
        const snap = store.getState().view.snapshot
        if (!snap) return
        const curIdx = snap.queue.currentEntryId
          ? snap.queue.entries.findIndex((e) => e.entryId === snap.queue.currentEntryId)
          : -1
        const kept = curIdx >= 0 ? snap.queue.entries.slice(0, curIdx + 1) : []
        await exec({ operation: 'queue.replace', entries: kept })
      },
      coreReorderQueueEntry: async (fromIndex, toIndex) => {
        const snap = store.getState().view.snapshot
        if (!snap) return
        const entries = [...snap.queue.entries]
        if (
          fromIndex < 0 ||
          fromIndex >= entries.length ||
          toIndex < 0 ||
          toIndex >= entries.length ||
          fromIndex === toIndex
        ) {
          return
        }
        const [moved] = entries.splice(fromIndex, 1)
        entries.splice(toIndex, 0, moved)
        await exec({ operation: 'queue.replace', entries })
      },
      coreSetModes: (repeat, shuffle) =>
        exec({ operation: 'queue.control', action: 'modes', repeat, shuffle }),
      coreRefreshSnapshot: () => store.refreshSnapshot(),
      coreRefreshCatalog: async () => {
        await store.refreshCatalog()
      },
      resolveCoreArtworkUrl,
      getCachedCoreArtworkUrl,
      getLastKnownCoreArtworkUrl,
      invalidateCoreArtwork,
      artworkVersion,
      artworkMemoryCapacity,
      setArtworkMemoryCapacity,
      artistPortraits,
      subscribeEngineEvents,
      selectLocalEndpointWithCoreGuard: async (endpoint) => {
        const intercepted = store.requestRs130TakeoverIfControlledByCore(endpoint, () =>
          selectEndpoint(endpoint),
        )
        if (!intercepted) {
          await selectEndpoint(endpoint)
        }
      },
      confirmRs130Takeover: () => store.confirmRs130Takeover(),
    }
  }, [
    state,
    isCoreActive,
    isBootstrapping,
    activeCoreSnapshot,
    engineClient,
    coreCatalogTracks,
    coreCatalogReleases,
    coreNowPlayingTrack,
    coreQueueEntries,
    coreCurrentEntryIndex,
    coreUpcomingEntries,
    store,
    selectEndpoint,
    resolveCoreArtworkUrl,
    getCachedCoreArtworkUrl,
    getLastKnownCoreArtworkUrl,
    invalidateCoreArtwork,
    artworkVersion,
    artworkMemoryCapacity,
    setArtworkMemoryCapacity,
    artistPortraits,
    subscribeEngineEvents,
    beginPendingPlay,
    finishPendingPlay,
  ])

  return <EngineControllerContext.Provider value={value}>{children}</EngineControllerContext.Provider>
}

export function useEngineController(): EngineControllerContextValue {
  const ctx = useContext(EngineControllerContext)
  if (!ctx) {
    throw new Error('useEngineController must be used inside EngineControllerProvider')
  }
  return ctx
}

export function useOptionalEngineController(): EngineControllerContextValue | null {
  return useContext(EngineControllerContext)
}

export function useEffectiveQueueControl() {
  const local = useAudioPlayer()
  const engine = useOptionalEngineController()
  const isCoreActive = Boolean(engine?.isCoreActive)
  const coreSnap = isCoreActive ? engine?.activeCoreSnapshot ?? null : null

  return useMemo(() => {
    if (!isCoreActive || !engine) {
      return {
        ...local,
        isCoreActive: false,
        coreConnected: true,
        corePositionSeconds: null as number | null,
        pendingPlay: local.pendingPlay as PendingPlayTarget | null,
        isLoadingTrack: local.isLoadingTrack,
        playUpcomingAtIndex: (upcomingIdx: number) => {
          const target = local.upcomingTracks[upcomingIdx]
          if (target) {
            local.playTrack(target, local.queue)
          }
        },
      }
    }

    const nowTrack = local.pendingPlay?.track ?? engine.coreNowPlayingTrack
    const nowRelease =
      local.pendingPlay?.release ??
      (nowTrack?.releaseId
        ? engine.coreCatalogReleases.find((r) => r.id === nowTrack.releaseId) ?? null
        : null)
    const upcomingTracks = engine.coreUpcomingEntries.map((e) => e.track)
    const queueTracks = engine.coreQueueEntries.map((e) => e.track)
    const repeatMode = coreSnap?.queue.repeat ?? 'off'
    const isShuffle = Boolean(coreSnap?.queue.shuffle)
    const curIndex = engine.coreCurrentEntryIndex >= 0 ? engine.coreCurrentEntryIndex : 0
    const isCoreBackendLoading = coreSnap?.playback.activity === 'loading'

    return {
      ...local,
      isCoreActive: true,
      coreConnected: Boolean(engine.state.view.session.connected),
      currentTrack: nowTrack,
      currentRelease: nowRelease,
      queue: queueTracks,
      queueIndex: curIndex,
      upcomingTracks,
      isPlaying: coreSnap?.playback.activity === 'playing',
      isPaused: coreSnap?.playback.activity === 'paused',
      pendingPlay: local.pendingPlay as PendingPlayTarget | null,
      isLoadingTrack: local.isLoadingTrack || isCoreBackendLoading,
      isShuffle,
      repeatMode,
      corePositionSeconds: coreSnap?.playback.positionSeconds ?? 0,
      togglePlayPause: () => {
        void engine.coreTogglePlayPause()
      },
      toggleShuffle: () => {
        void engine.coreSetModes(repeatMode, !isShuffle)
      },
      seek: (seconds: number) => {
        void engine.coreSeek(seconds)
      },
      clearQueue: () => {
        void engine.coreClearUpcomingQueue()
      },
      removeFromQueue: (upcomingIdx: number) => {
        const entry = engine.coreUpcomingEntries[upcomingIdx]
        if (entry) {
          void engine.coreRemoveQueueEntry(entry.entryId)
        }
      },
      reorderQueue: (fromUpcomingIdx: number, toUpcomingIdx: number) => {
        const offset = engine.coreCurrentEntryIndex >= 0 ? engine.coreCurrentEntryIndex + 1 : 0
        void engine.coreReorderQueueEntry(offset + fromUpcomingIdx, offset + toUpcomingIdx)
      },
      playUpcomingAtIndex: (upcomingIdx: number) => {
        const entry = engine.coreUpcomingEntries[upcomingIdx]
        if (entry) {
          void engine.coreJumpToEntry(entry.entryId)
        }
      },
    }
  }, [isCoreActive, engine, coreSnap, local])
}

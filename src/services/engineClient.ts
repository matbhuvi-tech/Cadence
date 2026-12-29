import {
  CORE_MAX_PAGE_TRACKS,
  CORE_PROTOCOL_VERSION_V2,
  CoreServiceError,
  parseCoreV2CatalogPage,
  parseCoreV2Descriptor,
  rejectForbiddenKeys,
  type AddEngineSmbShareInput,
  type CoreCatalogTrack,
  type CoreDescriptor,
  type CoreErrorCode,
  type EngineArtistPortraitSummary,
  type EngineCurateDraftSummary,
  type EngineEnrichmentAlbumDetail,
  type EngineEnrichmentAlbumSummary,
  type EnrichmentRestorePreview,
  type EnrichmentReviewPage,
  type EngineEnrichmentStatus,
  type EngineEventRecord,
  type EngineFolderRecord,
  type EngineFsBrowseResult,
  type EngineNetworkShareRecord,
  type EnginePlaylistDetail,
  type EnginePlaylistSummary,
  type EngineScanStatus,
  type EngineSmbSupportStatus,
  type EnrichmentAlbumAction,
  type EnrichmentControlAction,
  type EnrichmentSupportAudit,
  type UserTrackOverlayEdit,
} from '../core/coreProtocol'
import type {
  RemoteCurateApprovalReceipt,
  RemoteCurateDraftState,
  RemoteCurateDryRunReport,
  RemoteCurateFieldChange,
  RemoteCurateTransport,
} from '../core/remoteCurate'
import type { CaptureMode, DebugLogState } from '../core/diagnostics'
import { parseDeliverySnapshot, type DeliverySnapshot } from '../core/upnpDelivery'
import type { DeliveryCaptureOptions } from './upnpDeliveryCapture'
import type { ArtworkChangePage, DesktopArtworkLookup } from './artworkChangeSync'

export interface EngineRpcTarget {
  baseUrl: string
  pairingToken?: string
  certFingerprint?: string
  trustInsecure?: boolean
}

export interface EngineClientProfile extends EngineRpcTarget {
  engineId: string
  libraryId: string
  label: string
}

export type EnginePostFn = (target: EngineRpcTarget, body: Record<string, unknown>) => Promise<unknown>

export interface EngineArtworkFetchResult {
  status: number
  etag: string | null
  contentType: string
  base64: string | null
  bytes?: Uint8Array
}

export interface RendererPacingValues {
  initialOverfeedMultiplier: number
  maxOverfeedMultiplier: number
  lockCruiseOnFillOrBackoff: boolean
  retransOnlyBackoff: boolean
  relativeWndDipPct: number | null
  initialLeadTargetMs: number
  initialFillLeadMs: number
}

export interface RendererPacingSettings {
  rendererId: string
  savedConfig: RendererPacingValues
  wiredRecommendation: RendererPacingValues
  wifiRecommendation: RendererPacingValues
}

export type EngineArtworkFetchFn = (
  target: EngineRpcTarget,
  releaseId: string,
  ifNoneMatch?: string,
) => Promise<EngineArtworkFetchResult>

export type EnrichmentStep = Partial<Record<'due'|'busy'|'waiting'|'passed'|'empty'|'error'|'blocked', number>>
export type FieldWindow='1h'|'8h'|'24h'|'all'
export type FieldCounts=Record<string,Record<string,number>>
export interface EnrichmentFlow {
  fields?: { since:number; routes?:boolean } & Partial<Record<FieldWindow, Partial<Record<'quick'|'deep',FieldCounts>>>>
  breakdown?: Record<string,number>
  steps?: Partial<Record<'quick'|'deep', Record<string, EnrichmentStep>>>
  evaluation?: { active: number; due: number; batch: number; musicbrainzOnly: number; other: number }
  evidenceAlbums?: number
  waits?: Array<{ provider: string; albums: number; reason: string; due: number; next: number | null }>
  blocked?: number
  retryDue: number
  albums: { pending: number; completed: number; review: number }
  geminiUsage?: { replies: number; priced: number; estimatedTokenUsd: number | null; applied: number; usdPerField: number | null; searchMode: string }
  batch: { queued: number; running: number; ready: number; failed?: number }
  jobs: Array<{ kind: 'deep' | 'quick' | 'research' | 'legacy'; provider: string; phase: 'leased' | 'due' | 'delayed' | 'evidence'; count: number }>
}

export interface EngineClient {
  readonly profile: EngineClientProfile
  getUpnpDelivery(options?: DeliveryCaptureOptions): Promise<DeliverySnapshot>
  setUpnpPacer(enabled: boolean): Promise<boolean>
  getRendererPacing(rendererId: string): Promise<RendererPacingSettings>
  saveRendererPacing(rendererId: string, config: RendererPacingValues): Promise<{ applyStatus: 'restart_required' }>
  hello(): Promise<CoreDescriptor>
  fetchEnrichedCatalog(): Promise<{ revision: number; tracks: CoreCatalogTrack[] }>
  fsBrowse(path?: string): Promise<EngineFsBrowseResult>
  listFolders(): Promise<EngineFolderRecord[]>
  addFolder(input: {
    path: string
    displayName?: string
    scanMode?: 'auto_idle' | 'manual' | 'startup'
  }): Promise<{ id: string }>
  updateFolder(input: {
    folderId: string
    scanMode: 'auto_idle' | 'manual' | 'startup'
  }): Promise<{ id: string; scanMode: string }>
  removeFolder(folderId: string): Promise<void>
  scanFolders(input?: { folderId?: string; forceFull?: boolean }): Promise<EngineScanStatus>
  getScanStatus(): Promise<EngineScanStatus>
  getSmbStatus(): Promise<EngineSmbSupportStatus>
  listSmbShares(): Promise<EngineNetworkShareRecord[]>
  addSmbShare(input: AddEngineSmbShareInput): Promise<EngineNetworkShareRecord>
  removeSmbShare(shareId: string): Promise<void>
  listPlaylists(): Promise<EnginePlaylistSummary[]>
  getPlaylist(playlistId: string): Promise<EnginePlaylistDetail>
  createPlaylist(title: string, description?: string): Promise<EnginePlaylistDetail>
  updatePlaylist(playlistId: string, title: string, description?: string): Promise<EnginePlaylistDetail>
  deletePlaylist(playlistId: string): Promise<void>
  setPlaylistTracks(playlistId: string, trackIds: string[]): Promise<EnginePlaylistDetail>
  listSplitReleases(): Promise<string[]>
  toggleSplitRelease(releaseId: string): Promise<{ split: boolean }>
  listCurateDrafts(): Promise<EngineCurateDraftSummary[]>
  saveCurateDraft(draft: {
    draftId: string
    trackId: string
    expectedRevision: number | null
    changes: RemoteCurateFieldChange[]
    updatedBy: string
  }): Promise<RemoteCurateDraftState>
  dryRunCurateDraft(draftId: string): Promise<RemoteCurateDryRunReport>
  approveCurateDraft(
    draftId: string,
    approvalHash: string,
    commandId: string,
  ): Promise<RemoteCurateApprovalReceipt>
  getCurateJobStatus(jobId: string): Promise<{
    jobId: string
    draftId: string
    status: string
    errorMessage?: string | null
  }>
  getEnrichmentFlow?(): Promise<EnrichmentFlow | null>
  getEnrichmentStatus(): Promise<EngineEnrichmentStatus>
  getEnrichmentAudit(): Promise<EnrichmentSupportAudit>
  controlEnrichment(input: {
    action: EnrichmentControlAction
    enabled?: boolean
    folderId?: string
    releaseId?: string
    route?: string
    onlyMissing?: boolean
    onlyDuplicates?: boolean
    acoustidApiKey?: string
  }): Promise<EngineEnrichmentStatus>
  listEnrichmentReview(input: { offset: number; limit: number; snapshotId?: string }): Promise<EnrichmentReviewPage>
  listEnrichmentAlbums(input?: {
    status?: string
    folderId?: string
    limit?: number
    offset?: number
  }): Promise<EngineEnrichmentAlbumSummary[]>
  listEnrichmentArtists(): Promise<EngineArtistPortraitSummary[]>
  getEnrichmentAlbumDetail(releaseId: string): Promise<EngineEnrichmentAlbumDetail>
  saveEnrichmentDecisions(input: {
    releaseId: string
    expectedRevision: string
    sourceSignature: string
    idempotencyKey: string
    changes: import('../core/coreProtocol').EnrichmentDecisionChange[]
  }): Promise<EngineEnrichmentAlbumDetail>
  undoEnrichmentDecision(input: {
    releaseId: string
    expectedRevision: string
    decisionId?: string
  }): Promise<EngineEnrichmentAlbumDetail>
  previewEnrichmentRestore(input: {
    releaseId: string
    scope: 'album' | 'field'
    field?: string
    trackId?: string
  }): Promise<EnrichmentRestorePreview>
  applyEnrichmentAlbumAction(input: {
    releaseId: string
    action: EnrichmentAlbumAction
    fields?: Record<string, string | number | null>
    tracks?: UserTrackOverlayEdit[]
    coverArtUrl?: string
  }): Promise<EngineEnrichmentAlbumDetail>
  fetchEvents(): Promise<EngineEventRecord[]>
  fetchArtworkChanges(input: { databaseId: string | null; after: number; limit: number }): Promise<ArtworkChangePage>
  getDiagnosticsStatus(): Promise<DebugLogState>
  controlDiagnostics(input: {
    action: 'set_mode' | 'flush_if_idle' | 'clear_logs'
    mode?: CaptureMode
  }): Promise<DebugLogState>
  getDiagnosticsSnapshot(opts?: {
    includeEnrichmentAudit?: boolean
    includeDoctor?: boolean
    includeCrashLogs?: boolean
  }): Promise<Record<string, unknown>>
  getEnrichmentForensics(input: {
    albumQuery?: string
    genreQuery?: string
    releaseId?: string
    limit?: number
  }): Promise<Record<string, unknown>>
  readonly curateTransport: RemoteCurateTransport
}

const KNOWN_ERROR_CODES = new Set<string>([
  'untrusted_peer',
  'incompatible_protocol',
  'unsupported_capability',
  'not_ready',
  'renderer_not_selected',
  'takeover_required',
  'track_file_missing',
  'storage_unreachable',
  'insufficient_memory',
  'invalid_payload',
  'identity_mismatch',
  'unauthorized',
  'stale_revision',
  'unavailable',
  'deferred_until_idle',
  'unauthorized_path',
  'not_found',
  'read_only_root',
  'external_file_changed',
  'duplicate_approval',
  'root_leased',
  'transport_busy',
  'enrichment_seed_failed',
])

export function stripCoreReleasePrefix(releaseId: string): string {
  return releaseId.startsWith('core_rel_') ? releaseId.slice('core_rel_'.length) : releaseId
}

function unwrapV2Envelope<T>(raw: unknown): T {
  if (!raw || typeof raw !== 'object' || Array.isArray(raw)) {
    throw new CoreServiceError('invalid_payload')
  }
  const obj = raw as { ok?: unknown; data?: unknown; error?: { code?: unknown; message?: unknown } }
  if (obj.ok === true) {
    rejectForbiddenKeys(obj.data)
    return obj.data as T
  }
  const code = typeof obj.error?.code === 'string' && KNOWN_ERROR_CODES.has(obj.error.code)
    ? (obj.error.code as CoreErrorCode)
    : 'invalid_payload'
  const err = new CoreServiceError(code)
  if (typeof obj.error?.message === 'string' && obj.error.message.trim()) {
    err.message = obj.error.message
  }
  throw err
}

export function createEngineClient(
  profile: EngineClientProfile,
  postRequest: EnginePostFn,
): EngineClient {
  const target: EngineRpcTarget = {
    baseUrl: profile.baseUrl,
    pairingToken: profile.pairingToken,
    certFingerprint: profile.certFingerprint,
    trustInsecure: profile.trustInsecure,
  }

  async function call<T>(operation: string, payload: Record<string, unknown> = {}): Promise<T> {
    const raw = await postRequest(target, {
      protocolVersion: CORE_PROTOCOL_VERSION_V2,
      engineId: profile.engineId,
      libraryId: profile.libraryId,
      operation,
      ...payload,
    })
    return unwrapV2Envelope<T>(raw)
  }

  const curateTransport: RemoteCurateTransport = {
    async request(operation, payload) {
      const raw = await postRequest(target, {
        protocolVersion: CORE_PROTOCOL_VERSION_V2,
        engineId: profile.engineId,
        libraryId: profile.libraryId,
        operation,
        ...payload,
      })
      if (!raw || typeof raw !== 'object' || Array.isArray(raw)) {
        return { ok: false, error: { code: 'invalid_payload' } }
      }
      return raw as { ok: boolean; data?: unknown; error?: { code?: string } }
    },
  }

  return {
    profile,
    fetchArtworkChanges: (input) => call<ArtworkChangePage>('artwork.changes', input),
    getUpnpDelivery: async (options = {}) => parseDeliverySnapshot(await call<unknown>('player.upnp_delivery', { ...options })),
    setUpnpPacer: async (enabled) => {
      const data = await call<{ pacerEnabled: unknown }>('player.upnp_pacer', { enabled })
      if (typeof data?.pacerEnabled !== 'boolean') throw new CoreServiceError('invalid_payload')
      return data.pacerEnabled
    },
    async getRendererPacing(rendererId) {
      const data = await call<RendererPacingSettings>('renderer.pacing.get', { rendererId })
      if (!data || typeof data.rendererId !== 'string' || !data.savedConfig || !data.wiredRecommendation || !data.wifiRecommendation) {
        throw new CoreServiceError('invalid_payload')
      }
      return data
    },
    async saveRendererPacing(rendererId, config) {
      const data = await call<{ applyStatus: unknown }>('renderer.pacing.save', { rendererId, config })
      if (data?.applyStatus !== 'restart_required') throw new CoreServiceError('invalid_payload')
      return { applyStatus: 'restart_required' }
    },

    async hello() {
      const data = await call<unknown>('core.hello')
      return parseCoreV2Descriptor(data, {
        kind: 'core',
        engineId: profile.engineId,
        libraryId: profile.libraryId,
        label: profile.label,
      })
    },

    async fetchEnrichedCatalog() {
      const merged: CoreCatalogTrack[] = []
      const seen = new Set<string>()
      let cursor: string | null = null
      let revision = 0
      for (let pageIndex = 0; pageIndex < 150; pageIndex++) {
        const rawPage = await call<unknown>('catalog.page', {
          cursor,
          limit: CORE_MAX_PAGE_TRACKS,
        })
        const page = parseCoreV2CatalogPage(rawPage)
        revision = page.revision
        for (const trk of page.tracks) {
          if (!seen.has(trk.id)) {
            seen.add(trk.id)
            merged.push(trk)
          }
        }
        if (!page.nextCursor || page.nextCursor === cursor) {
          break
        }
        cursor = page.nextCursor
      }
      return { revision, tracks: merged }
    },

    fsBrowse: (path) => call<EngineFsBrowseResult>('fs.browse', path ? { path } : {}),

    listFolders: async () => {
      const res = await call<{ folders: EngineFolderRecord[] }>('folders.list')
      return res.folders ?? []
    },

    addFolder: (input) =>
      call<{ id: string }>('folders.add', {
        path: input.path,
        ...(input.displayName ? { displayName: input.displayName } : {}),
        scanMode: input.scanMode ?? 'auto_idle',
      }),

    updateFolder: (input) =>
      call<{ id: string; scanMode: string }>('folders.update', {
        folderId: input.folderId,
        scanMode: input.scanMode,
      }),

    removeFolder: async (folderId) => {
      await call<{ removed: boolean }>('folders.remove', { folderId })
    },

    scanFolders: (input) =>
      call<EngineScanStatus>('folders.scan', {
        ...(input?.folderId ? { folderId: input.folderId } : {}),
        forceFull: Boolean(input?.forceFull),
      }),

    getScanStatus: () => call<EngineScanStatus>('folders.scan.status'),

    getSmbStatus: () => call<EngineSmbSupportStatus>('shares.status'),

    listSmbShares: async () => {
      const res = await call<{ shares: EngineNetworkShareRecord[] }>('shares.list')
      return res.shares ?? []
    },

    addSmbShare: async (input) => {
      const res = await call<{ share: EngineNetworkShareRecord }>('shares.add', {
        server: input.server,
        share: input.share,
        ...(input.username ? { username: input.username } : {}),
        ...(input.password ? { password: input.password } : {}),
        ...(input.smbVersion && input.smbVersion !== 'auto'
          ? { smbVersion: input.smbVersion }
          : {}),
        readOnly: input.readOnly ?? true,
        ...(input.displayName ? { displayName: input.displayName } : {}),
      })
      return res.share
    },

    removeSmbShare: async (shareId) => {
      await call<{ removed: boolean }>('shares.remove', { shareId })
    },

    listPlaylists: async () => {
      const res = await call<{ playlists: EnginePlaylistSummary[] }>('playlists.list')
      return res.playlists ?? []
    },

    getPlaylist: (playlistId) => call<EnginePlaylistDetail>('playlists.get', { playlistId }),

    createPlaylist: (title, description) =>
      call<EnginePlaylistDetail>('playlists.create', {
        title,
        ...(description ? { description } : {}),
      }),

    updatePlaylist: (playlistId, title, description) =>
      call<EnginePlaylistDetail>('playlists.update', {
        playlistId,
        title,
        description: description ?? null,
      }),

    deletePlaylist: async (playlistId) => {
      await call<{ deleted: boolean }>('playlists.delete', { playlistId })
    },

    setPlaylistTracks: (playlistId, trackIds) =>
      call<EnginePlaylistDetail>('playlists.setTracks', { playlistId, trackIds }),

    listSplitReleases: async () => {
      const res = await call<{ releaseIds: string[] }>('releases.split.list')
      return res.releaseIds ?? []
    },

    toggleSplitRelease: (releaseId) =>
      call<{ split: boolean }>('releases.split.toggle', {
        releaseId: stripCoreReleasePrefix(releaseId),
      }),

    listCurateDrafts: async () => {
      const res = await call<{ drafts: EngineCurateDraftSummary[] }>('curate.draft.list')
      return res.drafts ?? []
    },

    saveCurateDraft: (draft) =>
      call<RemoteCurateDraftState>('curate.draft.save', { draft }),

    dryRunCurateDraft: (draftId) =>
      call<RemoteCurateDryRunReport>('curate.dry_run', { draftId }),

    approveCurateDraft: (draftId, approvalHash, commandId) =>
      call<RemoteCurateApprovalReceipt>('curate.approve', {
        draftId,
        approvalHash,
        commandId,
      }),

    getCurateJobStatus: (jobId) =>
      call<{
        jobId: string
        draftId: string
        status: string
        errorMessage?: string | null
      }>('curate.job.status', { jobId }),

    getEnrichmentFlow: () => call<EnrichmentFlow | null>('enrichment.flow'),
    getEnrichmentStatus: () => call<EngineEnrichmentStatus>('enrichment.status'),

    getEnrichmentAudit: () => call<EnrichmentSupportAudit>('enrichment.audit'),

    controlEnrichment: (input) =>
      call<EngineEnrichmentStatus>('enrichment.control', {
        action: input.action,
        ...(input.enabled !== undefined ? { enabled: input.enabled } : {}),
        ...(input.folderId ? { folderId: input.folderId } : {}),
        ...(input.releaseId ? { releaseId: stripCoreReleasePrefix(input.releaseId) } : {}),
        ...(input.route !== undefined ? { route: input.route } : {}),
        ...(input.onlyMissing !== undefined ? { onlyMissing: input.onlyMissing } : {}),
        ...(input.onlyDuplicates !== undefined ? { onlyDuplicates: input.onlyDuplicates } : {}),
        ...(input.acoustidApiKey !== undefined ? { acoustidApiKey: input.acoustidApiKey } : {}),
      }),

    listEnrichmentReview: ({ offset, limit, snapshotId }) =>
      call<EnrichmentReviewPage>('enrichment.review.list', {
        offset, limit, ...(snapshotId ? { snapshotId } : {}),
      }),

    listEnrichmentAlbums: async (input) => {
      const res = await call<{ albums: EngineEnrichmentAlbumSummary[] }>('enrichment.albums.list', {
        ...(input?.status ? { status: input.status } : {}),
        ...(input?.folderId ? { folderId: input.folderId } : {}),
        ...(input?.limit !== undefined ? { limit: input.limit } : {}),
        ...(input?.offset !== undefined ? { offset: input.offset } : {}),
      })
      return res.albums ?? []
    },

    listEnrichmentArtists: async () => {
      const res = await call<{ artists: EngineArtistPortraitSummary[] }>('enrichment.artists.list')
      return res.artists ?? []
    },

    getEnrichmentAlbumDetail: (releaseId) =>
      call<EngineEnrichmentAlbumDetail>('enrichment.album.detail', {
        releaseId: stripCoreReleasePrefix(releaseId),
      }),

    saveEnrichmentDecisions: (input) =>
      call<EngineEnrichmentAlbumDetail>('enrichment.decisions.save', {
        ...input,
        releaseId: stripCoreReleasePrefix(input.releaseId),
      }),

    undoEnrichmentDecision: (input) =>
      call<EngineEnrichmentAlbumDetail>('enrichment.decisions.undo', {
        ...input,
        releaseId: stripCoreReleasePrefix(input.releaseId),
      }),

    previewEnrichmentRestore: (input) =>
      call<EnrichmentRestorePreview>('enrichment.restore.preview', {
        ...input,
        releaseId: stripCoreReleasePrefix(input.releaseId),
      }),

    applyEnrichmentAlbumAction: (input) =>
      call<EngineEnrichmentAlbumDetail>('enrichment.album.action', {
        releaseId: stripCoreReleasePrefix(input.releaseId),
        action: input.action,
        ...(input.fields ? { fields: input.fields } : {}),
        ...(input.tracks ? { tracks: input.tracks } : {}),
        ...(input.coverArtUrl ? { coverArtUrl: input.coverArtUrl } : {}),
      }),

    fetchEvents: async () => {
      const res = await call<{ events: EngineEventRecord[] }>('engine.events')
      return res.events ?? []
    },

    getDiagnosticsStatus: () => call<DebugLogState>('diagnostics.status'),

    controlDiagnostics: (input) =>
      call<DebugLogState>('diagnostics.control', {
        action: input.action,
        ...(input.mode ? { mode: input.mode } : {}),
      }),

    getDiagnosticsSnapshot: (opts) =>
      call<Record<string, unknown>>('diagnostics.snapshot', opts ? { ...opts } : undefined),

    getEnrichmentForensics: (input) =>
      call<Record<string, unknown>>('diagnostics.enrichment.forensics', {
        ...(input.albumQuery ? { albumQuery: input.albumQuery } : {}),
        ...(input.genreQuery ? { genreQuery: input.genreQuery } : {}),
        ...(input.releaseId ? { releaseId: input.releaseId } : {}),
        ...(input.limit ? { limit: input.limit } : {}),
      }),

    curateTransport,
  }
}

export const DEFAULT_ARTWORK_MEMORY_ENTRIES = 1024
export const MIN_ARTWORK_MEMORY_ENTRIES = 128
export const MAX_ARTWORK_MEMORY_ENTRIES = 4096
export const ARTWORK_MEMORY_ENTRIES_STORAGE_KEY = 'cadence:artwork_memory_cache_entries'

export function clampArtworkMemoryEntries(value: number): number {
  if (!Number.isFinite(value)) return DEFAULT_ARTWORK_MEMORY_ENTRIES
  return Math.min(MAX_ARTWORK_MEMORY_ENTRIES, Math.max(MIN_ARTWORK_MEMORY_ENTRIES, Math.round(value)))
}

export function readStoredArtworkMemoryEntries(): number {
  try {
    if (typeof window !== 'undefined' && window.localStorage) {
      const raw = window.localStorage.getItem(ARTWORK_MEMORY_ENTRIES_STORAGE_KEY)
      if (raw !== null) {
        const parsed = Number(raw)
        if (Number.isFinite(parsed)) return clampArtworkMemoryEntries(parsed)
      }
    }
  } catch {
    // ignore storage access issues
  }
  return DEFAULT_ARTWORK_MEMORY_ENTRIES
}

export function writeStoredArtworkMemoryEntries(entries: number): number {
  const clamped = clampArtworkMemoryEntries(entries)
  try {
    if (typeof window !== 'undefined' && window.localStorage) {
      window.localStorage.setItem(ARTWORK_MEMORY_ENTRIES_STORAGE_KEY, String(clamped))
    }
  } catch {
    // ignore storage access issues
  }
  return clamped
}

export interface PersistentArtworkStoreAdapter {
  get(engineId: string, item: string): Promise<DesktopArtworkLookup | null>
  put(
    engineId: string,
    item: string,
    base64: string,
    contentType: string,
    etag: string | null,
    expectedGeneration: number,
  ): Promise<boolean>
  markFresh(
    engineId: string,
    item: string,
    etag: string,
    expectedGeneration: number,
  ): Promise<boolean>
}

export interface EngineArtworkCache {
  getOrFetch(
    profile: EngineClientProfile,
    rawReleaseId: string,
    revision: number,
  ): Promise<string | null>
  getCached(engineId: string, rawReleaseId: string, revision: number): string | null
  getLastKnown(engineId: string, rawReleaseId: string): string | null
  isStale(engineId: string, rawReleaseId: string, revision: number): boolean
  markStale(engineId: string, items?: string[]): void
  setMaxEntries(maxEntries: number): void
  getMaxEntries(): number
  invalidate(releaseId?: string): void
  clear(): void
}

function base64ToUint8Array(base64: string): Uint8Array {
  const binary = atob(base64)
  const out = new Uint8Array(binary.length)
  for (let i = 0; i < binary.length; i++) {
    out[i] = binary.charCodeAt(i)
  }
  return out
}

function uint8ArrayToBase64(bytes: Uint8Array): string {
  let binary = ''
  const chunkSize = 0x8000
  for (let i = 0; i < bytes.length; i += chunkSize) {
    binary += String.fromCharCode(...bytes.subarray(i, i + chunkSize))
  }
  return btoa(binary)
}

export function createBrowserArtworkFetch(): EngineArtworkFetchFn {
  return async (target, releaseId, ifNoneMatch) => {
    const cleanBase = target.baseUrl.replace(/\/+$/, '')
    const headers: Record<string, string> = {}
    if (target.pairingToken) {
      headers['x-cadence-token'] = target.pairingToken
    }
    if (ifNoneMatch) {
      headers['If-None-Match'] = ifNoneMatch
    }
    const artworkPath = releaseId.startsWith('artist/')
      ? `/v1/artwork/artist/${encodeURIComponent(releaseId.slice('artist/'.length))}`
      : `/v1/artwork/${encodeURIComponent(releaseId)}`
    const res = await fetch(`${cleanBase}${artworkPath}`, {
      method: 'GET',
      headers,
      redirect: 'error',
    })
    const etag = res.headers.get('etag')
    const contentType = res.headers.get('content-type') || 'image/jpeg'
    if (res.status === 304 || res.status === 404 || res.status === 503) {
      return { status: res.status, etag, contentType, base64: null }
    }
    if (!res.ok) {
      throw new CoreServiceError(res.status === 401 || res.status === 403 ? 'unauthorized' : 'unavailable')
    }
    const buf = new Uint8Array(await res.arrayBuffer())
    return { status: res.status, etag, contentType, base64: null, bytes: buf }
  }
}

export function createEngineArtworkCache(options: {
  fetchArtwork: EngineArtworkFetchFn
  maxEntries?: number
  maxConcurrent?: number
  getMaxConcurrent?: () => number
  isFullyIdle?: () => boolean
  persistentStore?: PersistentArtworkStoreAdapter
  maxDiskReadConcurrent?: number
  onArtworkUpdated?: (engineId: string, item: string) => void
}): EngineArtworkCache {
  let maxEntries = clampArtworkMemoryEntries(options.maxEntries ?? DEFAULT_ARTWORK_MEMORY_ENTRIES)
  if (options.maxEntries !== undefined && options.maxEntries > 0 && options.maxEntries < MIN_ARTWORK_MEMORY_ENTRIES) {
    // Preserve small explicit bounds used by unit tests (e.g. maxEntries: 2).
    maxEntries = Math.floor(options.maxEntries)
  }
  const isFullyIdle = options.isFullyIdle ?? (() => true)
  const resolveMaxConcurrent = () =>
    Math.max(1, options.getMaxConcurrent?.() ?? options.maxConcurrent ?? (isFullyIdle() ? 6 : 2))
  const maxDiskReadConcurrent = Math.max(1, options.maxDiskReadConcurrent ?? 4)

  interface CacheEntry {
    objectUrl: string | null
    etag: string | null
    revision: number
    miss?: boolean
    stale?: boolean
    diskGeneration?: number
  }

  const cache = new Map<string, CacheEntry>()
  const inFlight = new Map<string, Promise<string | null>>()
  const bgRevalidations = new Set<string>()
  const latestRequests = new Map<string, { revision: number; count: number }>()
  const waitQueue: Array<() => void> = []
  let active = 0
  const diskWaitQueue: Array<() => void> = []
  let diskActive = 0
  let generation = 0

  function makeKey(engineId: string, releaseId: string): string {
    return `${engineId}::${releaseId}`
  }

  function revokeUrl(url: string | null | undefined) {
    if (url && typeof URL !== 'undefined' && typeof URL.revokeObjectURL === 'function') {
      URL.revokeObjectURL(url)
    }
  }

  function evictOverflow() {
    while (cache.size > maxEntries) {
      const oldestKey = cache.keys().next().value
      if (!oldestKey) break
      const evicted = cache.get(oldestKey)
      cache.delete(oldestKey)
      revokeUrl(evicted?.objectUrl)
    }
  }

  function touchEntry(key: string, value: CacheEntry) {
    if (cache.has(key)) {
      cache.delete(key)
    }
    cache.set(key, value)
    evictOverflow()
  }

  async function withSlot<T>(task: () => Promise<T>): Promise<T> {
    while (active >= resolveMaxConcurrent()) {
      await new Promise<void>((resolve) => {
        waitQueue.push(resolve)
      })
    }
    active++
    try {
      return await task()
    } finally {
      active--
      const slotsAvailable = Math.max(0, resolveMaxConcurrent() - active)
      for (let i = 0; i < slotsAvailable && waitQueue.length > 0; i++) {
        waitQueue.shift()?.()
      }
    }
  }

  async function withDiskReadSlot<T>(task: () => Promise<T>): Promise<T> {
    if (diskActive >= maxDiskReadConcurrent) {
      await new Promise<void>((resolve) => {
        diskWaitQueue.push(resolve)
      })
    }
    diskActive++
    try {
      return await task()
    } finally {
      diskActive--
      const next = diskWaitQueue.shift()
      next?.()
    }
  }

  function createUrlFromBytes(bytes: Uint8Array, contentType: string): string | null {
    if (typeof URL === 'undefined' || typeof URL.createObjectURL !== 'function') {
      return null
    }
    const arrayBuffer = bytes.slice().buffer
    const blob = new Blob([arrayBuffer], { type: contentType || 'image/jpeg' })
    return URL.createObjectURL(blob)
  }

  async function resolveDiskGeneration(
    engineId: string,
    cleanId: string,
    cachedGen: number | undefined,
  ): Promise<number | undefined> {
    if (!options.persistentStore) return undefined
    if (cachedGen !== undefined) return cachedGen
    try {
      const lookup = await withDiskReadSlot(() => options.persistentStore!.get(engineId, cleanId))
      return lookup?.generation
    } catch {
      return undefined
    }
  }

  async function fetchAndStoreFromEngine(params: {
    profile: EngineClientProfile
    cleanId: string
    key: string
    revision: number
    requestGeneration: number
    group: { revision: number; count: number }
    isCurrent: () => boolean
    currentUrl: () => string | null
    diskGeneration?: number
  }): Promise<{ url: string | null; changed: boolean }> {
    const { profile, cleanId, key, revision, isCurrent, currentUrl } = params
    const existing = cache.get(key)
    let expectedDiskGen = params.diskGeneration ?? existing?.diskGeneration
    if (options.persistentStore && expectedDiskGen === undefined) {
      expectedDiskGen = await resolveDiskGeneration(profile.engineId, cleanId, undefined)
      if (!isCurrent()) return { url: currentUrl(), changed: false }
    }

    const res = await options.fetchArtwork(
      {
        baseUrl: profile.baseUrl,
        pairingToken: profile.pairingToken,
        certFingerprint: profile.certFingerprint,
        trustInsecure: profile.trustInsecure,
      },
      cleanId,
      existing?.etag ?? undefined,
    )
    if (!isCurrent()) return { url: currentUrl(), changed: false }

    if (res.status === 304 && existing?.objectUrl) {
      touchEntry(key, {
        ...existing,
        revision,
        stale: false,
        diskGeneration: expectedDiskGen,
      })
      if (options.persistentStore && isFullyIdle() && existing.etag && expectedDiskGen !== undefined) {
        void options.persistentStore
          .markFresh(profile.engineId, cleanId, existing.etag, expectedDiskGen)
          .catch(() => {})
      }
      return { url: existing.objectUrl, changed: false }
    }

    if (res.status === 404) {
      const hadUrl = Boolean(existing?.objectUrl)
      revokeUrl(existing?.objectUrl)
      touchEntry(key, { objectUrl: null, etag: res.etag, revision, miss: true, stale: false })
      return { url: null, changed: hadUrl }
    }

    if (res.status === 503) {
      // Playback/cooldown active on Engine — preserve any prior objectUrl and do not cache as permanent miss
      return { url: existing?.objectUrl ?? null, changed: false }
    }

    const rawBytes = res.bytes ?? (res.base64 ? base64ToUint8Array(res.base64) : null)
    if (!rawBytes || rawBytes.byteLength === 0) {
      return { url: existing?.objectUrl ?? null, changed: false }
    }
    const objectUrl = createUrlFromBytes(rawBytes, res.contentType)
    if (!objectUrl) {
      return { url: null, changed: false }
    }
    if (existing?.objectUrl && existing.objectUrl !== objectUrl) {
      revokeUrl(existing.objectUrl)
    }
    touchEntry(key, {
      objectUrl,
      etag: res.etag,
      revision,
      stale: false,
      diskGeneration: expectedDiskGen,
    })

    if (options.persistentStore && isFullyIdle() && expectedDiskGen !== undefined && isCurrent()) {
      const base64Payload = res.base64 ?? uint8ArrayToBase64(rawBytes)
      void options.persistentStore
        .put(
          profile.engineId,
          cleanId,
          base64Payload,
          res.contentType || 'image/jpeg',
          res.etag,
          expectedDiskGen,
        )
        .catch(() => {})
    }
    return { url: objectUrl, changed: true }
  }

  function scheduleBackgroundRevalidation(
    profile: EngineClientProfile,
    cleanId: string,
    key: string,
    revision: number,
    requestGeneration: number,
    group: { revision: number; count: number },
    isCurrent: () => boolean,
    currentUrl: () => string | null,
    diskGeneration: number,
  ) {
    const bgKey = `${key}::${requestGeneration}`
    if (bgRevalidations.has(bgKey)) return
    bgRevalidations.add(bgKey)
    group.count++
    void withSlot(async () => {
      try {
        if (!isCurrent() || !isFullyIdle()) return
        const result = await fetchAndStoreFromEngine({
          profile,
          cleanId,
          key,
          revision,
          requestGeneration,
          group,
          isCurrent,
          currentUrl,
          diskGeneration,
        })
        if (result.changed && isCurrent()) {
          options.onArtworkUpdated?.(profile.engineId, cleanId)
        }
      } catch {
        // Keep last known cached artwork visible on revalidation error
      } finally {
        bgRevalidations.delete(bgKey)
        group.count--
        if (group.count === 0) latestRequests.delete(`${key}::${requestGeneration}`)
      }
    })
  }

  return {
    getCached(engineId, rawReleaseId, revision) {
      const cleanId = stripCoreReleasePrefix(rawReleaseId)
      const entry = cache.get(makeKey(engineId, cleanId))
      if (!entry || entry.revision !== revision || entry.stale) return null
      return entry.objectUrl ?? null
    },

    getLastKnown(engineId, rawReleaseId) {
      const cleanId = stripCoreReleasePrefix(rawReleaseId)
      if (!cleanId) return null
      const entry = cache.get(makeKey(engineId, cleanId))
      return entry?.objectUrl ?? null
    },

    isStale(engineId, rawReleaseId, revision) {
      const cleanId = stripCoreReleasePrefix(rawReleaseId)
      if (!cleanId) return false
      const entry = cache.get(makeKey(engineId, cleanId))
      if (!entry) return false
      return Boolean(entry.stale) || entry.revision < revision
    },

    markStale(engineId, items) {
      generation++
      if (!items) {
        const prefix = `${engineId}::`
        for (const [key, entry] of cache.entries()) {
          if (key.startsWith(prefix)) {
            entry.stale = true
            entry.diskGeneration = undefined
          }
        }
        return
      }
      for (const rawItem of items) {
        const clean = stripCoreReleasePrefix(rawItem.trim())
        if (!clean) continue
        const entry = cache.get(makeKey(engineId, clean))
        if (entry) {
          entry.stale = true
          entry.diskGeneration = undefined
        }
      }
    },

    setMaxEntries(next) {
      maxEntries = clampArtworkMemoryEntries(next)
      evictOverflow()
    },

    getMaxEntries() {
      return maxEntries
    },

    async getOrFetch(profile, rawReleaseId, revision) {
      const cleanId = stripCoreReleasePrefix(rawReleaseId)
      if (!cleanId) return null
      const key = makeKey(profile.engineId, cleanId)
      const existing = cache.get(key)
      if (existing && existing.revision > revision) return existing.objectUrl ?? null
      if (existing && existing.revision === revision && !existing.stale) {
        if (existing.miss) return null
        if (existing.objectUrl) {
          touchEntry(key, existing)
          return existing.objectUrl
        }
      }
      if (existing?.objectUrl && (existing.stale || existing.revision < revision) && !isFullyIdle()) {
        touchEntry(key, existing)
        return existing.objectUrl
      }

      const requestGeneration = generation
      const inFlightKey = `${key}::${revision}::${requestGeneration}`
      const pending = inFlight.get(inFlightKey)
      if (pending) return pending
      const groupKey = `${key}::${requestGeneration}`
      const group = latestRequests.get(groupKey) ?? { revision, count: 0 }
      if (revision < group.revision) return existing?.objectUrl ?? null
      group.revision = revision
      group.count++
      latestRequests.set(groupKey, group)
      const isCurrent = () =>
        requestGeneration === generation &&
        group.revision === revision &&
        (cache.get(key)?.revision ?? revision) <= revision
      const currentUrl = () =>
        requestGeneration === generation ? cache.get(key)?.objectUrl ?? null : null

      const promise = (async (): Promise<string | null> => {
        try {
          if (!isCurrent()) return currentUrl()
          let diskGeneration: number | undefined = existing?.diskGeneration

          if (!existing && options.persistentStore) {
            try {
              const lookup = await withDiskReadSlot(() =>
                options.persistentStore!.get(profile.engineId, cleanId),
              )
              if (!isCurrent()) return currentUrl()
              if (lookup) {
                diskGeneration = lookup.generation
                if (lookup.entry) {
                  const bytes = base64ToUint8Array(lookup.entry.base64)
                  const objectUrl = createUrlFromBytes(bytes, lookup.entry.contentType)
                  if (objectUrl) {
                    touchEntry(key, {
                      objectUrl,
                      etag: lookup.entry.etag,
                      revision,
                      stale: lookup.entry.stale,
                      diskGeneration: lookup.generation,
                    })
                    if (lookup.entry.stale && isFullyIdle()) {
                      scheduleBackgroundRevalidation(
                        profile,
                        cleanId,
                        key,
                        revision,
                        requestGeneration,
                        group,
                        isCurrent,
                        currentUrl,
                        lookup.generation,
                      )
                    }
                    return objectUrl
                  }
                }
              }
            } catch {
              // Fall through to engine fetch if persistent lookup fails
            }
          }

          return await withSlot(async (): Promise<string | null> => {
            if (!isCurrent()) return currentUrl()
            const result = await fetchAndStoreFromEngine({
              profile,
              cleanId,
              key,
              revision,
              requestGeneration,
              group,
              isCurrent,
              currentUrl,
              diskGeneration,
            })
            return result.url
          })
        } catch {
          return isCurrent() ? cache.get(key)?.objectUrl ?? existing?.objectUrl ?? null : currentUrl()
        } finally {
          inFlight.delete(inFlightKey)
          group.count--
          if (group.count === 0) latestRequests.delete(groupKey)
        }
      })()

      inFlight.set(inFlightKey, promise)
      return promise
    },

    invalidate(releaseId) {
      generation++
      if (releaseId) {
        const clean = stripCoreReleasePrefix(releaseId.trim())
        if (!clean) return
        const targets = new Set([clean, `core_rel_${clean}`])
        for (const [key, entry] of cache.entries()) {
          const sepIdx = key.indexOf('::')
          const keyId = sepIdx >= 0 ? key.slice(sepIdx + 2) : key
          if (targets.has(keyId)) {
            revokeUrl(entry.objectUrl)
            cache.delete(key)
          }
        }
        return
      }
      for (const [key, entry] of cache.entries()) {
        if (entry.miss) {
          cache.delete(key)
        } else {
          entry.revision = -1
        }
      }
    },

    clear() {
      generation++
      for (const entry of cache.values()) {
        revokeUrl(entry.objectUrl)
      }
      cache.clear()
      inFlight.clear()
      bgRevalidations.clear()
      latestRequests.clear()
    },
  }
}

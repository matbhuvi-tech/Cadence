import type {
  DbRelease,
  DbTrack,
  PlaybackStatus,
  RemoteQueue,
  RemoteTrackItem,
  ServerProfile,
} from '../types/remote';

export interface RendererPacingValues {
  initialOverfeedMultiplier: number; maxOverfeedMultiplier: number;
  lockCruiseOnFillOrBackoff: boolean; retransOnlyBackoff: boolean;
  relativeWndDipPct: number | null; initialLeadTargetMs: number; initialFillLeadMs: number;
}
export interface RendererPacingSettings {
  rendererId: string; savedConfig: RendererPacingValues;
  wiredRecommendation: RendererPacingValues; wifiRecommendation: RendererPacingValues;
}

export interface CoreOutputDevice {
  id: string;
  label: string;
  transport: string;
  isActive?: boolean;
}

export interface CoreBrowseEntry {
  name: string;
  path: string;
  isDir: boolean;
  readable: boolean;
  isWatched: boolean;
}

export interface CoreWatchedFolder {
  id: string;
  path: string;
  displayName: string;
  scanMode: string;
  lastScannedAt: string | null;
  trackCount: number;
  online: boolean;
}

export interface CoreFolderScanStatus {
  status: string;
  folderId: string | null;
  path: string | null;
  processed: number;
  errorCount: number;
  errors: string[];
  deferred: boolean;
}

export interface CoreArtworkChange {
  offset: number;
  kind: string;
  id: string;
}

export interface CoreArtworkChangesPage {
  databaseId: string;
  lowWater: number;
  highWater: number;
  gap: boolean;
  changes: CoreArtworkChange[];
}

export const CORE_PROTOCOL_VERSION = 1;
export const CORE_MAX_MESSAGE_BYTES = 1048576;
const REQUIRED_CAPABILITIES = [
  'catalog.read',
  'session.read',
  'playback.control',
  'queue.write',
] as const;

export type CoreErrorCode =
  | 'incompatible_protocol'
  | 'unsupported_capability'
  | 'untrusted_peer'
  | 'identity_mismatch'
  | 'not_ready'
  | 'track_file_missing'
  | 'insufficient_memory'
  | 'not_found'
  | 'renderer_not_selected'
  | 'discovery_deferred'
  | 'deferred_until_idle'
  | 'takeover_required'
  | 'invalid_payload'
  | 'stale_revision'
  | 'unavailable';

export interface CoreHttpPostResult {
  ok: boolean;
  status: number;
  statusText: string;
  body: string;
  errorKind: string;
  errorMessage?: string;
}

export type CorePostFn = (url: string, body: string, timeoutMs?: number) => Promise<CoreHttpPostResult>;

export const CORE_DEFAULT_TIMEOUT_MS = 15_000;
export const CORE_CURATE_TIMEOUT_MS = 90_000;
export const CORE_ADMIT_TRACK_TIMEOUT_MS = 180_000;

export function getCoreRequestTimeoutMs(payload: Record<string, unknown>): number {
  const op = typeof payload.operation === 'string' ? payload.operation : '';
  const action = typeof payload.action === 'string' ? payload.action : '';
  const admitsTrack =
    op === 'queue.replace' ||
    (op === 'playback.control' && (action === 'play' || action === 'play_selection')) ||
    (op === 'queue.control' && action !== 'modes');
  if (admitsTrack) return CORE_ADMIT_TRACK_TIMEOUT_MS;
  if (op.startsWith('curate.')) return CORE_CURATE_TIMEOUT_MS;
  return CORE_DEFAULT_TIMEOUT_MS;
}

export interface CoreDescriptor {
  protocolVersion: number;
  engineId: string;
  libraryId: string;
  label: string;
  capabilities: string[];
  ready: boolean;
}

export interface CoreCatalogTrack {
  id: string;
  title: string;
  artist: string;
  album: string;
  durationSeconds: number;
  format?: string;
  sampleRate?: number;
  bitDepth?: number;
  trackNumber?: number;
  discNumber?: number;
  releaseYear?: number;
  releaseId?: string;
  albumArtist?: string;
  isCompilation?: boolean;
  edition?: string;
  composerName?: string;
  genreTags?: string[];
  folderName?: string;
  language?: string;
  dynamicRange?: number;
  hasCoverArt?: boolean;
  fingerprintStatus?: string;
}

export interface CoreExternalPlaybackInfo {
  active: boolean;
  transportState: string;
  currentUri?: string;
  positionSeconds?: number;
}

export interface CoreSnapshot {
  engineId: string;
  libraryId: string;
  revision: number;
  catalog: {
    revision: number;
    tracks: CoreCatalogTrack[];
    nextCursor: string | null;
  };
  queue: {
    entries: { entryId: string; trackId: string }[];
    currentEntryId: string | null;
    repeat: 'off' | 'one' | 'all';
    shuffle: boolean;
  };
  playback: {
    activity: 'idle' | 'playing' | 'paused' | 'loading';
    positionSeconds: number;
    owner?: 'none' | 'core' | 'external';
    takeoverRequired?: boolean;
    externalPlayback?: CoreExternalPlaybackInfo;
  };
  output: {
    id: string;
    label: string;
    transport: 'system_default' | 'wasapi' | 'upnp';
  } | null;
}

export type CoreClientCommand =
  | {
    operation: 'playback.control';
    action: 'play_selection';
    entries: { entryId: string; trackId: string }[];
    commandId: string;
    expectedRevision: number;
  }
  | {
    operation: 'playback.control';
    action: 'play';
    trackId: string;
    forceTakeover?: boolean;
    commandId: string;
    expectedRevision: number;
  }
  | {
    operation: 'playback.control';
    action: 'pause' | 'resume' | 'stop';
    commandId: string;
    expectedRevision: number;
  }
  | {
    operation: 'playback.control';
    action: 'seek';
    positionSeconds: number;
    commandId: string;
    expectedRevision: number;
  }
  | {
    operation: 'queue.replace';
    entries: { entryId: string; trackId: string }[];
    commandId: string;
    expectedRevision: number;
  }
  | {
    operation: 'queue.control';
    action: 'next' | 'previous';
    commandId: string;
    expectedRevision: number;
  }
  | {
    operation: 'queue.control';
    action: 'jump';
    entryId: string;
    commandId: string;
    expectedRevision: number;
  }
  | {
    operation: 'queue.control';
    action: 'modes';
    repeat: 'off' | 'one' | 'all';
    shuffle: boolean;
    commandId: string;
    expectedRevision: number;
  };

export class CoreClientError extends Error {
  readonly code: CoreErrorCode;
  readonly snapshot?: CoreSnapshot;

  constructor(code: CoreErrorCode, message?: string, snapshot?: CoreSnapshot) {
    super(message || defaultMessageForCode(code));
    this.name = 'CoreClientError';
    this.code = code;
    this.snapshot = snapshot;
  }
}

function defaultMessageForCode(code: CoreErrorCode): string {
  switch (code) {
    case 'incompatible_protocol':
      return 'Cadence Core protocol version is unsupported by this app.';
    case 'unsupported_capability':
      return 'This Cadence Core does not support a required control capability.';
    case 'untrusted_peer':
      return 'Authentication or TLS certificate trust failed for this Core.';
    case 'identity_mismatch':
      return 'The responder does not match the selected Core engine and library identity.';
    case 'not_ready':
      return 'Cadence Core is not ready yet.';
    case 'track_file_missing':
      return 'Audio file not found in storage. It may have been moved, deleted, or the storage/share may be offline — rescan the folder in Storage & Folders.';
    case 'insufficient_memory':
      return 'Track exceeds available locked-RAM headroom on the Playback Engine.';
    case 'not_found':
      return 'Requested resource or active UPnP renderer was not found on this Core.';
    case 'renderer_not_selected':
      return 'No UPnP renderer is selected or available. Choose an output device first.';
    case 'discovery_deferred':
      return 'Output scan is temporarily deferred. Wait a moment and try again.';
    case 'deferred_until_idle':
      return 'Stop playback and wait for the cooldown before managing or scanning library folders.';
    case 'takeover_required':
      return 'The UPnP renderer is currently playing from an external controller. Confirm takeover before starting Core playback.';
    case 'stale_revision':
      return 'Queue or playback state changed on Core. Refreshed authoritative snapshot.';
    case 'invalid_payload':
      return 'Received an invalid or oversized response from Cadence Core.';
    case 'unavailable':
      return 'Connection lost. Playback may still be continuing.';
  }
}

function assertRecord(v: unknown): Record<string, unknown> {
  if (!v || typeof v !== 'object' || Array.isArray(v)) {
    throw new CoreClientError('invalid_payload');
  }
  return v as Record<string, unknown>;
}

function nonEmptyString(v: unknown): string {
  if (typeof v !== 'string' || !v.trim()) {
    throw new CoreClientError('invalid_payload');
  }
  return v.trim();
}

export function parseCoreDescriptor(
  raw: unknown,
  profile: Pick<ServerProfile, 'engineId' | 'libraryId'>
): CoreDescriptor {
  const obj = assertRecord(raw);
  if (obj.protocolVersion !== CORE_PROTOCOL_VERSION && obj.protocolVersion !== 2) {
    throw new CoreClientError('incompatible_protocol');
  }
  const engineId = nonEmptyString(obj.engineId);
  const libraryId = nonEmptyString(obj.libraryId);
  if (
    (profile.engineId && profile.engineId !== engineId) ||
    (profile.libraryId && profile.libraryId !== libraryId)
  ) {
    throw new CoreClientError('identity_mismatch');
  }
  if (!Array.isArray(obj.capabilities) || obj.capabilities.some((c) => typeof c !== 'string')) {
    throw new CoreClientError('invalid_payload');
  }
  const capabilities = obj.capabilities as string[];
  for (const reqCap of REQUIRED_CAPABILITIES) {
    if (!capabilities.includes(reqCap)) {
      throw new CoreClientError('unsupported_capability');
    }
  }
  if (typeof obj.ready !== 'boolean') {
    throw new CoreClientError('invalid_payload');
  }
  return {
    protocolVersion: obj.protocolVersion,
    engineId,
    libraryId,
    label: nonEmptyString(obj.label),
    capabilities,
    ready: obj.ready,
  };
}

function parseCoreOutputList(raw: unknown): CoreOutputDevice[] {
  const obj = assertRecord(raw);
  if (!Array.isArray(obj.outputs)) throw new CoreClientError('invalid_payload');
  const out: CoreOutputDevice[] = [];
  for (const item of obj.outputs) {
    if (!item || typeof item !== 'object') continue;
    const r = item as Record<string, unknown>;
    if (r.isAvailable === false) continue;
    const id = typeof r.id === 'string' ? r.id.trim() : '';
    const label =
      typeof r.displayName === 'string' && r.displayName.trim()
        ? r.displayName.trim()
        : typeof r.label === 'string' && r.label.trim()
        ? r.label.trim()
        : id;
    const transport = typeof r.transport === 'string' ? r.transport : 'wasapi';
    if (id) {
      out.push({
        id,
        label,
        transport,
        isActive: Boolean(r.isActive),
      });
    }
  }
  return out;
}

function parseCoreCatalogTrack(item: unknown): CoreCatalogTrack {
  const t = assertRecord(item);
  if (typeof t.durationSeconds !== 'number' || !Number.isFinite(t.durationSeconds)) {
    throw new CoreClientError('invalid_payload');
  }
  return {
    id: nonEmptyString(t.id),
    title: typeof t.title === 'string' && t.title.trim() ? t.title : 'Untitled',
    artist: typeof t.artist === 'string' ? t.artist : 'Unknown Artist',
    album: typeof t.album === 'string' ? t.album : 'Unknown Album',
    durationSeconds: Math.max(0, t.durationSeconds),
    format: typeof t.format === 'string' && t.format.trim() ? t.format.trim() : undefined,
    sampleRate:
      typeof t.sampleRate === 'number' && Number.isInteger(t.sampleRate) && t.sampleRate > 0
        ? t.sampleRate
        : undefined,
    bitDepth:
      typeof t.bitDepth === 'number' && Number.isInteger(t.bitDepth) && t.bitDepth > 0
        ? t.bitDepth
        : undefined,
    trackNumber:
      typeof t.trackNumber === 'number' && Number.isInteger(t.trackNumber) && t.trackNumber > 0
        ? t.trackNumber
        : undefined,
    discNumber:
      typeof t.discNumber === 'number' && Number.isInteger(t.discNumber) && t.discNumber > 0
        ? t.discNumber
        : undefined,
    releaseYear:
      typeof t.releaseYear === 'number' && Number.isInteger(t.releaseYear) && t.releaseYear > 0
        ? t.releaseYear
        : undefined,
    releaseId:
      typeof t.releaseId === 'string' && t.releaseId.trim() ? t.releaseId.trim() : undefined,
    albumArtist:
      typeof t.albumArtist === 'string' && t.albumArtist.trim() ? t.albumArtist.trim() : undefined,
    isCompilation: typeof t.isCompilation === 'boolean' ? t.isCompilation : undefined,
    edition: typeof t.edition === 'string' && t.edition.trim() ? t.edition.trim() : undefined,
    composerName:
      typeof t.composerName === 'string' && t.composerName.trim()
        ? t.composerName.trim()
        : undefined,
    genreTags: Array.isArray(t.genreTags)
      ? t.genreTags.filter((g): g is string => typeof g === 'string' && g.trim().length > 0)
      : undefined,
    folderName:
      typeof t.folderName === 'string' && t.folderName.trim() ? t.folderName.trim() : undefined,
    language:
      typeof t.language === 'string' && t.language.trim() ? t.language.trim() : undefined,
    dynamicRange:
      typeof t.dynamicRange === 'number' && Number.isFinite(t.dynamicRange) && t.dynamicRange > 0
        ? Math.round(t.dynamicRange)
        : undefined,
    hasCoverArt: typeof t.hasCoverArt === 'boolean' ? t.hasCoverArt : undefined,
    fingerprintStatus:
      typeof t.fingerprintStatus === 'string' && t.fingerprintStatus.trim()
        ? t.fingerprintStatus.trim()
        : undefined,
  };
}

export function parseCoreSnapshot(
  raw: unknown,
  profile: Pick<ServerProfile, 'engineId' | 'libraryId'>
): CoreSnapshot {
  const obj = assertRecord(raw);
  const engineId = nonEmptyString(obj.engineId);
  const libraryId = nonEmptyString(obj.libraryId);
  if (
    (profile.engineId && profile.engineId !== engineId) ||
    (profile.libraryId && profile.libraryId !== libraryId)
  ) {
    throw new CoreClientError('identity_mismatch');
  }
  if (typeof obj.revision !== 'number' || !Number.isInteger(obj.revision) || obj.revision < 0) {
    throw new CoreClientError('invalid_payload');
  }

  const catalogObj = assertRecord(obj.catalog);
  if (
    typeof catalogObj.revision !== 'number' ||
    !Array.isArray(catalogObj.tracks) ||
    (catalogObj.nextCursor !== null && typeof catalogObj.nextCursor !== 'string')
  ) {
    throw new CoreClientError('invalid_payload');
  }
  const tracks: CoreCatalogTrack[] = catalogObj.tracks.map(parseCoreCatalogTrack);

  const queueObj = assertRecord(obj.queue);
  if (!Array.isArray(queueObj.entries)) {
    throw new CoreClientError('invalid_payload');
  }
  const entries = queueObj.entries.map((item) => {
    const e = assertRecord(item);
    return { entryId: nonEmptyString(e.entryId), trackId: nonEmptyString(e.trackId) };
  });
  const repeat = queueObj.repeat;
  if (repeat !== 'off' && repeat !== 'one' && repeat !== 'all') {
    throw new CoreClientError('invalid_payload');
  }
  if (typeof queueObj.shuffle !== 'boolean') {
    throw new CoreClientError('invalid_payload');
  }
  const currentEntryId =
    queueObj.currentEntryId === null ? null : nonEmptyString(queueObj.currentEntryId);

  const playbackObj = assertRecord(obj.playback);
  const activity = playbackObj.activity;
  if (
    activity !== 'idle' &&
    activity !== 'playing' &&
    activity !== 'paused' &&
    activity !== 'loading'
  ) {
    throw new CoreClientError('invalid_payload');
  }
  if (typeof playbackObj.positionSeconds !== 'number' || !Number.isFinite(playbackObj.positionSeconds)) {
    throw new CoreClientError('invalid_payload');
  }

  let owner: 'none' | 'core' | 'external' | undefined;
  if (playbackObj.owner !== undefined) {
    if (playbackObj.owner !== 'none' && playbackObj.owner !== 'core' && playbackObj.owner !== 'external') {
      throw new CoreClientError('invalid_payload');
    }
    owner = playbackObj.owner;
  }
  const takeoverRequired =
    typeof playbackObj.takeoverRequired === 'boolean' ? playbackObj.takeoverRequired : undefined;
  let externalPlayback: CoreExternalPlaybackInfo | undefined;
  if (playbackObj.externalPlayback !== undefined) {
    const ext = assertRecord(playbackObj.externalPlayback);
    if (typeof ext.active !== 'boolean' || typeof ext.transportState !== 'string') {
      throw new CoreClientError('invalid_payload');
    }
    externalPlayback = {
      active: ext.active,
      transportState: ext.transportState,
      currentUri: typeof ext.currentUri === 'string' ? ext.currentUri : undefined,
      positionSeconds:
        typeof ext.positionSeconds === 'number' && Number.isFinite(ext.positionSeconds)
          ? Math.max(0, ext.positionSeconds)
          : undefined,
    };
  }

  let output: CoreSnapshot['output'] = null;
  if (obj.output !== null && obj.output !== undefined) {
    const outObj = assertRecord(obj.output);
    const tr = outObj.transport;
    if (tr !== 'system_default' && tr !== 'wasapi' && tr !== 'upnp') {
      throw new CoreClientError('invalid_payload');
    }
    output = {
      id: nonEmptyString(outObj.id),
      label: nonEmptyString(outObj.label),
      transport: tr,
    };
  }

  return {
    engineId,
    libraryId,
    revision: obj.revision,
    catalog: {
      revision: catalogObj.revision,
      tracks,
      nextCursor: catalogObj.nextCursor,
    },
    queue: {
      entries,
      currentEntryId,
      repeat,
      shuffle: queueObj.shuffle,
    },
    playback: {
      activity,
      positionSeconds: Math.max(0, playbackObj.positionSeconds),
      ...(owner !== undefined ? { owner } : {}),
      ...(takeoverRequired !== undefined ? { takeoverRequired } : {}),
      ...(externalPlayback !== undefined ? { externalPlayback } : {}),
    },
    output,
  };
}

export function projectCoreCatalogToReleases(tracks: readonly CoreCatalogTrack[]): {
  releases: DbRelease[];
  tracksByRelease: Map<string, DbTrack[]>;
} {
  const releaseMap = new Map<
    string,
    {
      release: DbRelease;
      formats: Set<string>;
      tracks: DbTrack[];
      sawCoverArtTrue: boolean;
      sawCoverArtFalse: boolean;
    }
  >();

  for (const ct of tracks) {
    const releaseId =
      ct.releaseId?.trim() ||
      `core_rel_${ct.album.toLowerCase().replace(/[^a-z0-9]+/g, '_') || 'album'}`;
    const rawFmt = (ct.format || 'FLAC').toUpperCase();
    const isDsd = rawFmt === 'DSD' || rawFmt === 'DSF' || rawFmt === 'DFF';
    const isHighRes = isDsd || (ct.sampleRate ?? 0) > 48000 || (ct.bitDepth ?? 0) > 16;
    const isFlac = rawFmt === 'FLAC';
    const displayFmt = isDsd ? 'DSD' : rawFmt;

    let bucket = releaseMap.get(releaseId);
    if (!bucket) {
      const displayAlbumArtist = ct.isCompilation
        ? 'Various Artists'
        : ct.albumArtist?.trim() || ct.artist || 'Unknown Artist';
      bucket = {
        release: {
          id: releaseId,
          title: ct.edition ? `${ct.album} (${ct.edition})` : ct.album || 'Unknown Album',
          folderPath: ct.folderName || '',
          folderName: ct.folderName || ct.album || '',
          artistCredit: displayAlbumArtist,
          composerName: ct.composerName ?? null,
          trackFacets: [],
          releaseYear: ct.releaseYear ?? null,
          genreTags: ct.genreTags?.length ? ct.genreTags.join(', ') : null,
          isCompilation: Boolean(ct.isCompilation),
          hasDsd: isDsd,
          hasHighRes: isHighRes,
          hasFlac: isFlac,
          formats: [displayFmt],
        },
        formats: new Set([displayFmt]),
        tracks: [],
        sawCoverArtTrue: ct.hasCoverArt === true,
        sawCoverArtFalse: ct.hasCoverArt === false,
      };
      releaseMap.set(releaseId, bucket);
    } else {
      if (isDsd) bucket.release.hasDsd = true;
      if (isHighRes) bucket.release.hasHighRes = true;
      if (isFlac) bucket.release.hasFlac = true;
      if (ct.hasCoverArt === true) bucket.sawCoverArtTrue = true;
      else if (ct.hasCoverArt === false) bucket.sawCoverArtFalse = true;
      bucket.formats.add(displayFmt);
      if (!bucket.release.releaseYear && ct.releaseYear) {
        bucket.release.releaseYear = ct.releaseYear;
      }
      if (!bucket.release.composerName && ct.composerName) {
        bucket.release.composerName = ct.composerName;
      }
    }

    bucket.release.trackFacets!.push({ composer: ct.composerName, performer: ct.artist, dr: ct.dynamicRange, format: rawFmt, sampleRate: ct.sampleRate, bitDepth: ct.bitDepth });
    bucket.tracks.push({
      id: ct.id,
      releaseId,
      filePath: ct.id,
      fileName: ct.title,
      title: ct.title,
      artistCredit: ct.artist,
      albumTitle: ct.album,
      releaseYear: ct.releaseYear ?? null,
      discNumber: ct.discNumber ?? null,
      trackNumber: ct.trackNumber ?? bucket.tracks.length + 1,
      durationSecs: ct.durationSeconds,
      format: displayFmt,
      sampleRate: ct.sampleRate ?? null,
      bitDepth: ct.bitDepth ?? null,
      drScore: ct.dynamicRange ?? null,
      hasEmbeddedArt: Boolean(ct.hasCoverArt),
      isOnline: true,
    });
  }

  const releases: DbRelease[] = [];
  const tracksByRelease = new Map<string, DbTrack[]>();
  for (const [id, entry] of releaseMap.entries()) {
    entry.release.formats = Array.from(entry.formats);
    if (entry.sawCoverArtTrue) {
      entry.release.hasCoverArt = true;
    } else if (entry.sawCoverArtFalse) {
      entry.release.hasCoverArt = false;
    }
    entry.tracks.sort(
      (a, b) => (a.discNumber ?? 1) - (b.discNumber ?? 1) || (a.trackNumber ?? 0) - (b.trackNumber ?? 0)
    );
    releases.push(entry.release);
    tracksByRelease.set(id, entry.tracks);
  }

  return { releases, tracksByRelease };
}

export function mapCoreSnapshotToPwa(
  snapshot: CoreSnapshot,
  playerOverrides?: { volume?: number; purityMode?: boolean }
): {
  status: PlaybackStatus;
  queue: RemoteQueue;
  outputLabel: string | null;
} {
  const trackMap = new Map(snapshot.catalog.tracks.map((t) => [t.id, t]));
  const items: RemoteTrackItem[] = snapshot.queue.entries.map((entry) => {
    const trk = trackMap.get(entry.trackId);
    const rawFmt = (trk?.format || 'FLAC').toUpperCase();
    const isDsd = rawFmt === 'DSD' || rawFmt === 'DSF' || rawFmt === 'DFF';
    const isHighRes =
      isDsd || (trk?.sampleRate ?? 0) > 48000 || (trk?.bitDepth ?? 0) > 16;
    return {
      queueEntryId: entry.entryId,
      id: entry.trackId,
      releaseId: trk?.releaseId,
      title: trk?.title || entry.trackId,
      artist: trk?.artist || 'Unknown Artist',
      album: trk?.album || '',
      format: isDsd ? 'DSD' : rawFmt,
      sampleRate: trk?.sampleRate,
      bitDepth: trk?.bitDepth,
      drScore: trk?.dynamicRange ?? null,
      durationSecs: trk?.durationSeconds ?? 0,
      filePath: entry.trackId,
      isHighRes,
    };
  });

  const currentIdx = snapshot.queue.currentEntryId
    ? items.findIndex((item) => item.queueEntryId === snapshot.queue.currentEntryId)
    : -1;
  const activeItem = currentIdx >= 0 ? items[currentIdx] : null;
  const isPlaying = snapshot.playback.activity === 'playing';
  const isPaused = snapshot.playback.activity === 'paused';

  const status: PlaybackStatus = {
    isPlaying,
    isPaused,
    currentFile: activeItem?.id ?? null,
    currentQueueEntryId: activeItem?.queueEntryId ?? null,
    positionSecs: snapshot.playback.positionSeconds,
    durationSecs: activeItem?.durationSecs ?? 0,
    volume: playerOverrides?.volume ?? 1,
    purityMode: playerOverrides?.purityMode ?? true,
    isBitPerfect: playerOverrides?.purityMode ?? true,
    activeDevice: snapshot.output?.label ?? null,
    streamInfo: activeItem
      ? {
        filePath: activeItem.id,
        releaseId: activeItem.releaseId ?? null,
        title: activeItem.title,
        artist: activeItem.artist,
        album: activeItem.album,
        durationSecs: activeItem.durationSecs,
        format: activeItem.format || 'FLAC',
        sampleRate: activeItem.sampleRate,
        bitDepth: activeItem.bitDepth,
        drScore: activeItem.drScore ?? null,
        isHighRes: activeItem.isHighRes,
      }
      : null,
  };

  const queue: RemoteQueue = {
    items,
    currentIndex: currentIdx,
    currentQueueEntryId: snapshot.queue.currentEntryId ?? undefined,
    repeatMode: snapshot.queue.repeat,
    isShuffle: snapshot.queue.shuffle,
    revision: snapshot.revision,
  };

  return {
    status,
    queue,
    outputLabel: snapshot.output?.label ?? null,
  };
}

export function createPwaCoreClient(profile: ServerProfile, postJson?: CorePostFn, shouldContinue: () => boolean = () => true) {
  const sendPost: CorePostFn =
    postJson ||
    (async (url, body, timeoutMs) => {
      const { nativeOrFetchHttp } = await import('../platform/cadenceBridge');
      const headers: Record<string, string> = {
        'Content-Type': 'application/json',
      };
      if (profile.token) {
        headers['x-cadence-token'] = profile.token;
      }
      return nativeOrFetchHttp(url, {
        method: 'POST',
        headers,
        body,
        timeoutMs,
      });
    });

  let cachedDescriptor: CoreDescriptor | null = null;
  let cachedCatalogRevision: number | null = null;
  let cachedCatalogTracks: CoreCatalogTrack[] | null = null;

  async function requestCore(payload: Record<string, unknown>): Promise<unknown> {
    const endpoint = `${profile.baseUrl.replace(/\/+$/, '')}/v1/core`;
    const body = JSON.stringify({
      protocolVersion: CORE_PROTOCOL_VERSION,
      engineId: profile.engineId || '',
      libraryId: profile.libraryId || '',
      ...payload,
    });
    if (body.length > CORE_MAX_MESSAGE_BYTES) {
      throw new CoreClientError('invalid_payload');
    }

    const res = await sendPost(endpoint, body, getCoreRequestTimeoutMs(payload));
    if (res.status === 401 || res.status === 403 || res.errorKind === 'unauthorized' || res.errorKind === 'cert_mismatch' || res.errorKind === 'cert_untrusted') {
      throw new CoreClientError('untrusted_peer', res.errorMessage);
    }
    if (!res.ok) {
      throw new CoreClientError('unavailable', res.errorMessage || `HTTP ${res.status}`);
    }
    if (res.body.length > CORE_MAX_MESSAGE_BYTES) {
      throw new CoreClientError('invalid_payload');
    }

    let envelope: unknown;
    try {
      envelope = JSON.parse(res.body);
    } catch {
      throw new CoreClientError('invalid_payload');
    }

    const obj = assertRecord(envelope);
    if (obj.ok === true) {
      return obj.data;
    }

    const errObj = assertRecord(obj.error);
    const code = typeof errObj.code === 'string' ? errObj.code : 'unavailable';
    // Engines without the v2 output-list/scan or pacing operations reject these requests as invalid payloads.
    if ((payload.operation === 'outputs.list' ||
      payload.operation === 'outputs.scan' ||
      payload.operation === 'artwork.changes' ||
      payload.operation === 'renderer.pacing.get' ||
      payload.operation === 'renderer.pacing.save') &&
        (code === 'invalid_payload' || code === 'incompatible_protocol')) {
      throw new CoreClientError('unsupported_capability');
    }
    if (code === 'stale_revision' && errObj.snapshot) {
      const authoritative = parseCoreSnapshot(errObj.snapshot, profile);
      throw new CoreClientError('stale_revision', undefined, authoritative);
    }
    if (
      code === 'incompatible_protocol' ||
      code === 'unsupported_capability' ||
      code === 'untrusted_peer' ||
      code === 'identity_mismatch' ||
      code === 'not_ready' ||
      code === 'track_file_missing' ||
      code === 'insufficient_memory' ||
      code === 'not_found' ||
      code === 'renderer_not_selected' ||
      code === 'discovery_deferred' ||
      code === 'deferred_until_idle' ||
      code === 'takeover_required' ||
      code === 'invalid_payload'
    ) {
      const rawMessage =
        typeof errObj.message === 'string' ? errObj.message.trim() : '';
      const customMessage =
        rawMessage && rawMessage !== code
          ? rawMessage
          : code === 'discovery_deferred' && errObj.reason === 'playback_active'
          ? 'Stop playback before scanning for UPnP renderers.'
          : code === 'discovery_deferred' && errObj.reason === 'cooldown_active'
          ? 'Playback cooldown is active. Wait a few seconds before scanning.'
          : undefined;
      throw new CoreClientError(code, customMessage);
    }
    throw new CoreClientError('unavailable');
  }

  async function ensureHello(force = false): Promise<CoreDescriptor> {
    if (!cachedDescriptor || force) {
      let raw: unknown;
      try {
        raw = await requestCore({ protocolVersion: 2, operation: 'core.hello' });
      } catch (err) {
        if (!(err instanceof CoreClientError) || !['incompatible_protocol', 'invalid_payload'].includes(err.code)) throw err;
        raw = await requestCore({ operation: 'core.hello' });
      }
      cachedDescriptor = parseCoreDescriptor(raw, profile);
    }
    return cachedDescriptor;
  }

  async function hydrateCatalog(snapshot: CoreSnapshot, force = false): Promise<CoreSnapshot> {
    if (!force && snapshot.catalog.nextCursor && cachedDescriptor?.capabilities.includes('catalog.paged_search')
        && cachedCatalogRevision !== snapshot.catalog.revision) return snapshot;
    if (!snapshot.catalog.nextCursor) {
      cachedCatalogRevision = snapshot.catalog.revision;
      cachedCatalogTracks = snapshot.catalog.tracks;
      return snapshot;
    }
    if (cachedCatalogTracks && cachedCatalogRevision === snapshot.catalog.revision) {
      return {
        ...snapshot,
        catalog: {
          ...snapshot.catalog,
          tracks: cachedCatalogTracks,
          nextCursor: null,
        },
      };
    }
    const merged = [...snapshot.catalog.tracks];
    const seen = new Set(merged.map((t) => t.id));
    let cursor: string | null = snapshot.catalog.nextCursor;
    let pages = 0;
    const cursors = new Set<string>();
    while (cursor) {
      // Keep each request sequential and bound pathological servers as well as memory use.
      if (pages >= 1000 || cursors.has(cursor) || !shouldContinue() || (typeof document !== 'undefined' && document.hidden)) {
        throw new CoreClientError('unavailable');
      }
      cursors.add(cursor);
      pages++;
      const rawPage = await requestCore({ protocolVersion: cachedDescriptor?.protocolVersion ?? 1, operation: 'catalog.page', cursor, limit: 200 });
      if (!shouldContinue() || (typeof document !== 'undefined' && document.hidden)) throw new CoreClientError('unavailable');
      const pageObj = assertRecord(rawPage);
      if (!Array.isArray(pageObj.tracks) || pageObj.tracks.length > 200 || pageObj.revision !== snapshot.catalog.revision ||
          (pageObj.nextCursor !== null && (typeof pageObj.nextCursor !== 'string' || !pageObj.nextCursor))) {
        throw new CoreClientError('invalid_payload');
      }
      for (const item of pageObj.tracks) {
        const parsed = parseCoreCatalogTrack(item);
        if (!seen.has(parsed.id)) {
          seen.add(parsed.id);
          merged.push(parsed);
        }
      }
      const next = pageObj.nextCursor as string | null;
      if (next !== null && (cursors.has(next) || pageObj.tracks.length === 0)) {
        throw new CoreClientError('invalid_payload');
      }
      cursor = next;
    }
    cachedCatalogRevision = snapshot.catalog.revision;
    cachedCatalogTracks = merged;
    return {
      ...snapshot,
      catalog: {
        ...snapshot.catalog,
        tracks: merged,
        nextCursor: null,
      },
    };
  }

  return {
    async searchTracks(query: string, offset: number) {
      const page = assertRecord(await requestCore({protocolVersion: 2, operation: 'catalog.search', query, offset}));
      if (!Array.isArray(page.tracks) || page.tracks.length > 100 || typeof page.total !== 'number' ||
          !Number.isSafeInteger(page.total) || page.total < page.tracks.length + offset) throw new CoreClientError('invalid_payload');
      return { ...projectCoreCatalogToReleases(page.tracks.map(parseCoreCatalogTrack)), total: page.total };
    },
    loadFullCatalog: (snapshot: CoreSnapshot) => hydrateCatalog(snapshot, true),
    async prepare(onFirstPage?: (snapshot: CoreSnapshot) => void): Promise<{ descriptor: CoreDescriptor; snapshot: CoreSnapshot }> {
      const descriptor = await ensureHello(true);
      const rawSnap = await requestCore({ protocolVersion: descriptor.protocolVersion, operation: 'session.snapshot' });
      const initial = parseCoreSnapshot(rawSnap, profile);
      if (initial.catalog.nextCursor && shouldContinue()) onFirstPage?.(initial);
      const snapshot = await hydrateCatalog(initial);
      return { descriptor, snapshot };
    },

    async getSnapshot(): Promise<CoreSnapshot> {
      const descriptor = await ensureHello(false);
      const rawSnap = await requestCore({ protocolVersion: descriptor.protocolVersion, operation: 'session.snapshot' });
      return hydrateCatalog(parseCoreSnapshot(rawSnap, profile));
    },

    async execute(command: CoreClientCommand): Promise<CoreSnapshot> {
      const hello = await ensureHello(false);
      if (command.operation === 'playback.control' && command.action === 'play_selection' &&
          !hello.capabilities.includes('queue.play_selection')) {
        throw new CoreClientError('unsupported_capability');
      }
      if (command.operation === 'queue.control' && !hello.capabilities.includes('queue.coordinate')) {
        throw new CoreClientError('unsupported_capability');
      }
      const rawSnap = await requestCore(command);
      const snapshot = parseCoreSnapshot(rawSnap, profile);
      // v1 command responses do not carry the v2 catalog revision. Retain the
      // last complete projection until a subsequent v2 snapshot refreshes it.
      if (hello.protocolVersion === 2 && cachedCatalogTracks && cachedCatalogRevision !== null) {
        return { ...snapshot, catalog: { revision: cachedCatalogRevision, tracks: cachedCatalogTracks, nextCursor: null } };
      }
      return hydrateCatalog(snapshot);
    },

    async getUpnpPacer() {
      const data = assertRecord(await requestCore({ protocolVersion: 2, operation: 'player.upnp_pacer' }));
      if (typeof data.pacerEnabled !== 'boolean') throw new CoreClientError('invalid_payload');
      return data.pacerEnabled;
    },
    async setUpnpPacer(enabled: boolean) {
      const data = assertRecord(await requestCore({ protocolVersion: 2, operation: 'player.upnp_pacer', enabled }));
      if (typeof data.pacerEnabled !== 'boolean') throw new CoreClientError('invalid_payload');
      return data.pacerEnabled;
    },
    async listOutputs(): Promise<CoreOutputDevice[] | null> {
      await ensureHello(false);
      let raw: unknown;
      try {
        raw = await requestCore({ protocolVersion: 2, operation: 'outputs.list' });
      } catch (err) {
        if (err instanceof CoreClientError && err.code === 'unsupported_capability') return null;
        throw err;
      }
      return parseCoreOutputList(raw);
    },

    async scanOutputs(): Promise<CoreOutputDevice[] | null> {
      await ensureHello(false);
      let raw: unknown;
      try {
        raw = await requestCore({ protocolVersion: 2, operation: 'outputs.scan' });
      } catch (err) {
        if (err instanceof CoreClientError && err.code === 'unsupported_capability') return null;
        throw err;
      }
      return parseCoreOutputList(raw);
    },

    async setOutput(outputId: string): Promise<void> {
      await ensureHello(false);
      await requestCore({ protocolVersion: 2, operation: 'output.select', outputId });
    },

    async setVolume(volume: number): Promise<number> {
      await ensureHello(false);
      const raw = await requestCore({ protocolVersion: 2, operation: 'player.volume', volume });
      const obj = raw && typeof raw === 'object' ? (raw as Record<string, unknown>) : {};
      return typeof obj.volume === 'number' ? obj.volume : volume;
    },

    async setPurity(enabled: boolean): Promise<boolean> {
      await ensureHello(false);
      const raw = await requestCore({ protocolVersion: 2, operation: 'player.purity', enabled });
      const obj = raw && typeof raw === 'object' ? (raw as Record<string, unknown>) : {};
      return typeof obj.purityMode === 'boolean' ? obj.purityMode : enabled;
    },

    async browseDirectory(path: string | null = null): Promise<CoreBrowseEntry[]> {
      const hello = await ensureHello(false);
      if (!hello.capabilities.includes('fs.browse')) {
        throw new CoreClientError('unsupported_capability');
      }
      const raw = await requestCore({ protocolVersion: 2, operation: 'fs.browse', path });
      const obj = assertRecord(raw);
      if (!Array.isArray(obj.entries)) {
        throw new CoreClientError('invalid_payload');
      }
      return obj.entries.map((item) => {
        const entry = assertRecord(item);
        return {
          name: nonEmptyString(entry.name),
          path: nonEmptyString(entry.path),
          isDir: Boolean(entry.isDir),
          readable: Boolean(entry.readable),
          isWatched: Boolean(entry.isWatched),
        };
      });
    },

    async listFolders(): Promise<CoreWatchedFolder[]> {
      const hello = await ensureHello(false);
      if (!hello.capabilities.includes('folders.manage')) {
        throw new CoreClientError('unsupported_capability');
      }
      const raw = await requestCore({ protocolVersion: 2, operation: 'folders.list' });
      const obj = assertRecord(raw);
      if (!Array.isArray(obj.folders)) {
        throw new CoreClientError('invalid_payload');
      }
      return obj.folders.map((item) => {
        const f = assertRecord(item);
        return {
          id: nonEmptyString(f.id),
          path: nonEmptyString(f.path),
          displayName: typeof f.displayName === 'string' && f.displayName.trim() ? f.displayName.trim() : nonEmptyString(f.path),
          scanMode: typeof f.scanMode === 'string' ? f.scanMode : 'manual',
          lastScannedAt: typeof f.lastScannedAt === 'string' ? f.lastScannedAt : null,
          trackCount: typeof f.trackCount === 'number' ? f.trackCount : 0,
          online: f.online !== false,
        };
      });
    },

    async addFolder(
      path: string,
      scanMode: 'manual' | 'startup' = 'manual',
      displayName?: string
    ): Promise<string> {
      const hello = await ensureHello(false);
      if (!hello.capabilities.includes('folders.manage')) {
        throw new CoreClientError('unsupported_capability');
      }
      const raw = await requestCore({
        protocolVersion: 2,
        operation: 'folders.add',
        path,
        scanMode,
        ...(displayName && displayName.trim() ? { displayName: displayName.trim() } : {}),
      });
      const obj = assertRecord(raw);
      return nonEmptyString(obj.id);
    },

    async removeFolder(folderId: string): Promise<void> {
      const hello = await ensureHello(false);
      if (!hello.capabilities.includes('folders.manage')) {
        throw new CoreClientError('unsupported_capability');
      }
      await requestCore({ protocolVersion: 2, operation: 'folders.remove', folderId });
    },

    async scanFolder(folderId?: string): Promise<CoreFolderScanStatus> {
      const hello = await ensureHello(false);
      if (!hello.capabilities.includes('folders.manage')) {
        throw new CoreClientError('unsupported_capability');
      }
      const raw = await requestCore({
        protocolVersion: 2,
        operation: 'folders.scan',
        ...(folderId ? { folderId } : {}),
      });
      return parseCoreFolderScanStatus(raw);
    },

    async getFolderScanStatus(): Promise<CoreFolderScanStatus> {
      const hello = await ensureHello(false);
      if (!hello.capabilities.includes('folders.manage')) {
        throw new CoreClientError('unsupported_capability');
      }
      const raw = await requestCore({ protocolVersion: 2, operation: 'folders.scan.status' });
      return parseCoreFolderScanStatus(raw);
    },

    async fetchArtworkChanges(input: {
      databaseId: string | null;
      after: number;
      limit?: number;
    }): Promise<CoreArtworkChangesPage> {
      const hello = await ensureHello(false);
      if (!hello.capabilities.includes('artwork.changes')) {
        throw new CoreClientError('unsupported_capability');
      }
      const raw = await requestCore({
        protocolVersion: 2,
        operation: 'artwork.changes',
        databaseId: input.databaseId,
        after: input.after,
        limit: input.limit ?? 256,
      });
      return parseCoreArtworkChangesPage(raw);
    },

    async getRendererPacing(rendererId: string): Promise<CoreRendererPacingSettings> {
      await ensureHello(false);
      const raw = await requestCore({
        protocolVersion: 2,
        operation: 'renderer.pacing.get',
        rendererId,
      });
      return parseCoreRendererPacingSettings(raw);
    },

    async saveRendererPacing(
      rendererId: string,
      config: CoreRendererPacingValues
    ): Promise<{ savedConfig: CoreRendererPacingValues; applyStatus: 'restart_required' }> {
      await ensureHello(false);
      const raw = await requestCore({
        protocolVersion: 2,
        operation: 'renderer.pacing.save',
        rendererId,
        config,
      });
      const obj = assertRecord(raw);
      if (obj.applyStatus !== 'restart_required') {
        throw new CoreClientError('invalid_payload');
      }
      return {
        savedConfig: parseCoreRendererPacingValues(obj.savedConfig),
        applyStatus: 'restart_required',
      };
    },
  };
}

export interface CoreRendererPacingValues {
  initialOverfeedMultiplier: number;
  maxOverfeedMultiplier: number;
  lockCruiseOnFillOrBackoff: boolean;
  retransOnlyBackoff: boolean;
  relativeWndDipPct: number | null;
  initialLeadTargetMs: number;
  initialFillLeadMs: number;
}

export interface CoreRendererPacingSettings {
  rendererId: string;
  savedConfig: CoreRendererPacingValues;
  wiredRecommendation: CoreRendererPacingValues;
  wifiRecommendation: CoreRendererPacingValues;
}

export type CorePacingPresetId = 'ethernet' | 'wifi' | 'custom';

export function classifyCorePacingPreset(settings: CoreRendererPacingSettings): CorePacingPresetId {
  if (arePacingValuesEqual(settings.savedConfig, settings.wiredRecommendation)) {
    return 'ethernet';
  }
  if (arePacingValuesEqual(settings.savedConfig, settings.wifiRecommendation)) {
    return 'wifi';
  }
  return 'custom';
}

function arePacingValuesEqual(a: CoreRendererPacingValues, b: CoreRendererPacingValues): boolean {
  return (
    Math.abs(a.initialOverfeedMultiplier - b.initialOverfeedMultiplier) < 0.0005 &&
    Math.abs(a.maxOverfeedMultiplier - b.maxOverfeedMultiplier) < 0.0005 &&
    a.lockCruiseOnFillOrBackoff === b.lockCruiseOnFillOrBackoff &&
    a.retransOnlyBackoff === b.retransOnlyBackoff &&
    a.relativeWndDipPct === b.relativeWndDipPct &&
    a.initialLeadTargetMs === b.initialLeadTargetMs &&
    a.initialFillLeadMs === b.initialFillLeadMs
  );
}

function parseCoreRendererPacingValues(raw: unknown): CoreRendererPacingValues {
  const obj = assertRecord(raw);
  if (
    typeof obj.initialOverfeedMultiplier !== 'number' ||
    typeof obj.maxOverfeedMultiplier !== 'number' ||
    typeof obj.lockCruiseOnFillOrBackoff !== 'boolean' ||
    typeof obj.retransOnlyBackoff !== 'boolean' ||
    (obj.relativeWndDipPct !== null &&
      obj.relativeWndDipPct !== undefined &&
      typeof obj.relativeWndDipPct !== 'number') ||
    typeof obj.initialLeadTargetMs !== 'number' ||
    typeof obj.initialFillLeadMs !== 'number'
  ) {
    throw new CoreClientError('invalid_payload');
  }
  return {
    initialOverfeedMultiplier: obj.initialOverfeedMultiplier,
    maxOverfeedMultiplier: obj.maxOverfeedMultiplier,
    lockCruiseOnFillOrBackoff: obj.lockCruiseOnFillOrBackoff,
    retransOnlyBackoff: obj.retransOnlyBackoff,
    relativeWndDipPct: typeof obj.relativeWndDipPct === 'number' ? obj.relativeWndDipPct : null,
    initialLeadTargetMs: obj.initialLeadTargetMs,
    initialFillLeadMs: obj.initialFillLeadMs,
  };
}

function parseCoreRendererPacingSettings(raw: unknown): CoreRendererPacingSettings {
  const obj = assertRecord(raw);
  return {
    rendererId: nonEmptyString(obj.rendererId),
    savedConfig: parseCoreRendererPacingValues(obj.savedConfig),
    wiredRecommendation: parseCoreRendererPacingValues(obj.wiredRecommendation),
    wifiRecommendation: parseCoreRendererPacingValues(obj.wifiRecommendation),
  };
}

function parseCoreFolderScanStatus(raw: unknown): CoreFolderScanStatus {
  const obj = assertRecord(raw);
  return {
    status: typeof obj.status === 'string' ? obj.status : 'idle',
    folderId: typeof obj.folderId === 'string' ? obj.folderId : null,
    path: typeof obj.path === 'string' ? obj.path : null,
    processed: typeof obj.processed === 'number' ? obj.processed : 0,
    errorCount: typeof obj.errorCount === 'number' ? obj.errorCount : 0,
    errors: Array.isArray(obj.errors) ? obj.errors.filter((e): e is string => typeof e === 'string') : [],
    deferred: Boolean(obj.deferred),
  };
}

function parseCoreArtworkChangesPage(raw: unknown): CoreArtworkChangesPage {
  const obj = assertRecord(raw);
  const databaseId = nonEmptyString(obj.databaseId);
  const lowWater =
    typeof obj.lowWater === 'number' && Number.isSafeInteger(obj.lowWater) && obj.lowWater >= 0
      ? obj.lowWater
      : 0;
  const highWater =
    typeof obj.highWater === 'number' && Number.isSafeInteger(obj.highWater) && obj.highWater >= 0
      ? obj.highWater
      : 0;
  const gap = Boolean(obj.gap);
  if (!Array.isArray(obj.changes)) {
    throw new CoreClientError('invalid_payload');
  }
  const changes: CoreArtworkChange[] = obj.changes.map((item) => {
    const c = assertRecord(item);
    if (typeof c.offset !== 'number' || !Number.isSafeInteger(c.offset) || c.offset < 0) {
      throw new CoreClientError('invalid_payload');
    }
    return {
      offset: c.offset,
      kind: nonEmptyString(c.kind),
      id: nonEmptyString(c.id),
    };
  });
  return { databaseId, lowWater, highWater, gap, changes };
}

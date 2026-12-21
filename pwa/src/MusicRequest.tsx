import { CheckCircle2, Mic, Play, RefreshCw, Settings, Sparkles, Square, X } from 'lucide-react';
import { useCallback, useEffect, useId, useMemo, useRef, useState } from 'react';
import type { CoreSnapshot } from './services/coreRemoteClient';
import type { QueueSessionMode, QueueSessionOptions, QueueSessionResult } from './hooks/useRemoteSocket';
import { useHoldToTalkVoice } from './hooks/useHoldToTalkVoice';
import {
  deleteCachedMix,
  loadCachedMixes,
  saveCachedMix,
  validateCachedMix,
  type CachedMix,
  type CachedMixTrack,
} from './services/cachedMixes';
import { GuidedVoiceTest } from './GuidedVoiceTest';
import {
  normalizeRecommendationHost,
  postRecommendation,
  readRecommendationHost,
  readRecommendationVoiceLanguage,
} from './services/recommendationSettings';

export type VoiceAction = 'play_now' | 'play_next' | 'queue_append' | 'find';
export type ConfidenceTier = 'high' | 'medium' | 'low';
export type ResolutionMode =
  | 'direct_track'
  | 'direct_album'
  | 'curated_session'
  | 'browse_results'
  | 'empty';

export type RecTrack = CachedMixTrack & {
  score?: number;
  format?: string | null;
  sample_rate?: number | null;
  bit_depth?: number | null;
  edition_badge?: string;
};

export type Preview = {
  library: string;
  as_of: string;
  transcript?: string;
  action?: VoiceAction;
  parse_kind?: string;
  resolution_mode?: ResolutionMode;
  confidence_tier?: ConfidenceTier;
  confidence_score?: number;
  results: RecTrack[];
  other_editions?: RecTrack[];
  little_evidence?: RecTrack[];
  known_seconds?: number;
  target_seconds?: number;
  shortfall_seconds?: number;
  duration_notice?: string;
  interpretation: Record<string, unknown>;
  alternatives: string[];
  notice?: string;
  suggestion?: string;
  choose_one?: boolean;
};

export function shouldAutoExecutePreview(data: Preview): boolean {
  const action = data.action ?? 'play_now';
  if (action === 'find' || data.choose_one) return false;
  if (data.confidence_tier !== 'high' || !data.results.length) return false;
  if (data.resolution_mode) {
    return (
      data.resolution_mode === 'direct_track' ||
      data.resolution_mode === 'direct_album' ||
      data.resolution_mode === 'curated_session'
    );
  }
  const interp = data.interpretation ?? {};
  if (
    data.results.length === 1 &&
    (data.parse_kind === 'exact_title' ||
      data.parse_kind === 'song_from_film' ||
      data.parse_kind === 'grounded_entity' ||
      Boolean(interp.title))
  ) {
    return true;
  }
  if (data.parse_kind === 'songs_from_film') {
    const albums = new Set(data.results.map(r => (r.album || '').trim().toLowerCase()));
    if (albums.size === 1) return true;
  }
  const interpMode = String(interp.mode || '');
  return (
    interpMode === 'mix' ||
    interpMode === 'similar' ||
    interpMode === 'rediscover' ||
    interpMode === 'recommend' ||
    Boolean(interp.seconds) ||
    Boolean(interp.limit)
  );
}

type OverlayPhase = 'connecting' | 'listening' | 'understanding' | 'error' | 'choices' | 'saved_mixes';

const WAVEFORM_BARS = [
  { x: 10, y: 26, h: 12 },
  { x: 18, y: 20, h: 24 },
  { x: 26, y: 14, h: 36 },
  { x: 34, y: 22, h: 20 },
  { x: 42, y: 10, h: 44 },
  { x: 50, y: 18, h: 28 },
  { x: 58, y: 14, h: 36 },
  { x: 66, y: 22, h: 20 },
  { x: 74, y: 26, h: 12 },
];

type Props = {
  snapshot?: CoreSnapshot;
  enqueue?: (snapshot: CoreSnapshot, ids: string[], options?: QueueSessionOptions) => Promise<boolean>;
  submitSession?: (
    snapshot: CoreSnapshot,
    ids: string[],
    options?: QueueSessionOptions,
  ) => Promise<QueueSessionResult>;
  initialHost?: string;
  libraryQuery?: string;
  onApplySearchFilter?: (info: {
    query: string;
    response: Preview;
    trackIds: string[];
    sortBy: 'year_desc';
  }) => void;
  onOpenSettings?: () => void;
  onTriggerToast?: (message: string, onUndo?: () => void, onNotThis?: () => void) => void;
};

function formatDuration(seconds?: number | null): string {
  if (!seconds || seconds <= 0) return '';
  const mins = Math.round(seconds / 60);
  if (mins >= 60) {
    const h = Math.floor(mins / 60);
    const m = mins % 60;
    return m ? `${h} hr ${m} min` : `${h} hr`;
  }
  return mins >= 1 ? `${mins} min` : `${seconds}s`;
}

function isNotFoundError(err: unknown): boolean {
  const msg = err instanceof Error ? err.message : String(err);
  return /\b404\b|not found/i.test(msg);
}

async function pcm(blob: Blob) {
  if (!blob.size || blob.size > 2000000) throw Error('Try a shorter recording.');
  const decoder = new OfflineAudioContext(1, 1, 16000);
  const audio = await decoder.decodeAudioData(await blob.arrayBuffer());
  const samples = audio.getChannelData(0).subarray(0, 240000);
  return Int16Array.from(samples, x => Math.max(-1, Math.min(1, x)) * 32767).buffer;
}

async function waitForMicReady(stream: MediaStream, signal: AbortSignal) {
  if (typeof window.AudioContext !== 'function') return;
  let ctx: AudioContext | null = null;
  try {
    ctx = new window.AudioContext();
    const source = ctx.createMediaStreamSource(stream);
    const analyser = ctx.createAnalyser();
    analyser.fftSize = 256;
    source.connect(analyser);
    const buf = new Float32Array(analyser.fftSize);
    const deadline = Date.now() + 1500;
    while (!signal.aborted && Date.now() < deadline) {
      analyser.getFloatTimeDomainData(buf);
      if (buf.some(v => Math.abs(v) > 1e-4)) break;
      await new Promise<void>(resolve => {
        const id = window.setTimeout(resolve, 50);
        signal.addEventListener('abort', () => { clearTimeout(id); resolve(); }, { once: true });
      });
    }
  } catch {
    // Fall back to immediate recording if AudioContext probing is unsupported.
  } finally {
    ctx?.close().catch(() => {});
  }
}

function resolveInitialRecommendationHost(initialHost: string): string {
  const saved = readRecommendationHost();
  if (saved) return saved;
  if (!initialHost.trim()) return '';
  try {
    return normalizeRecommendationHost(initialHost);
  } catch {
    return '';
  }
}

export function SavedMixesPanel({
  snapshot,
  cachedMixes,
  onDeleteMix,
  onSubmitTracks,
  busy,
  message,
  onBack,
}: {
  snapshot: CoreSnapshot;
  cachedMixes: CachedMix[];
  onDeleteMix: (id: string) => void;
  onSubmitTracks: (tracks: CachedMixTrack[], mode: QueueSessionMode) => Promise<boolean>;
  busy: string;
  message: string;
  onBack?: () => void;
}) {
  const [selectedMixId, setSelectedMixId] = useState<string | null>(null);
  const [confirmReplace, setConfirmReplace] = useState(false);

  const activeCachedMix = useMemo(
    () => cachedMixes.find(m => m.id === selectedMixId) ?? null,
    [cachedMixes, selectedMixId],
  );

  const cachedMixValidation = useMemo(() => {
    if (!activeCachedMix) return null;
    return validateCachedMix(
      activeCachedMix,
      snapshot.catalog.tracks,
      snapshot.queue.entries.map(e => e.trackId),
    );
  }, [snapshot, activeCachedMix]);

  const smallBtn = 'min-h-9 rounded-lg bg-zinc-800 px-3 text-xs disabled:opacity-50';
  const button = 'min-h-11 rounded-xl bg-zinc-800 px-4 text-sm disabled:opacity-50';

  return (
    <div className="flex flex-col gap-3 w-full text-left">
      <div className="flex items-center justify-between gap-2">
        <p className="text-xs text-zinc-400">
          Reuse cached mixes directly on the NAS even when Windows is offline.
        </p>
        {onBack && (
          <button type="button" className={smallBtn} onClick={onBack}>
            Back
          </button>
        )}
      </div>
      <div className="max-h-72 overflow-y-auto flex flex-col gap-2">
        {cachedMixes.map(mix => {
          const isSelected = mix.id === selectedMixId;
          return (
            <div key={mix.id} className="rounded-xl border border-zinc-800 bg-zinc-900/40 p-3 flex flex-col gap-2">
              <div className="flex items-center justify-between gap-2">
                <button
                  type="button"
                  className="text-left font-medium text-sm text-zinc-100 flex-1"
                  onClick={() => {
                    setSelectedMixId(isSelected ? null : mix.id);
                    setConfirmReplace(false);
                  }}
                >
                  {mix.label}
                  <div className="text-xs text-zinc-400">
                    {mix.tracks.length} tracks{mix.knownSeconds ? ` · ${formatDuration(mix.knownSeconds)}` : ''} · Saved {mix.savedAt.slice(0, 10)}
                  </div>
                </button>
                <button
                  type="button"
                  className={smallBtn}
                  aria-label={`Remove ${mix.label}`}
                  onClick={() => {
                    onDeleteMix(mix.id);
                    if (isSelected) setSelectedMixId(null);
                  }}
                >
                  Remove
                </button>
              </div>
              {isSelected && cachedMixValidation && (
                <div className="flex flex-col gap-2 border-t border-zinc-800 pt-2">
                  {cachedMixValidation.staleTracks.length > 0 && (
                    <p className="text-xs text-amber-300" role="alert">
                      {cachedMixValidation.staleTracks.length} stale track(s) removed from NAS:{' '}
                      {cachedMixValidation.staleTracks.map(t => t.title).join(', ')}.
                    </p>
                  )}
                  {cachedMixValidation.alreadyQueuedIds.length > 0 && (
                    <p className="text-xs text-zinc-400">
                      {cachedMixValidation.alreadyQueuedIds.length} track(s) already in queue (skipped on Add).
                    </p>
                  )}
                  <div className="max-h-36 overflow-y-auto flex flex-col gap-1 text-xs text-zinc-300">
                    {cachedMixValidation.validTracks.map(t => (
                      <div key={t.id}>
                        {t.title}
                        {t.album ? ` · ${t.album}` : ''}
                      </div>
                    ))}
                  </div>
                  {cachedMixValidation.validTracks.length > 0 ? (
                    <div className="flex flex-col gap-2 pt-1">
                      <div className="flex gap-2">
                        <button
                          type="button"
                          className="min-h-11 flex-1 rounded-xl bg-[#D4AF37] text-black text-sm font-semibold disabled:opacity-50"
                          disabled={!!busy || cachedMixValidation.appendableTracks.length === 0}
                          onClick={() => void onSubmitTracks(cachedMixValidation.appendableTracks, 'append')}
                        >
                          Add {cachedMixValidation.appendableTracks.length} to queue
                        </button>
                        <button
                          type="button"
                          className={button}
                          disabled={!!busy}
                          onClick={() => setConfirmReplace(true)}
                        >
                          Replace queue
                        </button>
                      </div>
                      {confirmReplace && (
                        <div className="rounded-xl border border-amber-500/40 bg-amber-950/30 p-3 flex flex-col gap-2 text-xs">
                          <p>
                            Replace the current NAS queue with {cachedMixValidation.validTracks.length} tracks?
                            Current playback will stop.
                          </p>
                          <div className="flex gap-2">
                            <button
                              type="button"
                              className="min-h-10 flex-1 rounded-lg bg-amber-500 text-black font-semibold"
                              disabled={!!busy}
                              onClick={() => void onSubmitTracks(cachedMixValidation.validTracks, 'replace')}
                            >
                              Confirm replace
                            </button>
                            <button type="button" className={smallBtn} onClick={() => setConfirmReplace(false)}>
                              Cancel
                            </button>
                          </div>
                        </div>
                      )}
                    </div>
                  ) : (
                    <p className="text-xs text-zinc-400">No valid tracks remain in this cached mix.</p>
                  )}
                </div>
              )}
            </div>
          );
        })}
      </div>
      {message && (
        <p role="status" className="text-xs text-[#D4AF37]">
          {message}
        </p>
      )}
    </div>
  );
}

export function MusicRequest({
  libraryQuery,
  snapshot,
  enqueue,
  submitSession,
  initialHost = '',
  onApplySearchFilter,
  onOpenSettings,
  onTriggerToast,
}: Props) {
  const localTest = import.meta.env.DEV && import.meta.env.MODE === 'voice-test' && !snapshot;
  const titleId = useId();
  const dialog = useRef<HTMLDialogElement>(null);

  const [host, setHost] = useState(() => resolveInitialRecommendationHost(initialHost));
  const [token, setToken] = useState('');
  const [pair, setPair] = useState<{ library: string; voice: boolean; guided?: boolean }>();
  const [testing, setTesting] = useState(false);
  const [phase, setPhase] = useState<OverlayPhase>('listening');
  const [transcript, setTranscript] = useState('');
  const [message, setMessage] = useState('');
  const [busy, setBusy] = useState('');
  const [choiceResult, setChoiceResult] = useState<Preview | null>(null);
  const [cachedMixes, setCachedMixes] = useState<CachedMix[]>(() =>
    snapshot ? loadCachedMixes(snapshot.libraryId) : [],
  );

  const active = useRef<AbortController | null>(null);
  const recorder = useRef<MediaRecorder | null>(null);
  const timeout = useRef<number | undefined>(undefined);
  const submitCmdRef = useRef<{ key: string; commandId: string } | null>(null);
  const submittingRef = useRef(false);
  const snapshotRef = useRef(snapshot);
  useEffect(() => {
    snapshotRef.current = snapshot;
  }, [snapshot]);

  useEffect(() => {
    if (snapshot) {
      setCachedMixes(loadCachedMixes(snapshot.libraryId));
    } else {
      setCachedMixes([]);
    }
  }, [snapshot?.libraryId]);

  const cancel = useCallback(() => {
    active.current?.abort();
    active.current = null;
    clearTimeout(timeout.current);
    const mic = recorder.current;
    if (mic) {
      mic.onstop = null;
      if (mic.state !== 'inactive') mic.stop();
      mic.stream.getTracks().forEach(t => t.stop());
      recorder.current = null;
    }
    setBusy('');
  }, []);

  // Light-dismiss fallback for browsers without native `<dialog closedby>`
  useEffect(() => {
    const el = dialog.current;
    if (!el || 'closedBy' in HTMLDialogElement.prototype) return;
    let pressedOutside = false;
    const isOutside = (e: PointerEvent) => {
      const r = el.getBoundingClientRect();
      return e.clientX < r.left || e.clientX > r.right || e.clientY < r.top || e.clientY > r.bottom;
    };
    const onDown = (e: PointerEvent) => {
      if (el.open) pressedOutside = isOutside(e);
    };
    const onUp = (e: PointerEvent) => {
      if (el.open && pressedOutside && isOutside(e)) el.close();
      pressedOutside = false;
    };
    el.addEventListener('pointerdown', onDown);
    el.addEventListener('pointerup', onUp);
    return () => {
      el.removeEventListener('pointerdown', onDown);
      el.removeEventListener('pointerup', onUp);
    };
  }, []);

  useEffect(() => {
    const hide = () => {
      if (document.hidden) dialog.current?.close();
    };
    document.addEventListener('visibilitychange', hide);
    return () => {
      document.removeEventListener('visibilitychange', hide);
      cancel();
    };
  }, [cancel]);

  const request = useCallback(
    async (
      path: string,
      signal: AbortSignal,
      body?: string | ArrayBuffer,
      hostOverride?: string,
      extraHeaders?: Record<string, string>,
    ) => {
      const language = readRecommendationVoiceLanguage();
      const voiceHeaders: Record<string, string> = {
        ...((path === 'transcribe' || path === 'voice-query') && language
          ? { 'X-Language': language }
          : {}),
        ...(extraHeaders ?? {}),
      };
      if (!localTest) {
        const targetHost = (hostOverride ?? host).trim();
        let url: URL;
        try {
          url = new URL(targetHost);
        } catch {
          throw Error('Set your Recommendation Engine IP address in Settings.');
        }
        if (url.protocol !== 'https:' || url.href !== url.origin + '/') {
          throw Error('Set your Recommendation Engine IP address in Settings.');
        }
        const data = await postRecommendation<any>(url.origin, path, {
          signal,
          body,
          headers: Object.keys(voiceHeaders).length > 0 ? voiceHeaders : undefined,
          timeoutMs: path === 'pair' ? 15000 : 60000,
        });
        signal.throwIfAborted();
        return data;
      }
      const base = '/voice-local';
      const headers: Record<string, string> = {
        ...voiceHeaders,
        'Content-Type': typeof body === 'string' ? 'application/json' : 'application/octet-stream',
      };
      if (token.trim()) {
        headers.Authorization = 'Bearer ' + token.trim();
      }
      const response = await fetch(base + '/v1/' + path, {
        method: 'POST',
        body,
        signal,
        credentials: 'omit',
        redirect: 'error',
        referrerPolicy: 'no-referrer',
        headers,
      });
      if (response.status >= 500) {
        throw Error('Check that Start-Voice-Test.cmd is running and the model has loaded.');
      }
      const data = await response.json();
      if (!response.ok) throw Error(data.error || 'Check the Windows connection.');
      signal.throwIfAborted();
      return data;
    },
    [host, localTest, token],
  );

  function stableCommandId(mode: QueueSessionMode, trackIds: string[], rev: number): string {
    const key = `${mode}:${rev}:${trackIds.join(',')}`;
    if (submitCmdRef.current?.key === key) {
      return submitCmdRef.current.commandId;
    }
    const commandId = `sess_${Date.now().toString(36)}_${Math.random().toString(36).slice(2, 8)}`;
    submitCmdRef.current = { key, commandId };
    return commandId;
  }

  async function submitTracks(
    tracksToQueue: CachedMixTrack[],
    mode: QueueSessionMode,
    mixLabel?: string,
    asOf?: string,
    targetSeconds?: number,
  ): Promise<boolean> {
    const liveSnap = snapshotRef.current;
    if (!liveSnap || (!submitSession && !enqueue) || submittingRef.current) return false;
    if (!tracksToQueue.length) return false;
    submittingRef.current = true;
    const ids = tracksToQueue.map(t => t.id);
    const commandId = stableCommandId(mode, ids, liveSnap.revision);
    setBusy(mode === 'replace' ? 'Replacing…' : mode === 'play_now' ? 'Playing…' : 'Adding…');
    try {
      let ok = false;
      let errMsg: string | undefined;
      if (submitSession) {
        const res = await submitSession(liveSnap, ids, { mode, commandId });
        ok = res.ok;
        errMsg = res.error;
      } else if (enqueue) {
        ok = await enqueue(liveSnap, ids, { mode, commandId });
      }
      if (ok) {
        if (mixLabel) {
          const knownSeconds = tracksToQueue.reduce((acc, t) => acc + (t.seconds || 0), 0);
          saveCachedMix({
            libraryId: liveSnap.libraryId,
            label: mixLabel,
            asOf: asOf || new Date().toISOString().slice(0, 10),
            knownSeconds,
            targetSeconds,
            tracks: tracksToQueue,
          });
          setCachedMixes(loadCachedMixes(liveSnap.libraryId));
        }
        setMessage(
          mode === 'replace'
            ? `Replaced queue with ${ids.length} track${ids.length === 1 ? '' : 's'}.`
            : mode === 'play_now'
              ? `Playing ${ids.length} track${ids.length === 1 ? '' : 's'}.`
              : `Added ${ids.length} track${ids.length === 1 ? '' : 's'} to queue.`,
        );
        submitCmdRef.current = null;
      } else {
        setMessage(errMsg || 'Queue submission failed. Existing playback preserved.');
      }
      setBusy('');
      return ok;
    } catch (error) {
      setMessage(error instanceof Error ? error.message : 'Queue submission failed.');
      setBusy('');
      return false;
    } finally {
      submittingRef.current = false;
    }
  }

  const finalizeResolution = useCallback(
    async (data: Preview, activePairLib: string, spokenText: string) => {
      const effectiveQuery = (data.transcript || spokenText || libraryQuery || '').trim();
      const allIds = Array.from(
        new Set([
          ...data.results.map(r => r.id),
          ...(data.other_editions ?? []).map(e => e.id),
        ]),
      );

      // Every resolved voice request replaces the active filter in the original search bar.
      if (effectiveQuery && onApplySearchFilter) {
        onApplySearchFilter({
          query: effectiveQuery,
          response: data,
          trackIds: allIds,
          sortBy: 'year_desc',
        });
      }

      const snap = snapshotRef.current;
      if (!snap) {
        dialog.current?.close();
        return;
      }

      const sameLib = (data.library || activePairLib) === snap.libraryId;
      const action: VoiceAction = data.action ?? 'play_now';
      const validated = validateCachedMix(
        { tracks: data.results },
        snap.catalog.tracks,
        snap.queue.entries.map(e => e.trackId),
      );
      const canAuto =
        sameLib &&
        (submitSession || enqueue) &&
        shouldAutoExecutePreview(data) &&
        validated.validTracks.length > 0 &&
        validated.validTracks.length === data.results.length &&
        (action !== 'queue_append' || validated.appendableTracks.length > 0);

      if (canAuto) {
        const prevEntries = [...snap.queue.entries];
        const prevCurrentEntryId = snap.queue.currentEntryId;
        const prevWasPlaying =
          snap.playback.activity === 'playing' || snap.playback.activity === 'loading';
        const targetTracks =
          action === 'queue_append' ? validated.appendableTracks : validated.validTracks;
        const execMode: QueueSessionMode =
          action === 'queue_append' ? 'append' : action === 'play_next' ? 'play_next' : 'play_now';
        const ok = await submitTracks(
          targetTracks,
          execMode,
          data.results.length > 1 ? effectiveQuery || 'Saved mix' : undefined,
          data.as_of,
          data.target_seconds,
        );
        if (ok) {
          const primary = data.results[0];
          const verb =
            action === 'play_now' ? 'Playing' : action === 'play_next' ? 'Playing next' : 'Queued';
          const label =
            data.results.length === 1
              ? `${verb} ${primary.title}${primary.album ? ` · ${primary.album}` : ''}${primary.edition_badge ? ` (${primary.edition_badge})` : ''}`
              : `${verb} ${targetTracks.length} tracks`;
          const restorePrev = () => {
            const latest = snapshotRef.current;
            if (!latest) return;
            const prevIdx = prevEntries.findIndex(e => e.entryId === prevCurrentEntryId);
            const orderedIds =
              prevIdx >= 0
                ? prevEntries.slice(prevIdx).map(e => e.trackId)
                : prevEntries.map(e => e.trackId);
            const uniqueIds = Array.from(new Set(orderedIds));
            if (!uniqueIds.length) return;
            const undoMode: QueueSessionMode = prevWasPlaying ? 'play_now' : 'replace';
            const cmdId = `undo_${Date.now().toString(36)}`;
            if (submitSession) {
              void submitSession(latest, uniqueIds, { mode: undoMode, commandId: cmdId });
            } else if (enqueue) {
              void enqueue(latest, uniqueIds, { mode: undoMode, commandId: cmdId });
            }
          };
          const reopenChoices = () => {
            setChoiceResult(data);
            setTranscript(effectiveQuery);
            setPhase('choices');
            dialog.current?.showModal();
          };
          onTriggerToast?.(label, prevEntries.length > 0 ? restorePrev : undefined, reopenChoices);
        }
      }
      dialog.current?.close();
    },
    [enqueue, libraryQuery, onApplySearchFilter, onTriggerToast, submitSession],
  );

  const handleVoiceAudioReady = useCallback(
    async (audio: ArrayBuffer, signal: AbortSignal) => {
      if (!pair) {
        setMessage('Pair with Recommendation Engine first.');
        setPhase('error');
        return;
      }
      setPhase('understanding');
      setTranscript('');
      setMessage('');
      const snap = snapshotRef.current;
      const sameLib = Boolean(snap && pair.library === snap.libraryId);
      const current = snap?.queue.entries.find(e => e.entryId === snap.queue.currentEntryId);

      let data: Preview;
      let spoken = '';
      try {
        const asr = await request('transcribe', signal, audio);
        signal.throwIfAborted();
        spoken = String(asr.transcript || '').trim();
        if (!spoken) {
          setMessage("Didn't catch that. Tap the mic to try again.");
          setPhase('error');
          return;
        }
        setTranscript(spoken);
        try {
          data = await request(
            'query',
            signal,
            JSON.stringify({
              version: 1,
              text: spoken,
              current: sameLib ? current?.trackId : undefined,
              exclude: [],
            }),
          );
          signal.throwIfAborted();
        } catch (queryErr) {
          if (signal.aborted) return;
          data = {
            library: pair.library,
            as_of: new Date().toISOString().slice(0, 10),
            transcript: spoken,
            action: 'find',
            resolution_mode: 'empty',
            confidence_tier: 'low',
            confidence_score: 0,
            results: [],
            other_editions: [],
            interpretation: {},
            alternatives: [],
            suggestion: queryErr instanceof Error ? queryErr.message : undefined,
          };
        }
      } catch (err) {
        if (signal.aborted) return;
        if (!isNotFoundError(err)) {
          setMessage(err instanceof Error ? err.message : 'Could not process voice request.');
          setPhase('error');
          return;
        }
        const extraHeaders: Record<string, string> = {};
        if (sameLib && current?.trackId) extraHeaders['X-Current-Track'] = current.trackId;
        data = await request('voice-query', signal, audio, undefined, extraHeaders);
        signal.throwIfAborted();
        spoken = String(data.transcript || '').trim();
        if (spoken) setTranscript(spoken);
      }

      await finalizeResolution(data, pair.library, spoken);
    },
    [finalizeResolution, pair, request],
  );

  const voice = useHoldToTalkVoice({
    onAudioReady: handleVoiceAudioReady,
    onError: msg => {
      setMessage(msg);
      setPhase('error');
    },
  });

  const connectAndListen = useCallback(
    async (targetHost: string) => {
      cancel();
      voice.cancel();
      setMessage('');
      setTranscript('');
      setChoiceResult(null);
      setPhase('connecting');
      const ctrl = new AbortController();
      active.current = ctrl;
      try {
        const connection = await request('pair', ctrl.signal, undefined, targetHost);
        if (ctrl.signal.aborted) return;
        active.current = null;
        setPair(connection);
        if (!snapshot) {
          if (!connection.guided) {
            setMessage('Enable guided testing on Windows first.');
            setPhase('error');
            return;
          }
          setTesting(true);
          return;
        }
        if (!connection.voice) {
          setMessage('Voice recognition is disabled on this Recommendation Engine.');
          setPhase('error');
          return;
        }
        setPhase('listening');
        voice.startLatched();
      } catch (error) {
        if (ctrl.signal.aborted) return;
        active.current = null;
        setPair(undefined);
        setMessage(error instanceof Error ? error.message : 'Could not reach Recommendation Engine.');
        setPhase('error');
      }
    },
    [cancel, request, snapshot, voice.cancel, voice.startLatched],
  );

  async function record(accept?: (audio: ArrayBuffer, blob: Blob) => void) {
    cancel();
    setMessage('');
    setBusy('Waiting for microphone…');
    const ctrl = new AbortController();
    active.current = ctrl;
    const signal = ctrl.signal;
    try {
      if (!navigator.mediaDevices?.getUserMedia || !window.MediaRecorder) {
        throw Error('Microphone unavailable.');
      }
      const stream = await navigator.mediaDevices.getUserMedia({ audio: true });
      signal.addEventListener('abort', () => stream.getTracks().forEach(t => t.stop()), { once: true });
      if (signal.aborted) {
        stream.getTracks().forEach(t => t.stop());
        return;
      }
      setBusy('Starting microphone…');
      await waitForMicReady(stream, signal);
      if (signal.aborted) {
        stream.getTracks().forEach(t => t.stop());
        return;
      }
      const mic = new MediaRecorder(stream);
      recorder.current = mic;
      const chunks: Blob[] = [];
      mic.ondataavailable = e => chunks.push(e.data);
      mic.onerror = () => {
        if (!signal.aborted) {
          setMessage('Recording failed.');
          cancel();
        }
      };
      mic.onstop = async () => {
        clearTimeout(timeout.current);
        stream.getTracks().forEach(t => t.stop());
        setBusy(accept ? 'Preparing take…' : 'Transcribing…');
        try {
          const blob = new Blob(chunks, { type: mic.mimeType });
          const audio = await pcm(blob);
          signal.throwIfAborted();
          if (accept) {
            accept(audio, blob);
            cancel();
            return;
          }
          const data = await request('transcribe', signal, audio);
          setTranscript(data.transcript);
          cancel();
        } catch (error) {
          if (!signal.aborted) {
            setMessage(error instanceof Error ? error.message : 'Recording failed.');
            cancel();
          }
        }
      };
      mic.start();
      setBusy('Recording');
      timeout.current = window.setTimeout(() => {
        if (mic.state === 'recording') mic.stop();
      }, 15000);
    } catch (error) {
      if (!signal.aborted) {
        setMessage(error instanceof Error ? error.message : 'Microphone unavailable.');
        cancel();
      }
    }
  }

  const openModal = () => {
    if (snapshot) {
      setCachedMixes(loadCachedMixes(snapshot.libraryId));
    }
    const configuredHost = resolveInitialRecommendationHost(initialHost);
    setHost(configuredHost);
    setMessage('');
    setTranscript('');
    setChoiceResult(null);

    if (!snapshot && pair) setTesting(true);
    dialog.current?.showModal();

    if (snapshot) {
      if (!configuredHost) {
        setPair(undefined);
        setMessage('Set your Recommendation Engine IP address in Settings.');
        setPhase('error');
        return;
      }
      if (pair?.voice) {
        setPhase('listening');
        voice.startLatched();
      } else {
        void connectAndListen(configuredHost);
      }
    }
  };

  return (
    <>
      <button
        type="button"
        aria-label={libraryQuery === undefined ? undefined : 'Ask Cadence by voice'}
        className="min-h-11 min-w-11 text-[#D4AF37] text-sm grid place-items-center"
        onClick={openModal}
      >
        {libraryQuery !== undefined ? (
          <Mic className="h-5 w-5" />
        ) : snapshot ? (
          'Ask Cadence · Voice'
        ) : (
          'Start or resume voice test'
        )}
      </button>

      <dialog
        id="music-request"
        aria-labelledby={titleId}
        ref={dialog}
        {...({ closedby: 'any' } as Record<string, unknown>)}
        onClose={() => {
          cancel();
          voice.cancel();
          setTesting(false);
          setChoiceResult(null);
          setTranscript('');
          setMessage('');
        }}
        className="m-auto w-[92%] max-w-sm rounded-3xl border border-white/[0.08] bg-[#121317] text-zinc-100 p-0 shadow-2xl backdrop:bg-black/75"
      >
        <div className="flex flex-col">
          {/* Minimal Header */}
          <div className="flex items-center justify-between px-5 pt-4 pb-2">
            <h1 id={titleId} className="text-sm font-medium tracking-tight text-zinc-200">
              {snapshot ? 'Ask Cadence' : 'Cadence'}
            </h1>
            <button
              type="button"
              aria-label="Close Ask Cadence"
              onClick={() => dialog.current?.close()}
              className="rounded-full p-2 text-zinc-400 hover:bg-white/[0.08] hover:text-white"
            >
              <X className="h-4 w-4" />
            </button>
          </div>

          <div className="px-6 pt-3 pb-7 flex flex-col items-center text-center min-h-[18.5rem] justify-center">
            {!snapshot && testing ? (
              <GuidedVoiceTest
                request={request}
                record={record}
                recording={!!busy}
                exit={() => {
                  setTesting(false);
                  setMessage('');
                  setPair(undefined);
                  setToken('');
                }}
              />
            ) : !snapshot && localTest ? (
              <div className="flex flex-col gap-3 w-full text-left">
                <p className="text-sm text-zinc-300">
                  Run Start-Voice-Test.cmd on this PC. Paste the temporary voice test token from that window.
                </p>
                <input
                  className="w-full rounded-xl bg-zinc-900 p-3 min-h-12"
                  type="password"
                  autoComplete="off"
                  placeholder="Temporary voice test token"
                  aria-label="Temporary voice test token"
                  disabled={!!busy}
                  value={token}
                  onChange={e => setToken(e.target.value)}
                />
                <button
                  type="button"
                  className="min-h-12 rounded-xl bg-[#D4AF37] text-black font-semibold text-sm disabled:opacity-50"
                  disabled={!token.trim()}
                  onClick={() => void connectAndListen(host)}
                >
                  Pair with Windows
                </button>
                {message && <p role="status" className="text-xs text-amber-300">{message}</p>}
              </div>
            ) : phase === 'saved_mixes' && snapshot ? (
              <SavedMixesPanel
                snapshot={snapshot}
                cachedMixes={cachedMixes}
                busy={busy}
                message={message}
                onDeleteMix={id => setCachedMixes(deleteCachedMix(snapshot.libraryId, id))}
                onSubmitTracks={(tracks, mode) => submitTracks(tracks, mode)}
                onBack={() => setPhase('error')}
              />
            ) : phase === 'connecting' ? (
              <div className="flex flex-col items-center gap-3 py-6" role="status">
                <div className="h-14 w-14 rounded-full bg-[#241F13] flex items-center justify-center text-[#D4AF37]">
                  <RefreshCw className="h-6 w-6 animate-spin" />
                </div>
                <p className="text-sm font-medium text-zinc-200">Connecting…</p>
              </div>
            ) : phase === 'listening' ? (
              <div className="flex flex-col items-center gap-5 w-full">
                <div className="relative flex items-center justify-center h-36 w-36 rounded-full bg-[#1C1A15]">
                  <div className="flex items-center justify-center h-28 w-28 rounded-full bg-[#2A2518]">
                    <svg width="88" height="64" viewBox="0 0 88 64" aria-hidden="true" className="block">
                      {WAVEFORM_BARS.map(bar => (
                        <rect
                          key={bar.x}
                          x={bar.x}
                          y={bar.y}
                          width="4"
                          height={bar.h}
                          rx="2"
                          fill="#D4AF37"
                        />
                      ))}
                    </svg>
                  </div>
                </div>

                <div className="space-y-1">
                  <p className="text-xl font-semibold tracking-tight text-white">Listening...</p>
                  <p className="text-xs text-zinc-400">Tell me what you&apos;d like to hear</p>
                </div>

                <div className="flex flex-col items-center gap-2 pt-1">
                  <button
                    type="button"
                    autoFocus
                    aria-label="Tap to finish"
                    onClick={() => {
                      if (voice.isRecording) {
                        voice.finishRecording();
                      } else {
                        voice.startLatched();
                      }
                    }}
                    className="h-14 w-14 rounded-full bg-[#D4AF37] text-[#111216] active:scale-95 flex items-center justify-center shadow-lg transition-transform"
                  >
                    <Square className="h-4 w-4 stroke-[2.2]" />
                  </button>
                  <span className="text-xs text-zinc-400">Tap to finish</span>
                </div>
              </div>
            ) : phase === 'understanding' ? (
              <div className="flex flex-col items-center gap-5 w-full py-2" role="status">
                <div className="flex items-center justify-center h-16 w-16 rounded-full bg-[#2A2415] text-[#D4AF37]">
                  <Sparkles className="h-7 w-7" />
                </div>

                <div className="space-y-2 max-w-[17rem]">
                  <p className="text-xl font-semibold tracking-tight text-white">
                    Finding your music
                  </p>
                  {transcript && (
                    <p className="text-sm text-zinc-200 leading-snug">
                      &ldquo;{transcript}&rdquo;
                    </p>
                  )}
                  <p className="text-xs text-zinc-400 pt-1">Searching your collection...</p>
                </div>

                <div className="inline-flex items-center gap-1.5 text-xs font-medium text-[#D4AF37] pt-3">
                  <CheckCircle2 className="h-4 w-4" />
                  <span>Voice captured</span>
                </div>
              </div>
            ) : phase === 'choices' && choiceResult ? (
              <div className="w-full text-left flex flex-col gap-3">
                {transcript && (
                  <p className="text-xs text-zinc-400 truncate">
                    Matches for &ldquo;{transcript}&rdquo;
                  </p>
                )}
                <div className="max-h-60 overflow-y-auto flex flex-col gap-1.5">
                  {[...choiceResult.results, ...(choiceResult.other_editions ?? [])].map(t => (
                    <button
                      key={t.id}
                      type="button"
                      disabled={!!busy}
                      onClick={async () => {
                        const ok = await submitTracks([t], 'play_now');
                        if (ok) dialog.current?.close();
                      }}
                      className="w-full flex items-center gap-2.5 rounded-xl border border-white/[0.06] bg-white/[0.03] px-3 py-2.5 text-left disabled:opacity-50"
                    >
                      <Play className="h-3.5 w-3.5 text-[#D4AF37] fill-current shrink-0" />
                      <div className="min-w-0 flex-1">
                        <div className="text-sm font-medium text-zinc-100 truncate">{t.title}</div>
                        <div className="text-[11px] text-zinc-400 truncate">
                          {[t.album, t.edition_badge].filter(Boolean).join(' · ')}
                        </div>
                      </div>
                    </button>
                  ))}
                </div>
              </div>
            ) : (
              <div className="flex flex-col items-center gap-4 py-3 w-full">
                <div className="flex items-center justify-center h-14 w-14 rounded-full bg-[#2A2415] text-[#D4AF37]">
                  <Mic className="h-6 w-6" />
                </div>
                <p role="alert" className="text-sm text-zinc-200 max-w-[16rem] leading-relaxed">
                  {message || 'Could not complete voice request.'}
                </p>
                <div className="flex flex-wrap items-center justify-center gap-2">
                  {pair?.voice && (
                    <button
                      type="button"
                      className="min-h-11 inline-flex items-center gap-1.5 rounded-full bg-[#D4AF37] px-5 text-xs font-semibold text-[#111216]"
                      onClick={() => {
                        setMessage('');
                        setPhase('listening');
                        voice.startLatched();
                      }}
                    >
                      <Mic className="h-3.5 w-3.5" />
                      Tap to try again
                    </button>
                  )}
                  {host && !pair && (
                    <button
                      type="button"
                      className="min-h-11 inline-flex items-center gap-1.5 rounded-full bg-[#D4AF37] px-5 text-xs font-semibold text-[#111216]"
                      onClick={() => void connectAndListen(host)}
                    >
                      <RefreshCw className="h-3.5 w-3.5" />
                      Retry
                    </button>
                  )}
                  {(!host || !pair) && onOpenSettings && (
                    <button
                      type="button"
                      className="min-h-11 inline-flex items-center gap-1.5 rounded-full bg-white/[0.08] px-4 text-xs font-medium text-zinc-100"
                      onClick={() => {
                        dialog.current?.close();
                        onOpenSettings();
                      }}
                    >
                      <Settings className="h-3.5 w-3.5" />
                      Open Settings
                    </button>
                  )}
                  {snapshot && cachedMixes.length > 0 && (
                    <button
                      type="button"
                      className="min-h-11 rounded-full bg-zinc-800 px-4 text-xs font-medium text-zinc-200"
                      onClick={() => setPhase('saved_mixes')}
                    >
                      Saved mixes ({cachedMixes.length})
                    </button>
                  )}
                </div>
              </div>
            )}
          </div>
        </div>
      </dialog>
    </>
  );
}

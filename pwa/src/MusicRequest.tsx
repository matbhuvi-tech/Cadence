import { Mic, Play, Square, ChevronDown } from 'lucide-react';
import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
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
  formatRecommendationHostDisplay,
  normalizeRecommendationHost,
  postRecommendation,
  readRecommendationHost,
} from './services/recommendationSettings';

type VoiceAction = 'play_now' | 'play_next' | 'queue_append' | 'find';
type ConfidenceTier = 'high' | 'medium' | 'low';

type Track = CachedMixTrack & {
  score?: number;
  format?: string | null;
  sample_rate?: number | null;
  bit_depth?: number | null;
  edition_badge?: string;
};
type Preview = {
  library: string;
  as_of: string;
  transcript?: string;
  action?: VoiceAction;
  parse_kind?: string;
  confidence_tier?: ConfidenceTier;
  confidence_score?: number;
  results: Track[];
  other_editions?: Track[];
  little_evidence?: Track[];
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

type Props = {
  snapshot?: CoreSnapshot;
  enqueue?: (snapshot: CoreSnapshot, ids: string[], options?: QueueSessionOptions) => Promise<boolean>;
  submitSession?: (
    snapshot: CoreSnapshot,
    ids: string[],
    options?: QueueSessionOptions
  ) => Promise<QueueSessionResult>;
  initialHost?: string;
  libraryQuery?: string;
  onOpenSettings?: () => void;
  onTriggerToast?: (message: string, onUndo?: () => void, onNotThis?: () => void) => void;
};

const DURATION_PRESETS = [
  { label: '30 min', suffix: '30 minutes' },
  { label: '60 min', suffix: 'one hour' },
  { label: '2 hr', suffix: '2 hours' },
  { label: '3 hr', suffix: '3 hours' },
];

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

function applyDurationPreset(currentText: string, suffix: string): string {
  const cleaned = currentText
    .replace(/\b(?:one hour|an hour|two hours|three hours|[1-6]\s*(?:hours?|hrs?)|\d{1,3}\s*(?:minutes?|mins?))\b/gi, '')
    .replace(/\s+/g, ' ')
    .trim();
  return cleaned ? `${cleaned} ${suffix}` : `mix ${suffix}`;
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

export function MusicRequest({ libraryQuery, snapshot, enqueue, submitSession, initialHost = '', onOpenSettings, onTriggerToast }: Props) {
  const localTest = import.meta.env.DEV && import.meta.env.MODE === 'voice-test' && !snapshot;
  const dialog = useRef<HTMLDialogElement>(null);
  const [host, setHost] = useState(() => resolveInitialRecommendationHost(initialHost));
  const [token, setToken] = useState('');
  const [pair, setPair] = useState<{ library: string; voice: boolean; guided?: boolean }>();
  const [testing, setTesting] = useState(false);
  const [text, setText] = useState('');
  const [language, setLanguage] = useState('');
  const [showLanguagePicker, setShowLanguagePicker] = useState(false);
  const [message, setMessage] = useState('');
  const [busy, setBusy] = useState('');
  const [result, setResult] = useState<Preview>();
  const [showOtherEditions, setShowOtherEditions] = useState(false);
  const [choice, setChoice] = useState('');
  const [revision, setRevision] = useState(-1);
  const [confirmReplace, setConfirmReplace] = useState(false);
  const [feedbackMap, setFeedbackMap] = useState<Record<string, 'favorite' | 'dislike' | 'neutral'>>({});
  const [showLittleEvidence, setShowLittleEvidence] = useState(false);
  const [cachedMixes, setCachedMixes] = useState<CachedMix[]>(() =>
    snapshot ? loadCachedMixes(snapshot.libraryId) : []
  );
  const [selectedMixId, setSelectedMixId] = useState<string | null>(null);
  const [showSavedMixes, setShowSavedMixes] = useState(false);
  const active = useRef<AbortController | null>(null);
  const recorder = useRef<MediaRecorder | null>(null);
  const timeout = useRef<number | undefined>(undefined);
  const submitCmdRef = useRef<{ key: string; commandId: string } | null>(null);
  const submittingRef = useRef(false);
  const snapshotRef = useRef(snapshot);
  useEffect(() => {
    snapshotRef.current = snapshot;
  }, [snapshot]);
  const applyResolvedPreviewRef = useRef<(data: Preview, fromVoice: boolean) => Promise<void>>(
    async () => {},
  );

  useEffect(() => {
    if (snapshot) {
      setCachedMixes(loadCachedMixes(snapshot.libraryId));
    } else {
      setCachedMixes([]);
    }
  }, [snapshot?.libraryId]);

  function cancel() {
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
  }

  useEffect(() => {
    const hide = () => { if (document.hidden) dialog.current?.close(); };
    document.addEventListener('visibilitychange', hide);
    return () => {
      document.removeEventListener('visibilitychange', hide);
      cancel();
    };
  }, []);

  function begin(label: string, keepResult = false) {
    cancel();
    setMessage('');
    if (!keepResult) {
      setResult(undefined);
      setChoice('');
      setConfirmReplace(false);
      setShowLittleEvidence(false);
      submitCmdRef.current = null;
    }
    setBusy(label);
    active.current = new AbortController();
    return active.current.signal;
  }

  async function request(
    path: string,
    signal: AbortSignal,
    body?: string | ArrayBuffer,
    hostOverride?: string,
    extraHeaders?: Record<string, string>,
  ) {
    const voiceHeaders: Record<string, string> = {
      ...((path === 'transcribe' || path === 'voice-query') && language ? { 'X-Language': language } : {}),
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
      method: 'POST', body, signal, credentials: 'omit', redirect: 'error', referrerPolicy: 'no-referrer',
      headers,
    });
    if (response.status >= 500)
      throw Error('Check that Start-Voice-Test.cmd is running and the model has loaded.');
    const data = await response.json();
    if (!response.ok) throw Error(data.error || 'Check the Windows connection.');
    signal.throwIfAborted();
    return data;
  }

  function fail(signal: AbortSignal, error: unknown) {
    if (!signal.aborted) {
      setMessage(error instanceof Error ? error.message : 'Try typing your request.');
      cancel();
    }
  }

  async function autoPair(targetHost: string) {
    if (!targetHost) return;
    const signal = begin('Connecting…');
    try {
      const connection = await request('pair', signal, undefined, targetHost);
      if (!snapshot && !connection.guided) throw Error('Enable guided testing on Windows first.');
      setPair(connection);
      if (!snapshot) setTesting(true);
      cancel();
    } catch (error) {
      fail(signal, error);
    }
  }

  async function applyResolvedPreview(data: Preview, fromVoice: boolean) {
    if (!pair) return;
    if (data.library !== pair.library) throw Error('Library changed. Pair again.');
    if (data.transcript) setText(data.transcript);
    const snap = snapshotRef.current;
    if (!snap) {
      setResult(data);
      setShowOtherEditions(false);
      return;
    }
    setRevision(snap.revision);
    setSelectedMixId(null);
    setShowOtherEditions(false);

    const sameLib = pair.library === snap.libraryId;
    const action: VoiceAction = data.action ?? (fromVoice ? 'play_now' : 'find');
    const tier: ConfidenceTier =
      data.confidence_tier ??
      (data.results.length === 0 ? 'low' : data.choose_one ? 'medium' : 'high');
    const validated = validateCachedMix(
      { tracks: data.results },
      snap.catalog.tracks,
      snap.queue.entries.map(e => e.trackId),
    );
    const canAuto =
      sameLib &&
      (submitSession || enqueue) &&
      tier === 'high' &&
      action !== 'find' &&
      validated.validTracks.length > 0 &&
      validated.validTracks.length === data.results.length &&
      (action !== 'queue_append' || validated.appendableTracks.length > 0);

    if (canAuto) {
      const prevEntries = [...snap.queue.entries];
      const prevCurrentEntryId = snap.queue.currentEntryId;
      const prevWasPlaying = snap.playback.activity === 'playing' || snap.playback.activity === 'loading';
      const targetTracks = action === 'queue_append' ? validated.appendableTracks : validated.validTracks;
      const execMode: QueueSessionMode =
        action === 'queue_append' ? 'append' : action === 'play_next' ? 'play_next' : 'play_now';
      const ok = await submitTracks(
        targetTracks,
        execMode,
        data.results.length > 1 ? (data.transcript || text.trim() || 'Saved mix') : undefined,
        data.as_of,
        data.target_seconds,
      );
      if (ok) {
        const primary = data.results[0];
        const verb = action === 'play_now' ? 'Playing' : action === 'play_next' ? 'Playing next' : 'Queued';
        const label =
          data.results.length === 1
            ? `${verb} ${primary.title}${primary.album ? ` · ${primary.album}` : ''}${primary.edition_badge ? ` (${primary.edition_badge})` : ''}`
            : `${verb} ${targetTracks.length} tracks`;
        const restorePrev = () => {
          const latest = snapshotRef.current;
          if (!latest) return;
          const prevIdx = prevEntries.findIndex(e => e.entryId === prevCurrentEntryId);
          const orderedIds = prevIdx >= 0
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
          setResult(data);
          setShowOtherEditions(Boolean(data.other_editions?.length));
          dialog.current?.showModal();
        };
        if (onTriggerToast) {
          onTriggerToast(label, prevEntries.length > 0 ? restorePrev : undefined, reopenChoices);
          dialog.current?.close();
        } else {
          setMessage(label);
          setResult(data);
        }
        return;
      }
    }
    setResult(data);
  }
  applyResolvedPreviewRef.current = applyResolvedPreview;

  async function preview(overrideText?: string) {
    const queryText = (overrideText ?? text).trim();
    const signal = begin(pair ? 'Matching…' : 'Connecting…');
    try {
      if (!pair) {
        const connection = await request('pair', signal);
        if (!snapshot && !connection.guided) throw Error('Enable guided testing on Windows first.');
        setPair(connection);
        if (!snapshot) setTesting(true);
      } else if (snapshot && queryText) {
        const same = pair.library === snapshot.libraryId;
        const current = snapshot.queue.entries.find(e => e.entryId === snapshot.queue.currentEntryId);
        const data: Preview = await request('query', signal, JSON.stringify({
          version: 1, text: queryText, current: same ? current?.trackId : undefined,
          exclude: same ? snapshot.queue.entries.map(e => e.trackId) : [],
        }));
        await applyResolvedPreview(data, false);
      }
      cancel();
    } catch (error) { fail(signal, error); }
  }

  const handleHoldToTalkAudio = useCallback(async (audio: ArrayBuffer, signal: AbortSignal) => {
    if (!pair) throw Error('Pair with Recommendation Engine first.');
    setBusy('Listening & matching…');
    const snap = snapshotRef.current;
    const sameLib = Boolean(snap && pair.library === snap.libraryId);
    const current = snap?.queue.entries.find(e => e.entryId === snap.queue.currentEntryId);
    const extraHeaders: Record<string, string> = {};
    if (sameLib && current?.trackId) extraHeaders['X-Current-Track'] = current.trackId;
    if (sameLib && snap?.queue.entries.length) {
      extraHeaders['X-Exclude-Tracks'] = JSON.stringify(snap.queue.entries.map(e => e.trackId));
    }
    const data: Preview = await request('voice-query', signal, audio, undefined, extraHeaders);
    setBusy('');
    await applyResolvedPreviewRef.current(data, true);
  }, [pair, host, language, localTest, token]);

  const voice = useHoldToTalkVoice({
    onAudioReady: handleHoldToTalkAudio,
    onError: (msg) => {
      setBusy('');
      setMessage(msg);
    },
  });

  async function sendFeedback(trackId: string, targetPref: 'favorite' | 'dislike') {
    if (!pair) return;
    const currentPref = feedbackMap[trackId] ?? 'neutral';
    const nextPref = currentPref === targetPref ? 'neutral' : targetPref;
    setFeedbackMap(prev => ({ ...prev, [trackId]: nextPref }));
    const controller = new AbortController();
    try {
      await request('feedback', controller.signal, JSON.stringify({
        version: 1,
        track_id: trackId,
        preference: nextPref,
        event_id: `fb_${Date.now().toString(36)}_${trackId}`,
      }));
    } catch (error) {
      setFeedbackMap(prev => ({ ...prev, [trackId]: currentPref }));
      setMessage(error instanceof Error ? error.message : 'Could not save preference.');
    }
  }

  async function record(accept?: (audio: ArrayBuffer, blob: Blob) => void) {
    const signal = begin('Waiting for microphone…');
    try {
      if (!navigator.mediaDevices?.getUserMedia || !window.MediaRecorder)
        throw Error('Microphone unavailable. Type your request instead.');
      const stream = await navigator.mediaDevices.getUserMedia({ audio: true });
      signal.addEventListener('abort', () => stream.getTracks().forEach(t => t.stop()), { once: true });
      if (signal.aborted) { stream.getTracks().forEach(t => t.stop()); return; }
      setBusy('Starting microphone…');
      await waitForMicReady(stream, signal);
      if (signal.aborted) { stream.getTracks().forEach(t => t.stop()); return; }
      const mic = new MediaRecorder(stream);
      recorder.current = mic;
      const chunks: Blob[] = [];
      mic.ondataavailable = e => chunks.push(e.data);
      mic.onerror = () => fail(signal, Error('Recording failed. Type your request.'));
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
          setText(data.transcript);
          setMessage(data.transcript ? 'Check the transcript before previewing.' : 'No speech detected. Try typing.');
          cancel();
        } catch (error) { fail(signal, error); }
      };
      mic.start();
      setBusy('Recording');
      timeout.current = window.setTimeout(() => { if (mic.state === 'recording') mic.stop(); }, 15000);
    } catch (error) { fail(signal, error); }
  }

  function stableCommandId(mode: QueueSessionMode, trackIds: string[], rev: number): string {
    const key = `${mode}:${rev}:${trackIds.join(',')}`;
    if (submitCmdRef.current?.key === key) {
      return submitCmdRef.current.commandId;
    }
    const commandId = `sess_${Date.now().toString(36)}_${Math.random().toString(36).slice(2, 8)}`;
    submitCmdRef.current = { key, commandId };
    return commandId;
  }

  async function submitTracks(tracksToQueue: CachedMixTrack[], mode: QueueSessionMode, mixLabel?: string, asOf?: string, targetSeconds?: number): Promise<boolean> {
    const liveSnap = snapshotRef.current;
    if (!liveSnap || (!submitSession && !enqueue) || submittingRef.current) return false;
    if (!tracksToQueue.length) return false;
    submittingRef.current = true;
    const ids = tracksToQueue.map(t => t.id);
    const commandId = stableCommandId(mode, ids, liveSnap.revision);
    const signal = begin(mode === 'replace' ? 'Replacing…' : mode === 'play_now' ? 'Playing…' : 'Adding…', true);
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
      if (!signal.aborted) {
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
          setConfirmReplace(false);
          setMessage(
            mode === 'replace'
              ? `Replaced queue with ${ids.length} track${ids.length === 1 ? '' : 's'}.`
              : mode === 'play_now'
                ? `Playing ${ids.length} track${ids.length === 1 ? '' : 's'}.`
                : `Added ${ids.length} track${ids.length === 1 ? '' : 's'} to queue.`
          );
          submitCmdRef.current = null;
        } else {
          setMessage(errMsg || 'Queue submission failed. Existing playback preserved.');
        }
        cancel();
      }
      return ok;
    } catch (error) {
      fail(signal, error);
      return false;
    } finally {
      submittingRef.current = false;
    }
  }

  const same = !!snapshot && pair?.library === snapshot.libraryId;
  const selected = result?.results.filter(t => !result.choose_one || choice === t.id) ?? [];

  const liveValidation = useMemo(() => {
    if (!snapshot || !selected.length) {
      return { validTracks: [] as CachedMixTrack[], staleTracks: [] as CachedMixTrack[], alreadyQueuedIds: [] as string[], appendableTracks: [] as CachedMixTrack[] };
    }
    return validateCachedMix(
      { tracks: selected },
      snapshot.catalog.tracks,
      snapshot.queue.entries.map(e => e.trackId)
    );
  }, [snapshot, selected]);

  const activeCachedMix = useMemo(
    () => cachedMixes.find(m => m.id === selectedMixId) ?? null,
    [cachedMixes, selectedMixId]
  );

  const cachedMixValidation = useMemo(() => {
    if (!snapshot || !activeCachedMix) return null;
    return validateCachedMix(
      activeCachedMix,
      snapshot.catalog.tracks,
      snapshot.queue.entries.map(e => e.trackId)
    );
  }, [snapshot, activeCachedMix]);

  const revisionFresh = !!snapshot && revision === snapshot.revision;
  const canSubmitPreview = same && (submitSession || enqueue) && revisionFresh && liveValidation.validTracks.length > 0;
  const canAppendPreview = canSubmitPreview && liveValidation.appendableTracks.length > 0;

  const button = 'min-h-12 rounded-xl bg-zinc-800 px-4 text-sm disabled:opacity-50';
  const smallBtn = 'min-h-9 rounded-lg bg-zinc-800 px-3 text-xs disabled:opacity-50';
  const field = 'w-full rounded-xl bg-zinc-900 p-3 min-h-12';

  return <>
    <button aria-label={libraryQuery === undefined ? undefined : 'Ask for music by text or voice'}
      className="min-h-12 min-w-12 text-[#D4AF37] text-sm" onClick={() => {
      if (libraryQuery !== undefined) setText(libraryQuery);
      if (!snapshot && pair) setTesting(true);
      if (snapshot) setCachedMixes(loadCachedMixes(snapshot.libraryId));
      const configuredHost = resolveInitialRecommendationHost(initialHost);
      setHost(configuredHost);
      dialog.current?.showModal();
      if (!localTest && configuredHost && !pair) {
        void autoPair(configuredHost);
      }
    }}>
      {libraryQuery !== undefined ? <Mic className="mx-auto h-5 w-5"/> : snapshot ? 'Ask for music · Voice or text' : 'Start or resume voice test'}
    </button>
    <dialog id="music-request" aria-label="Ask for music" ref={dialog}
      onClose={() => { cancel(); setTesting(false); setResult(undefined); setText(''); setMessage(''); setConfirmReplace(false); setSelectedMixId(null); }}
      className="m-auto w-[94%] max-w-lg rounded-2xl bg-[#141519] text-zinc-100 p-5 backdrop:bg-black/70">
      <div className="flex flex-col gap-3">
        <div className="flex items-center justify-between">
          <h2 className="text-lg font-semibold">{snapshot ? 'Ask for music' : 'Cadence'}</h2>
          <div className="flex items-center gap-2">
            {!localTest && onOpenSettings && !testing && (
              <button
                type="button"
                className={smallBtn}
                onClick={() => {
                  dialog.current?.close();
                  onOpenSettings();
                }}
              >
                Settings
              </button>
            )}
            {snapshot && cachedMixes.length > 0 && !testing && (
              <button className={smallBtn} onClick={() => { setShowSavedMixes(v => !v); setConfirmReplace(false); }}>
                {showSavedMixes ? 'Back' : `Saved mixes (${cachedMixes.length})`}
              </button>
            )}
            <button className={button} onClick={() => dialog.current?.close()}>Close</button>
          </div>
        </div>

        {showSavedMixes && snapshot ? (
          <div className="flex flex-col gap-3">
            <p className="text-sm text-zinc-400">
              Reuse cached mixes directly on the NAS even when Windows is offline. Tracks are validated against the live NAS library before queueing.
            </p>
            {cachedMixes.map(mix => {
              const isSelected = mix.id === selectedMixId;
              return (
                <div key={mix.id} className="rounded-xl border border-zinc-800 p-3 flex flex-col gap-2">
                  <div className="flex items-center justify-between gap-2">
                    <button
                      className="text-left font-medium text-sm text-zinc-100 flex-1"
                      onClick={() => { setSelectedMixId(isSelected ? null : mix.id); setConfirmReplace(false); setMessage(''); }}
                    >
                      {mix.label}
                      <div className="text-xs text-zinc-400">
                        {mix.tracks.length} tracks{mix.knownSeconds ? ` · ${formatDuration(mix.knownSeconds)}` : ''} · Saved {mix.savedAt.slice(0, 10)}
                      </div>
                    </button>
                    <button
                      className={smallBtn}
                      aria-label={`Remove ${mix.label}`}
                      onClick={() => {
                        setCachedMixes(deleteCachedMix(snapshot.libraryId, mix.id));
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
                          {cachedMixValidation.staleTracks.length} stale track(s) removed from NAS: {cachedMixValidation.staleTracks.map(t => t.title).join(', ')}.
                        </p>
                      )}
                      {cachedMixValidation.alreadyQueuedIds.length > 0 && (
                        <p className="text-xs text-zinc-400">
                          {cachedMixValidation.alreadyQueuedIds.length} track(s) already in queue (skipped on Add).
                        </p>
                      )}
                      <div className="max-h-40 overflow-y-auto flex flex-col gap-1 text-xs text-zinc-300">
                        {cachedMixValidation.validTracks.map(t => (
                          <div key={t.id}>{t.title}{t.album ? ` · ${t.album}` : ''}</div>
                        ))}
                      </div>
                      {cachedMixValidation.validTracks.length > 0 ? (
                        <div className="flex flex-col gap-2 pt-1">
                          <div className="flex gap-2">
                            <button
                              className="min-h-11 flex-1 rounded-xl bg-[#D4AF37] text-black text-sm font-medium disabled:opacity-50"
                              disabled={!!busy || cachedMixValidation.appendableTracks.length === 0}
                              onClick={() => submitTracks(cachedMixValidation.appendableTracks, 'append')}
                            >
                              Add {cachedMixValidation.appendableTracks.length} to queue
                            </button>
                            <button
                              className={button}
                              disabled={!!busy}
                              onClick={() => setConfirmReplace(true)}
                            >
                              Replace queue
                            </button>
                          </div>
                          {confirmReplace && (
                            <div className="rounded-xl border border-amber-500/40 bg-amber-950/30 p-3 flex flex-col gap-2 text-xs">
                              <p>Replace the current NAS queue with {cachedMixValidation.validTracks.length} tracks? Current playback will stop.</p>
                              <div className="flex gap-2">
                                <button
                                  className="min-h-10 flex-1 rounded-lg bg-amber-500 text-black font-medium"
                                  disabled={!!busy}
                                  onClick={() => submitTracks(cachedMixValidation.validTracks, 'replace')}
                                >
                                  Confirm replace
                                </button>
                                <button className={smallBtn} onClick={() => setConfirmReplace(false)}>Cancel</button>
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
            <p role="status" className="text-sm">{message}</p>
          </div>
        ) : testing ? <GuidedVoiceTest request={request} record={record} recording={!!busy}
          exit={() => {
            setTesting(false); setMessage('');
            if (!snapshot) { setPair(undefined); setToken(''); }
          }} /> : !pair ? (
          localTest ? <>
            <p>Run Start-Voice-Test.cmd on this PC. Paste the temporary voice test token from that window.</p>
            <input className={field} type="password" autoComplete="off" placeholder="Temporary voice test token"
              aria-label="Temporary voice test token" disabled={!!busy} value={token} onChange={e => setToken(e.target.value)} />
          </> : !host ? (
            <div className="rounded-xl border border-zinc-800 p-3 flex flex-col gap-2">
              <p className="text-sm text-zinc-200">Set your Recommendation Engine IP address in Settings.</p>
              <p className="text-xs text-zinc-400">Open Settings and enter your Windows Recommendation PC IP address to search by text or voice.</p>
              {onOpenSettings && (
                <button
                  type="button"
                  className={button}
                  onClick={() => {
                    dialog.current?.close();
                    onOpenSettings();
                  }}
                >
                  Open Settings
                </button>
              )}
            </div>
          ) : (
            <div className="rounded-xl border border-zinc-800 p-3 flex flex-col gap-2">
              <p className="text-xs text-zinc-400">
                Recommendation PC: {formatRecommendationHostDisplay(host)}
              </p>
              {!busy && (
                <div className="flex gap-2">
                  <button type="button" className={button} onClick={() => void autoPair(host)}>
                    Retry
                  </button>
                  {onOpenSettings && (
                    <button
                      type="button"
                      className={button}
                      onClick={() => {
                        dialog.current?.close();
                        onOpenSettings();
                      }}
                    >
                      Open Settings
                    </button>
                  )}
                </div>
              )}
            </div>
          )
        ) : <>
          <div className="flex items-center justify-between gap-2 text-sm">
            {same ? pair.library : 'Different library · Preview only'}
            {localTest ? (
              <button className={button} disabled={!!busy} onClick={() => {
                setPair(undefined); setToken(''); setResult(undefined); setText(''); setMessage('');
              }}>Disconnect</button>
            ) : onOpenSettings ? (
              <button className={smallBtn} disabled={!!busy} onClick={() => {
                dialog.current?.close();
                onOpenSettings();
              }}>Change IP</button>
            ) : null}
          </div>
          <textarea className={field} aria-label="Music request" placeholder="Try “eighties duet” or “Rahman mix 2 hours”"
            value={text} maxLength={512} disabled={!!busy}
            onChange={e => { setText(e.target.value); setResult(undefined); setMessage(''); setConfirmReplace(false); }} />
          <div className="flex flex-wrap gap-2" aria-label="Session duration presets">
            {DURATION_PRESETS.map(p => (
              <button
                key={p.label}
                type="button"
                className={smallBtn}
                disabled={!!busy}
                onClick={() => { setText(prev => applyDurationPreset(prev, p.suffix)); setResult(undefined); setMessage(''); }}
              >
                {p.label}
              </button>
            ))}
          </div>
          {pair.voice && !busy && <>
            <div className="flex items-center gap-2">
              <button
                type="button"
                aria-label={
                  voice.mode === 'holding'
                    ? 'Listening… Release to play'
                    : voice.mode === 'latched'
                      ? 'Listening… Tap to finish'
                      : voice.mode === 'starting'
                        ? 'Starting mic…'
                        : 'Hold to talk'
                }
                aria-pressed={voice.isRecording}
                disabled={voice.mode === 'processing'}
                onPointerDown={(e) => { e.preventDefault(); voice.onMicPointerDown(); }}
                onPointerUp={(e) => { e.preventDefault(); voice.onMicPointerUp(); }}
                onPointerCancel={() => voice.cancel()}
                className={`min-h-12 flex-1 rounded-xl px-4 text-sm font-semibold select-none touch-none flex items-center justify-center gap-2 disabled:opacity-50 ${
                  voice.isRecording ? 'bg-amber-400 text-black' : 'bg-[#D4AF37] text-black'
                }`}
              >
                {voice.isRecording ? <Square className="h-4 w-4 fill-current" /> : <Mic className="h-4 w-4" />}
                {voice.mode === 'holding'
                  ? 'Listening… Release to play'
                  : voice.mode === 'latched'
                    ? 'Listening… Tap to finish'
                    : voice.mode === 'starting'
                      ? 'Starting mic…'
                      : 'Hold to talk'}
              </button>
              {voice.isRecording ? (
                <button type="button" className={button} onClick={() => voice.cancel()}>Cancel</button>
              ) : (
                <button
                  type="button"
                  className={smallBtn}
                  aria-expanded={showLanguagePicker}
                  aria-label="Spoken language override"
                  onClick={() => setShowLanguagePicker(v => !v)}
                >
                  <span className="inline-flex items-center gap-1">
                    {language === 'ta' ? 'தமிழ்' : language === 'en' ? 'EN' : 'Auto'}
                    <ChevronDown className="h-3.5 w-3.5" />
                  </span>
                </button>
              )}
            </div>
            {showLanguagePicker && !voice.isRecording && (
              <select className={field} aria-label="Spoken language" value={language}
                onChange={e => setLanguage(e.target.value)}>
                <option value="">Auto · Mixed speech</option>
                <option value="ta">தமிழ்</option>
                <option value="en">English</option>
              </select>
            )}
            {pair.guided && !voice.isRecording && <button className={button} onClick={() => {
              setResult(undefined); setMessage(''); setTesting(true);
            }}>Guided voice test</button>}
          </>}
        </>}

        {!showSavedMixes && (busy ? <div className="flex items-center gap-2" role="status">{busy}
          {busy === 'Recording' && <button className={button} onClick={() => {
            if (recorder.current?.state === 'recording') recorder.current.stop();
          }}>Finish</button>}
          {busy !== 'Adding…' && busy !== 'Replacing…' && busy !== 'Playing…' && <button className={button} onClick={() => { cancel(); voice.cancel(); }}>Cancel</button>}
        </div> : !testing && (pair || localTest) && !voice.isRecording && <button className={button} disabled={pair ? !text.trim() : !token.trim()}
          onClick={() => void preview()}>{pair ? 'Preview' : 'Pair with Windows'}</button>)}

        {!showSavedMixes && <p role="status" className="text-sm">{message}</p>}

        {!showSavedMixes && result && <>
          <div className="text-sm text-zinc-300">
            As of {result.as_of}
            {result.known_seconds ? ` · ${formatDuration(result.known_seconds)}` : ''}
            {result.target_seconds ? ` / ${formatDuration(result.target_seconds)}` : ''}
            {' · '}
            {Object.entries(result.interpretation)
              .filter(([k, v]) => k !== 'exclude' && String(v)).map(([k, v]) => k + ' ' + v).join(' · ')}
          </div>
          {(result.notice || result.suggestion || result.duration_notice) && (
            <p className="text-sm text-amber-200">
              {[result.notice, result.duration_notice, result.suggestion].filter(Boolean).join(' ')}
            </p>
          )}
          {result.alternatives.map(a => <button key={a} className={button}
            onClick={() => { setText(a); void preview(a); }}>Try {a}</button>)}
          {result.choose_one && <p className="text-xs text-zinc-400">Tap a match to play immediately:</p>}
          {liveValidation.staleTracks.length > 0 && (
            <p className="text-sm text-amber-300" role="alert">
              {liveValidation.staleTracks.length} stale track(s) not on NAS: {liveValidation.staleTracks.map(t => t.title).join(', ')}.
            </p>
          )}
          <div className="max-h-60 overflow-y-auto flex flex-col">
            {result.results.map(t => {
              const pref = feedbackMap[t.id] ?? 'neutral';
              const isStale = liveValidation.staleTracks.some(s => s.id === t.id);
              return (
                <div key={t.id} className="min-h-12 border-t border-zinc-800 py-2 flex items-start justify-between gap-2">
                  <button
                    type="button"
                    disabled={!same || isStale || !!busy}
                    onClick={() => void submitTracks([t], 'play_now')}
                    className="flex-1 text-left flex items-start gap-2 disabled:opacity-50"
                  >
                    <Play className="h-4 w-4 text-[#D4AF37] shrink-0 mt-0.5 fill-current" />
                    <div className="min-w-0 flex-1">
                      <div className="flex items-center gap-2 flex-wrap">
                        <span>{t.title}{t.album ? ` · ${t.album}` : ''}</span>
                        {t.edition_badge && (
                          <span className="text-[10px] font-mono px-1.5 py-0.5 rounded bg-amber-500/15 text-[#D4AF37] border border-amber-500/30">
                            {t.edition_badge}
                          </span>
                        )}
                        {isStale && <span className="text-xs text-amber-400">(Stale)</span>}
                      </div>
                      <div className="text-xs text-zinc-400">{t.reasons.join(' · ')}</div>
                    </div>
                  </button>
                  {pair && (
                    <div className="flex items-center gap-1 shrink-0">
                      <button
                        type="button"
                        aria-label={`Favourite ${t.title}`}
                        aria-pressed={pref === 'favorite'}
                        className={`min-h-8 min-w-8 rounded-lg px-2 text-xs ${pref === 'favorite' ? 'bg-[#D4AF37] text-black' : 'bg-zinc-800 text-zinc-300'}`}
                        onClick={() => sendFeedback(t.id, 'favorite')}
                      >
                        ★
                      </button>
                      <button
                        type="button"
                        aria-label={`Less often ${t.title}`}
                        aria-pressed={pref === 'dislike'}
                        className={`min-h-8 min-w-8 rounded-lg px-2 text-xs ${pref === 'dislike' ? 'bg-red-500/80 text-white' : 'bg-zinc-800 text-zinc-300'}`}
                        onClick={() => sendFeedback(t.id, 'dislike')}
                      >
                        −
                      </button>
                    </div>
                  )}
                </div>
              );
            })}
          </div>
          {result.other_editions && result.other_editions.length > 0 && (
            <div className="border-t border-zinc-800 pt-2">
              <button
                type="button"
                className="text-xs text-zinc-400 underline"
                onClick={() => setShowOtherEditions(v => !v)}
              >
                {showOtherEditions ? 'Hide' : 'Show'} other editions ({result.other_editions.length})
              </button>
              {showOtherEditions && (
                <div className="mt-2 flex flex-col gap-1">
                  {result.other_editions.map(ed => (
                    <button
                      key={ed.id}
                      type="button"
                      disabled={!same || !!busy}
                      onClick={() => void submitTracks([ed], 'play_now')}
                      className="text-left text-xs rounded-lg bg-zinc-900 border border-zinc-800 px-3 py-2 flex items-center justify-between gap-2 disabled:opacity-50"
                    >
                      <span className="truncate">{ed.title}{ed.album ? ` · ${ed.album}` : ''}</span>
                      {ed.edition_badge && <span className="font-mono text-[10px] text-[#D4AF37] shrink-0">{ed.edition_badge}</span>}
                    </button>
                  ))}
                </div>
              )}
            </div>
          )}
          {result.little_evidence && result.little_evidence.length > 0 && (
            <div className="border-t border-zinc-800 pt-2">
              <button
                type="button"
                className="text-xs text-zinc-400 underline"
                onClick={() => setShowLittleEvidence(v => !v)}
              >
                {showLittleEvidence ? 'Hide' : 'Show'} tracks with little listening history ({result.little_evidence.length})
              </button>
              {showLittleEvidence && (
                <div className="mt-2 flex flex-col gap-1 text-xs text-zinc-400">
                  {result.little_evidence.map(t => (
                    <div key={t.id}>{t.title}{t.album ? ` · ${t.album}` : ''} — {t.reasons.join(' · ')}</div>
                  ))}
                </div>
              )}
            </div>
          )}
          {same && selected.length > 0 && (canSubmitPreview ? (
            <div className="flex flex-col gap-2">
              <div className="flex gap-2">
                <button
                  className="min-h-12 flex-1 rounded-xl bg-[#D4AF37] text-black font-medium disabled:opacity-50"
                  disabled={!!busy || !canAppendPreview}
                  onClick={() => submitTracks(
                    liveValidation.appendableTracks,
                    'append',
                    text.trim() || 'Saved mix',
                    result.as_of,
                    result.target_seconds
                  )}
                >
                  Add {liveValidation.appendableTracks.length} to queue
                </button>
                <button
                  className={button}
                  disabled={!!busy}
                  onClick={() => setConfirmReplace(true)}
                >
                  Replace queue
                </button>
              </div>
              {confirmReplace && (
                <div className="rounded-xl border border-amber-500/40 bg-amber-950/30 p-3 flex flex-col gap-2 text-xs">
                  <p>Replace the current NAS queue with {liveValidation.validTracks.length} tracks? Current playback will stop.</p>
                  <div className="flex gap-2">
                    <button
                      className="min-h-10 flex-1 rounded-lg bg-amber-500 text-black font-medium"
                      disabled={!!busy}
                      onClick={() => submitTracks(
                        liveValidation.validTracks,
                        'replace',
                        text.trim() || 'Saved mix',
                        result.as_of,
                        result.target_seconds
                      )}
                    >
                      Confirm replace
                    </button>
                    <button className={smallBtn} onClick={() => setConfirmReplace(false)}>Cancel</button>
                  </div>
                </div>
              )}
            </div>
          ) : <p className="text-sm text-zinc-400">Check the library or refresh the preview before queueing.</p>)}
        </>}
      </div>
    </dialog>
  </>;
}

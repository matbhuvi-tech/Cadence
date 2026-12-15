import { useEffect, useRef, useState } from 'react';
import type { CoreSnapshot } from './services/coreRemoteClient';
import { GuidedVoiceTest } from './GuidedVoiceTest';

type Track = { id: string; title: string; album?: string; reasons: string[] };
type Preview = {
  library: string; as_of: string; results: Track[]; interpretation: Record<string, unknown>;
  alternatives: string[]; notice?: string; suggestion?: string; choose_one?: boolean;
};
type Props = {
  snapshot?: CoreSnapshot;
  enqueue?: (snapshot: CoreSnapshot, ids: string[]) => Promise<boolean>;
  initialHost?: string;
};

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

export function MusicRequest({ snapshot, enqueue, initialHost = '' }: Props) {
  const localTest = import.meta.env.DEV && import.meta.env.MODE === 'voice-test' && !snapshot;
  const dialog = useRef<HTMLDialogElement>(null);
  const [host, setHost] = useState(initialHost);
  const [token, setToken] = useState('');
  const [pair, setPair] = useState<{ library: string; voice: boolean; guided?: boolean }>();
  const [testing, setTesting] = useState(false);
  const [text, setText] = useState('');
  const [language, setLanguage] = useState('');
  const [message, setMessage] = useState('');
  const [busy, setBusy] = useState('');
  const [result, setResult] = useState<Preview>();
  const [choice, setChoice] = useState('');
  const [revision, setRevision] = useState(-1);
  const active = useRef<AbortController | null>(null);
  const recorder = useRef<MediaRecorder | null>(null);
  const timeout = useRef<number | undefined>(undefined);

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

  function begin(label: string) {
    cancel();
    setMessage('');
    setResult(undefined);
    setChoice('');
    setBusy(label);
    active.current = new AbortController();
    return active.current.signal;
  }

  async function request(path: string, signal: AbortSignal, body?: string | ArrayBuffer) {
    let base = '/voice-local';
    if (!localTest) {
      const url = new URL(host.trim());
      if (url.protocol !== 'https:' || url.href !== url.origin + '/')
        throw Error('Enter the HTTPS origin of your Windows PC.');
      base = url.origin;
    }
    const response = await fetch(base + '/v1/' + path, {
      method: 'POST', body, signal, credentials: 'omit', redirect: 'error', referrerPolicy: 'no-referrer',
      headers: { Authorization: 'Bearer ' + token.trim(),
        ...(path === 'transcribe' && language ? { 'X-Language': language } : {}),
        'Content-Type': typeof body === 'string' ? 'application/json' : 'application/octet-stream' },
    });
    if (localTest && response.status >= 500)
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

  async function preview() {
    const signal = begin(pair ? 'Searching…' : 'Connecting…');
    try {
      if (!pair) {
        const connection = await request('pair', signal);
        if (!snapshot && !connection.guided) throw Error('Enable guided testing on Windows first.');
        setPair(connection);
        if (!snapshot) setTesting(true);
      } else if (snapshot) {
        const same = pair.library === snapshot.libraryId;
        const current = snapshot.queue.entries.find(e => e.entryId === snapshot.queue.currentEntryId);
        const data: Preview = await request('query', signal, JSON.stringify({
          version: 1, text, current: same ? current?.trackId : undefined,
          exclude: same ? snapshot.queue.entries.map(e => e.trackId) : [],
        }));
        if (data.library !== pair.library) throw Error('Library changed. Pair again.');
        setRevision(snapshot.revision);
        setResult(data);
      }
      cancel();
    } catch (error) { fail(signal, error); }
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

  const same = !!snapshot && pair?.library === snapshot.libraryId;
  const selected = result?.results.filter(t => !result.choose_one || choice === t.id) ?? [];
  const valid = same && enqueue && revision === snapshot.revision && selected.length > 0 &&
    selected.every(t => snapshot.catalog.tracks.some(item => item.id === t.id && item.title === t.title));
  const button = 'min-h-12 rounded-xl bg-zinc-800 px-4 text-sm disabled:opacity-50';
  const field = 'w-full rounded-xl bg-zinc-900 p-3 min-h-12';
  return <>
    <button className="min-h-12 text-[#D4AF37] text-sm" onClick={() => {
      if (!snapshot && pair) setTesting(true);
      dialog.current?.showModal();
    }}>
      {snapshot ? 'Ask for music · Voice or text' : 'Start or resume voice test'}
    </button>
    <dialog id="music-request" aria-label="Ask for music" ref={dialog} onClose={() => { cancel(); setTesting(false); setResult(undefined); setText(''); setMessage(''); }}
      className="m-auto w-[94%] max-w-lg rounded-2xl bg-[#141519] text-zinc-100 p-5 backdrop:bg-black/70">
      <div className="flex flex-col gap-3">
        <div className="flex items-center justify-between"><h2 className="text-lg font-semibold">{snapshot ? 'Ask for music' : 'Cadence'}</h2>
          <button className={button} onClick={() => dialog.current?.close()}>Close</button></div>
        {testing ? <GuidedVoiceTest request={request} record={record} recording={!!busy}
          exit={() => {
            setTesting(false); setMessage('');
            if (!snapshot) { setPair(undefined); setToken(''); }
          }} /> : !pair ? <>
          {localTest ? <p>Run Start-Voice-Test.cmd on this PC. Paste the temporary voice test token from that window.</p> : <>
          <p>Connect directly to your Windows PC. Use a separate query token.</p>
          <input className={field} aria-label="Windows HTTPS address" placeholder="https://music.home:8443"
            disabled={!!busy} value={host} onChange={e => setHost(e.target.value)} />
          </>}
          <input className={field} type="password" autoComplete="off" placeholder={localTest ? 'Temporary voice test token' : 'Windows query token'}
            aria-label={localTest ? 'Temporary voice test token' : 'Windows query token'} disabled={!!busy} value={token} onChange={e => setToken(e.target.value)} />
        </> : <>
          <div className="flex items-center justify-between gap-2 text-sm">
            {same ? pair.library : 'Different library · Preview only'}
            <button className={button} disabled={!!busy} onClick={() => {
              setPair(undefined); setToken(''); setResult(undefined); setText(''); setMessage('');
            }}>Disconnect</button>
          </div>
          <textarea className={field} aria-label="Music request" placeholder="Try “eighties duet”"
            value={text} maxLength={512} disabled={!!busy}
            onChange={e => { setText(e.target.value); setResult(undefined); setMessage(''); }} />
          {pair.voice && !busy && <>
            <select className={field} aria-label="Spoken language" value={language}
              onChange={e => setLanguage(e.target.value)}>
              <option value="">Auto · Mixed speech</option>
              <option value="ta">தமிழ்</option>
              <option value="en">English</option>
            </select>
            <button className={button} onClick={() => record()}>Record up to 15 seconds · Sent to Windows</button>
            {pair.guided && <button className={button} onClick={() => {
              setResult(undefined); setMessage(''); setTesting(true);
            }}>Guided voice test</button>}
          </>}
        </>}
        {busy ? <div className="flex items-center gap-2" role="status">{busy}
          {busy === 'Recording' && <button className={button} onClick={() => {
            if (recorder.current?.state === 'recording') recorder.current.stop();
          }}>Finish</button>}
          {busy !== 'Adding…' && <button className={button} onClick={cancel}>Cancel</button>}
        </div> : !testing && <button className={button} disabled={pair ? !text.trim() : (!localTest && !host) || !token.trim()}
          onClick={preview}>{pair ? 'Preview' : 'Pair with Windows'}</button>}
        <p role="status">{message}</p>
        {result && <>
          <div className="text-sm text-zinc-300">As of {result.as_of} · {Object.entries(result.interpretation)
            .filter(([k,v]) => k !== 'exclude' && String(v)).map(([k,v]) => k + ' ' + v).join(' · ')}</div>
          <p>{result.notice} {result.suggestion}</p>
          {result.alternatives.map(a => <button key={a} className={button}
            onClick={() => { setText(a); setResult(undefined); }}>Try {a}</button>)}
          {result.choose_one && <p>Which recording?</p>}
          {result.results.map(t => <label key={t.id} className="min-h-12 border-t border-zinc-800 pt-2">
            {result.choose_one && <input type="radio" name="track" checked={choice === t.id}
              onChange={() => setChoice(t.id)} />} {t.title} · {t.album}
            <div className="text-sm text-zinc-400">{t.reasons.join(' · ')}</div>
          </label>)}
          {same && selected.length > 0 && (valid ?
            <button className="min-h-12 rounded-xl bg-[#D4AF37] text-black" onClick={async () => {
              const signal = begin('Adding…');
              try {
                const ok = await enqueue(snapshot, selected.map(t => t.id));
                if (!signal.aborted) { setMessage(ok ? 'Added to queue.' : 'Check the queue and preview again.'); cancel(); }
              } catch (error) { fail(signal, error); }
            }}>Add {selected.length} to queue</button> : <p>Check the library and preview again.</p>)}
        </>}
      </div>
    </dialog>
  </>;
}

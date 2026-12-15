import { useEffect, useRef, useState } from 'react';

type Prompt = { id: string; text: string; saved: boolean };
type Session = { configuration: string; version: string; prompts: Prompt[]; personalTest?: boolean };
type Score = { id: string; correct: boolean; exact: boolean; transcript: string; title_ok?: boolean; command_ok?: boolean };
type Props = {
  request: (path: string, signal: AbortSignal, body?: string | ArrayBuffer) => Promise<unknown>;
  record: (accept: (audio: ArrayBuffer, blob: Blob) => void) => void;
  recording: boolean;
  exit: () => void;
};
const languages = { ta: 'Tamil', en: 'English', mixed: 'Mixed' };
const button = 'min-h-12 rounded-xl bg-zinc-800 px-4 text-sm disabled:opacity-40';
const primary = 'min-h-12 rounded-xl bg-[#D4AF37] px-4 font-medium text-black';
const group = (id: string) => id.split('-')[0] as keyof typeof languages;

export function GuidedVoiceTest({ request, record, recording, exit }: Props) {
  const [session, setSession] = useState<Session>();
  const [suite, setSuite] = useState('personal');
  const personal = suite === 'personal';
  const films = suite === 'films';
  const [hint, setHint] = useState('auto');
  const [index, setIndex] = useState(0);
  const [take, setTake] = useState<{ audio: ArrayBuffer; url: string }>();
  const [scores, setScores] = useState<Score[]>([]);
  const [busy, setBusy] = useState('');
  const [error, setError] = useState('');
  const active = useRef<AbortController | null>(null);
  const initialRequest = useRef(request);
  const prompts = session?.prompts ?? [];
  const current = prompts[index];
  const saved = prompts.filter(p => p.saved).length;
  const complete = saved > 0 && saved === prompts.length;

  useEffect(() => {
    const op = new AbortController();
    active.current = op;
    initialRequest.current('test?suite=' + suite, op.signal).then(value => {
      if (op.signal.aborted) return;
      const test = value as Session;
      if (personal && !test.personalTest) {
        setError('Restart Start-Voice-Test.cmd and pair again to load the seven searches.');
        return;
      }
      setIndex(Math.max(0, test.prompts.findIndex(p => !p.saved)));
      setSession(test);
    }).catch(() => { if (!op.signal.aborted) setError('Could not load the test. Reopen to retry.'); });
    return () => active.current?.abort();
  }, [suite, personal]);
  useEffect(() => () => { if (take) URL.revokeObjectURL(take.url); }, [take]);

  async function submit(action: 'save' | 'score') {
    if (!session || busy) return;
    const op = new AbortController();
    active.current = op;
    const path = (p: Prompt) => 'test/' + action + '?' + new URLSearchParams({
      id: p.id, version: session.version, replace: p.saved ? '1' : '0',
      suite, hint,
    });
    setError('');
    setScores([]);
    try {
      if (action === 'save' && take) {
        setBusy('Saving…');
        await request(path(current), op.signal, take.audio);
        op.signal.throwIfAborted();
        const updated = prompts.map(p => p === current ? { ...p, saved: true } : p);
        setSession({ ...session, prompts: updated });
        setTake(undefined);
        const next = updated.findIndex(p => !p.saved);
        if (next >= 0) setIndex(next);
      } else if (action === 'score' && complete) {
        const results: Score[] = [];
        for (const p of prompts) {
          op.signal.throwIfAborted();
          setBusy('Scoring ' + (results.length + 1) + ' of ' + prompts.length);
          const score = await request(path(p), op.signal, '{}') as Score;
          if (score.id !== p.id) throw Error('Prompt mismatch. Reopen the test.');
          results.push(score);
        }
        if (!op.signal.aborted) setScores(results);
      }
    } catch (err) {
      if (!op.signal.aborted) setError(err instanceof Error ? err.message : 'Try again.');
    } finally {
      if (!op.signal.aborted) setBusy('');
    }
  }

  return <>
    <div className="flex items-center justify-between">
      <h3 className="font-semibold">Guided voice test</h3>
      {!recording && <button className={button} onClick={exit}>Exit test</button>}
    </div>
    {error && <p role="alert">{error}</p>}
    {!busy && !recording && !take &&
      <select aria-label="Test set" className={button} value={suite} onChange={event => {
        setSession(undefined); setScores([]); setError(''); setSuite(event.target.value);
        setHint(event.target.value === 'films' ? 'en' : 'auto');
      }}>
        <option value="personal">My 7 searches · Whisper large-v3</option>
        <option value="films">English commands · 10 Tamil film titles</option>
        <option value="original">Original 30 prompts</option>
      </select>}
    {session && current && <>
      {films && <p>Say the command in English and pronounce the film name naturally in Tamil.</p>}
      <div className="text-sm text-zinc-300" role="status">{saved} of {prompts.length} saved on Windows</div>
      <progress className="w-full accent-[#D4AF37]" value={saved} max={prompts.length} />
      {busy ? <>
        <p role="status">{busy}</p>
        {busy.startsWith('Scoring') && <button className={button} onClick={() => {
          active.current?.abort(); setBusy('');
        }}>Stop benchmark</button>}
      </> : scores.length ? <>
        <h3 className="text-xl">{scores.filter(s => s.correct).length} / {scores.length} {personal ? 'searches matched' : 'correct intents'}</h3>
        {films && <p>Film titles {scores.filter(s => s.title_ok).length}/10 · Commands {scores.filter(s => s.command_ok).length}/10 · Hint {hint}</p>}
        <p className="text-sm">{suite === 'original' && 'Target 27 / 30 · '}{personal && 'Hint ' + hint + ' · '}{scores.filter(s => !s.exact).length} transcript differences</p>
        {Object.entries(languages).filter(([key]) => !films || key === 'mixed').map(([key, label]) => {
          const rows = scores.filter(s => group(s.id) === key);
          return <details key={key}>
            <summary className="min-h-12 py-3">{label} · {rows.filter(s => s.correct).length} / {rows.length} correct</summary>
            {rows.map(s => <div key={s.id} className="mb-4 border-t border-zinc-700 py-2">
              <p>{prompts.find(p => p.id === s.id)?.text}</p>
              <p className="text-sm text-zinc-400">{s.transcript || 'No speech recognized'}</p>
              <p className="text-sm">{s.correct ? 'Intent matched' : 'Intent missed'} · {s.exact ? 'Transcript matched' : 'Transcript differs'}</p>
            </div>)}
          </details>;
        })}
        <button className={button} onClick={() => setScores([])}>Review recordings or rerun</button>
      </> : <>
        {complete && !take && !recording && <>
          <p className="text-sm">{session.configuration}</p>
          {(personal || films) && <select className={button} aria-label="Recognition hint" value={hint} onChange={e => setHint(e.target.value)}>
            <option value="en">English hint</option><option value="auto">Auto detect</option><option value="ta">Tamil hint</option>
          </select>}
          <button className={primary} onClick={() => submit('score')}>Run benchmark</button>
        </>}
        <p className="text-sm text-[#D4AF37]">{languages[group(current.id)]} · Prompt {index + 1} of {prompts.length}
          {current.saved && ' · Saved'}</p>
        <p className="text-xl leading-relaxed" lang={group(current.id) === 'mixed' ? undefined : group(current.id)}>
          {current.text}
        </p>
        {!recording && <>
          {take ? <>
            <audio controls className="w-full" src={take.url} />
            <button className={primary} onClick={() => submit('save')}>
              {current.saved ? 'Replace saved take on Windows' : 'Save to Windows'}
            </button>
            <button className={button} onClick={() => setTake(undefined)}>Discard take</button>
          </> : <>
            <p className="text-sm text-zinc-300">Read aloud in up to 15 seconds. Only saved takes go to Windows. They stay there until you delete the files.</p>
            <button className={primary} onClick={() => {
              setError('');
              record((audio, blob) => setTake({ audio, url: URL.createObjectURL(blob) }));
            }}>{current.saved ? 'Record replacement' : 'Record prompt'}</button>
            <div className="flex justify-between">
              <button className={button} disabled={!index} onClick={() => setIndex(index - 1)}>Previous</button>
              <button className={button} disabled={index + 1 === prompts.length} onClick={() => setIndex(index + 1)}>Next</button>
            </div>
          </>}
        </>}
      </>}
    </>}
  </>;
}

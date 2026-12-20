"""Offline Tamil collection analysis. Run with the recommendation venv."""
import argparse
import csv
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import sqlite3
import subprocess
import time
import contextlib
import math

import numpy as np
from audio_embed import (MertExtractor, ClapExtractor, decode_audio_mono,
                         extract_track_with_extractor, trim_silence_bounds,
                         select_excerpt_intervals)
from pilot_passages import MODELS

HERE = Path(__file__).resolve().parent


def _default_source():
    env = os.environ.get("CADENCE_COLLECTION_SOURCE", "").strip()
    if env:
        return env
    marker = HERE / "tamil_collection" / "source-root.json"
    if marker.is_file():
        try:
            val = json.loads(marker.read_text(encoding="utf8"))
            if isinstance(val, str) and val.strip():
                return val.strip()
        except (OSError, ValueError):
            pass
    return None


EXT = {'.wav','.flac','.m4a','.dsf','.dff','.mp3','.aif','.aiff','.alac','.aac','.ape','.wv'}


def save(path, value):
    tmp = path.with_suffix('.tmp')
    with tmp.open("w", encoding="utf8") as f:
        json.dump(value, f, allow_nan=False)
        f.flush()
        os.fsync(f.fileno())
    tmp.replace(path)


def load(path):
    return json.loads(path.read_text(encoding='utf8'))


def metadata(root,t):
    path = root/'audio'/t['file']
    with path.open('rb') as f:
        if hashlib.file_digest(f,'sha256').hexdigest()!=t['sha']:
            raise ValueError('Staged checksum mismatch')
    import av
    with av.open(str(path)) as f:
        tags = {k.lower():v for k,v in f.metadata.items()}
    def date(*names):
        for name in names:
            m = re.search(r'\b(?:19|20)\d\d\b',tags.get(name,''))
            if m:
                return int(m[0])
    p = Path(t['source'])
    y = decode_audio_mono(path,24000)
    if len(y)<8*24000 or not np.isfinite(y).all() or not np.any(y):
        raise ValueError('Silent, invalid or under eight seconds')
    spans = select_excerpt_intervals(*trim_silence_bounds(y,24000))
    if not spans or spans[0][2]-spans[0][1]<8:
        raise ValueError('Insufficient active audio')
    return dict(t,title=tags.get('title') or p.stem,album=tags.get('album') or str(p.parent),
                year=date('originaldate','originalyear'),release_year=date('date','year'),
                windows=[list(s[1:]) for s in spans])


def catalogue_dates():
    db = HERE/'ingest.sqlite3'
    dates = {}
    if db.exists():
        with sqlite3.connect(db.as_uri()+'?mode=ro', uri=True) as con:
            for j, in con.execute('SELECT track_json FROM catalogue_tracks'):
                t = json.loads(j)
                key = identity(t)
                if all(key):
                    dates.setdefault(key,set()).add((t.get('year'),t.get('release_year')))
    return {k: next(iter(v)) for k,v in dates.items() if len(v)==1}


def identity(t):
    album = re.split(r'[([]',t.get('album') or '')[0]
    return tuple(re.sub(r'\W+', '', s.casefold()) for s in (album,t.get('title') or ''))


def score_rows(groups, vectors, albums, years, weights):
    raw = np.array([np.mean([f['timbre']+[f['onsets']] for f in g],0) for g in groups])
    z = (raw-raw.mean(0))/np.maximum(raw.std(0),1e-6)
    tempo = np.array([np.median(v) if (v:=[f['bpm'] for f in g if f['confidence']>=1 and f['bpm']>0]) else 0 for g in groups])
    keys = [{(f['key'],f['mode']) for f in g if f['strength']>=.6} for g in groups]
    valid = np.array([bool(k) for k in keys])
    for start in range(0,len(groups),32):
        cos = [a[start:start+32]@a.T for a in vectors]
        for j in range(len(cos[0])):
            i = start+j
            delta = z-z[i]
            s = 3*np.exp(-np.sqrt(np.mean(delta[:,:-1]**2,1)))+np.exp(-abs(delta[:,-1]))
            w = np.full(len(s),4.)
            if tempo[i]:
                ok = tempo>0
                diff = abs(np.log2(tempo[i]/tempo[ok]))
                s[ok] += np.exp(-4*np.minimum(diff,abs(diff-1)+.12))
                w[ok] += 1
            if keys[i]:
                s += .5*np.array([not keys[i].isdisjoint(k) for k in keys])
                w += .5*valid
            mask = albums != albums[i]
            result = np.zeros(len(s))
            if mask.any():
                from scipy.stats import rankdata
                result[mask] = sum(weight*rankdata(row[mask])/mask.sum() for weight,row in
                                   zip(weights,[cos[0][j],s/w,cos[1][j]]))
            gaps = np.where((years>0)&(years[i]>0),abs(years-years[i]),0)
            result *= 1-np.clip(gaps-15,0,30)*.01
            result[~mask] = 0
            yield result


def rank_collection(root, tracks, passages):
    items,groups,vec = [],[],[[],[]]
    for t in tracks:
        name = t['sha']+'.json'
        data = load(root/'features-v1'/name)
        models = [load(root/m/name) for m in MODELS]
        if passages:
            for k,p in enumerate(data['passages']):
                items.append((t,p['start'],p['end']))
                groups.append([p['features']])
                for arr,m in zip(vec,models):
                    arr.append(m['passages'][k])
        else:
            items.append((t,'',''))
            groups.append(data['track'])
            for arr,m in zip(vec,models):
                arr.append(m['track'])
    years = np.array([t.get('year') or t.get('release_year') or 0 for t,_,_ in items])
    albums = np.array([t['album'].casefold() for t,_,_ in items])
    weights = (.50,.40,.10) if passages else (.45,.30,.25)
    target = root/('interludes.csv' if passages else 'songs.csv')
    tmp = target.with_suffix('.tmp')
    with tmp.open('w',newline='',encoding='utf-8-sig') as f:
        writer = csv.writer(f)
        cols = ['title','album','year','start_s','end_s','source']
        writer.writerow(['seed_'+x for x in cols]+['rank','score']+['match_'+x for x in cols])
        def fields(i):
            t,a,b = items[i]
            return [t['title'],t['album'],years[i] or '',a,b,t['source']]
        if items:
            for i,row in enumerate(score_rows(groups,[np.asarray(v) for v in vec],albums,years,weights)):
                seen = set()
                for j in np.argsort(-row):
                    if row[j]<=0 or len(seen)>=5:
                        break
                    key = items[j][0]['sha']
                    if key in seen:
                        continue
                    seen.add(key)
                    writer.writerow(fields(i)+[len(seen),round(row[j],6)]+fields(j))
    tmp.replace(target)
    print(target,len(items),'queries',int((years>0).sum()),'dated')


GIB = 1024**3

@contextlib.contextmanager
def exclusive(root):
    # OS releases the lock on process termination; never remove the lock file.
    with (root/'run.lock').open('a+b') as f:
        f.seek(0); f.write(b'0'); f.flush(); f.seek(0)
        if os.name == 'nt':
            import msvcrt
            msvcrt.locking(f.fileno(), msvcrt.LK_NBLCK, 1)
        else:
            import fcntl
            fcntl.flock(f, fcntl.LOCK_EX | fcntl.LOCK_NB)
        yield


def scan(source):
    def fail(e): raise e
    rows = []
    for folder, dirs, names in os.walk(source, onerror=fail):
        dirs[:] = [d for d in dirs if not (Path(folder)/d).is_symlink()
                   and not getattr(Path(folder)/d, 'is_junction', lambda: False)()]
        for name in names:
            p = Path(folder)/name
            if name.startswith('.') or p.suffix.lower() not in EXT or p.is_symlink(): continue
            st = p.stat()
            rows.append(dict(source=str(p.relative_to(source)), size=st.st_size, mtime=st.st_mtime_ns))
    if not rows: raise RuntimeError('No source audio found')
    return sorted(rows, key=lambda t:t['source'])


def local_path(root, t):
    name = t.get('file','')
    if not re.fullmatch(r'[0-9a-f]{64}\.[a-z0-9]+', name) or not name.startswith(t.get('sha','')+'.'):
        raise RuntimeError('Unsafe staging filename')
    p = root/'audio'/name
    if p.is_symlink(): raise RuntimeError('Staging symlink refused')
    return p


def used(root):
    return sum(p.stat().st_size for p in (root/'audio').iterdir() if p.is_file())


def reserve(root, args, extra=0):
    if shutil.disk_usage(root).free < args.min_free_gib*GIB + extra:
        raise RuntimeError('Low disk space: stopped safely; resume after freeing space')


def stage_one(root, source, t, args, before_publish=None):
    p = source/t['source']
    if p.is_symlink(): raise RuntimeError('Source symlink refused')
    st = p.stat()
    if (st.st_size,st.st_mtime_ns)!=(t['size'],t['mtime']): raise RuntimeError('Source changed; restart scan')
    if t.get('file'):
        dst = local_path(root,t)
        if dst.is_file() and dst.stat().st_size == t['size']:
            with dst.open('rb') as f:
                if hashlib.file_digest(f,'sha256').hexdigest()==t['sha']: return
    if used(root)+t['size'] > args.stage_quota_gib*GIB:
        raise RuntimeError('Staging quota exceeded; inspect existing audio or increase quota')
    reserve(root,args,t['size'])
    tmp = root/'audio'/'transfer.part'
    h = hashlib.sha256()
    try:
        with p.open('rb') as src, tmp.open('xb') as dst:
            while chunk := src.read(512*1024):
                reserve(root,args,len(chunk))
                if dst.tell()+len(chunk)>t['size']: raise RuntimeError('Source grew during copy')
                start=time.monotonic(); dst.write(chunk); h.update(chunk)
                time.sleep(max(0,len(chunk)/(args.mib_per_sec*1024**2)-(time.monotonic()-start)))
            dst.flush(); os.fsync(dst.fileno())
        st=p.stat()
        if tmp.stat().st_size!=t['size'] or (st.st_size,st.st_mtime_ns)!=(t['size'],t['mtime']):
            raise RuntimeError('Source changed during transfer')
        t.update(sha=h.hexdigest(),file=h.hexdigest()+p.suffix.lower())
        if before_publish: before_publish(t)
        tmp.replace(local_path(root,t))
    finally:
        tmp.unlink(missing_ok=True)


def valid_vector(path, model, spans, n):
    try:
        d=load(path)
        if d['revision']!=model.model_revision or d.get('spans')!=spans or d.get('preproc')!='v1': return False
        a=np.asarray([d['track']]+d['passages'],dtype=np.float32)
        return a.shape==(n+1, {'mert-v1-95m':768,'clap-music':512}[model.model_id]) and bool(np.allclose(np.linalg.norm(a,axis=1),1,atol=1e-5))
    except (OSError,ValueError,KeyError,TypeError): return False


def process(root,args):
    source=Path(args.source).resolve(); root=root.resolve()
    if root==source or root.is_relative_to(source) or source.is_relative_to(root): raise RuntimeError('Source and working directory must be disjoint')
    for sub in ['audio','meta','features-v1',*MODELS]:
        d=root/sub; d.mkdir(exist_ok=True)
        if d.is_symlink() or d.resolve()!=d: raise RuntimeError('Redirected working directory refused')
    (root/'audio'/'transfer.part').unlink(missing_ok=True)
    reserve(root,args)
    marker=root/'source-root.json'
    if marker.exists() and load(marker)!=str(source): raise RuntimeError('Working directory belongs to another source')
    if not marker.exists(): save(marker,str(source))
    graph=HERE/'tamil60'/'voice.pb'
    shutil.copyfile(graph,root/'voice.pb')
    inv=root/'inventory.json'; old={t['source']:t for t in load(inv)} if inv.exists() else {}
    rows=scan(source)
    for t in rows:
        prev=old.get(t['source'],{})
        if all(prev.get(k)==t[k] for k in ('size','mtime')):
            t.update({k:prev[k] for k in ('sha','file') if k in prev})
    # SQLite checkpoint per source revision, independent of staging presence.
    db=sqlite3.connect(root/'progress.sqlite3')
    db.execute('PRAGMA synchronous=FULL')
    db.execute('CREATE TABLE IF NOT EXISTS progress(source TEXT PRIMARY KEY, size INTEGER, mtime INTEGER, payload TEXT, error TEXT)')
    models=[MertExtractor(),ClapExtractor()]
    dates=catalogue_dates(); ready=[]; errors={}; seen=set(); pending=[]
    def checkpoint(t,item=None,error=None):
        with db:
            db.execute('INSERT OR REPLACE INTO progress VALUES(?,?,?,?,?)',(t['source'],t['size'],t['mtime'],json.dumps(item or t),error))
    def outputs(t):
        try:
            item=load(root/'meta'/(t['sha']+'.json')); item.update(t)
            f=load(root/'features-v1'/(t['sha']+'.json'))
            if f['windows']!=item['windows']: return None
            spans=item['windows']+[[p['start'],p['end']] for p in f['passages']]
            if all(valid_vector(root/m.model_id/(t['sha']+'.json'),m,spans,len(f['passages'])) for m in models): return item
        except (OSError,ValueError,KeyError,TypeError): pass
        return None
    def purge(t):
        if t.get('file'): local_path(root,t).unlink(missing_ok=True)
    def finish(t,item):
        checkpoint(t,item); purge(t)
    try:
        for m in models: m.load()
        for t in rows:
            r=db.execute('SELECT payload FROM progress WHERE source=? AND size=? AND mtime=?',(t['source'],t['size'],t['mtime'])).fetchone()
            if r:
                prev=json.loads(r[0]); t.update({k:prev[k] for k in ('sha','file') if k in prev})
            item=outputs(t)
            if item: finish(t,item)
            else: pending.append(t)
        # Existing legacy staged files are processed first, even if already above quota.
        pending.sort(key=lambda t:not(t.get('file') and local_path(root,t).is_file()))
        save(inv,rows)
        for i,t in enumerate(pending,1):
            reserve(root,args)
            stage_one(root,source,t,args,checkpoint); checkpoint(t)
            name=t['sha']+'.json'
            try:
                meta=root/'meta'/name
                if not meta.exists(): save(meta,metadata(root,t))
                item=load(meta); item.update(t)
                feature=root/'features-v1'/name
                if not feature.exists() or load(feature)['windows']!=item['windows']:
                    save(root/'input.json',[item])
                    # Original WSL invocation expects working root beside this script.
                    import shlex
                    subprocess.run(['wsl','-d','Ubuntu-24.04','--','bash','-lc',
                        'TF_CPP_MIN_LOG_LEVEL=3 TF_NUM_INTRAOP_THREADS=4 TF_NUM_INTEROP_THREADS=1 OPENBLAS_NUM_THREADS=1 ~/.cadence-essentia/bin/python essentia_pilot.py '+shlex.quote(root.name)],cwd=HERE,check=True)
                f=load(feature); spans=item['windows']+[[p['start'],p['end']] for p in f['passages']]
                for m in models:
                    reserve(root,args)
                    target=root/m.model_id/name
                    if valid_vector(target,m,spans,len(f['passages'])): continue
                    _,rr,_=extract_track_with_extractor(local_path(root,t),m,[(str(j),a,b) for j,(a,b) in enumerate(spans)])
                    v=np.stack([r[3] for r in rr])
                    if len(v)!=len(spans) or not np.allclose(np.linalg.norm(v,axis=1),1,atol=1e-5): raise ValueError('Invalid excerpt embedding')
                    mean=v[:len(item['windows'])].mean(0)
                    save(target,dict(track=(mean/np.linalg.norm(mean)).tolist(),passages=v[len(item['windows']):].tolist(),revision=m.model_revision,spans=spans,preproc='v1'))
                    if not valid_vector(target,m,spans,len(f['passages'])): raise ValueError('Invalid embedding')
                if not outputs(t): raise ValueError('Incomplete outputs')
                finish(t,item)
            except (ValueError, subprocess.CalledProcessError, Exception) as e:
                if type(e).__name__ != "FFmpegError" and not isinstance(e, (ValueError, subprocess.CalledProcessError)):
                    raise
                message = f"{type(e).__name__}: {e}"
                checkpoint(t, error=message)
                purge(t)
                errors[t['source']] = message
                print(f"[SKIPPED] {t['source']}: {message}", flush=True)
        for t in rows:
            item=outputs(t)
            if not item: errors.setdefault(t['source'],'Incomplete analysis'); continue
            if t['sha'] in seen: errors[t['source']]='Duplicate content'; continue
            seen.add(t['sha']); original,release=dates.get(identity(item),(None,None))
            item['year']=item.get('year') or original; item['release_year']=item.get('release_year') or release
            ready.append(item)
        save(inv,rows); save(root/'errors.json',errors); save(root/'ready.json',ready)
    finally:
        for m in models: m.unload()
        db.close()
    return ready


def main():
    parser=argparse.ArgumentParser(description='Bounded local audio extraction and global ranking')
    parser.add_argument('action',choices=['all','analyse','rank'],default='all',nargs='?')
    parser.add_argument('--source',default=_default_source())
    parser.add_argument('--stage-quota-gib',type=float,default=10)
    parser.add_argument('--min-free-gib',type=float,default=20)
    parser.add_argument('--mib-per-sec',type=int,default=8,choices=range(1,33))
    parser.add_argument('--playback-stopped',action='store_true')
    args=parser.parse_args()
    if not all(math.isfinite(v) and v>0 for v in (args.stage_quota_gib,args.min_free_gib)): parser.error('Storage limits must be positive finite numbers')
    if args.action!='rank' and not args.playback_stopped: parser.error('Stop playback for the entire extraction run; pass --playback-stopped')
    if args.action!='rank' and not args.source: parser.error('Specify --source or set CADENCE_COLLECTION_SOURCE')
    root=HERE/'tamil_collection'; root.mkdir(exist_ok=True)
    if root.resolve()!=root: raise RuntimeError('Redirected root refused')
    with exclusive(root):
        tracks=load(root/'ready.json') if args.action=='rank' else process(root,args)
        if not tracks: raise RuntimeError('No usable tracks')
        if args.action!='analyse':
            for passages in (False,True):
                reserve(root,args); rank_collection(root,tracks,passages)

if __name__=='__main__': main()

"""Offline analysis of verified Windows staging. Run prepare, extract and compare in order."""
import argparse, csv, hashlib, json, sqlite3
from pathlib import Path, PureWindowsPath
import numpy as np


def prepare(root):
    db = sqlite3.connect((root / 'pilot.sqlite3').as_uri() + '?mode=ro', uri=True)
    tracks = json.loads((root / 'selection.json').read_text())
    for t in tracks:
        path, sha = db.execute("SELECT staging_path,file_sha256 FROM audio_staging WHERE track_id=? AND status='verified'", (t['id'],)).fetchone()
        t.pop('path', None)
        t.update(file=PureWindowsPath(path).name, sha=sha)
        t['windows'] = list(db.execute("SELECT DISTINCT start_sec,end_sec FROM audio_embeddings WHERE audio_sha256=? AND excerpt_key!='aggregate' ORDER BY start_sec", (sha,)))
        if len(t['windows']) != 3:
            raise ValueError(t['title'])
        for m in ['mert-v1-95m', 'clap-music']:
            blob, = db.execute("SELECT vector_blob FROM audio_embeddings WHERE audio_sha256=? AND excerpt_key='aggregate' AND model_id=?", (sha,m)).fetchone()
            t[m] = np.frombuffer(blob,np.float32).tolist()
    (root/'input.json').write_text(json.dumps(tracks))


def passages(voice, levels):
    # One score per second, centred on a 3 s musicnn patch.
    sung = np.asarray(voice) >= .65
    quiet = (np.asarray(voice) <= .35) & (np.asarray(levels) > -50)
    starts = np.flatnonzero(np.diff(np.r_[0, quiet, 0]))
    for a,b in starts.reshape(-1,2):
        if b-a >= 8 and sung[max(0,a-45):a].sum() >= 3 and sung[b:b+45].sum() >= 3:
            yield [int(a+1),int(b+1),round(float(1-np.mean(voice[a:b])),4)]


MODELS = ['mert-v1-95m','clap-music']


def read_data(root, partial=False):
    tracks = json.loads((root/'input.json').read_text())
    for t in tracks:
        if partial and not (root/'features-v1'/(t['sha']+'.json')).exists():
            continue
        t.update(json.loads((root/'features-v1'/(t['sha']+'.json')).read_text()))
    return [t for t in tracks if 'passages' in t]


def embed(root):
    from audio_embed import MertExtractor, ClapExtractor, extract_track_with_extractor
    tracks = read_data(root, partial=True)
    for cls in (MertExtractor, ClapExtractor):
        model = cls()
        dest = root/('features-v1/'+model.model_id)
        dest.mkdir(exist_ok=True)
        try:
            for t in tracks:
                spans = [(str(i),p['start'],p['end']) for i,p in enumerate(t['passages'])]
                if not spans:
                    continue
                target = dest/(t['sha']+'.json')
                if target.exists() and json.loads(target.read_text())['spans'] == [list(s) for s in spans]:
                    continue
                _,rows,_ = extract_track_with_extractor(root/'audio'/t['file'],model,spans)
                if len(rows) != len(spans):
                    raise ValueError(t['title'])
                target.write_text(json.dumps(dict(spans=spans,revision=model.model_revision,
                                  vectors=[r[3].tolist() for r in rows]),allow_nan=False))
        finally:
            model.unload()
        print('Finished',model.model_id,flush=True)


def descriptor_scores(groups):
    # Equalise units within this exploratory cohort. Ignore uncertain key and tempo.
    raw = np.array([np.mean([f['timbre']+[f['onsets']] for f in g],0) for g in groups])
    z = (raw-raw.mean(0))/np.maximum(raw.std(0),1e-6)
    delta = z[:,None]-z[None,:]
    score = 3*np.exp(-np.sqrt(np.mean(delta[:,:,:-1]**2,2))) + np.exp(-abs(delta[:,:,-1]))
    weight = np.full(score.shape,4.)
    tempo = [np.median(v) if (v:=[f['bpm'] for f in g if f['confidence']>=1 and f['bpm']>0]) else None for g in groups]
    keys = [{(f['key'],f['mode']) for f in g if f['strength']>=.6} for g in groups]
    for i,a in enumerate(tempo):
        for j,b in enumerate(tempo):
            if a and b:
                diff = abs(np.log2(a/b))
                score[i,j] += np.exp(-4*min(diff,abs(diff-1)+.12))
                weight[i,j] += 1
            if keys[i] and keys[j]:
                score[i,j] += .5*bool(keys[i]&keys[j])
                weight[i,j] += .5
    return score/weight


def rank(scores, albums, ids):
    result = []
    for i,row in enumerate(scores):
        seen = set()
        best = []
        for j in np.argsort(-row):
            if albums[i] == albums[j] or ids[j] in seen:
                continue
            seen.add(ids[j])
            best.append(int(j))
            if len(best)==5:
                break
        result.append(best)
    return result

def year_gap(a,b):
    years = [t.get('year') or t.get('release_year') for t in (a,b)]
    return abs(years[0]-years[1]) if all(years) else ''


def year_factor(a, b):
    """Give original and release years equal weight beyond 15 years."""
    gap = year_gap(a, b)
    if gap == '':
        return 1.
    return 1 - min(.30, max(0, gap - 15) * .01)


def blend(scores, scope, items):
    from scipy.stats import rankdata
    weights = (.45,.30,.25) if scope == 'track' else (.50,.40,.10)
    albums = np.array([x[0]['album'] for x in items])
    mixed = np.zeros_like(scores['Essentia'])
    for i,album in enumerate(albums):
        mask = albums != album
        for name,w in zip([MODELS[0],'Essentia',MODELS[1]],weights):
            mixed[i,mask] += w * rankdata(scores[name][i,mask])/mask.sum()
    factors = np.array([[year_factor(a[0],b[0]) for b in items] for a in items])
    scores['Blend'] = mixed
    scores['Blend + year'] = mixed*factors


def compare(root):
    tracks = read_data(root)
    from audio_embed import decode_audio_mono
    silent = [t for t in tracks if not np.any(decode_audio_mono(root/'audio'/t['file'],16000))]
    summary = dict(attempted=len(tracks), silent=[t['title'] for t in silent])
    tracks = [t for t in tracks if t not in silent]
    with (root/'acoustic_features.csv').open('w',newline='',encoding='utf-8-sig') as out:
        writer = csv.writer(out)
        writer.writerow(['Song','Album','Segment','Start seconds','End seconds','Instrumental score',
                         'BPM','Beat confidence','Key','Mode','Strength','Onsets/s'])
        for t in tracks:
            for (a,b),f in zip(t['windows'],t['track']):
                writer.writerow([t['title'],t['album'],'Excerpt',a,b,'',*list(f.values())[:6]])
            for p in t['passages']:
                writer.writerow([t['title'],t['album'],'Candidate',p['start'],p['end'],p['instrumental'],
                                 *list(p['features'].values())[:6]])
    for scope in ('track','interlude'):
        items = []
        for t in tracks:
            if scope == 'track':
                items.append((t,'',t['track'],[t[m] for m in MODELS]))
            elif t['passages']:
                arrays = [json.loads((root/'features-v1'/m/(t['sha']+'.json')).read_text())['vectors'] for m in MODELS]
                for k,p in enumerate(t['passages']):
                    items.append((t,f"{p['start']}-{p['end']}",[p['features']],[v[k] for v in arrays]))
        albums = [x[0]['album'] for x in items]
        ids = [x[0]['sha'] for x in items]
        stats = dict(queries=len(items),songs=len(set(ids)))
        summary[scope] = stats
        if len(set(albums))<2:
            continue
        scores = {'Essentia':descriptor_scores([x[2] for x in items])}
        for k,m in enumerate(MODELS):
            a = np.array([x[3][k] for x in items])
            if not np.allclose(np.linalg.norm(a,axis=1),1,atol=1e-5):
                raise ValueError(m)
            scores[m] = a@a.T
        blend(scores, scope, items)
        results = {}
        with (root/(scope+'_comparison.csv')).open('w',newline='',encoding='utf-8-sig') as out:
            writer = csv.writer(out)
            writer.writerow(['Seed','Album','Seconds','Method','Rank','Match','Match album','Match seconds','Score','Seed year','Match year','Year gap','Year source'])
            for m,s in scores.items():
                rankings = rank(s,albums,ids)
                results[m] = [[ids[j] for j in js] for js in rankings]
                for i,js in enumerate(rankings):
                    for n,j in enumerate(js,1):
                        writer.writerow([items[i][0]['title'],albums[i],items[i][1],m,n,
                                         items[j][0]['title'],albums[j],items[j][1],round(s[i,j],6),
                                         *[items[k][0].get('year') or items[k][0].get('release_year') for k in (i,j)],
                                         year_gap(items[i][0],items[j][0]),
                                         'original' if items[j][0].get('year') else 'release' if items[j][0].get('release_year') else 'unknown'])
        from itertools import combinations
        for a,b in combinations(results,2):
            pairs = list(zip(results[a],results[b]))
            stats[a+' vs '+b] = dict(same_first=sum(x[0]==y[0] for x,y in pairs),
                shared_top5=round(float(np.mean([len(set(x)&set(y)) for x,y in pairs])),3))
    print(json.dumps(summary,indent=2))
    (root/'comparison.json').write_text(json.dumps(summary,indent=2))


if __name__ == '__main__':
    parser = argparse.ArgumentParser()
    parser.add_argument('action',choices=['prepare','embed','compare'])
    parser.add_argument('root',type=Path)
    args = parser.parse_args()
    globals()[args.action](args.root.resolve())




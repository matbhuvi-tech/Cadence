"""Essentia CPU pass. Run in Linux with essentia-tensorflow==2.1b6.dev1389."""
import hashlib
import json
import sys
from pathlib import Path

import essentia
essentia.log.infoActive = False
essentia.log.warningActive = False
import essentia.standard as es
import numpy as np
from pilot_passages import passages

MODEL = 'b734bca3fc99257cf0088211b44bd36e8a26fbb1f9ce67e1e97d39f188094b0a'


def describe(y):
    bpm, _, confidence, _, _ = es.RhythmExtractor2013()(y)
    key, mode, strength = es.KeyExtractor()(y)
    _, rate = es.OnsetRate()(y)
    window = es.Windowing(type='hann')
    spectrum = es.Spectrum()
    mfcc = es.MFCC()
    frames = np.array([mfcc(spectrum(window(f)))[1][1:] for f in
                       es.FrameGenerator(y, frameSize=2048, hopSize=1024)])
    return dict(bpm=bpm, confidence=confidence, key=key, mode=mode,
                strength=strength, onsets=rate,
                timbre=np.r_[frames.mean(0),frames.std(0)].tolist())


def extract(root):
    graph = root/'voice.pb'
    if hashlib.sha256(graph.read_bytes()).hexdigest() != MODEL:
        raise ValueError('Unexpected voice classifier')
    predict = es.TensorflowPredictMusiCNN(graphFilename=str(graph),
              output='model/Sigmoid', patchHopSize=62, batchSize=32)
    dest = root/'features-v1'
    dest.mkdir(exist_ok=True)
    for i,t in enumerate(json.loads((root/'input.json').read_text())):
        target = dest/(t['sha']+'.json')
        if target.exists() and json.loads(target.read_text())['windows'] == t['windows']:
            continue
        path = root/'audio'/t['file']
        with path.open('rb') as f:
            if hashlib.file_digest(f,'sha256').hexdigest() != t['sha']:
                raise ValueError(path)
        y = es.MonoLoader(filename=str(path),sampleRate=44100)()
        mono = es.Resample(inputSampleRate=44100,outputSampleRate=16000)(y)
        voice = predict(mono)[:,1]
        # 62 hops of 256 samples at 16 kHz. Map patch centres to whole seconds.
        positions = 1.496 + np.arange(len(voice)) * .992
        seconds = np.arange(1,len(mono)//16000-1)
        probs = np.interp(seconds+.5,positions,voice)
        levels = [10*np.log10(1e-12+np.mean(mono[s*16000:(s+1)*16000]**2)) for s in seconds]
        spans = list(passages(probs,levels))
        def features(a,b):
            return describe(y[round(a*44100):round(b*44100)])
        data = dict(windows=t['windows'], track=[features(*w) for w in t['windows']],
                    passages=[dict(start=a,end=b,instrumental=p,features=features(a,b))
                              for a,b,p in spans], voice=probs.tolist())
        tmp = target.with_suffix('.tmp')
        tmp.write_text(json.dumps(data,allow_nan=False))
        tmp.replace(target)
        print(i+1,len(spans),flush=True)


if __name__ == '__main__':
    extract(Path(sys.argv[1]))

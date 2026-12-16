# Comparing track and interlude similarity

Run from the repository root. The offline pilot reads Windows staging and writes derived files beside it. Use a dedicated directory with selection.json and pilot.sqlite3 for one generation, one revision per model and three shared excerpt intervals. Keep audio under audio/ and use the existing recommendation environment with cached MERT and CLAP weights. The prepare step exports the original track vectors and intervals for the Linux pass.

Install essentia-tensorflow==2.1b6.dev1389 in an isolated Python 3.12 Linux environment. Place the [MTG voice classifier](https://essentia.upf.edu/models/classifiers/voice_instrumental/voice_instrumental-musicnn-msd-2.pb) at tamil60/voice.pb under recommendation. The extractor verifies the classifier digest. The following commands use the WSL environment from the pilot.

```powershell
$python = 'recommendation\.venv\Scripts\python.exe'
& $python recommendation/pilot_passages.py prepare recommendation/tamil60
wsl -d Ubuntu-24.04 -- env TF_NUM_INTRAOP_THREADS=4 TF_NUM_INTEROP_THREADS=1 OPENBLAS_NUM_THREADS=1 /tmp/cad60env/bin/python recommendation/essentia_pilot.py recommendation/tamil60
& $python recommendation/pilot_passages.py embed recommendation/tamil60
& $python recommendation/pilot_passages.py compare recommendation/tamil60
& $python recommendation/pilot_listen.py recommendation/tamil60
```

The Linux pass checks audio hashes and saves per-second voice probabilities and descriptors under features-v1. Change the cache directory version in both scripts when changing models, thresholds or preprocessing. The Windows embed pass can process completed files while extraction continues. Rerun it after extraction completes. Keep listen.html beside audio/.

A candidate needs eight consecutive seconds above −50 dB RMS and at most 0.35 voice probability with three seconds of likely singing on each side within 45 seconds. This heuristic can miss short breaks and mistake quiet vocals for instruments. The score is the mean inverse vocal probability. Review the boundaries by ear.

Essentia compares standardized MFCC statistics and onset rates, with additional terms for reliable tempo and tonal agreement. The weights are exploratory. Each neural model uses its own cosine similarity. Each method excludes the seed album and keeps the strongest passage per recording. Recordings with more passages have more chances to match. Agreement counts compare recording identities, even if different passages win. Each candidate contributes one query. These results do not measure listening preference or detection accuracy.


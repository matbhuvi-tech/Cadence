"""One explicitly enabled, resumable voice test on the Windows host."""
import hashlib
import json
from pathlib import Path
from tempfile import NamedTemporaryFile

from engine import ROOT
from evaluate import CASES, score
from film_test import PROMPTS as FILMS, score_film
from personal_test import PROMPTS as PERSONAL, score_personal

PROMPTS = {f"{group}-{i}": text for group, items in CASES.items()
           for i, text in enumerate(items, 1)}
MAX_AUDIO = 16000 * 2 * 15


class GuidedTest:
    def __init__(self, directory, configuration, *, films=False, personal=False):
        self.personal = personal
        self.films = films
        self.prompts = PERSONAL if personal else FILMS if films else PROMPTS
        self.folder = Path(directory).resolve()
        if self.folder.is_relative_to(ROOT.parent.resolve()):
            raise ValueError("Choose a private clip folder outside the repository")
        self.folder.mkdir(mode=0o700, parents=True, exist_ok=True)
        self.configuration = configuration
        self.snapshot = json.loads((ROOT / "fixture.json").read_text("utf8"))
        self.version = hashlib.sha256(json.dumps(self.prompts).encode()).hexdigest()
        marker = self.folder / "cadence-prompts.sha256"
        if not any(self.folder.iterdir()):
            marker.write_text(self.version, encoding="ascii")
        if not marker.is_file() or marker.read_text("ascii") != self.version:
            raise ValueError("Choose an empty folder or resume a matching Cadence voice test")

    def status(self):
        return dict(configuration=self.configuration, version=self.version, prompts=[
            dict(id=k, text=v, saved=(self.folder / f"{k}.pcm").is_file())
            for k, v in self.prompts.items()])

    def clip(self, key):
        if key not in self.prompts:
            raise ValueError("Unknown prompt")
        path = self.folder / f"{key}.pcm"
        if path.is_symlink():
            raise ValueError("Invalid clip path")
        return path

    def save(self, key, data, replace):
        path = self.clip(key)
        if path.exists() and not replace:
            raise ValueError("Take already saved. Reopen the test to replace it.")
        if not 6400 <= len(data) <= MAX_AUDIO or len(data) % 2 or not any(data):
            raise ValueError("Record 0.2 to 15 seconds of speech")
        with NamedTemporaryFile(dir=self.folder, delete=False) as f:
            temp = Path(f.name)
            try:
                f.write(data)
                f.close()
                temp.replace(path)
            finally:
                f.close()
                temp.unlink(missing_ok=True)

    def evaluate(self, key, recognize, hint="en"):
        path = self.clip(key)
        if not path.is_file():
            raise ValueError("Recording missing. Reopen the test.")
        with path.open("rb") as f:
            data = f.read(MAX_AUDIO + 1)
        group = key.split("-")[0]
        if self.personal or self.films:
            if hint not in ("en", "ta", "auto"):
                raise ValueError("Unknown language")
            text = recognize(data, None if hint == "auto" else hint)
            scorer = score_personal if self.personal else score_film
            return dict(id=key, transcript=text, **scorer(key, text))
        text = recognize(data, "ta" if group == "mixed" else group)
        return dict(id=key, transcript=text, **score(self.snapshot, PROMPTS[key], text))

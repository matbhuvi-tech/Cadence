"""Compare live local transcription against 30 typed reference intents."""
import argparse
import json
from pathlib import Path
from time import perf_counter

from engine import ROOT, key
from intent import preview

CASES = {
    "ta": [
        "எண்பதுகளில் இளையராஜா இசையில் எஸ்.பி.பியும் ஜானகியும் பாடிய பாடல்கள்",
        "ரஹ்மான் பாடல்கள்", "ஜானகி பாடல்கள்", "மழை", "எண்பதுகளில் பாடல்கள்",
        "சித்ரா பாடல்கள்", "இளையராஜா பாடல்கள்", "அமைதியான பாடல்கள்",
        "எண்பதுகளில் டூயட்", "ஒரு மணி நேரம் பாடல்கள்",
    ],
    "en": [
        "Find songs by Chitra I haven't played in six months", "eighties duet",
        "find this film Film a", "songs by Yesudas", "Rahman songs",
        "calm songs", "Garden", "songs from 1980 to 1989", "rediscover", "like this one",
    ],
    "mixed": [
        "Rahman songs like this one, ஒரு மணி நேரம்", "SPB பாடல்கள்",
        "சித்ரா songs", "eighties பாடல்கள்", "ஜானகி duets", "calm பாடல்கள்",
        "இளையராஜா songs", "எண்பதுகளில் songs", "ரஹ்மான் songs", "Chitra பாடல்கள்",
    ],
}


def score(snapshot, prompt, text):
    def interpret(text):
        return preview(snapshot, dict(version=1, text=text, current="a"))["interpretation"]

    expected = interpret(prompt)
    try:
        correct = expected == interpret(text)
    except ValueError:
        correct = False
    return dict(exact=key(text.strip(" .,?")) == key(prompt), correct=correct)


def run(recognize, audio, *, show_synthetic=False, mixed_language=None):
    snapshot = json.loads((ROOT / "fixture.json").read_text("utf8"))
    for group, prompts in CASES.items():
        transcription = intent = 0
        start = perf_counter()
        for number, prompt in enumerate(prompts, 1):
            text = recognize(audio(group, number, prompt), mixed_language if group == "mixed" else group)
            if show_synthetic:
                print(group, number, repr(text[:150]), flush=True)
            result = score(snapshot, prompt, text)
            transcription += not result["exact"]
            intent += not result["correct"]
        print(group, "transcript differences", transcription, "intent/entity errors", intent,
              "seconds", round(perf_counter() - start, 2), flush=True)


if __name__ == "__main__":
    from server import isolate, transcriber

    parser = argparse.ArgumentParser()
    parser.add_argument("model", type=Path)
    parser.add_argument("clips", type=Path)
    parser.add_argument("--device", choices=("cpu", "cuda"), default="cpu")
    parser.add_argument("--music-context", action="store_true")
    parser.add_argument("--mixed-language", choices=("ta", "en"))
    parser.add_argument("--mask", type=lambda s: int(s, 0), required=True)
    args = parser.parse_args()
    isolate(args.mask)
    run(transcriber(args.model, args.device, args.music_context),
        lambda group, n, _: (args.clips / f"{group}-{n}.pcm").read_bytes(),
        mixed_language=args.mixed_language)

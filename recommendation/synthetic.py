"""Optional offline eSpeak NG smoke test. Never records or saves audio."""
import argparse
import ctypes as c
from pathlib import Path
import re

from evaluate import run
from server import isolate, transcriber


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("model", type=Path)
    parser.add_argument("--device", choices=("cpu", "cuda"), default="cpu")
    parser.add_argument("--music-context", action="store_true")
    parser.add_argument("--mixed-language", choices=("ta", "en"))
    parser.add_argument("--show-synthetic", action="store_true")
    parser.add_argument("--mask", type=lambda s: int(s, 0), required=True)
    args = parser.parse_args()
    isolate(args.mask)
    import espeakng_loader as loader
    import numpy as np

    lib = loader.load_library()
    rate = lib.espeak_Initialize(2, 0, str(Path(loader.get_data_path()).parent).encode(), 0)
    if rate <= 0:
        raise RuntimeError("Cannot initialize eSpeak")
    chunks = []

    @c.CFUNCTYPE(c.c_int, c.c_void_p, c.c_int, c.c_void_p)
    def callback(ptr, n, events):
        if ptr:
            chunks.append(c.string_at(ptr, n * 2))
        return 0

    lib.espeak_SetSynthCallback(callback)

    def audio(group, number, prompt):
        chunks.clear()
        for part in re.findall(r"[\u0b80-\u0bff .]+|[a-zA-Z0-9 ,\x27.]+", prompt):
            if not part.strip():
                continue
            voice = b"ta" if ord(part.strip()[0]) > 128 else b"en-us"
            raw = part.encode()
            if lib.espeak_SetVoiceByName(voice) or lib.espeak_Synth(
                    raw, c.c_size_t(len(raw) + 1), 0, 1, 0, 1, None, None):
                raise RuntimeError(f"Synthesis failed for {group}-{number}")
        samples = np.frombuffer(b"".join(chunks), dtype="<i2")
        return np.interp(np.arange(0, len(samples), rate / 16000),
                         np.arange(len(samples)), samples).astype("<i2").tobytes()

    run(transcriber(args.model, args.device, args.music_context), audio,
        show_synthetic=args.show_synthetic, mixed_language=args.mixed_language)


if __name__ == "__main__":
    main()

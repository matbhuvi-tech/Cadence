#!/usr/bin/env python3
"""Deterministic calibration test-track generator (stdlib only).

Writes two quiet-tone files with exact, header-verifiable formats:
  * calibration-redbook-44k1-16.wav  (44.1 kHz / 16-bit stereo PCM)
  * calibration-dsd256.dsf           (DSD256 / 11.2896 MHz stereo, 4096-byte blocks)

Content is a -40 dBFS tone (no seed, no randomness) so output bytes are identical
on every machine. The pacer only cares about the byte stream; the tone keeps the
files harmless if played through a real DAC.
Run only while the Cadence engine is idle: it performs ~340 MB of sequential writes.
"""
import argparse
import hashlib
import math
import os
import struct
import sys
import wave
from pathlib import Path

WAV_NAME = "calibration-redbook-44k1-16.wav"
DSF_NAME = "calibration-dsd256.dsf"
DEFAULT_SECONDS = 120
PCM_RATE = 44_100
PCM_TONE_PERIOD = 45          # 980 Hz, integer samples per period
DSD_RATE = 11_289_600         # DSD256 (64 x 176.4 kHz)
DSD_PERIOD_BITS = 11_760      # 960 Hz, multiple of 8
DSD_BLOCK = 4096
AMPLITUDE = 0.01              # -40 dBFS
CHUNK_BLOCKS = 256


def _low_priority():
    try:
        os.nice(10)
    except (AttributeError, OSError):
        pass


def write_wav(path, seconds):
    period = [round(AMPLITUDE * 32767 * math.sin(2 * math.pi * i / PCM_TONE_PERIOD))
              for i in range(PCM_TONE_PERIOD)]
    frame_block = b"".join(struct.pack("<hh", s, s) for s in period)
    frames = PCM_RATE * seconds
    with wave.open(str(path), "wb") as w:
        w.setnchannels(2)
        w.setsampwidth(2)
        w.setframerate(PCM_RATE)
        done = 0
        per_block = PCM_TONE_PERIOD
        reps = 1000
        while done < frames:
            n = min(reps * per_block, frames - done)
            full, rest = divmod(n, per_block)
            w.writeframes(frame_block * full + frame_block[: rest * 4])
            done += n


def _dsd_period_bytes():
    """One period of a 2nd-order sigma-delta bitstream (MSB-first within each DSF byte is
    NOT used: DSF is LSB-first, so bits are packed LSB-first)."""
    amp = AMPLITUDE
    i1 = i2 = 0.0
    out = bytearray()
    bits = []
    # Settle modulator for 3 periods, keep the 4th.
    for p in range(4):
        bits = []
        for n in range(DSD_PERIOD_BITS):
            x = amp * math.sin(2 * math.pi * n / DSD_PERIOD_BITS)
            y = 1.0 if i2 >= 0 else -1.0
            i1 += x - y
            i2 += i1 - y
            bits.append(1 if y > 0 else 0)
    for b in range(0, DSD_PERIOD_BITS, 8):
        byte = 0
        for k in range(8):
            byte |= bits[b + k] << k  # LSB-first
        out.append(byte)
    return bytes(out)


def dsf_layout(seconds):
    samples = DSD_RATE * seconds                      # bits per channel
    bytes_per_ch = (samples + 7) // 8
    blocks = (bytes_per_ch + DSD_BLOCK - 1) // DSD_BLOCK
    data_payload = blocks * DSD_BLOCK * 2
    return samples, blocks, data_payload


def write_dsf(path, seconds):
    samples, blocks, payload = dsf_layout(seconds)
    data_chunk = 12 + payload
    total = 28 + 52 + data_chunk
    header = b"DSD " + struct.pack("<QQQ", 28, total, 0)
    header += b"fmt " + struct.pack("<QIIIIIIQII", 52, 1, 0, 2, 2, DSD_RATE, 1, samples, DSD_BLOCK, 0)
    header += b"data" + struct.pack("<Q", data_chunk)
    assert len(header) == 92
    period = _dsd_period_bytes()
    reps = DSD_BLOCK  # lcm(1470, 4096) / 1470 = 2048; tile enough to index freely
    tiled = period * (2048 * 2)
    tiled_len = len(period) * 2048
    with open(path, "wb") as f:
        f.write(header)
        pos = 0
        for start in range(0, blocks, CHUNK_BLOCKS):
            buf = bytearray()
            for _ in range(min(CHUNK_BLOCKS, blocks - start)):
                off = pos % tiled_len
                blk = tiled[off:off + DSD_BLOCK]
                buf += blk + blk  # L then R, identical content
                pos += DSD_BLOCK
            f.write(buf)


def sha256(path):
    h = hashlib.sha256()
    with open(path, "rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def verify_wav(path, seconds):
    with wave.open(str(path), "rb") as w:
        if (w.getnchannels(), w.getsampwidth(), w.getframerate()) != (2, 2, PCM_RATE):
            raise ValueError(f"{path.name}: not 44.1 kHz/16-bit stereo")
        if w.getnframes() != PCM_RATE * seconds:
            raise ValueError(f"{path.name}: wrong duration")


def verify_dsf(path, seconds):
    samples, blocks, payload = dsf_layout(seconds)
    with open(path, "rb") as f:
        head = f.read(92)
    if len(head) < 92 or head[0:4] != b"DSD " or head[28:32] != b"fmt " or head[80:84] != b"data":
        raise ValueError(f"{path.name}: invalid DSF header")
    rate = struct.unpack_from("<I", head, 56)[0]
    channels = struct.unpack_from("<I", head, 52)[0]
    count = struct.unpack_from("<Q", head, 64)[0]
    if (rate, channels, count) != (DSD_RATE, 2, samples):
        raise ValueError(f"{path.name}: format mismatch (rate={rate}, ch={channels})")
    if path.stat().st_size != 92 + payload:
        raise ValueError(f"{path.name}: unexpected size")


def read_checksums(path):
    result = {}
    if path.is_file():
        for line in path.read_text(encoding="utf-8").splitlines():
            parts = line.split()
            if len(parts) == 2 and not line.startswith("#"):
                result[parts[1]] = parts[0]
    return result


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--out-dir", type=Path, required=True)
    ap.add_argument("--seconds", type=int, default=DEFAULT_SECONDS, help="default 120; checksums only apply at 120")
    ap.add_argument("--checksums", type=Path, default=Path(__file__).with_name("checksums.txt"))
    ap.add_argument("--verify-only", action="store_true")
    args = ap.parse_args(argv)
    if args.seconds < 1:
        print("--seconds must be positive", file=sys.stderr)
        return 2
    expected = read_checksums(args.checksums) if args.seconds == DEFAULT_SECONDS else {}
    _low_priority()
    args.out_dir.mkdir(parents=True, exist_ok=True)
    jobs = [(WAV_NAME, write_wav, verify_wav), (DSF_NAME, write_dsf, verify_dsf)]
    try:
        for name, writer, verifier in jobs:
            path = args.out_dir / name
            if path.exists():
                if sha256(path) == expected.get(name):
                    print(f"{name}: already present, checksum matches")
                    continue
                if not args.verify_only:
                    print(f"{name}: exists with different content; refusing to overwrite", file=sys.stderr)
                    return 1
            if args.verify_only:
                if not path.exists():
                    print(f"{name}: missing", file=sys.stderr)
                    return 1
            else:
                tmp = path.with_suffix(path.suffix + ".part")
                writer(tmp, args.seconds)
                verifier(tmp, args.seconds)
                tmp.replace(path)
            verifier(path, args.seconds)
            digest = sha256(path)
            if name in expected and digest != expected[name]:
                print(f"{name}: SHA-256 mismatch ({digest})", file=sys.stderr)
                return 1
            print(f"{name}: OK {digest}")
        return 0
    except (OSError, ValueError) as exc:
        print(f"Generation failed: {exc}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    sys.exit(main())

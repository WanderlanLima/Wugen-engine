#!/usr/bin/env python3
"""Cut the sounds the fight plays (crates/app/src/sfx.rs) out of BEYOND
JUMP's VP_FX.snd: mono, evened out in loudness, as a smaller .snd.

    python3 scripts/fight_sounds.py VP_FX.snd /tmp/fight.snd
    rugen sound-pack /tmp/fight.snd motif/sound/fight.rgsnd
"""
import array
import pathlib
import re
import struct
import sys

TARGET = 0.16  # RMS of the loudest stretch
PEAK = 0.95


def wanted():
    src = pathlib.Path(__file__).parent.parent / "crates/app/src/sfx.rs"
    text = src.read_text().split("#[cfg(test)]")[0]
    return {(int(g), int(n)) for g, n in re.findall(r"\((\d+), (\d+)\)", text)}


def mono(wav):
    """A PCM WAV as (rate, floats)."""
    at, fmt, data = 12, None, b""
    while at + 8 <= len(wav):
        tag, size = wav[at : at + 4], struct.unpack("<I", wav[at + 4 : at + 8])[0]
        body = wav[at + 8 : at + 8 + size]
        if tag == b"fmt ":
            fmt = struct.unpack("<HHIIHH", body[:16])
        elif tag == b"data":
            data = body
        at += 8 + size + (size & 1)
    _, ch, rate, _, _, bits = fmt
    if bits == 24:
        # the low byte is below what is kept
        data = b"".join(data[i + 1 : i + 3] for i in range(0, len(data) - 2, 3))
    elif bits == 8:
        data = array.array("h", ((b - 128) << 8 for b in data)).tobytes()
    elif bits != 16:
        raise SystemExit(f"{bits} bits")
    pcm = array.array("h", data[: len(data) // 2 * 2])
    if ch == 2:
        return rate, [(a + b) / 65536 for a, b in zip(pcm[::2], pcm[1::2])]
    return rate, [a / 32768 for a in pcm]


def even(rate, x):
    win = rate * 2 // 5
    loud = max(
        (sum(v * v for v in x[i : i + win]) / max(len(x[i : i + win]), 1)) ** 0.5
        for i in range(0, max(len(x), 1), win)
    )
    top = max(map(abs, x), default=0)
    k = min(TARGET / max(loud, 1e-6), PEAK / max(top, 1e-6))
    return array.array("h", (int(v * k * 32767) for v in x)).tobytes()


def main():
    raw = pathlib.Path(sys.argv[1]).read_bytes()
    count, at = struct.unpack("<II", raw[16:24])
    keep, out = wanted(), []
    for _ in range(count):
        nxt, size, g, n = struct.unpack("<IIii", raw[at : at + 16])
        if (g, n) in keep:
            keep.discard((g, n))
            rate, x = mono(raw[at + 16 : at + 16 + size])
            pcm = even(rate, x)
            head = b"RIFF" + struct.pack("<I", 36 + len(pcm)) + b"WAVEfmt "
            head += struct.pack("<IHHIIHH", 16, 1, 1, rate, rate * 2, 2, 16)
            out.append((g, n, head + b"data" + struct.pack("<I", len(pcm)) + pcm))
        if not nxt:
            break
        at = nxt
    if keep:
        raise SystemExit(f"not in the file: {sorted(keep)}")
    buf = bytearray(raw[:16] + struct.pack("<II", len(out), 512)).ljust(512, b"\0")
    for i, (g, n, wav) in enumerate(out):
        nxt = 0 if i + 1 == len(out) else len(buf) + 16 + len(wav)
        buf += struct.pack("<IIii", nxt, len(wav), g, n) + wav
    pathlib.Path(sys.argv[2]).write_bytes(buf)
    print(f"{len(out)} sounds, {len(buf) >> 10} KB")


main()

"""Pack CMUdict into the table that crates/voice reads words from.

python3 scripts/voice_words.py cmudict.dict crates/voice/voices/english.words

Words are sorted and share the start of the word before them. Each entry is
one byte for the shared length and the length of the rest, the rest, and one
byte per sound. The last sound has its high bit set.
"""
import re
import sys

VOWELS = "aa ae ah ao aw ax ay eh er ey ih iy ow oy uh uw".split()
CONSONANTS = "b ch d dh f g hh jh k l m n ng p r s sh t th v w y z zh".split()
CODES = [v + s for v in VOWELS for s in "012"] + CONSONANTS
EVERY = 64
EXTRA = {
    "ooh": "UW1", "ooo": "UW1", "aah": "AA1", "mm": "M", "mmm": "M",
    "la": "L AA1", "na": "N AA1", "da": "D AA1", "doo": "D UW1",
}


def main(source, target):
    words = {}
    for line in open(source, encoding="utf-8"):
        fields = line.split("#")[0].split()
        # The first pronunciation is the usual one.
        if fields and re.fullmatch(r"[a-z][a-z']*", fields[0]):
            words.setdefault(fields[0], fields[1:])
    words.update({word: sounds.split() for word, sounds in EXTRA.items()})
    out = bytearray(b"LWORDS1\0")
    out += bytes([len(CODES)]) + "".join(c + "\0" for c in CODES).encode()
    previous = ""
    kept = 0
    for word in sorted(words):
        shared = 0
        if kept % EVERY:
            while shared < min(15, len(word), len(previous)) and word[shared] == previous[shared]:
                shared += 1
        rest = word[shared:]
        if len(rest) > 15:
            continue
        sounds = []
        for sound in words[word]:
            sound = sound.lower()
            sounds.append(CODES.index("ax0" if sound == "ah0" else sound))
        sounds[-1] |= 0x80
        out += bytes([shared << 4 | len(rest)]) + rest.encode() + bytes(sounds)
        previous = word
        kept += 1
    open(target, "wb").write(out)
    print(f"{kept} words, {len(out) / 1e6:.2f} MB")


if __name__ == "__main__":
    main(*sys.argv[1:])

# Vocal engine: pitch correction and voice shaping for a recorded voice

A recorded vocal take becomes editable: fix its pitch by note, bend it to a
scale, and change the voice itself (formants, breath, effort, perceived
gender). Every control can change over time. It works from `.lace` source and
from the DAW, and both drive the same engine.

## What the literature says we can use

| Need | Choice | Why |
|---|---|---|
| Pitch of each frame | pYIN (Mauch & Dixon 2014), written from the paper | Best non-neural tracker for a clean voice. Gives a voiced probability, so no separate voicing detector. The reference plugin is GPL, so nothing is ported from it. |
| Notes from the pitch track | Median pitch per note, as Tony and pYIN do | A median ignores vibrato and slides. |
| Moving pitch | Pitch-synchronous overlap-add (TD-PSOLA, Moulines & Charpentier 1990) | Keeps the recorded waveform. With no edit the output equals the input. A vocoder such as WORLD colours the sound even at zero shift (Liu & Akama 2026). |
| Moving formants | Warp the spectral envelope of each frame: `E(f / scale) / E(f)` | Keeps the pitch and the harmonics where PSOLA put them. One number per frame. Works on frames with no pitch too. |
| Gender | Formants and pitch together | Sex and age judgements rest about equally on pitch and vocal tract length (Smith & Patterson 2005). Formants differ by roughly 15 to 20 percent, pitch by an octave. |
| Breath | Noise shaped by the voice's own spectrum | Whisper is the same vocal tract with a noise source. |
| Effort | Spectral tilt | The cheap stand-in for the glottal `Rd` parameter (Degottex). |

Left for later, with the reason:

- **Neural pitch tracker (FCPE, MIT).** More robust on noisy takes. Needs ONNX
  Runtime in the app bundle. pYIN is enough for a clean take.
- **Voice conversion to another singer.** Every pretrained singing vocoder
  found is non-commercial (OpenVPI NSF-HiFiGAN) or GPL (Seed-VC). RVC-style
  models are MIT but need training per voice.
- **Timing edits per note**, **following a written melody**, **removing
  breath**, **live preview while recording**.

## Shape

```text
crates/vocal            lovelace-vocal, no dependency on the language
  analysis/             audio            -> Analysis   (pitch per frame, notes)
  plan/                 Analysis + edit  -> Plan       (target pitch, formant, breath, tension per frame)
  render/               audio + Plan     -> audio
  scale.rs, curve.rs    Key, Scale, Curve
  testing.rs            a synthetic singer with known pitch and formants

src/audio/vocal.rs      SampleData in, SampleData out, with a cache
src/vm/dispatch.rs      the `vocal(...)` native
daw/src-tauri           the `vocal_view` command for the editor
daw/src                 vocal.ts (text <-> VocalEdit), VocalEditor.tsx
```

Read `crates/vocal/src/lib.rs` first. Its types are the contract.

## The language

One function. It takes a sample and returns a sample, like `stretch` and
`pitch`.

```lovelace
sample take = file("takes/verse.wav")

// Fix the pitch.
sample lead = vocal(take, key: "A minor", tune: 0.8)

// The hard auto-tune sound.
sample robot = vocal(take, key: "A minor", tune: 1, glide: 0, vibrato: 0, drift: 0)

// A harmony a third above, with a darker voice.
sample third = vocal(take, key: "A minor", tune: 1, harmony: 2, gender: -0.4)

// A voice that changes while it sings.
sample morph = vocal(take, formant: line { 0: 0, 4: 3 }, breath: line { 0: 0, 4: 0.6 })

// Move single notes by hand.
sample fixed = vocal(take, notes: [
  { at: 1.20, length: 0.45, pitch: D4 },
  { at: 2.05, length: 0.30, pitch: 64.3, vibrato: 0.5 },
])
```

Arguments, in slot order:

| Name | Value | Default | Meaning |
|---|---|---|---|
| (first) | sample | | The take. |
| `key` | `"A minor"` or `A minor` | none | Scale to correct to. None means the nearest semitone. |
| `tune` | 0 to 1 | 0 | How far each note moves to its target. |
| `glide` | seconds, or `40ms` | 0.04 | Slide time between two corrected notes. |
| `vibrato` | 0 to 2 | 1 | Scale of the singer's vibrato. |
| `drift` | 0 to 2 | 1 | Scale of the slow drift inside a note. |
| `harmony` | whole number | 0 | Scale steps to move every note. |
| `transpose` | semitones or `line` | 0 | Pitch shift. |
| `bend` | semitones or `line` | 0 | Bends the pitch line by hand. Added last. Does not move the notes. |
| `formant` | semitones or `line` | 0 | Formant shift. |
| `gender` | -1 to 1 or `line` | 0 | Darker to lighter voice. Pitch stays. |
| `breath` | 0 to 1 or `line` | 0 | Air. 1 is a whisper. |
| `tension` | -1 to 1 or `line` | 0 | Soft to pressed. |
| `notes` | array of objects | `[]` | Edits to single notes: `at`, `length`, then `pitch`, `vibrato`, `drift`. |

Times in `line { }` and in `notes` are seconds from the start of the sample
given to `vocal`. A `pitch` is a MIDI number with fractions or a pitch literal.

## How the plan picks a pitch

Everything is in semitones (MIDI numbers with fractions). `sung[i]` is the
tracked pitch of frame `i`.

1. **Notes.** Start from `analysis.notes`. Each `NoteEdit` is a stretch of
   time. It becomes one note and replaces what the analysis found inside it. A
   found note that is cut keeps its remaining part if that part is 30 ms or
   longer. The `sung` pitch of a note is the median of `sung[i]` over its voiced
   frames. A stretch with no voiced frame is ignored.
2. **Target per note.**
   - `tuned` = the `NoteEdit` pitch if given, else
     `sung + tune * (snap(sung - tuning) - sung)`. `snap` is the nearest pitch
     in the key, or the nearest semitone without a key.
   - `tuning` is how far the whole take sits from concert pitch, from -50 to
     49 cents (`scale::tuning_offset`). A singer with no instrument to follow
     can be 45 cents sharp on every note. Read against concert pitch, one sung
     pitch is then D in one bar and D# in the next. Read against the take's
     own tuning, it is the same note every time, and it moves to that note at
     concert pitch. A shift must bring the notes closer by more than half its
     own size, so a singer who is only imprecise keeps a tuning of 0.
   - With `harmony` = h, not 0: `reference` is the pitch of the key the note
     was read as (`snap(sung - tuning)`, or `snap(pitch)` for a `NoteEdit`),
     `target = tuned + (step(reference, h) - reference)`. `step` walks `h`
     scale steps. Without a key a step is a semitone.
   - `offset = target - sung`.
3. **Offset per frame.** A frame inside a note has that note's offset. A voiced
   frame outside every note has the offset of the nearest note in time, and 0
   when there are no notes. Then smooth the offsets inside each unbroken run of
   voiced frames with a Hann-weighted average `glide` seconds wide. Hold the
   edge values at the ends of a run. `glide` of 0 does not smooth.
4. **Movement inside a note.** `deviation[i] = sung[i] - note.sung`. Its slow
   part is `drift[i]`, a Hann-weighted average 0.25 s wide inside the note with
   the edge values held. The rest is `vibrato[i] = deviation[i] - drift[i]`.
   With amounts `d` and `v` (from the `NoteEdit`, else from the edit):
   `movement[i] = (d - 1) * drift[i] + (v - 1) * vibrato[i]`.
5. **Result.**
   `target[i] = sung[i] + offset[i] + movement[i] + transpose(t) + bend(t)`.
   The total shift is held to ±24 semitones and the result to 40 Hz to 2000 Hz.
   An unvoiced frame stays 0.
6. **Timbre.** With `g = gender(t)`:
   - `formant[i] = 2^((formant(t) + 3.5 * g) / 12)`, semitones held to ±12.
   - `breath[i] = clamp(breath(t) + 0.15 * max(g, 0), 0, 1)`.
   - `tension[i] = clamp(tension(t) - 0.3 * g, -1, 1)`.

## The DAW

**The clip's audio expression stays the model.** A clip already stores its
edits as text: `trim(file("take.wav"), 2, 6)`. A vocal edit is one more
wrapper, innermost, directly around `file(...)`:

```text
gain(normalize(fade(pitch(stretch(reverse(trim(
  vocal(file("PATH"), key: "A minor", tune: 0.8), START, END)), FACTOR), SEMITONES), IN, OUT)), DB)
```

Innermost because note edits are then in the time of the file. Moving the trim
does not move them, and two clips cut from one take share one analysis.

`daw/src/vocal.ts` reads and writes that text. The text it writes is canonical:

- Only arguments that differ from the default, in the slot order above.
- A curve with one point is a bare number. A curve with more is
  `line { T: V, T: V }`.
- Notes are `notes: [{ at: T, length: L, pitch: P }, …]`, with `vibrato` and
  `drift` only when set.
- Numbers keep at most 4 decimals with no trailing zeros.
- A neutral edit writes no `vocal(...)` at all, only `file("PATH")`.

`daw/src/vocalFixtures.json` lists pairs of text and `VocalEdit`. The
TypeScript tests check that `vocal.ts` maps each pair both ways. A Rust test
checks that the language reads each text as the same `VocalEdit`.

### `VocalEdit` as JSON

The serde form of `lovelace_vocal::VocalEdit`, and the TypeScript type:

```ts
type Curve = [number, number][];            // [seconds, value], [] is 0
interface NoteEdit { at: number; length: number; pitch: number | null; vibrato: number | null; drift: number | null }
interface VocalEdit {
  key: string | null;                        // "A minor"
  tune: number; glide: number; vibrato: number; drift: number; harmony: number;
  transpose: Curve; bend: Curve; formant: Curve; gender: Curve; breath: Curve; tension: Curve;
  notes: NoteEdit[];
}
```

### The `vocal_view` command

```ts
invoke<VocalView>("vocal_view", { path: string, edit: VocalEdit | null })

interface VocalView {
  duration: number;                  // seconds
  hop: number;                       // seconds between frames
  sung: (number | null)[];           // MIDI pitch per frame, null when unvoiced
  target: (number | null)[];         // the same after the edit
  notes: {
    start: number; end: number;
    sung: number;                    // where the note was sung
    tuned: number;                   // the pitch a NoteEdit sets, before harmony and transpose
    target: number;                  // where the note sounds: draw the block here
    edited: boolean;
  }[];
  key: string | null;                // the key the take seems to be in
}
```

`path` is the absolute path of the WAV file. The analysis is cached, so a call
with a new edit only runs the plan.

### The editor

An audio clip opens the vocal editor where a note clip opens the piano roll.

- A pitch grid: time across, semitones up. The sung pitch is a thin line. The
  target pitch is a strong line. Each note is a block at its target pitch.
- Drag a block up or down to set its pitch. It snaps to the key, and to cents
  with a modifier key. That writes a `NoteEdit` with the block's start and
  length. A block is drawn at `target`, and `harmony` and `transpose` sit
  between `tuned` and `target`. A block dropped at pitch `P` therefore writes
  the pitch that sounds at `P`:

  ```text
  P' = P - transpose(middle of the note)
  harmony == 0:  pitch = P'
  else:          out = snap(P')
                 in  = step(out, -harmony)
                 pitch = P' - (out - in)
  ```

  Harmony moves each pitch of the key by its own number of semitones, so some
  pitches cannot sound at all. `pitchToWrite` in `daw/src/vocal.ts` then writes
  the pitch that sounds nearest to `P`. `daw/src/vocalDropFixtures.json` lists
  drops with the pitch to write. The TypeScript tests check the rule against
  it, and a Rust test checks that the engine sounds each one where it was
  dropped.
- A second tool, Curve, grabs the target line itself. A drag bends the line
  around that time and writes points to `bend`. The first drag at a time also
  writes a point 0.12 s to each side that holds the line there, so the bend
  stays local. This is the tool for a slide between two tones, where moving the
  whole note does not help.
- A panel for the take: key (with the detected key offered), tune, glide,
  vibrato, drift, harmony, transpose, formant, gender, breath, tension.
- Lanes under the grid to draw transpose, formant, gender, breath and tension
  over time.

## Tests

`examples/vocal/sailor.wav` is a real singer with pitch that people marked by
hand (the vocadito dataset, CC BY 4.0). `crates/vocal/tests/real_take.rs` holds
the tracker and the renderer to it.

The synthetic singer in `crates/vocal/src/testing.rs` gives every test a known
answer: the exact pitch per frame, the exact formants and the instant of every
glottal pulse. Tests state the behaviour we want with a number, such as "the
median pitch error is under 3 cents". A test never asserts a defect.

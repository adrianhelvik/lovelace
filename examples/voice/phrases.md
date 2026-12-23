# Put a gesture on a sound

Try [Home](home.wav) with its [score](home.lace) open. Listen for the
little step up before the long last note. The singer starts that note
straight, opens into vibrato, then closes the lips on /m/.

Here is the last word on its own, scored for the built-in voice. Save it as
`home.lace` and run `cargo run -- home.lace --full-song --loop`. Change the tempo,
the last pitch or the length of the final note while it plays.

```lovelace
ctx tempo = 90
const Reed = { model: "tract", vibrato: 0, glide: 95ms }

gesture open_up(width = 0.42) smooth {
  0%   { vibrato: 0, breath: base }
  60%  { vibrato: width, gain: 1db }
  100% { vibrato: 0.08, breath: 0.21, gain: -3db }
}

phrase home {
  "Home" /h[60ms]oʊm[80ms]/ B3:0.5beats C4:0.25beats @land A3:1.25beats {
    @land..coda: open_up
    tail { gain: -3db -> -5db }
  }
}

sample ending = sing(home, voice: Reed)
song tune { section last { ending at beat(0) } }
play(tune)
```

## How to read the line

- **Words** in quotes are captions. The singer reads the IPA between
  slashes. A single row can contain a sentence of speech, one pitched
  syllable or one pause. Start a new row on a new line or after a comma.
- **Time** belongs to the sounds and the notes. The /h/ takes 60 ms and
  the /m/ takes 80 ms. The rest belongs to the diphthong /oʊ/. All three
  notes share that one vowel. A hum such as `/m̩/` can carry a melody too.
- **Directions** can refer to actual sounds. Here `@land` names the A3.
  The gesture extends from that note to `coda`, where the /m/ starts.
  `tail` covers the /m/ itself. A name stays with its note if you insert
  a passing note before it.

To inspect the timing, add these lines after the phrase declaration.
The times are seconds from the start of the take.

```lovelace
const take = voice_plan(home, voice: Reed)
print(take.rows[0].named.land)
print(take.movements[0].knots.vibrato)
print(take.notices)
```

| Edit | A3 begins | Vibrato peaks | /m/ starts |
| --- | ---: | ---: | ---: |
| Original at 90 BPM | 500 ms | 952 ms | 1,253 ms |
| At 120 BPM | 375 ms | 702 ms | 920 ms |
| At 120 BPM with a two-beat A3 | 375 ms | 927 ms | 1,295 ms |

The peak follows the 60% mark on the final vowel. These are planned
articulation times. Measure the audio separately to hear how the voice
realizes them. For example, vibrato moves the pitch above and below a
note, so the widest part of the gesture need not be the highest pitch.

## Move between speech and song

Use `speak` for mixed delivery. Free rows follow the singer's speech timing.
Add `:420ms` after a pronunciation to fit it into a fixed space. A pitch
brings in melody. The `sung` control moves continuously from speech at zero
to the written notes at one. An unpitched row can use the singer's speaking
register during the transition. Use `sing` to catch an accidentally missing
pitch. Every pronounced row then needs notes or a whole-row or call-level
`sung` setting.

```lovelace
phrase question {
  @ask "Will you" /wɪl ju/ :420ms
  @walk "walk" /wɔk/ A3:0.75beats
        "me"   /mi/ C4:0.5beats
  @home "home" /hoʊm/ B3:0.5beats C4:0.25beats @land A3:1.25beats {
    @land..coda: open_up(0.7, width: 0.36)
  }
  @back "with me?" /wɪð mi?/ :620ms

  @ask.start..@walk.vowel         { sung: 0 -> 0.18 -> 1 }
  @home.land..@back.start + 160ms { sung: 1 -> 0.92 -> 0 }
}
sample line_one = speak(question, voice: Reed)
```

The [longer performance](long-way-round.lace) starts with a hum after
the opening sentence. It changes the vibrato speed and depth separately.
To hear the effect, set `speed` on `bloom` to `4.4hz`, then to `6.2hz`.

## Place the sounds

Use the [IPA guide](README.md#choose-the-pronunciation) to choose sounds.
Inside a word, a leading hyphen joins the next syllable, as in `/ɹɪ/`
followed by `/-vɚ/`. A rest or an `inhale` breaks the join.

Try starting a word with a tune. Here the closed lips of /m̩/ hold four
notes before opening on “ay”. The hyphen in `/-eɪ/` lets the hum become
the first sound of “maybe”. There is no need to repeat the /m/.

```lovelace
phrase maybe {
  "M"  /m̩/   E3:0.75beats G3:0.5beats A3:0.25beats G3:0.5beats
  "ay" /-eɪ/ B3:0.75beats A3:0.25beats
  "be" /-bi/ G3:0.5beats
}
sample opening = sing(maybe, voice: Reed)
```

You can also move the onset of a word ahead of the beat.

```lovelace
phrase stay {
  /aɪ/ G3:1beat
  /s[75ms]t[55ms]eɪ/ A3:2beats {
    consonant_lead: 1
    phone("s") { gain: -4db }
    vowel..vowel + 90ms { bend: -0.35 -> 0 }
    coda - 120ms..coda  { breath: 0.08 -> 0.4 }
  }
}
```

At 120 BPM the /s/ starts at 370 ms, the /t/ at 445 ms and the /eɪ/ at
500 ms. The pitch scoop starts with the vowel. The singer can borrow up
to half the previous vowel's time on its final note. A pinned vowel,
speech, punctuation or a pause at the join keeps its place. Check
`voice_plan(stay, tempo: 120).notices` for a shortened lead.

| Point | What it follows |
| --- | --- |
| `start`, `end` | Actual edges of the row or phrase, including early consonants. |
| `beat`, `note(0)` | The written start of the row and of its first note. |
| `note(1)`, `@land` | The second note or a named note in this row. |
| `vowel`, `coda` | Edges of the one vowel or syllabic nasal. On an open syllable `coda` equals `end`. |
| `offglide` | Where a timed diphthong begins moving to its second vowel. Available when you set its duration. |
| `phone("s").end`, `phone(0).start` | One unique IPA sound or a zero-based index. Stress and length marks have no index. |
| `@home.vowel`, `@home.land` | At phrase level, the vowel or named note of another row. |

`onset`, `nucleus` and `tail` mean `start..vowel`, `vowel..coda` and
`coda..end`. A span must have room to sound. On `/mi/`, try `end - 80ms..end`
instead of the empty `tail`. Use a phrase-level span to cross a row boundary.
Only gain is audible on an inhale. Rests stay silent.

## Time the turn inside a vowel

Try singing “out” while holding the /a/ as long as possible. Then sing it
again and start rounding the lips much earlier. That movement toward /ʊ/
is the offglide. A singer can do it without interrupting the sound.

```lovelace
phrase out_loud {
  "Out" /aʊ̯t[80ms]/ C4:350ms A3:650ms {
    phone("aʊ") { offglide: 180ms }
    offglide..coda { breath: 0.08 -> 0.25 }
  }
}
print(voice_plan(out_loud).rows[0].offglide)
```

The /t/ starts at 920 ms. The turn starts 180 ms before that, at 740 ms.
Change `180ms` to `420ms`. The air now starts to come in at 500 ms. Both
notes and the final /t/ stay put. The small mark under the /ʊ/ is optional.
Both `aʊ̯` and `aʊ` take one phone index. Without a duration, each singer
chooses how to close the vowel and the plan reports `none` for this point.

## Write a contour

Use arrows to space points evenly or keyframes to place them exactly.
An initial number in a gesture call scales its strength. Zero restores
the underlying take. Additional arguments are named. A shortcut like
`/mi/ A3:1beat [open_up(0.6)]` applies the gesture across the nucleus.

```lovelace
gesture ease_off smooth {
  0%            { breath: base, vibrato_rate: 5.6hz, gain: 0db }
  at end - 80ms { breath: 0.16, gain: -1db }
  100%          { breath: 0.32, vibrato_rate: 4.8hz, gain: -4db }
}
```

Each control has its own knots. An omitted endpoint inherits `base`.
An omitted interior field lets the control run to its next knot.
`smooth` eases in and out of each interval. Without it the interpolation
is linear. Times in a reusable gesture are percentages or offsets from
the start and end of its span.

- **Absolute values** such as `breath: 0.2` aim for one sound. Use
  `breath += 0 -> 0.12` to add air to each singer's own breath curve.
  Gain and bend already add offsets. Use `gain: -2db` and `bend: -0.25`.
- **Layering** starts with the voice and call, then crosses the phrase,
  then the whole row, then shorter spans inside it. At each level a
  direct edit follows named gestures. Overlapping absolute edits to one
  control at the same level and of the same kind are errors. Adjacent
  spans can meet. Phonation marks and explicit phone edits come last.
- **Clock changes** affect the take when you call `speak`, `sing` or
  `voice_plan`. Optional `tempo: 120` and `meter: 3/4` apply to that call.
  At `rate: 2` written durations and beat offsets halve, including pins.
  An offset such as `end - 80ms` still means 80 ms in the finished audio.
  Existing `line` envelopes keep the clock on which they were built.

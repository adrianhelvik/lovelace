# Write a voice

Each voice comes from a phonetic score. Listen to a take, then open
its score to edit a word, a note or the delivery.

| Listen | Edit | What to listen for |
| --- | --- | --- |
| [Falling slow](falling-slow.wav) | [Score](falling-slow.lace) | Ada asks a question, sings an answer and returns to speech. Her voice comes from measured human movements. Change `"ada"` to `"byron"` and drop the notes an octave to hear the other one. |
| [Under the ice](under-the-ice.wav) | [Score](under-the-ice.lace) | Linn whispers “Come closer”, finds the melody, stretches “home” across two notes and asks a question. The score uses the physical instrument. |
| [Window](window.wav) | [Score](window.lace) | Willow starts speaking, holds “rain” over three notes and returns to speech. Try the same passage with Sienna or June. |
| [Can you hear me now?](can-you-hear-me.wav) | [Score](can-you-hear-me.lace) | A spoken question turns into a duet. The singers share a swell and release the ends of “now” and “clear” differently. |
| [All night](all-night.wav) | [Score](all-night.lace) | One six-second “stay” between two stretches of speech. The singer eases off, then opens up again on the same note. |
| [Just like that](just-like-that.wav) | [Score](just-like-that.lace) | A dance lesson in 3/4. Speech turns into a count, a melody, two-part harmony and a spoken question. |
| [The long way round](long-way-round.wav) | [Score](long-way-round.lace) | A speaker hums a tune, puts words to it and comes back to speech. The same turn returns on “home”. |
| [Home](home.wav) | [Score](home.lace) | Three takes of “Take me home”. Listen for the vibrato on the last note at two tempos and in two voices. |
| [In a dream](in-a-dream.wav) | [Score](in-a-dream.lace) | A spoken sentence rises into a tune. The vowel of “name” carries three pitches before the voice returns to speech. |
| [A little longer](a-little-longer.wav) | [Score](a-little-longer.lace) | A solo speaker becomes a trio. Listen for the bass under “stay”, the alto joining the repeated line and the final spoken “please”. |
| [Glass](glass.wav) | [Score](glass.lace) | A statement, a question and a quiet answer at the model's own pace. |
| [River](river.wav) | [Score](river.lace) | Two sung lines. “Sun” has a timed /s/. “Home” turns up briefly before the last note opens into vibrato. |
| [Last train](last-train.wav) | [Score](last-train.lace) | Three voices. Listen for a quiet opening, a climb to A4 on “moon” and an audible inhale before the final line. |
| [Four colours](four-colours.wav) | [Score](four-colours.lace) | The same “hey” on C4 in Neutral, Curbing, Overdrive and Edge, in that order. |
| [Stay](stay.wav) | [Score](stay.lace) | A short unaccompanied melody using the built-in voice. Listen to the attack of “till” and the last consonant in “light”. |

Then listen to [River with accompaniment](river-mix.wav). The
[arrangement](river-mix.lace) brings the vocal in two beats after the keys.
It reads the same dry `river.wav`, so you can change the backing without
regenerating the singer or installing the voice pack. To change the singing,
render `river.lace` to a WAV and point the arrangement's `file(...)` at it.

## Voices

Start with `model: "ada"` or `model: "byron"`. They move the way two real
speakers did and are the most natural voices that need no installation.
[Play them live](../../crates/voice/README.md) with a keyboard, or write
them into a score:

```sh
cargo run --release -- examples/voice/falling-slow.lace --render --full-song --output falling.wav
```

The default `model: "tract"` runs with Lovelace alone. It generates each
glottal pulse, shapes the sound with moving oral and nasal resonances,
and adds the air and friction of consonants. Try it when you want to
[place the resonances of a vowel](#give-the-singer-a-vowel) yourself.

The second built-in voice, `model: "physical"`, simulates vocal folds
vibrating in a stream of air. The tongue, jaw and lips move while the
sound travels down the throat. Try it when you want to
[change the shape of the instrument](#shape-the-instrument).
Both voices synthesize the entire waveform from the score. Neither needs
a recording, a trained model or the installer.

```sh
cargo run -- examples/voice/window.lace --render --full-song --output window.wav
cargo run -- examples/voice/stay.lace --render --full-song --output stay.wav
cargo run -- examples/voice/under-the-ice.lace --render --full-song --output ice.wav
```

For scores that select a neural voice, install [uv](https://docs.astral.sh/uv/) and
run the installer once. It downloads a pinned Kokoro model and four voice
files, checks their SHA-256 digests, and prepares three local ONNX graphs.
Allow about 350 MiB for the finished pack and extra space during installation.

```sh
uv run scripts/install_voices.py
cargo run -- examples/voice/in-a-dream.lace --render --full-song --output dream.wav
```

Rendering runs locally and downloads nothing. For each named singer,
Kokoro predicts the timing and sound of the phones and generates the
waveform. Lovelace places the sounds on the score, shapes pitch and colour
and extends sung vowels. Speaking and singing use the same model. The
pack includes the Kokoro and ONNX Runtime notices. A missing voice
produces a diagnostic.

The installer puts `com.lovelace.daw/voices/kokoro-82m-v1.0` in the
system's local application data folder. On macOS this is
`~/Library/Application Support`, on Windows it is `%LOCALAPPDATA%`, and
on Linux it is `$XDG_DATA_HOME` or `~/.local/share`. An existing pack in
`~/.cache/lovelace/voices/kokoro-82m-v1.0` still works. To use a custom
location, set `LOVELACE_VOICE_DIR` to the same absolute pack directory for
installation and playback.

Try `"af_heart"` for clear speech, `"af_bella"` for a softer attack,
`"af_nicole"` for a particularly airy reading or `"am_michael"` for a lower
register. A melody stays in the written key when the model changes. Adjust
the notes to put it in a comfortable range. Timing and pronunciation can
vary with the voice.

### Shape the instrument

In [Under the ice](under-the-ice.lace), keep the melody and try changing
one field on Linn. These are settings for the singer. The score still
directs the breath, energy, pitch and timing of each syllable.

```lace
const Linn = {
  model: "physical", pitch: G3, formant: -0.37,
  larynx: { pressure: 1080, adduction: 0.822, coupling: 0.17 },
  anatomy: { pharynx: 1.08, mouth: 1.04, lips: 0.93, velum: 0.84, modification: 0.8 },
}
```

- Lower `adduction` to 0.7 to leave more space between the folds.
  Try 0.95 for firmer contact. The pressure below the folds drives
  them. Low pressure or a wide gap can leave only the sound of air.
- Try `spread: 0.75` in `larynx`. The back of the folds stays more
  open as the front meets. Try the same line with `weight: -0.4` to
  involve less of the deep tissue, or `weight: 0.4` for more.
- Try `h_opening: 0.6` in `larynx` for a softer entrance on /h/.
  The folds open briefly and the driving pressure eases, then both
  recover for the vowel. At 1 the consonant can become faint, especially
  on high notes. The default is 0. This leaves /pʰ tʰ kʰ/ unchanged.
- Add `lungs: { capacity: 4.2, fill: 0.55, compensation: 0.78 }` to the
  voice. Listen for a change of pressure late in the breath. Longer
  rests now give the singer time to draw air back in.
- On “home”, set `velum` to 0 to seal the opening to the nose. Then
  restore it and set `lips` to 1.3. Listen separately to the long vowel
  and the hum at the end.
- Try `modification: 0` on “way”. This keeps the speaking shape of the
  vowel further into the note. The change toward /ɪ/ still starts where
  the score places it.
- Raise `breath` toward 1 on a word to open the folds for a whisper.
  For a gradual return to voiced sound, draw the curve back toward 0.1.

The [field reference](../../SPEC.md#speech-and-singing--speak-and-sing)
gives the ranges and defaults. These are approximate controls on a
simulated instrument. High coupling can make pitch less stable.

Try `{ model: "physical", profile: "af_heart" }` in place of Linn. The
instrument keeps a small table of vocal postures calibrated from sustained
vowels. It can use the table on new words and notes without the pack.
The [voice lab](../../docs/voice-physics.md) explains how to make and
listen to a closer imitation of a particular take. If you only have a
recording, [recover editable movements from the sound](../../docs/voice-physics.md#fit-a-performance-from-sound-alone)
and bend the melody with [a few keyframes](imitation/rise.tsv).
For a stream of microphone samples, [follow the voice with the physical instrument](../../docs/voice-physics.md#follow-a-microphone-without-a-model).
To skip the learned observer entirely, try [starting from geometry](../../docs/voice-physics.md#start-from-geometry-alone).
[This example](imitation/continuum.motion.tsv) stores just the resulting
movements and plays on the generic physical instrument.
Listen to [“Far beyond the sea”](imitation/sea.wav) and try
[changing the fold shape during the held vowel](../../docs/voice-physics.md#change-the-shape-of-the-vocal-folds).

Compare the same phrase up a fifth with [pitch alone](imitation/sea-fifth.wav)
and [coordinated vibrato](imitation/sea-supported.wav). The
[editor](../../docs/voice-physics.md#let-breath-and-posture-follow-the-pitch)
varies breath, fold posture and the mouth while keeping the pitch
commands and gains identical across the pair.

### Give the singer a vowel

In [Window](window.lace), change `voice: Willow` to `voice: Sienna`.
Both voices run without a voice pack. Sienna has a lower, broader second
resonance on the held vowel in “rain”. With the Kokoro pack installed,
choose `voice: June` to hear the same line from a neural voice.

To shape a vowel yourself, start with Willow's /e/.

```lace
const Willow = {
  model: "tract",
  vowels: [
    { ipa: "e", formants: [555hz, 2220hz, 2910hz], bandwidths: [113hz, 91hz, 127hz] },
  ],
}
```

Try lowering the first frequency from 555 to 450 Hz to hear a closer
vowel. Widen the first bandwidth to 170 Hz to soften the peak. The three
frequencies locate the resonances called F1, F2 and F3. The widths are
optional. Pitch still comes from the melody.

One setting follows a vowel throughout a take. In /eɪ/, `e` shapes
the long part, `ɪ` shapes the turn and `offglide` tells the singer when
to make that turn. An adjacent /h/ anticipates the mouth shape.
`formant` shifts the whole voice, including these settings. Keep the
`vowels` array on the `tract` voice when switching between singers.

## Rehearse a line

To write directly in the score, start with [phrases and gestures](phrases.md).
A short direction such as `@land..coda` follows a named note all the way to
the closing consonants. Change a note, change the singer or change tempo
and the direction moves with the performance. The [Home score](home.lace)
is a small working example. The array form below is useful for generating
a score in code.

Open [In a dream](in-a-dream.lace) and loop it while you edit. Saving the
score updates the sound at a loop boundary. Stop with Ctrl+C.

```sh
cargo run -- examples/voice/in-a-dream.lace --full-song --loop
```

1. Move the first `1` on the `sung` line from 1.78 to 2.36 seconds. Listen
   for how much of “singing” keeps the inflection of the opening sentence.
2. On “name”, replace `length: 1.45s` with `length: [0.75s, 0.2s, 0.5s]`.
   The middle note becomes a quick turn. The next word starts at the same time.
3. Add `vibrato: 0` to “name”. Then try `vibrato: line { 0: 0, 0.76: 0, 1.25: 0.4 }`
   for a straight attack and a widening finish. For a uniform depth on
   every sung word, set a number on Mira.

## Hold a note

Start with the [duet](can-you-hear-me.lace). Set June's `support` to
`0`, listen to “now”, then bring it up to `0.8`. Keep the pitch and
tempo fixed. Listen for a steady vowel between the initial /n/ and
the turn towards /ʊ/ in the last 175 ms. Ben's “clear” holds /i/ and
reserves 130 ms for /ɹ/.

For a simpler test, hold one word on one pitch.

```lace
const Soft = { model: "af_nicole", support: 0.8, vibrato: 0.36 }
sample answer = sing([{ ipa: "noʊ", pitch: C4, length: 2.85s }], voice: Soft)
song one_note { section first { answer at beat(0) } }
play(one_note)
```

With a Kokoro voice, Lovelace extends the voiced middle of a short
vowel one cycle at a time. Both built-in instruments generate the entire
sound continuously. A note can swell and subside over one breath, even as the
note changes. A hum keeps its closed-mouth sound. The effect fades as
the voice returns to speech. Try `model: "tract"` in the example above.

On long notes with `drift` enabled, `glide` also shapes the pitch
approach. A vowel that ends the phrase can ease down in pitch. Closing
consonants and explicitly timed turns keep their own endings.

To direct the note yourself, write a gain or bend curve, set the depth
or rate of the vibrato, or draw the breath and tension. A written curve
takes priority over automatic movement on that control. With a timed
offglide, an edit such as `offglide..end { gain: -2db -> -8db }` shapes
the ending while leaving the earlier swell intact.

In the duet, try moving the widest vibrato in `carry` from 69% to 52%.
The percentages follow the time between the landing note and the release.
For a straight note, set `vibrato`, `drift` and `fluctuation` to zero
and leave out any pitch and vibrato gestures.

For a longer comparison, open [All night](all-night.lace). Set
`gesture_amount` to zero and switch `support_amount` between zero and
0.78. This isolates what the voice does on its own. Then bring
`gesture_amount` back to one. Listen for a second swell on the same
pitch as the first, with a wider vibrato.

## Start with words

```lovelace
const Ada = { model: "ada" }
sample hello = speak(text: "Did you hear the rain?", voice: Ada)
phrase answer {
  "I" A3:0.5beats
  "hear" C4:1beat
  "the" D4:0.5beats
  "rain" E4:3beats
}
```

Say how with a direction in square brackets, and lean on a word with stars:
`"[softly] Did you hear the *rain*?"`. The
[language reference](../../SPEC.md#speech-and-singing--speak-and-sing) lists
the directions.

A pronouncing dictionary turns each word into sounds. Write the sounds
yourself when it picks the wrong ones, or when you want a word to lean
another way: `"hear" /hˈiɹ/ C4:1beat`. The next section has the alphabet.

## Choose the pronunciation

```lovelace
const Mira = { model: "af_heart", glide: 90ms, vibrato: 0.28 }
sample spoken = speak("stˈeɪ wɪð mˈi.", voice: Mira)
```

The score reads a subset of English IPA. Spaces separate words. A period
inside a word divides syllables. A leading hyphen on a new segment joins it
to the preceding word, as in `"ɹɪ"`, `"-vɚ"` for “river”.

| Sounds | Written forms |
| --- | --- |
| Vowels | `i ɪ ɛ æ ɑ ɒ ɔ ʊ u ʌ ə ɚ ɜ a e o` |
| Diphthongs | `eɪ aɪ oʊ ɔɪ aʊ` |
| Stops and affricates | `p b t d k ɡ ʔ tʃ dʒ` |
| Fricatives | `f v θ ð s z ʃ ʒ h` |
| Nasals, liquids and glides | `m n ŋ l ɹ j w ɾ` |

To hear one contrast at a time, replace the pronunciation in `spoken` with
`"bˈit, bˈɪt. fˈʊl, fˈul."` (“beat, bit. Full, fool.”). For the two English
“th” sounds, try `"θˈɪn, ðˈɛn."` (“thin, then.”).

- Put `ˈ` or `ˌ` before a stressed syllable or vowel. Slashes around IPA are
  optional.
- `g r ɫ ɐ ᵻ ɝ əʊ ɑɪ ɑʊ` are accepted as `ɡ ɹ l ʌ ɪ ɚ oʊ aɪ aʊ`. Tied
  affricates such as `t͡ʃ` and the single characters `ʧ ʤ` also work.
- Punctuation within a string shapes the preceding phrase and inserts a
  short pause before the next one. Try changing a period to a question
  mark. For precise silence between segments, write `{ rest: 250ms }`.

Listen for the first word when a line starts with a vowel. In “I hid the
keys”, the model can spend the whole opening /aɪ/ on the air before /h/.
For an unmarked diphthong that forms the entire first word, the local
voice tries secondary stress if it predicts no voicing at all. A successful
retry appears in `voice_plan(...).notices`. For a deliberate accent, write
`/ˈaɪ hˈɪd ðə kˈiz/`. To change the length of just the vowel in “hid”, try
`/ˌaɪ hˈɪ[150ms]d ðə kˈiz/` in a phrase.

### Mark an individual sound

| Gesture | Try it | What changes |
| --- | --- | --- |
| Aspirated stop | `pʰi`, `tʰɪl`, `kʰi` | A short puff of air follows the release. In “till”, the vowel is still phone 1. |
| Extra short, half long, long | `ə̆`, `əˑ`, `əː` | Multiply natural duration by 0.55, 1.17 or 1.35. A colon also means long. |
| Breathy voice | `ɑ̤` | Add air to this vowel or sonorant, with a minimum `breath` of 0.28. |
| Creaky voice | `ɑ̰` | Add irregular pulses or a subharmonic, with a minimum `roughness` of 0.65. |
| Syllabic nasal | `m̩`, `n̩`, `ŋ̍` | Carry a note or a whole tune on the consonant itself. Try `/m̩/ A3:4 C4:8 B3:4` in a phrase. |
| Non-syllabic ending | `aʊ̯`, `eɪ̯` | Make the second part of a diphthong explicit. Both spellings, such as `aʊ` and `aʊ̯`, refer to the same single phone. |

These [IPA marks](https://www.internationalphoneticassociation.org/IPAcharts/common_files/pdfs/pdfs_IPA_charts_archive/IPA_Doulos_2020.pdf)
are shortcuts. The numbers are settings for this instrument. A length mark
sets the relative weight of the sound when several sounds share a fixed
duration. A phone edit can set an exact length, breath or roughness. On an
aspirated stop the length covers both the stop and its release. Use two
sounds, such as `th`, to edit the air separately.
The syllabic line goes below the letter or above it when the letter has
a descender. Either position works on all three nasals. A normal `m`
still closes the vowel of “home”. Use `m̩` for a hum in its own right.

Give the singer a breath with `{ inhale: 300ms, gain: -3db }`. It takes up
the same time as a 300 ms rest. The optional gain offsets a quiet inhalation
and adds to the phrase gain. A breath can sit anywhere in the array. To add
air to a sung vowel itself, use the separate `breath` control.

If you have [eSpeak NG](https://github.com/espeak-ng/espeak-ng), ask it
for a draft pronunciation. This command prints `kæn juː hˈɪɹ ðə ɡlˈæs ɹˈɪŋɪŋ`
on the test machine. Add the question mark back, check the symbols against
the table, then adjust stress and timing by ear.

```sh
espeak-ng -q -v en-us --ipa "Can you hear the glass ringing?"
```

## Put speech and melody on one clock

Use `speak` for a string or mixed array. A string gets natural speech timing.
In an object, adding `pitch` requests melody. Use `sing` for a score where
accidentally leaving out a pitch should cause an error. Both return a sample.

```lovelace
sample answer = speak([
  { ipa: "ˈaɪ nˈoʊ", length: 0.48s },
  { ipa: "ju", pitch: [A3, C4], length: [0.45s, 0.65s] },
  { ipa: "du.", length: 0.42s },
], voice: Mira, sung: line { 0: 0, 0.4: 0, 0.8: 1, 1.3: 1, 1.8: 0 })
```

At `sung: 0` the speaker's register and intonation come through. At
`sung: 1` the written note takes over. A curve moves continuously between
them, even inside one vowel. The voice also sustains the vowel more firmly
as it sings. A score can use a single pitch, a note array or a curve on
`bend`. A pitch is a note such as `A3`, a frequency such as `220hz`, or a
fractional MIDI number such as `57.25`.

- **Timing.** A segment's `length` includes its consonants. Extra time goes
  to the vowel. With a pitch list, a single total length distributes note
  changes evenly inside the vowel. Matching length and pitch lists place the
  changes on the written clock. The first and last notes include the onset
  and release. A melisma sings a vowel once, without repeating the consonants.
- **Phrasing.** Where two timed notes meet, the neural voice shortens long
  pauses predicted by the speech model so the first vowel can sustain.
  Write a rest or inhale to give a pause a specific length.
- **Landing on a beat.** Normally the first consonant starts on the beat.
  Set `consonant_lead: 1` on the voice or a syllable to bring the consonants
  forward so the vowel arrives on the beat. At 0.5 they start halfway early.
  The singer borrows at most half the previous note's final vowel. Pinned
  vowel lengths, pauses and free speech stay put. Written note changes and
  local curves still use the original beat. Early consonants take the first
  value of each local curve.
- **Tempo.** Numbers mean seconds. Durations such as `60ms`, `1beat` or
  `0.5bars` use the context at the sample declaration. The phrase argument
  `rate` divides all durations, including rests, inhales and fixed phones, by 0.25–4.
  The default is 1.
- **Curves.** A control that accepts a curve can hold one number or follow
  a `line` or `curve`. Voice and phrase curves use elapsed time, including
  rests. A segment curve starts from zero at that segment. Curve times,
  glide times and vibrato delay stay in performance time when `rate` changes.
  The phrase arguments `bend` and `gain` add to any segment and phone values.

## Change just one sound

```lovelace
sample stay = sing([{
  ipa: "steɪ", pitch: [A3, C4], length: 1.2s,
  phones: [
    { index: 0, length: 75ms, gain: -4db },
    { index: 2, bend: 0.12, breath: 0.1, offglide: 170ms },
  ],
}], voice: Mira)
```

Here /s/ is 0, /t/ is 1 and /eɪ/ is 2. Each diphthong, affricate or aspirated
stop has one index. Stress, spaces, punctuation and diacritics take none.
A phone can pin its duration, add gain or bend, and override breath or
roughness. The remaining sounds share the time left in the segment. Here
the singer has 170 ms to move toward /ɪ/ at the end of /eɪ/. For a later
turn, try 80 ms. For an earlier one, try 320 ms. The neural model estimates
acoustic boundaries, so an edit may colour the neighbouring sound too.

## Configure the singer

Keep habitual settings in a reusable voice object and write exceptions on
the individual syllables. A segment's own colour or `sung` curve takes
priority over the corresponding voice or phrase curve. The four mode names
give starting values for metal, density and twang. Explicit values for
these three controls take priority over a preset.

| Control | Range and default | How to use it |
| --- | --- | --- |
| `pitch` | MIDI 24–96, model register by default | Speaking register on the voice, melody on the segment. |
| `formant` | −12 to +12 semitones, 0 | Shift vocal resonances while leaving the notes alone. |
| `vowels` | Array, empty | Set individual [vowel resonances](#give-the-singer-a-vowel) on a `tract` voice. |
| `profile` | String, optional | Use physical settings calibrated to `af_heart`, `af_bella`, `am_michael` or `af_nicole`. |
| `larynx` | Object, optional | Set pressure, adduction, coupling, length, weight, posterior spread and the opening for /h/ on a [physical voice](#shape-the-instrument). |
| `lungs` | Object, optional | Enable finite breaths and set capacity, initial fill and compensation for lost recoil. |
| `anatomy` | Object, optional | Set the pharynx, mouth, lip and velum areas and the amount of vowel modification on a physical voice. |
| `support` | 0–1, 0.7 | Shape long sung vowels and hums. Zero leaves the written gestures in place and removes automatic sustain shaping. |
| `articulation` | 0.2–3, 1 | Multiply unpinned consonant durations. |
| `sibilance` | 0–2, 1 | Scale fricatives. |
| `vibrato_delay` | 0–10 s, 190 ms | Wait from the vowel onset before bringing vibrato in. |
| `drift` | 0–2, 1 | Scale natural inflection in speech and small pitch movements in song. |
| `fluctuation` | 0–0.25 semitones, 0 | Bound the faster, finer movements of sung pitch. Try 0.08 for up to eight cents of deviation. |
| `preparation`, `overshoot` | 0–2, 1 each | Shape the motion before and after a change of pitch. Both follow the glide. |

| Voice or segment | Range and default | How to use it |
| --- | --- | --- |
| `mode` | `"neutral"`, `"curbing"`, `"overdrive"`, `"edge"` | Start from a [CVT-inspired colour](../../docs/voice-research.md#sound-colour-vocal-modes-and-effects). Default is neutral. |
| `metal`, `density`, `twang` | 0–1, curves, default 0 / 0.5 / 0 | Vary harmonic bite, weight and upper-midrange focus independently. |
| `breath` | 0–1, curve, 0 | Add air to voiced sounds. |
| `roughness` | 0–1, 0 | Add cycle irregularity or a subharmonic. Use a number on the voice or phone, or a curve on the segment. |
| `consonant_lead` | 0–1, 0 | How much of the onset to place before the beat between two timed notes. |
| `tension` | −1 to +1, curve, 0 | Soften or brighten the spectrum. |
| `glide` | 0–2 s, 65 ms | Slide between pitches. Set it to zero for sharp changes. |
| `vibrato` | 0–2 semitones, 0.23 | Peak depth. A segment also accepts a curve for changing width. |
| `vibrato_rate` | 0.5–12 Hz, 5.4 | Speed of the oscillation. A segment can change speed continuously, even within a single vowel. |

| Performance | Range and default | How to use it |
| --- | --- | --- |
| `sung` | 0–1, curve | Phrase or segment. A written pitch defaults to 1, unpitched speech to 0. |
| `emphasis` | 0–1, 0 | Segment only. Lean into a syllable with more level, greater tension, speech pitch and natural vowel length. |
| `bend` | −24 to +24 semitones, 0 | Phrase or segment curve, or a number on one phone. |
| `gain` | −96 to +24 dB, 0 | Phrase or syllable curve, or a number on one phone or inhale. Plain numbers and `db` values work. |

## Limits and checks

The score has up to 120 seconds, 4,096 segments and 8,192 IPA characters.
Keep a neural run between pauses under 20 seconds and 509 encoded symbols
including spaces, generated stress and punctuation. Use a rest to divide
longer lines. Complex consonant clusters, very high pitches and extreme
stretching deserve a listening pass. The electronic voice is particularly
sensitive to pronunciation. The DAW preserves the score as a sample source.
Opening a score in the editor or saving it with `write_song_text` or
`add_song` uses the rendered length of each `speak` and `sing` clip, including
free speech. Tools that only parse the source without running it use
written durations where possible and otherwise display one bar.
If the song has one untimed section made entirely of placed clips,
`--section` plays through the end of the last clip. The DAW rounds that
section up to the enclosing bar. An explicit named range keeps its limits.

When the arrangement clock changes, the DAW keeps the original tempo and
meter on the voice call. Inline envelope times are evaluated before the
call, so the DAW converts affected beat and bar literals in those envelopes
to seconds. Use seconds in an envelope defined separately.

To run the synthesis checks with the pack installed, use

```sh
cargo test -p lovelace-vocal --lib synthesis:: -- --include-ignored
cargo test -p lovelace --test speech -- --include-ignored
```

Run `uv run scripts/measure_voices.py` to measure seven notes in “Window”,
the holds in “River”, the five notes of the hum in “The long way round”,
the duet, the swells in “All night” and the harmonic balance in “Four
colours”. Add `--check` to
flag less than 80% voicing or a median pitch error above 25 cents in a
note window. It also checks that “stay” dips by at least 2 dB between
swells and that the four colours retain their harmonic differences while
staying within 1 dB of each other. Listen for pronunciation, phrasing and
naturalness separately.

The previews were rendered at the default 44.1 kHz, then converted to
24 kHz PCM with FFmpeg. To reproduce the dry “River” preview, run

```sh
cargo run -- examples/voice/river.lace --render --full-song --output master.wav
ffmpeg -i master.wav -ar 24000 -ac 1 -fflags +bitexact -flags:a +bitexact -map_metadata -1 take.wav
```

Use `-ac 2` for “Just like that”, “A little longer” and “River with accompaniment”.

To compare an edited voice, supply new renders at the same tempo and pitches.
Try June in “Window” and set Mira's `model` to `"tract"` in “Four colours”.
You can replace individual previews and keep the rest of the checks.

```sh
uv run scripts/measure_voices.py --window june.wav --colours tract.wav --check
uv run scripts/measure_voices.py --river take.wav --hum round.wav --duet call.wav --night night.wav --colours colours.wav
```

See [voice production, perception and listening tests](../../docs/voice-research.md)
for the design sources, measurements and limitations.

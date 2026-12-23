# A voice to play

Type a sentence and press a key. The voice sings the next syllable and
holds it for as long as you do. Change the tension of the folds, open the
jaw or slow the words to a stop while it sounds.

```sh
python3 crates/voice-web/build.py
open target/voice/index.html
```

The page runs in a browser, from disk, with no server. Play it with the
mouse, the keyboard or a MIDI keyboard.

Press **Mirror my voice** to speak or sing into a microphone and hear
yourself through the instrument a moment later. **Copy a recording** does
the same with a file. The ear listens for pitch, loudness, breath and the
resonances of the mouth, and the voice computes the sound again from those,
so every control still works on it.

To write a file instead:

```sh
cargo run --release -p lovelace-voice --example say -- ada hello.wav "Hello. I am made of measurements."
```

In a score, choose `model: "ada"` or `model: "byron"`. Both render about 50
times faster than real time.

## What happens when you press a key

1. **Words become sounds.** Most come from a pronouncing dictionary. A part
   between slashes is IPA, as in `my name is /ˈeɪdʌ/`.
2. **Sounds become movements.** Each voice file describes how one person
   moved from sound to sound, 200 times a second. A shortest path picks
   movements that follow each other and suit their neighbours. Decision
   trees predict how long a sound takes, how the pitch moves and what the
   mouth does in this context. They know where a thought ends, and which kind
   of T goes in “tea”, “stay” and “want to”. A question climbs at the end
   unless it asks “who” or “where”, and a short answer falls.
3. **A note slows the clock.** The mouth moves on through the vowel, ever more
   slowly, because nobody knows how long the note will be. A note is struck
   and eases off. Letting go sings the end of the syllable. If the next key
   comes first, the last consonants hurry, and then the next syllable begins.
4. **Each cycle of the folds is computed.** A glottal pulse passes through
   the mouth as it is at that moment, with a puff of turbulence as the folds
   part. Every control reaches the next cycle, about 11 ms later.

There is no neural network and no recorded waveform in the program. The
decision trees and the measurements were made beforehand. Ada and Byron
aren't people: we measured [two synthetic speakers](voices/NOTICE.md) as they
read 1,132 sentences aloud.

## One push moves everything

**Push** is how hard the lungs work, in dB. A person who sings louder doesn't
turn up a sound, they open it. The folds snap shut faster, so for each dB of
the whole the first harmonic grows by half a dB or so and the region from 2
to 4 kHz by almost two. We measured that in 98 swells by 20 singers.

The same number carries the attack of a note, the end of a breath, a high
note, a high accent in speech and each cycle of vibrato. A harder key on a
MIDI keyboard is a harder push, and `gain` in a score is one too.

Nothing else changes the loudness. Tension, breath, jaw and the rest change the
colour of a note and leave its level where it was. Only a full whisper is
softer.

## Tell it how to say something

```
[angry] Did you *even* try to call? [softly] It doesn't matter now.
```

A direction in square brackets lasts until the next one. It changes the
whole speaker: push, pitch, melody, pace and breath. The sizes come from
[CREMA-D](https://github.com/CheyneyComputerScience/CREMA-D), where actors
say the same twelve sentences in six ways and a crowd says what it heard. We
used the performances that at least six in ten recognised from the voice
alone. Then we had Ada and Byron act the same sentences and measured them
with the same program.

| Against a plain reading | Pitch, semitones | Width of the melody | Climb over the sentence | Length |
| --- | ---: | ---: | ---: | ---: |
| Angry, people | +7.6 | −2.9 | +1.7 | ×0.81 |
| Angry, ours | +6.4 | −2.1 | +1.7 | ×0.83 |
| Happy, people | +6.2 | +2.7 | +5.4 | ×0.90 |
| Happy, ours | +5.1 | +2.2 | +5.5 | ×0.89 |
| Afraid, people | +6.9 | −2.8 | +3.1 | ×0.97 |
| Afraid, ours | +6.3 | −3.0 | +2.1 | ×0.96 |

Half of a louder mood stays out of the level you hear, as if the speaker took
a step back from the microphone. The sound of the effort stays.

There is `happy`, `afraid`, `disgusted`, `loudly`, `shouting`, `gently`,
`whispering`, `breathy`, `slowly`, `quickly`, `flatly` and `plainly`, and you
can write `a little angry` or `very sad, slowly`. Stars lean on one word,
and the voice lets go of the words after it.

## Use it from Rust

```rust
use lovelace_voice::live::{Line, Player};
use lovelace_voice::{Colour, Voice};

let ada = Voice::named("ada")?;
let mut player = Player::new(ada);
player.load(Line::new(ada, &ada.read_text("Amazing grace")));
player.touch().colour = Colour::mode("overdrive").unwrap_or_default();

player.note_on(220.0);        // “a”
player.render(&mut block);    // 24 kHz, any block size
player.touch().colour.force = 6.0;
player.note_on(293.7);        // “ma”
player.note_off();
```

`render` never allocates or waits. Build a `Line` on another thread and
hand it over with `load`.

## How good is it?

We wrote 60 sentences that aren't in the voice files. An independent speech
recogniser misheard 1.1% of Ada's words and 0.6% of Byron's. It misheard 0.4% and
0.7% of the words when it heard the synthetic speakers we measured.

You can still tell. An AI model that hears audio rates clips blind, out of
7. Ada and Byron get 5 to 5.5 for speech and for song. The speakers they were
measured from get 7. What gives the voice away most often is a small word that
goes by too quickly, such as the “you” in “if you dry them”.
[The lab notebook](../../docs/voice-lab-notebook.md) has the tests.

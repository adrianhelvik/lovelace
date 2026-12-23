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

In a score, choose `model: "ada"` or `model: "byron"`. Both render about 60
times faster than real time.

## What happens when you press a key

1. **Words become sounds.** Most come from a pronouncing dictionary. A part
   between slashes is IPA, as in `my name is /ˈeɪdʌ/`.
2. **Sounds become movements.** Each voice file describes how one person
   moved from sound to sound, 200 times a second. A shortest path picks
   movements that follow each other and suit their neighbours. Decision
   trees predict how long a sound takes, how the pitch moves and what the
   mouth does in this context. A question climbs at the end unless it asks
   “who” or “where”, and a short answer falls.
3. **A note stops the clock.** The mouth waits in the vowel and wavers a
   little. Effort rises and drains over the note, and loudness, closure,
   breath, jaw and vibrato follow it. Letting go sings the end of the
   syllable.
4. **Each cycle of the folds is computed.** A glottal pulse passes through
   the mouth as it is at that moment, with a puff of turbulence as the folds
   part. Every control reaches the next cycle, about 11 ms later.

There is no neural network and no recorded waveform in the program. The
decision trees and the measurements were made beforehand, from
[recordings of two people](voices/NOTICE.md).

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
player.touch().colour.breath = 0.4;
player.note_on(293.7);        // “ma”
player.note_off();
```

`render` never allocates or waits. Build a `Line` on another thread and
hand it over with `load`.

## How good is it?

On 32 sentences that were kept out of the voice files, an independent
speech recogniser misheard 5.3% of Ada's words and 5.6% of Byron's. It
misheard 3.6% and 5.0% of the same speakers' own recordings, in the first 16
of those sentences.

You can still tell. An AI model that hears audio rates clips blind, out of
7. Ada and Byron get 4.5 to 5 for speech and 4 to 5 for song. People and the
best neural voice we tried get 6.5. What gives the voice away most often is
a long vowel that is too steady and consonants that run together.
[The lab notebook](../../docs/voice-lab-notebook.md) has the tests.

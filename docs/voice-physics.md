# The physical voice

Play [Under the ice](../examples/voice/under-the-ice.wav) and follow
[Linn's score](../examples/voice/under-the-ice.lace). The same pair of
folds carries the whispered invitation into a melody and back to a
question. Try a smaller opening at the back of the folds, a shorter
breath or a different shape for the long vowel in “home”.

Choose the input that best describes the performance.

| Input at performance time | What the player controls | Where to start |
| --- | --- | --- |
| A score | IPA, timing, speech inflection, notes, gestures and the singer's anatomy | [Voice examples](../examples/voice/README.md#shape-the-instrument) |
| A score with learned movements | IPA, a continuous amount of singing and a choice of two voices | [Play a new line from IPA](#play-a-new-line-from-ipa) |
| A saved performance | The score and a new posture every 5 ms, with optional transposition | [Imitate one take](#imitate-one-take) |
| An unaccompanied recording | Editable movements every 5 ms, without a score or transcript | [Fit by ear](#fit-a-performance-from-sound-alone) |
| A microphone | Live pitch shifting and physical gestures inferred from sound | [20 ms listener](#follow-a-voice-in-20-ms) or [physical search](#follow-a-microphone-without-a-model) |
| A control stream | Pressure, fold posture, tube cross sections, velum and oral obstruction | [Change the sound in flight](#change-the-sound-in-flight) |

All six compute the waveform locally. The voice pack is needed to
**capture** a Kokoro reference. A fitted performance carries timing and
articulation information from that recording. A singer's profile is much
smaller and can perform new scores. You can also leave the profile out.

## Give the instrument a voice

```lace
const Ember = {
  model: "physical", profile: "af_heart",
  larynx: { spread: 0.28, weight: -0.12 },
  lungs: { capacity: 4.6, fill: 0.72, compensation: 0.9 },
  anatomy: { lips: 0.94, modification: 0.65 },
}
```

Use this object in a score as `voice: Ember`. See the
[field ranges](../SPEC.md#speech-and-singing--speak-and-sing).
A high `spread` lets the back remain open even when the front closes.
`weight` changes the amount of tissue involved in the vibration.
`adduction` draws the two sides together. The same setting can have
different effects with a different pressure or vowel.

- **Respiration.** The [chest](../crates/vocal/src/synthesis/tract/physical/chest.rs)
  integrates air use and a simplified recoil curve when `lungs` is
  present. The score requests pressure. The instantaneous flow depends on
  the glottis and the pressure on both sides. Pauses allow replenishment.
  The separate inhale sound is an audible performance cue.
- **Phonation.** [Two moving layers](../crates/vocal/src/synthesis/tract/physical/folds.rs)
  approximate the lower and upper cover of a symmetric fold pair. Pressure,
  elasticity, damping, contact and coupling govern the motion. The solver
  integrates the opening along the folds, and evaluates contact and
  pressure exposure at three positions when the opening is tapered.
  Both the load and the airflow see the same rounded fold edges.
  Airflow includes viscous loss, inertia and a pressure drop that grows
  with speed. The [ventricle](../crates/vocal/src/synthesis/tract/physical/waveguide/ventricle.rs)
  stores compressed air above the folds. The pressure driving flow out
  of this chamber acts back on the glottis in the same step. The pitch
  command sets a starting stiffness and mass ratio. A feedback loop trims
  stiffness from actual cycles. There is no periodic forcing at the note
  frequency. Phonation can fail.
- **Articulation.** [Tongue and jaw motion](../crates/vocal/src/synthesis/tract/physical/geometry.rs)
  blends adjacent IPA postures and applies local constrictions. Twelve
  control widths drive 22 oral sections. A velar port couples a 16-section
  nasal path. [The waveguide](../crates/vocal/src/synthesis/tract/physical/waveguide.rs)
  models returning pressure waves, yielding walls, a sinus, the load
  below the glottis and radiation at the lips and nostrils. Pressure and
  flow advance at 48 kHz. The voice emits mono at 24 kHz.
- **Noise and gain.** A turbulent oral jet, leakage and aspiration supply
  aperiodic energy. Some fricative and release cues, pressure trajectories,
  muscle fluctuations and level compensations are empirical. The model
  assumes a symmetric fold pair and a branched one-dimensional airway.
  It cannot resolve three-dimensional tissue deformation or airflow.

For evidence behind these choices, including failed interventions, see
the [lab notebook](voice-lab-notebook.md). For phonetics and musical
performance, see [From speech to singing](voice-research.md).

## Hold a steady note

A long, single-pitch vowel with a physical profile can start vibrato
without making the listener wait longer for a longer note. As the pitch
moves, the harmonics pass through the tract's resonances and change
level. The automatic gesture leaves room for that change. It acts
gradually as `support` increases and as the performance moves from
speech into song.

The vowel needs more than 550 ms and room for one cycle after the
vibrato delay and 130 ms entrance. Explicit pitch bends or level
contours, a syllable vibrato depth or rate, movements on those controls,
edited phones, diphthongs and turns keep their previous treatment.
For a *messa di voce*, write the rise and fall in gain. See
[the singer comparisons](voice-lab-notebook.md#22-december--let-the-resonances-shape-vibrato).

## Start a difficult note

A high vowel can fall silent while the singer still has air. Compare
three ways of starting and sustaining the same 650 Hz /ə → i/ change
with [voice_onset](../crates/vocal/examples/voice_onset.rs). Each
command writes 0.8 seconds of 24 kHz mono audio. The player below
leaves headroom for loud resonances.

```sh
cargo build --release -p lovelace-vocal --example voice_onset
for mode in raw prepared feedback
do
  target/release/examples/voice_onset "$mode" front |
    ffplay -v error -nodisp -autoexit -f f32le -ar 24000 -ch_layout mono -af volume=0.4 -
done
```

Try `back` for /ɑ → u/ at 785 Hz or `easy` for the same front-vowel
change at 220 Hz. In `prepared` the folds come together briefly as the
pressure rises. In `feedback` the controller also watches the range of
glottal flow over about two periods, with a 5 ms minimum. It raises
adduction when oscillation weakens and lets it relax when oscillation
recovers. The measurement comes from `PhysicalVoice::probe`. It does
not require a microphone or a voice pack. This example exposes the
tradeoff between an intentional breathy sound and reliable oscillation.

For an attack from silence you can also vary just the lung pressure.
[`PressurePreparation`](../crates/vocal/src/synthesis/tract/physical/pressure_preparation.rs)
takes a steady target and an extra 0–400 Pa. Start its clock at the
beginning of the attack. Sample `pressure_at(elapsed)` when setting each
new pressure target. A 50 ms rise and a 20 ms plateau are followed by
70 ms of recovery. After 140 ms the value is exactly the requested
pressure. The peak respects the 2,000 Pa limit and a zero target stays
silent. With zero boost this gives a plain 50 ms rise.

The [pressure sweep](#sweep-pitch-and-pressure) lets you hear both
attacks at the same pitch and posture. A boost can sound quite loud.
Use this explicitly for a new attack that needs help. Scores and
continuous transitions keep their existing pressure gestures.

## Play a new line from IPA

Listen to [A star in the window](../examples/voice/imitation/star.wav).
One voice begins with “Listen”, moves into song and asks “Will you
stay?” The [score](../examples/voice/imitation/star.tsv) has four
tab-separated columns for IPA, seconds, MIDI note and degree of
singing. The last syllable of “window” has three notes on one
vowel. The amount of singing runs from 0 to 1. An underscore gives
the body time to release pressure.

From the repository root, build both examples and use a fresh output
directory. No recording or Kokoro installation is needed.

```sh
cargo build --release -p lovelace-vocal --example voice_imitation --example voice_mirror
uv run --script scripts/trace_voice.py score examples/voice/imitation/star.tsv star
```

Play `star/physical.wav`. Switch to `--profile am_michael` in a second
directory to hear the other voice. For the version above, add a small
vibrato to the final note and let the breath, folds and mouth adjust
with it. Listen to `star-turn/physical.wav` or replay the movement
alone.

```sh
body=target/release/examples/voice_mirror
uv run --script scripts/trace_voice.py shape star/motion.tsv star-turn --renderer "$body" \
  --vibrato 3.17 4.04 36 --vibrato-rate 5.2 --vibrato-support 0.68
uv run --script scripts/trace_voice.py render star-turn/motion.tsv again.wav --renderer "$body"
```

The [controller](../scripts/voice_coach.py) reads ahead in a written
phrase. A duration estimate distributes time among the phones, a
first network predicts an acoustic target and a second predicts 39
physical controls every 5 ms. Both learned from synthetic examples.
The [weights](../examples/voice/imitation/coach.npz) are sufficient
to plan a new phrase. The Rust simulator produces every sample.
Only the movement and the simulator are needed for replay.

- **Timing.** Written rows keep their duration. `--native-time` keeps
  the planner's original phone lengths. `--timing star/timing.txt`
  reuses the saved sample counts with the same phone sequence.
- **Pitch.** `--intonation 0` keeps the planner's pitch. The default
  0.86 also uses the learned inflection in speech. Fully sung notes
  follow their written contour. A pitch command changes the tissue
  loading. It cannot guarantee a sounding note.
- **Long notes.** `--hold` keeps the main vowel of a long note and
  moves the glide in “stay” or “light” closer to its end. It applies
  to fully sung rows of at least 1.05 seconds with a single pitch.
  Pitch and timing stay the same. A note whose shorter version needs
  a very different mouth shape or pressure keeps its original
  movement. `metrics.json` lists each changed vowel under `holds`.
  The middle of a held vowel can sound too still.
- **Movement.** Edit `motion.tsv` for individual gestures, or use
  `shape` for a [continuous curve](#imitate-one-take). This file
  gives absolute positions and pressures. The
  [unassisted player](#move-the-singer-without-a-recording)
  below uses relative edits to the planner's own movements.

These results cover short English phrases in two profiles. A sustained
vowel may change colour abruptly. The planner works offline and can
use future context. See the [development measurements](voice-lab-notebook.md#22-december--learning-what-a-movement-will-sound-like)
for the training sources and limitations.

## Move the singer without a recording

The [room score](../examples/voice/imitation/continuum.tsv) goes
from speech into a melody, holds one vowel across three pitches and
returns to speech. Ask the physical instrument when each phone begins,
then give it a row of movements every 5 ms. This works without a voice
pack or a recording. Use the repository root and a fresh directory.

```sh
cargo build --release -p lovelace-vocal --example voice_imitation
uv run --script scripts/voice_score.py render examples/voice/imitation/continuum.tsv room --profile af_heart
```

Listen to `room/physical.wav`. To play your changes, edit
`room/gestures.tsv` and run the following command.

```sh
uv run --script scripts/voice_score.py replay room room-edited.wav
```

The bundle holds the IPA score, phone lengths, named gesture columns
and a record of the voice and noise seed. Replay works even if you
delete the preview. Use a fresh output path for each take.

The first performance follows the score. In the numbered data columns,
raise column 3 from 1 to 1.1 over a vowel to try more breath pressure.
Column 4 moves the folds together. Columns 9–20 scale the area of
the airway from the throat to the lips. Change column 1 to give a
pitch in Hz. Zero follows the native pitch at each sample, including
glides between notes. Between an edited and an unedited frame the
voice blends the requested Hz with the native pitch as it moves.
The Rust example's older `render` command still requires an explicit
pitch on every frame.

With `scripts` on your Python path, use [`Score`](../scripts/voice_score.py) to inspect
`phones`, `pitch_hz` and `sung` before rendering. This example narrows
the front of the mouth during a long vowel. Each row represents 120
samples. The final row supplies the endpoint for interpolation.

```python
from pathlib import Path
from voice_score import Score, create_bundle

text = Path("examples/voice/imitation/continuum.tsv").read_text()
score = Score(text, profile="af_heart")
vowel = max((p for p in score.phones if p.nucleus), key=lambda p: p.end - p.start)
movement = score.neutral_motion()
movement[(vowel.start + 119) // 120 : vowel.end // 120, 18:20] = 0.82
create_bundle("rounder", score, movement, seed=47, motor_noise=0.65)
```

The Rust example also exposes the plan. Run
`target/release/examples/voice_imitation plan af_heart room/score.tsv`
to see each transition.

`plan` writes tab-separated rows. The first gives the format
`physical-score-v1`, sample rate, frame spacing in samples, total
samples, phone count and frame count. A `phone` row holds the internal
symbol, first sample, exclusive end sample, zero-based score segment,
stress, word start, vowel nucleus, separate aspiration and offglide
length in samples. A rest has a literal space for its symbol. A
`pitch` row holds Hz and the fraction sung. The last row covers the
endpoint rounded up to a frame. Both values are zero during rests.

To change the rhythm, edit the positive integer sample counts in
`timing.txt` and pass that file as the last argument of `plan`. Use
the new frame count and the same timing file for `play`. Both
commands take `generic` or a named physical profile. Rust callers can
use `physical_score_guide`, `PhysicalFrame::follow_score` and
`render_guided_motion_with_options` directly.

## Imitate one take

Install the [voice pack](../examples/voice/README.md#voices) once for the
capture. Run from the repository root with Rust and `uv`. The examples
use the standard Cargo target directory. Choose fresh output names.

```sh
cargo build --release -p lovelace-vocal --examples
renderer=target/release/examples/voice_imitation
uv run scripts/imitate_voice.py fit examples/voice/imitation/home.tsv take \
  --voice af_nicole --renderer "$renderer"
uv run scripts/voice_spectrum.py take --output home.html
uv run scripts/imitate_voice.py render take higher.wav --transpose 4 --renderer "$renderer"
```

Compare `take/reference.wav`, `take/start.wav` and `take/physical.wav`.
Switch between the sounds at the same cursor in `home.html`. For a
sustained note, select the 0–2 kHz view and loop the middle of the vowel.
Listen separately at the consonant and the release. The viewer equalizes
whole-take RMS and uses a Hann window with a 4,096-point FFT. Its
difference map compares smoothed power. The stored WAVs keep the
original levels. You can pass several fit directories to the exporter.

The [other scores](../examples/voice/imitation) cover a melisma,
speech and a continuous change between registers. Each row has one to
four tab-separated fields. Supply IPA or `_` for a rest, optional seconds,
optional MIDI notes, then an optional sung fraction. Separate note values
and their durations with commas. UTF-8 IPA is required. Blank lines and
lines beginning with `#` are ignored. The fitter accepts up to 20 seconds.

1. The renderer captures the reference, the realized duration of each
   articulation in samples and pitch cues for sung passages. The fitter
   uses autocorrelation to follow the recorded pitch. A written cue
   can resolve an ambiguous period only when the spectrum supports it.
2. Before optimization, the fitter compares three posterior openings
   against the same audio. Use `--initial-spread 0` to start with parallel
   folds. The opening scales with voicing confidence. The starting
   render already uses reference timing, estimated pitch and level.
3. Every 10 ms the solver compares 43 ms windows, using 31 overlapping
   spectral bands and the first seven harmonics. An iterative least
   squares fit estimates changes in the controls by probing the renderer.
   It penalizes abrupt changes in the mouth and over time. It keeps the
   lowest observed weighted spectral error. The full history and
   renderer hash are in `metrics.json`.
4. Replay reads only `score.tsv`, `timing.txt` and `gestures.tsv`.
   Each 120-sample control interval has pitch, gain, a pressure ratio,
   adduction, tension, weight, leakage, added aspiration, 12 oral
   area ratios, a velum offset, separate voicing and jet levels and the
   change in posterior spread. Older 23-field gestures imply zero spread.
   Transposition multiplies the pitch commands while preserving the clock
   and geometry. The folds and resonances can respond differently.

Test sensitivity to the particular realization of turbulence and muscle
motion. Start each fit in a new directory.

```sh
uv run scripts/imitate_voice.py fit examples/voice/imitation/home.tsv ensemble \
  --voice af_heart --renderer "$renderer" \
  --fit-seeds 127 181 --check-seeds 1091 10133 97993
uv run scripts/imitate_voice.py render ensemble replay.wav \
  --seed 1091 --renderer "$renderer"
```

The fit always includes the instrument's default seed. Each extra
training seed adds another physical performance per probe. All share one
trajectory. The solver chooses the trajectory with the lowest mean
training error. `physical.wav` uses the default seed, and
`fit_seed_losses` lists the individual errors at that step. The solver
scores the check seeds only after choosing the trajectory. These checks
hold the words, timing and target recording fixed. Use new phrases and
new notes to test transfer.

For a hold that changes colour too quickly, add `--steady-voicing`
to `fit`. Within runs of confident voicing lasting at least 220 ms,
the solver favors slower changes of pressure, fold contact, tension,
weight and posterior opening. The extra cost fades in after the first
55 ms and disappears 45 ms before the end of a run. It leaves pitch
commands and articulation times alone. The result may still have
irregular cycles. Listen to the attacks and transitions as well as the
middle of the note. This option also works with `--fit-seeds`.

By default the instrument adds small random movements to pressure,
fold posture, jaw and tongue. When the fitted gestures already describe
those changes, try `--motor-noise 0`. The instrument continues to model
flutter, airflow, aspiration, turbulent jets and their interaction with
the moving folds. This option only affects the gesture renderer.

```sh
uv run scripts/imitate_voice.py fit examples/voice/imitation/home.tsv direct \
  --voice af_nicole --steady-voicing --motor-noise 0 \
  --check-seeds 1091 10133 --renderer "$renderer"
uv run scripts/imitate_voice.py render direct repeat.wav --renderer "$renderer"
uv run scripts/imitate_voice.py render direct lighter.wav \
  --motor-noise 0.25 --renderer "$renderer"
```

`fit` and `render` accept amounts from 0 to 1. A nondefault setting
travels with the gestures in a `# motor_noise=` line just below the
header. Older takes use 1. Replay honors the saved amount unless you
override it. In Rust, pass `MotionRenderOptions` to
`render_motion_with_options`. See the [paired replays](voice-lab-notebook.md#22-december--controlling-involuntary-movement).

This is an **offline fit to a known performance**. A low error measures
how closely the solver can reproduce that recording. Many different
postures can explain a similar sound. The result cannot identify a
person's anatomy. `scripts/fit_voice.py` is a separate experiment with
time-varying spectral equalization. It plays no role in physical rendering.

## Test a profile on new conditions

```sh
lab=target/release/examples/voice_lab
"$lab" af_heart reference
"$lab" physical baseline
"$lab" --profile af_heart proposed
uv run scripts/assess_voice.py reference baseline proposed --split dev
uv run scripts/calibrate_voice.py af_heart reference baseline heart.rs --renderer "$lab"
```

The last command regenerates one [profile table](../crates/vocal/src/synthesis/profile).
The choices of speaking register, pace, fold length and overall tract
scale live in [profile.rs](../crates/vocal/src/synthesis/profile.rs).
The table stores pressure, fold and vocal-tract adjustments, a pitch slope
and vowel deviations. No waveforms or learned audio decoder are needed.

To measure speech, run `uv run scripts/measure_speech.py --renderer "$renderer"`.
It renders [44 IPA phrases](../scripts/voice_corpus/speech.tsv) per voice.
Inspect the median ratios of paired durations and the distributions of
pitch. The pace settings use those ratios. Speaking register and
intonation were chosen by hand with the aid of these measurements.

Each capture writes `tokens.tsv` and `mono.f32le`. Use the same renderer
revision on all sides. A full pass takes about 126 MiB per directory.
Of 1,792 tokens, 896 belong to `fit`, 287 to `dev` and 609 to `test`.
Calibration uses the 756 short and long neutral tokens in `fit`. The two
durations and two consonant contexts per cell give 189 combinations of
vowel and pitch. The other trials probe different deliveries. A separate
set of sentences informs the speaking range and pace. Keep the final
split closed while changing the design.

The assessment samples five positions from 30% to 70% of each realized
vowel. It measures 24 normalized spectral bands in 72 ms windows,
harmonic shape, level and pitch coverage. Failed notes remain in the
spectral averages. Comparisons resample whole takes in pairs. These values
are on a different scale from the optimizer's within-take objective.

## Change the sound in flight

```rust
use lovelace_vocal::synthesis::{PhysicalVoice, Voice};

let singer = Voice { model: "physical".into(), ..Voice::default() };
let mut voice = PhysicalVoice::new(&singer).unwrap();
let [a, i] = voice.diphthong_at("aɪ", 220.0).unwrap();
voice.set_target(a, 480).unwrap();
let mut sound = [0.0; 24_000];
voice.render(&mut sound[..18_000]);
voice.set_target(i, 6_000).unwrap();
voice.render(&mut sound[18_000..]);
```

The [streaming interface](../crates/vocal/src/synthesis/tract/physical/live.rs)
preserves pressure, displacement and travel delays between buffers.
Prepare targets with `vowel_at` or `diphthong_at`. Times are samples at
24 kHz. `set_target` ramps from the current posture. `render_sources`
separates mouth and nasal radiation from the turbulent oral jet.
`probe` exposes the current fold, airflow and respiratory state. The
caller supplies the buffers. Initialize the voice outside the audio loop. With zero
requested pressure, the tail fades from 250 to 300 ms and then reaches
exact silence. The instrument still follows the articulation ramp and
retains its remaining air. Renewed pressure fades in over 4 ms.

Try a dry monophonic input with the experimental follower.

```sh
ffmpeg -i input.wav -ar 24000 -ac 1 -f f32le input.f32le
target/release/examples/voice_follow follow 3 --profile af_heart < input.f32le > output.f32le
ffmpeg -f f32le -ar 24000 -ac 1 -i output.f32le output.wav
```

Use an IPA vowel for a fixed mouth shape, `auto` for vowel tracking or
`follow` for additional tract adjustment and unvoiced jets. The second
argument is a pitch shift in semitones. The optional `--profile`
configures both the templates and the instrument. Input samples are analyzed to
drive the physical voice. Automatic tracking uses about 40 ms of history
and prepares a bank of vowel postures before reading. The example
streams raw samples through standard input and output. Device routing,
latency compensation and mixing with the dry signal belong to the host.
The follower handles vowels and pitch better than complete words.

### Follow a voice in 20 ms

Listen to the [guide](../examples/voice/imitation/continuum.wav), then
[Michael three semitones higher](../examples/voice/imitation/room-listener.wav).
Listen for the three notes in “rise” and the return to speech. Both files
have 119,760 samples. Only the first is a Kokoro performance.

For the second, a [small movement model](../examples/voice/imitation/listener.model)
infers the airway shape, fold posture, pressure and turbulent source from
sound. A separate tracker estimates pitch. The same physical instrument
that plays a written score produces the new waveform. Every 5 ms it
can save the 39 commands needed to replay that interval. There is no
guide audio in the mix.

To reproduce the example and compare the two waveforms locally, use
a new output directory.

```sh
cargo build --release -p lovelace-vocal --example voice_mirror
mirror=target/release/examples/voice_mirror
uv run scripts/trace_voice.py listen examples/voice/imitation/continuum.wav room-live \
  --renderer "$mirror" --profile am_michael --semitones 3
uv run scripts/trace_voice.py render room-live/motion.tsv replay.wav --renderer "$mirror"
uv run scripts/voice_spectrum.py room-live --output room-live.html
```

The file adapter accepts a single dry voice, 0.05 to 20 seconds, at
8–192 kHz. It converts to 24 kHz and may raise a quiet input. It saves
the analyzed recording in `reference.wav`, editable `motion.tsv`, the
replayed `physical.wav` and the settings and hashes in `metrics.json`.
Keep the directory local for a private recording. Replay alone needs
just the motion file and the renderer. Run `listen` without the last two
flags for Heart at the input pitch. The two profiles select the anatomy
and movement style, with no requirement to identify the original singer.

For a continuous stream, supply mono 24 kHz little-endian float32
samples. This path keeps input gain fixed and clips finite samples to
±1. At end of input it drains the last blocks and trims the last partial
block to the original sample count.

```sh
"$mirror" --listen examples/voice/imitation/listener.model --profile af_heart \
  --semitones 3 < input.f32le > output.f32le
```

For a host callback, decode [`MovementModel`](../crates/vocal/src/synthesis/revoice/listener.rs)
and construct a stream **off the audio thread**. Share the model between
streams. Pass each take to its own stream.

```rust
use lovelace_vocal::synthesis::{revoice::{AudioHop, MovementModel}, PhysicalProfile};

let model = MovementModel::decode(&model_bytes)?;
let mut stream = model.stream(PhysicalProfile::Heart)?;
assert_eq!(stream.delay_hops(), 4);
for (block, interval) in microphone {
    let input: AudioHop = block;
    if let Some(frame) = stream.push(&input, interval)? {
        output(frame.index, frame.audio, frame.target);
    }
}
while let Some(frame) = stream.finish()? {
    output(frame.index, frame.audio, frame.target);
}
let tail = stream.trailing_target();
```

Each input is 120 samples. The fifth call returns the first aligned
block. The interval may vary by block within ±24 semitones. The tracker
listens at the input pitch. Moving the output too far can break a vowel
or flip the folds into another register. To replay, append the trailing
target from a nonempty take, start a `Renderer::primed` with the same
profile and discard the initial 96 samples. Keep the original length.
The stream handles this alignment for live sound.

Allow extra time for audio devices, buffering and scheduling. The
[measurements](voice-lab-notebook.md#22-december--a-voice-in-four-blocks)
include late blocks on a busy machine. Compare with
[physical posture search](#follow-a-microphone-without-a-model) if you
want a controller with no learned parameters.


### Follow a microphone without a model

The [streaming controller](../crates/vocal/src/synthesis/revoice.rs)
starts by listening to its own instrument. It measures vowel postures at
15 pitches and air jets at several constrictions. It keeps the results
as band powers and levels. Each 5 ms it estimates pitch, voicing, level
and the movement of the airway. A correction pass plays five copies of
the current voice, measures where they differ from the microphone and
moves the tract and folds a little. The final instrument receives only
controls. It can sing at a different pitch while the controller continues
to compare at the original pitch.

Try the spoken question that grows out of the melody in
[the room](../examples/voice/imitation/continuum.wav). Here the generic
instrument plays a minor third higher. It needs no profile, learned
observer, voice pack or transcript.

```sh
cargo build --release -p lovelace-vocal --example voice_mirror
mirror=target/release/examples/voice_mirror
ffmpeg -v error -i examples/voice/imitation/continuum.wav \
  -ar 24000 -ac 1 -f f32le - |
  "$mirror" --geometry 2 --semitones 3 |
  ffmpeg -v error -f f32le -ar 24000 -ac 1 -i - third.wav
```

The binary accepts mono 24 kHz little-endian float32. Supply a dry,
isolated voice. It drains the pending gestures at EOF, including a partial
final block, and returns exactly the input length with no leading delay
in the file. It takes several seconds to measure the instrument at startup.

| `--geometry` | Standard | Responsive | What to listen for |
| --- | --- | --- | --- |
| 0 | 70 ms | 60 ms | The initial pitch and vowel path. Words can be hard to recover. |
| 1 | 95 ms | 75 ms | The first adjustment to colour and level. |
| 2 | 120 ms | 90 ms | More detail in moving vowels and consonants. |
| 3 | 145 ms | 105 ms | The most expensive fit. Check breaths and fricatives by ear. |

Add `--timing responsive` to `--geometry 2` for a 90 ms delay.
It commits pitch earlier and shortens the spectral comparison from
25 to 22 ms. Both settings keep the same pitch observation window
and the same time to choose mouth shapes. The standard setting
is the default. See [the timing study](voice-lab-notebook.md#22-december--committing-a-live-gesture-earlier)
for the tradeoffs on six synthetic phrases.

These are algorithmic delays. The first frame comes on the following
5 ms call. Allow for processing, scheduling and device buffers as well.
For a host, prepare `PreparedVoice::new(None)` once away from the audio
thread. Start each take with `stream(passes)` or
`stream_with_timing(passes, Timing::Responsive)`. Push 120 samples with a
semitone shift, which may change on every call. Read the frame's physical
`target` and aligned `audio` together. At the end call `finish()` until
it returns `None`. Use a worker thread and a buffer. On a busy machine
even a fast average can hide calls that take longer than 5 ms.

For a file, save the same controller's movements and edit the performance.

```sh
uv run scripts/trace_voice.py fit examples/voice/imitation/continuum.wav tracked \
  --renderer "$mirror" --initial stream --passes 3 --iterations 0
uv run scripts/trace_voice.py render tracked/motion.tsv bent.wav \
  --renderer "$mirror" --curve examples/voice/imitation/rise.tsv
uv run scripts/voice_spectrum.py tracked --output tracked.html
```

`--initial stream` defaults to two standard correction passes. It accepts
`--timing responsive` too. Zero offline
iterations saves just the stream's result. More iterations let the
[offline fitter](#fit-a-performance-from-sound-alone) revisit the
whole performance. Its file loader can raise quiet recordings before
analysis. The raw binary leaves the input level alone within ±1.

#### Tame sharp consonants

If an “s” or “sh” jumps out, add `--frication` to either
`voice_mirror --geometry` or `trace_voice.py fit --initial stream`. The optional
controller listens for a strong turbulent jet near the front of the
mouth. It can move the jet and adjust its gain. Replay needs no
special flag. The Rust entry point is
`prepared.stream_with_frication(passes, timing)`.

The gain correction works even with zero passes. One or more passes
also test nearby jet positions in the last pass. Neither changes the
stream delay. [The comparison](voice-lab-notebook.md#22-december--controlling-sharp-consonants)
found quieter peaks in both voices. Some syllables became less distinct.
Compare both versions before choosing the setting.

#### Recover a weak vowel

If “happy” loses its final /i/, try `--aspirated-vowels`. Air passing
through the mouth can preserve the shape of a vowel even when the
pitch tracker no longer hears regular cycles.

```sh
uv run scripts/trace_voice.py fit singer.wav ending \
  --renderer "$mirror" --initial stream --passes 3 --aspirated-vowels --iterations 0
```

The same switch works with `voice_mirror --geometry` and can be combined
with `--frication`. In Rust, prepare the extra sounds once with
`PreparedVoice::new(profile)?.with_aspirated_vowels()?`. The controller
measures 79 extra postures before a take starts. The streaming delay
and replay format stay the same.

Listen for a whispered ending or a buzz creeping into a breath.
[The tests](voice-lab-notebook.md#22-december--the-last-vowel-in-happy)
showed both effects. This option leaves the pitch estimator alone.

#### Keep a soft note after a loud one

If a sung vowel turns into a hiss when the singer backs off, try
`--quiet-notes`. The live guide listens for a recurring period across
several adjacent windows. When it finds one in a gap, the controller
can keep the folds vibrating and turn the resulting sound down.

```sh
uv run scripts/trace_voice.py fit singer.wav soft \
  --renderer "$mirror" --initial stream --passes 3 --quiet-notes --iterations 0
```

For the live pipe use `voice_mirror --geometry 3 --quiet-notes`. In Rust
call `PreparedVoice::new(profile)?.with_quiet_notes()` before starting
the stream. Both timings use their existing lookahead. The option also
works with `--frication` and `--aspirated-vowels`.

Use a single clean voice. This check targets a drop within a performance.
A uniformly faint microphone needs a level adjustment. A quiet note can
start between 78 and 700 Hz. Once established, it can follow vibrato
up to 760 Hz. Rumble can hide the note, and a mechanical hum with
overtones can be mistaken for singing. Listen for changes of vowel
colour even when the pitch is steady.

See [the first quiet-note measurements](voice-lab-notebook.md#22-december--can-the-folds-still-sing-softly)
and [the wide vibrato test](voice-lab-notebook.md#22-december--can-a-note-survive-a-wide-vibrato).

### Drive a physical voice from a recording

[voice_mirror](../crates/vocal/examples/voice_mirror.rs) listens to a
single dry voice. Its optional [observer](../examples/voice/imitation/two-voices.model)
is a small neural network trained to estimate movements. Its outputs
include the width of the airway, the position of an obstruction and
how firmly to bring the folds together. The two moving folds, airways
and turbulent jets produce every output sample. Neither the recording
nor a synthesized guide track is mixed into the output.

Try the [dry recording](../examples/voice/imitation/continuum.wav) made from
[the spoken and sung score](../examples/voice/imitation/continuum.tsv)
with the Heart voice. This plays a minor third above the input. Set
`--semitones 0` to compare consonants at the original pitch.

```sh
cargo build --release -p lovelace-vocal --example voice_mirror
ffmpeg -v error -i examples/voice/imitation/continuum.wav -af apad=pad_dur=0.35 \
  -ar 24000 -ac 1 -f f32le - |
  target/release/examples/voice_mirror \
    --model examples/voice/imitation/two-voices.model \
    --profile af_heart --semitones 3 |
  ffmpeg -v error -f f32le -ar 24000 -ac 1 -i - mirror.wav
```

`--analysis-scale` describes the **input**. It scales the frequencies
where the observer measures energy. Use 1 for the Heart reference and
0.914 for Michael. `--profile` chooses the physical **output** anatomy.
It can be omitted. The example needs the small control file above.
Neither the Kokoro pack nor a speech recognizer is needed.

With `--model`, the raw stream carries one little-endian 32-bit float
per sample. Feed 120 samples every 5 ms at 24 kHz. The program returns
one sample per input sample. The first 600 samples are silent. Budget
25 ms for analysis, a few more milliseconds for the physical response
and additional time for device and host buffers. Send silence at the
end to capture the tail. Route and mix a dry track separately if you
want a double. The current observer works best on its two synthetic
training voices. It often loses consonants or jumps by an octave on
other voices. See the [listening tests](voice-lab-notebook.md#22-december--listening-for-movement).

To implement a different controller, supply `PhysicalWaveguideControls`
to `PhysicalVoice::set_waveguide_target`. Set the **actual** cross
section in mm² at each of the 22 oral sections, from the glottis to the
lips. Include any narrowing near the velum. A `PhysicalJetTarget`
specifies the constriction and obstacle separately. The obstacle
changes immediately, while tract and larynx move over the requested
number of samples. Pass `None` to let the driven jet decay. Invalid
values leave the whole previous gesture in place. For score playback,
saved gestures and direct control, the learned observer is unnecessary.

### Measure a fixed tract

[The impulse probe](../crates/vocal/examples/voice_tract_impulse.rs)
accepts 22 actual oral areas in mm², from the outlet of the laryngeal
ventricle to the lips. It applies one sample of unit volume flow at
the true glottis, starting at rest. The three output channels are lip,
nose and wall radiation at 48 kHz. The numbers are for analysis.
**Do not play the unscaled impulse through headphones.**

```sh
cargo build --release -p lovelace-vocal --example voice_tract_impulse
python3 -c 'print(*([200] * 22))' |
  target/release/examples/voice_tract_impulse 1.0 0 4096 > tract.f32le
```

The optional arguments give the frequency scale (0.5–2), open nasal
port area (0–400 mm²), and response length (1–48,000 samples per
channel). A profile name such as `am_michael` in place of the numeric
scale applies the same length adjustment as the running voice.
Defaults are shown above. The output is raw little-endian
float32. In Python, use `numpy.fromfile("tract.f32le", "<f4").reshape(-1, 3)`.
To examine interference between paths, add the signed channels before
taking the FFT. To locate mouth resonances, inspect the first channel
separately. Nearly closed passages can ring longer than an open vowel.

In Rust, call [`physical_tract_impulse`](../crates/vocal/src/synthesis/tract/physical/live/impulse.rs)
with the same geometry, nasal opening, scale and a mutable slice of
`PhysicalTractRadiation`. The function uses the synthesis waveguide,
with glottal flow prescribed independently of the returning pressure.
It leaves out fold motion, turbulence, microphone gain and output
resampling. A strong peak reveals where the tract can reinforce sound.
Whether a sung note actually excites that peak depends on its source
and the interaction with the moving folds.

### Predict a small change in the airway

[`PhysicalTractResponse`](../crates/vocal/src/synthesis/tract/physical/waveguide/response.rs)
measures one frequency and all 23 local derivatives in two sweeps of the
same fixed tract. Construct a probe once for each frequency of interest.
Each new frame of geometry can reuse those probes without allocation.

```rust
use lovelace_vocal::synthesis::{PhysicalControlError, PhysicalTractResponse};

fn lip_motion() -> Result<(), PhysicalControlError> {
    let probe = PhysicalTractResponse::new(880.0, 1.0)?;
    let mut areas = [110.0; 22];
    let before = probe.evaluate(&areas, 16.0)?;
    let estimate = before.value + 1.01_f64.ln() * before.d_log_width[21];
    areas[21] *= 1.01 * 1.01;
    let after = probe.evaluate(&areas, 16.0)?;
    println!("predicted {estimate}, measured {}", after.value);
    Ok(())
}
```

Here a 1% increase in width means a 2.01% increase in area.
The complex result uses the forward FFT convention and includes
interference between the oral, nasal and wall paths. For an oral
section above the leakage floor, divide its derivative by twice its
area in mm² to get the change per mm². The soft palate uses the
square root of area in cm² as its coordinate. Its first derivative
with respect to that width is zero at closure. Test a small finite
opening when searching for a way out of a fully closed port.

These slopes assume fixed geometry and imposed glottal flow. In a
playing instrument the acoustic load can also change contact between
the folds. Check proposed edits by replaying the performance, especially
near a register change, stop release or first attack.

### Sweep pitch and pressure

A change in register can make the same mouth shape sound very different.
[The pitch and pressure experiment](../scripts/voice_pressure_map.py)
takes one instant from a saved performance and starts 85 fresh notes.
Start with the vowel on “rise” and compare two earlier sounds.

```sh
cargo build --release -p lovelace-vocal --example voice_mirror --example voice_tract_impulse
bin=target/release/examples
uv run scripts/voice_pressure_map.py examples/voice/imitation/continuum.motion.tsv \
  --at 3 --at .4 --at 1.5 --renderer "$bin/voice_mirror" \
  --impulse "$bin/voice_tract_impulse" --output sing.html
```

Open `sing.html` locally. Start at low volume. Choose a square with
a pointer or the arrow keys. Press Space to play the note. Sweep along
a row to hear intervals, or up a column to hear the same pitch with
more air pressure. A sweep preserves the relative level of the notes.
At the top of the scale the second harmonic can overtake the fundamental.

Compare the FFT of the sung note with the passive response in orange.
Each curve has its own reference level. The passive probe uses the
same profile and target airway geometry. The full singer approaches
this geometry over time, and the moving folds respond to the returning
pressure. A resonance can remain visible even when the folds fail to
start. Try [a difficult high vowel](../examples/voice/imitation/high-front.motion.tsv).

```sh
uv run scripts/voice_pressure_map.py examples/voice/imitation/high-front.motion.tsv \
  --at .02 --renderer "$bin/voice_mirror" --prepare-pa 400 \
  --impulse "$bin/voice_tract_impulse" --output high.html
```

Select 650 Pa and +2 semitones, about 780 Hz. **Play both** sounds the
direct note first and the prepared note second. The first can be almost
silent. Switch between the two attacks in the menu to inspect the
same cell's FFT and pitch measurements. The pair shares a playback
gain. Only the first 140 ms of pressure drive differ. Try
`--prepare-pa 200` for a gentler start or omit the flag for the
original single map.
The [attack experiment](voice-lab-notebook.md#22-december--starting-and-sustaining-the-same-note)
separates earlier onsets from newly sustained notes.

With `--prepare-pa`, JSON exports the prepared map alone. Its
`preparation` object records the requested boost and the timing
of each part of the gesture. The axes still describe the steady target.

Use a single `--at` and a new `.json` output for analysis. Times refer
to audible playback, including the 96-sample response adjustment.
The `cells` array runs from low to high pressure, then low to high pitch
within each pressure. Each cell includes 0.72 s of base64-encoded
mono PCM16LE at 24 kHz. All cells in one map share a playback gain.
Measurements refer to the float synthesis before this gain. Missing
measurements are `null`. Onsets are relative to the start of the
pressure ramp. The `response.frequency_hz` grid applies to both the
absolute passive response in dB per unit flow and the relative note
spectra in `spectrum_db`. See the [measurement notes](voice-lab-notebook.md#22-december--when-does-a-fixed-tract-stop-singing).

### Record the movements and play them back

Use `--capture` to save a performance for another physical voice. It
records estimated airway areas, larynx settings, jet controls and
output gains every 5 ms. For example, record the Heart performance
above and try the same movements with Michael's anatomy.

```sh
ffmpeg -v error -i examples/voice/imitation/continuum.wav \
  -ar 24000 -ac 1 -af "apad=pad_len=1920,asetnsamples=n=120:p=1" -f f32le - |
  target/release/examples/voice_mirror --capture \
    --model examples/voice/imitation/two-voices.model > movement.f32le

target/release/examples/voice_mirror --replay --profile am_michael < movement.f32le |
  ffmpeg -v error -f f32le -ar 24000 -ac 1 -i - michael.wav
```

The second command uses only the control stream. Pitch and timing
stay in that stream when changing anatomy. A different anatomy can
move the resonances and change which syllables are clear.

**Binary format.** Each capture row is 39 little-endian 32-bit floats
without a header. The two estimators share the row format.

- `--model … --capture` needs complete blocks of 120 mono samples.
  It emits the first row on block five and one per block thereafter.
  Include silence to finish the phrase.
- `--geometry N --capture` accepts a partial last block and drains at
  EOF. For nonempty input it writes one row per block plus one final
  command for the last 96 samples. Empty input gives no rows.

| Zero-based index | Physical control |
| --- | --- |
| 0–21 | Oral areas from folds to lips, mm² |
| 22–25 | Nasal port area in mm², driving pressure in Pa, adduction, pitch in Hz |
| 26–30 | Tension, weight, aspiration, leakage, spread |
| 31–32 | Fold and oral jet gains, linear |
| 33–36 | Jet position in sections, strength, eddy rate factor, edge |
| 37–38 | Constriction section from 0 to 21, release flag 0 or 1 |

Replay advances through the five startup blocks silently and then
writes 120 samples per row. With the original profile, replay of a
geometry capture matches the aligned output after dropping 96 samples
and keeping exactly the input length. For a learned capture, compare
with the live stream after its 600 initial silent samples. Replay has
one extra block because it renders the final command. For an offline
search, `--replay --batch-frames N` starts a fresh instrument
every N rows and rejects incomplete takes. Check the exit status
before using the result.

### Fit a performance from sound alone

[Trace a voice](../scripts/trace_voice.py) takes one dry mono recording.
The words and melody can be unknown. By default the bundled
[movement estimator](../examples/voice/imitation/two-voices.model)
makes a first pass. An offline search plays candidate movements through
the physical instrument and compares them with the recording. It can use
later sounds to revise earlier movements. Use the live observer above
for continuous input.

Try a line that starts in speech, becomes a melody, and ends in a question.
The second command needs only the resulting `motion.tsv` and renderer.

```sh
cargo build --release -p lovelace-vocal --example voice_mirror
mirror=target/release/examples/voice_mirror
uv run scripts/trace_voice.py fit examples/voice/imitation/continuum.wav room \
  --renderer "$mirror" --profile af_heart --iterations 8
uv run scripts/trace_voice.py render room/motion.tsv room-higher.wav \
  --renderer "$mirror" --curve examples/voice/imitation/rise.tsv
uv run scripts/voice_spectrum.py room --output compare.html
```

`reference.wav` is the analyzed recording, `start.wav` the first physical
pass and `physical.wav` the selected fit. Replay without `--curve`
recreates that fit. Every fit checks that rereading the saved movements
reproduces its selected samples. No recording, score, model file or
voice pack enters replay.

For your own audio, omit `--profile` to start with the generic instrument.
The fitter accepts 0.05 to 20 seconds at 8–192 kHz. It resamples to
24 kHz, raises quiet takes toward an RMS of 0.05 within the available
headroom and records the gain in `metrics.json`. Use a new output
directory for each fit. The default six iterations each run the physical
voice many times. Use `--iterations 0` to save the initial movements
immediately or `--jobs 1` to limit the search to one renderer at a time.

If a sung passage comes back an octave low, try adding
`--pitch-track singing` to `fit`. Low-frequency interference can mask a
note. This option compares a second pitch estimate after removing some
of that low energy. Use it with at least one offline iteration or
with `--refine-holds`. It works with any starting method. Keep the standard track for low
speaking voices. The second estimate can mistake a higher harmonic for
the fundamental there. The option changes which pitches the fitter
requests. Transposition during replay remains independent.

#### Fit a quiet note after a loud word

Use `--pitch-track dynamic` when you can hear a soft held vowel on
its own but the fit turns it into a breath or drops it altogether.
Start with a dry recording of one voice. A fan, a pitched instrument
or several voices can fool the detector. Compare the whole phrase
at a common gain, then listen to the quiet passage separately.

```sh
uv run scripts/trace_voice.py fit take.wav soft \
  --renderer "$mirror" --initial stream --passes 3 --pitch-track dynamic \
  --iterations 6 --refine-holds --balance-joins
uv run scripts/trace_voice.py render soft/motion.tsv soft-replay.wav \
  --renderer "$mirror"
```

This example uses the physical stream to find starting movements.
The offline analysis can look ahead and works with all three starting
methods. Use at least one iteration or `--refine-holds`. A later
`sustain` inherits the pitch track unless you override it. The
[live option](#keep-a-soft-note-after-a-loud-one) affects only the
streaming analysis and has its own switch, `--quiet-notes`.

The fitter looks for repeating cycles across neighboring windows.
At very low levels it also checks for several moving harmonics. When
the evidence is strong it tries enough pressure and fold contact to
start the note, then adjusts the output level. It can reduce a hiss
between harmonics by changing aspiration, leakage and turbulent flow.
When low rumble makes a soft note appear an octave too low, the
fitter checks the original signal for odd harmonics of the lower
pitch. A persistent third harmonic can protect a bass note even if
the fundamental is missing. As the breath pressure dies away, the
fitter also limits how much it can amplify the last vibration of
the tract to match background noise. `reference.wav` keeps that
noise. All the replayed sound comes from the physical instrument.
See [the masked singing test](voice-lab-notebook.md#22-december--following-a-masked-voice).

After an iterative dynamic fit, look for `quiet_notes_fit` in
`metrics.json`. `recovered_hops` counts the 5 ms positions that the
extra analysis accepted. If it is zero the fit uses the singing
track without the extra cost. Otherwise `median_command_error_cents`
describes the requested pitches. `pitch_agreement` measures the
rendered sound on a continuous scale from zero to one. It weights
pitch accuracy by periodicity and level. `penalty_db` is the cost
of weak, mistuned or incorrectly leveled notes added to
`spectral_error_db` during selection. These diagnostics depend on
the fitter's own estimate of the input. The [independent checks](voice-lab-notebook.md#22-december--can-we-hear-the-note-the-guide-found)
also compare the sound to known pitches.

#### Start from geometry alone

To leave out the learned movement estimator, use `--initial geometry`.
This also works without a voice profile. It takes a few seconds to play
the candidate mouth shapes on the instrument, even on a short recording.

```sh
uv run scripts/trace_voice.py fit examples/voice/imitation/continuum.wav bare \
  --renderer "$mirror" --initial geometry --iterations 8
uv run scripts/trace_voice.py render bare/motion.tsv bare-higher.wav \
  --renderer "$mirror" --curve examples/voice/imitation/rise.tsv
```

The first pass tries 79 combinations of jaw, tongue, lips and nasal
opening at 15 pitches, plus 22 sources of turbulent sound. It follows
a path through those postures, then refines the individual movements
using the same solver as the default fit. Listen to `start.wav` beside
`physical.wav`. The first pass can miss entire words. `--model` and
`--analysis-scale` apply only to `--initial observer`, the default.

All three routes record their starting method and input hashes in
`metrics.json`. Given the same renderer and environment, replay with
no edits should match the SHA-256 of `physical.wav`. Fitting always
uses the input recording, including in the geometry experiment.
[The comparison](voice-lab-notebook.md#22-december--can-the-instrument-teach-itself-the-mouth-shapes)
covers the two approaches on the same phrases.

[The saved example](../examples/voice/imitation/continuum.motion.tsv)
contains the generic instrument's fitted movements for this line.
Play it directly to hear this version without a search or audio input.

```sh
uv run scripts/trace_voice.py render examples/voice/imitation/continuum.motion.tsv bare.wav \
  --renderer "$mirror"
```

#### Refine long vowels

[Hear the physical voice speak, sing and speak again](../examples/voice/imitation/hear-the-rain.wav).
The [score](../examples/voice/imitation/hear-the-rain.tsv) made the guide with Kokoro Heart.
The fitter heard only the audio. Play the [resulting movements](../examples/voice/imitation/hear-the-rain.motion.tsv)
with the generic instrument. No voice pack is needed for this step.

```sh
uv run scripts/trace_voice.py render examples/voice/imitation/hear-the-rain.motion.tsv rain.wav \
  --renderer "$mirror"
```

Listen to the word “rain”. The instrument varies air pressure,
fold contact and shape, tongue, lips and the opening to the nose
while the note moves. The detector selected 2.02–3.19 s for this
gesture. The preceding “I hear” is still quite sharp.

With `--pitch-track dynamic`, a recovered soft vowel starts from
the fitted aspiration and leakage. The fitter reduces them only if
it hears persistent excess noise between the harmonics at matching
pitches. It checks the new vowel against the original for lost
breath as well as added hiss. See the [quiet breath test](voice-lab-notebook.md#22-december--how-much-breath-to-keep).

For a recording of your own, add `--refine-holds` to `fit` or
try `sustain` on a previous fit. These are two ways of applying the
same offline search. Each writes a new directory.

```sh
uv run scripts/trace_voice.py fit singer.wav phrase \
  --renderer "$mirror" --initial stream --passes 3 --refine-holds
uv run scripts/trace_voice.py sustain room room-held --renderer "$mirror"
uv run scripts/voice_spectrum.py room-held --output held.html
```

`sustain` reads the previous `metrics.json`, `reference.wav` and
`motion.tsv`. It verifies the reference and movements against their
recorded digests and replays the movements on the current renderer
for `start.wav`. Check `hold_refinement.previous_physical_wav_matches`
if the executable changed. This compares WAV file bytes, including the
header. The pitch tracker follows the earlier fit unless overridden
with `--pitch-track`. The stand-alone pass reports per-note scores,
leaving the whole-take iteration history empty.

Give the detector at least half a second of stable voiced material.
It can find several notes, leave a passage alone, or occasionally
interpret a slow spoken vowel as singing. The report lists the
selected intervals, whether the replay passed the checks and the
acoustic errors before and after. The `timbre` value combines
weighted spectral penalties. It has no naturalness scale.

Edits fade over 60 ms on either side. Jet commands and movement
rows outside the fades stay unchanged. Later audio can still differ
as the vibrating tissue and air have memory. Accepted changes use
the extended fold controls below. A take that accepts no change
retains its original movement format. This pass costs several seconds
per note and can change a consonant near the release.
[Read the results on unseen phrases](voice-lab-notebook.md#22-december--finding-and-refining-held-vowels).

#### Carry the level across a change of pitch or vowel

[Listen to “Deep blue water”](../examples/voice/imitation/tide.wav).
Michael speaks, sings three long vowels, then speaks again. The
[score](../examples/voice/imitation/tide.tsv) was performed using
Kokoro. We fitted the [movements](../examples/voice/imitation/tide.motion.tsv)
to the recording with the generic instrument. To play the result you
only need the movements and the renderer.

```sh
uv run scripts/trace_voice.py render examples/voice/imitation/tide.motion.tsv tide.wav \
  --renderer "$mirror"
```

To try both refinements on your own recording, compare them from the
same starting fit. Each option automatically requests the held-note
search. Both also work directly on `fit`.

```sh
uv run scripts/trace_voice.py fit singer.wav base \
  --renderer "$mirror" --initial stream --passes 3
uv run scripts/trace_voice.py sustain base joined --renderer "$mirror" --balance-joins
uv run scripts/trace_voice.py sustain base ending --renderer "$mirror" \
  --balance-joins --refine-release
```

`--balance-joins` tries shorter fades of 45 and 30 ms alongside
the usual 60 ms. It can keep a long approach, leave a consonant
sooner and adjust fold gain locally. It checks a full 90 ms on
each side of each boundary. The **increase in absolute level error**
must stay below 1 dB on average and below 4 dB at every sample
on a 5 ms clock. The two ends must pass independently. If adjacent
notes share part of a window, the combined change also has to pass.
Look for `join_refinement` in each note's entry under
`hold_refinement.holds`. A note too close to an edge for that
measurement stays as it was.

`--refine-release` checks the last detected vowel for excess high
frequencies as it fades. It tries changes in aspiration, leakage
and the two source gains during up to 350 ms **after** the core.
It leaves pressure, pitch, tissue and tract shape alone. It can
decline an edit when it hears frication, a fresh attack or later
speech. Inspect `release_refinement` on the last note. Its status
is independent of `accepted`, which refers to the core. A take
with no detected notes has an empty list.

Both searches cost extra physical replays. The whole recording
can score worse even when the sustained vowel matches more closely.
[Read the paired tests](voice-lab-notebook.md#22-december--entering-and-leaving-a-note).

#### Change the shape of the vocal folds

[Listen to “Far beyond the sea”](../examples/voice/imitation/sea.wav).
The [movement file](../examples/voice/imitation/sea.motion.tsv) plays
on the generic instrument without a model file or reference recording.
Kokoro supplied the performance for the offline fit. We marked the
long vowel by hand for this experiment.

```sh
uv run scripts/trace_voice.py render examples/voice/imitation/sea.motion.tsv sea.wav \
  --renderer "$mirror"
```

Two extra columns in `voice-motion-v2` let you change the sound as a
note develops. A ratio of 1 leaves that property unchanged.

| Column | Range | Effect |
| --- | ---: | --- |
| `medial_depth_ratio` | 0.75–1.25 | Scale the effective vertical thickness of the inner face of the folds. |
| `medial_rounding_ratio` | 0.70–1.15 | Change how the two rounded edges narrow the opening and interact with airflow. |

Try moving both ratios toward 1 between 1400 and 2600 ms. Ease in and
out over about 80 ms. Listen for changes in the higher harmonics of
the vowel. Large changes can also affect pitch or stop the vibration.
The [measurements](voice-lab-notebook.md#22-december--where-the-ring-in-sea-comes-from)
explain why the mouth shape matters too.

The Rust method `PhysicalVoice::set_medial_surface(depth, rounding, samples)`
ramps these controls alongside other movements. A new command starts
from the current values and preserves the motion of the folds and air.
A zero duration applies the change immediately. For binary replay,
append the two ratios in table order to each row and pass `--medial`
to `voice_mirror --replay`. The two capture methods still write the
original 39 controls.

For analysis, `voice_mirror --tract-slopes K` takes a row of 22 oral
areas and a velum area in mm² followed by K frequencies in Hz. Use
1–64 frequencies from 0 to 24,000 Hz on the internal 48 kHz clock.
For each frequency the reply gives 22 magnitude slopes in dB per
natural log of effective oral width, then one slope in dB per square
root of velum area in cm². Both directions use little-endian float32.
Use `--with-gain` to append the radiation magnitude in dB per unit
glottal flow after each set of 23 slopes. The floor is −180 dB.
Match the playback profile with `--profile`. In Python,
`Renderer.tract_response(areas, frequencies)` returns the gain and
slopes separately and accepts either a shared frequency grid or one
per row. These calculations assume a stationary tract and fixed flow.
Always check the result by replaying the moving instrument.

#### Let vibrato build on a note

Compare [the fitted “sea”](../examples/voice/imitation/sea.wav)
with [the same take with vibrato](../examples/voice/imitation/sea-reflex.wav).
The syllables, breath, timing, and all the oral movements are the same.
The edit changes how the folds are loaded for pitch.

```sh
mirror=target/release/examples/voice_mirror
motion=examples/voice/imitation/sea.motion.tsv
uv run scripts/trace_voice.py shape "$motion" singing --renderer "$mirror" \
  --vibrato 1.08 2.88 60
```

Mark the start and end in seconds inside a voiced note. The third
number is the nominal peak excursion from its pitch centre in cents.
Try 35 for a lighter shimmer, 95 for a broad swing, or 0 to ease out
existing vibrato. A slow bend can continue through the gesture.
Select at least 230 ms to allow for the two 115 ms fades. For several
audible cycles give the motor a longer vowel.

| Option | Default | Effect |
| --- | ---: | --- |
| `--vibrato START END CENTS` | | Set the depth from 0 to 120 cents. Repeat for successive notes. |
| `--vibrato-rate HZ` | 5.4 | Tune the feedback delay for 3.5–8.25 Hz. |
| `--vibrato-lead SECONDS` | 0.22 | Give the motor up to 0.55 s to build before the note. Use 0 to hear its entrance. |
| `--vibrato-variation AMOUNT` | 0.18 | Set the strength of the motor disturbance from 0 to 0.35. At 0 only the starting impulse remains. |
| `--vibrato-support AMOUNT` | Off | Coordinate pressure, fold posture and vocal tract from 0 to 1 on each note. |
| `--vibrato-seed N` | 722 | Start a repeatable sequence with an integer from 1 to 4294967295. Each further note advances the seed by one, wrapping to 1. |

The motor sets a tendency. Individual cycles can exceed the requested
depth, and short notes can end before they reach it. Each edit uses a
preview to check the input and the resulting pitch. A gap in voicing,
a sharp pitch step, or a full-scale peak in the new sound can prevent
an edit. The operation writes the verified performance to a new
directory only when all the gestures succeed. It applies the notes in
the order supplied, then any `--terminal-nasal` so the murmur can
follow the last pitch. To change the motor settings from one note
to the next, run `shape` again on the new `motion.tsv`.

For a live host use [`ReflexVibrato`](../crates/vocal/src/synthesis/tract/reflex.rs).
Create it once per performer. Multiply `advance()` by the current
depth in semitones once per 5 ms input block. Add that interval to
the transposition passed to `Revoicer::push`, keeping the sum within
±24 semitones. This adds to any vibrato in the microphone signal.
The offline edit above first estimates the slower trend within the note.

To inspect the motor in isolation, `voice_mirror --reflex 5.4 0.18 722 400`
writes two seconds of control movement. Each little-endian float32 is
a normalized excursion at 5 ms spacing. It takes no audio input.
See [the experiments](voice-lab-notebook.md#22-december--a-vibrato-that-starts-with-a-push)
for timing, calibration and limits.

#### Let breath and posture follow the pitch

Listen to “sea” up a fifth with [pitch alone](../examples/voice/imitation/sea-fifth.wav)
and [coordinated vibrato](../examples/voice/imitation/sea-supported.wav).
The pitch command and both output gains are identical. Listen for how
the vowel brightens and fades during each swing in pitch.

```sh
mirror=target/release/examples/voice_mirror
motion=examples/voice/imitation/sea.motion.tsv
uv run scripts/trace_voice.py shape "$motion" fifth --renderer "$mirror" \
  --transpose 7 --retarget --vibrato 1.08 2.88 68
uv run scripts/trace_voice.py shape "$motion" supported --renderer "$mirror" \
  --transpose 7 --retarget --vibrato 1.08 2.88 68 --vibrato-support 1
```

After changing the key and laying down the pitch gesture, the editor
listens to three extra performances. Each varies one group of controls.
The first moves lung pressure. The second changes fold contact,
weight and posterior opening together, plus edge rounding in v2 files.
The third coordinates five overlapping regions of the oral tract.

The editor uses those responses to choose the strength and timing of
each movement. The setting scales all three together, from 0 for pitch
alone to 1 for the full correction. Try 0.4 for a smaller change.
The editor tests its choice with a fourth replay, then saves the
movements in the same format as the input to the vibrato step. The
extra work happens offline. Replaying the new `motion.tsv` costs
the same as playing any other motion of that duration and format.

Choose a clear sustained vowel with room for at least two cycles.
The support measurement listens between 70 and 980 Hz. A short
or uncertain note, a zero-depth edit, a less stable result or a
failure to improve the measured response leaves the pitch-only
edit intact. Check `vibrato[].support` in `metrics.json` for each
decision. Accepted edits include the movement coefficients in phase
with pitch and a quarter cycle ahead, and the weighted error in
dB per semitone. This measures the [chosen acoustic response](voice-lab-notebook.md#22-december--what-moves-with-the-note).
A different target may suit a different singer.

#### Shape the last consonant

Try a final /ŋ/ on “And the bells will ring”. The [input motion](../examples/voice/imitation/bells.motion.tsv)
loses the voiced ending. The [edited voice](../examples/voice/imitation/bells-nasal.wav)
carries the preceding vowel into a hum as the back of the tongue
closes against the palate.

```sh
mirror=target/release/examples/voice_mirror
motion=examples/voice/imitation/bells.motion.tsv
uv run scripts/trace_voice.py render "$motion" before.wav --renderer "$mirror"
uv run scripts/trace_voice.py shape "$motion" ringing --renderer "$mirror" \
  --terminal-nasal ŋ 2.075
```

Use `m` for lip closure, `n` for the tongue tip or `ŋ` for the
tongue body. Mark the final consonant's onset in seconds from the start
of the audio. The command needs a voiced vowel immediately before it
and at least 85 ms for the murmur and release. The mark may fall
between two 5 ms movement rows.

The nasal passage opens ahead of oral contact. The movement can start
124 ms before the mark and end up to 235 ms after it. The new ending
carries the vowel's air supply, tissue, pitch and mouth shape into the
closure. It reduces turbulence, closes the oral path, adjusts the fold
gain from a preview, and lets the pressure and sound fall together.
With extra quiet time available, the controls return to the original
rows over the last 18 ms. The acoustic state can continue to decay.

Use a new output directory. It receives editable `motion.tsv`,
`physical.wav` and `metrics.json` with the changed row range and file
hashes. Replay includes the original anatomy, duration and v1 or v2
format. The operation needs only a motion file and the instrument.

A weak lead-in, a later attack after a pause, a missing murmur or a
loud release can prevent an edit. This check can also flag a noisy
ending in a previous fit. Mark the onset by ear. Two overlapping
gestures can be mistaken for a single ending. The three places of
closure can sound similar, especially after /i/.

#### Change key without losing the vowel

Listen to [the fitted performance](../examples/voice/imitation/hear-the-rain.wav)
and [the edit](../examples/voice/imitation/rain-lift.wav). The singer
speaks, lifts the word “rain” by three semitones, holds the vowel with
a light vibrato, then returns to speech.

```sh
mirror=target/release/examples/voice_mirror
takes=examples/voice/imitation
uv run scripts/trace_voice.py shape "$takes/hear-the-rain.motion.tsv" lifted \
  --renderer "$mirror" --curve "$takes/rain-lift.tsv" --retarget \
  --vibrato 2.215 3.18 48 --vibrato-rate 5.2
```

The [curve](../examples/voice/imitation/rain-lift.tsv) also varies
pressure and level. For a whole phrase, try `--transpose 4` in
place of `--curve`. Either option can be used on its own. Combine
them to add a constant interval to a moving melody. Use `shape`
to keep editable [movements](#record-the-movements-and-play-them-back)
in the new directory alongside `physical.wav` and `metrics.json`.
A fresh `render` of the saved rows plays the edit without needing
the original recording, curve or retargeting step.

`--retarget` is an optional offline check for a nonzero pitch change.
The instrument plays the movement at both pitches with your written
level and pressure changes. On steady, reliably voiced portions it
tries to bring the new vowel closer to the original in loudness and
harmonic balance. It can adjust the fold gain and, for shifts up to
an octave, the oral widths and the depth and rounding of the fold
edges. An accepted fold edit can upgrade a v1 file to v2. Large
transpositions can still whistle or lose voicing.

The `pitch_retarget` entry in `metrics.json` lists the adjustments.
Each pair in `notes[].rows` gives a zero-based first row and an
exclusive end row, in 5 ms steps. `oral` and `medial` indicate the
two kinds of posture change. An assisted note can have level
correction alone. Short or unstable material can keep the plain
pitch change. The report also lists any out-of-range pitch commands
limited in inactive passages and counts saturated fold gains.
Detected out-of-range voiced pitches are rejected.

The order is always the same. Apply the written curve and key,
try the vowel correction, perform any vibrato gestures in the order
given, then shape the final nasal. A curve containing just gain
or pressure works without `--retarget`. See the [listening tests
and limits](voice-lab-notebook.md#22-december--a-vowel-in-another-key).

#### Change the performance

For audio alone use `render --transpose 3`. To change the contour,
edit [rise.tsv](../examples/voice/imitation/rise.tsv). The
`seconds` column increases along the original take. Include any of the
following columns. Changes interpolate linearly, holding the nearest
value beyond each end of the curve.

| Column | Effect |
| --- | --- |
| `semitones` | Add an interval to the changing pitch. The total including `--transpose` must stay within ±24 semitones. |
| `gain_db` | Adjust both source levels together from −60 to +18 dB. |
| `pressure_ratio` | Multiply driving pressure by 0–2. This can change the timbre or stop phonation. |

Transposition includes the same fold gain compensation as live
playback. The instrument rejects changes outside its physical limits.
For finer control edit the unit-labelled columns in `motion.tsv`.
Preserve the first two lines, the number of rows and the 5 ms grid.
Try changing `velum_mm2` over a few rows approaching a nasal consonant,
or `spread_fraction` on a sustained vowel. On `render` you can override
anatomy with `--profile`, including `--profile generic`. The `shape`
command retains the anatomy from the movement file.

The inverse problem has several solutions. Spectral agreement can
improve even when measured tongue motion agrees less well. Listen to
the consonants, low endings and changes in vowel quality. See the
[experiments and limitations](voice-lab-notebook.md#22-december--movements-from-an-unscored-recording).

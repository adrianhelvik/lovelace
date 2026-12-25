# Lovelace Language Specification

**Version:** 0.1.0-draft
**Status:** Draft

## 1. Introduction

Lovelace is a domain-specific language for digital music creation. It combines:

- **Signal processing** primitives (like Faust)
- **Pattern sequencing** (like TidalCycles)
- **Song structure** (like traditional DAWs)
- **Functional programming** (like Haskell/ML)

The language enables expression at multiple levels of abstraction—from low-level signal math to high-level song arrangement—while maintaining composability throughout.

### 1.1 Design Principles

1. **Layered abstraction**: Users can work at any level, from `fn(t: Time) -> float` to `song { section { track } }`
2. **Composability**: Everything composes. Instruments, effects, patterns, and sections are all transformable and combinable.
3. **Explicit over implicit**: Operators have single meanings. Context inheritance is explicit with `ctx`.
4. **Musical ergonomics**: Syntax optimized for musical concepts (ratios, durations, pitches).
5. **No artificial limits**: The type system supports arbitrary complexity when needed.

---

## 2. Lexical Structure

### 2.1 Comments

```
// Single line comment

/*
   Multi-line
   comment
*/

/// Documentation comment (attaches to following declaration)
```

### 2.2 Identifiers

```
identifier     = letter (letter | digit | '_')*
letter         = 'a'..'z' | 'A'..'Z'
digit          = '0'..'9'
```

Reserved words:
```
fn let var const ctx type match if else for while in
import export from as
synth instrument effect track pattern drums section song piece
layer bus master node mod
audio sample duck
true false
```

### 2.3 Operators

**Prefix operators** (no whitespace after operator):
```
@    Context-dependent reference (see 2.3.1)
~    Modulation binding             ~lfo, ~envelope
-    Numeric negation               -5, -0.5
!    Boolean negation               !condition
```

**Infix operators** (whitespace around operator):
```
// Modulation (see 4.6.2a)
~    Modulator on an effect value   800hz ~ lfo(1/4) * 2oct

// Composition
->   Signal flow                    osc -> filter -> amp
|>   Transform/pipe                 pattern |> transpose(5)
+    Parallel composition           track_a + track_b
>>   Sequential composition         intro >> verse >> chorus

// Arithmetic
+    Addition                       a + b
-    Subtraction                    a - b
*    Multiplication                 a * b
/    Division                       a / b
^    Exponentiation                 a ^ 2
%    Modulo                         a % b

// Comparison
==   Equality                       a == b
!=   Inequality                     a != b
<    Less than                      a < b
<=   Less or equal                  a <= b
>    Greater than                   a > b
>=   Greater or equal               a >= b

// Logical
&&   Logical and                    a && b
||   Logical or                     a || b

// Range
..   Inclusive range                0.0..1.0
```

**Whitespace significance for operators:**
- `4/4` (no spaces) = time signature or ratio literal
- `4 / 4` (spaces) = arithmetic division

### 2.3.1 Context-Sensitive Operators

**The `@` operator** has different meanings depending on context:

| Context | Form | Meaning |
|---------|------|---------|
| Instruments | `@pitch`, `@velocity`, `@gate`, `@note` | Note input attributes |
| Effects | `@input` | Effect input signal |
| Rate annotation | `@audio`, `@control` | Sample/block rate specifier |
| Note patterns | `@attr` | Custom note attribute reference |

**Overloaded infix operators:**

| Operator | Context | Meaning |
|----------|---------|---------|
| `+` | Numeric | Addition |
| `+` | Tracks/Patterns | Parallel composition |
| `+` | Time signature (no spaces) | Additive meter `3+3+2/8` |
| `>>` | Patterns/Notes | Sequential composition |
| `>>` | Sections | Sequential arrangement |

### 2.4 Literals

#### Numeric Literals

```
integer        = digit+
float          = digit+ '.' digit+
ratio          = digit+ '/' digit+          // no spaces: 1/4, 3/8, 7/16
```

#### Duration Literals

```
duration       = ratio                       // 1/4, 1/8 (musical)
               | number 'bars'               // 4bars, 8bars
               | number 'ms'                 // 100ms, 500ms
               | number 's'                  // 1s, 2.5s
               | number ':' number           // 1:30 (minutes:seconds)
               | number ':' number ':' number // 0:01:30 (h:m:s)
```

#### Frequency Literals

```
frequency      = number 'hz'                 // 440hz
               | number 'khz'                // 2.5khz
```

#### Amount Literals

The amount of a modulator (see 4.6.2a) carries its unit:

```
octaves        = number 'oct'                // 2oct, 0.5oct
percent        = number '%'                  // 40%, 12.5%
```

`40%` with nothing right after the `%` is a percent. With an operand right
after it, as in `10%3`, the `%` is the remainder operator.

#### Pitch Literals

```
pitch          = note_name octave            // C4, F#3, Bb2
note_name      = 'A'..'G' accidental?
accidental     = '#' | 'b'
octave         = digit+
```

#### Decibel Literals

```
decibel        = sign? number 'db'           // -6db, +3db, 0db
sign           = '+' | '-'
```

#### Time Signature Literals

```
time_sig       = digit+ '/' digit+           // 4/4, 7/8 (no spaces)
               | additive_time
additive_time  = digit+ ('+' digit+)+ '/' digit+  // 3+3+2/8
```

#### String Literals

```
string         = '"' character* '"'
```

#### Boolean Literals

```
boolean        = 'true' | 'false'
```

---

## 3. Type System

### 3.1 Primitive Types

| Type | Description | Examples |
|------|-------------|----------|
| `int` | Integer | `42`, `-7`, `0` |
| `float` | Floating point | `3.14`, `-0.5`, `1.0` |
| `bool` | Boolean | `true`, `false` |
| `string` | Text | `"hello"`, `"C4"` |

### 3.2 Musical Types

| Type | Description | Examples |
|------|-------------|----------|
| `Pitch` | Musical pitch | `C4`, `F#3`, `440hz` |
| `Duration` | Time length | `1/4`, `8bars`, `500ms` |
| `Time` | Point in time | `beat(4)`, `bar(2)`, `30s` |
| `TimeSignature` | Meter | `4/4`, `7/8`, `3+3+2/8` |
| `Frequency` | Cycles per second | `440hz`, `2.5khz` |
| `Decibel` | Logarithmic amplitude | `-6db`, `+3db` |
| `Ratio` | Fraction | `1/4`, `3/2` |
| `Key` | Tonal center | `C major`, `F# minor` |
| `Scale` | Note collection | `dorian`, `mixolydian` |
| `Chord` | Simultaneous pitches | `Cmaj7`, `[C E G B]` |
| `Note` | Note event with attributes | See 3.2.1 |

#### 3.2.1 Note Type

A `Note` represents a musical event with the following accessible fields:

| Field | Type | Description |
|-------|------|-------------|
| `pitch` | `Pitch` | The note's pitch |
| `freq` | `Frequency` | Frequency in Hz |
| `duration` | `Duration` | How long the note plays |
| `velocity` | `0.0..1.0` | Attack intensity |
| `gate` | `bool` | Whether note is on |
| `interval` | `Interval?` | Interval name if specified |

#### 3.2.2 Chord Type

A `Chord` represents simultaneous pitches with named accessors:

| Field | Type | Description |
|-------|------|-------------|
| `root` | `Pitch` | Root note |
| `third` | `Pitch` | Third |
| `fifth` | `Pitch` | Fifth |
| `seventh` | `Pitch?` | Seventh if present |
| `octave` | `Pitch` | Root an octave up |
| `notes` | `[Pitch]` | All notes as array |

#### 3.2.3 ChordChange Type

A `ChordChange` represents a chord with its duration in a progression:

| Field | Type | Description |
|-------|------|-------------|
| `chord` | `Chord` | The chord |
| `duration` | `Duration` | How long chord lasts |

### 3.3 Signal Types

```
Signal<T>      = fn(t: Time) -> T
Instrument     = fn(note: Note) -> Signal<float>
Effect         = fn(Signal<float>) -> Signal<float>
Easing         = fn(t: 0.0..1.0) -> 0.0..1.0
Mod<T>         = Signal<T>  // alias for clarity
```

### 3.4 Compound Types

```
// Arrays
[T]            = array of T                  [1, 2, 3], [C4, E4, G4]

// Tuples
(T, U, ...)    = tuple                       (440hz, 0.5)

// Records
{ field: T }   = named fields                { freq: 440hz, amp: 0.5 }

// Functions
fn(A) -> B     = function type               fn(float) -> float

// Optional
T?             = optional (T or none)        Pitch?

// Union
T | U          = union type                  "clean" | "growl" | "acid"

// Pattern
Pattern        = sequence of musical events  See 3.4.1
```

#### 3.4.1 Pattern Type

A `Pattern` is a sequence of musical events (notes, chords, rests). Patterns support:

**Methods:**
```
pattern.segment(change: ChordChange) -> Pattern  // Extract notes for chord change
pattern.len() -> int                             // Number of events
pattern.duration() -> Duration                   // Total duration
```

**Operators:**
```
a >> b         // Sequential composition: a then b
pattern |> fn  // Apply transformation function
```

### 3.5 Range Types

```
T..U           = range constraint            0.0..1.0, 20hz..20000hz
```

### 3.6 Type Aliases

```
type Envelope = Signal<float>
type FilterType = "lp" | "hp" | "bp" | "notch"
```

---

## 4. Declarations

### 4.1 Constants

```
const NAME = value

// Examples
const BPM = 128
const KEY = F minor
const CHORD_PROG = [Dm7, G7, Cmaj7, A7]
```

Constants are immutable and can be exported.

### 4.2 Let Bindings

```
let name = expression
let name: Type = expression

// Examples
let cutoff = 800hz
let pattern = bass_line |> transpose(5)
```

Let bindings are local to their scope and not inherited.

#### 4.2.1 Mutable Bindings

```
var name = expression
var name: Type = expression

// Examples
var current_note = C4
var iteration = 0
```

Mutable bindings can be reassigned within their scope. Use sparingly; prefer immutable `let` where possible.

### 4.3 Context Variables

```
ctx name = value

// Examples
ctx tempo = 128
ctx time = 4/4
ctx key = C major
ctx swing = 0.15
```

Context variables are inherited by child scopes and can be overridden.

### 4.4 Functions

```
fn name(param: Type, ...) -> ReturnType {
  body
}

// With generics
fn name<T>(param: T) -> T { ... }

// With constraints
fn name<T: Numeric>(param: T) -> T { ... }

// Examples
fn double(x: float) -> float { x * 2 }

fn add_octave(inst: Instrument) -> Instrument {
  fn(note: Note) -> Signal<float> {
    let original = inst(note)
    let octave = inst(note |> transpose(12))
    fn(t) { original(t) + octave(t) * 0.5 }
  }
}
```

### 4.5 Synthesizers

```
synth name = expression

synth name {
  node ...
  out = ...
}

instrument name(params...) {
  node ...
  out = ...
  macro ...
}
```

See Section 6 for full synthesizer syntax.

#### 4.5.1 Instrument vs Synth

**`instrument`** defines a parameterized template that can have parameters and macros:

```lovelace
instrument scary_bass(aggression: 0.0..1.0 = 0.7) {
  node osc = saw(freq: @pitch)
  node filter = lpf(freq: 200 + aggression * 600)
  out = osc -> filter

  macro intensity(0.0..1.0) {
    aggression: value * 0.5
  }
}
```

**`synth`** defines a concrete instance. Can be a simple chain, instrument instantiation, or graph:

```lovelace
// Simple chain (see 6.1.2 for which stages run per note)
synth lead = saw(@pitch) -> lpf(1200) -> adsr(0.01, 0.2, 0.6, 0.3)

// Instantiation from instrument template
synth main_bass = scary_bass(aggression: 0.8)

// Graph form
synth pad {
  node osc = sine(freq: @pitch)
  out = osc -> reverb
}
```

### 4.6 Effects

```
effect name = expression

effect name {
  @input -> processing -> out
}

effect name(params...) {
  ...
}
```

#### 4.6.1 Effects Run in Stereo

Every effect chain processes stereo: the effects after a synth's `adsr` stage,
a track's effects, a bus's effects, the master chain and a clip's track
inserts. A wide source, such as a spread `supersaw` or notes at different pans,
keeps its width through all of them.

- Filters, EQ, delay, drive, saturate, bitcrush and the other per-sample effects
  run the left and the right channel separately, each with its own state. A
  mono source sounds exactly as it does through one channel.
- `compress`, `multiband`, `limit`, `gate`, `transient` and `deess` measure both channels
  together (the louder one) and apply one gain to both, so the image does not
  move.
- `reverb` and `chorus` give the left and the right channel different signals
  on purpose, so even a mono source comes out wide.

A plain signal expression played on its own, such as `play(saw(220) ->
reverb(0.5))`, runs in one channel and plays the left side of its effects.

Filters and EQ bands keep their cutoff below 45 % of the sample rate, so a
cutoff written for 44.1 kHz stays stable at a lower rate. Filter, delay and
reverb tails decay to zero, not to denormal numbers.

#### 4.6.2 Switching an Effect Off

`off(effect)` switches one effect off. The effect keeps its settings in the
text, and the sound passes through it unchanged.

```lovelace
track lead { lead_sound plays melody -> off(lpf(800hz)) -> drive(0.3) }
```

To switch off all of a track's effects, use the track setting `bypass: true`
(see §4.8.3).

#### 4.6.2a Modulators on an Effect Value

A modulator moves a value of an effect while the song plays. The value
before the `~` is the base. The source after it moves the value around the
base, by the amount after the `*`:

```lovelace
track bass "Bass" {
  bass_sound plays bass_notes -> lpf(800hz ~ lfo(1/4, "triangle") * 2oct, 0.3) -> drive(0.3 ~ follow(kick) * 40%)
}
```

Here the cutoff swings two octaves each way around 800 Hz, once per beat,
and the drive rises by up to 40 % of its range when the kick plays.

**Every value of every effect of a track, a bus or the master can take
modulators**, except a choice such as a filter's slope, a compressor's
detector, a band's `on` and a phaser's number of stages. A modulator works
on a value inside a record and in a list as well:
`equalizer(bell1: { freq: 350hz ~ lfo(2hz) * 1oct, gain: -3db })` and
`multiband([120, 1000 ~ lfo(1/2) * 0.5oct, 6000])`. Writing one where it
cannot go is an error that says so.

**The amount is in the value's own terms**, and is written with its unit:

| Value | Unit of the amount | Example |
|---|---|---|
| A frequency (a value in Hz whose range starts above 0) | octaves, `oct` | `lpf(800hz ~ lfo(2hz) * 1.5oct)` |
| A level in dB | dB, `db` | `fader(-6db ~ lfo(1/8) * 3db)` |
| Anything else | percent of the value's range, `%` | `reverb(0.5, 0.3, 0.2 ~ steps(1/8, [1, 0]) * 20%)` |

The range of a value is the range of its control in the app's effect
catalogue (the `list_effects` tool lists them). An amount with another unit
is an error that says which unit to write. A negative amount turns the
source upside down.

**The moved value stays inside the range.** It is worked out every 16
frames (0.36 ms at 44.1 kHz) and smoothed over 1 ms, so a square wave or a
step moves it without a click.

**Several modulators add up**: `lpf(800hz ~ lfo(1/4) * 1oct ~ follow(kick) * 2oct)`.
The text writes the source again for each value it moves. Two values of one
effect with the same source move together, as one modulator does in the
app: `lpf(800hz ~ lfo(1/4) * 2oct, 0.3 ~ lfo(1/4) * 20%)`.

**A curve and a modulator together**: the curve moves the base, and the
modulator moves the value around it:
`lpf(line { 0: 300, 8bars: 2000 } ~ lfo(1/8) * 1oct)`.

The sources:

- `lfo(rate, shape, phase:, free:)` repeats a wave from -1 to 1. `rate` is in
  Hz, such as `2hz`, or a note length for one cycle, such as `1/4` or `3/8`.
  A note length follows the song's tempo, also across a tempo change.
  `shape` is `"sine"` (the default), `"triangle"`, `"square"`, `"saw up"` or
  `"saw down"`. Each starts at its middle and rises, except the square, which
  starts high, and the falling saw. `phase` moves the start, in degrees. The
  wave follows the song's position, so it is at the same point of its cycle
  at the same bar on every play. With `free: true` it runs from when playback
  starts instead.
- `random(rate, smooth:, seed:)` picks a new value from -1 to 1 at every
  cycle of `rate` and holds it until the next. With `smooth`, such as
  `smooth: 30ms`, it glides to the next value over that time. `seed`, a
  whole number, picks the values. The same seed gives the same values on
  every render. The default seed is 1.
- `steps(rate, [values])` plays one to sixteen values from -1 to 1, one per
  cycle of `rate`, in turn: `steps(1/16, [1, 0, -1, 0])`.
- `follow(name, attack:, release:)` follows the level of the track or the
  bus called `name`, from 0 (silence, or below -48 dB) to 1 (full scale), on
  a decibel scale. It rises in `attack` (10 ms unless written) and falls in
  `release` (150 ms unless written). It is a sidechain for any value: a
  filter that opens when the kick plays, a reverb that ducks under the vocal.
  An effect cannot follow a track or bus that plays through that effect.
  Since the level is 0 at the base, a follower moves a value one way only.

`lfo`, `random`, `steps` and `follow` have this meaning after a `~`. Elsewhere
`lfo(…)` is a signal and `random(…)` a number, as before.

#### 4.6.2b Times in Effect Parameters

A parameter that is a time reads a duration as written: `5ms`, `0.2s`, `1beat`.
A duration is read at the tempo of the declaration. Every effect and built-in
reads its times this way, among them the `attack` and `release` of `compress`,
`multiband`, `gate`, `deess`, `ar`, `adsr` and `duck`; the `release`
of `limit`; the `time` of `delay`, `comb`, `doubler` and `delay_mod`; the
`predelay` of `reverb`; the `depth` of `vibrato`, `chorus` and `doubler`; the
`length` and `retrigger` of `stutter`; the `decay` of `hat`; the `glide` and the
duration of `seq` and `ramp`.

A plain number is read in the unit its parameter has:

- **Seconds** for a time: the `attack`, `release`, `decay`, `window`, `time`,
  `predelay`, `length`, `retrigger`, `depth` (`vibrato`, `doubler`) and `glide`
  of the effects above, and the duration of `ramp`.
- **Milliseconds** for the `depth` of `chorus`, and for a key that ends in
  `_ms` (`predelay_ms`, `depth_ms`) wherever it is written.
- **Beats** for the step of `seq`, the grid of `quantize` and the time of
  `humanize`. `250ms` there is the beats that fill 250 ms at the tempo, and a
  note value is that note, as it is in a pattern: `quantize(1/16)` snaps to
  sixteenth notes (a quarter of a beat in 4/4), the same as `quantize(0.25)`.
- **Hz** for a rate: the `rate` of `lfo`, `tremolo`, `vibrato`, `chorus`,
  `flanger`, `phaser` and `doubler`. `5hz` is the same as `5`.

A rate also takes the length of one cycle, as the rate of an LFO after a `~`
does (4.6.2a). A duration is that length, and a note value is that note, read at
the tempo of the declaration: `tremolo(rate: 250ms)` and `tremolo(rate: 1/8)`
both pulse four times a second at 120 BPM, as `tremolo(rate: 4)` does. A note
value follows the tempo and a time in `ms` or `s` does not, so `1/8` at 60 BPM
is 2 Hz and `250ms` is 4 Hz at any tempo. A duration of zero is an error.

A time that is written but is not a time (a string, a level in `db`, a
frequency, or a negative time) is an error that names the effect and the
parameter, such as "The release of gate() must be a time such as 5ms or 0.2s,
not a string." A time that is left out keeps the effect's default, and a time
outside the range of the effect is clamped to it, as before.

A time or a rate that an effect's timeline moves takes a `line { … }` or a
`curve { … }`: the `time` of `delay`, the `rate` and `depth` of `vibrato`, and
the `rate` of `tremolo`. Every other time or rate is read once, when the effect
is built, and a curve, a modulator or a value that follows the note written for
it is an error that names the effect and the parameter, such as "The attack of
gate() cannot move". It is never dropped for the effect's default.

#### 4.6.3 Built-in Effects

`reverb(size, damping, mix)` is a feedback delay network: input diffusion, eight
delay lines of mutually prime lengths with slow modulation, a damping filter per
line, and decorrelated left and right outputs. `size` sets the decay time to
-60 dB, from 0.3 s at 0.1 to 8 s at 1.0 on an exponential curve. Values above
1.0 stay at 8 s. `damping` (0 to 1) makes high frequencies decay faster. Every
parameter changes smoothly while the tail rings, without a click and without
clearing the tail. `diffusion` and `predelay` are optional named parameters.

`chorus(rate, depth, mix)` runs three voices per channel, with LFO phases 120°
apart and centre delays of 17, 20 and 23 ms. `depth` is the sweep in
milliseconds. The right channel's LFOs run a quarter cycle ahead of the left's.

`limit(ceiling, release)` is a true-peak limiter. It measures the wave a
converter rebuilds from the samples, not only the samples: each channel is
oversampled four times (the rate ITU-R BS.1770 measures true peak at), and a
parabola through the points around each peak finds the top between them. It
looks 5 ms ahead, holds the lowest gain it needs, recovers with `release`,
and smooths the gain over the lookahead, so a steady tone stays clean. One
gain applies to both channels. The detector aims 0.1 dB under the ceiling, so
the output's true peak stays at or under `ceiling`, in dBTP.

| Parameter | Unit | Default | Range |
|---|---|---|---|
| `ceiling` | dBTP | -0.3 | 0 or lower |
| `release` | seconds | 0.05 | 1 ms or longer |

```lovelace
master { mix -> limit(-1db, 0.05) }   // streaming services ask for -1 dBTP
```

The limiter delays the signal by 5 ms of lookahead plus 24 frames for the
oversampling (244 frames at 44.1 kHz). A render skips the delay of the master
chain, so a rendered song stays on its timeline. Live playback hears the
master that much late. A limiter on a track or a bus makes that track or bus
late against the others, because nothing delays the rest of the mix to match.

`compress(threshold, ratio, attack, release, makeup)` follows the louder
channel and applies one gain to both. The static curve gives no reduction
below the knee, `1 - 1/ratio` dB of reduction per dB above the threshold, and
a quadratic curve `knee` dB wide centred on the threshold between the two.
The reduction rises with `attack` and falls with `release`, smoothed in
decibels. The optional named parameters:

| Parameter | Unit | Default | What it does |
|---|---|---|---|
| `threshold` | dB | -20 | Level where compression starts |
| `ratio` | | 4 | dB in per dB out above the threshold |
| `attack`, `release` | seconds | 0.01, 0.1 | How fast the reduction rises and falls |
| `makeup` | dB | 0 | Gain after compression |
| `knee` | dB | 6 | Width of the soft knee. 0 is a hard knee |
| `detector` | | `"peak"` | `"peak"`: the top of an envelope of the louder channel over the last 12 ms, so a low note does not make the gain wobble. `"rms"`: the RMS of the louder channel over `window` |
| `window` | seconds | 0.05 | RMS window, 1 ms to 1 s |
| `detector_hpf` | Hz | 0 (off) | High-pass on what the detector hears, 24 dB per octave, so a kick or a bass note does not pump the whole mix |
| `mix` | 0 to 1 | 1 | Share of the compressed signal. Below 1 it blends with the dry signal (parallel compression) |
| `auto_makeup` | true or false | false | Adds the reduction the curve gives a level halfway between the threshold and 0 dBFS to `makeup` |

For a mix bus, the books give a ratio of 1.5:1 to 2:1 with a few dB of
reduction (2 to 4 dB for "glue"), a slow enough attack to keep the drum hits,
and a detector high-pass near 100 Hz:

```lovelace
master { mix -> compress(-18, 2, 0.03, 0.2, knee: 6, detector_hpf: 100) -> limit(-1db) }
```

`multiband(crossovers, threshold, ratio, attack, release, makeup, knee)` splits
the signal into two to four bands and compresses each with the curve and the
peak detector of `compress`. `crossovers` is one frequency or an array of up
to three. Fourth-order Linkwitz-Riley crossovers split the bands, and each
band passes through the all-pass of every crossover above it, so with nothing
compressing the bands add up to the input's magnitude at every frequency.
`threshold`, `ratio`, `attack`, `release` and `makeup` take one value for every
band or an array with one per band, from the lowest. Each band detects on
the louder channel and applies one gain to both. The defaults are a gentle
mastering voicing: crossovers `[120, 1000, 6000]`, thresholds
`[-20, -20, -22, -26]` dB, ratios `[2, 1.5, 1.5, 2]`, attacks
`[0.03, 0.02, 0.01, 0.005]` s, releases `[0.25, 0.2, 0.15, 0.1]` s, makeup 0 dB
and a 6 dB knee. With two crossovers the three bands take the first, the
third and the fourth of those settings.

```lovelace
master { mix -> multiband([150, 2500], threshold: [-22, -24, -26], ratio: 1.5) -> limit(-1db) }
```

`clip(ceiling, softness)` shaves the highest peaks before a limiter. Each
channel is oversampled four times and shaped on its own. Up to the knee, `ceiling · (1 - softness)`,
the signal passes unchanged. Above it the signal bends toward the ceiling on a
`tanh` curve. Only the part the curve removes is filtered back to the sample
rate and added to the input, so a signal under the knee passes bit for bit
and the removed part does not alias. The ceiling holds for the oversampled
signal, and the filter back to the sample rate can leave a peak a little above
it, so a `limit` after it sets the final ceiling. The clipper delays the
signal by 32 frames.

| Parameter | Unit | Default | Range |
|---|---|---|---|
| `ceiling` | dB | -1 | 0 or lower |
| `softness` | | 0.2 | 0 (hard clip) to 1 |

```lovelace
master { mix -> clip(-0.5, 0.3) -> limit(-1db) }
```

`width(amount)` scales the side signal `(L - R) / 2` by `amount` and leaves
the mid `(L + R) / 2` as it is: 0 is mono, 1 leaves the sound unchanged, and
above 1 (up to 4) widens it. A centred sound and the mono sum keep their
level at every setting. Default 1.

`mono_below(freq)` removes the side signal below `freq` Hz, so the low end
plays in the centre, and keeps the stereo image above it. The side passes
through the high-pass half of a fourth-order Linkwitz-Riley crossover, and
the mid through that crossover's all-pass, so the two keep one phase: the mono
sum keeps its level at every frequency, and a sound panned to one side moves
smoothly to the centre through the crossover, with no dip and no bump. The
books give no one frequency, and 80 to 150 Hz is common. Default 120.

`mid(chain)` and `side(chain)` run a chain of effects on the mid or on the
side signal only, as a one-channel signal, and rebuild left and right. The
other part is delayed by the chain's latency, so the two stay in time. Each
use copies the chain, so the chain can be held in a binding and used again.

```lovelace
master { mix -> side(hpf(150, slope: 24)) -> mid(eq_peak(3000, 1.5, 1)) -> limit(-1db) }
```

They take the chain as an argument, the way `lpf_mod` takes its modulation
source, so the chain reads the same as anywhere else, and a mid/side EQ is
one stage in the master chain instead of a split and a merge.

`equalizer(…)` is a whole EQ in one effect: seven bands on one curve, from
low to high. Each band is a named argument that holds a record of its values.

```lovelace
track bass { B plays p -> equalizer(low_cut: { freq: 40hz, slope: 24 }, bell1: { freq: 350hz, gain: -3db, q: 0.8 }) }
```

| Band | What it does | Values | Starts at |
|---|---|---|---|
| `low_cut` | Removes what is below `freq`. The same filter as `hpf` | `freq`, `res`, `slope` | 40 Hz, 0, 24, off |
| `low_shelf` | Turns down or up what is below `freq`. The low shelf of `eq` | `freq`, `gain`, `q` | 100 Hz, 0 dB, 0.707 |
| `bell1`, `bell2`, `bell3` | Turn down or up a band around `freq`. The same bell as `eq_peak` | `freq`, `gain`, `q` | 250 Hz, 1 kHz, 4 kHz, 0 dB, 1 |
| `high_shelf` | Turns down or up what is above `freq`. The high shelf of `eq` | `freq`, `gain`, `q` | 8 kHz, 0 dB, 0.707 |
| `high_cut` | Removes what is above `freq`. The same filter as `lpf` | `freq`, `res`, `slope` | 18 kHz, 0, 24, off |

- `freq` is in Hz, 20 to 20000. `gain` is in dB, −30 to 30.
- A bell's `q` is its width: the frequency over the width of the band, 0.1 to
  18. A shelf's `q` is how steep its step is, from 0.1 to 1. 0.707 is the
  shelf of `eq`, and 1 is the steepest step without a bump.
- A cut's `res` is its resonance, 0 to 1, as for `lpf` and `hpf`. Its `slope`
  is 12, 24 or 48 dB per octave.
- Every band also takes `on: true` or `on: false`.

A band that is written is on, unless its record says `on: false`. A band that
is left out keeps the values in the table: a cut is off, and a bell or a shelf
is flat. So `equalizer()` leaves the sound unchanged, and each band alone
sounds the same as the effect it stands for. A value can follow a curve, such
as `gain: line { 0: 0, 4bars: -6 }`.

Every value moves smoothly, with no click. A new value glides there over about
20 ms. A band that turns on or off fades in or out, and a cut with a new slope
blends from the old filter to the new one.

`lpf` and `hpf` take an optional `slope` of 12, 24 or 48 dB per octave. 12 is
the default and the two-pole filter it always was. 24 and 48 chain two or four
second-order Butterworth sections, so the passband is flat and the response
falls by the slope beyond the cutoff: a 24 dB filter is 24 dB down one octave
past the cutoff, a 48 dB filter 48 dB. Their `res` defaults to 0, the plain
Butterworth response. A higher `res` adds a peak at the cutoff.

```lovelace
track bass { B plays p -> hpf(30, slope: 48) }
```

Every compressor, multiband compressor, limiter and clipper reports how far
it turned the level down, in dB, after every block: the reduction at the end
of the block, the mean and the largest reduction of the block, and a held
peak. A host reads these without touching the audio: live through
`AudioEngine::gain_reduction_meters`, and over a whole render through
`render_with_gain_reduction`, which keeps one reading per block.

`saturate(amount)` passes the signal unchanged at `amount` 0. Its tape mode is
asymmetric, so a DC blocker follows it. `drive` is symmetric and adds no DC.

### 4.7 Patterns

```
pattern name {
  notes...
}

drums name [grid_size] {
  instrument: pattern
  ...
}
```

See Section 7 for full pattern syntax.

### 4.8 Tracks

```
track name {
  instrument plays pattern
  -> effects...
}
```

#### 4.8.1 Names

A `track`, `synth`, `pattern`, `drums`, `bus` or `section` can carry the name a
person gave it, as a string after its identifier. The program refers to it by
the identifier. The DAW shows the name.

```lovelace
synth warm_pad "Warm Pad" = supersaw(@pitch, 7, 18, 0.8)
pattern verse "Verse chords" = { [C4 E4 G4]:1 }
track lead_vocal "Lead Vocal" { warm_pad plays verse }
section verse_1 "Verse 1" { lead_vocal:4bars }
```

A `song` can carry its title in the same way: `song tune "Copper Sunrise" { … }`.

- Without the string, the identifier is the name.
- The string changes nothing that plays.
- When the DAW reads the text, a track, a phrase, a section and a bus get the
  name in the string. A song gets it as its title.

#### 4.8.2 Tracks the DAW Writes

When the DAW writes a song as text, every identifier comes from a name:

| Declaration | Identifier | Example for a track called "Kick" |
|---|---|---|
| the track | the name in lower case, with `_` for spaces and other signs | `track kick "Kick"` |
| its synth | `<track>_sound` | `synth kick_sound` |
| its notes | `<track>_notes` | `pattern kick_notes` |
| a bus the track plays through, when a duck needs one | `<track>_bus` | `bus kick_bus` |

- **A track's clips are a list of clips** (§4.8.4). The first clip with notes
  of its own plays `<track>_notes`, the next ones `<track>_notes_2`,
  `<track>_notes_3` and so on. When the DAW reads the text, a clip of a
  pattern of that shape gets the notes as its own. A clip of any other pattern
  plays it as a phrase, which all its clips share.
- **A track with one plain clip over the whole song** is written the short
  way: `kick_sound plays kick_notes`. The clip starts at `bar(0)`, lasts until
  the end of the song and has no setting.
- **A name that is not an identifier still gives one.** "808" gives
  `track_808`, an empty name gives `untitled_track`, a keyword such as
  "track" gives `track_track`. Two tracks called "Pad" give `pad` and `pad_2`.
- **A chord track is one `track`.** Its pattern writes notes that start and
  end together as a chord, `[A3 C4 E4]:1`. Notes that overlap in any other way
  go on lines of their own, joined with `+`, and the lines play at once:

  ```lovelace
  pattern pad_notes = {
    [A3 C4 E4]:1
    + r:1/4 >> A4:1/2 >> r:1/4
  }
  ```

  The track's effects run once, on the sum of its notes.
- **Text the DAW wrote with one `track` per voice** still reads as one track.
  Declarations become one track when all of these hold: the identifiers are
  `<base>_v0` to `<base>_v<n>` with no number missing, they carry the same name
  string, they play the same synth, and they play in the same places. `pad_v0`
  and `pad_v1` written without a string stay two tracks.
- **A tempo change is one line before the tracks**, `tempo 98 at bar(8)`, and
  each track runs across it (§8.5).
- **A track's delay is a setting**, `delay: 0.25beats`. Its notes and clips
  stay in their places.
- **A song with a different mix per section** is written as one section per
  part. A track's part in section part `n` is
  `track <track>_seg<n> "<name>"`. When the DAW reads the text, the parts of a
  track become one track again when they carry the same name string and play
  the same synth. A section `seg_<n>` with no name string is a part the DAW
  made for a tempo change, and is not a section of the song. Text written in
  this shape for a tempo change still reads.

#### 4.8.3 Track Settings

After the line that plays the track, a track can carry settings, one
`key: value` per line. A setting at its default is left out.

```lovelace
track kick "Kick" {
  kick_sound plays kick_notes -> off(lpf(800hz)) -> drive(0.3)
  mute: true
  group: beats
  color: "#e0a030"
  note: "Layer with the 909 later"
}
```

| Setting | Value | What it does |
|---|---|---|
| `mute` | `true` or `false` | The track plays nothing. |
| `solo` | `true` or `false` | While any track or group is soloed, only soloed tracks play. |
| `solo_safe` | `true` or `false` | The track plays while other tracks are soloed. |
| `bypass` | `true` or `false` | The track's effects pass the sound through unchanged. They keep their settings. |
| `group` | a group's identifier | The group's level, mute and solo act on the track. See §4.15. |
| `delay` | a length in bars or beats, such as `0.25beats` or `-0.25beats` | Every note of the track plays that much later, or earlier below 0. |
| `color` | text | The track's colour in the DAW. |
| `icon` | text | The track's icon in the DAW. |
| `note` | text | A note for the people who work on the song. |

- **A solo wins over a group's mute.** A soloed track in a muted group plays.
- **A delay moves the notes, not the clips.** When a delay below 0 would
  move a note before the start of the song, the note starts at the start and
  keeps its end.
- **Mute wins over solo.** A track with `mute: true` never plays.
- `color`, `icon` and `note` change nothing that plays.
- A setting that does not exist, a value of the wrong kind, a setting written
  twice and a group that the song does not declare are errors. The error gives
  the line and what the setting can be.

#### 4.8.4 Clips

A track can play a list of clips. Each clip places a pattern on the timeline,
and the list goes in `[ ]` after `plays`:

```lovelace
pattern lead_hook "Hook" = { C5:4 >> A#4:8 >> G#4:8 >> C5:2 }
pattern lead_notes = { F4:4 >> G#4:4 >> C5:2 }

track lead "Lead" {
  lead_sound plays [
    lead_hook at bar(0) for 8bars { loop: true },
    lead_hook "Answer" at bar(8) for 4bars { transpose: 2  color: "#e0a030" },
    lead_notes at beat(50) for 6beats { mute: true },
  ]
}
```

A clip is written `<pattern> "<name>" at <place> for <length> { <settings> }`.
The name and the settings can be left out.

- **The place is `bar(n)` or `beat(n)`**, counted from 0 at the start of the
  section that plays the track. A clip that starts off the bar is written in
  beats.
- **The length is in bars or beats**: `8bars`, `6beats`. A note that starts at
  or after the end of the clip is left out. A note that crosses the end ends
  there.
- **Clips of one pattern share it.** A change to the pattern changes every clip
  that plays it.
- **Clips that overlap play together.**

| Setting | Value | What it does |
|---|---|---|
| `loop` | `true`, `false` or a length | `true` repeats the pattern, its trailing rests included, until the clip ends. A length such as `2bars` repeats it every 2 bars. |
| `mute` | `true` or `false` | The clip plays nothing. |
| `transpose` | a whole number | Moves each note by that many semitones. |
| `gain` | a level from 0 to 1 | Scales the velocity of each note. |
| `fade_in` | a length | The velocity rises from 0 at the start of the clip, by the place where each note starts. |
| `fade_out` | a length | The velocity falls to 0 at the end of the clip in the same way. |
| `color` | text | The clip's colour in the DAW. |
| `note` | text | A note for the people who work on the song. |
| `locked` | `true` or `false` | The DAW does not let the clip be moved or resized. |

- `color`, `note`, `locked` and the name change nothing that plays.
- A clip of a pattern the song does not declare, a clip that lasts no time and
  a clip that starts before `bar(0)` are errors. The error gives the line.

### 4.9 Sections

```
section name [time_signature @ tempo] {
  tracks...
}

section name {
  ctx ...
  tracks...
}
```

### 4.10 Songs

```
song name {
  ctx ...
  sections...
  structure { ... }
}

// For free-time pieces
piece name {
  ctx tempo = free
  ctx time = free
  layers...
}
```

A full render of a song keeps going after the song's last note while the
output still sounds, so release and reverb tails are not cut. It ends when the
engine is silent, and at most 10 s after the last note. The engine is silent
when all of these hold:

- the output has stayed below -72 dBFS for 0.1 s,
- no note, hit or clip still plays,
- no effect still holds sound it will play later. An echo on its way through a
  delay line counts, even while the output between two echoes is silent. So
  does input waiting in a reverb's predelay. An effect holds sound down to
  -120 dBFS, because gain after it can make a quiet echo loud.

A render capped to a duration returns exactly that duration. A host that
renders block by block asks `AudioEngine::is_silent()` after each block for the
same answer.

### 4.11 Audio Files

Load an audio file with `file("path")`. The result is a *sample* value that can
be used as a track instrument (each note retriggers it) or warped. The file is
a WAV, MP3, FLAC or AIFF file. The first bytes of the file tell which, not its
name. An MP3, FLAC or AIFF file is decoded in memory when it is loaded.

```lovelace
// A vocal take bounced out of a DAW, played as an instrument.
synth Vox = file("samples/vocal.wav") -> adsr(0.0, 0.0, 1.0, 0.1)
```

When a sample is used as an instrument it plays back **re-pitched per note,
relative to C4** (MIDI 60): a note at C4 sounds at the sample's recorded pitch,
C5 an octave up, C3 an octave down. This lets an imported clip be played
melodically from the piano roll (and chopped/flipped).

#### Warping — `stretch` and `pitch`

Two functions transform a sample into a new sample, the building blocks for
fitting a recording into a song. Both take the sample first and compose freely:

```lovelace
stretch(sample, factor)    // change length, PRESERVE pitch (WSOLA)
pitch(sample, semitones)   // change pitch, PRESERVE length
```

- `stretch(s, 2.0)` plays twice as long without dropping in pitch — fit a vocal
  to tempo without "chipmunking" it. `factor > 1` is longer/slower, `< 1`
  shorter/faster. Clamped to `0.25`–`4.0`.
- `pitch(s, -3)` transposes down three semitones while keeping the same length;
  `+12` is an octave up. Clamped to `±24` semitones.

```lovelace
// Slow a loop to 1.5× and drop it a tone, then play it as an instrument.
synth Loop = pitch(stretch(file("samples/loop.wav"), 1.5), -2)
  -> adsr(0.0, 0.0, 1.0, 0.1)
```

`stretch` uses WSOLA time-scale modification (Verhelst & Roelands, ICASSP 1993;
DAFX 2nd ed. §7.4); `pitch` is the stretch-then-resample combination (DAFX
§7.2). In the DAW, a sample track's context menu exposes both as **Transpose**
and **Stretch** rows that rewrite the instrument expression.

#### Clip editing — `trim`, `fade`, `normalize`, `gain`, `reverse`

Where warping changes a sample's *time and pitch*, these change its *extent and
level* — the steps that turn a raw take into a usable clip. Each takes a sample
and returns a new one, so they chain freely with `stretch`/`pitch`:

```lovelace
trim(sample, start_sec, end_sec)   // keep only [start, end) — cut a phrase out
fade(sample, in_sec, out_sec)      // equal-power edge fades (kill boundary clicks)
normalize(sample)                  // scale peak to full scale (0 dBFS)
gain(sample, db)                   // fixed level: +6 ≈ ×2, -6 ≈ ×0.5
reverse(sample)                    // play the clip backwards
```

- `trim` bounds are clamped to the sample; an empty or inverted range yields an
  empty (silent) clip rather than an error, so it is safe to drive from a UI drag.
- `fade` uses an equal-power (`sin`/`cos`) curve so a fade reads as an even change
  in loudness, not the midpoint dip a linear ramp gives (Reiss & McPherson,
  *Audio Effects*, 2014, §2; J. O. Smith, CCRMA). Overlapping fades multiply into
  a smooth bell.
- `gain` is *not* clamped to `[-1, 1]` — boosting past full scale is your call,
  exactly like a fader. The dB value itself is clamped to a finite range.

```lovelace
// The canonical "raw take → clip" chain: cut the phrase out of a long vocal
// take, fade the edges, bring it up to level.
synth Vox = normalize(fade(trim(file("takes/verse_take3.wav"), 2.5, 6.0), 0.02, 0.1))
  -> adsr(0.0, 0.0, 1.0, 0.1)
```

Both `trim` and `reverse` are polymorphic: `trim` also trims a string's
whitespace, and `reverse` with no argument is the pattern transform for
`|> reverse` (§on transforms) — with a sample argument it reverses audio.

#### Speech and singing — `speak` and `sing`

Both functions make a mono sample from English words or IPA. Place it with
`at`, route it through effects or pass it to a sample edit. The built-in
voices use measured human movements (`"ada"` and `"byron"`), moving
resonances (`"tract"`, the default) or pressure-driven vocal folds and
connected airways (`"physical"`). The optional
[local voice pack](examples/voice/#voices) adds four neural voices.

```lovelace
ctx tempo = 90
const Reed = { model: "tract", pitch: G3, glide: 90ms, vibrato: 0.3 }

sample call = speak("kæn ju hˈɪɹ mi?", voice: Reed)
sample reply = sing([
  { ipa: "aɪ", pitch: A3, length: 0.5beats },
  { ipa: "hɪɹ", pitch: C4, length: 1beat },
  { ipa: "ju", pitch: [B3, A3], length: [0.5beats, 2beats] },
], voice: Reed)

song voices {
  section first {
    call at beat(0)
    reply at beat(4)
  }
}
play(voices)
```

| Argument | Meaning |
|---|---|
| `phrase` or `ipa` | A named phonetic score, a string for speech or an array of segments. |
| `text` | Ordinary English in place of a phrase, as in `speak(text: "Did you hear the rain?")`. |
| `voice` | A reusable object with the model, register, sound colour and performance defaults. |
| `rate` | Speed from 0.25 to 4. Divides durations, including rests and timed sounds. Defaults to 1. |
| `bend`, `gain` | Add semitones and dB across the phrase. Both default to zero. |
| `sung` | Amount of melody from 0 to 1. Accepts a number, `line` or `curve`. A segment can override it. |
| `tempo`, `meter` | Optional clock for durations in this take. Use a positive BPM and a ratio such as `3/4`. Defaults to the caller's clock. |

`speak` accepts strings and objects in its array. A written `pitch` brings in
the melody. `sing` takes objects with pitches unless `sung` is specified, so
a missing note is caught. At `sung: 0` the voice uses its speaking register
and inflection. At `sung: 1` it follows the notes, including slides, drift
and delayed vibrato. With no written note, a raised `sung` settles on the
speaking register. The transition can happen inside a vowel.

Use `{ rest: 250ms }` for silence or `{ inhale: 250ms, gain: -3db }` for an
audible intake of air. Both take time on the score and split the phrase.
The inhale's optional gain is a constant in dB, added to the phrase gain.
A pronounced segment has `ipa` or `text`, optional
`length` and optional `pitch` (note, Hz or MIDI). `text` holds English
words, such as `{ text: "here", pitch: C4 }`. A pronouncing dictionary turns
them into sounds. Use `ipa` when you want another pronunciation. A pitch array changes notes
through the vowel. One total length spaces the changes evenly inside the
vowel. An array of lengths puts the changes on exact note boundaries from
the start of the segment. Time values can be seconds or durations, including
beats at the declaration tempo. Phrase and voice curves run in elapsed time.
Segment curves begin at the segment's start.

For an early consonant attack, set `consonant_lead` on the voice or on a
segment. It ranges from 0 (begin on the beat) to 1 (aim the vowel at the beat).
It borrows time from the preceding sung vowel while keeping the phrase
length, local curve origins and explicit note changes fixed. IPA marks like
`ʰ` in `tʰɪl`, breathy `ɑ̤` and creaky `ɑ̰` take no extra phone index. Syllabic
`m̩`, `n̩` and `ŋ̍` can sustain a melody. `vibrato` sets the depth in semitones
and `vibrato_rate` sets the rate in Hz. They can vary independently.

On every renderer, `support` (0–1, default 0.7) shapes long sung vowels
and hums. It follows `sung` and fades out in speech. The effect grows
between 550 ms and 1.4 s of sustain, excluding a separately timed offglide.
It can shape the attack, level, colour, pitch and vibrato through a change
of note. With drift enabled, the pitch can approach from below and ease
down at an exposed phrase ending. A written curve takes priority on its
own control. Set `support: 0` on the voice to remove the automatic shaping.

The built-in `model: "ada"` and `model: "byron"` move like two measured
speakers of American English, a woman and a man. A cycle of the folds is
computed at a time, so every curve on the score reaches the sound within
one cycle. They take their pace and intonation from the speaker. A
question climbs at the end, unless it begins with a word such as “who” or
“where”, and a short answer falls. In speech `drift` scales this melody:
0 is a monotone, 1 is a lively reader and 2 is twice that. In song it also
lets each change of note land up to 45 ms from the beat, differently for
each voice, and 0 is exact. In a phrase
`gain` is how hard they push. From −12 to 9 dB a louder note is also brighter
and clearer, as in a person, and a softer one is darker. To turn the
finished voice up without changing it, use `|> volume()`. Use
`pitch`, `drift`, `formant`, `breath`, `tension`, `metal`, `density`,
`twang`, `roughness` and the vibrato fields to change them. They have no
separate settings for the larynx or anatomy. You can also
[play them live](crates/voice/README.md).

```lovelace
const Ada = { model: "ada", vibrato: 0.35, twang: [0.0 -> 0.4] }
```

These two voices also take directions, in square brackets, in `text` and in
IPA. A direction sets how the speaker feels from there until the next one,
through as many rows as that takes. Some of the last feeling is left over for
half a second or so. In song it sets the push and the breath
and leaves the notes and their lengths alone.

```lovelace
sample take = speak(
  text: "[angry] Did you *even* try to call? [softly] It doesn't matter now. [a little sad, slowly] Come in.",
  voice: Ada,
)
```

| Direction | Effect |
|---|---|
| `angry`, `happy`, `afraid`, `sad`, `disgusted` | The push, pitch, melody and pace of actors whose feeling most listeners recognised. |
| `loudly`, `shouting`, `softly`, `gently` | A harder or an easier push, with the pitch that goes with it. |
| `whispering`, `breathy` | Air. |
| `slowly`, `quickly`, `flatly` | Only the pace, or only the melody. |
| `plainly` | Back to an ordinary reading. |

Put `a little`, `rather`, `very` or `extremely` before one to change its
size, and commas between several. A name it doesn't know is an error.

Stars around a `*word*` lean on it. In IPA that is a double or triple stress
mark, as in `/nˈˈɛvɚ/`. The speaker lets go of the words after it. Words such
as “never”, “all” and “four” get a little of this by themselves.

The built-in `model: "tract"` accepts a `vowels` array on the voice.
Each entry sets `ipa` to one supported monophthong, `formants` to three
increasing resonance frequencies and, optionally, `bandwidths` to their
three widths. Values accept Hz units or numbers in Hz. F1 must lie in
150–1200 Hz, F2 in 450–3100 Hz and F3 in 1150–3500 Hz. Each width must
lie in 35–500 Hz. A vowel can appear once. Both ends of diphthongs use
these tunings. For instance, tuning /e/ changes the held part of /eɪ/.
The `formant` shift in semitones still applies to the whole voice.

```lovelace
const Willow = {
  model: "tract",
  vowels: [
    { ipa: "e", formants: [555hz, 2220hz, 2910hz], bandwidths: [113hz, 91hz, 127hz] },
    { ipa: "ɪ", formants: [425hz, 2110hz, 2790hz] },
  ],
}
```

The built-in `model: "physical"` accepts an optional `profile` and three
optional objects called `larynx`, `lungs` and `anatomy`. Each field is a
constant that describes the singer. Curves on the score control how they
perform. These settings are exclusive to this model.

A profile sets a speaking pitch, intonation range, pace, resting fold
length, acoustic scale and a set of pitch-dependent vowel postures. Use
`"af_heart"`, `"af_bella"`, `"am_michael"` or `"af_nicole"`. The names
identify the references used for calibration. Rendering a physical profile
works without the voice pack. An explicit `pitch` overrides the speaking
pitch, `formant` adds to the profile shift and individual larynx fields
override their defaults. Written notes keep their pitches.

```lovelace
const Linn = {
  model: "physical", pitch: G3, formant: -0.37,
  larynx: { pressure: 1080, adduction: 0.822, coupling: 0.17 },
  anatomy: { pharynx: 1.08, mouth: 1.04, lips: 0.93, velum: 0.84, modification: 0.8 },
}
```

| Field | Range | Default | Effect |
| --- | --- | --- | --- |
| `larynx.pressure` | 0–2000 | 950 | Baseline pressure below the folds in Pa. Zero silences phonation and consonant jets. A scored inhale is a separate sound. |
| `larynx.adduction` | 0–1 | 0.91 | Bring the folds from separated toward pressed together. |
| `larynx.coupling` | 0–1 | 0.13 | Fraction of the acoustic load fed back to the folds. |
| `larynx.length` | 9–22 | 14 | Resting fold length in millimetres. |
| `larynx.weight` | −1–1 | 0 | Participation of deeper tissue, from thin to thick. |
| `larynx.spread` | 0–1 | 0 | Open the back of the folds progressively while the front can still make contact. |
| `larynx.h_opening` | 0–1 | 0 | Ease fold contact and pressure during /h/ before a vowel. Aspirated stops /pʰ tʰ kʰ/ keep their own releases. |
| `lungs.capacity` | 1–9 | 5 | Available volume above residual lung volume, in litres. |
| `lungs.fill` | 0.01–0.99 | 0.6 | Starting fraction of that volume. |
| `lungs.compensation` | 0–1 | 0.94 | Fraction of lost recoil the respiratory muscles try to replace. |
| `anatomy.pharynx` | 0.5–2 | 1 | Scale the cross-sectional area of the throat. |
| `anatomy.mouth` | 0.5–2 | 1 | Scale the area of the oral cavity. |
| `anatomy.lips` | 0.5–2 | 1 | Scale the lip opening. |
| `anatomy.velum` | 0–2 | 1 | Scale the opening into the nose. Zero seals it. |
| `anatomy.modification` | 0–1 | 0.85 | Allow a different jaw and tongue position in the body of a sustained sung vowel. |

The table gives defaults without a profile. Omitting `lungs` allows a
continuous air supply. Even an empty `lungs: {}` enables finite breaths.
Exhalation consumes air and rests allow replenishment. A scored inhale has
its own sound. See [the physical voice](docs/voice-physics.md) for the
simulation, calibration and streaming interface.

The `formant` shift changes acoustic travel time. The written pitch
guides fold vibration. Very open folds, low pressure or strong feedback
can interrupt periodic voicing. The score clock keeps moving. See
[Under the ice](examples/voice/under-the-ice.lace) for a single voice
moving from a whisper into speech and song.

A diphthong counts as one phone, with or without the non-syllabic mark
on its second vowel. For instance, `phone("aʊ") { offglide: 180ms }`
reserves the last 180 ms of /aʊ̯/ for the change toward /ʊ/. The duration
must be positive and shorter than the phone. The same field works on an
entry in `phones`. A pinned offglide scales with `rate` and keeps its
duration when the next onset moves earlier.

##### Named phrases and gestures

`phrase` and `gesture` introduce immutable values at a declaration head.
They remain available as ordinary identifiers elsewhere. The speaker
resolves the timing of the words when a call uses the score.

```lovelace
gesture widen(width = 0.4) smooth {
  0%   { vibrato: 0, breath: base }
  60%  { vibrato: width }
  100% { vibrato: 0.1, breath: 0.22 }
}

phrase answer {
  @ask "Will you" /wɪl ju/ :420ms
  @stay "stay" /s[75ms]t[55ms]eɪ/ A3:4 C4:8 @land B3:1.5beats {
    phone("s") { gain: -3db }
    @land..coda: widen(0.8, width: 0.5)
  }
  @ask.start..@stay.vowel { sung: 0 -> 0.2 -> 1 }
}

sample take = speak(answer, voice: Reed)
const timing = voice_plan(answer, voice: Reed)
```

Rows are separated by newlines or commas. A row has a lyric such as `"rain"`,
its sounds in slashes such as `/ɹˈeɪn/`, or both, with optional timing after
them. The sounds win when a row has both. A lyric on its own is read as
English. A colon and a
duration fit speech to time. Pitch and duration pairs sing a single vowel
or syllabic nasal. A bare integer after a pitch divides a whole note, so
`A3:4`, `A3:1/4` and `A3:1beat` are equivalent. All other durations take
units. `rest 1beat` and `inhale 240ms` occupy their own rows.

In a row, `start` is the actual attack, `beat` the original slot start,
`vowel` and `coda` the edges of the nucleus and `end` the release. An
anchor can also be a note label, `note(0)` or a point like `phone("s").end`.
On a row with one diphthong as its only nucleus, `offglide` names the
start of its explicitly timed turn. Otherwise `voice_plan` reports
`none` for this field and using it as an anchor is an error.
Pin a duration after a complete phone with brackets. Mark a row with
`@name` to refer to it from a phrase span. A span includes its left edge
and excludes its right edge. Beat offsets scale with `rate`. Elapsed
offsets such as `end - 50ms` are applied after rate scaling.

Arrows distribute values evenly. Percentage keyframes position them on
the resolved span. A point can also use `at` and an anchor. Interpolation
is linear unless the span or gesture specifies `smooth`. A lone `base`
inherits the underlying contour. An explicit `base` knot samples it at
that instant. Gain in dB and bend in semitones add across layers. For
other controls use `:` to target a value or `+=` to add a change. A gesture
call's optional positional strength scales the change from zero to one.

Phrase directions precede whole-row directions, followed by spans within
the row. At each level direct edits follow named gestures. Two absolute
edits of the same kind at the same level cannot overlap on one control.
A phone edit takes precedence over its phonation mark.

`voice_plan` takes the arguments of `speak` and returns `length`, `rows`,
`movements` and `notices` without generating a waveform. Times are in
seconds. For example, `timing.rows[1].named.land` is the written start of
the last note above. If a neural voice predicts no voicing for an opening
word consisting of one unmarked diphthong, it can retry with secondary
stress. The plan reports a successful retry in `notices`. A stress mark
in the score takes precedence. The [phrase guide](examples/voice/phrases.md)
includes a worked example of timing a gesture across a change of tempo.

See the [phonetic score guide](examples/voice/) for the alphabet, phone
edits, range of each control, voice presets and playable scores.

#### Voice editing — `vocal`

`vocal` fixes the pitch of a recorded voice and changes the voice itself. It
takes a sample and returns a sample, like `stretch` and `pitch`. The length of
the sample stays the same.

It works on a take where one voice sings one note at a time. The pitch is
corrected note by note. For each note, `vocal` picks a target pitch and moves
the whole note there. The vibrato and the slow drift of the singer stay in the
note. The `vibrato` and `drift` arguments scale them.

```lovelace
vocal(sample, key: "A minor", tune: 0.8)
```

When every argument has its default, `vocal` returns the sample unchanged.

| Name | Value | Default | Meaning |
|---|---|---|---|
| (first) | sample | | The take. |
| `key` | `"A minor"` or `A minor` | none | Scale to correct to. Without a key, notes go to the nearest semitone. |
| `tune` | 0 to 1 | 0 | How far each note moves to its target. |
| `glide` | seconds, or `40ms` | 0.04 | Time to slide from one corrected note to the next. |
| `vibrato` | 0 to 2 | 1 | Scale of the vibrato of the singer. |
| `drift` | 0 to 2 | 1 | Scale of the slow drift of pitch inside a note. |
| `harmony` | whole number | 0 | Scale steps to move every note, to make a harmony line. |
| `transpose` | semitones, or `line` | 0 | Pitch shift. |
| `bend` | semitones, or `line` | 0 | Bends the pitch line by hand. It is added after everything else. |
| `formant` | semitones, or `line` | 0 | Formant shift. The pitch stays. |
| `gender` | -1 to 1, or `line` | 0 | From a darker voice to a lighter one. The pitch stays. |
| `breath` | 0 to 1, or `line` | 0 | Air in the voice. 1 is a whisper. |
| `tension` | -1 to 1, or `line` | 0 | From a soft voice to a pressed one. |
| `notes` | array of objects | `[]` | Edits to single notes. |

Every argument except the sample has a name, and the names can come in any
order.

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

- **Curves.** A number for `transpose`, `bend`, `formant`, `gender`, `breath` or
  `tension` holds for the whole take. A `line { ... }` or `curve(...) { ... }`
  changes it over time. The number `0` is the same as leaving the argument out.
- **Times.** The times in a `line` and in `notes` are seconds from the start of
  the sample given to `vocal`.
- **Notes.** Each entry of `notes` needs `at` and `length`, both in seconds. It
  may have `pitch`, `vibrato` and `drift`. A `pitch` is a MIDI number with
  fractions, such as `64.3`, or a pitch literal, such as `D4`. The stretch of
  time becomes one note, and it replaces the notes that `vocal` found inside it.
  A `pitch` overrides `key` and `tune` for that note.
- **Order of edits.** Put `vocal` directly around `file(...)`, inside `trim`
  and the other clip edits. The times in `notes` then count from the start of
  the file, and moving a `trim` does not move them.
- **Errors.** A wrong type, a text that is not a key, and a note without `at`
  or `length` stop the program with a message that shows what to write.

The DAW writes this call when you edit the pitch of an audio clip, and reads it
back from the project.

### 4.12 One-Shot Samples (audio clips)

Declare a sample, then place it on the timeline with `at`. Each placement plays
the whole buffer **once, start to end, at its recorded pitch** — a true linear
audio clip (think Ableton audio clip), as opposed to a sample used as a track
*instrument*, which retriggers and re-pitches per note (§4.11).

```lovelace
sample crash = file("samples/fx/crash.wav")
sample riser = file("samples/fx/riser_8bar.wav")

// Place clips at musical positions inside a section:
song s {
  section main {
    crash at beat(0)        // at the downbeat
    riser at beat(7.5bars)  // 7.5 bars in
  }
}
```

Because the `sample` source is any sample-valued expression, a clip can carry
the full edit chain (§4.11) — trim a phrase out of a long take, fade the edges,
normalize — and still be placed as a one-shot:

```lovelace
sample verse = normalize(fade(trim(file("takes/verse3.wav"), 2.5, 6.0), 0.02, 0.1))
song s { section main { verse at beat(16) } }
```

**Timing.** `at beat(n)` / `at bar(n)` position the clip `n` beats/bars from the
**song start**, on the same sample grid as note patterns (`sample_rate · 60 /
tempo` samples per beat) at the song's base tempo. The render automatically
extends to cover a trailing clip. (Stereo clips currently play centered, mixed
to mono like the per-note sampler path; section-relative placement and stereo
clip imaging are future work.) This is the canonical form the DAW emits and
re-imports, so hand-authored `.lace` and DAW edits round-trip losslessly.

#### Follow tempo — `warp`

`warp` says at which tempo a recording was played. When the clip is placed
with `at`, each beat of the recording lands on a beat of the song, at the
song's tempo, through tempo changes too. The pitch stays.

```lovelace
// A drum loop recorded at 128 BPM, in a song at 120 BPM.
sample beat = warp(file("loops/break_128.wav"), tempo: 128)
song s { section main { beat at bar(4) } }
```

| Name | Value | Default | Meaning |
|---|---|---|---|
| (first) | sample | | The recording. |
| `tempo` | BPM | | The tempo the recording was played at. |
| `markers` | array of `{ at, beat }` | `[]` | Warp markers. |
| `mode` | `"hits"` or `"smooth"` | from the audio | How the audio is stretched. |

- **Warp markers.** A marker pins a place in the recording, `at` in seconds
  from its start, to a beat of the clip, counted from 0 at the clip's start.
  The audio between two markers is stretched to fit. Before the first marker
  and after the last, the audio runs at `tempo`. Both the seconds and the
  beats must rise from one marker to the next.
- **The start.** The clip starts on beat 0. Audio before beat 0 does not
  play. A loop that starts with 80 ms of silence is written with a marker
  `{ at: 0.08, beat: 0 }`.
- **Modes.** `"hits"` keeps the attack of each hit as recorded and stretches
  the audio between hits. It suits drums and plucked sounds. `"smooth"`
  stretches everywhere alike and suits a pad or a voice. Without `mode`, a
  recording with at least four clear hits is stretched with `"hits"`.
- **Order of edits.** `warp` goes around `trim`, `reverse` and `vocal`. The
  times of the markers count from the start of the audio given to `warp`.
  `pitch`, `fade`, `normalize` and `gain` can go around `warp`. `trim`,
  `reverse`, `stretch` and `vocal` around `warp` are errors, with a message
  that shows the fix.
- The clip is stretched when the song is prepared, never while it plays. The
  bounce, playback in the DAW and the song text on its own play the same
  audio.
- **Slices.** The DAW's "Slice at hits" writes each piece as a clip of the
  same file through `trim`, with a fade of 1 ms in and 4 ms out:
  `fade(trim(file("loop.wav"), 0.469, 0.938), 0.001, 0.004)`. A piece of a
  clip that follows the tempo keeps its markers and the clip's mode:
  `fade(warp(trim(file("loop.wav"), 0.469, 0.938), tempo: 128, mode: "hits"), 0.001, 0.004)`.
- **Slices on drum pads.** "Slices to a drum kit" writes a kit with one pad
  per slice from C2 up:
  `C2: pad("Slice 1", fade(trim(file("loop.wav"), 0, 0.469), 0.001, 0.004) -> adsr(0, 0, 1, 0.005), level: 13.47db, note: C4)`.
  The `adsr` keeps each hit's attack, and 13.47 dB brings a pad played at
  velocity 1 to the level of the clip. A slice of a clip that follows the
  tempo is written with `stretch` to the song's tempo, since a pad plays its
  sound at its own speed.

```lovelace
// The third kick of the loop is late. Pull it onto beat 2.
sample beat = warp(file("loops/break_128.wav"), tempo: 128, markers: [
  { at: 0.0, beat: 0 },
  { at: 0.96, beat: 2 },
])
```

### 4.13 Ducking

Configure sidechain ducking between buses:

```lovelace
duck {
  trigger: vocal_bus
  target: music_bus
  amount: -3db
  attack: 10ms
  release: 100ms
}
```

The duck listens to both sides of the trigger bus, so a trigger panned to
either side ducks. It applies one gain to both sides of the target bus. The
trigger and the target must be different buses: a duck of a bus by itself is
an error.

The trigger can be one pad of a kit (7.5.2). Write the track that plays the
kit, then the pad's pitch in brackets:

```lovelace
duck {
  trigger: kit_track[C2]   // only the kick pad of the kit
  target: bass_bus
  amount: -6db
  attack: 4ms
  release: 150ms
}
```

- **A pad is picked by its pitch**, as in the kit: `[C2]`, `[F#2]`, or a MIDI
  number such as `[36]`.
- **A bus works as well.** `drums_bus[C2]` listens to the pad on `C2` of the
  kit of every track that is an input of `drums_bus`. A track of the bus whose
  kit has no pad on `C2` adds nothing.
- **A track's kit must have the pad.** `kit_track[D2]` for a kit with no pad on
  `D2` is an error.
- **The duck hears the pad after the pad's own `level` and `pan`.** It does not
  hear the stages after the kit (`kit { … } -> reverb(…)`), the track's
  effects or its fader. A pad turned all the way down ducks nothing. Between
  those ends the level matters little. The duck lowers its target towards
  `amount` while the trigger is above -20 dBFS, so the pad's level only sets
  how long each hit stays above that line.
- The other pads of the kit play as before and do not duck.

### 4.14 Buses and Sends

A track reaches the master in one of two ways: directly, or through the buses
it is an input of. A send adds a copy of the track to another bus, the way an
aux send on a mixer does.

```lovelace
bus drums {
  inputs: [kick_track, snare_track]     // heard only through this bus
  -> compress(ratio: 3, threshold: -12db)
}

bus space {
  inputs: []
  -> reverb(0.7, 0.3, 1.0)
}

send(snare_track, space)          // a copy of the snare goes to the reverb
send(lead_track, space, -6db)     // a quieter copy; the lead still plays dry

master { mix [drums: 0db, space: -4db] }
```

- **A bus input is exclusive.** A track listed in a bus's `inputs` is heard only
  through that bus (and any other bus that lists it). It no longer reaches the
  master directly.
- **A send is a copy.** `send(track, bus[, level])` keeps the track's own path,
  to the master or to the bus it is an input of, and adds a copy to `bus`.
  `level` is linear from 0 to 1, or decibels (`-6db`). It defaults to 1.
- The copy is taken after the track's fader, volume and pan.
- `send(bus, other_bus)` adds a copy of a bus's output to another bus in the
  same way. A bus that lists another bus in its `inputs` takes that bus
  exclusively.
- A bus at unity changes no level, in a stereo render and in a mono render.
- A track in `inputs` or in a `send` can be an identifier or a string with the
  track's identifier: `inputs: ["kick"]` is `inputs: [kick]`.

### 4.15 Groups

A group is a set of tracks that share a level, a mute and a solo. It has no
sound of its own: it is not a bus, and its tracks reach the master as they
would without it.

```lovelace
group beats "Drums" {
  volume: 0.8
  mute: false
  solo: true
  collapsed: true
}

track kick { kick_sound plays kick_notes  group: beats }
```

| Setting | Value | What it does |
|---|---|---|
| `volume` | a level, `0.8` or `-3db` | Scales the fader of each track in the group. |
| `mute` | `true` or `false` | The group's tracks play nothing, unless one is soloed. |
| `solo` | `true` or `false` | The group's tracks count as soloed. |
| `collapsed` | `true` or `false` | The DAW shows the group closed. |
| `color` | text | The group's colour in the DAW. |

- A group's identifier cannot be a word the language uses, such as `drums`.
- A track names its group with `group: <identifier>`.

---

## 5. Expressions

### 5.1 Arithmetic

```
a + b          // addition
a - b          // subtraction
a * b          // multiplication
a / b          // division
a ^ b          // exponentiation
a % b          // modulo
-a             // negation
```

### 5.2 Comparison

```
a == b         // equality
a != b         // inequality
a < b          // less than
a <= b         // less or equal
a > b          // greater than
a >= b         // greater or equal
```

### 5.3 Logical

```
a && b         // and
a || b         // or
!a             // not
```

### 5.4 Composition Operators

```
a -> b         // signal flow (a feeds into b)
a |> f         // transform (f applied to a)
a + b          // parallel (a and b simultaneously)
a >> b         // sequential (a then b)
```

Between two sounds, `+` mixes them. See 6.1.1a.

#### `->` (Signal Routing)

Routes audio or control signals through processors. Right side must be a signal processor:

```lovelace
saw(440) -> lpf(freq: 800) -> reverb(size: 0.5)
osc -> filter -> amp -> out
```

#### `|>` (Transform)

Applies a transformation to musical data. Right side must be a transform function:

```lovelace
melody |> transpose(5) |> humanize(time: 10ms)
pattern |> reverse |> stretch(2)
```

#### Combined Usage

Transform and routing can be combined. Transform operates on musical data; routing handles signals:

```lovelace
texture
  |> volume(~breathe(15s, 0.3) * 0.4)  // transform: adjust volume
  -> reverb(size: 0.9, mix: 0.7)        // route: process signal
```

### 5.5 Conditionals

```
if condition { then_expr }
if condition { then_expr } else { else_expr }

// Expression form
let x = if a > b { a } else { b }
```

### 5.6 Match Expressions

```
match value {
  pattern1 -> result1
  pattern2 -> result2
  _ -> default
}

// Examples
match character {
  "clean" -> lpf(freq: 800, res: 0.2)
  "growl" -> lpf(freq: 800, res: 0.7) -> drive(0.5)
  "acid" -> svf(freq: ~env, res: 0.8, mode: "lp")
}
```

### 5.7 For Expressions

```
for item in collection { body }

// With index
for (i, item) in collection.enumerate() { body }

// Comprehension form
let doubled = for x in xs { x * 2 }
```

#### 5.7.1 While Loops

```lovelace
while condition { body }

// Example: generative pattern building
var notes = []
var i = 0
while i < 16 {
  notes.append(rng.choice(scale))
  i = i + 1
}
```

### 5.8 Lambdas

```
fn(params) { body }
|param| expression        // short form for single param

// Examples
fn(x) { x * 2 }
|x| x * 2
fn(a, b) { a + b }
```

### 5.9 Line/Curve Expressions

```
line { time1: value1, time2: value2, ... }
curve(easing) { time1: value1, time2: value2, ... }

// Examples
line { 0: 0, 8bars: 1 }
curve(cubic(0.7, 0, 0.3, 1)) { 0: 100, 8bars: 150 }
```

### 5.10 Sequence Expressions

```
sequence [values...] @ rate

// Examples
sequence ["o", "a", "i"] @ 1/8
sequence [0.2, 0.5, 0.8, 0.5] @ 1/4
```

---

## 6. Synthesizers

### 6.1 Simple Form

```
synth name = oscillator -> filter -> envelope
```

#### 6.1.1 The Envelope Stage

`adsr(attack, decay, sustain, release)` in a synth's chain is that synth's
amplitude envelope. Times are seconds or durations (`10ms`), and `sustain` is a
level from 0 to 1. `ar(attack, release)` is the same envelope with no decay and
full sustain. The binding `amp_env = adsr(...)` in a synth block sets the same
envelope. A synth has one envelope: two `adsr` stages, or an `adsr` stage and an
`amp_env` binding, are an error.

The attack rises in a straight line. The decay and the release fall
exponentially, the shape of an analog envelope, and reach their target at the
stated time. A release reaches silence at its stated time.

`signal * adsr(...)` places the envelope after the signal, the same as
`signal -> adsr(...)`.

Parentheses do not change a chain. `saw(@pitch) -> (lpf(800) -> adsr(...))` is
the same chain as `saw(@pitch) -> lpf(800) -> adsr(...)`: the saw feeds the
`lpf`.

A chain held in a node binding works the same way. With `node fx = lpf(80) ->
adsr(...)`, the chain `saw(@pitch) -> fx` is `saw(@pitch) -> lpf(80) ->
adsr(...)`, and the per-note rule and its check see every stage. Each use of
`fx` gets its own copy of the stages, so `saw(@pitch) -> fx -> fx` runs two
filters. This holds for a binding of one stage, on either side of an arrow,
and for a binding built from other bindings: `node low = lpf(80) -> amp(0.5)`
and `node fx = low -> amp(0.5)` make `saw(@pitch) -> fx` the chain
`saw(@pitch) -> lpf(80) -> amp(0.5) -> amp(0.5)`. It also holds wherever the
chain is written: inside arithmetic, as in `(saw(@pitch) -> fx) * adsr(...)`,
and inside the arguments of a call, as in `lpf_mod(600, sine(3hz) -> fx,
400)`.

Scaling a chain continues it for the per-note rule: in
`(saw(@pitch) -> adsr(...)) * (0.5 + @velocity * 0.5)` the multiplication
comes after the `adsr`, so its use of `@velocity` is a compile error. The
check also sees through a block and a conditional to the chain they yield.

An arrow into any chain connects to the chain's first stage, however the
chain was made: written inline, held in a binding, returned by a function or
a block, or read from an array or an object. With `fn tone() { lpf(80) ->
amp(0.5) }`, the chain `saw(@pitch) -> tone() -> adsr(...)` plays the `lpf`.
Each use of a chain plays its own copy of the stages, after `->` and `|>`
alike. With `let fx = lpf(800)`, the chain `saw(@pitch) -> fx -> fx` runs two
filters, as `saw(@pitch) -> lpf(800) -> lpf(800)` does, and two tracks can
use one chain. A chain with a stage that cannot be copied can be used once.
An arrow into a stage that makes its own sound, such as an oscillator, fails
to build with an error that says so. So does a chain whose stages the engine
cannot copy whole for each note, a track, a bus or the master. A build never
plays part of a chain.

A modulation source can be a chain: in `lpf_mod(600, sine(3hz) -> amp(0.5),
400)` each voice runs the whole chain to move its filter.

A stage with several inputs keeps all of them in every copy. In
`mix(saw(@pitch), sine(@pitch * 2)) -> adsr(...)` each note plays the saw and
the sine, and `lpf_mod(600, mix(sine(3hz), sine(7hz)), 400)` moves its filter
with both sines. The same holds for `band_merge`, the three bands of
`band_split`, the modulation input of every `_mod` stage, and these stages in
the summed part, a track, a bus or the master. A stage that feeds several
inputs runs once: with `let s = saw(@pitch)`, the stage `mix(s, s -> lpf(800))`
runs one saw. In the per-note part, every source restarts with each note, as the
chain's own first stage does. A modulation source there starts at the same
phase on every note. The notes run in stereo when any source in the per-note
part is stereo, such as a spread `supersaw` in either input of a `mix`. A mono
source beside it keeps the level and the pan it has in a mono synth.

A modulated stage can start the effects of a track, a bus, the master, a
clip, or the stages after a drum or a sample: in `track t { S plays p ->
lpf_mod(600, sine(3hz), 400) }` the filter processes the track and the sine
moves it.

A binding that is also read as a value, for example as an argument of another
call, keeps one instance. It can be a stage once. Using it as a stage more
than once, or as a stage on the right of an arrow when it holds a chain, is a
compile error, and so is a binding that uses itself as a stage.

#### 6.1.1a Arithmetic on Sounds

`+`, `-`, `*` and `/` work on sounds. Each is short for stages you could
write yourself. Levels are what you write: a sum is not turned down to make
room for its parts.

| Write | Same as |
|---|---|
| `a + b` | `mix(a, b)` |
| `a - b` | `mix(a, b -> amp(-1))` |
| `s * k`, `k * s` | `s -> amp(k)` |
| `s / k` | `s -> amp(1 / k)` |
| `-s` | `s -> amp(-1)` |
| `s * adsr(...)` | `s -> adsr(...)` |

```lovelace
// Three layers, one filter, one envelope.
synth pad = saw(@pitch) + sine(@pitch / 2) * 0.5 + noise() * -24db
  -> lpf(1200)
  -> adsr(0.3, 0.4, 0.6, 1.0)
```

`+` and `*` bind tighter than `->`, so the filter above gets the whole sum. To
add a sound that has its own stages, use parentheses:
`(saw(@pitch) -> lpf(800)) + sine(@pitch)`.

The level `k` is a number, a ratio such as `1/2`, decibels or `@velocity`.
Decibels are the gain they stand for: `s * -6db` and `s -> amp(-6db)` both
play at 0.501 of the level. `s * @velocity` follows each note, so it goes
before the `adsr`, as `amp(@velocity)` does (6.1.2). Dividing by zero or by
`@velocity` is an error.

`mix` takes 2 to 16 sounds: `mix(a, b, c)` is `a + b + c`. A sound can be in a
sum twice, so `s + s` is `s * 2`.

A synth has one envelope, so the parts of a sum share it. Put the `adsr` after
the sum, or add effects of one enveloped sound:

```lovelace
synth keys = {
  let dry = saw(@pitch) -> adsr(0.01, 0.2, 0.6, 0.3)
  dry + (dry -> reverb(0.7, 0.3, 1.0)) * -9db
}
```

A sum where only some parts have the envelope is an error. For sounds with
envelopes of their own, use one track for each. In a synth without an `adsr`,
a `reverb` or a `delay` on one part of a sum runs per note when another part
brings a sound of its own.

An arrow leads into a sum, not into its parts. In `saw(@pitch) -> lpf(300) +
hpf(9000)` the filters would get no sound, so it is an error. Give each part
the sound: with `let x = saw(@pitch)`, write `(x -> lpf(300)) + (x ->
hpf(9000))`.

These are errors that name the stage to use:

- **A sound times a sound.** Use `tremolo`, `fm` or `adsr`.
- **A number plus a sound**, as in `lpf(600 + sine(3hz) * 400)`. Use
  `lpf_mod(600, sine(3hz), 400)`.
- **A frequency times a sound**, or an `adsr` that is added or scaled alone.
- **A drum or a sample in a sum.** Each plays on its own track. Effects after
  a drum can be scaled: `(kick() -> lpf(800)) * 0.5`.

#### 6.1.2 Per-Note and Summed Stages

A synth's chain is per note up to and including its `adsr` stage. Every note
runs its own copy of those stages. The stages after the `adsr` process the sum
of that synth's notes once, and keep running after the notes end, so a reverb
or delay tail rings out.

When the chain has no `adsr` stage, it is per note up to the first `reverb` or
`delay` (or `reverb_mod`, `delay_mod`). That stage and everything after it
process the sum.

```lovelace
// Per note: saw, lpf, adsr. Summed: reverb.
synth pad = saw(@pitch) -> lpf(1200, 0.4) -> adsr(0.3, 0.4, 0.6, 1.0) -> reverb(0.6, 0.3, 0.25)

// No adsr stage: per note up to the reverb, which processes the sum.
synth keys = triangle(@pitch) -> lpf(2000) -> reverb(0.4, 0.3, 0.2) {
  amp_env = adsr(0.005, 0.5, 0.0, 0.4)
}
```

Each track that plays a synth has its own copy of the summed stages. The
summed stages run once for all notes, so they cannot use a per-note input such
as `@pitch`, `@velocity` or `@gate`. Using one there is a compile error. Move
the stage before the `adsr`. The rule holds for an envelope written as
`signal * adsr(...)`, for the `out` chain of an instrument, and on every path
through nested conditionals. A stage that gets `@pitch` or `@velocity`
through a function, as in `saw(@pitch) -> fx(@velocity)` with `fn fx(v) {
adsr(...) -> lpf(500 + v * 4000) }`, fails to build with the same advice when
it lands in the summed part.

A wide source keeps its width through the per-note stages. When the chain
starts with a spread `supersaw` or a stereo sample, every per-note stage runs
in stereo, with its own state per side.

A synth body must make a sound: an oscillator chain, a drum, or a sample.
`synth s = 42` is an error.

#### 6.1.3 Sample and Drum Synths

A synth built on a sample, such as `synth vox = file("vox.wav") -> lpf(3000)
-> adsr(0.01, 0.1, 1, 0.2) -> delay(0.25, 0.3, 0.3)`, retriggers the sample on
every note and follows the same rule: the stages before the `adsr` run per
note, the stages after it on the sum of the notes. This holds however the
chain after the sample was made, for example returned by a function that
holds the `adsr`. A stereo file keeps its own left and right.

A drum followed by effects, such as `synth k = kick(0.8) -> reverb(0.5)`, plays
each hit with the drum's own envelope. Every stage after the drum runs once on
the track, so a reverb or a delay rings out after the hit. A drum has its own
envelope, so an `adsr` or `ar` stage after a drum is an error.

#### 6.1.4 FM

`fm(carrier, modulator, depth_hz)` modulates the carrier oscillator's frequency
with the modulator by up to `depth_hz`. The carrier must be an oscillator
(`sine`, `saw`, `square`, `triangle`, `supersaw`). The modulator can be any
signal: an oscillator, a chain such as `sine(@pitch * 2) -> amp(0.5)`, or a
`mix`. A modulator built from `@pitch` follows the played note at the same
ratio, so `fm(sine(@pitch), sine(@pitch * 2), 300)` keeps its 1:2 ratio on every
key. A modulator at a fixed frequency (`sine(880hz)`) stays fixed. A chain the
engine cannot build is an error.

#### 6.1.4a A Filter That Moves With the Note

`lpf_env(cutoff, amount, res)` is a low-pass filter whose cutoff follows the
note's amp envelope. At the envelope's peak the cutoff is `cutoff + amount`
Hz. When the note is silent it is `cutoff`. `lpf_vel(cutoff, amount, res)`
moves the cutoff by the note's velocity instead: a note at full velocity
plays at `cutoff + amount`. The amount can be negative. The filter then
closes as the envelope rises, or as notes get harder. The cutoff stays
between 20 Hz and 20 kHz. Without an amount, `lpf_env` uses 3000 Hz and
`lpf_vel` 2000 Hz. Both take `keytrack:` and `root:` as `lpf` does.

#### 6.1.4b An LFO in a Sound

`modulate(rate, shape, pitch:, cutoff:, level:, retrigger:)` is a stage that
moves a sound with an LFO:

```lovelace
synth wob = saw(@pitch) -> lpf(700, 0.3) -> modulate(1/8, "sine", cutoff: 2) -> adsr(0.01, 0.2, 0.8, 0.3)
synth lead = saw(@pitch) -> modulate(5hz, "triangle", pitch: 0.3, level: 0.2) -> adsr(0.01, 0.2, 0.8, 0.3)
```

- `rate` is in Hz, such as `5hz`, or a note length for one cycle, such as
  `1/8`. A note length follows the song's tempo.
- `shape` is `"sine"`, `"triangle"`, `"square"`, `"saw"` or `"random"`. The
  default is `"sine"`. Each shape starts at its middle and rises, except the
  square, which starts high.
- `pitch` moves the pitch by that many semitones each way.
- `cutoff` moves the cutoff of every filter in the sound by that many octaves
  each way.
- `level` dips the level. At `level: 0.5` the level falls to half at the
  bottom of each cycle.
- `retrigger` is `true` unless written. Each note then starts the LFO from
  the start of its cycle, as a plucked sound wants. With `retrigger: false`
  the LFO runs with the song, and all notes share its phase, as a pad wants.

Targets left out do not move. One stage can move several targets.

Every note runs its own LFO, so `modulate` belongs in the part of the chain
every note plays, before the `adsr`. A `modulate` with a `pitch` or a
`cutoff` after the `adsr` fails to build. With only a `level`, it works
anywhere, also on a track, a bus or the master, and runs with the song.

#### 6.1.4c A Second Oscillator, a Sub and Noise

`blend(wave, semitones:, cents:, mix:, sub:, noise:)` follows a sound's
oscillator and adds to it:

```lovelace
synth thick = saw(@pitch) -> blend("saw", cents: 7, mix: 0.5) -> lpf(1800, 0.3) -> adsr(0.01, 0.2, 0.8, 0.3)
synth organ = square(@pitch) -> blend("sine", semitones: 12, mix: 0.4, sub: 0.3) -> adsr(0.01, 0.1, 1.0, 0.2)
```

- `wave` is the second oscillator: `"sine"`, `"triangle"`, `"saw"` or
  `"square"`.
- `semitones` and `cents` set its pitch from the note. Both are 0 unless
  written. It follows the note's bend, vibrato and LFO as the first does.
- `mix` runs from the first oscillator alone (0) to the second alone (1).
  The default is 0.5.
- `sub` adds a sine one octave below the note, from 0 to 1.
- `noise` adds white noise, from 0 to 1.

The sum is divided by `1 + sub + noise`, so the blend never peaks above the
level one oscillator has. The second oscillator and the sub start with every
note, in step with the first. A `blend` tunes to the note, so it belongs
before the `adsr`. After it, the synth fails to build.

#### 6.1.4d How a Sound Plays Its Notes

`voices(mode, glide:, legato_glide:, unison:, detune:, spread:, drift:)` sets
how a sound plays its notes:

```lovelace
synth bass = saw(@pitch) -> lpf(400, 0.4) -> voices("legato", glide: 60ms) -> adsr(0.005, 0.2, 0.7, 0.1)
synth lead = saw(@pitch) -> voices("mono", glide: 120ms, legato_glide: true) -> adsr(0.01, 0.1, 0.8, 0.2)
synth pad = saw(@pitch) -> voices(unison: 5, detune: 15, spread: 0.8) -> lpf(2000) -> adsr(0.4, 0.5, 0.7, 1.2)
```

- `mode` is `"poly"`, `"mono"` or `"legato"`. The default is `"poly"`.
  - Poly plays every note on a voice of its own.
  - Mono plays one note at a time. A new note cuts the note that sounds and
    starts the envelope again.
  - Legato plays one note at a time too. A note that starts while the note
    before it is still held takes over that note: the pitch moves to the new
    note, and the envelope carries on with no new attack. A note after a gap
    starts with its attack.
  - When the note that sounds ends while an earlier note is still held, a
    mono or legato sound goes back to the newest note still held.
- `glide` is the time the pitch takes to slide from the last note played to
  a new note, such as `80ms`. A number is seconds. The slide is a straight
  line in semitones. In poly, each new note slides from the last note played.
  The second oscillator of a `blend`, the key tracking of a filter and the
  modulator of an `fm` follow the pitch as it slides.
- `legato_glide: true` slides only to a note that starts while another note
  is held. A note after a gap starts on its own pitch.
- `unison` plays each note as that many copies, from 1 to 8.
- `detune` is how far the outermost copies are from the note, in cents each
  way. The copies are evenly spaced between them.
- `spread` places the copies across the stereo field, from 0 (all in the
  middle) to 1 (the lowest copy at the left, the highest at the right).
- `drift` lets each copy wander slowly off its tuning, by that many cents rms
  (0 to 50). Unlike `detune`, which is fixed, the wander is slow random
  noise, most of it below 2 Hz, and each copy wanders on its own, so a
  stack sounds like players rather than a chorus. It works on one copy too.
  The noise is seeded by the sample the note starts on, its pitch and the
  copy, so a song renders the same every time. A few cents suits a plucked
  string, 5 to 10 a bowed section:
  `saw(@pitch) -> voices(unison: 6, detune: 6, spread: 0.8, drift: 8)`.

Each copy plays at `1 / √unison` of the level, so the stack is as loud as
one copy alone. The copies start a fraction of a cycle apart, so
they do not start in phase. Unison works with any source a note plays,
also with `fm`, a wavetable and a `blend`. `supersaw` is a ready-made stack
of detuned saws in one oscillator, and its own voices are not copies of the
chain.

A cut note, in mono or when the voices run out, falls silent over 5 ms, so it
does not click. `voices` sets how the notes play, so it belongs before the
`adsr`. After it, the synth fails to build.

#### 6.1.5 Oscillators

The oscillators are band-limited: a note's partials above half the sample rate
are removed before they can fold back as aliases.

- `saw`, `square` (with its pulse width) and `supersaw` correct every jump of
  the waveform with a band-limited step, and `triangle` corrects every corner
  with a band-limited ramp. The correction is a 64-sample windowed sinc, so
  aliases stay more than 100 dB below the fundamental up to A7, and the
  harmonics stay flat to 16 kHz at 44.1 kHz. The correction delays the
  waveform by 32 samples. A note's oscillator starts that far ahead, so the
  note still starts on time. An oscillator that runs without notes, such as
  `play(saw(220))`, starts 32 samples (0.7 ms) late.
- `wavetable`, `wavetable_mod`, `morph_env`, `morph_vel` and `wavetable_file`
  keep each frame in 16 band-limited copies, about half an octave apart, with
  1 to 256 harmonics. A note reads the copy with the most harmonics below half
  the sample rate. A frame from a file is band-limited the same way.
- `pluck` is a Karplus-Strong string. An allpass filter in its loop adds the
  fraction of a sample the delay line cannot, so the string is in tune within
  a few cents at every pitch and damping.

#### 6.1.6 Modulation Within a Note

The engine renders in blocks of 256 samples. Modulation that moves within a
note is applied every 16 samples, not once per block:

- a filter or wavetable that follows the amp envelope (`lpf_env`,
  `morph_env`),
- a note's bend and vibrato, which move the oscillator's pitch,
- the control signal of `hpf_mod`, `bpf_mod`, `drive_mod`, `reverb_mod` and
  `delay_mod`, of a parameter bound to a named modulator (`~lfo`), and every
  modulator on an effect value (`800hz ~ lfo(1/4) * 2oct`, see 4.6.2a).

`lpf_mod` and `fm` follow their modulator at every sample.

#### 6.1.7 Note Timing

A note starts and ends at its own sample, also inside a block. A note that
starts and ends within one block sounds for its length. This holds for synth
notes and drum hits, in a render and in live playback.

A note's end releases that note only. When a note repeats at the same pitch
and the next one starts before the first ends, the next one keeps sounding
until its own end. A sound plays up to 16 notes at once, the
notes of a chord included. A new note beyond that takes the voice of the note
that was released first. When every note is still held, it takes the voice of
the note held longest. The note it takes falls silent over 5 ms. A hit that takes the voice of a sounding hit leaves the
earlier hit's sound before it in place.

### 6.2 Graph Form

```
synth name {
  node osc = saw(freq: @pitch)
  node filter = lpf(freq: 800, res: 0.5)
  node amp = adsr(a: 0.01, d: 0.2, s: 0.7, r: 0.3)

  osc -> filter -> amp

  out = amp
}
```

### 6.3 Parameterized Instruments

```
instrument name(
  param1: Type = default,
  param2: range = default,
  ...
) {
  // Node definitions
  node ...

  // Connections
  node1 -> node2

  // Output
  out = ...

  // Macros (optional)
  macro macro_name(range) {
    param1: expression
    param2: expression
  }
}
```

### 6.4 Special References

- `@pitch` - Incoming note pitch, as a frequency. It can be scaled by a number
  or shifted by a frequency (`@pitch * 2`, `@pitch / 2 + 3hz`), and an
  oscillator built from it follows every note at that ratio.
- `@velocity` - Incoming note velocity (0-127 normalized to 0-1)
- `@gate` - Note on/off state
- `@duration` - Note duration
- `@note` - Full note object

#### 6.4.1 Custom Note Attributes

Patterns can pass custom attributes to instruments:

```lovelace
// In patterns - attach attributes to notes
E1:1/8(@vowel: ~yoi)
C4:1/4(@intensity: 0.8, @character: "growl")
```

In instruments, access custom attributes via `~@attr` (modulation bound to attribute):

```lovelace
instrument vocal_bass(vowel: string = "a") {
  node osc = saw(freq: @pitch)
  node filtered = osc -> formant_filter(vowel: ~@vowel)
  out = filtered
}
```

### 6.5 Modulation Binding

```
~modulator      // Use modulator's current value
~mod @ param    // Bind mod to specific parameter
```

---

## 7. Patterns

### 7.1 Note Patterns

```
pattern name {
  Pitch:Duration >> Pitch:Duration >> ...
}

// Examples
pattern melody {
  C4:1/4 >> E4:1/4 >> G4:1/2
  >> r:1/4 >> A4:1/8 >> G4:1/8 >> E4:1/4
}
```

### 7.2 Note Attributes

```
Pitch:Duration(attr: value, ...)

// Examples
E4:1/4(velocity: 0.8)
C4:1/8(intensity: 0.5, vowel: ~seq)
```

### 7.3 Chords

```
[Pitch Pitch Pitch]:Duration

// Examples
[C4 E4 G4]:1
[F3, A3, C4]:1/2    // comma optional
```

### 7.4 Rests

```
r:Duration

// Examples
r:1/4
r:1bar
```

### 7.5 Drum Patterns

```
drums name [grid_size] {
  instrument: pattern_string
  ...
}

// Pattern characters:
// x = hit
// . = rest
// X = accented hit
// o = ghost note

// Examples
drums beat [16] {
  kick:   x . . . x . . . x . . . x . . .
  snare:  . . . . x . . . . . . . x . . .
  hat:    x . x . x . x . x . x . x . x .
}

track drums { drum_kit() plays beat }
```

`drum_kit()` is the built-in pitch-addressed kit. Drum rows lower to the same
General MIDI pitches used by the DAW drum editor, so a beat keeps its audible
identity when it crosses DSL, GUI, preview, save, and render:

| Row names | Pitch | DAW row |
|---|---:|---|
| `kick`, `bass_drum`, `bd` | 36 | C2 / Kick |
| `snare`, `sd` | 38 | D2 / Snare |
| `clap` | 39 | D#2 / Clap |
| `hat`, `hihat`, `closed_hat`, `closed_hihat`, `ch` | 42 | F#2 / Closed hat |
| `pedal_hat`, `ph` | 44 | G#2 / Pedal hat |
| `low_tom`, `lt` | 45 | A2 / Low tom |
| `open_hat`, `open_hihat`, `oh` | 46 | A#2 / Open hat |
| `mid_tom`, `mt` | 47 | B2 / Mid tom |
| `crash` | 49 | C#3 / Crash |
| `high_tom`, `ht` | 50 | D3 / High tom |
| `ride` | 51 | D#3 / Ride |

Grid dynamics are semantic: `X` emits velocity `1.0`, `x` emits `0.8`, and
`o` emits `0.45`. The built-in kit supplies one synthesized voice per listed
row. To choose the sound of each row, build a kit of your own (7.5.2).

#### 7.5.1 Drum Voices

The drum voices are synthesized in the style of the classic analog drum
machines. Each hit plays to its natural end, whatever the note's length, and
starts at its own sample. Its pitch and decay move at every sample.

| Voice | Sound |
|---|---|
| `kick(drive)` | A sine whose pitch falls from a high start to its body pitch with a time constant of 10 to 16 ms, a short click, and an exponential decay. `drive` (0 to 1, default 0.3) starts it higher, shortens the decay and saturates the body. |
| `snare(tone)` | A body of two sine partials with a short pitch drop, plus band-passed noise with its own, longer decay. `tone` (0 to 1, default 0.5) tunes the body up and makes the noise brighter and longer. |
| `hat(decay)` | Six square oscillators at the inharmonic ratios of the TR-808, mixed with noise, through a high-pass at 7 kHz. `decay` (seconds, 0.005 to 1, default 0.05) is the time the hat takes to fall by 40 dB: a short decay is a closed hat, a long one an open hat. |
| `clap()` | Band-passed noise in four bursts about 10 ms apart, then a tail. |
| kit toms | A sine that drops in pitch, with a soft click. |
| kit `crash`, `ride` | The hat's metallic cluster with more noise and a long decay. |

`drum_kit()` plays `kick(0.72)`, `snare(0.58)`, the clap, `hat(0.035)` as the
closed hat, `hat(0.055)` as the pedal hat, `hat(0.3)` as the open hat, three
toms, the crash and the ride. Every voice at full velocity peaks at the same
level, within 3 dB.

The hats form a choke group: on one track, a hat that starts fades out the hat
that is still sounding, the way a closed hat stops an open one. The earlier
hat sounds until the sample where the later one starts.

#### 7.5.2 Kits Made of Sounds

A kit holds pads. Each pad sits on a pitch and plays a sound of its own: a
drum, a synth chain, a sample or a named synth. One track and one pattern then
play a whole beat, because the pitch of a note picks the pad.

```lovelace
synth Bell = sine(@pitch) -> adsr(0.001, 0.4, 0.0, 0.1)

synth Drums = kit {
  C2:  pad("Kick", kick(0.72)),
  D2:  pad("Snare", snare(0.58), level: -2db),
  F#2: pad("Closed hat", noise() -> hpf(8000, 0.4) -> adsr(0.002, 0.12, 0.0, 0.03), pan: 0.2),
  A#2: pad("Open hat", hat(0.3), pan: 0.2),
  C4:  pad("Bell", Bell, note: E5),
}

drums beat [8] {
  kick:  x . x . x . x .
  snare: . . x . . . x .
  hat:   . x . x . x . x
}

track kit_track { Drums plays beat }
```

Each entry of `kit { … }` is a pitch, a colon and a pad, and a comma
separates the entries. The pitch is a note name such as `F#2` or a MIDI number
from 0 to 127. Two pads on one pitch are an error.

`pad(name, sound, level: 0db, pan: 0, note: <the pad's pitch>)` makes a pad:

| Argument | Meaning |
|---|---|
| `name` | The name the DAW shows for the pad's row, a string. |
| `sound` | What the pad plays. |
| `level` | The pad's level, in decibels (`-6db`) or linear (`0.5`). |
| `pan` | The pad's place, from -1 (left) to 1 (right). |
| `note` | The pitch the pad's sound plays at. |

A sound without `pad(…)`, such as `C2: kick()`, is a pad with no name.

- **Every hit plays the pad's own sound with that sound's own envelope.** The
  stages after the sound's `adsr`, or after its drum, run on the sum of the
  pad's hits, so a reverb on one pad rings out on that pad only.
- **The pitch of a note picks the pad, and is not passed on.** The pad's sound
  plays at the pad's own pitch, so `sine(@pitch)` on `A3` plays 220 Hz. A pad
  with `note: E5` plays its sound at E5 instead, whatever row it sits on.
- **A pad that plays an audio file plays the whole file on each hit**, however
  long the note is, as a drum does. Give the file an `adsr` to end it with the
  note instead. The file plays at its own pitch on a pad with `note: C4`,
  because a sample plays at its recorded pitch on C4 (4.11):
  `C2: pad("Kick", file("kicks/deep.wav"), note: C4)`. The hit starts at the file's first sample with no fade-in, and a hit at full velocity on a pad at 0 dB plays the file at its own level.
- **A note on a pitch without a pad is silent.**
- A hat made with `hat(…)` stops the other `hat(…)` pads of the kit when it
  starts, as on a single drum track (7.5.1).
- Stages after the kit, as in `kit { … } -> reverb(0.4)`, run on the sum of
  all pads, before the track's own effects. The whole kit is one mixer strip.
- A duck can listen to one pad: `trigger: kit_track[C2]` (4.13).
- Rows of a `drums` block lower to the pitches of 7.5, so a kit with its kick
  on `C2`, its snare on `D2` and its hat on `F#2` plays the rows `kick`,
  `snare` and `hat`.

### 7.6 Pattern Transforms

```
pattern |> transpose(semitones)
pattern |> reverse
pattern |> invert
pattern |> invert(pitch)
pattern |> stretch(factor)
pattern |> volume(level)
pattern |> pan(position)
pattern |> humanize(time: beats, velocity: amount)
pattern |> swing(amount)
pattern |> quantize(grid, strength)
pattern |> fade_in(length)
pattern |> fade_out(length)
pattern |> silence(length)
```

A transform works on a pattern, on the pattern a track plays, and on a track in
a section. A chain runs from left to right. The song sounds the same whether it
is rendered from its text or opened in the DAW, where the transformed notes are
in the clip.

- `reverse` plays the pattern from its end, its rests included.
- `invert` turns the melody upside down. Each step up becomes an equal step
  down, measured from the first note, or from the pitch you give.
- `stretch(2)` plays the pattern at half speed, twice as long. `stretch(0.5)`
  does the opposite.
- `silence(1bars)` mutes the notes that start in the first bar.

Together these are the tools of a canon:

```
pattern theme  = { D4:4 >> F4:4 >> A4:2 >> G4:4 >> E4:4 >> D4:2 }
pattern mirror = theme |> invert(A4)
pattern bass   = theme |> stretch(2) |> transpose(-12)
```

`humanize` moves each note by a random time of up to `time` earlier or later, and
scales its velocity by up to `velocity` (a fraction, 0.1 is 10%). `time` is a
length like every other length of a pattern: a plain number is beats, so
`humanize(0.01)` is a hundredth of a beat, 5 ms at 120 BPM, and a duration such
as `10ms` is read at the tempo of the declaration (4.6.2b). It is not a number
of milliseconds: `humanize(10)` is ten beats.

---

## 8. Sections and Structure

### 8.1 Sections

```
section name [time_signature @ tempo] {
  track_expression
}

section name {
  ctx tempo = value
  ctx time = value

  track_expression
}
```

### 8.2 Track Expressions in Sections

```
// Single track
track_name:duration

// Parallel tracks
track_a:duration + track_b:duration

// Track with pattern override
track_name with { pattern: new_pattern }:duration

// Track with transforms
track_name:duration |> transform

// Events at specific times
sample at beat(0)
effect on bars([4, 8])
```

#### Track level: `fader` and `volume`

`fader(level)` sets a track's level **after its effects**, the way a mixer
fader does. It changes how loud the track is and nothing else.
`volume(level)` scales each note's **velocity** before the instrument plays it,
so a velocity-sensitive synth also changes its sound.

```lovelace
bass_track:8bars |> fader(0.7)                       // linear: 1.0 is unity, 2.0 is +6 dB
bass_track:8bars |> fader(-3db)                      // or decibels
bass_track:8bars |> fader(line { 0: 1.0, 8bars: 0.0 })  // or a curve over song time
pad_track:8bars |> volume(0.5)                       // softer notes, not a fader
```

A fader is not clamped at unity. It applies before any bus the track feeds, so
a send or bus input carries the faded signal.

In a `->` chain, `fader(level)` is a gain stage at that point. As the last
stage of the master chain it is the master fader, after the master effects:

```lovelace
master { mix -> compress(-12db, 3) -> limit(-1db) -> fader(0.8) }
```

The DAW writes its track and master faders in these two forms.

When the DAW reads a `master` block that mixes buses by name, or that has a
stage its master rack cannot hold, it keeps the block as written. An effect
added to the master in the DAW then follows the block's own stages, before the
master fader:

```lovelace
master {
  mix [
    drums: -2db,
  ]
  -> compress(ratio: 2, threshold: -10db)
  -> lpf(300.0, 0.1)
  -> fader(0.8)
}
```

When the DAW reads the block again, the last stages go back into the master
rack when the DAW writes them back in the same spelling. Here that is
`lpf(300.0, 0.1)`.

#### The `at` Keyword

Use `at` for delayed entries and sample triggers:

```lovelace
// Track delayed entry (start:duration)
lead_track at 8bars:8bars    // starts at bar 8, plays for 8 bars

// Sample triggers at specific times
crash at beat(0)              // trigger at downbeat
riser at beat(7.5bars)        // trigger at offset
fx_hit at bar(4)              // trigger at bar 4
```

### 8.3 Song Structure

```
song name {
  ctx ...

  section definitions...

  structure {
    section1
    >> section2
    >> section3 |> transform
  }
}
```

### 8.4 Markers and Named Stretches

A marker names a place on the timeline. A named stretch names a part of it,
from one place to the next. Neither plays anything. A place is `bar(n)`, `n`
bars from the start of the song, so the song starts at `bar(0)`.

```lovelace
marker "Drop" at bar(16)
marker "Breakdown" at bar(32) { color: "#e0a030" }

section "Intro" at bar(0) to bar(8)
section "Verse" at bar(8) to bar(24)
```

- A marker before `bar(0)` is an error.
- A stretch that ends where it starts, or before, is an error.
- A named stretch is written with a string after `section`. A `section` with an
  identifier is a section of the song that plays tracks (§8.1).

### 8.5 Tempo and Meter Changes

A song can change its tempo and its meter at a bar. Each change is one line,
beside the markers:

```lovelace
ctx tempo = 124
ctx time = 4/4

tempo 98 at bar(8)
time 3/4 at bar(16)
```

From `bar(8)` on, the song plays at 98 BPM. From `bar(16)` on, it is in 3/4.

- **Tracks run across a change.** A track plays its clips, its effects and its
  curves once over the whole song. A reverb tail rings on across the change.
- **Everything timed in bars or beats follows the tempo.** A note, a clip, a
  curve point such as `2bars: 0.5`, an echo of `delay(1beats, …)` and an LFO
  synced to the tempo land where the changes put them. A time in seconds stays
  where it is.
- **A bar keeps the length of the song's first meter.** `time 3/4 at bar(16)`
  sets the meter the song shows from that bar on. A place such as `bar(20)`
  still counts bars of the meter in `ctx time`, as the DAW does.
- **Write the changes before the tracks.** A curve in bars is placed when its
  track is declared, so it only follows the changes declared above it.
- A tempo of 0 or below is an error.
- A change before `bar(0)` is an error.
- Two tempo changes at one bar are an error, and so are two meter changes at
  one bar. A tempo change and a meter change can share a bar.
- When a song has `tempo` lines, a section cannot set a tempo of its own.

### 8.6 Free Time (Pieces)

```
piece name {
  ctx tempo = free
  ctx time = free

  layer name {
    event at absolute_time for duration
    ...
  }
}
```

---

## 9. Context System

### 9.1 Context Variables

```
ctx tempo = 120              // BPM
ctx time = 4/4               // Time signature
ctx key = C major            // Key
ctx swing = 0.0              // Swing amount (0-1)
ctx humanize = { time: 0ms, velocity: 0 }
```

### 9.2 Inheritance

Context flows down the hierarchy:
```
song -> section -> track -> pattern
```

Child scopes inherit parent context and can override:

```
song my_song {
  ctx tempo = 120
  ctx key = C major

  section verse {
    // Inherits tempo = 120, key = C major
  }

  section bridge {
    ctx key = A minor  // Override key
    // tempo still 120
  }
}
```

### 9.3 Tempo Transitions

```
ctx tempo = 100 -> 150 over 8bars
ctx tempo = 100 -> 150 over 8bars ease_in
ctx tempo = 100 -> 150 over 8bars cubic(0.7, 0, 0.3, 1)
```

### 9.4 Meter Changes

```
// Per section
section verse [7/8] { ... }

// Cycling meters
ctx time = [7/8, 7/8, 4/4]

// Additive meter
ctx time = 3+3+2/8
```

---

## 10. Modules

### 10.1 Imports

```
from "path" import { name1, name2 }
from "path" import { name as alias }
from "path" import * as namespace
```

### 10.2 Exports

```
export const NAME = value
export fn function_name() { ... }
export synth synth_name = ...
export song song_name { ... }
```

### 10.3 Standard Library

```
"std/osc"        // Oscillators: saw, sine, square, tri, noise, wavetable
"std/filter"     // Filters: lpf, hpf, bpf, svf, comb
"std/env"        // Envelopes: adsr, ar, lfo
"std/fx"         // Effects: reverb, delay, compress, limit, drive, chorus
"std/util"       // Utilities: mix, random, lerp
"std/easing"     // Easings: linear, ease_in, cubic, etc.
"std/improv"     // Improvisation: solo_over_changes, guide_tones
"std/instruments"// Pre-built instruments
```

---

## 11. Built-in Functions

### 11.1 Math

```
sin(x)           cos(x)           tan(x)
asin(x)          acos(x)          atan(x)
sinh(x)          cosh(x)          tanh(x)
exp(x)           log(x)           log10(x)
sqrt(x)          abs(x)           floor(x)
ceil(x)          round(x)
min(a, b)        max(a, b)        clamp(x, lo, hi)
lerp(a, b, t)
```

### 11.2 Array

```
len(arr)         first(arr)       last(arr)
take(arr, n)     drop(arr, n)     slice(arr, start, end)
map(arr, fn)     filter(arr, fn)  fold(arr, init, fn)
sum(arr)         reverse(arr)     sort(arr)
append(arr, x)   concat(arr1, arr2)
```

### 11.3 Random

```
random(seed)     // Returns RNG
rng.next()       // 0.0 to 1.0
rng.next_int(max)
rng.perlin(t)    // Perlin noise
rng.choice(arr)
```

### 11.4 Time

```
beat(n)          bar(n)
seconds(n)       ms(n)
```

### 11.5 Method Syntax

Functions can be called with method syntax when the first argument is the receiver:

```lovelace
// Equivalent forms
len(arr)         <==>  arr.len()
map(arr, fn)     <==>  arr.map(fn)
sum(arr)         <==>  arr.sum()
```

**Common methods:**

```lovelace
// Arrays
arr.len()                    // Length of array
arr.enumerate()              // [(0, x), (1, y), ...]
arr.append(x)                // Add element (mutates if var)
arr.sum()                    // Sum elements
arr.map(fn)                  // Transform elements
arr.filter(fn)               // Filter elements

// Patterns
pattern.segment(change)      // Extract notes for ChordChange
pattern.len()                // Number of events
pattern.duration()           // Total duration

// Sections
section.content              // Access section content
```

---

## 12. Easing Functions

### 12.1 Built-in Easings

```
linear
ease_in          ease_out         ease_in_out
```

### 12.2 Cubic Bezier

```
cubic(x1, y1, x2, y2) -> Easing

// Control points define the curve shape
// x1, y1 = first control point
// x2, y2 = second control point
```

### 12.3 Musical Presets

```
accelerando      // Gradual then fast
ritardando       // Fast then gradual
smooth           // S-curve
```

---

## 13. Audio Rate vs Control Rate

### 13.1 Annotations

```
@audio node osc = saw(freq: 440)    // Computed every sample
@control mod lfo = lfo(rate: 1/4)   // Computed per block
```

### 13.2 Automatic Inference

The compiler infers rate based on usage:
- Parameters of audio nodes -> audio rate
- Macro controls, UI -> control rate
- Musical events (notes, patterns) -> event rate

---

## 14. Error Handling

### 14.1 Optional Types

```
let result: Pitch? = parse_pitch(input)

match result {
  some(pitch) -> use(pitch)
  none -> fallback()
}
```

### 14.2 Default Values

```
value ?? default

// Examples
note.articulation ?? "sustain"
options.rate ?? 1/4
```

---

## 15. Future Considerations

### 15.1 Live Coding Support

- Hot-reloading of definitions
- REPL integration
- Time-travel debugging

### 15.2 Visual Representation

- Signal flow graphs
- Pattern visualization
- Arrangement timeline

### 15.3 External Integration

- MIDI I/O
- OSC support
- VST/AU plugin hosting
- DAW integration (as plugin or ReWire)

---

## Appendix A: Grammar (EBNF)

```ebnf
program        = declaration* ;

declaration    = const_decl
               | let_decl
               | var_decl
               | ctx_decl
               | fn_decl
               | type_decl
               | synth_decl
               | instrument_decl
               | effect_decl
               | pattern_decl
               | drums_decl
               | track_decl
               | section_decl
               | song_decl
               | audio_decl
               | sample_decl
               | duck_decl
               | import_decl
               | export_decl ;

const_decl     = "const" IDENTIFIER "=" expression ;
let_decl       = "let" IDENTIFIER (":" type)? "=" expression ;
var_decl       = "var" IDENTIFIER (":" type)? "=" expression ;
ctx_decl       = "ctx" IDENTIFIER "=" expression ;
audio_decl     = "audio" IDENTIFIER "=" file_expr ("->" processor)* ;
sample_decl    = "sample" IDENTIFIER "=" file_expr ;
duck_decl      = "duck" "{" duck_fields "}" ;
duck_fields    = ("trigger:" (expression | pad_trigger) ",")?
                 ("target:" expression ",")?
                 ("amount:" decibel ",")?
                 ("attack:" duration ",")?
                 ("release:" duration)? ;
pad_trigger    = IDENTIFIER "[" (pitch | integer) "]" ;   // a track or a bus

fn_decl        = "fn" IDENTIFIER generics? "(" params? ")" ("->" type)? block ;
generics       = "<" IDENTIFIER (":" constraint)? ("," IDENTIFIER (":" constraint)?)* ">" ;
params         = param ("," param)* ;
param          = IDENTIFIER ":" type ("=" expression)? ;

// Expressions
kit_expr       = "kit" "{" (kit_pad ("," kit_pad)* ","?)? "}" ;
kit_pad        = (pitch | integer) ":" expression ;
while_expr     = "while" expression block ;
at_expr        = expression "at" time_expr (":" duration)? ;

// ... (full grammar continues)
```

---

## Appendix B: Example Programs

See `/examples` directory:
- `pop_song/` - Simple pop song demonstrating high-level abstractions
- `ambient_generative/` - Free-time ambient piece with generative elements
- `prog_jazz/` - Complex meters, tempo changes, improvisation
- `electronic/` - Higher-order instruments, signal graphs, macros
- `scary_monsters/` - Full production demonstrating all features

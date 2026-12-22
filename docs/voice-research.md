# From speech to singing

A useful test for this instrument is to say a line, sing it, then move between
the two in a single breath. The composer should still recognize the words and
the speaker at the end of the experiment.

[The physical voice](voice-physics.md) covers the pressure-driven
instrument and reproducible experiments. The [lab notebook](voice-lab-notebook.md)
records what the measurements and listening passes changed in the design.

## What the voice is doing

The source and the vocal tract give a composer two ways to change a sound.
The vibrating folds provide a fundamental frequency (F0), harmonics and a
pattern of air pulses. Changing the shape of the tract changes the resonances
that favour particular harmonics. A singer can change pitch while keeping an
identifiable vowel, or sing several vowels on a held pitch. Those two parts
also interact, especially when a harmonic approaches a resonance.

This is the useful engineering picture in Gunnar Fant's
[*Acoustic Theory of Speech Production*](https://doi.org/10.1515/9783110873429),
Brad Story's chapter
[Mechanisms of Voice Production](https://bpb-us-e2.wpmucdn.com/sites.arizona.edu/dist/f/80/files/2023/10/BStory_HandbookSpeechProd_ch3-1.pdf)
and Johan Sundberg's
[The Acoustics of the Singing Voice](https://faculty.washington.edu/losterho/Sundberg.pdf).
For book-length treatments see Kenneth Stevens's
[*Acoustic Phonetics*](https://mitpress.mit.edu/9780262692502/acoustic-phonetics/)
and Sundberg's
[*The Science of the Singing Voice*](https://utpdistribution.com/9780875805429/the-science-of-the-singing-voice/).

A table of static vowel resonances gives only part of the information a
listener needs. In /steɪ/, air turbulence, closure, a brief release, voicing
and a moving vowel have different time scales. In /mi/, some of the movement
toward the vowel is audible while the nose is still resonating.
[Klatt's cascade and parallel synthesizer](https://sail.usc.edu/~lgoldste/Ling582/Week%2012/klatt1980.pdf)
separates excitation paths for voicing and frication.
[Smits](https://www.isca-archive.org/icslp_1996/smits96_icslp.pdf)
and [Jongman and colleagues](https://www.isca-archive.org/icslp_2000/jongman00b_icslp.html)
describe cues in stop releases, formant transitions and fricatives. This is
why the built-in voice has moving resonances, a nasal pole and zero, several
kinds of noise and a separate closure and burst for a stop.

Pitch and vowel quality can come into conflict. In
[Joliveau, Smith and Wolfe's work on sopranos](https://phys.unsw.edu.au/jw/soprane.html),
the first resonance tracks the fundamental high in the range. Vowels become
harder to distinguish there. The procedural voice permits a gradual lift of
the first resonance. A composer can also keep a word's identifying transition
on a lower note and take the sustain higher.

### Building a voice from air pulses

Try [Window](../examples/voice/window.wav) with the [score](../examples/voice/window.lace)
open. Willow and Sienna use the built-in `tract` voice. The entire sound
comes from an oscillator, noise and filters. Switching the last voice call
to June keeps the same words, notes and gestures and asks Kokoro to
generate the underlying sound. The renderers make different choices about
timing inside each syllable.

The [glottal source](../crates/vocal/src/synthesis/tract/glottis.rs)
uses the shape of a Liljencrants–Fant pulse. [Fant's discussion of the
voice source](https://www.speech.kth.se/qpsr/1988/1988_29_2-3_001-021.pdf)
and [Gobl's analysis of the Rd approximation](https://www.isca-archive.org/interspeech_2017/gobl17_interspeech.pdf)
give the background. Each cycle has a rise in airflow, a rapid closure
and a return to zero. The difference in flow across one audio sample gives
an average derivative even when closure is very fast. More tension makes
closure sharper. A breathier setting softens the closure and admits more
noise, strongest during the open part of the cycle.

For the /h/ in “hear”, air already passes through the vowel shape before
regular vibration takes over. A /k/ needs a closure and a distinct burst.
Confusing those two attacks turned “hey” into “kay” in an early listening
test. A similar timing problem occurs at the other end of a word. Listen
for the /n/ in “rain”. One /e/ carries three notes before the tongue
moves toward /ɪ/ and the nasal murmur takes over. Editing Willow's /e/
in the voice changes the sustained sound while the duration of the turn
and the final consonant remain properties of that performance.

The tract has five main oral resonances and a nasal branch. A voice can
set the first three frequencies and their bandwidths for each vowel.
Jaw and tongue motion, pitch, effort and adjacent consonants move them
away from those targets. A supported note also brings out a broad band
around 5.1 kHz. More air softens that projection. The dry built-in voice
still has a recognizably electronic quality, especially on exposed vowels.

### One sound can carry several notes

The [IPA chart](https://www.internationalphoneticassociation.org/IPAcharts/common_files/pdfs/pdfs_IPA_charts_archive/IPA_Doulos_2020.pdf)
has marks for both syllabic and non-syllabic sounds. They help describe
two opposite situations in a score.

**A consonant can be the whole syllable.** Try humming /m̩/ and opening
into /ɑ/. The pitch can stay constant through a large change of colour.
In a nasal stop the place of oral closure affects the acoustic contribution
of the oral cavity, as [Mannell explains](https://www.mq.edu.au/faculty-of-medicine-health-and-human-sciences/departments-and-schools/department-of-linguistics/our-research/phonetics-and-phonology/speech/physiology/nasal/nasality-review).
The built-in voice uses different closures for /m̩/, /n̩/ and /ŋ̍/. I tried
stretching an isolated /m/ from the speech model. I heard something like
“meh”. Extending its token or stretching the late part of /mɑ/ also let
the vowel through. A final syllabic nasal now has a vowel in the model's
context. The renderer holds the early closure and finishes the sound
before the vowel opens. A single /m̩/ carries the entire five-note hum in
[The long way round](../examples/voice/long-way-round.lace).

**Two vowel qualities can be one syllable.** In “round”, /aʊ̯/ can stay
open across several notes and close shortly before /nd/. The
[KTH singing rules](https://www.speech.kth.se/qpsr/1995/1995_36_1_001-022.pdf#page=17)
assign 35% of the diphthong to its second part and discuss variation by style.
I tried giving /ɑ/ and /ʊ/ separate notes. I heard a second attack, and
the word lost much of its rounding. A timed `offglide` keeps a single
phone. The procedural voice moves between vowel resonances during that
interval. For the local voice pack, the start of the turn is estimated
halfway through the voiced part of the model's diphthong. The score places
that point on the performance clock. Individual formants can begin moving
earlier or later. Without this edit, the normal trajectories remain in use.

## What changes as a speaker starts to sing

[Ozaki et al.](https://pmc.ncbi.nlm.nih.gov/articles/PMC11095461/) found
differences in syllable rate, pitch height and pitch stability across many
languages. These are population tendencies. A low, fast song and high,
deliberate speech should both be possible. In a
[listening study of speechsong](https://www.frontiersin.org/journals/psychology/articles/10.3389/fpsyg.2017.01108/full),
listeners also used register, timbre and tension. Lovelace therefore has a
continuous melodic weight, `sung`, and separate timing and colour controls.
Turning up `sung` does not change a written note's boundaries.

- **Speech** has targets on syllables. [Xu's target model](https://www.isca-archive.org/speechprosody_2002/xu02_speechprosody.pdf)
  and [Cole's review of prosody](https://cpb-us-e1.wpmucdn.com/sites/northwestern.edu/dist/d/1303/files/2018/01/Cole_LgCognition_Neurosci_2015-1pqxof9.pdf)
  motivate keeping pitch movement, duration and vocal effort together when
  emphasizing a syllable. [Klatt's analysis of read speech](https://www.sciencedirect.com/science/article/pii/S0095447019313609)
  and [work on boundary lengthening](https://www.internationalphoneticassociation.org/icphs-proceedings/ICPhS1999/papers/p14_0237.pdf)
  suggest listening for a slowdown near a phrase boundary. In unpitched
  speech the built-in voice makes room for the last syllable by shortening
  weak vowels. A pause or punctuation can end the group. A new line of
  score alone keeps the rhythm going. Written phone lengths stay fixed,
  and a row with an explicit vowel turn keeps its own timing.
- **Singing** has motion around notes. [Saitou et al.](https://dspace.jaist.ac.jp/dspace/bitstream/10119/18075/1/specom-final_Saitou2005.pdf)
  isolated the effects of preparing a change, going slightly past a target,
  vibrato and smaller deviations. Their [speech-to-singing system](https://staff.aist.go.jp/m.goto/PAPER/WASPAA2007saitou.pdf)
  also adjusts phoneme duration and spectral shape. Lovelace gives the
  anticipation, overshoot, glide, delayed vibrato and slow pitch drift
  separate controls. A run on one syllable changes notes within the vowel.
- **Rhythm** depends on which part of a sound a listener hears as the beat.
  [Zhang and colleagues](https://www.isca-archive.org/interspeech_2021/zhang21i_interspeech.pdf)
  studied consonant and vowel alignment in English and Mandarin singing.
  In the [KTH singing synthesizer](https://www.speech.kth.se/qpsr/1995/1995_36_1_001-022.pdf#page=17)
  a singer can prepare the next pitch during a consonant. By default a score
  places the whole attack on the beat. As `consonant_lead` rises, the
  consonants begin earlier. A cluster such as /st/ moves together. At full
  lead the vowel can land on the beat, provided the previous vowel has enough
  time to spare.
- **Breathing** helps mark the boundaries of a phrase. [Whalen et al.](https://pubmed.ncbi.nlm.nih.gov/7759655/)
  studied how a breath before an utterance changes the perception of
  synthetic speech. [Nakano et al.](https://staff.aist.go.jp/t.nakano/Breath/)
  found a broad spectral emphasis around 1.6–1.7 kHz in singing breaths.
  An `inhale` occupies its own time in the score. Its filtered noise changes
  colour as the mouth opens. The separate `breath` control adds air during
  phonation. Either can be used without the other.

### How much movement is in a held note?

I listened to sustained /a/ recordings from Julia Wilkins, Prem Seetharaman,
Alison Wahl and Bryan Pardo's [VocalSet 1.2](https://zenodo.org/records/1442513)
and measured the long tones labelled straight, forte and messa di voce for
singers f2, f7, m1 and m6. In the last exercise the singer swells and
recedes on one pitch. These are descriptive measurements of a small subset.
Individual singers varied widely even within one exercise.

| Recording label | Usable holds | 0.4–4 Hz | 4–8 Hz | 8–20 Hz |
| --- | ---: | ---: | ---: | ---: |
| Straight | 7 | 10.8 | 7.5 | 4.0 |
| Forte | 8 | 22.5 | 51.7 | 7.0 |
| Messa di voce | 10 | 17.8 | 52.2 | 5.6 |

Each value is the median pitch excursion in cents, expressed as the peak
amplitude of a sinusoid of equal power in the indicated band. I used
Praat autocorrelation every 5 ms over 75–1,000 Hz. I split the track at
unvoiced frames, level drops of more than 26 dB below the 98th percentile,
or pitch jumps above 85 cents per frame. For each run of at least 1.3 s
I trimmed 210 ms from the attack and 190 ms from the end. I excluded runs
whose middle 80% of pitches spanned more than 260 cents. I subtracted a
linear fit in cents and measured the spectrum with a Hann window, correcting
for window power. The high band can include pitch tracker error and vibrato
harmonics.

On a 3.4 s synthetic /ɑ/ at C4 with 0.23 semitones of vibrato at 5 Hz,
the three values were 5.2, 20.6 and 2.8 cents. A prototype with a changing
bend, vibrato rate and depth, level and timbre gave 14.3, 40.6 and 4.0.
That experiment led to two independent controls. `vibrato_rate` varies
continuously without restarting the cycle. The optional `fluctuation`
adds a small, reproducible pitch movement above 10 Hz. Leave it at zero
to keep the pitch smoother. The distinction follows the separate types
of F0 motion tested by [Saitou et al.](https://dspace.jaist.ac.jp/dspace/bitstream/10119/18075/1/specom-final_Saitou2005.pdf).

### Which harmonics should grow?

On a strong /o/ the second harmonic often overtook the first in the
recordings. On /i/ the first tended to stay well ahead. I measured 42
forte and messa di voce holds from the same four singers and synthesized
the corresponding pitches and vowels with `tract`. I used /ɑ/ for the
recordings labelled /a/. The table shows the median level of the first
harmonic minus the second, in dB. A negative value means a stronger
second harmonic.

| Vowel | Holds | VocalSet | Early prototype | With vowel-dependent projection |
| --- | ---: | ---: | ---: | ---: |
| a | 9 | −3.6 | +7.6 | +0.2 |
| e | 8 | −6.0 | −0.9 | −6.2 |
| i | 8 | +19.2 | +17.0 | +16.0 |
| o | 7 | −8.7 | +2.1 | −6.9 |
| u | 10 | +12.8 | +13.7 | +12.1 |

I measured voiced frames every 10 ms with a Hann window about six periods
long, bounded to 650–1,220 samples at 24 kHz. For each harmonic I summed
power within 0.42 times the local fundamental on either side, then took
the median difference per hold and per vowel. The synthetic notes lasted
2.65 s, with `support: 0.85` and `breath: 0.08`. I measured 0.20–2.48 s.

That difference includes the effect of the vocal tract. It changes with
the pitch and tells us little about a singer's glottal closure in isolation.
The [resonator](../crates/vocal/src/synthesis/tract/resonance.rs) now
draws the first resonance slightly toward a nearby second harmonic on
open vowels. Closed vowels can brighten higher up while keeping the
fundamental. The recordings were listening and measurement references.
The built-in voice generates every cycle from the score.

I also tried feeding a pressure estimate back into the pulse, inspired by
[Titze's account of source–filter coupling](https://pmc.ncbi.nlm.nih.gov/articles/PMC2811547/).
With stronger feedback the high harmonics moved more, but the voice also
sounded rougher. I left it out. Changing the second resonance of /e/
made a clearer audible difference. Try switching from Willow to Sienna
without changing a single note.

### How to keep a long vowel alive

On a held /i/ I could hear a stable pitch but very little change in tone.
At the other extreme, an airy “no” could lose its pitch halfway through.
These turned out to be different problems.

**Voicing.** Stretching a speech token can prolong the consonant or the air
at the end of the word. Stretching a few acoustic frames for the full note
can produce a weak or buzzy vowel. I got a cleaner sound by asking the
generator for a short, changing version of the voiced middle. At full
support a long, steady section takes just nine frames (112.5 ms) on this
short clock. Lovelace reads neighbouring cycles at matching phases to
fill the written duration. The phase correction reaches the original
release with zero slope. The timing of an attack, a marked offglide, a
passing note or a rest stays on the score.

**Tone.** [Lee and Dong](https://www.isca-archive.org/interspeech_2011/lee11e_interspeech.pdf)
investigated modelling vibrato together with the spectral envelope.
[Cantor Digitalis](https://link.springer.com/article/10.1186/s13636-016-0098-5)
connects effort to multiple aspects of the sound and includes small
irregularities. [Measurements across four singing registers](https://pubmed.ncbi.nlm.nih.gov/21361458/)
also show that singers use different resonance strategies across vowels
and pitches. I compared long /a/, /i/ and /u/ recordings from VocalSet
with synthetic holds. On /i/ the two lowest harmonics could dominate
the model output and obscure the higher pair of vowel resonances.

The renderer now lets harmonics grow and recede as vibrato carries them
across resonances. A rise in effort can also brighten the sound and
change the balance of air and tone. A stronger version put an audible
wah on /a/, so the change is bounded and the extra upper resonance is
concentrated on close front vowels. These are synthesis choices tuned
by ear. They do not infer the singer's anatomy or reproduce a measured
performance. Written gestures can take over each control independently.

For a repeatable comparison, render 2.85 s of /noʊ/ on C4 with
`af_nicole`, first with `support: 0` and then with the default 0.7.
On the 24 kHz floating-point output of the CPU renderer, Praat reported
a pitch in 220 of 357 frames (62%) and then in all 357 frames between
0.56 and 2.35 s. With `af_bella` singing
/sɑ/ on A4 the same figures were 0% and 100%. I used autocorrelation
every 5 ms from 80 to 620 Hz with a silence threshold of 0.033. The
earlier A4 was still faintly audible at about −52 dBFS RMS in this
window. A tracker can miss a quiet tone after a loud /s/. Listen at
matched loudness and check the waveform as well as the pitch track.

I also tried all 15 syllables below on A3, C4 and A4 for `af_bella`,
`af_heart` and `af_nicole`, and C3, G3 and C4 for `am_michael`. Each
take used one note, the default voice controls and the same 2.85 s
duration and analysis window as above.

> /mi/ · /mɑ/ · /ju/ · /sɑ/ · /loʊ/ · /noʊ/ · /naʊ/ · /flaɪ/ · /heɪ/ · /mun/ · /steɪ/ · /maɪn/ · /siŋ/ · /hɛl/ · /m̩/

All 180 takes stayed voiced and within one semitone throughout the
measured window. The largest absolute error in a take's median pitch was
11.2 cents. The most useful failure during development was a high hum.
The model sometimes gave the closure only two frames. The renderer can
now sustain that brief voiced part without lengthening the /m/ at the
start of an ordinary word. A listener still needs to judge the vowel,
the attack and the release. Even an accurately pitched /i/ can sound
mechanical in isolation.

## Sound colour, vocal modes and effects

[Complete Vocal Technique](https://cvtresearch.com/vocal-modes/general/)
offers four recognizable starting sounds. The distinction between a
restrained Curbing sound, broad Overdrive and more pointed Edge is useful
even at the same pitch. Studies of
[Curbing](https://pubmed.ncbi.nlm.nih.gov/28268130/),
[Overdrive and Edge](https://pubmed.ncbi.nlm.nih.gov/27876301/) and
[vocal tract dimensions](https://pubmed.ncbi.nlm.nih.gov/32111459/)
report both acoustic and anatomical differences in trained singers.

The four mode names in a score recall starting values for **metal**, **density**
and **twang**. The numbers are instrument settings chosen by ear. A listener
can vary one while holding the others, the pitch and the lyrics constant.

[Brixen and colleagues](https://cvtresearch.com/wp-content/uploads/2015/04/On-acoustic-detection-of-vocal-modes-AES132.pdf)
compared six singers. Their analysis suggests listening to the first two
harmonics separately from the energy around 2–4 kHz. In a
[study of Overdrive](https://pevoc.org/pevoc12/abstracts/FP115.pdf), the
male subject tuned his first formant to the second partial. These are small
studies. The [published CVT examples](https://cvtresearch.com/vocal-modes/general/)
also vary substantially by vowel. The neural voice therefore biases the
second harmonic relative to the first as metal increases and emphasizes a
separate upper band for twang. It balances power frame by frame so a change
of colour can be heard at a comparable level.

| Question to audition | Research behind the control | What the engine varies |
| --- | --- | --- |
| Can the vowel carry more bite? | [Timbre and metal](https://pubmed.ncbi.nlm.nih.gov/34973893/) | Source strength and harmonic balance |
| Can the body of a note thin while its pitch holds? | [Same-pitch density experiment](https://pubmed.ncbi.nlm.nih.gov/30122461/) | Weight in the upper harmonics |
| Can it cut through a mix without raising the whole fader? | [Sundberg and Thalén on twang](https://pubmed.ncbi.nlm.nih.gov/20083379/) | Resonance placement and upper midrange focus |
| Can the end of a word turn airy? | [Adding air](https://pubmed.ncbi.nlm.nih.gov/31628046/) and [Klatt and Klatt](https://pubs.aip.org/asa/jasa/article-abstract/87/2/820/658951/Analysis-synthesis-and-perception-of-voice-quality) | Mix of periodic excitation and spectrally shaped noise |

These mappings are approximations. The twang study used one singer. A
[review of belting](https://pmc.ncbi.nlm.nih.gov/articles/PMC13552544/)
reports variation between singers, vowels and definitions. The controls do
not measure the position of anatomical structures or impose singing pedagogy.
Likewise, [the comparison of five rough effects](https://pubmed.ncbi.nlm.nih.gov/34972633/)
is a reason to describe the current `roughness` control narrowly. It adds
irregularity or subharmonics. It cannot reproduce five separate techniques.

## How to listen and measure

The local voice pack uses [Kokoro-82M](https://huggingface.co/hexgrad/Kokoro-82M)
and the [ONNX Community export](https://huggingface.co/onnx-community/Kokoro-82M-v1.0-ONNX).
Its three stages expose predicted timing, acoustic frames and finally the
waveform. Holding a phoneme token in the first experiment prolonged consonants
and let the voice fade mid-note. Holding the middle of a voiced acoustic
trajectory preserves the onset and the offglide. The alignment is estimated
from token durations and predicted energy, so phone edits can still affect a
neighbouring sound.

An ascending scale revealed a different limit. Driving the speech generator
directly much above D5 made sustained vowels fade or lose their pitch.
For extreme notes Lovelace generates a vowel nearer the centre of the
voice and re-spaces its cycles using [pitch-synchronous overlap-add](https://www.sciencedirect.com/science/article/pii/016763939090021Z).
As the shift grows, the resonances move with the note. This keeps a high
fundamental audible and low pulses connected. The extremes sound stylized.
For natural phrasing, audition a line in the middle of the singer's range
before transposing it.

Test a dry voice first. Listen without the lyric, transcribe it, and then
compare with the score. Check attacks and delayed note changes separately
from the pitch in a sustained window. A voice can be accurately in tune and
still have a damaged consonant. A recognizer can also guess a familiar phrase
from context. Include unfamiliar sentences as well as familiar phrases.

For acoustic checks, [pYIN](https://webspace.eecs.qmul.ac.uk/s.e.dixon/pub/2014/MauchDixon-PYIN-ICASSP2014.pdf)
tracks a plausible pitch path through competing candidates.
[WORLD](https://www.jstage.jst.go.jp/article/transinf/E99.D/7/E99.D_2015EDP7457/_article)
separates pitch, spectral envelope and aperiodicity.
[Garellek's chapter on voice](https://pages.ucsd.edu/~mgarellek/files/Garellek_Phonetics_of_Voice_Handbook_final.pdf)
discusses harmonic balance and noise measurements. Inspect the waveform,
spectrum and voicing together when a tracker reports an octave jump or a
subharmonic. Listen again after matching levels. A bright, louder voice can
win a comparison on level alone.

## Listening pass on the supplied examples

Run `uv run scripts/measure_voices.py` from the repository root to reproduce
the pitch and colour checks below. The [measurement script](../scripts/measure_voices.py) reads the
WAVs directly. Timing, melody and analysis windows are fixed for this test.
With `--check`, at least 80% of frames in each note window must be voiced
and the median must lie within 25 cents of the written pitch. In “All
night” the level must fall by at least 2 dB between the two swells.
The four vowel levels must span at most 1 dB. The relative second harmonic must
rise by at least 3 dB from Neutral to Overdrive and the relative upper band
by at least 3 dB from Overdrive to Edge. These tolerances track changes to
the examples. A listener still has to judge the quality and character of
the sound.

The [dry previews](../examples/voice/) are 24 kHz mono WAVs of the
Lovelace mix. The voices sing or speak the written IPA. The reference
recordings linked above were used for listening and spectral comparison
only. No reference audio is embedded in the voices.

I listened to each dry render and also ran a local, unprompted
[whisper.cpp](https://github.com/ggml-org/whisper.cpp) transcription with
`base.en-q5_1`. All five original examples (“Glass”, “In a dream”, “River”,
“Four colours” and “Stay”) matched the intended words after ignoring case
and punctuation. Earlier takes exposed specific failures. The electronic voice
could turn “rain” into “ring”. In one sung take “can” sounded like “can't”.
The weak form /kən/ kept the line clear across three tested voices.

In another render of [Stay](../examples/voice/stay.lace), Whisper heard
“till the” as “day alone”. I tried five articulations. The takes with a
louder /t/ still sounded close to /d/ until I added a 38 ms /h/ between
the burst and the vowel. This was the one take of the five where Whisper
returned the full line. The listening pass was unblinded and used selected
examples. Estimating a general word error rate would require a separate
collection of unseen lines.

I compared the same melody with and without gestures on “I never told
you why”. With af_heart the /t/ of “told” on E4 had a sharp, distorted
attack. The predicted F0 ran straight through the burst. Even removing
the extra sustain energy from the entire line left a peak above full
scale. The local model now reduces unusually strong /p t k/ releases
as a unit, before the composer's gain changes. On the original score
the measured true peak of the straight sung line dropped from +3.3 to
−5.9 dBTP. The [regression test](../tests/speech.rs) checks the attack
and the following vowel separately.

I then tried three new lines in the other voices for [Last train](../examples/voice/last-train.wav).
In an isolated audition of the announcement I heard “trains cross the
bridge”. Whisper repeatedly heard “trains across the bridge”, even after
shortening the /z/ and /k/. In the [full scene](../examples/voice/last-train.lace)
it transcribed every word correctly. The three passages were within 1.5 dB
of each other in RMS level. The inhale just before “but leave a light on
for me” was about 12 dB below the level of the last passage.

I also tried the [Wav2Vec2 speech recognizer](https://huggingface.co/facebook/wav2vec2-base-960h)
using [the quantized ONNX export](https://huggingface.co/Xenova/wav2vec2-base-960h),
16 kHz mono input and greedy letter decoding. It got the entire spoken line
right on all three attempts. It lost words on the held notes in both sung
lines, where Whisper recovered the words. The same problem showed up on
“River”. For judging a change in diction, compare the takes by ear as well.

For a listening comparison in context, [the accompanied version](../examples/voice/river-mix.wav)
plays the same dry vocal with a short instrumental lead-in. It uses high-pass
filtering and a little reverb. Whisper recovered the complete lyric from
the mix. The pitch measurements below use the dry take.

[A little longer](../examples/voice/a-little-longer.lace) tests a different
kind of overlap. The lead turns “could we” from speech into melody, a bass
enters under “stay”, and an alto doubles part of the next line. The lead
returns to speech after their final chord. I listened to the parts alone
and together, softened the entrance of the bass and shortened the reverb
on the lead. Whisper recovered the words in the [trio](../examples/voice/a-little-longer.wav),
including the final “please”.

### Singing together

In [Just like that](../examples/voice/just-like-that.wav), a dance lesson
turns into a waltz. At about 13 seconds the singers both say “turn”. I
heard two /t/ releases in the first mix. In the separate vocal tracks the
peaks of the bursts were 114 ms apart. I measured the energy above 3.5 kHz
in 10 ms Hann windows with a 1 ms hop.

In the [score](../examples/voice/just-like-that.lace), I moved the lower
voice 0.16 beats earlier, added the same amount of time to the first A3
and lowered just its /t/ by 5 dB. That put the peaks 14 ms apart. I hear
one attack, and the two singers keep their original timing on “with me”.
The last question needed a different edit. Raising pitch at the end of
“that” had little effect because /t/ is voiceless. Moving the rise to
`vowel..coda` made the question audible on /æ/.

### The same words spoken and sung

After editing the examples, I wrote eight new sentences. Each singer spoke
two of them freely, then sang the same IPA on seven notes, one word per
note. I kept the first takes and listened to all sixteen. The melody was
A3, C4, D4, C4, E4, D4, C4, transposed down five semitones for the low voice.
The durations were 450, 450, 800, 400, 600, 350 and 1,100 ms.

| Voice | First line | Second line |
| --- | --- | --- |
| `af_heart` | Five black birds flew past the church. | Those green gloves are made of wool. |
| `af_bella` | Hush, the dog can smell the bread. | Turn those lights off at the gate. |
| `am_michael` | Which small boy took out the trash? | She left six notes by the phone. |
| `af_nicole` | Please bring fresh tea when we land. | Thick white fog hid half the road. |

Whisper matched six of eight sentences in each delivery, ignoring case,
punctuation and music symbols. In both sets it joined “black birds” into
“blackbirds” and heard “hid” as “hit”. The second recognizer made many
more errors, especially on the airy voice and sustained notes. I knew the
text while listening. A blind human transcription test remains useful.

Whisper got “tea” and “fog” right even though I heard their notes fall
away. The speech model had inserted a pause inside the time allotted to
each word. At the join between two timed notes, the renderer now shortens
long, quiet gaps before stretching the vowel. It leaves written rests,
breaths and free speech alone. In the middle 60% of “fog”, the share of
5 ms frames with a detected pitch rose from 17% to 90% in the new render.
On “tea” it rose from 23% to 64%. These checks used Praat autocorrelation
from 75 to 500 Hz. The [synthesis tests](../crates/vocal/src/synthesis/tests.rs)
include the line about fog so that future changes can be checked on the
actual vowel.

The better holds came at a cost. On these two renders Whisper heard
“tea while” and “fog it”. I tried five ways to shorten the gap, then
seven pronunciations or phone edits for “when” and eight for “fog hid”.
For example, giving /w/ 90 ms and /n/ 65 ms with a 3 dB lift on /w/
recovered the intended transcription of the line about tea. I heard a
clearer attack with a longer /h/ in “hid”, though the recognizer still
returned “it” on all eight takes. In this voice, listen carefully where a
quiet word begins straight after a stop.

### When a word disappears or changes

I tried six more lines in free speech, in song and in a single phrase
that begins to sing on its fifth syllable. Each voice took three lines.
Whisper matched 13 of the 18 first takes word for word after ignoring
case, punctuation and music marks. That score counts “half-pass too” as
a miss for “half past two”. I could hear the intended phrase there.

The start of “I hid the keys beneath the stairs” was a different problem.
I heard “hid the keys” in both the spoken and the mixed reading. For the
spoken line, all four local voices predicted zero voiced frames for /aɪ/.
I counted 12.5 ms frames with F0 above 65 Hz and model energy above 3 in
the first phone. With secondary stress, the count rose to 9–12 frames.
The [local renderer](../crates/vocal/src/synthesis/neural/mod.rs) now tries
that reading only when an unmarked opening diphthong is a word by itself
and has no voiced frames. It keeps the retry if at least three frames are
voiced. The original IPA and phone indices stay intact.

Whisper still returned “hit” in the mixed take. English offers cues to a
final /d/ before the consonant itself. [Luce and Charles-Luce](https://doi.org/10.1121/1.392651)
measured the duration of the preceding vowel and the closure in connected
speech. [Hogan and Rozsypal](https://pubmed.ncbi.nlm.nih.gov/7372932/)
found that the relative importance of vowel duration, voicing during
closure and the release depends on the sounds involved.

I kept secondary stress on /aɪ/ and varied two duration pins in the same
mixed reading by am_michael. Each cell gives the recognizer's word.

| Duration of /ɪ/ | 35 ms for /d/ | 65 ms for /d/ |
| ---: | --- | --- |
| 100 ms | hit | hit |
| 150 ms | hid | hid |
| 200 ms | hid | hid |

The middle length sounded the most conversational to me. I kept
`/ˌaɪ hˈɪ[150ms]d[35ms] ðə kˈiz/` for that pickup. These are durations
in the score. The acoustic closure can move relative to the phone boundary.
The six decisions come from one recognizer on one line. A different voice
or a faster pickup could call for a different length.

I rendered the 18 readings again. The opening vowel fix recovered the
spoken pronoun. I edited the mixed and sung readings of the same line,
aspirated the /t/ of “two” in another spoken line, and set /f/ to 105 ms
and /d/ to 70 ms in the sung word “feed”. The other 13 files were
byte-for-byte unchanged. Whisper matched all 18 revised readings.
These were rehearsed lines. The same recognizer helped select the edits,
so a first listen by someone unfamiliar with the words is still valuable.

### A second singing model

I also tried nine takes with [SoulX-Singer Q8](https://huggingface.co/audio-cpp/SoulX-Singer-GGUF)
through audio.cpp. The clearest comparison used a separate synthetic
af_bella recording of “The moon will rise again” for the voice and a
50 Hz pitch track measured from the af_heart performance of “River”.
I matched the two versions of “River” to −25.7 LUFS for listening. The
new voice held a more uniform colour through “still” and took a short
breath before the second line. The raw output briefly clipped.

Whisper recovered the lyric. The ten measured note centres were within
9 cents of their targets. A separate take driven by notes alone with a
different reference voice missed one target by 44 cents. In a mixed
speech and song test, one recast of “In a dream” produced extra words
around “singing my name”. The comparison used different references and
does not isolate the effect of any one model setting. I kept this as a
listening experiment. A second model adds a large download and can move
the words and breaths independently of their written positions.

### Tuning and colour

The [measurement script](../scripts/measure_voices.py) uses
[Praat autocorrelation](https://praat.org/manual/Sound__To_Pitch__raw_autocorrelation____.html)
through Parselmouth. The time step is 5 ms and the search range 130–480 Hz.
For [Window](../examples/voice/window.wav), the script checks “hear”,
all three notes on “rain”, “leave” and both syllables of “window”. All
seven windows were fully voiced with Willow, Sienna and June. The largest
absolute median errors were 7.7, 8.5 and 5.8 cents respectively.

The short C4 in “rain” exposed an interaction between pitch bend and
vibrato. With Sienna the middle 80 ms initially measured 43 cents flat.
Shortening the slide alone left the error above 40 cents. A smaller bend
and narrower vibrato through the turn brought it to 5 cents flat. The
wider vibrato now arrives with the `rain` gesture on the long A3.

Here are the measurements for the Kokoro lead in
[River](../examples/voice/river.wav), rendered on CPU. These are
selected portions of the vowel holds. The note attacks, slides
and expressive releases move away from those centre pitches by design.

| Word | Seconds | Target | Median Hz | Cents from target |
| --- | --- | --- | ---: | ---: |
| sun | 0.94–1.21 | D4 | 293.81 | +0.9 |
| down | 1.80–2.34 | A3 | 218.80 | −9.5 |
| roads | 3.47–3.76 | C4 | 262.20 | +3.8 |
| still | 4.59–4.73 | A3 | 219.49 | −4.0 |
| hear | 6.12–6.49 | C4 | 263.06 | +9.5 |
| river | 7.19–7.48 | E4 | 329.80 | +0.9 |
| calling | 8.22–8.45 | C4 | 261.57 | −0.4 |
| home | 9.45–9.58 | B3 | 246.74 | −1.4 |
| home | 9.716–9.780 | C4 | 262.64 | +6.7 |
| home | 9.95–10.29 | A3 | 221.13 | +8.9 |

The two voices in [Can you hear me now?](../examples/voice/can-you-hear-me.wav)
share the same gesture with slightly different vibrato settings. The
middle of “now” (2.24–3.68 s) measured 261.46 Hz, 1.1 cents below C4.
The hold on “clear” (7.36–8.94 s) measured 164.31 Hz, 5.3 cents below E3.
Both windows were fully voiced.

In [All night](../examples/voice/all-night.lace), “stay” lasts six seconds.
After two shorter notes the voice lands on C4 for 5.08 s. The RMS level
in three windows on that note was −21.78 dBFS (3.52–4.14 s), −25.74 dBFS
(4.76–5.14 s) and −20.68 dBFS (6.23–6.86 s). The singer comes back
stronger after the dip. Each median pitch was within eight cents of C4.
I found that editing the final 217 ms of /eɪ/ could flatten the automatic
swell much earlier. The renderer now treats directions that start at
the offglide independently of the held part of the vowel.

The same [measurement script](../scripts/measure_voices.py) checks the
five notes hummed on /m̩/ in [The long way round](../examples/voice/long-way-round.wav).
Every frame in the five windows had a detected pitch. The largest
median error was 17.3 cents on the first C4. A pitch tracker cannot tell
whether the lips stayed closed, so I also listened for an unwanted vowel.

I tried two takes of “all round” with af_heart at 90 BPM. Both ended on
A3, with 85 ms for /n/ and 50 ms for /d/. I gave the turn from /a/ to /ʊ/
85 ms in the first take and 420 ms in the second. At 1.33 seconds into each
take I heard a more rounded sound in the second one. Pitch was similar
(221 and 219 Hz). In 60 ms Hann windows centred there, power from 1,550
to 3,800 Hz relative to 430–1,400 Hz fell from −7.1 to −21.6 dB. This
captures a change of colour at that instant. It does not measure lip
position or the precise acoustic boundary of the vowels.

For [Four colours](../examples/voice/four-colours.wav), each C4 starts
910 ms after the previous one. I measured RMS from 180 to 560 ms after
each start, then took a Hann-windowed spectrum of the same slice. The last
column divides the power at 2–4 kHz by the power at 212–576 Hz, a band
containing the first two harmonics. These measurements characterize the
presets on this particular vowel and pitch.

| Preset | RMS in dBFS | First minus second harmonic in dB | Upper band relative to low band in dB |
| --- | ---: | ---: | ---: |
| Neutral | −21.38 | +2.8 | −17.9 |
| Curbing | −21.31 | +0.2 | −15.3 |
| Overdrive | −21.29 | −9.9 | −10.0 |
| Edge | −21.41 | −10.1 | −0.6 |

With only the model in [the score](../examples/voice/four-colours.lace)
changed to `"tract"`, the four levels spanned 0.44 dB. From Neutral to
Overdrive the second harmonic gained 9.5 dB relative to the first.
From Overdrive to Edge the upper band gained 4.4 dB relative to the
low band. These differences help separate colour from loudness when
auditioning a preset. They cannot classify a singer's technique.

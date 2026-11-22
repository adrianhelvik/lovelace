# Mix analysis report

`lovelace analyze` (engine), `lovelace-daw analyze` (DAW, no window) and the DAW's `analyze_session` command all return the same report. This page describes its JSON form, field by field. The code is `src/analysis/` in the engine crate; every measurement has a doc comment there that says how it is computed.

## How to read it

- **Every field name ends in its unit**: `_lufs`, `_lu`, `_db`, `_dbfs`, `_dbtp`, `_hz`, `_ms`, `_s`, `_pct`. A field without a unit is a count, a name, or a value from -1 to +1 (correlation).
- **`null` means no value**: silence (no loudness, no peak), a mono buffer (no stereo values), or a part that is not there.
- **Numbers are rounded to two decimals.**
- **`schema_version`** changes only when a field is renamed, removed or changes meaning. New fields do not change it.
- **Findings come first, sorted** `problem`, then `check`, then `note`. A finding's `id` is stable. The same id can appear more than once (once per duck, once per shared low band).

## Commands

```
lovelace analyze <song.lace | file.wav> [--reference ref.wav] [--profile streaming|club|mix] [--low-end-crossover <hz>] [--json]
lovelace-daw analyze <project.lvld | song.lace | --demo> [--song <name or number>] [--stems] [same options]
lovelace-daw render  <project.lvld | song.lace | --demo> -o <out.wav | out.flac> [--song ...] [--format wav16|wav24|wav32f|flac16|flac24] [--normalize <lufs>]
lovelace-daw export  <project> <out.wav | out.flac> [same options as render]
```

- `lovelace analyze` renders a `.lace` file with the engine (and reads every gain-reduction meter through `render_with_gain_reduction`), or reads a WAV at its own sample rate. It has no stems: the engine has no mixer, so a track rendered alone would lose the duck its trigger drives.
- `lovelace-daw analyze` renders through `mixdown::render_mix`, the path the app plays. `--stems` adds one stem per track.
- Tauri: `analyze_session(session, profile?, referencePath?)` returns the report with stems. `analysis_profiles()` returns the profiles.

## What a stem contains (DAW only)

A stem is one track's sound as it arrives at the master chain: its instrument, clips and insert effects, fader, pan and automation, its sends and the buses it feeds, the ducks that act on it, and the master fader. The master effects and the final soft clip are left out. With no master effects and no shared bus processing, the stems add up to the mix (a test checks this).

For a track that a duck turns down, the stem is the render of the track with its trigger tracks, less the render of the trigger tracks alone. So the stem is ducked as in the mix, without the trigger's sound. The same track rendered without its triggers is passed as the unducked version, and the duck depth is read as the ratio of the two. The subtraction is exact unless the trigger and the track share a non-linear stage, such as a compressor on a bus both feed.

Gain reduction is read during the same render: the master chain and the buses from the mix program, a track's own effects from its stem engine (or from its phrase-lane bus).

Because stems are taken before the master chain, `relative_to_mix_lu` includes whatever gain the master chain adds. In the demo song the master compressor and limiter add about 8 dB, so every stem reads 13 LU or more under the mix.

## Top level

| field | what it is |
|---|---|
| `schema_version` | 1 |
| `input` | `sample_rate_hz`, `channels`, `frames`, `duration_s` of the mix |
| `profile` | `id` and `name` of the delivery profile the checks used |
| `findings[]` | the checks, see below |
| `level` | loudness and peaks |
| `tone` | spectrum, ranges, tilt, target, resonances |
| `stereo` | correlation, width, mono fold-down, balance, low end. `null` for mono |
| `over_time` | one entry per bar (DAW, `.lace`) or per 3 s window (WAV), and per section |
| `dynamics` | crest factor per range |
| `gain_reduction[]` | every compressor, limiter, multiband compressor and clipper on the master chain, the buses and the tracks, read from the engine's meters during the render |
| `stems` | stem report, `null` without stems |
| `reference` | comparison with a reference, `null` without one |

## `findings[]`

| field | what it is |
|---|---|
| `id` | stable id, see the list below |
| `level` | `problem` (will be heard or rejected), `check` (outside what the sources advise: listen and decide), `note` (worth knowing) |
| `measured` | the values the check used, keys with units |
| `finding` | what was found, one sentence |
| `advice` | the range the sources give, and which source says what |
| `sources[]` | the sources |
| `cannot_judge` | what the check cannot judge |
| `stems[]` | the stems the finding is about: `name` and `track_id`. Empty for a finding about the whole mix |

| id | level | fires when | source of the threshold |
|---|---|---|---|
| `inter-sample-overs` | problem | any point between samples above full scale | BS.1770 true peak; EBU R 128, Spotify ceiling |
| `clipping` | problem with runs of 3, else check | any sample at or above full scale | Katz (3 in a row = an over) |
| `true-peak-ceiling` | check | true peak above the profile ceiling and at most 0 dBTP | streaming -1 (EBU R 128, Spotify; -2 if louder than -14 LUFS), club -0.3 (iZotope, lossless), mix -3 (iZotope) |
| `loudness-target` | note or check | always, with the profile's reading | Spotify/Apple/Deezer levels; Shepherd and iZotope against mastering to -14 |
| `mix-headroom` | check | mix profile, sample peak above -3 dBFS | iZotope: -3 to -6 dBFS |
| `crest-factor` | check | crest outside the profile range (streaming 8 to 15 dB, club 6 to 15, mix 8 and up) | iZotope crest factor article, Katz |
| `loudness-range` | note | always | no target exists for music (EBU Tech 3342 defines the measure) |
| `dc-offset` | check | any channel above -60 dBFS | no source; our value |
| `phase-correlation` | problem / check | whole song under -0.1 / below 0 for 3 s or more in one stretch | Robjohns: steady negative is the problem; -0.1 and 3 s are ours |
| `mono-loss` | check | mono fold-down loses more than 3.5 dB | none; unrelated channels lose 3 dB |
| `low-end-width` | check | side within 15 dB of mid below the crossover | White: bass in the centre; crossover 80 to 175 Hz from secondary sources; 15 dB is ours |
| `resonance` | note | any narrow peak 10 dB or more above the octave around it | Senior's narrow sweep; threshold is ours |
| `tonal-target` | note | no reference, and the tilt from 100 Hz to 4 kHz or a range inside that span outside the target | Pestana et al. 2013: released music falls about 5 dB per octave per hertz from 100 Hz to 4 kHz (-2 dB per octave in third octaves) |
| `reference-tone` | check | a range more than 3 dB from the loudness-matched reference | the books' reference procedure; 3 dB is ours |
| `reference-dynamics` | note | crest differs from the reference by more than 3 dB | Katz, iZotope |
| `no-build` | note | 2 or more sections, all within 1 LU | Senior, Freeman (about 1 dB up in a chorus) |
| `masking` | note | stems strong in one range at once, 50 % of the time or more, within 6 dB | heuristic; no book gives a threshold |
| `low-end-overlap` | check when they sound together 30 % of the time or more, else a note that they take turns | two bass stems each hold 30 % or more of a third octave from 40 to 125 Hz | Senior, Owsinski, White (they disagree on 60 to 80 Hz); the 30 % is ours |
| `duck-depth` | note, check above 8 dB or when it does not recover | every measured duck | Senior 2 to 3 dB natural, 6 to 8 dB pumping; White about 3 dB |
| `lead-part` | note | with stems | Izhaki's importance; the choice is artistic |
| `limiter-gain-reduction` | check | a limiter reduces 3 dB or more 5 % of the time | iZotope: 2 to 3 dB |
| `bus-compression` | check | a master or bus compressor or multiband compressor reduces more than 4 dB 5 % of the time | Senior 2 to 4 dB glue; Sound on Sound 4 to 8 dB at most |

## `level`

| field | how it is computed |
|---|---|
| `integrated_lufs` | ITU-R BS.1770-4: K-weighting, 400 ms blocks overlapping 75 %, gated at -70 LUFS and at -10 LU relative |
| `max_short_term_lufs`, `max_momentary_lufs` | loudest 3 s and 400 ms window, stepped every 100 ms |
| `loudness_range_lu` | EBU Tech 3342: 10th to 95th percentile of short-term values, gated at -70 LUFS and -20 LU |
| `true_peak_dbtp` | 4x oversampling, BS.1770-4 Annex 2 |
| `sample_peak_dbfs` | largest absolute sample |
| `peak_to_loudness_ratio_db` | true peak minus integrated |
| `rms_dbfs` | 20·log10(RMS) over every sample; a full-scale sine reads -3.01 |
| `crest_factor_db` | sample peak minus RMS; a sine reads 3.01 |
| `dc_offset_linear[]`, `dc_offset_dbfs[]` | mean sample value per channel (left, right) |
| `clipped_samples`, `clip_runs` | samples at or above full scale; runs of 3 or more per channel |
| `inter_sample_overs` | oversampled points between samples above full scale |
| `headroom_db` | 0 minus the true peak |
| `leading_silence_ms`, `trailing_silence_ms` | time before the first and after the last sample above `silence_threshold_dbfs` (-60) |
| `noise_floor_dbfs` | 5th percentile of 100 ms RMS levels between the silences, digital zero left out. In a rendered song this is the quietest passage |

## `tone`

- `third_octaves[]`: IEC 61260 bands from 20 Hz to 20 kHz (bands past the Nyquist frequency are left out). `level_dbfs` is the band's mean square (mean of both channels) in dB; `relative_db` is against the whole 20 Hz to 20 kHz power. From a Welch spectrum: Hann frames of about 0.74 s, half overlap.
- `ranges[]`: the seven ranges. Edges: sub 20-60, bass 60-250, low mids 250-500, mids 500-2000, high mids 2000-4000, presence 4000-6000, air 6000-20000 Hz. These are common engineering edges, not a book's.
- `tilt_db_per_octave`: least-squares slope of the third-octave levels from 31.5 Hz to 16 kHz. **Pink noise reads 0, white noise +3.01.** `tilt_per_hz_db_per_octave` is the same in power per hertz (pink -3.01, white 0).
- `spectral_centroid_hz`: power-weighted mean frequency.
- `target`: the profile's tonal target, a line over the third octaves. For `streaming` and `club` it is the slope of released music from Pestana, Ma, Reiss, Barbosa and Black (AES 135th Convention, 2013, paper 8960): about 5 dB per octave per hertz from 100 Hz to 4 kHz, which is -2.0 dB per octave in this report's third-octave convention, steeper above and with a steep low cut around 60 Hz. The line is fitted at the song's mean level over `span_low_hz` to `span_high_hz` (100 Hz to 4 kHz); `tilt_in_span_db_per_octave` is the song's own slope there. `ranges[].deviation_db` is the mean third-octave distance from the line; `judged` is true for a range with bands inside the span, and only those get `outside_tolerance`. The tolerance (1.5 dB per octave, 6 dB per range) is wide because styles differ by more than 10 dB at the top. The `mix` profile keeps a pink-noise line over 31.5 Hz to 16 kHz. Prefer a reference track.
- `resonances[]`: 1/24-octave bands that are local peaks and stand `resonance_threshold_db` (10) above the median of the octave around them. `frequency_hz` is refined between bins; `note` and `cents` give the nearest note (A4 = 440 Hz). A held note shows up here too.

## `stereo`

- `correlation`: Σ L·R / √(Σ L² · Σ R²) over the whole song. `correlation_min`: lowest over 600 ms windows (stepped 100 ms, windows under -60 dBFS left out). `time_below_zero_ms`, `longest_below_zero_ms`.
- `side_to_mid_db`: power of (L-R)/2 over power of (L+R)/2. -120 for identical channels.
- `ranges[]`: `correlation` and `side_to_mid_db` per range, from the cross-spectrum.
- `mono`: `stereo_integrated_lufs`, `mono_integrated_lufs` of (L+R)/2 on both channels, `mono_loss_db` (0 for identical channels, 3 for unrelated ones, `null` when the fold-down cancels).
- `balance_db`: left power over right power.
- `low_end`: `side_to_mid_db` and `correlation` from 20 Hz to `crossover_hz` (default 120, set with `--low-end-crossover`). The sources give 80 to 175 Hz.

## `over_time`, `dynamics`, `gain_reduction`

- `over_time.grid`: `bars` or `windows`; `window_s` for windows. `windows[]`: `index`, `start_s`, `end_s`, `loudness_lufs` (ungated K-weighted mean; for a 3 s window this is EBU short-term), `peak_dbfs`, `rms_dbfs`, `crest_factor_db`, `side_to_mid_db`, `correlation`.
- `over_time.sections[]`: per section of the session: `integrated_lufs` (gated, section alone), `max_short_term_lufs`, `peak_dbfs`, `crest_factor_db`, `side_to_mid_db`, `correlation`, `ranges[]`.
- `dynamics.ranges[]`: `crest_factor_db`, `peak_dbfs`, `rms_dbfs` of each range, cut out with fourth-order Butterworth filters.
- `gain_reduction[]`: `name` ("Master limiter", "Pad: compressor", "Drums bus: limiter"; a number is added when one chain has two of a kind), `stage` (`master`, `bus`, `track`), `processor` (`compressor`, `limiter`, `multiband`, `clipper`), `track_id` (for a track stage), `max_db` (the largest reduction at any sample), `mean_db` (the mean reduction over the whole song), `p95_db`, `median_active_db`, `active_pct` (time above 0.5 dB). `p95_db`, `median_active_db` and `active_pct` read the processor's mean reduction over each engine block (256 frames). A clipper cuts a few samples of a hit, so these stay near 0 while `max_db` shows the cut. A clipper's reduction is read at the sample rate, after its filter back from four times the rate. A track that plays in several sections or voice lanes has one chain each; their series are merged by taking the larger reduction of each block. A multiband compressor reports its largest band. The input is `GainReductionSeries { name, stage, processor, track_id, hop_ms, values_db, peak_values_db }`, with positive values for reduction: `values_db` holds each block's mean, `peak_values_db` each block's largest (it may be empty, and then `values_db` stands in); `lovelace::analysis::gain::from_meters` builds it from the engine's meter series.

## `stems`

- `stems[]`: `name` (the track's display name), `track_id`, `integrated_lufs`, `relative_to_mix_lu`, `ranges[]`, `spectral_centroid_hz`, `crest_factor_db`, `true_peak_dbtp`, `sample_peak_dbfs`, `side_to_mid_db`, `correlation`, `mono_loss_db`, `level_1k_4k_dbfs`.
- `band_table[]`: per range, every stem's `level_dbfs` and `share_pct` of the stems' summed power there.
- `masking[]`, with `masking_rule`: pairs strong in one range at the same moment (each 10 % or more of the stems' power there, 90 ms frames, range within 20 dB of its mean), 30 % or more of the active time and at least 1 s in total. `overlap_pct`, `median_level_difference_db` (A minus B).
- `low_end`: `bass_stems[]` (10 % or more of the stems' power from 20 to 200 Hz, picked by energy, never by name) with `share_below_200_hz_pct` and up to three `peaks[]`; `bands[]`: third octaves up to 200 Hz with each bass stem's `share_pct` and an `owner` when one stem holds 60 % or more; `overlaps[]`: every pair of bass stems that each hold 30 % or more of a band, with `together_pct`, the share of the moments either sounds in the band in which both do (90 ms frames, a stem sounds when it is within 10 dB of its own 90th-percentile level there). `overlap_rule` says the same.
- `ducking[]`: `target`, `trigger`, `method` (`against_unducked`: exact; `own_level`: from the stem's level before each hit), `onsets`, `measured`, `depth_db_median`/`_p25`/`_p75`, `time_to_deepest_ms_median`, `recovery_ms_median`/`_p25`/`_p75` (from the hit until the gain is back within 10 % of the depth), `not_recovered`, `hop_ms` (5).
- `leaders`: `loudest_1k_4k`, `loudest_overall`, and both orderings.

## `reference`

The reference is read at its own sample rate and brought to the mix's integrated loudness (`match_gain_db`). Every difference is mix minus reference: `third_octaves[]` (`mix_dbfs`, `reference_dbfs`, `difference_db`), `ranges[]` (`difference_db`, `side_to_mid_difference_db`), `tilt_difference_db_per_octave`, `loudness_range_difference_lu`, `crest_factor_difference_db`, `peak_to_loudness_ratio_difference_db`, `low_end_split[]` (each third octave's share of 20 to 200 Hz in both), and `reference_level` (the reference's own `level` block).

## Profiles

The profiles are data: `src/analysis/profiles.json`. Each has `loudness` (`target_lufs`, `min_lufs`, `max_lufs`), `true_peak.ceiling_dbtp`, an optional `sample_peak` range, `crest_factor` (`min_db`, `max_db`) and `tonal_target` (slope, tolerances, `span_low_hz`, `span_high_hz`, note, sources), each with its advice and sources. `streaming` (-14 LUFS, -1 dBTP), `club` (no standard, -12 LUFS lower bound, -0.3 dBTP), `mix` (no loudness target, peaks -3 to -6 dBFS).

## Worked example

The demo song, `lovelace-daw analyze --demo --stems --json`, cut to one or two entries per list:

```json
{
  "schema_version": 1,
  "input": {
    "sample_rate_hz": 44100,
    "channels": 2,
    "frames": 1531136,
    "duration_s": 34.72
  },
  "profile": {
    "id": "streaming",
    "name": "Streaming"
  },
  "findings": [
    {
      "id": "loudness-target",
      "level": "note",
      "measured": {
        "integrated_lufs": -13.81,
        "target_lufs": -14.0,
        "true_peak_dbtp": -1.1
      },
      "finding": "The song is -13.8 LUFS, within 1 dB of the -14.0 LUFS that most services play at.",
      "advice": "Spotify, YouTube, Amazon and Tidal play songs at about -14 LUFS, Apple Music at -16 LUFS and Deezer at -15 LUFS. A louder master is turned down, so it gains nothing. Ian Shepherd and iZotope advise against mastering to -14 LUFS as a goal: master to what suits the song and let the service adjust it.",
      "sources": [
        "Spotify for Artists: Loudness normalization",
        "iZotope: Mastering for streaming platforms",
        "Ian Shepherd, Sound on Sound: Loudness and dynamics",
        "AES TD1008 (-16 LUFS for music)"
      ],
      "cannot_judge": "Whether the song should be this loud. Loudness is a choice about the music, and a louder master is not a better one once services level it.",
      "stems": []
    },
    {
      "id": "low-end-overlap",
      "level": "note",
      "measured": {
        "center_hz": 80.0,
        "share_a_pct": 59.62,
        "share_b_pct": 40.38,
        "together_pct": 8.31
      },
      "finding": "Kick and Bass share the third octave around 80.0 Hz, but they take turns: they sound in it together only 8 % of the time.",
      "advice": "Pick which part owns which range, or let them take turns in time. The sources disagree on who owns 60 to 80 Hz: Senior gives the bass 40 to 80 Hz in smooth styles and the kick 60 to 70 Hz in groove-driven ones; Owsinski's chart puts the kick at 80 to 100 Hz and the bass at 50 to 80 Hz; White boosts the kick at 70 to 90 Hz.",
      "sources": [
        "Mike Senior, Sound on Sound: Mixing bass",
        "Bobby Owsinski: Magic frequencies",
        "Paul White, Sound on Sound: Mix tips for kick and bass"
      ],
      "cannot_judge": "Whether the tails of one part still blur the next hit of the other.",
      "stems": [
        {
          "name": "Kick",
          "track_id": 1
        },
        {
          "name": "Bass",
          "track_id": 2
        }
      ]
    }
  ],
  "level": {
    "integrated_lufs": -13.81,
    "max_short_term_lufs": -12.43,
    "max_momentary_lufs": -11.67,
    "loudness_range_lu": 4.77,
    "true_peak_dbtp": -1.1,
    "sample_peak_dbfs": -1.1,
    "peak_to_loudness_ratio_db": 12.71,
    "rms_dbfs": -15.99,
    "crest_factor_db": 14.89,
    "dc_offset_linear": [
      0.000853,
      0.00085
    ],
    "dc_offset_dbfs": [
      -61.38,
      -61.42
    ],
    "clipped_samples": 0,
    "clip_runs": 0,
    "inter_sample_overs": 0,
    "headroom_db": 1.1,
    "leading_silence_ms": 6.33,
    "trailing_silence_ms": 2071.95,
    "silence_threshold_dbfs": -60.0,
    "noise_floor_dbfs": -25.46,
    "noise_floor_window_ms": 100.0
  },
  "tone": {
    "third_octaves": [
      {
        "center_hz": 800.0,
        "low_hz": 707.95,
        "high_hz": 891.25,
        "level_dbfs": -32.25,
        "relative_db": -16.28
      },
      {
        "center_hz": 1000.0,
        "low_hz": 891.25,
        "high_hz": 1122.02,
        "level_dbfs": -31.52,
        "relative_db": -15.55
      }
    ],
    "ranges": [
      {
        "name": "sub",
        "low_hz": 20.0,
        "high_hz": 60.0,
        "level_dbfs": -22.36,
        "relative_db": -6.39
      },
      {
        "name": "bass",
        "low_hz": 60.0,
        "high_hz": 250.0,
        "level_dbfs": -19.76,
        "relative_db": -3.79
      }
    ],
    "tilt_db_per_octave": -1.75,
    "tilt_per_hz_db_per_octave": -4.76,
    "tilt_fit_low_hz": 31.5,
    "tilt_fit_high_hz": 16000.0,
    "spectral_centroid_hz": 520.59,
    "target": {
      "tilt_target_db_per_octave": -2.0,
      "tilt_tolerance_db_per_octave": 1.5,
      "range_tolerance_db": 6.0,
      "span_low_hz": 100.0,
      "span_high_hz": 4000.0,
      "tilt_in_span_db_per_octave": -2.14,
      "tilt_deviation_db_per_octave": -0.14,
      "ranges": [
        {
          "name": "sub",
          "deviation_db": -17.04,
          "judged": false,
          "outside_tolerance": false
        },
        {
          "name": "mids",
          "deviation_db": 1.23,
          "judged": true,
          "outside_tolerance": false
        }
      ],
      "note": "The slope of released music: Pestana and colleagues found commercial recordings fall about 5 dB per octave from 100 Hz to 4 kHz in power per hertz, which is about -2 dB per octave in third octaves, and fall more steeply above, with a steep low cut around 60 Hz. Only 100 Hz to 4 kHz is judged. The tolerance is wide because styles differ: electronic music and hip-hop have far more low end and a brighter top than jazz and folk, by more than 10 dB at the top. A reference track in the same style is the better guide.",
      "sources": [
        "Pestana, Ma, Reiss, Barbosa and Black: Spectral characteristics of popular commercial recordings 1950-2010 (AES 135th Convention, 2013, paper 8960)"
      ]
    },
    "resonance_threshold_db": 10.0,
    "resonances": [
      {
        "frequency_hz": 523.34,
        "height_db": 12.29,
        "note": "C5",
        "cents": 0.3
      }
    ]
  },
  "stereo": {
    "correlation": 0.88,
    "correlation_min": 0.13,
    "correlation_window_ms": 600.0,
    "correlation_hop_ms": 100.0,
    "time_below_zero_ms": 0.0,
    "longest_below_zero_ms": 0.0,
    "side_to_mid_db": -11.82,
    "ranges": [
      {
        "name": "sub",
        "low_hz": 20.0,
        "high_hz": 60.0,
        "correlation": 1.0,
        "side_to_mid_db": -69.36
      }
    ],
    "mono": {
      "stereo_integrated_lufs": -13.81,
      "mono_integrated_lufs": -14.17,
      "mono_loss_db": 0.36
    },
    "balance_db": 0.02,
    "low_end": {
      "crossover_hz": 120.0,
      "side_to_mid_db": -61.89,
      "correlation": 1.0,
      "note": "No book gives a frequency below which the low end should be mono. Secondary sources give 80, 100, 120, 125, 150 and 175 Hz."
    }
  },
  "over_time": {
    "grid": "bars",
    "window_s": null,
    "windows": [
      {
        "index": 0,
        "start_s": 0.0,
        "end_s": 1.94,
        "loudness_lufs": -20.29,
        "peak_dbfs": -5.91,
        "rms_dbfs": -22.97,
        "crest_factor_db": 17.06,
        "side_to_mid_db": -5.32,
        "correlation": 0.55
      }
    ],
    "sections": []
  },
  "dynamics": {
    "filter": "fourth-order Butterworth high pass and low pass at the range edges (24 dB per octave)",
    "ranges": [
      {
        "name": "sub",
        "low_hz": 20.0,
        "high_hz": 60.0,
        "crest_factor_db": 12.57,
        "peak_dbfs": -10.32,
        "rms_dbfs": -22.89
      }
    ]
  },
  "gain_reduction": [
    {
      "name": "Master limiter",
      "stage": "master",
      "processor": "limiter",
      "track_id": null,
      "max_db": 1.74,
      "mean_db": 0.07,
      "p95_db": 0.43,
      "median_active_db": 0.73,
      "active_pct": 4.0
    },
    {
      "name": "Arp: clipper",
      "stage": "track",
      "processor": "clipper",
      "track_id": 5,
      "max_db": 3.8,
      "mean_db": 0.0,
      "p95_db": 0.02,
      "median_active_db": null,
      "active_pct": 0.0
    },
    {
      "name": "Bass: clipper",
      "stage": "track",
      "processor": "clipper",
      "track_id": 2,
      "max_db": 6.48,
      "mean_db": 0.01,
      "p95_db": 0.01,
      "median_active_db": null,
      "active_pct": 0.0
    },
    {
      "name": "Kick: clipper",
      "stage": "track",
      "processor": "clipper",
      "track_id": 1,
      "max_db": 3.9,
      "mean_db": 0.0,
      "p95_db": 0.02,
      "median_active_db": null,
      "active_pct": 0.0
    }
  ],
  "stems": {
    "stems": [
      {
        "name": "Kick",
        "track_id": 1,
        "integrated_lufs": -24.85,
        "relative_to_mix_lu": -11.04,
        "ranges": [
          {
            "name": "sub",
            "low_hz": 20.0,
            "high_hz": 60.0,
            "level_dbfs": -30.63,
            "relative_db": -4.22
          },
          {
            "name": "bass",
            "low_hz": 60.0,
            "high_hz": 250.0,
            "level_dbfs": -28.87,
            "relative_db": -2.45
          },
          {
            "name": "low mids",
            "low_hz": 250.0,
            "high_hz": 500.0,
            "level_dbfs": -39.91,
            "relative_db": -13.49
          },
          {
            "name": "mids",
            "low_hz": 500.0,
            "high_hz": 2000.0,
            "level_dbfs": -48.18,
            "relative_db": -21.77
          },
          {
            "name": "high mids",
            "low_hz": 2000.0,
            "high_hz": 4000.0,
            "level_dbfs": -64.49,
            "relative_db": -38.07
          },
          {
            "name": "presence",
            "low_hz": 4000.0,
            "high_hz": 6000.0,
            "level_dbfs": -64.48,
            "relative_db": -38.06
          },
          {
            "name": "air",
            "low_hz": 6000.0,
            "high_hz": 20000.0,
            "level_dbfs": -55.06,
            "relative_db": -28.64
          }
        ],
        "spectral_centroid_hz": 125.74,
        "crest_factor_db": 14.08,
        "true_peak_dbtp": -12.36,
        "sample_peak_dbfs": -12.36,
        "side_to_mid_db": -120.0,
        "correlation": 1.0,
        "mono_loss_db": 0.0,
        "level_1k_4k_dbfs": -58.06
      }
    ],
    "band_table": [
      {
        "range": "sub",
        "low_hz": 20.0,
        "high_hz": 60.0,
        "stems": [
          {
            "stem": "Kick",
            "level_dbfs": -30.63,
            "share_pct": 75.9
          },
          {
            "stem": "Bass",
            "level_dbfs": -54.19,
            "share_pct": 0.33
          }
        ]
      }
    ],
    "masking_rule": "Both stems hold at least 10 % of the stems' summed power in the range at the same moment (frames of about 90 ms), while the range is within 20 dB of its mean level. Ranges more than 60 dB under the loudest range are skipped. Overlap is the share of those active moments. Pairs at 30 % or more, overlapping for at least 1 s in total, are listed. This is a heuristic: masking is heard, and no book gives a threshold.",
    "masking": [
      {
        "range": "high mids",
        "low_hz": 2000.0,
        "high_hz": 4000.0,
        "stem_a": "Pad",
        "stem_b": "Arp",
        "overlap_pct": 49.26,
        "median_level_difference_db": 1.29
      }
    ],
    "low_end": {
      "rule": "A bass stem holds at least 10 % of the stems' summed power from 20 to 200 Hz. Stems are picked by measured energy, not by name.",
      "bass_stems": [
        {
          "name": "Kick",
          "share_below_200_hz_pct": 70.19,
          "peaks": [
            {
              "frequency_hz": 53.75,
              "note": "A1",
              "cents": -39.8,
              "level_dbfs": -37.2
            },
            {
              "frequency_hz": 68.85,
              "note": "C#2",
              "cents": -11.17,
              "level_dbfs": -45.43
            },
            {
              "frequency_hz": 80.49,
              "note": "E2",
              "cents": -40.75,
              "level_dbfs": -47.01
            }
          ]
        }
      ],
      "bands": [
        {
          "center_hz": 80.0,
          "low_hz": 70.79,
          "high_hz": 89.13,
          "shares": [
            {
              "stem": "Kick",
              "share_pct": 59.62
            },
            {
              "stem": "Bass",
              "share_pct": 40.38
            }
          ],
          "owner": null
        }
      ],
      "overlap_rule": "In frames of about 90 ms, a stem sounds in the band when its power there is within 10 dB of its own typical level in that band (its 90th percentile over the song). Together is the share of the frames where either sounds in which both do.",
      "overlaps": [
        {
          "center_hz": 80.0,
          "stem_a": "Kick",
          "stem_b": "Bass",
          "together_pct": 8.31
        }
      ]
    },
    "ducking": [
      {
        "target": "Sub",
        "trigger": "Kick",
        "method": "against_unducked",
        "onsets": 56,
        "measured": 49,
        "depth_db_median": 7.2,
        "depth_db_p25": 7.15,
        "depth_db_p75": 7.29,
        "time_to_deepest_ms_median": 55.0,
        "recovery_ms_median": 275.0,
        "recovery_ms_p25": 275.0,
        "recovery_ms_p75": 280.0,
        "not_recovered": 1,
        "hop_ms": 5.0
      }
    ],
    "leaders": {
      "loudest_1k_4k": "Pad",
      "loudest_overall": "Kick",
      "by_1k_4k": [
        "Pad",
        "Lead",
        "Arp",
        "Bass",
        "Kick",
        "Hats",
        "Sub"
      ],
      "by_loudness": [
        "Kick",
        "Lead",
        "Pad",
        "Bass",
        "Arp",
        "Hats",
        "Sub"
      ]
    }
  },
  "reference": null
}
```

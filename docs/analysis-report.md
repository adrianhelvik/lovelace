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

- `lovelace analyze` renders a `.lace` file with the engine, or reads a WAV at its own sample rate. It has no stems: the engine has no mixer, so a track rendered alone would lose the duck its trigger drives.
- `lovelace-daw analyze` renders through `mixdown::render_mix`, the path the app plays. `--stems` adds one stem per track.
- Tauri: `analyze_session(session, profile?, referencePath?)` returns the report with stems. `analysis_profiles()` returns the profiles.

## What a stem contains (DAW only)

A stem is one track's sound as it arrives at the master chain: its instrument, clips and insert effects, fader, pan and automation, its sends and the buses it feeds, the ducks that act on it, and the master fader. The master effects and the final soft clip are left out. With no master effects and no shared bus processing, the stems add up to the mix (a test checks this).

For a track that a duck turns down, the stem is the render of the track with its trigger tracks, less the render of the trigger tracks alone. So the stem is ducked as in the mix, without the trigger's sound. The same track rendered without its triggers is passed as the unducked version, and the duck depth is read as the ratio of the two. The subtraction is exact unless the trigger and the track share a non-linear stage, such as a compressor on a bus both feed.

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
| `gain_reduction[]` | summaries of gain-reduction series passed in. Empty for now: the engine does not report gain reduction yet |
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
| `tonal-target` | note | no reference, and tilt or a range outside the rough target | not from the books: a pink-noise line, rough guide |
| `reference-tone` | check | a range more than 3 dB from the loudness-matched reference | the books' reference procedure; 3 dB is ours |
| `reference-dynamics` | note | crest differs from the reference by more than 3 dB | Katz, iZotope |
| `no-build` | note | 2 or more sections, all within 1 LU | Senior, Freeman (about 1 dB up in a chorus) |
| `masking` | note | stems strong in one range at once, 50 % of the time or more, within 6 dB | heuristic; no book gives a threshold |
| `low-end-overlap` | check | two bass stems each hold 30 % or more of a third octave from 40 to 125 Hz | Senior, Owsinski, White (they disagree on 60 to 80 Hz) |
| `duck-depth` | note, check above 8 dB or when it does not recover | every measured duck | Senior 2 to 3 dB natural, 6 to 8 dB pumping; White about 3 dB |
| `lead-part` | note | with stems | Izhaki's importance; the choice is artistic |
| `limiter-gain-reduction` | check | a limiter reduces 3 dB or more 5 % of the time | iZotope: 2 to 3 dB |
| `bus-compression` | check | a master or bus compressor reduces more than 4 dB 5 % of the time | Senior 2 to 4 dB glue; Sound on Sound 4 to 8 dB at most |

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
- `target`: the profile's rough tonal target (a pink-noise line at the song's mean level, tolerance 1.5 dB per octave and 6 dB per range). `ranges[].deviation_db` is the mean third-octave distance from the line. Not from the books; prefer a reference.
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
- `gain_reduction[]`: `name`, `stage` (`master`, `bus`, `track`), `processor` (`compressor`, `limiter`), `max_db`, `p95_db`, `median_active_db`, `active_pct` (time above 0.5 dB). The input is `GainReductionSeries { name, stage, processor, hop_ms, values_db }`, with positive values for reduction.

## `stems`

- `stems[]`: `name` (the track's display name), `track_id`, `integrated_lufs`, `relative_to_mix_lu`, `ranges[]`, `spectral_centroid_hz`, `crest_factor_db`, `side_to_mid_db`, `correlation`, `mono_loss_db`, `level_1k_4k_dbfs`.
- `band_table[]`: per range, every stem's `level_dbfs` and `share_pct` of the stems' summed power there.
- `masking[]`, with `masking_rule`: pairs strong in one range at the same moment (each 10 % or more of the stems' power there, 90 ms frames, range within 20 dB of its mean), 30 % or more of the active time and at least 1 s in total. `overlap_pct`, `median_level_difference_db` (A minus B).
- `low_end`: `bass_stems[]` (10 % or more of the stems' power from 20 to 200 Hz, picked by energy, never by name) with `share_below_200_hz_pct` and up to three `peaks[]`; `bands[]`: third octaves up to 200 Hz with each bass stem's `share_pct` and an `owner` when one stem holds 60 % or more.
- `ducking[]`: `target`, `trigger`, `method` (`against_unducked`: exact; `own_level`: from the stem's level before each hit), `onsets`, `measured`, `depth_db_median`/`_p25`/`_p75`, `time_to_deepest_ms_median`, `recovery_ms_median`/`_p25`/`_p75` (from the hit until the gain is back within 10 % of the depth), `not_recovered`, `hop_ms` (5).
- `leaders`: `loudest_1k_4k`, `loudest_overall`, and both orderings.

## `reference`

The reference is read at its own sample rate and brought to the mix's integrated loudness (`match_gain_db`). Every difference is mix minus reference: `third_octaves[]` (`mix_dbfs`, `reference_dbfs`, `difference_db`), `ranges[]` (`difference_db`, `side_to_mid_difference_db`), `tilt_difference_db_per_octave`, `loudness_range_difference_lu`, `crest_factor_difference_db`, `peak_to_loudness_ratio_difference_db`, `low_end_split[]` (each third octave's share of 20 to 200 Hz in both), and `reference_level` (the reference's own `level` block).

## Profiles

The profiles are data: `src/analysis/profiles.json`. Each has `loudness` (`target_lufs`, `min_lufs`, `max_lufs`), `true_peak.ceiling_dbtp`, an optional `sample_peak` range, `crest_factor` (`min_db`, `max_db`) and `tonal_target`, each with its advice and sources. `streaming` (-14 LUFS, -1 dBTP), `club` (no standard, -12 LUFS lower bound, -0.3 dBTP), `mix` (no loudness target, peaks -3 to -6 dBFS).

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
      "id": "duck-depth",
      "level": "check",
      "measured": {
        "depth_db_median": 8.14,
        "depth_db_p25": 7.7,
        "depth_db_p75": 8.73,
        "recovery_ms_median": 240.0
      },
      "finding": "Sub dips 8.1 dB after each hit of Kick, deeper than the 6 to 8 dB that gives a pumping effect. It comes back in 240.0 ms.",
      "advice": "Senior ducks the bass about 2 to 3 dB per kick hit and says more sounds odd. White gives about 3 dB for a natural duck. Senior gives 6 to 8 dB of gain reduction for a pumping effect. Set the release against the tempo.",
      "sources": [
        "Mike Senior, Sound on Sound: Mixing bass",
        "Mike Senior, Sound on Sound: Compression fashion",
        "Paul White, Sound on Sound: Mix tips for kick and bass"
      ],
      "cannot_judge": "Whether the pump grooves with the tempo, and whether the style wants it."
    },
    {
      "id": "loudness-target",
      "level": "note",
      "measured": {
        "integrated_lufs": -12.04,
        "target_lufs": -14.0,
        "true_peak_dbtp": -1.65
      },
      "finding": "The song is -12.0 LUFS, so services that play at -14.0 LUFS turn it down by 2.0 dB (Apple Music, at -16 LUFS, by 4.0 dB).",
      "advice": "Spotify, YouTube, Amazon and Tidal play songs at about -14 LUFS, Apple Music at -16 LUFS and Deezer at -15 LUFS. A louder master is turned down, so it gains nothing. Ian Shepherd and iZotope advise against mastering to -14 LUFS as a goal: master to what suits the song and let the service adjust it.",
      "sources": [
        "Spotify for Artists: Loudness normalization",
        "iZotope: Mastering for streaming platforms",
        "Ian Shepherd, Sound on Sound: Loudness and dynamics",
        "AES TD1008 (-16 LUFS for music)"
      ],
      "cannot_judge": "Whether the song should be this loud. Loudness is a choice about the music, and a louder master is not a better one once services level it."
    }
  ],
  "level": {
    "integrated_lufs": -12.04,
    "max_short_term_lufs": -10.92,
    "max_momentary_lufs": -10.28,
    "loudness_range_lu": 3.21,
    "true_peak_dbtp": -1.65,
    "sample_peak_dbfs": -2.5,
    "peak_to_loudness_ratio_db": 10.39,
    "rms_dbfs": -14.62,
    "crest_factor_db": 12.12,
    "dc_offset_linear": [
      0.000568,
      0.000557
    ],
    "dc_offset_dbfs": [
      -64.91,
      -65.08
    ],
    "clipped_samples": 0,
    "clip_runs": 0,
    "inter_sample_overs": 0,
    "headroom_db": 1.65,
    "leading_silence_ms": 5.03,
    "trailing_silence_ms": 1892.27,
    "silence_threshold_dbfs": -60.0,
    "noise_floor_dbfs": -21.92,
    "noise_floor_window_ms": 100.0
  },
  "tone": {
    "third_octaves": [
      {
        "center_hz": 800.0,
        "low_hz": 707.95,
        "high_hz": 891.25,
        "level_dbfs": -29.43,
        "relative_db": -14.82
      },
      {
        "center_hz": 1000.0,
        "low_hz": 891.25,
        "high_hz": 1122.02,
        "level_dbfs": -28.91,
        "relative_db": -14.3
      }
    ],
    "ranges": [
      {
        "name": "sub",
        "low_hz": 20.0,
        "high_hz": 60.0,
        "level_dbfs": -22.3,
        "relative_db": -7.69
      },
      {
        "name": "bass",
        "low_hz": 60.0,
        "high_hz": 250.0,
        "level_dbfs": -19.64,
        "relative_db": -5.03
      }
    ],
    "tilt_db_per_octave": -1.77,
    "tilt_per_hz_db_per_octave": -4.78,
    "tilt_fit_low_hz": 31.5,
    "tilt_fit_high_hz": 16000.0,
    "spectral_centroid_hz": 570.84,
    "target": {
      "tilt_target_db_per_octave": 0.0,
      "tilt_tolerance_db_per_octave": 1.5,
      "range_tolerance_db": 6.0,
      "tilt_deviation_db_per_octave": -1.77,
      "ranges": [
        {
          "name": "sub",
          "deviation_db": -6.68,
          "outside_tolerance": true
        }
      ],
      "note": "A rough guide, not a target from the books: the slope of pink noise (equal power in every third octave), with a wide tolerance. None of the sources gives a pink-noise target. Compare with a reference track in the same style instead when you have one."
    },
    "resonance_threshold_db": 10.0,
    "resonances": [
      {
        "frequency_hz": 415.6,
        "height_db": 13.77,
        "note": "G#4",
        "cents": 1.24
      }
    ]
  },
  "stereo": {
    "correlation": 0.82,
    "correlation_min": 0.27,
    "correlation_window_ms": 600.0,
    "correlation_hop_ms": 100.0,
    "time_below_zero_ms": 0.0,
    "longest_below_zero_ms": 0.0,
    "side_to_mid_db": -10.08,
    "ranges": [
      {
        "name": "sub",
        "low_hz": 20.0,
        "high_hz": 60.0,
        "correlation": 1.0,
        "side_to_mid_db": -58.81
      }
    ],
    "mono": {
      "stereo_integrated_lufs": -12.04,
      "mono_integrated_lufs": -12.52,
      "mono_loss_db": 0.47
    },
    "balance_db": 0.06,
    "low_end": {
      "crossover_hz": 120.0,
      "side_to_mid_db": -48.31,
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
        "loudness_lufs": -14.62,
        "peak_dbfs": -2.5,
        "rms_dbfs": -17.15,
        "crest_factor_db": 14.65,
        "side_to_mid_db": -6.75,
        "correlation": 0.65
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
        "crest_factor_db": 12.53,
        "peak_dbfs": -10.37,
        "rms_dbfs": -22.89
      }
    ]
  },
  "gain_reduction": [],
  "stems": {
    "stems": [
      {
        "name": "Kick",
        "track_id": 1,
        "integrated_lufs": -27.95,
        "relative_to_mix_lu": -15.91,
        "ranges": [
          {
            "name": "sub",
            "low_hz": 20.0,
            "high_hz": 60.0,
            "level_dbfs": -33.82,
            "relative_db": -4.28
          },
          {
            "name": "bass",
            "low_hz": 60.0,
            "high_hz": 250.0,
            "level_dbfs": -31.97,
            "relative_db": -2.42
          },
          {
            "name": "low mids",
            "low_hz": 250.0,
            "high_hz": 500.0,
            "level_dbfs": -42.92,
            "relative_db": -13.37
          },
          {
            "name": "mids",
            "low_hz": 500.0,
            "high_hz": 2000.0,
            "level_dbfs": -51.6,
            "relative_db": -22.06
          },
          {
            "name": "high mids",
            "low_hz": 2000.0,
            "high_hz": 4000.0,
            "level_dbfs": -66.1,
            "relative_db": -36.55
          },
          {
            "name": "presence",
            "low_hz": 4000.0,
            "high_hz": 6000.0,
            "level_dbfs": -65.92,
            "relative_db": -36.38
          },
          {
            "name": "air",
            "low_hz": 6000.0,
            "high_hz": 20000.0,
            "level_dbfs": -56.66,
            "relative_db": -27.12
          }
        ],
        "spectral_centroid_hz": 134.43,
        "crest_factor_db": 16.92,
        "side_to_mid_db": -120.0,
        "correlation": 1.0,
        "mono_loss_db": 0.0,
        "level_1k_4k_dbfs": -60.6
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
            "level_dbfs": -33.82,
            "share_pct": 67.91
          },
          {
            "stem": "Bass",
            "level_dbfs": -54.04,
            "share_pct": 0.65
          }
        ]
      }
    ],
    "masking_rule": "Both stems hold at least 10 % of the stems' summed power in the range at the same moment (frames of about 90 ms), while the range is within 20 dB of its mean level. Ranges more than 60 dB under the loudest range are skipped. Overlap is the share of those active moments. Pairs at 30 % or more, overlapping for at least 1 s in total, are listed. This is a heuristic: masking is heard, and no book gives a threshold.",
    "masking": [
      {
        "range": "mids",
        "low_hz": 500.0,
        "high_hz": 2000.0,
        "stem_a": "Pad",
        "stem_b": "Lead",
        "overlap_pct": 45.59,
        "median_level_difference_db": -1.93
      }
    ],
    "low_end": {
      "rule": "A bass stem holds at least 10 % of the stems' summed power from 20 to 200 Hz. Stems are picked by measured energy, not by name.",
      "bass_stems": [
        {
          "name": "Kick",
          "share_below_200_hz_pct": 56.02,
          "peaks": [
            {
              "frequency_hz": 53.76,
              "note": "A1",
              "cents": -39.48,
              "level_dbfs": -40.39
            },
            {
              "frequency_hz": 68.91,
              "note": "C#2",
              "cents": -9.66,
              "level_dbfs": -48.6
            },
            {
              "frequency_hz": 80.48,
              "note": "E2",
              "cents": -40.96,
              "level_dbfs": -50.13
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
              "share_pct": 45.88
            },
            {
              "stem": "Bass",
              "share_pct": 54.1
            },
            {
              "stem": "Sub",
              "share_pct": 0.02
            }
          ],
          "owner": null
        }
      ]
    },
    "ducking": [
      {
        "target": "Sub",
        "trigger": "Kick",
        "method": "against_unducked",
        "onsets": 56,
        "measured": 48,
        "depth_db_median": 8.14,
        "depth_db_p25": 7.7,
        "depth_db_p75": 8.73,
        "time_to_deepest_ms_median": 40.0,
        "recovery_ms_median": 240.0,
        "recovery_ms_p25": 240.0,
        "recovery_ms_p75": 245.0,
        "not_recovered": 0,
        "hop_ms": 5.0
      }
    ],
    "leaders": {
      "loudest_1k_4k": "Lead",
      "loudest_overall": "Lead",
      "by_1k_4k": [
        "Lead",
        "Pad",
        "Arp",
        "Bass",
        "Kick",
        "Hats",
        "Sub"
      ],
      "by_loudness": [
        "Lead",
        "Pad",
        "Kick",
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

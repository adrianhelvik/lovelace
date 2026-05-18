# Lovelace DAW — Sprint 374: Extract curve-evaluation helper

The curve-audibility sweep (sprints 361, 369, 371–373) layered five
nearly-identical curve-handling blocks into `apply_pattern_transform`:

1. Decode `Value::Array` of interleaved (time, value) floats →
   `Vec<(f64, f64)>`.
2. Piecewise-linear `eval_curve(time_s)` closure with edge-cases at
   either end of the breakpoint list.
3. Engine-tempo-based `beats_to_seconds` factor.

Each block was ~30 LOC. This sprint pulls all three into reusable
private methods on `VM`:

- `extract_curve_points(transform_obj, key) -> Vec<(f64, f64)>`
- `eval_curve_points(points, time_s, default) -> f64`
- `beats_to_seconds_factor(&self) -> f64`

The five transforms (transpose, volume, pan, swing, quantize) now
each have ~5 LOC of curve-prep instead of ~30. No behavioural change
— ~110 LOC removed in net.

## Verification

All 370 lovelace lib + 115 daw-backend tests still pass after the
refactor (matched what they were before sprint 374).

## Not done / follow-ups

- The five transforms still each have a tiny `let eval_curve =
  |time_s: f64| Self::eval_curve_points(&pts, time_s, X);` wrapper
  closure to capture the default value. Could be a method
  `eval_curve_points(&pts, time_s)` with no default (let the caller
  do `.unwrap_or(default)`), but the current shape reads cleanly.
- The same DRY treatment applies to the audio-output-side curve
  consumers (the `volume()` / `pan()` / `transpose()` natives all
  share the LineEnvelope-points-extraction shape). Could extract
  a helper there too, but the native side is shorter and the
  duplication is more contained.

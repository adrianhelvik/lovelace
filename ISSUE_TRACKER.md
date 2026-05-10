# Issue Tracker

| ID | Status | Priority | Complexity | Description |
|----|--------|----------|------------|-------------|
| PL-000001 | Done | CRITICAL | Medium | `stutter()` native arity is 4 but DSL calls it with 2 named args — causes runtime crash (src/vm/dispatch.rs:785, tests/audio_effects.rs:450) |
| PL-000002 | Done | CRITICAL | Medium | `wavefold()` native arity is 4 but pipeline syntax `-> wavefold(3.0)` passes 1 arg — wavefolder never processes audio (src/vm/dispatch.rs:762, tests/audio_effects.rs:284) |
| PL-000003 | Done | HIGH | Low | Delay constructor uses hardcoded 44100.0 sample rate instead of a parameter — delay time wrong at non-44.1kHz rates (src/stdlib/fx.rs:24) |
| PL-000004 | Done | HIGH | Medium | Delay `process()` updates `self.sample_rate` but never recalculates `delay_samples` — comment says "Recalculate" but code doesn't (src/stdlib/fx.rs:44-47) |
| PL-000005 | Done | HIGH | Medium | ADSR not propagated to SynthVoicePool — 3 breaks: extract_synth_metadata ignores graph nodes, codegen hardcodes adsr:None, pool.note_on ignores ADSR (src/hir/lower.rs:184, src/codegen/emit.rs:1497, src/audio/synth_voice.rs:66, src/audio/mod.rs:271) |
| PL-000006 | Done | HIGH | Medium | Reverb comb/allpass delay times hardcoded for 44100Hz — reverb character changes at other sample rates (src/stdlib/fx.rs:117-119) |
| PL-000007 | Pending | HIGH | Medium | `SetIndex` opcode is a stub — `arr[i] = val` silently does nothing (src/vm/dispatch.rs:2328-2334) |
| PL-000008 | Pending | HIGH | Medium | `SetProperty` opcode is a stub — `obj.field = val` silently does nothing (src/vm/dispatch.rs:2356-2367) |
| PL-000009 | Pending | HIGH | Medium | `SetBusEffects` opcode is a stub — bus effects never applied to signal chain (src/vm/dispatch.rs:2439-2447) |
| PL-000010 | Pending | MEDIUM | Low | Reverb allpass uses hardcoded 0.5 gain instead of a proper allpass coefficient — allpass doesn't maintain constant power (src/stdlib/fx.rs:163-164) |
| PL-000011 | Pending | MEDIUM | Low | WAV parser accesses fmt_data[14..15] without bounds check — panics on malformed WAV with fmt chunk <16 bytes (src/audio/sample.rs:111) |
| PL-000012 | Pending | MEDIUM | Low | `kick()` native extracts `drive` arg then discards it with `let _ = drive` — drive parameter has no effect (src/vm/dispatch.rs:1159-1175) |
| PL-000013 | Pending | MEDIUM | Low | Unused variable `envelope` in audio_envelopes.rs:139 — compiler warning |
| PL-000014 | Pending | MEDIUM | Low | Unused variables `variation_ratio` and `late_start` in audio_modulation.rs:87,223 — compiler warnings |
| PL-000015 | Pending | LOW | Low | 10 dead functions in audio_fft.rs (find_peaks, spectral_rolloff, amplitude_envelope, etc.) — compiler warnings (src/audio/audio_fft.rs:48-277) |
| PL-000016 | Done | MEDIUM | Medium | No native function arity flexibility — VM strictly requires exact arg count with no optional/default args, making DSL calls fragile (src/vm/dispatch.rs:2707-2712) |
| PL-000017 | Done | MEDIUM | Medium | `formant` and new effects not registered in HIR resolver or parser fx list — can't be used in `synth S = ... -> formant(0.5, 0.3)` pipeline syntax (src/hir/lower.rs:678, src/hir/resolve.rs:186) |
| PL-000018 | Pending | MEDIUM | Medium | Note `velocity:` attribute is parsed but never reaches the renderer — `C4:1(velocity: 0.25)` renders at the same amplitude as `(velocity: 1.0)` (peaks identical). Root cause: in `Pitch:Duration(attr: val)`, the `(…)` after the duration is consumed by the expression parser as a *call* on the duration (`1(velocity: 0.25)` → `Call(Int(1), …)`) instead of as a note-attribute list, so the attribute is dropped (and `[C4]:1(velocity: 0.25)` outright errors "cannot call int"). `parse_note`/`parse_chord` need to parse the duration with a precedence that doesn't absorb a trailing `(…)`. (Track-level `\|> volume(N)` works — it scales the event velocity field, which the voice does apply — so once parsing is fixed the DAW velocity strip becomes audible.) (src/parser/mod.rs:760-892, src/codegen/emit.rs:1128-1150) |

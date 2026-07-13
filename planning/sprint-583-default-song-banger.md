# Sprint 583 — The default song is a banger ("Copper Sunrise")

## Goal

A fresh DAW session (first launch or **New**) used to open a near-empty stub:
one `lead` track, three notes, one bar. This sprint replaces it with a short,
genuinely good piece of melodic house — the kind of thing that makes you go
"this DAW can *do* that?" on first launch — while staying an inviting editing
starting point rather than an intimidating wall.

## Where it lives

Both **New** and first-launch go through the same factory:

- `daw/src-tauri/src/project.rs :: default_session()` — authoritative (real app,
  via the `new_project_session` Tauri command).
- `daw/src/project.ts :: buildFallbackDefault()` — a faithful mirror used only
  outside Tauri (e.g. a dev-browser visit, where the IPC throws and the frontend
  falls back).

The two are kept structurally identical (same pitches, rhythms, effects, mix).

## Musical design

- **Title:** Copper Sunrise
- **Tempo / meter:** 124 BPM, 4/4 (classic festival-house pocket, Avicii-adjacent)
- **Key:** F minor
- **Progression:** i – VI – III – VII → **Fm – D♭ – A♭ – E♭**, one chord per bar,
  looped over 4 bars. Bright, uplifting minor loop.
- **Form (16 bars) — it arranges itself off the flat clip timeline:**
  - Bars 1–2: Pad + Arp only (soft, inviting intro)
  - Bars 3–4: Kick + Hats enter (the groove arrives)
  - Bars 5–8: Bass enters (plucky offbeat) — the build
  - Bars 9–16: Lead hook lands — the full drop (hook plays x2)

### Parts

| Track | Instrument | Role |
|-------|-----------|------|
| **Kick** | `kick(0.9)` | Four-on-the-floor, downbeat accented (vel 0.98 vs 0.85) |
| **Bass** | `saw -> lpf(420 + @velocity*600, 0.5) -> drive` | Plucky **offbeat** 8ths on the chord root — sits in the gaps of the kick so the groove pumps with no sidechain wiring |
| **Pad** | `supersaw(@pitch,7,18,0.8) -> lpf -> chorus -> reverb` | 3-note chord voicings; **volume-automation sidechain pump** (dips each downbeat once the kick is in) |
| **Lead** | `saw -> lpf(700 + @velocity*3200, 0.4) -> delay -> reverb` | 4-bar hook with real contour + syncopation; **velocity opens the filter** per note (accents ring brighter) |
| **Arp** | `saw -> hpf -> delay -> reverb` | 8th-note up-and-back run through each bar's chord tones |
| **Hats** | `hat(0.05)` | Offbeat 16ths, `swing(0.12)` for groove |

### Mix

- Per-track volumes balanced: Kick 0.95, Bass 0.9, Pad 0.5 (pumped), Lead 0.72,
  Arp 0.42, Hats 0.5. Light stereo spread via pan (Arp +0.22, Hats −0.18, Lead −0.1).
- `master_volume` 1.5 into a master glue chain: `compress(-8db, 1.8:1)` →
  `limit(ceiling: -0.5db)` so the mix stays under 0 dBFS no matter what the user
  piles on next.

## Verification (render → analyze)

Rendered the emitted `.lace` end-to-end (`lovelace --render`, 32 s / full 16 bars):

- **Peak:** 0.607 (**−4.3 dBFS**) — no clipping (0 / 2,822,400 samples)
- **RMS:** −19.1 dBFS, **crest** 14.8 dB (punchy, still dynamic)
- **Silence:** 3.0 % (dense, full arrangement)
- **Spectral balance** (energy by band): 20–120 Hz **12.1 %**, 120–500 Hz 23.9 %,
  500–2k 31.6 %, 2k–6k 19.5 %, 6k–20k **9.6 %** — real energy from sub-bass through
  air. Bass *and* highs present; the offbeat bass doesn't mask the kick.

Two composition iterations informed by these renders: (1) fixed note durations to
musically-representable values so every note/rest emits cleanly; (2) pushed
`master_volume` 1.0 → 1.5 so the mix has presence and the glue/limiter actually
work, re-checking that peak stayed below 0 dBFS.

## Tests

- New test `default_session_emits_and_renders_below_full_scale` — emits the
  default session to `.lace`, renders 6 s via the runtime, asserts non-silent and
  **peak < full scale** (no clipping). This is the contract every fresh session
  starts from.
- `dump_default_lace` — writes the emitted `.lace` to `$LACE_EMIT_OUT` for
  auditioning (no-op without the env var).
- Updated `json_is_human_readable` (BPM 120 → 124) and confirmed the existing
  `round_trip_default_session` still holds (now over the richer session).
- `cargo test -p lovelace-daw` (236 lib tests), `pnpm test` (237), `tsc --noEmit`
  all green.

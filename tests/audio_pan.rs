use lovelace::{render_to_samples, RenderConfig};

fn render_stereo_pan(position: f64) -> Vec<f32> {
    let source = format!(
        r#"
pattern riff = {{
  A4:4
}}

synth tone = saw(440hz)
  -> lpf(3200hz, 0.10)

track lead {{
  tone plays riff
}}

section test {{
  lead |> pan({})
}}

song pan_song {{
  ctx tempo = 120
  test
}}

play(pan_song)
"#,
        position
    );

    let config = RenderConfig {
        sample_rate: 44100.0,
        duration_seconds: 1.2,
        channels: 2,
        rng_seed: Some(12345),
    };

    render_to_samples(&source, &config).expect("stereo pan render should succeed")
}

fn stereo_rms(samples: &[f32]) -> (f64, f64) {
    let mut sum_l = 0.0;
    let mut sum_r = 0.0;
    let mut frames = 0usize;

    for frame in samples.chunks_exact(2) {
        sum_l += (frame[0] as f64).powi(2);
        sum_r += (frame[1] as f64).powi(2);
        frames += 1;
    }

    if frames == 0 {
        return (0.0, 0.0);
    }

    (
        (sum_l / frames as f64).sqrt(),
        (sum_r / frames as f64).sqrt(),
    )
}

#[test]
fn test_track_pan_transform_routes_signal_left_and_right() {
    let left = render_stereo_pan(-1.0);
    let right = render_stereo_pan(1.0);

    let (left_l, left_r) = stereo_rms(&left);
    let (right_l, right_r) = stereo_rms(&right);

    assert!(left_l > left_r * 2.0, "hard-left pan should bias left channel");
    assert!(right_r > right_l * 2.0, "hard-right pan should bias right channel");
}

/// Sprint 591: a per-note `(pan: …)` attribute must move the stereo image —
/// the expression-lane demo ("draw a pan ramp, hear the line sweep L→R") is
/// only real if the engine renders it, not just the preview.
///
/// This drives the FULL pipeline (parse → HIR → VM → schedule_note_full →
/// engine) with a two-note run: the first note hard-left, the second hard-right.
/// The first half of the render must bias the left channel and the second half
/// the right — i.e. channel energy migrates across time, an audible sweep.
///
/// As of sprint 592 per-note pan is a genuine *per-voice* property applied at
/// the stereo voice sum (`SynthVoicePool` sums voices into an L/R pair with a
/// constant-power pan slot set at note_on), for direct-to-master synth tracks.
/// The sprint-591 `set_track_pan`-at-note-on shim it replaced collapsed
/// simultaneous divergent pans to the last note's pan; that no longer happens
/// (see `test_simultaneous_divergent_pans_do_not_collapse`). The shim survives
/// only for bus-routed synths (mono bus feed can't carry the width) and drums.
#[test]
fn test_per_note_pan_sweeps_left_to_right() {
    let source = r#"
pattern riff = {
  A4:2(pan: -1) >> A4:2(pan: 1)
}

synth tone = saw(440hz)
  -> lpf(3200hz, 0.10)

track lead {
  tone plays riff
}

section test {
  lead
}

song pan_song {
  ctx tempo = 120
  test
}

play(pan_song)
"#;

    let config = RenderConfig {
        sample_rate: 44100.0,
        duration_seconds: 2.2,
        channels: 2,
        rng_seed: Some(12345),
    };
    let samples = render_to_samples(source, &config).expect("per-note pan render should succeed");

    // Split into first note (0..1s, panned left) and second note (1..2s, right).
    // Use the middle of each note to avoid the note-on transient / release tail.
    let frame = |secs: f64| (secs * 44100.0) as usize * 2;
    let first = &samples[frame(0.2)..frame(0.8)];
    let second = &samples[frame(1.2)..frame(1.8)];

    let (first_l, first_r) = stereo_rms(first);
    let (second_l, second_r) = stereo_rms(second);

    assert!(
        first_l > first_r * 2.0,
        "first note (pan -1) should bias LEFT: l={first_l}, r={first_r}"
    );
    assert!(
        second_r > second_l * 2.0,
        "second note (pan +1) should bias RIGHT: l={second_l}, r={second_r}"
    );
    // The image must actually MOVE — left dominance in note 1, right in note 2.
    assert!(
        first_l > second_l && second_r > first_r,
        "energy should migrate L→R across the two notes"
    );
}

/// Two notes sounding *simultaneously* at opposite hard pans must each land on
/// their own side — the exact case the sprint-591 track-pan shim collapsed.
/// A chord of two notes, one `(pan: -1)` and one `(pan: 1)`, rendered through a
/// direct-to-master synth track: the left channel must be dominated by one note
/// and the right by the other, and the two channels must be decorrelated (a
/// genuinely wide image, not a centred duplicate).
#[test]
fn test_simultaneous_divergent_pans_do_not_collapse() {
    // Two direct-to-master synth tracks sharing the same synth, each sounding a
    // whole note at the SAME instant but at opposite hard pans. Before sprint
    // 592 the per-note pan was a track-pan mutation at note-on; two note-ons in
    // the same block fought over the one track-pan and the image collapsed.
    // Now pan rides each voice, so both sides stay populated and decorrelated.
    let program = r#"
pattern low  = { C4:1(pan: -1) }
pattern high = { C6:1(pan: 1) }

synth tone = saw(440hz)

track left  { tone plays low }
track right { tone plays high }

section test { left right }

song pan_song {
  ctx tempo = 120
  test
}

play(pan_song)
"#;

    let config = RenderConfig {
        sample_rate: 44100.0,
        duration_seconds: 1.0,
        channels: 2,
        rng_seed: Some(12345),
    };
    let samples = render_to_samples(program, &config)
        .expect("divergent-pan render should succeed");

    // Middle of the (simultaneous) notes, avoiding onset / release.
    let frame = |secs: f64| (secs * 44100.0) as usize * 2;
    let mid = &samples[frame(0.2)..frame(0.7)];
    let (l, r) = stereo_rms(mid);
    assert!(l > 0.01 && r > 0.01, "both sides must be audible: l={l}, r={r}");

    // Decorrelation: the low note biases one side, the high note the other, so
    // the interleaved L and R streams are far from identical.
    let mut dot = 0.0f64;
    let mut ll = 0.0f64;
    let mut rr = 0.0f64;
    for f in mid.chunks_exact(2) {
        dot += (f[0] * f[1]) as f64;
        ll += (f[0] * f[0]) as f64;
        rr += (f[1] * f[1]) as f64;
    }
    let corr = dot / (ll.sqrt() * rr.sqrt()).max(1e-9);
    assert!(
        corr.abs() < 0.6,
        "simultaneous divergent-pan notes must be decorrelated, corr={corr}"
    );
}

/// Side/mid ratio in dB over a stereo (interleaved) buffer window.
fn side_mid_db(samples: &[f32]) -> f64 {
    let mut side = 0.0f64;
    let mut mid = 0.0f64;
    for f in samples.chunks_exact(2) {
        let (l, r) = (f[0] as f64, f[1] as f64);
        side += (l - r) * (l - r);
        mid += (l + r) * (l + r);
    }
    10.0 * (side / mid.max(1e-12)).log10()
}

/// A supersaw pad, rendered either straight to master or routed through a bus.
/// Sprint 593: the bus route must preserve the pool's native-stereo width
/// (dual-inject) instead of collapsing it to mono as the pre-593 mono bus split
/// did.
fn render_supersaw(bus_routed: bool) -> Vec<f32> {
    let bus = if bus_routed {
        "\nbus pad_bus {\n  inputs: [padtrk]\n}\n"
    } else {
        ""
    };
    let source = format!(
        r#"
pattern p = {{
  C4:1
}}

synth pad = supersaw(@pitch, 7, 20, 0.9)

track padtrk {{
  pad plays p
}}

section s {{
  padtrk:2bars
}}

song sng {{
  ctx tempo = 120
  s
}}
{bus}
play(sng)
"#
    );
    let config = RenderConfig {
        sample_rate: 44100.0,
        duration_seconds: 1.2,
        channels: 2,
        rng_seed: Some(12345),
    };
    render_to_samples(&source, &config).expect("supersaw render should succeed")
}

#[test]
fn bus_routed_supersaw_keeps_its_width() {
    // The last chamber of the width hole (sprint 593): a bare spread supersaw
    // measured −6.47 dB side/mid direct to master but −∞ dB (fully mono) once
    // bus-routed, because the graph is mono-per-node and the bus split fed the
    // pool's mono downmix into both L and R. The dual-inject fix must land the
    // bus route within 1 dB of the direct measurement.
    let direct = render_supersaw(false);
    let bussed = render_supersaw(true);

    // Skip the note-on transient; measure the sustain.
    let win = |s: &[f32]| {
        let frame = |t: f64| (t * 44100.0) as usize * 2;
        s[frame(0.2)..frame(1.0)].to_vec()
    };
    let sm_direct = side_mid_db(&win(&direct));
    let sm_bussed = side_mid_db(&win(&bussed));

    assert!(
        sm_direct > -12.0,
        "direct supersaw should be wide: side/mid {sm_direct:.2} dB"
    );
    assert!(
        (sm_bussed - sm_direct).abs() < 1.0,
        "bus-routed supersaw width must match direct within 1 dB: \
         direct={sm_direct:.2} dB, bussed={sm_bussed:.2} dB"
    );
}

#[test]
fn centred_bus_routed_synth_is_level_compatible() {
    // A centred (mono) voice-pool track routed to a bus must render at the same
    // level and stay centred (L ≈ R) — the dual-inject mid/side sum has side = 0
    // for centred voices, so out = mid·cp·vol, byte-compatible with the pre-593
    // mono bus split (only genuinely-wide sources gain side energy).
    let render = |bus_routed: bool| -> Vec<f32> {
        let bus = if bus_routed {
            "\nbus b {\n  inputs: [t]\n}\n"
        } else {
            ""
        };
        let source = format!(
            r#"
pattern p = {{
  A4:1
}}

synth tone = saw(440hz) -> lpf(3200hz, 0.10)

track t {{
  tone plays p
}}

section s {{
  t:2bars
}}

song sng {{
  ctx tempo = 120
  s
}}
{bus}
play(sng)
"#
        );
        let config = RenderConfig {
            sample_rate: 44100.0,
            duration_seconds: 1.2,
            channels: 2,
            rng_seed: Some(12345),
        };
        render_to_samples(&source, &config).expect("render should succeed")
    };

    let direct = render(false);
    let bussed = render(true);
    let frame = |t: f64| (t * 44100.0) as usize * 2;
    let win = |s: &[f32]| s[frame(0.2)..frame(1.0)].to_vec();

    let (dl, dr) = stereo_rms(&win(&direct));
    let (bl, br) = stereo_rms(&win(&bussed));

    // Bus route stays centred.
    assert!(
        (bl / br.max(1e-9) - 1.0).abs() < 0.05,
        "centred bus-routed synth must stay centred: L={bl}, R={br}"
    );
    // And at the same level as the direct render (no −3 dB / +3 dB drift).
    let direct_mono = (dl + dr) / 2.0;
    let bussed_mono = (bl + br) / 2.0;
    let db = 20.0 * (bussed_mono / direct_mono.max(1e-9)).log10();
    assert!(
        db.abs() < 0.1,
        "bus-routed centred synth must match direct level within 0.1 dB, got {db:.3} dB"
    );
}

#[test]
fn duck_scales_both_sides_without_shifting_the_image() {
    // Sprint 593 task 2: a wide pad on a bus, ducked by a kick, must pump in
    // LEVEL while its stereo IMAGE (side/mid) stays put — the duck is a shared
    // per-frame gain applied identically to L (Ducker) and R (DuckerSlave), and
    // the dual-inject feeds both bus channels, so ducking can't collapse width.
    let render = |duck: bool| -> Vec<f32> {
        let duck_block = if duck {
            "\nduck {\n  trigger: kick_bus\n  target: pad_bus\n  amount: -8.0db\n  attack: 4.0ms\n  release: 190.0ms\n}\n"
        } else {
            ""
        };
        let source = format!(
            r#"
pattern pad_p = {{
  C4:1
}}

pattern kick_p = {{
  C1:4 >> C1:4 >> C1:4 >> C1:4
}}

synth pad = supersaw(@pitch, 7, 20, 0.9)
synth k = kick(0.9)

track padtrk {{
  pad plays pad_p
}}

track kicktrk {{
  k plays kick_p
}}

section s {{
  padtrk:2bars + kicktrk:2bars
}}

song sng {{
  ctx tempo = 120
  s
}}

bus kick_bus {{
  inputs: [kicktrk]
}}

bus pad_bus {{
  inputs: [padtrk]
}}
{duck_block}
play(sng)
"#
        );
        let config = RenderConfig {
            sample_rate: 44100.0,
            duration_seconds: 1.2,
            channels: 2,
            rng_seed: Some(12345),
        };
        render_to_samples(&source, &config).expect("duck render should succeed")
    };

    let ducked = render(true);
    let dry = render(false);

    // A window inside the duck's release tail after the kick onset at beat 1
    // (t = 0.5 s at 120 BPM). Placed ~80-160 ms in so the mono kick transient
    // has decayed (it would otherwise dominate the width reading) while the pad
    // is still audibly ducked (190 ms release).
    let frame = |t: f64| (t * 44100.0) as usize * 2;
    let w = |s: &[f32]| s[frame(0.58)..frame(0.66)].to_vec();
    let ducked_w = w(&ducked);
    let dry_w = w(&dry);

    // Level pumps: the ducked window is quieter than the un-ducked one.
    let (dl, dr) = stereo_rms(&ducked_w);
    let (yl, yr) = stereo_rms(&dry_w);
    let ducked_level = (dl * dl + dr * dr).sqrt();
    let dry_level = (yl * yl + yr * yr).sqrt();
    assert!(
        ducked_level < dry_level * 0.9,
        "duck must pump the level: ducked={ducked_level:.5}, dry={dry_level:.5}"
    );

    // Image unchanged: side/mid within 1 dB between ducked and dry.
    let sm_ducked = side_mid_db(&ducked_w);
    let sm_dry = side_mid_db(&dry_w);
    assert!(
        sm_ducked > -12.0,
        "pad must stay wide through the bus while ducked: side/mid {sm_ducked:.2} dB"
    );
    assert!(
        (sm_ducked - sm_dry).abs() < 1.0,
        "ducking must not shift the image: ducked={sm_ducked:.2} dB, dry={sm_dry:.2} dB"
    );
}

#[test]
fn test_default_track_pan_is_centered() {
    let source = r#"
pattern riff = {
  A4:4
}

synth tone = saw(440hz)

track lead {
  tone plays riff
}

section test {
  lead
}

song pan_song {
  ctx tempo = 120
  test
}

play(pan_song)
"#;

    let config = RenderConfig {
        sample_rate: 44100.0,
        duration_seconds: 1.2,
        channels: 2,
        rng_seed: Some(12345),
    };
    let samples = render_to_samples(source, &config).expect("center pan render should succeed");
    let (l, r) = stereo_rms(&samples);
    let ratio = if r > 0.0 { l / r } else { 0.0 };

    assert!(ratio > 0.9 && ratio < 1.1, "default pan should be centered");
}

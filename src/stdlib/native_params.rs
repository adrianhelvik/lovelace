//! Parameter names for native functions.
//!
//! Natives take their arguments positionally — `lpf_mod(base, mod_signal,
//! mod_depth, res)` reads `args[0..4]` in that order. Nothing recorded what
//! those slots were *called*, so a named argument had nowhere to map to and
//! codegen pushed it by written order with the name discarded. That made
//!
//! ```text
//! lpf_mod(340, res: 0.7, mod_depth: 2500)
//! lpf_mod(340, mod_depth: 2500, res: 0.7)
//! ```
//!
//! mean different things: the first puts `0.7` in the depth slot and stops the
//! filter moving. Same arguments, different spelling, silently swapped.
//!
//! This table is the missing half. A native listed here has its named arguments
//! mapped to the right slots at compile time, and a name that isn't in its
//! signature is a compile error instead of a silent misplacement.
//!
//! # Adding a native
//!
//! The order here must match the order the implementation reads `args`. Get it
//! wrong and songs render differently with no diagnostic — the exact failure
//! this table exists to end. Read the native in `src/vm/dispatch.rs` before
//! adding it, and prefer the name users already write at call sites.
//!
//! A native absent from this table keeps the old positional behaviour rather
//! than erroring: the alternative is breaking every call site of every native
//! not yet audited. `named_args_on_undeclared_native_are_positional` pins that
//! this fallback stays deliberate rather than becoming a silent gap again.

/// One slot's accepted names. The first is canonical (shown in diagnostics);
/// the rest are aliases the implementations already honour in their object
/// forms, or that call sites have long written.
pub type Slot = &'static [&'static str];

/// A native's slots, in the order the implementation reads `args`.
pub type Signature = &'static [Slot];

/// Ordered parameter slots for a native, or `None` if it hasn't been declared.
pub fn params_for(native: &str) -> Option<Signature> {
    Some(match native {
        // Modulated filters — the family the bug was found in. `mod_signal` is
        // the slot a synth config block's `mod = …` binding fills.
        "lpf_mod" => &[&["freq"], &["mod_signal"], &["mod_depth", "depth"], &["res"]],
        "hpf_mod" => &[&["freq"], &["mod_signal"], &["mod_depth", "depth"], &["res"]],
        "bpf_mod" => &[&["freq"], &["mod_signal"], &["mod_depth", "depth"], &["q"]],
        "drive_mod" => &[&["amount"], &["mod_signal"], &["mod_depth", "depth"]],
        "delay_mod" => &[
            &["time"],
            &["mod_signal"],
            &["mod_depth", "depth"],
            &["feedback"],
            &["mix"],
        ],

        // A pad of a drum kit.
        "pad" => &[&["name"], &["sound"], &["level"], &["pan"], &["note"]],

        // Filters.
        "lpf" => &[&["freq"], &["res"], &["keytrack", "key_tracking"], &["root", "root_note"], &["slope"]],
        "lpf_vel" => &[
            &["freq"], &["depth", "vel_depth"], &["res"],
            &["keytrack", "key_tracking"], &["root", "root_note"],
        ],
        "lpf_env" => &[
            &["freq"], &["depth", "env_depth"], &["res"],
            &["keytrack", "key_tracking"], &["root", "root_note"],
        ],
        "hpf" => &[&["freq"], &["res"], &["keytrack", "key_tracking"], &["root", "root_note"], &["slope"]],
        "bpf" => &[&["freq"], &["q"], &["keytrack", "key_tracking"], &["root", "root_note"]],
        "ladder" => &[
            &["freq"], &["res", "resonance"], &["drive"], &["mod_depth", "depth"],
            &["keytrack", "key_tracking"], &["root", "root_note"],
        ],
        "eq_peak" => &[&["freq"], &["gain_db"], &["q"]],

        // Oscillators.
        "saw" | "sine" | "square" | "triangle" => &[&["freq", "frequency", "pitch"]],
        "noise" => &[&["color", "type", "mode"]],
        "pluck" => &[
            &["freq", "frequency", "pitch"],
            &["decay", "feedback"],
            &["damping", "damp", "tone"],
            &["excite", "pluck", "noise"],
        ],

        // Envelopes. Every call site in the corpus writes the short names, so
        // those are canonical here and the long forms are the aliases.
        "adsr" => &[&["a", "attack"], &["d", "decay"], &["s", "sustain"], &["r", "release"]],
        "ar" => &[&["a", "attack"], &["r", "release"]],

        // Modulators. `lfo(shape: …, rate: …)` reads naturally and was inverted.
        "lfo" => &[&["rate", "speed", "freq"], &["shape", "mode", "wave"]],
        "blend" => &[&["wave"], &["semitones"], &["cents"], &["mix"], &["sub"], &["noise"]],
        "modulate" => &[&["rate"], &["shape"], &["pitch"], &["cutoff"], &["level"], &["retrigger"]],
        "voices" => &[&["mode"], &["glide"], &["legato_glide"], &["unison"], &["detune"], &["spread"], &["drift"]],

        // Dynamics. `compress` slots are (threshold, ratio) while every call
        // site writes `ratio:` first — which only rendered correctly because of
        // a sign heuristic in `parse_compress_params`. Naming the slots makes
        // the written order authoritative and the heuristic redundant.
        "compress" | "compressor" => &[
            &["threshold", "thresh"],
            &["ratio"],
            &["attack"],
            &["release"],
            &["makeup", "gain"],
            &["knee"],
            &["detector", "mode"],
            &["window", "rms_window"],
            &["detector_hpf", "sidechain_hpf"],
            &["mix", "wet"],
            &["auto_makeup", "auto"],
        ],
        "limit" => &[&["ceiling", "threshold"], &["release"]],
        // The sources of a modulator on an effect value, see
        // `crate::vm::modulators`.
        "mod_lfo" => &[&["rate"], &["shape", "wave"], &["phase"], &["free"]],
        "mod_random" => &[&["rate"], &["smooth"], &["seed"]],
        "mod_steps" => &[&["rate"], &["values"]],
        "mod_follow" => &[&["track", "bus"], &["attack"], &["release"]],
        "multiband" => &[
            &["crossovers", "crossover", "split"],
            &["threshold", "thresh"],
            &["ratio"],
            &["attack"],
            &["release"],
            &["makeup", "gain"],
            &["knee"],
        ],
        "clip" => &[&["ceiling", "threshold"], &["softness", "soft"]],
        // The bands of the equalizer, from low to high, as in
        // `crate::stdlib::equalizer::BANDS`.
        "equalizer" => &[
            &["low_cut"],
            &["low_shelf"],
            &["bell1"],
            &["bell2"],
            &["bell3"],
            &["high_shelf"],
            &["high_cut"],
        ],

        // Stereo tools.
        "width" => &[&["amount", "width"]],
        "mono_below" => &[&["freq", "crossover", "cutoff"]],
        "mid" | "side" => &[&["chain", "effects"]],
        "gate" => &[
            &["threshold", "thresh"],
            &["attack"],
            &["release"],
            &["range", "floor"],
            &["mix", "wet"],
        ],
        "transient" => &[&["attack", "punch"], &["sustain", "body"], &["mix", "wet"]],
        "deess" => &[
            &["cutoff", "freq", "tone"],
            &["threshold", "thresh", "sensitivity"],
            &["ratio"],
            &["attack"],
            &["release"],
            &["mix", "wet"],
        ],

        // Time and space. `reverb`'s slot 1 is damping, not mix — 25 call sites
        // wrote `reverb(size: …, mix: …)` and silently set damping instead.
        "reverb" => &[
            &["size", "room"],
            &["damping", "damp"],
            &["mix", "wet"],
            &["diffusion", "diff"],
            &["predelay", "pre_delay", "pre"],
        ],
        "delay" => &[&["time"], &["feedback"], &["mix", "wet"]],
        "comb" => &[
            &["time", "delay"],
            &["feedback", "fb"],
            &["damping", "damp"],
            &["mix", "wet"],
        ],
        "chorus" => &[&["rate"], &["depth"], &["mix", "wet"]],
        "flanger" => &[&["rate"], &["depth"], &["feedback"]],
        "doubler" => &[
            &["time", "delay"],
            &["depth", "detune"],
            &["rate", "speed"],
            &["mix", "wet"],
        ],
        "tremolo" => &[
            &["rate", "speed", "freq"],
            &["depth", "amount"],
            &["mix", "wet"],
            &["shape", "mode", "wave"],
        ],
        "vibrato" => &[
            &["rate", "speed", "freq"],
            &["depth", "detune"],
            &["mix", "wet"],
        ],

        // Saturation and destruction.
        "drive" => &[&["amount", "gain"], &["mix", "wet"]],
        "saturate" => &[&["amount", "saturation"], &["mode"], &["mix", "wet"]],
        "bitcrush" => &[&["bits"], &["rate", "rate_reduction"], &["mix", "wet"]],
        "wavefold" => &[
            &["amount", "fold"],
            &["symmetry", "bias", "asymmetry"],
            &["mix", "wet"],
            &["oversample", "os", "quality"],
        ],
        "tilt" => &[&["amount", "tilt", "db"], &["pivot", "freq", "cutoff"], &["mix", "wet"]],

        "speak" | "sing" | "voice_plan" => &[
            &["phrase", "ipa"], &["voice"], &["rate"], &["bend"], &["gain"], &["sung"],
            &["tempo"], &["meter"], &["text"],
        ],

        // Vocal editing. The sample comes first and every other slot is named.
        "vocal" => &[
            &["sample"],
            &["key"],
            &["tune"],
            &["glide"],
            &["vibrato"],
            &["drift"],
            &["harmony"],
            &["transpose"],
            &["bend"],
            &["formant"],
            &["gender"],
            &["breath"],
            &["tension"],
            &["notes"],
        ],

        // A clip that follows the song's tempo.
        "warp" => &[&["sample"], &["tempo"], &["markers"], &["mode"]],

        // Pattern transforms.
        "volume" => &[&["level"]],
        "pan" => &[&["position"]],

        // NOT declared, deliberately:
        //
        // `eq` — the four slots (low_freq, low_gain, high_freq, high_gain) are
        // not the vocabulary call sites use (`presence:`, `low_cut:`,
        // `low_shelf:`, `boost:`), and slot 1 has a special case that
        // reinterprets slot 0 as a low-cut. Naming the slots would need a design
        // decision about what `eq` should accept, not just a table row.
        //
        // `formant` — slot 0 takes either a vowel string or a 0..1 morph, and
        // every call site writes `vowel:`. Needs the same call.
        _ => return None,
    })
}

/// Where a written argument name lands, if anywhere.
fn slot_of(signature: Signature, name: &str) -> Option<usize> {
    signature.iter().position(|slot| slot.contains(&name))
}

/// Canonical names, for diagnostics.
fn canonical(signature: Signature) -> Vec<&'static str> {
    signature.iter().map(|slot| slot[0]).collect()
}

/// Reorder `args` into signature order for `native`.
///
/// Positional arguments keep their slots; named arguments move to the slot
/// their name occupies in the signature. Returns `Err` with the offending name
/// when a name isn't in the signature, or when a named argument targets a slot
/// a positional argument already filled.
///
/// `None` means the native has no declared signature and the caller should keep
/// the arguments as written.
pub fn reorder<T>(
    native: &str,
    args: Vec<(Option<String>, T)>,
) -> Option<Result<Vec<Option<T>>, NamedArgError>> {
    let params = params_for(native)?;
    if args.iter().all(|(name, _)| name.is_none()) {
        // Nothing named — the written order already is the slot order.
        return Some(Ok(args.into_iter().map(|(_, v)| Some(v)).collect()));
    }

    let mut slots: Vec<Option<T>> = (0..params.len()).map(|_| None).collect();
    let mut next_positional = 0usize;

    for (name, value) in args {
        let slot = match &name {
            Some(name) => match slot_of(params, name) {
                Some(idx) => idx,
                None => {
                    return Some(Err(NamedArgError::Unknown {
                        native: native.to_string(),
                        name: name.clone(),
                        expected: canonical(params),
                    }))
                }
            },
            None => {
                let idx = next_positional;
                next_positional += 1;
                if idx >= params.len() {
                    return Some(Err(NamedArgError::TooMany {
                        native: native.to_string(),
                        max: params.len(),
                    }));
                }
                idx
            }
        };
        if slots[slot].is_some() {
            return Some(Err(NamedArgError::Duplicate {
                native: native.to_string(),
                name: params[slot][0],
            }));
        }
        slots[slot] = Some(value);
    }

    // Drop trailing empties so a call keeps its original arity where it can —
    // natives distinguish "absent" from "None" via their min/max arity.
    while matches!(slots.last(), Some(None)) {
        slots.pop();
    }
    Some(Ok(slots))
}

/// Why a named argument could not be placed.
#[derive(Debug, Clone)]
pub enum NamedArgError {
    Unknown {
        native: String,
        name: String,
        expected: Vec<&'static str>,
    },
    Duplicate {
        native: String,
        name: &'static str,
    },
    TooMany {
        native: String,
        max: usize,
    },
}

impl std::fmt::Display for NamedArgError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            NamedArgError::Unknown { native, name, expected } => write!(
                f,
                "`{native}` has no parameter `{name}` — expected one of: {}",
                expected.join(", ")
            ),
            NamedArgError::Duplicate { native, name } => {
                write!(f, "`{native}` got two values for `{name}`")
            }
            NamedArgError::TooMany { native, max } => {
                write!(f, "`{native}` takes at most {max} arguments")
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn named(pairs: &[(Option<&str>, i32)]) -> Vec<(Option<String>, i32)> {
        pairs
            .iter()
            .map(|(n, v)| (n.map(|s| s.to_string()), *v))
            .collect()
    }

    #[test]
    fn named_arguments_land_in_signature_order_not_written_order() {
        // The bug in one assertion: these two spellings must agree.
        let res_first = reorder("lpf_mod", named(&[(None, 340), (Some("res"), 7), (Some("mod_depth"), 2500)]));
        let depth_first = reorder("lpf_mod", named(&[(None, 340), (Some("mod_depth"), 2500), (Some("res"), 7)]));

        let a = res_first.unwrap().unwrap();
        let b = depth_first.unwrap().unwrap();
        assert_eq!(a, b, "argument order must not change meaning");
        // freq, mod_signal(absent), mod_depth, res
        assert_eq!(a, vec![Some(340), None, Some(2500), Some(7)]);
    }

    #[test]
    fn a_misspelled_parameter_is_an_error_not_a_silent_slot() {
        let err = reorder("lpf_mod", named(&[(None, 340), (Some("resonance"), 7)]))
            .unwrap()
            .unwrap_err();
        let msg = err.to_string();
        assert!(msg.contains("no parameter `resonance`"), "{msg}");
        assert!(msg.contains("res"), "must list the real names: {msg}");
    }

    #[test]
    fn the_same_slot_cannot_be_filled_twice() {
        let err = reorder("lpf_mod", named(&[(None, 340), (Some("freq"), 900)]))
            .unwrap()
            .unwrap_err();
        assert!(err.to_string().contains("two values for `freq`"));
    }

    #[test]
    fn all_positional_is_untouched() {
        let got = reorder("lpf_mod", named(&[(None, 1), (None, 2), (None, 3), (None, 4)]))
            .unwrap()
            .unwrap();
        assert_eq!(got, vec![Some(1), Some(2), Some(3), Some(4)]);
    }

    #[test]
    fn named_args_on_undeclared_native_are_positional() {
        // Deliberate: a native that hasn't been audited keeps today's behaviour
        // rather than breaking every call site. When it gains a signature, its
        // named arguments start mapping — and this test should gain a new name.
        assert!(reorder("some_unaudited_native", named(&[(Some("x"), 1)])).is_none());
    }
}

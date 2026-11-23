//! The short forms the tools return: the song summary, the song without its
//! notes, the analysis digest, the effect catalogue and the profiles.

use serde_json::{json, Map, Value};

use crate::session::{EffectSpec, Session};

/// The effect catalogue of the app, from `daw/src/effectCatalog.json`. A
/// frontend test keeps that file equal to `EFFECT_CATALOG` in `effects.ts`.
pub fn catalogue() -> Vec<Value> {
    serde_json::from_str(include_str!("../../../src/effectCatalog.json")).expect("effectCatalog.json is valid")
}

/// A number rounded to `places` decimals.
fn round(x: f64, places: i32) -> f64 {
    let f = 10f64.powi(places);
    (x * f).round() / f
}

/// A linear gain in dB, rounded to a tenth. `None` for silence.
fn db(gain: f64) -> Option<f64> {
    (gain > 0.0).then(|| round(20.0 * gain.log10(), 1))
}

/// One effect in a line: its kind, whether it is on, and its settings by
/// name in the order of `params`.
fn effect(fx: &EffectSpec, catalogue: &[Value]) -> Value {
    let def = catalogue.iter().find(|d| d["kind"] == fx.kind.as_str());
    let settings: Vec<String> = fx
        .params
        .iter()
        .enumerate()
        .map(|(i, v)| {
            let spec = def.and_then(|d| d["params"].get(i));
            let name = spec.and_then(|s| s["name"].as_str()).map_or(format!("#{i}"), str::to_string);
            let unit = spec.and_then(|s| s["unit"].as_str()).map_or(String::new(), |u| format!(" {u}"));
            let choice = spec
                .and_then(|s| s["choices"].as_array())
                .and_then(|c| c.iter().find(|c| c["value"].as_f64() == Some(*v)))
                .and_then(|c| c["label"].as_str())
                .map_or(String::new(), |l| format!(" ({l})"));
            let curve = if fx.param_automation.get(&i).is_some_and(|p| p.len() >= 2) { ", automated" } else { "" };
            format!("{name} {}{unit}{choice}{curve}", round(*v, 4))
        })
        .collect();
    // An equalizer's 28 numbers say little one by one, so its bands are
    // told in words.
    let settings = if fx.kind == crate::equalizer::KIND {
        crate::equalizer::describe(&fx.params, |i| fx.param_automation.get(&i).is_some_and(|p| p.len() >= 2))
    } else {
        settings.join(", ")
    };
    let mut out = json!({"kind": fx.kind, "settings": settings});
    if let Some(label) = def.and_then(|d| d["label"].as_str()) {
        out["label"] = json!(label);
    }
    if !fx.enabled {
        out["on"] = json!(false);
    }
    if !fx.modulators.is_empty() {
        out["modulators"] = json!(fx
            .modulators
            .iter()
            .map(|m| {
                let targets: Vec<String> = m
                    .targets
                    .iter()
                    .map(|t| {
                        let name = def.and_then(|d| d["params"][t.param]["name"].as_str()).map_or(format!("#{}", t.param), str::to_string);
                        let unit = crate::modulators::unit_of(&fx.kind, t.param).unwrap_or("");
                        format!("{name} {}{unit}", round(t.amount, 4))
                    })
                    .collect();
                format!("{} on {}", m.source.to_lace(&|id| format!("t_{id}")), targets.join(", "))
            })
            .collect::<Vec<_>>());
    }
    out
}

fn effects(chain: &[EffectSpec], catalogue: &[Value]) -> Vec<Value> {
    chain.iter().map(|fx| effect(fx, catalogue)).collect()
}

/// The first `max` characters of `text`, with "…" when it is cut.
fn short(text: &str, max: usize) -> String {
    let one_line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if one_line.chars().count() <= max {
        one_line
    } else {
        format!("{}…", one_line.chars().take(max).collect::<String>())
    }
}

/// The song's length: whole bars to the end of the last clip, and seconds.
pub fn length(session: &Session) -> (f64, f64) {
    let beats_per_bar = session.time_signature.0.max(1) as f64;
    let bars = session.tracks.iter().flat_map(|t| &t.clips).map(|c| (c.start_bars + c.length_bars).ceil()).fold(0.0, f64::max);
    let seconds = crate::tempo_map::TempoMap::of(session).seconds_at(bars * beats_per_bar);
    (bars, round(seconds, 1))
}

/// What an agent needs to get its bearings: no notes.
pub fn summary(session: &Session, title: &str) -> Value {
    let catalogue = catalogue();
    let (bars, seconds) = length(session);
    let name_of = |id: u32| session.tracks.iter().find(|t| t.id == id).map_or(format!("track {id}"), |t| t.name.clone());
    let tracks: Vec<Value> = session
        .tracks
        .iter()
        .enumerate()
        .map(|(i, t)| {
            let mut out = Map::new();
            out.insert("id".into(), json!(t.id));
            out.insert("path".into(), json!(format!("/tracks/{i}")));
            out.insert("name".into(), json!(t.name));
            if t.is_group {
                out.insert("folder".into(), json!(true));
            } else {
                let audio = t.clips.iter().any(|c| c.audio.is_some());
                match crate::kit::pads(&t.instrument) {
                    // A note's pitch picks the pad, so an agent writes a beat
                    // by these pitches.
                    Some(pads) => {
                        out.insert("sound".into(), json!(format!("kit of {} pads", pads.len())));
                        out.insert("pads".into(), json!(pads));
                    }
                    None => {
                        let sound = if t.instrument.trim().is_empty() && audio { "audio clips".to_string() } else { short(&t.instrument, 80) };
                        out.insert("sound".into(), json!(sound));
                    }
                }
            }
            if let Some(g) = t.group_id {
                out.insert("in_folder".into(), json!(name_of(g)));
            }
            out.insert("volume_db".into(), json!(db(t.volume)));
            out.insert("volume".into(), json!(round(t.volume, 4)));
            out.insert("pan".into(), json!(round(t.pan, 3)));
            for (flag, on) in [("muted", t.muted), ("solo", t.solo), ("effects_bypassed", t.fx_bypass)] {
                if on {
                    out.insert(flag.into(), json!(true));
                }
            }
            if t.automation.values().any(|p| p.len() >= 2) {
                let names: Vec<&String> = t.automation.iter().filter(|(_, p)| p.len() >= 2).map(|(k, _)| k).collect();
                out.insert("automated".into(), json!(names));
            }
            match t.effect_chain_id.and_then(|id| session.effect_chains.iter().position(|c| c.id == id)) {
                Some(c) => {
                    out.insert("effects".into(), json!(effects(&session.effect_chains[c].effects, &catalogue)));
                    out.insert("effects_path".into(), json!(format!("/effect_chains/{c}/effects")));
                    out.insert("effects_shared".into(), json!(true));
                }
                None if !t.effects.is_empty() => {
                    out.insert("effects".into(), json!(effects(&t.effects, &catalogue)));
                }
                None => {}
            }
            if !t.sends.is_empty() {
                let sends: Vec<Value> = t.sends.iter().map(|s| json!({"bus": s.bus, "gain_db": s.gain_db.unwrap_or(0.0)})).collect();
                out.insert("sends".into(), json!(sends));
            }
            out.insert("clips".into(), json!(t.clips.len()));
            Value::Object(out)
        })
        .collect();
    let buses: Vec<Value> = session
        .buses
        .iter()
        .enumerate()
        .map(|(i, b)| {
            json!({
                "id": b.id, "path": format!("/buses/{i}"), "name": b.name,
                "inputs": b.inputs.iter().map(|id| name_of(*id)).collect::<Vec<_>>(),
                "effects": effects(&b.effects, &catalogue),
            })
        })
        .collect();
    let ducks: Vec<Value> = session
        .ducks
        .iter()
        .enumerate()
        .map(|(i, d)| {
            let mut duck = json!({
                "path": format!("/ducks/{i}"),
                "trigger": d.trigger,
                "heard_from": crate::pad_duck::trigger_label(session, d),
                "target": d.target,
                "amount_db": d.amount_db,
                "attack_ms": d.attack_ms,
                "release_ms": d.release_ms,
            });
            if let Some(pitch) = d.trigger_pad {
                duck["trigger_pad"] = json!(pitch);
                duck["trigger_pad_note"] = json!(lovelace::drums::pitch_name(pitch));
            }
            duck
        })
        .collect();
    let mut master = json!({
        "volume_db": db(session.master_volume),
        "volume": round(session.master_volume, 4),
        "effects": effects(&session.master_effects, &catalogue),
    });
    if session.master_muted {
        master["muted"] = json!(true);
    }
    if session.master_fx_bypass {
        master["effects_bypassed"] = json!(true);
    }
    let mut out = json!({
        "song": title,
        "tempo_bpm": session.bpm,
        "time_signature": format!("{}/{}", session.time_signature.0, session.time_signature.1),
        "length_bars": bars,
        "length_s": seconds,
        "tracks": tracks,
        "buses": buses,
        "ducks": ducks,
        "master": master,
    });
    if !session.tempo_changes.is_empty() {
        out["tempo_changes"] = json!(session.tempo_changes.iter().map(|c| json!({"bar": c.bar, "bpm": c.bpm})).collect::<Vec<_>>());
    }
    if !session.sections.is_empty() {
        out["sections"] = json!(session.sections.iter().map(|s| json!({"name": s.name, "start_bar": s.start_bar, "length_bars": s.length_bars})).collect::<Vec<_>>());
    }
    out
}

/// `value` with every list of notes replaced by a count. Returns how many
/// notes were left out.
pub fn without_notes(value: &mut Value) -> usize {
    match value {
        Value::Object(map) => {
            let mut count = 0;
            if let Some(Value::Array(notes)) = map.get("notes") {
                let n = notes.len();
                map.remove("notes");
                map.insert("note_count".into(), json!(n));
                count += n;
            }
            count + map.values_mut().map(without_notes).sum::<usize>()
        }
        Value::Array(list) => list.iter_mut().map(without_notes).sum(),
        _ => 0,
    }
}

/// The analysis report in short: the findings with their advice, and the
/// headline numbers.
pub fn analysis(report: &Value) -> Value {
    let findings: Vec<Value> = report["findings"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|f| {
            let mut out = json!({"id": f["id"], "level": f["level"], "finding": f["finding"], "advice": f["advice"]});
            let stems: Vec<&Value> = f["stems"].as_array().into_iter().flatten().map(|s| &s["name"]).collect();
            if !stems.is_empty() {
                out["tracks"] = json!(stems);
            }
            out
        })
        .collect();
    let level = &report["level"];
    let target = &report["tone"]["target"];
    let judged: Vec<Value> = target["ranges"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|r| r["judged"] == true)
        .map(|r| json!({"range": r["name"], "deviation_db": r["deviation_db"], "outside_tolerance": r["outside_tolerance"]}))
        .collect();
    let gain: Vec<Value> = report["gain_reduction"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|g| json!({"effect": g["name"], "max_db": g["max_db"], "p95_db": g["p95_db"], "active_pct": g["active_pct"]}))
        .collect();
    let stereo = &report["stereo"];
    let mut out = json!({
        "profile": report["profile"]["id"],
        "findings": findings,
        "level": {
            "integrated_lufs": level["integrated_lufs"],
            "true_peak_dbtp": level["true_peak_dbtp"],
            "loudness_range_lu": level["loudness_range_lu"],
            "crest_factor_db": level["crest_factor_db"],
            "max_short_term_lufs": level["max_short_term_lufs"],
        },
        "stereo": if stereo.is_null() { Value::Null } else { json!({
            "side_to_mid_db": stereo["side_to_mid_db"],
            "correlation": stereo["correlation"],
            "mono_loss_db": stereo["mono"]["mono_loss_db"],
        }) },
        "tone": {
            "tilt_in_span_db_per_octave": target["tilt_in_span_db_per_octave"],
            "tilt_target_db_per_octave": target["tilt_target_db_per_octave"],
            "ranges_against_target": judged,
        },
        "gain_reduction": gain,
    });
    if let Some(stems) = report["stems"]["stems"].as_array() {
        out["tracks"] = json!(stems
            .iter()
            .map(|s| json!({"name": s["name"], "track_id": s["track_id"], "integrated_lufs": s["integrated_lufs"], "relative_to_mix_lu": s["relative_to_mix_lu"]}))
            .collect::<Vec<_>>());
    }
    if !report["reference"].is_null() {
        let r = &report["reference"];
        out["reference"] = json!({
            "ranges": r["ranges"].as_array().into_iter().flatten().map(|x| json!({"range": x["name"], "difference_db": x["difference_db"]})).collect::<Vec<_>>(),
            "tilt_difference_db_per_octave": r["tilt_difference_db_per_octave"],
            "crest_factor_difference_db": r["crest_factor_difference_db"],
            "loudness_range_difference_lu": r["loudness_range_difference_lu"],
        });
    }
    out
}

/// The effect catalogue for an agent: each kind, what it does, and its
/// settings in the order of `params`.
pub fn effect_list(kind: Option<&str>) -> Result<Value, String> {
    let all = catalogue();
    let chosen: Vec<&Value> = match kind {
        None => all.iter().collect(),
        Some(k) => {
            let found: Vec<&Value> = all.iter().filter(|d| d["kind"] == k).collect();
            if found.is_empty() {
                let kinds: Vec<&str> = all.iter().filter_map(|d| d["kind"].as_str()).collect();
                return Err(format!("There is no effect `{k}`. The kinds: {}.", kinds.join(", ")));
            }
            found
        }
    };
    Ok(json!(chosen
        .iter()
        .map(|d| {
            let params = d["params"].as_array().cloned().unwrap_or_default();
            let settings: Vec<Value> = params
                .iter()
                .map(|p| {
                    let mut s = json!({"name": p["name"], "min": p["min"], "max": p["max"], "default": p["default"]});
                    if let Some(u) = p.get("unit") {
                        s["unit"] = u.clone();
                    }
                    if let Some(c) = p.get("choices") {
                        s["choices"] = c.clone();
                    }
                    s
                })
                .collect();
            let mut out = json!({"kind": d["kind"], "label": d["label"], "category": d["category"], "does": d["description"], "settings": settings});
            if let Some(n) = d["minParams"].as_u64() {
                out["fewest_settings"] = json!(n);
            }
            if d["kind"] == crate::equalizer::KIND {
                out["layout"] = json!(crate::equalizer::layout());
            }
            out
        })
        .collect::<Vec<_>>()))
}

/// The analysis profiles and what each is for.
pub fn profiles() -> Value {
    json!(lovelace::analysis::profiles::all()
        .iter()
        .map(|p| json!({
            "id": p.id,
            "name": p.name,
            "for": p.description,
            "loudness_target_lufs": p.loudness.target_lufs,
            "loudness_min_lufs": p.loudness.min_lufs,
            "true_peak_ceiling_dbtp": p.true_peak.ceiling_dbtp,
            "crest_factor_db": [p.crest_factor.min_db, p.crest_factor.max_db],
        }))
        .collect::<Vec<_>>())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_eq_entry_says_how_its_28_numbers_are_laid_out() {
        let list = effect_list(Some("equalizer")).unwrap();
        let layout: Vec<&str> = list[0]["layout"].as_array().expect("a layout").iter().map(|l| l.as_str().unwrap()).collect();
        let text = layout.join("\n");
        assert!(layout.len() <= 8, "{text}");
        assert!(text.contains("bell 2: params 12 to 15"), "{text}");
        assert!(text.contains("low cut: params 0 to 3"), "{text}");
        assert!(text.contains("frequency in Hz, gain in dB, Q, on"), "{text}");
        assert!(text.contains("frequency in Hz, resonance from 0 to 1, slope in dB per octave (12, 24 or 48), on"), "{text}");
        assert!(text.contains("1 is on and 0 is off"), "{text}");
        assert!(effect_list(Some("lpf")).unwrap()[0].get("layout").is_none());
    }

    #[test]
    fn the_catalogue_reads_and_names_the_settings_of_every_effect() {
        let all = catalogue();
        assert!(all.len() > 10);
        for d in &all {
            assert!(d["kind"].is_string() && d["params"].is_array(), "{d}");
        }
    }

    #[test]
    fn every_effect_in_the_catalogue_plays_in_a_song() {
        let mut s = crate::project::default_session();
        s.master_effects = catalogue()
            .iter()
            .map(|d| EffectSpec {
                kind: d["kind"].as_str().unwrap().into(),
                params: d["params"].as_array().unwrap().iter().map(|p| p["default"].as_f64().unwrap()).collect(),
                ..Default::default()
            })
            .collect();
        super::super::song::check(&s).unwrap();
    }

    #[test]
    fn the_summary_lists_the_pads_of_a_kit_by_pitch() {
        let mut session = crate::project::default_session();
        session.tracks[0].instrument = r#"kit { C2: pad("Kick", kick(0.72)), F#2: pad("Closed hat", hat(0.035), pan: 0.2) }"#.into();
        let summary = summary(&session, "demo");
        let track = &summary["tracks"][0];
        assert_eq!(track["sound"], "kit of 2 pads");
        assert_eq!(track["pads"][0], json!({"pitch": 36, "note": "C2", "name": "Kick", "sound": "kick(0.72)"}));
        assert_eq!(track["pads"][1]["pitch"], 42);
        assert_eq!(track["pads"][1]["pan"], 0.2);
    }

    #[test]
    fn the_summary_shows_a_duck_on_one_pad_by_the_track_and_the_pad() {
        let session = crate::pad_duck::tests::kit_duck_song(Some(36));
        let duck = &summary(&session, "demo")["ducks"][0];
        assert_eq!(duck["trigger"], "t_1");
        assert_eq!(duck["heard_from"], "Drums · Kick");
        assert_eq!((duck["trigger_pad"].clone(), duck["trigger_pad_note"].clone()), (json!(36), json!("C2")));
        let plain = &summary(&crate::pad_duck::tests::kit_duck_song(None), "demo")["ducks"][0];
        assert_eq!(plain["heard_from"], "Drums");
        assert!(plain.get("trigger_pad").is_none(), "{plain}");
    }

    #[test]
    fn the_summary_names_effect_settings_in_params_order() {
        let fx = EffectSpec { kind: "lpf".into(), params: vec![800.0, 0.2], ..Default::default() };
        let mut moved = fx.clone();
        moved.modulators = serde_json::from_value(serde_json::json!([
            { "source": { "kind": "lfo", "rate": { "beats": 1.0 } }, "targets": [{ "param": 0, "amount": 2.0 }, { "param": 1, "amount": 10.0 }] }
        ]))
        .unwrap();
        assert_eq!(effect(&moved, &catalogue())["modulators"], json!(["lfo(1/4) on cutoff 2oct, resonance 10%"]));
        assert_eq!(effect(&fx, &catalogue())["settings"], "cutoff 800 Hz, resonance 0.2");
    }

    #[test]
    fn the_summary_tells_an_equalizers_bands_in_words() {
        let mut params = crate::equalizer::default_params();
        for (band, field, v) in [("low_cut", "on", 1.0), ("bell1", "freq", 350.0), ("bell1", "gain", -3.0), ("bell1", "q", 0.8)] {
            params[crate::equalizer::param_of(band, field).unwrap()] = v;
        }
        let fx = EffectSpec { kind: "equalizer".into(), params, ..Default::default() };
        assert_eq!(effect(&fx, &catalogue())["settings"], "low cut at 40 Hz 24 dB/oct, bell 1 at 350 Hz -3 dB Q 0.8");
    }

    #[test]
    fn notes_are_counted_instead_of_listed() {
        let mut v = json!({"notes": "song notes stay", "tracks": [{"clips": [{"notes": [1, 2, 3]}]}]});
        assert_eq!(without_notes(&mut v), 3);
        assert_eq!(v, json!({"notes": "song notes stay", "tracks": [{"clips": [{"note_count": 3}]}]}));
    }
}

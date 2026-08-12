# Record, perform, and finish

## Record

### UC-R1 — Record MIDI into a clip

**Preflight:** selected instrument track, active input, preview signal, arm state, count-in, overdub/replace mode, loop range.

**Target path:** select track → arm → Record → play → Stop. Input choice and count-in use recent safe values; recording creates or targets a clip predictably; loop recording can overdub or create takes. The resulting notes retain velocity, sustain, pitch bend, channel/per-note data, and timing before optional quantization.

**Feedback:** armed track and target range are visible in both transport and track; count-in is unmistakable; late or dropped input is reported; stopping never loses the take.

**Recovery:** undo removes the take as one gesture; quantize is separate/reversible; device disconnect keeps already captured events; an empty take does not litter the project without explanation.

**Evidence:** feed a timed MIDI fixture through the same event path as a device, record against a known tempo/loop, then assert the saved clip and rendered onsets/controllers.

### UC-R2 — Record microphone or line audio

**Preflight:** input permission/device, meter, channel choice, monitoring, arm, count-in, expected destination and disk capacity.

**Current entry (sprint 607):** Blank and populated projects now expose **Record audio** by intent. One action creates an empty selected lane, arms it, removes competing panels, and leaves Input plus Record visible; no naming, instrument, clip, or routing prompt intervenes. The empty destination is proven to emit, parse, and render silence. Real-device permission, meter, capture alignment, durable-file, and immediate-audition evidence remain the acceptance bar.

**Target path:** select/add audio track → arm and confirm meter → Record → perform → Stop → immediately audition. The clip begins at the intended musical time; the capture file is durable before destructive edits.

**Safety:** monitoring defaults avoid feedback, input clipping is visible, disk/device failure surfaces early, and the existing project remains playable if capture fails.

**Current durability (sprint 611):** while capture runs, Lovelace drains a bounded callback buffer into independently valid two-second WAV segments and immediately journals their cumulative prefix with the Session, immutable target track, and musical start. Stop stitches segments plus the live tail into the normal take. After a crash, the focused recovery decision shows the saved duration, promotes it, and places it only on the originally armed lane. Corrupt or missing newest audio falls back to the prior usable prefix; unpublished orphan tails are pruned on startup.

**Next actions:** keep, discard, rename, trim, fade, normalize, warp, comp, or record another take. Only keep/discard is essential immediately; editing depth follows selection.

**Evidence:** loopback audio fixture plus failure injection for permission, missing device, short write, and device loss; saved/reopened playback must traverse the normal track/bus/master path.

### UC-R3 — Comp multiple takes

**Current gap:** a take-lane/comping workflow is not evidenced in the present GUI.

**Target path:** loop-record into ordered takes → audition by lane/segment → swipe/select the best regions → hear a continuous comp → preserve or flatten alternates explicitly. MIDI and audio should use the same conceptual take model where their media differences allow it.

**Evidence:** three overlapping takes with distinctive fixtures, a comp that crosses two boundaries, crossfades for audio, deterministic playback, and lossless undo/reopen.

## Perform

### UC-P1 — Launch clips and scenes live

The launcher use case in [Compose and arrange](compose-and-arrange.md#uc-c6--improvise-with-clips-and-scenes) becomes a performance surface when reliability, mapping, and visual state are emphasized.

**Target path:** map clips/scenes/stop/next to controller or keys → rehearse queued and active state → launch with global or per-clip quantization → improvise → optionally record the result into Arrangement.

**Requirements:** no ambiguous queued/playing state, predictable late-trigger behavior, panic/stop always available, controller feedback, stable audio under rapid launches, and seed capture for generative/random material.

**Evidence:** deterministic virtual-clock scenario schedules launches around quantization boundaries and compares the captured arrangement to live output; a stress run exercises rapid scene changes without dropout.

### UC-P2 — Perform parameters and expression

**Target path:** map macros/parameters, rehearse range and pickup behavior, record automation while playing, edit the captured curve, and disable/replace the mapping. MPE/per-note expression and standard CC should remain distinguishable in the musical model.

**Evidence:** simulated CC/MPE stream drives an audible parameter through capture, playback, save/reopen, and DSL emission; removal of the target device cannot leave a dangerous ghost mapping.

## Finish

### UC-F1 — Mix with confidence

**Target path:** switch to Mixer while selection/playhead persists → balance, pan, route, meter, and process → compare at matched loudness → inspect master headroom → return to arrangement without losing context.

**Required states:** pre/post-fader metering where relevant, clipping/overload, muted/soloed/routed signal path, automation ownership, bypass, and master effects. Meter behavior should remain smooth without claiming sample-peak precision it does not have.

**Evidence:** reference multi-track fixtures exercise stereo width, buses, sends, ducking, automation, mute/solo, and master processing; inspect stems and mix numerically and by waveform/spectrum where that answers a real risk.

### UC-F2 — Export a mix

**Target path:** Export → Mix → a compact dialog inherits song range, format, sample rate, and sensible filename → export progress → audition/reveal. Advanced normalization, dither, tails, and range options appear only when requested.

**Failure states:** unwritable path, insufficient disk, plug-in/render failure, cancelled export. Partial files are removed or clearly marked and the project remains unchanged.

**Evidence:** render a fixture with a known impulse at start/end and effect tail; assert channel count, sample rate, duration, non-silence, peak bounds, and expected tail. Re-import the artifact for a smoke audition.

### UC-F3 — Export stems

**Target path:** Export → Stems → default to audible musical tracks and full song/tail; expose bus/master processing inclusion clearly; render with consistent alignment and names.

**Evidence:** sum dry or post-routing stems according to the selected contract and compare to the master within tolerance; verify identical length/alignment and collision-safe filenames.

### UC-F4 — Export MIDI or a clip

**Target path:** selection determines clip export; otherwise project export. Preserve tempo/signature, tracks/channels, note timing/length/velocity, sustain/pitch bend where the target format supports them, and explain unsupported Lovelace semantics such as probability or generative transforms.

**Evidence:** export → parse with an independent MIDI reader → compare normalized events → re-import → compare the representable session subset.

### UC-F5 — Save, version, recover

**Target path:** autosave/recovery protects active work; explicit Save communicates dirty/saved state; Save As/version is discoverable without a right-click secret; opening a recovery state is transparent and never overwrites the last explicit save without consent.

**Current state (sprints 610–611):** dirty Sessions and unapplied Source drafts publish after a 750 ms quiet window into two alternating, synced native slots. In-flight microphone capture adds cumulative valid-WAV segment prefixes every two seconds. Startup selects the newest usable JSON+audio checkpoint, falls back from corrupt metadata or audio, and requires an explicit focused Recover/Discard choice. Recover opens dirty, promotes and attaches interrupted audio to its exact lane, and leaves the explicit project untouched; Source text survives panel closure.

**Evidence:** kill/restart at controlled points during edits, recording, and save; recover either the last committed project or a clearly newer autosave, never a corrupt mixture. Golden project/source round trips remain in CI.

## Completion definition

A project is finished when the user can render the intended artifact, audition it, reopen the project to the identical musical state, and understand any lossy interchange choices. An export button returning success is not sufficient evidence.

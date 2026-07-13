import { For, Show, createMemo, createSignal, onCleanup, type JSX } from "solid-js";
import { menuItem, menuSeparator, openContextMenu } from "../contextMenu";
import { formatBBT } from "../transport";
import type { Marker, PlayState } from "../types";
import type { InputDevice } from "../project";
import { meterFillFraction, meterIsClipping, inputLevelDb } from "../inputMeter";
import Meter from "./Meter";

const DEFAULT_MARKER_COLOR = "#b886e8";

/** `m:ss` elapsed-time label for the recording indicator. */
function formatElapsed(ms: number): string {
  const total = Math.floor(ms / 1000);
  const m = Math.floor(total / 60);
  const s = total % 60;
  return `${m}:${String(s).padStart(2, "0")}`;
}

const TIME_SIGS: Array<[number, number]> = [
  [2, 4],
  [3, 4],
  [4, 4],
  [5, 4],
  [6, 8],
  [7, 8],
  [9, 8],
  [12, 8],
];

interface Props {
  state: PlayState;
  positionBeats: number;
  totalBeats: number;
  beatsPerBar: number;
  bpm: number;
  timeSignature: [number, number];
  loopEnabled: boolean;
  loopRegion: [number, number] | null;
  /** True while a live edit is being re-rendered and hot-swapped into the
   *  spinning loop (sprint 581). Drives a subtle pulse on the loop button. */
  reRendering?: boolean;
  metronomeEnabled: boolean;
  metronomeVolume: number;
  onChangeMetronomeVolume: (volume: number) => void;
  masterVolume: number;
  /** True when a master-volume automation curve is active — the
   *  transport's master-volume strip dims and the readout flips to
   *  "auto" (cohesion with sprint 362's master-strip cue). */
  masterVolumeAutomated: boolean;
  /** Master stereo balance (-1..1), mirrored from the master strip so
   *  the transport bar can show a compact pan slider next to the master
   *  volume strip. */
  masterPan: number;
  onChangeMasterPan: (pan: number) => void;
  /** True when a master-pan automation curve is active — same cohesion
   *  treatment as `masterVolumeAutomated`. */
  masterPanAutomated: boolean;
  /** When true, the transport surfaces a "MASTER MUTED" pill so the
   *  silence is legible from views (arrangement / piano roll) that
   *  don't show the mixer's master strip. Click toggles the mute back
   *  off. */
  masterMuted: boolean;
  onToggleMasterMute: () => void;
  /** Global swing/shuffle amount, 0..1. */
  swing: number;
  /** Master output peak (linear) for the L/R channels. */
  level: { l: number; r: number };
  /** Play↔stop toggle (Space). Stopping rewinds to the start. */
  onPlayStop: () => void;
  /** True while a microphone capture is in flight. */
  recording: boolean;
  /** Whether any track is armed for recording (colours the record button). */
  recordArmed: boolean;
  /** Elapsed capture time in ms, for the red indicator's timer. */
  recordElapsedMs: number;
  /** True during the pre-roll count-in (metronome playing, capture not yet
   *  live). Sprint 569. */
  countingIn: boolean;
  /** Countdown label shown during the count-in, `bar.beat` counting down. */
  countInText: string;
  /** Count-in length in bars (0 = off, 1, or 2). */
  countInBars: 0 | 1 | 2;
  /** Change the count-in length (from the Record button's context menu). */
  onChangeCountInBars: (bars: 0 | 1 | 2) => void;
  /** Smoothed input peak (linear 0..1+) for the armed-track input meter. */
  inputLevel: number;
  /** Enumerated input devices for the Rec-button device picker (sprint 572). */
  inputDevices: InputDevice[];
  /** Name of the input that would actually open (the checked item). */
  activeInputDevice: string | null;
  /** Choose an input device (from the Rec button's context menu). */
  onSelectInputDevice: (name: string) => void;
  /** Re-enumerate devices — called as the Rec menu opens so hot-plugged
   *  interfaces appear. */
  onRefreshInputDevices: () => void;
  /** Whether input monitoring (passthrough) is toggled on (sprint 575). */
  monitorEnabled: boolean;
  /** Whether monitoring is actually audible now (toggled on AND a live input
   *  stream to feed it) — lights the MON chip copper. */
  monitorActive: boolean;
  /** Toggle input monitoring on/off. */
  onToggleMonitor: () => void;
  /** Enumerated MIDI input ports for the Rec-button port picker (sprint 573). */
  midiInputs: string[];
  /** Name of the MIDI port that would actually open (the checked item). */
  activeMidiInput: string | null;
  /** Choose a MIDI input port (from the Rec button's context menu). */
  onSelectMidiInput: (name: string) => void;
  /** Re-enumerate MIDI ports — called as the Rec menu opens. */
  onRefreshMidiInputs: () => void;
  /** True for a beat on each incoming live MIDI note — drives the copper
   *  activity dot next to Rec while a track is armed. */
  midiActive: boolean;
  /** Start / stop microphone recording (the transport record button). */
  onToggleRecord: () => void;
  /** Pause / resume — hold the playhead in place. Mirrors the `P` shortcut. */
  onPauseResume: () => void;
  onToggleLoop: () => void;
  onClearLoop: () => void;
  /** Set the loop region (beats) — used by the ÷2 / ×2 / nudge buttons. */
  onSetLoop: (startBeat: number, endBeat: number) => void;
  onToggleMetronome: () => void;
  onChangeMasterVolume: (next: number) => void;
  onChangeSwing: (next: number) => void;
  onChangeBpm: (next: number) => void;
  onChangeTimeSignature: (next: [number, number]) => void;
  /** Seek the playhead to an absolute beat (click-to-edit the position). */
  onSeekBeat: (beat: number) => void;
  /** Markers shown in the in-transport quick-jump popover. */
  markers: Marker[];
  /** Click on a marker row: seek to that bar (0-based). */
  onSelectMarkerBar: (bar: number) => void;
  /** Remove every marker (after the popover's confirm). */
  onClearAllMarkers: () => void;
  /** When true, the arrangement page-flips horizontal scroll to keep the
   *  playhead in view during playback. */
  followPlayhead: boolean;
  onToggleFollowPlayhead: () => void;
  /** Automation-write armed (sprint 577). Red-tints the AUTO chip; when also
   *  playing, dragging a fader / pan records the gesture into automation. */
  automationWrite: boolean;
  onToggleAutomationWrite: () => void;
}

export default function TransportBar(props: Props): JSX.Element {
  const isPlaying = () => props.state === "playing";
  const [bpmEditing, setBpmEditing] = createSignal(false);
  const [bpmDraft, setBpmDraft] = createSignal("");
  const [tsOpen, setTsOpen] = createSignal(false);
  const [markersOpen, setMarkersOpen] = createSignal(false);

  // --- click-to-edit position (jump to bar / bar.beat) -------------------
  const [posEditing, setPosEditing] = createSignal(false);
  const [posDraft, setPosDraft] = createSignal("");
  function startPosEdit() {
    // Pre-fill the current bar (1-based) so a small tweak is one keystroke.
    setPosDraft(formatBBT(props.positionBeats, props.beatsPerBar).split(".")[0]!);
    setPosEditing(true);
  }
  function commitPos() {
    const raw = posDraft().trim();
    setPosEditing(false);
    const m = /^(\d+)(?:\.(\d+))?(?:\.(\d+))?$/.exec(raw);
    if (!m) return;
    const bar = Math.max(1, parseInt(m[1]!, 10));
    const beat = m[2] ? Math.max(1, parseInt(m[2], 10)) : 1;
    const tick = m[3] ? parseInt(m[3], 10) : 0;
    const beats = (bar - 1) * props.beatsPerBar + (beat - 1) + tick / 24;
    props.onSeekBeat(Math.max(0, beats));
  }

  // --- tap tempo ---------------------------------------------------------
  // Most musicians settle a tempo over the last 4–5 taps. Taps older than
  // RESET_MS are dropped (a fresh count-off restarts the average).
  const TAP_RESET_MS = 2000;
  const TAP_MAX_HISTORY = 5;
  let tapTimes: number[] = [];
  function tapTempo() {
    const now = performance.now();
    if (tapTimes.length > 0 && now - tapTimes[tapTimes.length - 1]! > TAP_RESET_MS) {
      tapTimes = [];
    }
    tapTimes.push(now);
    if (tapTimes.length > TAP_MAX_HISTORY) tapTimes.shift();
    if (tapTimes.length < 2) return;
    // Average inter-tap interval (ms) → BPM.
    let sum = 0;
    for (let i = 1; i < tapTimes.length; i++) sum += tapTimes[i]! - tapTimes[i - 1]!;
    const avgMs = sum / (tapTimes.length - 1);
    const bpm = Math.round(60000 / avgMs);
    if (bpm >= 20 && bpm <= 300) props.onChangeBpm(bpm);
  }

  /** Markers sorted by bar so the popover's numbering matches the
   *  number-key shortcut (1-9, 0=10). */
  const sortedMarkers = createMemo(() => [...props.markers].sort((a, b) => a.bar - b.bar));

  // Dismiss the marker popover on outside click / Escape.
  let markersPopRef: HTMLDivElement | undefined;
  function onDocPointerDown(e: PointerEvent) {
    if (!markersOpen()) return;
    if (markersPopRef && e.target instanceof Node && markersPopRef.contains(e.target)) return;
    setMarkersOpen(false);
  }
  function onDocKey(e: KeyboardEvent) {
    if (e.key === "Escape" && markersOpen()) setMarkersOpen(false);
  }
  window.addEventListener("pointerdown", onDocPointerDown, true);
  window.addEventListener("keydown", onDocKey, true);
  onCleanup(() => {
    window.removeEventListener("pointerdown", onDocPointerDown, true);
    window.removeEventListener("keydown", onDocKey, true);
  });

  function startBpmEdit() {
    setBpmDraft(String(props.bpm));
    setBpmEditing(true);
  }
  function commitBpm() {
    const n = Number(bpmDraft());
    if (Number.isFinite(n) && n >= 20 && n <= 300) props.onChangeBpm(n);
    setBpmEditing(false);
  }
  /** Clamp a tempo change to the same 20..300 BPM window the +/- buttons
   *  use, and round to one decimal so we don't accumulate floating-point
   *  drift after repeated halve/double cycles. */
  function setBpmClamped(next: number) {
    const v = Math.max(20, Math.min(300, next));
    props.onChangeBpm(Math.round(v * 10) / 10);
  }
  function onBpmContextMenu(e: MouseEvent) {
    e.preventDefault();
    const isInt = Math.abs(props.bpm - Math.round(props.bpm)) < 1e-6;
    const half = props.bpm / 2;
    const double = props.bpm * 2;
    openContextMenu(e, [
      menuItem(`Halve (${half.toFixed(half % 1 === 0 ? 0 : 1)} BPM)`, () => setBpmClamped(half), {
        disabled: half < 20,
        hint: "÷2",
      }),
      menuItem(`Double (${double.toFixed(double % 1 === 0 ? 0 : 1)} BPM)`, () => setBpmClamped(double), {
        disabled: double > 300,
        hint: "×2",
      }),
      menuSeparator,
      menuItem("Round to integer", () => setBpmClamped(Math.round(props.bpm)), {
        disabled: isInt,
        hint: isInt ? "(already integer)" : `→ ${Math.round(props.bpm)}`,
      }),
      menuSeparator,
      menuItem("Type a precise BPM…", () => {
        const raw = window.prompt("BPM (20 – 300, one decimal)", String(props.bpm));
        if (raw == null) return;
        const n = Number(raw.trim());
        if (Number.isFinite(n)) setBpmClamped(n);
      }),
    ]);
  }
  function cancelBpm() {
    setBpmEditing(false);
  }

  const loopLabel = () => {
    const r = props.loopRegion;
    if (!r) return "Loop";
    const startBar = r[0] / props.beatsPerBar + 1;
    const endBar = r[1] / props.beatsPerBar;
    return startBar === endBar ? `Loop ${startBar}` : `Loop ${startBar}–${endBar}`;
  };

  /** Loop region length as "Nbars" or "Nbars Mbeats" (truncating ".00"). Empty
   *  string when no region is set. Shown next to the loop label so the user
   *  doesn't have to do the math. */
  const loopLengthLabel = (): string => {
    const r = props.loopRegion;
    if (!r) return "";
    const lenBeats = r[1] - r[0];
    if (lenBeats <= 0) return "";
    const bars = Math.floor(lenBeats / props.beatsPerBar);
    const beats = lenBeats - bars * props.beatsPerBar;
    if (Math.abs(beats) < 1e-6) return `${bars} bar${bars === 1 ? "" : "s"}`;
    const beatsStr = Number.isInteger(beats) ? `${beats}` : beats.toFixed(2).replace(/\.?0+$/, "");
    if (bars === 0) return `${beatsStr} beat${beats === 1 ? "" : "s"}`;
    return `${bars}b ${beatsStr}♩`;
  };

  return (
    <section class="flex items-center gap-3 px-5 py-2 bg-(--color-surface) border-b border-(--color-border) shrink-0 overflow-x-auto">
      <div class="flex items-center gap-1.5">
        <button
          class="transport-button"
          classList={{ "transport-button-active": isPlaying() }}
          onClick={props.onPlayStop}
          title={isPlaying() ? "Stop (Space) — rewinds to the start" : "Play (Space)"}
        >
          {isPlaying() ? "Stop" : "Play"}
        </button>
        <button
          class="transport-button"
          classList={{
            "transport-button-active": props.state === "paused",
            "opacity-50 cursor-default": props.state === "stopped",
          }}
          disabled={props.state === "stopped"}
          onClick={props.onPauseResume}
          title={
            props.state === "playing"
              ? "Pause — hold the playhead in place (P)"
              : props.state === "paused"
                ? "Resume (P)"
                : "Pause is only available during playback"
          }
        >
          {props.state === "paused" ? "Resume" : "Pause"}
        </button>
        {/* Record — arms/captures the mic onto the armed track. Red while
            capturing, with an elapsed timer; a copper dot when merely armed. */}
        <button
          class="transport-button flex items-center gap-1.5"
          classList={{
            "transport-button-recording": props.recording,
            "transport-button-countin": props.countingIn,
          }}
          onClick={props.onToggleRecord}
          onContextMenu={(e) => {
            e.preventDefault();
            // Re-enumerate so a just-plugged-in interface shows up next open.
            props.onRefreshInputDevices();
            props.onRefreshMidiInputs();
            const opt = (bars: 0 | 1 | 2, label: string) =>
              menuItem(label, () => props.onChangeCountInBars(bars), {
                hint: props.countInBars === bars ? "✓" : undefined,
              });
            const deviceItems =
              props.inputDevices.length > 0
                ? props.inputDevices.map((d) =>
                    menuItem(
                      d.is_default ? `${d.name}  (default)` : d.name,
                      () => props.onSelectInputDevice(d.name),
                      { hint: props.activeInputDevice === d.name ? "✓" : undefined },
                    ),
                  )
                : [menuItem("No input devices found", () => {}, { disabled: true })];
            const midiItems =
              props.midiInputs.length > 0
                ? props.midiInputs.map((name) =>
                    menuItem(
                      name,
                      () => props.onSelectMidiInput(name),
                      { hint: props.activeMidiInput === name ? "✓" : undefined },
                    ),
                  )
                : [menuItem("No MIDI inputs found", () => {}, { disabled: true })];
            openContextMenu(e, [
              opt(0, "Count-in: None"),
              opt(1, "Count-in: 1 bar"),
              opt(2, "Count-in: 2 bars"),
              menuSeparator,
              menuItem("Input device", () => {}, { disabled: true }),
              ...deviceItems,
              menuSeparator,
              menuItem("MIDI input", () => {}, { disabled: true }),
              ...midiItems,
            ]);
          }}
          title={
            props.countingIn
              ? "Counting in… — click to cancel"
              : props.recording
                ? "Stop recording — drops the take on the armed track"
                : props.recordArmed
                  ? `Record onto the armed track (from the playhead) · count-in ${props.countInBars === 0 ? "off" : props.countInBars + " bar" + (props.countInBars === 1 ? "" : "s")} · right-click to change`
                  : "Record — arm a track first (its header menu), or record onto the first track · right-click to set count-in"
          }
          aria-label={props.recording ? "stop recording" : "start recording"}
        >
          <span
            class="inline-block w-2 h-2 rounded-full"
            classList={{
              "bg-red-500": props.recording,
              "animate-pulse": props.recording || props.countingIn,
              "bg-(--color-accent)": props.countingIn || (!props.recording && props.recordArmed),
              "bg-(--color-text-muted)": !props.recording && !props.countingIn && !props.recordArmed,
            }}
          />
          <Show when={props.countingIn}>
            <span class="font-mono tabular text-(--color-accent-bright)">
              −{props.countInText}
            </span>
          </Show>
          <Show when={props.recording}>
            <span class="font-mono tabular text-red-200">{formatElapsed(props.recordElapsedMs)}</span>
          </Show>
          <Show when={!props.recording && !props.countingIn}>
            <span>Rec</span>
          </Show>
        </button>
        {/* Live MIDI-activity dot — copper, brightening for a beat on each note
            event from an attached controller (sprint 573). Only meaningful while
            a track is armed (the armed track's instrument is what plays). */}
        <Show when={props.recordArmed}>
          <span
            class="inline-block w-1.5 h-1.5 rounded-full transition-opacity duration-100"
            classList={{
              "bg-(--color-accent-bright)": props.midiActive,
              "opacity-100": props.midiActive,
              "bg-(--color-accent)": !props.midiActive,
              "opacity-30": !props.midiActive,
            }}
            title="Live MIDI input — blinks on note events from your controller"
            aria-label="MIDI activity"
          />
        </Show>
        {/* Live input meter — visible while a track is armed or a take is in
            flight, so a singer can check their mic before/while committing.
            Horizontal peak bar with a peak-hold decay (App owns the smoothing);
            red near clipping. */}
        <Show when={props.recordArmed || props.recording}>
          <div
            class="flex items-center gap-1"
            title={`input  ${props.inputLevel.toFixed(2)} (${inputLevelDb(props.inputLevel)} dB)${props.activeInputDevice ? ` · ${props.activeInputDevice}` : ""}`}
            aria-label="input level"
          >
            <span class="text-[9px] text-(--color-text-dim) font-mono uppercase tracking-wider leading-none">
              in
            </span>
            <div class="relative h-1.5 w-14 rounded-sm overflow-hidden bg-black/45">
              <div
                class="absolute inset-y-0 left-0"
                style={{
                  width: `${meterFillFraction(props.inputLevel) * 100}%`,
                  background: meterIsClipping(props.inputLevel)
                    ? "#ef4444"
                    : "linear-gradient(to right, #4ade80 0%, #4ade80 58%, #f0d061 78%, #ef4444 96%)",
                  transition: "width 70ms linear",
                }}
              />
            </div>
          </div>
        </Show>
        {/* Monitor (passthrough) toggle — copper when active. Lets a singer hear
            their own input through the DAW. Default OFF: on laptop speakers the
            mic can feed back into itself; use headphones. Sprint 575. */}
        <Show when={props.recordArmed || props.recording}>
          <button
            class="text-[9px] font-mono uppercase tracking-wider leading-none px-1 py-0.5 rounded-sm border transition-colors"
            classList={{
              "border-(--color-accent) text-(--color-accent-bright) bg-(--color-accent)/20":
                props.monitorEnabled,
              "border-(--color-border) text-(--color-text-dim)": !props.monitorEnabled,
              "animate-pulse": props.monitorActive,
            }}
            onClick={props.onToggleMonitor}
            title={
              props.monitorEnabled
                ? "Input monitoring ON — you hear your input through the output. Use headphones to avoid feedback. Click to mute monitoring."
                : "Input monitoring OFF — click to hear your input through the output. Warning: on laptop speakers the mic can feed back; use headphones."
            }
            aria-label="toggle input monitoring"
            aria-pressed={props.monitorEnabled}
          >
            Mon
          </button>
        </Show>
        <div class="flex items-center">
          <button
            class="transport-button"
            classList={{
              "transport-button-active": props.loopEnabled,
              "opacity-50 cursor-default": props.loopRegion == null,
              "animate-pulse": props.reRendering === true,
            }}
            onClick={props.onToggleLoop}
            disabled={props.loopRegion == null}
            title={
              props.loopRegion == null
                ? "drag on the ruler to set a loop region"
                : props.loopEnabled
                  ? "Looping on — click to disable (L)"
                  : "Looping off — click to enable (L)"
            }
          >
            {loopLabel()}
          </button>
          {/* Quick-set the loop region to common spans without dragging
              on the ruler. Always available — the buttons replace any
              existing loop region. "Bar" snaps to the playhead's current
              bar; "Song" spans the whole session. */}
          {(() => {
            const bpb = () => props.beatsPerBar;
            const setBar = () => {
              const cur = props.positionBeats;
              const startBeat = Math.floor(cur / bpb()) * bpb();
              props.onSetLoop(startBeat, startBeat + bpb());
            };
            const setSong = () => {
              if (props.totalBeats > 0) props.onSetLoop(0, props.totalBeats);
            };
            const chip = "px-1.5 py-1 ml-0.5 rounded text-[10px] text-(--color-text-dim) hover:bg-(--color-panel-hi) hover:text-(--color-text) leading-none font-mono uppercase tracking-wider border border-(--color-border)/40 hover:border-(--color-border)";
            return (
              <>
                <button class={chip} onClick={setBar} title="set loop to the current bar (playhead's bar)" aria-label="set loop to current bar">Bar</button>
                <button class={chip} onClick={setSong} title="set loop to the whole song" aria-label="set loop to whole song">Song</button>
              </>
            );
          })()}
          <Show when={props.loopRegion != null}>
            {(_r) => {
              const r = () => props.loopRegion!;
              const len = () => r()[1] - r()[0];
              const bpb = () => props.beatsPerBar;
              const nudge = (dir: -1 | 1) => {
                const d = dir < 0 ? Math.max(-bpb(), -r()[0]) : bpb();
                props.onSetLoop(r()[0] + d, r()[1] + d);
              };
              const btn = "px-1 py-1 ml-0.5 rounded text-[10px] text-(--color-text-dim) hover:bg-(--color-panel-hi) hover:text-(--color-text) leading-none font-mono";
              return (
                <>
                  <button class={btn} onClick={() => nudge(-1)} title="move the loop region back one bar" aria-label="nudge loop back one bar">⟨</button>
                  <button class={btn} onClick={() => nudge(1)} title="move the loop region forward one bar" aria-label="nudge loop forward one bar">⟩</button>
                  <button class={btn} onClick={() => props.onSetLoop(r()[0], r()[0] + Math.max(0.25, len() / 2))} title="halve the loop region's length" aria-label="halve loop length">÷2</button>
                  <button class={btn} onClick={() => props.onSetLoop(r()[0], r()[1] + len())} title="double the loop region's length" aria-label="double loop length">×2</button>
                  <button
                    class={btn}
                    onClick={() => {
                      const snapStart = Math.floor(r()[0] / bpb()) * bpb();
                      const snapEnd = Math.max(snapStart + bpb(), Math.ceil(r()[1] / bpb()) * bpb());
                      props.onSetLoop(snapStart, snapEnd);
                    }}
                    title="snap loop edges to the nearest bar boundary"
                    aria-label="snap loop region to bar boundaries"
                  >⌖</button>
                  <button class={btn} onClick={props.onClearLoop} title="clear the loop region" aria-label="clear loop region">✕</button>
                  <span
                    class="px-1 ml-1 text-[10px] text-(--color-text-muted) font-mono tabular leading-none"
                    title="length of the loop region"
                  >
                    {loopLengthLabel()}
                  </span>
                </>
              );
            }}
          </Show>
        </div>
        <div class="flex items-center gap-1">
          <button
            class="transport-button"
            classList={{ "transport-button-active": props.metronomeEnabled }}
            onClick={props.onToggleMetronome}
            title={
              props.metronomeEnabled
                ? "Metronome on — click to disable"
                : "Metronome off — click to enable"
            }
          >
            Metro
          </button>
          <input
            type="range"
            min="0"
            max="1"
            step="0.05"
            value={props.metronomeVolume}
            onInput={(e) => props.onChangeMetronomeVolume(Number(e.currentTarget.value))}
            onDblClick={() => props.onChangeMetronomeVolume(0.5)}
            onContextMenu={(e) => {
              e.preventDefault();
              props.onChangeMetronomeVolume(0.5);
            }}
            class="w-16 accent-(--color-accent)"
            title={`metronome volume — ${Math.round(props.metronomeVolume * 100)}% (double-click or right-click to reset to 50%)`}
          />
        </div>
        <button
          class="transport-button"
          classList={{ "transport-button-active": props.followPlayhead }}
          onClick={props.onToggleFollowPlayhead}
          title={
            props.followPlayhead
              ? "Auto-scroll the arrangement to follow the playhead during playback (click to disable)"
              : "Follow disabled — playhead can scroll out of view (click to re-enable)"
          }
        >
          Follow
        </button>
        {/* Automation write arm (sprint 577) — red-tinted when armed, pulses
            while actually capturing (armed AND playing). When armed, dragging a
            fader / pan slider during playback records the gesture into that
            param's automation curve. */}
        <button
          class="transport-button"
          classList={{
            "border-(--color-record) text-(--color-record) bg-(--color-record)/15":
              props.automationWrite,
            "animate-pulse": props.automationWrite && props.state === "playing",
          }}
          onClick={props.onToggleAutomationWrite}
          title={
            props.automationWrite
              ? "Automation write ARMED — drag a fader or pan while playing to record it into automation (click to disarm)"
              : "Automation write off — click to arm, then drag a control during playback to record automation (touch-write)"
          }
          aria-pressed={props.automationWrite}
        >
          Auto
        </button>
        <div class="relative" ref={markersPopRef}>
          <button
            class="transport-button"
            classList={{ "transport-button-active": markersOpen() }}
            onClick={() => setMarkersOpen((v) => !v)}
            title="jump to a marker (1..9 / 0 = 10)"
          >
            Markers ▾
          </button>
          <Show when={markersOpen()}>
            <div class="absolute top-full left-0 mt-1 z-30 min-w-[200px] max-w-[280px] max-h-[60vh] overflow-y-auto rounded-md border border-(--color-border-strong) bg-(--color-surface) shadow-2xl py-1">
              <Show when={sortedMarkers().length > 0} fallback={
                <div class="px-3 py-2 text-xs text-(--color-text-muted)">
                  No markers yet — right-click the ruler to add one.
                </div>
              }>
                <For each={sortedMarkers()}>
                  {(m, i) => (
                    <button
                      class="w-full flex items-center gap-2 px-2.5 py-1 text-left text-xs text-(--color-text-dim) hover:bg-(--color-panel-hi) hover:text-(--color-text) transition-colors"
                      onClick={() => {
                        props.onSelectMarkerBar(m.bar);
                        setMarkersOpen(false);
                      }}
                    >
                      <span class="inline-block w-2 h-2 rounded-sm shrink-0"
                            style={{ "background-color": m.color ?? DEFAULT_MARKER_COLOR }} />
                      <span class="flex-1 truncate">{m.name}</span>
                      <span class="text-[10px] text-(--color-text-muted) font-mono tabular shrink-0">
                        bar {Math.round(m.bar) + 1}
                      </span>
                      <Show when={i() < 10}>
                        <span
                          class="text-[10px] text-(--color-text-muted) font-mono shrink-0 w-3 text-center"
                          title="number-key shortcut to jump here"
                        >
                          {i() === 9 ? "0" : i() + 1}
                        </span>
                      </Show>
                    </button>
                  )}
                </For>
                <button
                  class="w-full mt-1 px-2.5 py-1 text-left text-[10px] text-(--color-text-muted) hover:bg-red-900/30 hover:text-red-300 transition-colors border-t border-(--color-border)"
                  onClick={() => {
                    if (confirm(`Remove all ${sortedMarkers().length} markers?`)) {
                      props.onClearAllMarkers();
                      setMarkersOpen(false);
                    }
                  }}
                  title="remove every marker"
                >
                  Clear all markers
                </button>
              </Show>
            </div>
          </Show>
        </div>
      </div>

      <div class="flex items-center gap-2 ml-2">
        <div class="px-3 py-1.5 rounded bg-(--color-bg) border border-(--color-border) tabular text-sm font-mono leading-none flex items-center">
          <Show
            when={!posEditing()}
            fallback={
              <input
                class="w-16 bg-transparent border-b border-(--color-accent) outline-none text-(--color-text) text-sm font-mono tabular"
                value={posDraft()}
                ref={(el) => queueMicrotask(() => { el.focus(); el.select(); })}
                onInput={(e) => setPosDraft(e.currentTarget.value)}
                onBlur={commitPos}
                onKeyDown={(e) => {
                  if (e.key === "Enter") commitPos();
                  else if (e.key === "Escape") setPosEditing(false);
                  e.stopPropagation();
                }}
              />
            }
          >
            <button
              class="text-(--color-text) hover:text-(--color-accent-bright) cursor-text"
              onClick={startPosEdit}
              onContextMenu={(e) => {
                e.preventDefault();
                props.onSeekBeat(0);
              }}
              title="click to jump to a bar (e.g. 5 or 5.1) · right-click to rewind"
            >
              {formatBBT(props.positionBeats, props.beatsPerBar)}
            </button>
          </Show>
          <span class="text-(--color-text-muted) mx-1.5">/</span>
          <span class="text-(--color-text-dim)">
            {formatBBT(props.totalBeats, props.beatsPerBar)}
          </span>
        </div>

        {/* Beat-pulse dots — one tiny dot per beat in the bar, lit on the
            currently-playing beat. Cheap visual metronome for verifying
            tempo / time-signature feel at a glance. Hidden when stopped. */}
        <Show when={isPlaying()}>
          <div class="flex items-center gap-0.5 ml-1" title="current beat in the bar">
            <For each={Array.from({ length: props.beatsPerBar }, (_, i) => i)}>
              {(beatIdx) => {
                const live = () => {
                  const b = Math.floor(props.positionBeats) % props.beatsPerBar;
                  return b === beatIdx;
                };
                return (
                  <span
                    class="w-1.5 h-1.5 rounded-full transition-colors"
                    classList={{
                      "bg-(--color-accent-bright)": live(),
                      "bg-(--color-border)": !live(),
                    }}
                  />
                );
              }}
            </For>
          </div>
        </Show>

        <div class="flex items-center gap-1 ml-1">
          <Show
            when={!bpmEditing()}
            fallback={
              <input
                class="w-14 px-1.5 py-0.5 text-xs font-mono tabular bg-(--color-bg) border border-(--color-accent) rounded outline-none text-(--color-text)"
                type="number"
                min="20"
                max="300"
                step="0.5"
                autofocus
                value={bpmDraft()}
                onInput={(e) => setBpmDraft(e.currentTarget.value)}
                onBlur={commitBpm}
                onKeyDown={(e) => {
                  if (e.key === "Enter") commitBpm();
                  if (e.key === "Escape") cancelBpm();
                  e.stopPropagation();
                }}
              />
            }
          >
            <button
              class="px-1.5 py-1 rounded text-xs font-mono tabular text-(--color-text-dim) hover:bg-(--color-panel-hi) hover:text-(--color-text)"
              onClick={startBpmEdit}
              onContextMenu={onBpmContextMenu}
              onWheel={(e) => {
                e.preventDefault();
                const step = e.shiftKey ? 5 : 1;
                const dir = e.deltaY < 0 ? 1 : -1;
                props.onChangeBpm(Math.max(20, Math.min(300, props.bpm + dir * step)));
              }}
              title="click to edit · right-click for halve/double/round · scroll to nudge (shift = ±5)"
            >
              {props.bpm.toFixed(props.bpm % 1 === 0 ? 0 : 1)}{" "}
              <span class="text-[10px]">BPM</span>
            </button>
          </Show>
          <button
            class="px-1 py-0.5 rounded text-[10px] font-mono text-(--color-text-muted) hover:bg-(--color-panel-hi) hover:text-(--color-text)"
            onClick={(e) => {
              const step = e.shiftKey ? 5 : 1;
              props.onChangeBpm(Math.max(20, Math.min(300, props.bpm - step)));
            }}
            title="−1 (shift = −5)"
            aria-label="decrease BPM"
          >
            −
          </button>
          <button
            class="px-1 py-0.5 rounded text-[10px] font-mono text-(--color-text-muted) hover:bg-(--color-panel-hi) hover:text-(--color-text)"
            onClick={(e) => {
              const step = e.shiftKey ? 5 : 1;
              props.onChangeBpm(Math.max(20, Math.min(300, props.bpm + step)));
            }}
            title="+1 (shift = +5)"
            aria-label="increase BPM"
          >
            +
          </button>
          <button
            class="px-1.5 py-1 rounded text-[10px] font-mono uppercase tracking-wider text-(--color-text-muted) hover:bg-(--color-panel-hi) hover:text-(--color-text) active:bg-(--color-accent)/30 active:text-(--color-accent-bright)"
            onClick={tapTempo}
            title="tap repeatedly to set the tempo"
          >
            Tap
          </button>
          <div class="relative">
            <button
              class="px-1.5 py-1 rounded text-xs font-mono tabular text-(--color-text-dim) hover:bg-(--color-panel-hi) hover:text-(--color-text)"
              onClick={() => setTsOpen((o) => !o)}
              title="time signature"
            >
              {props.timeSignature[0]}/{props.timeSignature[1]}
            </button>
            <Show when={tsOpen()}>
              <div
                class="absolute top-full left-0 mt-1 z-50 bg-(--color-surface) border border-(--color-border-strong) rounded shadow-lg py-1 min-w-[5rem]"
                onMouseLeave={() => setTsOpen(false)}
              >
                {TIME_SIGS.map(([n, d]) => (
                  <button
                    class="w-full px-3 py-1 text-left text-xs font-mono hover:bg-(--color-panel-hi)"
                    classList={{
                      "text-(--color-accent) font-semibold":
                        n === props.timeSignature[0] &&
                        d === props.timeSignature[1],
                    }}
                    onClick={() => {
                      props.onChangeTimeSignature([n, d]);
                      setTsOpen(false);
                    }}
                  >
                    {n}/{d}
                  </button>
                ))}
              </div>
            </Show>
          </div>
          <div
            class="flex items-center gap-1.5 ml-1 font-mono text-(--color-text-muted) tabular"
            title={`swing ${Math.round(props.swing * 100)}% — delays off-beat 8ths (double-click to reset)`}
          >
            <span class="text-[10px] uppercase tracking-wider">Swing</span>
            <input
              type="range"
              min="0"
              max="1"
              step="0.01"
              value={props.swing}
              onInput={(e) => props.onChangeSwing(Number(e.currentTarget.value))}
              onDblClick={() => props.onChangeSwing(0)}
              onContextMenu={(e) => {
                e.preventDefault();
                props.onChangeSwing(0);
              }}
              class="w-16 h-1 accent-(--color-accent)"
            />
            <span class="w-7 text-right">{Math.round(props.swing * 100)}%</span>
          </div>
        </div>
      </div>

      <div class="ml-auto flex items-center gap-3 text-xs">
        <Meter l={props.level.l} r={props.level.r} />
        {/* Master mute indicator — only rendered while muted, so the
            transport bar isn't cluttered otherwise. Clickable: lets you
            un-mute from any view without opening the mixer. */}
        <Show when={props.masterMuted}>
          <button
            class="px-1.5 py-0.5 rounded text-[10px] font-mono uppercase tracking-wider bg-red-700/60 text-red-100 border border-red-500 hover:bg-red-600/70"
            onClick={() => props.onToggleMasterMute()}
            title="master output is muted — click to un-mute"
          >
            muted
          </button>
        </Show>
        <div
          class="flex items-center gap-1.5 font-mono text-(--color-text-muted) tabular"
          classList={{ "opacity-40": props.masterMuted || props.masterVolumeAutomated }}
          title={
            props.masterMuted
              ? "master is muted — volume value preserved for un-mute"
              : props.masterVolumeAutomated
                ? "master volume is automated — open the master automation panel to edit the curve"
                : `master volume ${props.masterVolume.toFixed(2)} (double-click to reset)`
          }
        >
          <span class="text-[10px] uppercase tracking-wider">Master</span>
          <input
            type="range"
            min="0"
            max="1.5"
            step="0.01"
            value={props.masterVolume}
            onInput={(e) => props.onChangeMasterVolume(Number(e.currentTarget.value))}
            onDblClick={() => props.onChangeMasterVolume(1.0)}
            onContextMenu={(e) => {
              e.preventDefault();
              props.onChangeMasterVolume(1.0);
            }}
            class="w-24 h-1 accent-(--color-accent)"
          />
          <span
            class="w-8 text-right"
            classList={{ "text-(--color-accent-bright)": props.masterVolumeAutomated && !props.masterMuted }}
          >
            {props.masterVolumeAutomated && !props.masterMuted ? "auto" : props.masterVolume.toFixed(2)}
          </span>
        </div>
        {/* Master pan — sprint 360. Compact slider + L42 / C / R37 readout
            mirroring the master strip's pan widget so the user can shift
            the bus balance from any view. Auto-dims when an automation
            curve overrides the static value (sprint 365 cohesion). */}
        <div
          class="flex items-center gap-1.5 font-mono text-(--color-text-muted) tabular"
          classList={{ "opacity-40": props.masterMuted || props.masterPanAutomated }}
          title={
            props.masterPanAutomated
              ? "master pan is automated — open the master automation panel to edit the curve"
              : `master pan ${props.masterPan.toFixed(2)} (double-click or right-click to centre)`
          }
        >
          <span class="text-[10px] uppercase tracking-wider">Pan</span>
          <input
            type="range"
            min="-1"
            max="1"
            step="0.01"
            value={props.masterPan}
            onInput={(e) => props.onChangeMasterPan(Number(e.currentTarget.value))}
            onDblClick={() => props.onChangeMasterPan(0)}
            onContextMenu={(e) => {
              e.preventDefault();
              props.onChangeMasterPan(0);
            }}
            class="w-16 h-1 accent-(--color-accent)"
          />
          <span
            class="w-7 text-right"
            classList={{ "text-(--color-accent-bright)": props.masterPanAutomated && !props.masterMuted }}
          >
            {props.masterPanAutomated && !props.masterMuted
              ? "auto"
              : props.masterPan === 0
                ? "C"
                : (props.masterPan < 0 ? "L" : "R") + Math.abs(props.masterPan * 100).toFixed(0)}
          </span>
        </div>
        <span class="w-px h-4 bg-(--color-border)" />
        <Show when={isPlaying()}>
          <span class="inline-block w-1.5 h-1.5 rounded-full bg-(--color-play) animate-pulse" />
        </Show>
        <span class="text-(--color-text-muted) uppercase tracking-wider">
          {props.state}
        </span>
      </div>
    </section>
  );
}

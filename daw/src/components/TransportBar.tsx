import { For, Show, createMemo, createSignal, onCleanup, type JSX } from "solid-js";
import { closeOnEscape } from "../escapeDismiss";
import { parseBarPosition } from "../barPosition";
import { menuItem, menuSeparator, openContextMenu, openContextMenuAt } from "../contextMenu";
import { formatBBT } from "../transport";
import type { Marker, PlayState } from "../types";
import type { InputDevice } from "../project";
import { meterFillFraction, meterIsClipping } from "../inputMeter";
import { formatBarsAndBeats, formatGainDb } from "../units";
import Meter, { METER_FILL_CLIPPING, METER_FILL_HORIZONTAL } from "./Meter";
import MasterOutputPopover from "./MasterOutputPopover";
import LoudnessReadout from "./LoudnessReadout";
import TransportOptionsPopover from "./TransportOptionsPopover";
import CpuMeter from "./CpuMeter";
import type { CpuReading } from "../audioSettings";
import UiIcon from "./UiIcon";
import { enterNumber } from "../choiceDialog";
import DecimalInput from "./DecimalInput";
import { createWindowWidth, transportItems } from "../windowLayout";
import { asHandler } from "../asHandler";

const DEFAULT_MARKER_COLOR = "var(--color-marker)";

/** `m:ss` elapsed-time label for the recording indicator. */
function formatElapsed(ms: number): string {
  const total = Math.floor(ms / 1000);
  const m = Math.floor(total / 60);
  const s = total % 60;
  return `${m}:${String(s).padStart(2, "0")}`;
}

/** Clamp a tempo change to the same 20..300 BPM window the +/- buttons
 *  use, and round to one decimal so we don't accumulate floating-point
 *  drift after repeated halve/double cycles. */
function clampTempo(next: number): number {
  const v = Math.max(20, Math.min(300, next));
  return Math.round(v * 10) / 10;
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
  /** What Space acts on: the target song or phrase, or a clip that plays by
   *  itself. */
  playbackTargetKind?: "phrase" | "song" | "clip";
  playbackTargetName?: string;
  phraseTargetAvailable?: boolean;
  /** The phrase the phrase side of the switch plays: the selected phrase,
   *  or the phrase that last played. */
  phraseTargetName?: string;
  onChoosePlaybackTarget?: (kind: "phrase" | "song") => void;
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
  /** Show the master volume curve, or start one. */
  onAutomateMasterVolume?: () => void;
  /** Show the master pan curve, or start one. */
  onAutomateMasterPan?: () => void;
  /** When true, the transport shows a "Master muted" pill so the
   *  silence is legible from views (arrangement / piano roll) that
   *  don't show the mixer's master strip. Click toggles the mute back
   *  off. */
  masterMuted: boolean;
  onToggleMasterMute: () => void;
  /** The number of master effects that are switched on. */
  masterFxCount?: number;
  /** Open the master's effects in the Track panel. */
  onOpenMasterEffects?: () => void;
  /** Global swing/shuffle amount, 0..1. */
  swing: number;
  /** Master output peak (linear) for the L/R channels. */
  level: { l: number; r: number };
  /** The CPU meter's reading. Without it the meter is left out. */
  cpu?: CpuReading;
  /** Open the Audio settings. */
  onOpenAudioSettings?: () => void;
  /** True while the mix check panel is open. */
  mixCheckOpen?: boolean;
  /** Open or close the mix check panel. Without it the button is left out. */
  onToggleMixCheck?: () => void;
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
  /** Automation-write armed (sprint 577). Shows the red Auto chip; when also
   *  playing, dragging a fader / pan records the gesture into automation. */
  automationWrite: boolean;
  onToggleAutomationWrite: () => void;
}

export default function TransportBar(props: Props): JSX.Element {
  const isPlaying = () => props.state === "playing";
  const windowWidth = createWindowWidth();
  const items = () => transportItems(windowWidth());
  const [bpmEditing, setBpmEditing] = createSignal(false);
  const [bpmDraft, setBpmDraft] = createSignal("");
  const [markersOpen, setMarkersOpen] = createSignal(false);

  // --- click-to-edit position (jump to bar / bar.beat) -------------------
  const [posEditing, setPosEditing] = createSignal(false);
  const [posDraft, setPosDraft] = createSignal("");
  function startPosEdit() {
    // Pre-fill the current bar (1-based) so a small tweak is one keystroke.
    const [bar = ""] = formatBBT(props.positionBeats, props.beatsPerBar).split(".");
    setPosDraft(bar);
    setPosEditing(true);
  }
  function commitPos() {
    const raw = posDraft().trim();
    setPosEditing(false);
    const beats = parseBarPosition(raw, props.beatsPerBar);
    if (beats != null) props.onSeekBeat(beats);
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
  // eslint-disable-next-line solid/reactivity -- closeOnEscape calls this accessor inside its own createEffect
  closeOnEscape(() => setMarkersOpen(false), markersOpen);
  window.addEventListener("pointerdown", onDocPointerDown, true);
  onCleanup(() => window.removeEventListener("pointerdown", onDocPointerDown, true));

  function startBpmEdit() {
    setBpmDraft(String(props.bpm));
    setBpmEditing(true);
  }
  const bpmDraftValid = () => {
    const n = Number(bpmDraft());
    return bpmDraft().trim() !== "" && Number.isFinite(n) && n >= 20 && n <= 300;
  };
  /** Enter keeps the field open while the tempo is out of range, so the
   *  range message stays readable. Leaving the field drops the draft. */
  function commitBpm(leaving: boolean) {
    if (bpmDraftValid()) props.onChangeBpm(Number(bpmDraft()));
    else if (!leaving) return;
    setBpmEditing(false);
  }
  function onBpmContextMenu(e: MouseEvent) {
    e.preventDefault();
    // The menu stays open a moment. Its rows act on the handler and tempo it opened with.
    const changeBpm = props.onChangeBpm;
    const bpmNow = props.bpm;
    const setBpmClamped = (next: number) => changeBpm(clampTempo(next));
    const isInt = Math.abs(bpmNow - Math.round(bpmNow)) < 1e-6;
    const half = bpmNow / 2;
    const double = bpmNow * 2;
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
      menuItem("Round to integer", () => setBpmClamped(Math.round(bpmNow)), {
        disabled: isInt,
        hint: isInt ? "(already integer)" : `→ ${Math.round(bpmNow)}`,
      }),
      menuSeparator,
      menuItem("Type a precise BPM…", asHandler(async () => {
        const bpm = await enterNumber({ title: "Set tempo", label: "BPM", value: bpmNow, min: 20, max: 300, step: .1, submitLabel: "Set BPM" });
        if (bpm != null) setBpmClamped(bpm);
      })),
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

  function openRecordMenu(event: MouseEvent) {
    event.preventDefault();
    props.onRefreshInputDevices();
    props.onRefreshMidiInputs();
    // The menu stays open a moment. Its rows act on the handlers it opened with.
    const changeCountIn = props.onChangeCountInBars;
    const selectInputDevice = props.onSelectInputDevice;
    const selectMidiInput = props.onSelectMidiInput;
    const countIn = (bars: 0 | 1 | 2, label: string) =>
      menuItem(label, () => changeCountIn(bars), {
        hint: props.countInBars === bars ? "✓" : undefined,
      });
    const deviceItems = props.inputDevices.length > 0
      ? props.inputDevices.map((device) => menuItem(
          device.is_default ? `${device.name}  (default)` : device.name,
          () => selectInputDevice(device.name),
          { hint: props.activeInputDevice === device.name ? "✓" : undefined },
        ))
      : [menuItem("No input devices found", () => {}, { disabled: true })];
    const midiItems = props.midiInputs.length > 0
      ? props.midiInputs.map((name) => menuItem(name, () => selectMidiInput(name), {
          hint: props.activeMidiInput === name ? "✓" : undefined,
        }))
      : [menuItem("No MIDI inputs found", () => {}, { disabled: true })];
    openContextMenu(event, [
      countIn(0, "Count-in: None"),
      countIn(1, "Count-in: 1 bar"),
      countIn(2, "Count-in: 2 bars"),
      menuSeparator,
      menuItem("Input device", () => {}, { disabled: true }),
      ...deviceItems,
      menuSeparator,
      menuItem("MIDI input", () => {}, { disabled: true }),
      ...midiItems,
    ]);
  }

  return (
    <section data-testid="transport-bar" class="flex h-10 min-w-0 shrink-0 items-center gap-1 overflow-visible border-b border-(--color-border) bg-(--color-surface) px-2">
      <Show when={props.onChoosePlaybackTarget}>
        <div role="group" aria-label={`Playback target: ${props.playbackTargetName ?? "Song"}`} class="flex shrink-0 items-center gap-0.5 rounded-md border border-(--color-border-strong) p-0.5 text-[10px]">
          <span class="px-1 text-(--color-text-muted)">Plays</span>
          <button class="toggle h-6 max-w-28 truncate rounded px-2" aria-label="Target song playback" aria-pressed={props.playbackTargetKind === "song"}
            title={props.playbackTargetKind === "song" ? `Space plays the song ${props.playbackTargetName ?? ""}` : "Make Space play the song"}
            onClick={() => props.onChoosePlaybackTarget?.("song")}>Song</button>
          <button class="toggle h-6 max-w-36 truncate rounded px-2" disabled={!props.phraseTargetAvailable} aria-label="Target phrase playback" aria-pressed={props.playbackTargetKind !== "song" && props.playbackTargetKind != null}
            title={props.playbackTargetKind === "song" ? "Make Space play the selected phrase" : `Space plays ${props.playbackTargetName ?? "the phrase"}`}
            onClick={() => props.onChoosePlaybackTarget?.("phrase")}>
            {props.playbackTargetKind === "phrase" || props.playbackTargetKind === "clip" ? props.playbackTargetName : (props.phraseTargetName ?? "Phrase")}
          </button>
        </div>
      </Show>
      <div class="flex shrink-0 items-center gap-0.5">
        <button
          class="grid h-7 w-7 place-items-center rounded-md text-(--color-text-dim) transition-colors hover:bg-(--color-panel)/70 hover:text-(--color-text) focus-visible:outline focus-visible:outline-2 focus-visible:outline-(--color-accent)"
          classList={{ "bg-(--color-play)/10 text-(--color-play)": isPlaying() }}
          onClick={() => props.onPlayStop()}
          aria-label={isPlaying() ? "Stop" : "Play"}
          title={isPlaying() ? "Stop (Space) — rewinds to the start" : "Play (Space)"}
        >
          <UiIcon name={isPlaying() ? "stop" : "play"} size={17} />
        </button>
        <button
          class="grid h-7 w-7 place-items-center rounded-md text-(--color-text-dim) transition-colors hover:bg-(--color-panel)/70 hover:text-(--color-text) focus-visible:outline focus-visible:outline-2 focus-visible:outline-(--color-accent) disabled:cursor-default disabled:opacity-25"
          classList={{
            "bg-(--color-accent)/12 text-(--color-accent-bright)": props.state === "paused",
          }}
          disabled={props.state === "stopped"}
          onClick={() => props.onPauseResume()}
          aria-label={props.state === "paused" ? "Resume" : "Pause"}
          title={
            props.state === "playing"
              ? "Pause — hold the playhead in place (P)"
              : props.state === "paused"
                ? "Resume (P)"
                : "Pause is only available during playback"
          }
        >
          <UiIcon name={props.state === "paused" ? "play" : "pause"} size={16} />
        </button>
        {/* Record — arms/captures the mic onto the armed track. Red while
            capturing, with an elapsed timer; a copper dot when merely armed. */}
        <button
          class="toggle relative flex h-7 min-w-7 items-center justify-center gap-1 rounded-md px-1.5"
          classList={{
            "animate-pulse": !!props.recording || !!props.countingIn,
            "text-(--color-danger)/70": props.recordArmed && !props.recording && !props.countingIn,
          }}
          data-tone={props.countingIn ? undefined : "record"}
          aria-pressed={!!props.recording || !!props.countingIn}
          onClick={() => props.onToggleRecord()}
          onContextMenu={openRecordMenu}
          title={
            props.countingIn
              ? "Counting in… — click to cancel"
              : props.recording
                ? "Stop recording — drops the take on the armed track"
                : props.recordArmed
                  ? `Record onto the armed track (from the playhead) · count-in ${props.countInBars === 0 ? "off" : props.countInBars + " bar" + (props.countInBars === 1 ? "" : "s")} · right-click to change`
                  : "Record — arm a track first (its header menu), or record onto the first track · right-click to set count-in"
          }
          aria-label={props.countingIn ? "Cancel count-in" : props.recording ? "stop recording" : "start recording"}
        >
          <UiIcon name="record" size={16} />
          <Show when={props.countingIn}>
            <span class="font-mono tabular text-(--color-accent-bright)">
              −{props.countInText}
            </span>
          </Show>
          <Show when={props.recording}>
            <span class="font-mono tabular text-(--color-danger)">{formatElapsed(props.recordElapsedMs)}</span>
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
            title={`Input level ${formatGainDb(props.inputLevel)}${props.activeInputDevice ? ` · ${props.activeInputDevice}` : ""}`}
            aria-label="input level"
          >
            <span class="text-[10px] text-(--color-text-dim) font-mono uppercase tracking-wider leading-none">
              in
            </span>
            <div class="relative h-1.5 w-14 rounded-sm overflow-hidden bg-(--color-meter-track)">
              <div
                class="absolute inset-y-0 left-0"
                style={{
                  width: `${meterFillFraction(props.inputLevel) * 100}%`,
                  background: meterIsClipping(props.inputLevel) ? METER_FILL_CLIPPING : METER_FILL_HORIZONTAL,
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
            class="toggle grid h-7 w-7 place-items-center rounded-md"
            classList={{ "animate-pulse": props.monitorActive }}
            onClick={() => props.onToggleMonitor()}
            title={
              props.monitorEnabled
                ? "Input monitoring ON — you hear your input through the output. Use headphones to avoid feedback. Click to mute monitoring."
                : "Input monitoring OFF — click to hear your input through the output. Warning: on laptop speakers the mic can feed back; use headphones."
            }
            aria-label="toggle input monitoring"
            aria-pressed={props.monitorEnabled}
          >
            <UiIcon name="monitor" size={15} />
          </button>
        </Show>
        <button
          class="toggle grid h-7 w-7 place-items-center rounded-md"
          classList={{ "animate-pulse": props.reRendering === true }}
          onClick={() => props.onToggleLoop()}
          disabled={props.loopRegion == null}
          aria-label={loopLabel()}
          aria-pressed={props.loopEnabled}
          title={
            props.loopRegion == null
              ? "set a loop region from Options or drag on the ruler"
              : props.loopEnabled
                ? "Looping on — click to disable (L)"
                : "Looping off — click to enable (L)"
          }
        >
          <UiIcon name="loop" size={16} />
        </button>
        <button
          class="toggle grid h-7 w-7 place-items-center rounded-md"
          onClick={() => props.onToggleMetronome()}
          aria-label="Metronome"
          aria-pressed={props.metronomeEnabled}
          title={props.metronomeEnabled ? "Metronome on — click to disable" : "Metronome off — click to enable"}
        >
          <UiIcon name="metronome" size={16} />
        </button>
        <div class="relative" ref={markersPopRef}>
          <button
            class="toggle grid h-7 w-7 place-items-center rounded-md"
            onClick={() => setMarkersOpen((v) => !v)}
            title="jump to a marker (1..9 / 0 = 10)"
            aria-label="Markers"
            aria-expanded={markersOpen()}
          >
            <UiIcon name="marker" size={15} />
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
                  class="w-full mt-1 px-2.5 py-1 text-left text-[10px] text-(--color-text-muted) hover:bg-(--color-danger-tint) hover:text-(--color-danger) transition-colors border-t border-(--color-border)"
                  onClick={() => {
                    props.onClearAllMarkers();
                    setMarkersOpen(false);
                  }}
                  title="remove every marker"
                >
                  Clear all markers
                </button>
              </Show>
            </div>
          </Show>
        </div>
        <Show when={props.automationWrite}>
          <button
            class="toggle h-6 rounded-md px-1.5 text-[10px] font-semibold uppercase tracking-wider"
            data-tone="record"
            aria-pressed="true"
            aria-label="Automation write"
            onClick={() => props.onToggleAutomationWrite()}
            title="Fader and pan moves during playback are recorded as automation. Click to stop recording them."
          >
            Auto
          </button>
        </Show>
        <TransportOptionsPopover
          compact
          state={props.state}
          positionBeats={props.positionBeats}
          totalBeats={props.totalBeats}
          beatsPerBar={props.beatsPerBar}
          bpm={props.bpm}
          loopRegion={props.loopRegion}
          metronomeVolume={props.metronomeVolume}
          followPlayhead={props.followPlayhead}
          automationWrite={props.automationWrite}
          swing={props.swing}
          onSetLoop={props.onSetLoop}
          onClearLoop={props.onClearLoop}
          onChangeMetronomeVolume={props.onChangeMetronomeVolume}
          onToggleFollowPlayhead={props.onToggleFollowPlayhead}
          onToggleAutomationWrite={props.onToggleAutomationWrite}
          onChangeSwing={props.onChangeSwing}
          onChangeBpm={props.onChangeBpm}
          onOpenAudioSettings={props.onOpenAudioSettings}
        />
      </div>

      <span class="mx-1 h-4 w-px shrink-0 bg-(--color-border)" aria-hidden="true" />
      <div class="flex min-w-0 shrink items-center gap-1">
        <div class="flex min-w-0 items-center font-mono text-[11px] leading-none tabular">
          <Show
            when={!posEditing()}
            fallback={
              <input
                class="w-14 border-b border-(--color-accent) bg-transparent font-mono text-[11px] text-(--color-text) outline-none tabular"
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
              class="cursor-text rounded px-1.5 py-1 text-(--color-text) hover:bg-(--color-panel)/55 hover:text-(--color-accent-bright)"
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
          <span class="mx-0.5 text-(--color-text-muted)" classList={{ hidden: !items().songLength }}>/</span>
          <span
            class="whitespace-nowrap text-(--color-text-muted)"
            classList={{ hidden: !items().songLength }}
            aria-label={props.playbackTargetKind === "phrase" ? "Phrase length" : props.playbackTargetKind === "clip" ? "Clip length" : "Song length"}
            title={props.playbackTargetKind === "phrase" ? "Phrase length" : props.playbackTargetKind === "clip" ? "Clip length" : "Song length"}
          >
            {formatBarsAndBeats(props.totalBeats, props.beatsPerBar)}
          </span>
          <span class="ml-1 whitespace-nowrap text-(--color-text-muted)" classList={{ hidden: !items().songLength }} aria-hidden="true">
            · {props.playbackTargetKind === "phrase" ? "phrase" : props.playbackTargetKind === "clip" ? "clip" : "song"}
          </span>
        </div>

        {/* Beat-pulse dots — one tiny dot per beat in the bar, lit on the
            currently-playing beat. Cheap visual metronome for verifying
            tempo / time-signature feel at a glance. Hidden when stopped. */}
        <Show when={isPlaying()}>
          <div class="ml-1 flex items-center gap-0.5" classList={{ hidden: !items().beatDots }} title="current beat in the bar">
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

        <div class="ml-1 flex shrink-0 items-center gap-0.5 whitespace-nowrap border-l border-(--color-border) pl-1">
          <Show
            when={!bpmEditing()}
            fallback={
              <span class="relative">
                <DecimalInput
                  class="w-12 rounded border bg-(--color-bg) px-1 py-0.5 font-mono text-[11px] text-(--color-text) outline-none tabular"
                  classList={{
                    "border-(--color-accent)": bpmDraftValid(),
                    "border-(--color-record)": !bpmDraftValid(),
                  }}
                  aria-label="Tempo in BPM"
                  aria-invalid={!bpmDraftValid()}
                  aria-describedby="transport-bpm-range"
                  min="20"
                  max="300"
                  step="0.5"
                  value={bpmDraft()}
                  ref={(el) => queueMicrotask(() => { el.focus(); el.select(); })}
                  onInput={(e) => setBpmDraft(e.currentTarget.value)}
                  onBlur={() => commitBpm(true)}
                  onKeyDown={(e) => {
                    if (e.key === "Enter") commitBpm(false);
                    if (e.key === "Escape") cancelBpm();
                    e.stopPropagation();
                  }}
                />
                <Show when={!bpmDraftValid()}>
                  <span
                    id="transport-bpm-range"
                    role="status"
                    class="absolute left-0 top-full z-50 mt-1 whitespace-nowrap rounded border border-(--color-border-strong) bg-(--color-surface) px-1.5 py-0.5 text-[10px] text-(--color-text)"
                  >
                    20 to 300 BPM
                  </span>
                </Show>
              </span>
            }
          >
            <button
              class="rounded px-1.5 py-1 font-mono text-[11px] text-(--color-text-dim) tabular hover:bg-(--color-panel)/70 hover:text-(--color-text)"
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
              <span class="text-[10px] text-(--color-text-muted)">BPM</span>
            </button>
          </Show>
          <button
            class="rounded px-1.5 py-1 font-mono text-[11px] text-(--color-text-dim) tabular hover:bg-(--color-panel)/70 hover:text-(--color-text)"
            onClick={(event) => {
              const rect = (event.currentTarget as HTMLElement).getBoundingClientRect();
              const changeTimeSignature = props.onChangeTimeSignature;
              openContextMenuAt(rect.left, rect.bottom + 4, TIME_SIGS.map(([n, d]) => {
                const current = n === props.timeSignature[0] && d === props.timeSignature[1];
                return menuItem(`${n}/${d}`, () => changeTimeSignature([n, d]), current ? { hint: "✓" } : undefined);
              }));
            }}
            aria-haspopup="menu"
            title="time signature"
          >
            {props.timeSignature[0]}/{props.timeSignature[1]}
          </button>
        </div>
      </div>

      <div class="ml-auto flex shrink-0 items-center gap-1 text-xs">
        <Show when={props.masterMuted}>
          <button
            class="toggle h-6 rounded-md px-1.5 text-[10px] font-semibold uppercase tracking-wider"
            aria-pressed="true"
            aria-label="Master muted"
            onClick={() => props.onToggleMasterMute()}
            title="The master output is muted. Click to unmute."
          >
            Master muted
          </button>
        </Show>
        <Show when={props.cpu}>
          {(cpu) => <div classList={{ hidden: !items().meter }}><CpuMeter reading={cpu()} onOpen={props.onOpenAudioSettings} /></div>}
        </Show>
        <div classList={{ hidden: !items().meter }}><Meter l={props.level.l} r={props.level.r} width={40} /></div>
        <div classList={{ hidden: !items().loudness }}><LoudnessReadout compact playing={isPlaying()} /></div>
        <Show when={props.onToggleMixCheck}>
          <button
            class="toggle rounded px-1.5 h-6 text-[11px] border border-(--color-border)"
            classList={{ hidden: !items().mixCheck }}
            aria-pressed={props.mixCheckOpen ?? false}
            aria-label="Mix check"
            title="Mix check: measure the whole song's loudness, peaks, tone and stereo"
            onClick={() => props.onToggleMixCheck?.()}
          >
            Check
          </button>
        </Show>
        <MasterOutputPopover
          compact
          volume={props.masterVolume}
          volumeAutomated={props.masterVolumeAutomated}
          pan={props.masterPan}
          panAutomated={props.masterPanAutomated}
          muted={props.masterMuted}
          onChangeVolume={props.onChangeMasterVolume}
          onChangePan={props.onChangeMasterPan}
          onToggleMute={props.onToggleMasterMute}
          effectCount={props.masterFxCount}
          onOpenEffects={props.onOpenMasterEffects}
          onAutomateVolume={props.onAutomateMasterVolume}
          onAutomatePan={props.onAutomateMasterPan}
        />
      </div>
    </section>
  );
}

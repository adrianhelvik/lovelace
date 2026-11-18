import { createMemo, type JSX } from "solid-js";

import type { Track } from "../types";
import { formatGainDb } from "../units";
import DecimalInput from "./DecimalInput";

interface Props {
  tracks: Track[];
  onBeginEdit: () => void;
  onChangeVolume: (trackId: number, volume: number) => void;
  onChangePan: (trackId: number, pan: number) => void;
  onChangeTranspose: (trackId: number, semitones: number) => void;
  onReset: (trackId: number) => void;
}

function sharedValue(values: readonly number[]): number | null {
  const first = values[0];
  if (first == null) return null;
  return values.every((value) => Math.abs(value - first) < 1e-6)
    ? first
    : null;
}

function panLabel(pan: number): string {
  if (Math.abs(pan) < 1e-6) return "C";
  return `${pan < 0 ? "L" : "R"}${Math.round(Math.abs(pan) * 100)}`;
}

function beginKeyboardRangeEdit(event: KeyboardEvent, begin: () => void) {
  if (
    [
      "ArrowLeft",
      "ArrowRight",
      "ArrowUp",
      "ArrowDown",
      "Home",
      "End",
      "PageUp",
      "PageDown",
    ].includes(event.key)
  ) {
    begin();
  }
}

/** The first progressively disclosed property surface for a track selection.
 * Mixed selections show their ambiguity before an edit; moving a control sets
 * one absolute value across the selection, matching the label in the panel. */
export default function TrackProperties(props: Props): JSX.Element {
  const targetId = () => props.tracks[0]?.id;
  const volume = createMemo(() =>
    sharedValue(props.tracks.map((track) => track.volume ?? 1)),
  );
  const pan = createMemo(() =>
    sharedValue(props.tracks.map((track) => track.pan ?? 0)),
  );
  const transpose = createMemo(() =>
    sharedValue(props.tracks.map((track) => track.transpose ?? 0)),
  );
  const representativeVolume = () => volume() ?? props.tracks[0]?.volume ?? 1;
  const representativePan = () => pan() ?? props.tracks[0]?.pan ?? 0;
  const volumeAutomated = () =>
    props.tracks.some((track) => (track.automation?.volume?.length ?? 0) >= 2);
  const panAutomated = () =>
    props.tracks.some((track) => (track.automation?.pan?.length ?? 0) >= 2);

  return (
    <section
      id="track-selection-properties"
      class="flex min-h-11 items-center gap-4 border-t border-(--color-border)/70 bg-(--color-panel)/55 px-3 py-1.5"
      aria-label="track properties"
    >
      <div class="min-w-[118px] max-w-[180px] shrink-0">
        <div class="truncate text-[11px] font-semibold text-(--color-text)">
          {props.tracks.length === 1
            ? props.tracks[0]!.name
            : `${props.tracks.length} tracks`}
        </div>
        <div class="text-[9px] text-(--color-text-muted)">
          {props.tracks.length > 1 ? "Absolute values" : "Track properties"}
        </div>
      </div>

      <label class="flex min-w-[190px] flex-1 items-center gap-2 text-[10px] text-(--color-text-muted)">
        <span
          classList={{ "text-(--color-accent-bright)": volumeAutomated() }}
          title={volumeAutomated() ? "automation overrides the static level" : undefined}
        >
          Level{volumeAutomated() ? " · auto" : ""}
        </span>
        <input
          type="range"
          min="0"
          max="1.5"
          step="0.01"
          value={representativeVolume()}
          aria-label="Selected track level"
          aria-valuetext={
            volume() == null
              ? "Mixed; moving sets every selected track"
              : formatGainDb(volume()!)
          }
          onKeyDown={(event) =>
            beginKeyboardRangeEdit(event, props.onBeginEdit)
          }
          onPointerDown={props.onBeginEdit}
          onInput={(event) => {
            const id = targetId();
            if (id != null) {
              props.onChangeVolume(id, Number(event.currentTarget.value));
            }
          }}
          onDblClick={() => {
            const id = targetId();
            if (id != null) props.onChangeVolume(id, 1);
          }}
          class="h-5 min-w-16 flex-1 accent-(--color-accent)"
          classList={{ "opacity-50": volumeAutomated() }}
          title={
            volumeAutomated()
              ? "Static level; automation currently controls playback"
              : "Double-click for unity"
          }
        />
        <output class="w-12 shrink-0 text-right font-mono tabular text-(--color-text-dim)">
          {volume() == null ? "Mixed" : formatGainDb(volume()!)}
        </output>
      </label>

      <label class="flex min-w-[170px] flex-1 items-center gap-2 text-[10px] text-(--color-text-muted)">
        <span
          classList={{ "text-(--color-accent-bright)": panAutomated() }}
          title={panAutomated() ? "automation overrides the static pan" : undefined}
        >
          Pan{panAutomated() ? " · auto" : ""}
        </span>
        <input
          type="range"
          min="-1"
          max="1"
          step="0.01"
          value={representativePan()}
          aria-label="Selected track pan"
          aria-valuetext={
            pan() == null
              ? "Mixed; moving sets every selected track"
              : panLabel(pan()!)
          }
          onKeyDown={(event) =>
            beginKeyboardRangeEdit(event, props.onBeginEdit)
          }
          onPointerDown={props.onBeginEdit}
          onInput={(event) => {
            const id = targetId();
            if (id != null) props.onChangePan(id, Number(event.currentTarget.value));
          }}
          onDblClick={() => {
            const id = targetId();
            if (id != null) props.onChangePan(id, 0);
          }}
          class="h-5 min-w-16 flex-1 accent-(--color-accent)"
          classList={{ "opacity-50": panAutomated() }}
          title={
            panAutomated()
              ? "Static pan; automation currently controls playback"
              : "Double-click to centre"
          }
        />
        <output class="w-10 shrink-0 text-right font-mono tabular text-(--color-text-dim)">
          {pan() == null ? "Mixed" : panLabel(pan()!)}
        </output>
      </label>

      <label class="flex shrink-0 items-center gap-2 text-[10px] text-(--color-text-muted)">
        <span>Transpose</span>
        <DecimalInput

          min="-48"
          max="48"
          step="1"
          value={transpose() ?? ""}
          placeholder="Mixed"
          aria-label="Selected track transpose"
          onChange={(event) => {
            const id = targetId();
            const raw = event.currentTarget.value.trim();
            if (raw === "") return;
            const value = Number(raw);
            if (id != null && Number.isFinite(value)) {
              props.onChangeTranspose(id, value);
            }
          }}
          class="h-7 w-16 rounded border border-(--color-border) bg-(--color-bg) px-1.5 text-right font-mono text-[10px] tabular text-(--color-text) outline-none focus:border-(--color-accent)"
        />
        <span class="text-[9px]">st</span>
      </label>

      <button
        class="h-7 shrink-0 rounded border border-(--color-border) px-2 text-[10px] text-(--color-text-muted) hover:border-(--color-border-strong) hover:bg-(--color-panel-hi) hover:text-(--color-text)"
        onClick={() => {
          const id = targetId();
          if (id != null) props.onReset(id);
        }}
        title="reset selected tracks to unity level, centre pan, and zero transpose"
      >
        Reset
      </button>
    </section>
  );
}

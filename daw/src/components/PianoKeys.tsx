import { For, type JSX } from "solid-js";

const PITCH_CLASSES = [
  "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
] as const;

export function midiToName(midi: number): string {
  const octave = Math.floor(midi / 12) - 1;
  const pc = ((midi % 12) + 12) % 12;
  return `${PITCH_CLASSES[pc]}${octave}`;
}

export function isBlackKey(midi: number): boolean {
  const pc = ((midi % 12) + 12) % 12;
  return [1, 3, 6, 8, 10].includes(pc);
}

interface Props {
  minPitch: number;
  maxPitch: number;
  rowHeight: number;
  heightForPitch?: (pitch: number) => number;
  width: number;
  highlightedPitch?: number | null;
  /** Root pitch class (0..11) of the active scale, or null for chromatic. */
  scaleRootPc?: number | null;
  /** Returns true if a MIDI pitch is in the active scale. When omitted every
   *  pitch is treated as in-scale. */
  inScale?: (midi: number) => boolean;
  /** Custom label per MIDI pitch — overrides the note-name display for matching
   *  pitches and tints the row to mark it as a "named lane" (used by the drum
   *  view to show "Kick", "Snare", … instead of "C2", "D2", …). */
  labelOverride?: Record<number, string>;
  /** Right-click handler for a pitch row. The piano-roll wires this to open a
   *  per-pitch menu (select/mute/clear/fill across the clip). When omitted,
   *  rows behave as plain labels (browser context menu suppressed). */
  onPitchContextMenu?: (pitch: number, e: MouseEvent) => void;
  /** Left-press on a key row — the piano-roll voices that pitch through its
   *  preview synth (click-to-audition, sprint 587). */
  onKeyPress?: (pitch: number) => void;
  /** Pointer entering a key row (used for the press-and-drag gliss — the roll
   *  only acts on it while a key press is active). */
  onKeyGliss?: (pitch: number) => void;
  /** Pitches that are currently sounding (the piano-roll derives this from
   *  the playhead position + clip notes during playback). These rows get a
   *  bright accent tint — the visual feedback every other DAW shows on the
   *  on-screen keys while a clip is playing. */
  playingPitches?: ReadonlySet<number>;
}

export default function PianoKeys(props: Props): JSX.Element {
  const pitches = () => {
    const arr: number[] = [];
    for (let p = props.maxPitch; p >= props.minPitch; p--) arr.push(p);
    return arr;
  };
  const inScale = (p: number) => (props.inScale ? props.inScale(p) : true);
  const isRoot = (p: number) =>
    props.scaleRootPc != null && ((p % 12) + 12) % 12 === props.scaleRootPc;

  return (
    <div
      class="shrink-0 sticky left-0 z-10 bg-(--color-surface) border-r border-(--color-border-strong)"
      style={{ width: `${props.width}px` }}
    >
      <For each={pitches()}>
        {(p) => {
          const black = isBlackKey(p);
          const isC = p % 12 === 0;
          const highlighted = props.highlightedPitch === p;
          const playing = props.playingPitches?.has(p) ?? false;
          const out = !inScale(p);
          const root = isRoot(p);
          const drumLabel = props.labelOverride?.[p];
          const hasDrum = drumLabel != null;
          return (
            <div
              class="flex items-center justify-end px-2 border-b border-(--color-border) text-[10px] font-mono select-none cursor-pointer"
              onContextMenu={(e) => props.onPitchContextMenu?.(p, e)}
              onPointerDown={(e) => {
                if (e.button === 0) {
                  e.preventDefault();
                  props.onKeyPress?.(p);
                }
              }}
              onPointerEnter={() => props.onKeyGliss?.(p)}
              classList={{
                "bg-(--color-bg)": !black && !root && !hasDrum && !playing,
                "bg-(--color-panel)": black && !root && !hasDrum && !playing,
                "bg-(--color-accent)/25": root && !hasDrum && !playing,
                "bg-(--color-accent)/15": hasDrum && !highlighted && !playing,
                "bg-(--color-accent)/40": hasDrum && highlighted && !playing,
                // Playing rows take priority on the background tint — bright
                // accent so the sounding pitches pop against the keyboard.
                "bg-(--color-accent-bright)": playing,
                "text-(--color-text-dim)": !black && !highlighted && !root && !hasDrum && !playing,
                "text-(--color-text-muted)": black && !highlighted && !root && !hasDrum && !playing,
                "text-(--color-accent)": highlighted && !hasDrum && !playing,
                "text-(--color-accent-bright)": (root && !highlighted) || (hasDrum && !playing),
                "text-(--color-on-accent)": playing, // dark text on bright background
                "border-b-(--color-border-strong)": isC,
                "opacity-40": out && !highlighted && !hasDrum && !playing,
              }}
              style={{ height: `${props.heightForPitch?.(p) ?? props.rowHeight}px` }}
            >
              <span classList={{ "font-semibold": isC || root || hasDrum || playing }}>
                {drumLabel ?? midiToName(p)}
              </span>
            </div>
          );
        }}
      </For>
    </div>
  );
}

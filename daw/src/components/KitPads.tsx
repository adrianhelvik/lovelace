import { For, Show, createSignal, type JSX } from "solid-js";

import { addFilePad, addPad, fileOnPad, isKit, nextFreePitch, padAudition, padFileName, padLabel, pitchName, printKit, removePad, updatePad, type Kit, type Pad } from "../kit";
import { draggedAudioFile, dragHasAudioFile } from "../fileBrowser";
import { pickSampleFile } from "../project";
import { INSTRUMENT_PRESETS, loadUserPresets } from "../presets";
import { formatPan } from "../units";
import InstrumentLibrary from "./InstrumentLibrary";
import UiIcon from "./UiIcon";

interface Props {
  kit: Kit;
  /** Write the kit's text. `discrete` makes the change its own undo step. */
  onChange: (expression: string, discrete: boolean) => void;
  /** Play a sound's text once. */
  onAudition?: (expression: string) => void;
  auditionSource?: string;
  /** Ask for an audio file for a pad. The system's file dialog when not
   *  given. */
  onPickFile?: () => Promise<string | null>;
  /** Extra controls for a pad, at the end of its sound's row, such as what
   *  the pad ducks. */
  padControls?: (pad: Pad) => JSX.Element;
}

/** The library category of single drum sounds, where a pad's picker opens. */
const DRUM_SOUNDS = "Synth Drums";

/** True for a sound that is a whole kit, which cannot be the sound of one pad. */
const isWholeKit = (expression: string) => isKit(expression) || /^\s*drum_kit\s*\(/.test(expression);

/** The name of a pad's file, the library name of its sound, or the sound's
 *  text. */
function soundName(sound: string): string {
  const file = padFileName(sound);
  if (file != null) return file;
  const preset = [...loadUserPresets(), ...INSTRUMENT_PRESETS].find((p) => p.expression.trim() === sound.trim());
  return preset?.name ?? sound;
}

/** The pads of a kit as a list: name, sound, level and pan of each, and a
 *  button that adds a pad on the next free row. */
export default function KitPads(props: Props): JSX.Element {
  /** The pitch whose sound the picker changes, or "new" for a new pad. */
  const [picking, setPicking] = createSignal<number | "new" | null>(null);
  /** The pad a dragged file is over. */
  const [dropPitch, setDropPitch] = createSignal<number | null>(null);
  const write = (kit: Kit, discrete = true) => props.onChange(printKit(kit), discrete);
  let list: HTMLUListElement | undefined;
  /** Remove a pad. Its button goes with it, so the list keeps the focus, and
   *  the panel's own keys, such as undo, still reach the panel. */
  function remove(pad: Pad) {
    list?.focus();
    write(removePad(props.kit, pad.pitch));
  }
  const play = (pad: Pad) => props.onAudition?.(padAudition(pad));

  function pick(sound: string, name: string) {
    const target = picking();
    setPicking(null);
    let pitch: number | null = null;
    if (target === "new") {
      const next = addPad(props.kit, name, sound);
      pitch = next.pads.find((p) => !props.kit.pads.some((old) => old.pitch === p.pitch))?.pitch ?? null;
      write(next);
    } else if (target != null) {
      pitch = target;
      write(updatePad(props.kit, target, { sound }));
    }
    // Keep the pad in view, with focus on its sound, so the panel does not jump.
    queueMicrotask(() => {
      const row = pitch == null ? null : list?.querySelector<HTMLElement>(`[data-pad-pitch="${pitch}"]`);
      if (!row) { list?.focus({ preventScroll: true }); return; }
      row.querySelector<HTMLElement>("[data-pad-sound]")?.focus({ preventScroll: true });
      row.scrollIntoView?.({ block: "nearest" });
    });
  }

  /** Put the audio file at `path` on the pad on `pitch`, or on a new pad. */
  function placeFile(target: number | "new", path: string) {
    setPicking(null);
    if (target === "new") write(addFilePad(props.kit, path));
    else write(fileOnPad(props.kit, target, path));
  }

  async function pickFile() {
    const target = picking();
    if (target == null) return;
    const path = await (props.onPickFile ?? pickSampleFile)();
    if (path) placeFile(target, path);
  }

  const Picker = () => (
    <div class="flex h-[min(420px,60dvh)] flex-col overflow-hidden rounded-lg border border-(--color-border)"
      ref={(element) => queueMicrotask(() => element.scrollIntoView?.({ block: "nearest" }))}>
      <button class="shrink-0 border-b border-(--color-border) px-3 py-1.5 text-left text-[11px] text-(--color-text-dim) hover:bg-(--color-hover) hover:text-(--color-text)"
        title="Play an audio file on the pad. You can also drag a file from the Files tab onto a pad."
        onClick={() => void pickFile()}>
        From a file…
      </button>
      <InstrumentLibrary embedded="browser" currentExpression="" trackName="Pad" trackColor="var(--color-drums)"
        startCategory={DRUM_SOUNDS} leaveOut={(preset) => isWholeKit(preset.expression)}
        onClose={() => setPicking(null)} onAudition={props.onAudition} auditionSource={props.auditionSource}
        onSelect={(expression, name) => pick(expression, name)} onTweakInstrument={() => {}} />
    </div>
  );

  return (
    <div class="flex flex-col gap-1.5">
      <p class="text-[11px] text-(--color-text-muted)">Each pad plays its own sound on its row of the phrase.</p>
      <ul ref={list} tabIndex={-1} class="flex flex-col gap-1 outline-none" aria-label="Pads">
        <For each={props.kit.pads}>
          {(pad) => (
            <li class="flex flex-col gap-1 rounded border border-(--color-border) bg-(--color-bg)/60 px-2 py-1.5" data-pad-pitch={pad.pitch}
              classList={{ "ring-1 ring-(--color-accent)": dropPitch() === pad.pitch }}
              onDragOver={(event) => {
                if (!dragHasAudioFile(event.dataTransfer)) return;
                event.preventDefault();
                event.stopPropagation();
                if (event.dataTransfer) event.dataTransfer.dropEffect = "copy";
                setDropPitch(pad.pitch);
              }}
              onDragLeave={(event) => { if (!event.currentTarget.contains(event.relatedTarget as Node | null)) setDropPitch(null); }}
              onDrop={(event) => {
                const path = draggedAudioFile(event.dataTransfer);
                setDropPitch(null);
                if (path == null) return;
                event.preventDefault();
                event.stopPropagation();
                placeFile(pad.pitch, path);
              }}>
              <div class="flex min-w-0 items-center gap-1.5">
                <span class="w-8 shrink-0 font-mono text-[10px] text-(--color-text-muted)">{pitchName(pad.pitch)}</span>
                <button class="icon-button h-6 w-6 shrink-0" aria-label={`Play ${padLabel(pad)}`} title="Play the pad" disabled={!props.onAudition}
                  onClick={() => play(pad)}>
                  <UiIcon name="play" size={12} />
                </button>
                <input class="min-w-0 flex-1 rounded border border-transparent bg-transparent px-1 py-0.5 text-xs font-medium text-(--color-text) outline-none hover:border-(--color-border) focus:border-(--color-accent)"
                  aria-label={`Name of the pad on ${pitchName(pad.pitch)}`} value={pad.name} placeholder={pitchName(pad.pitch)}
                  onChange={(e) => {
                    const label = e.currentTarget.getAttribute("aria-label");
                    const kept = document.activeElement === e.currentTarget;
                    write(updatePad(props.kit, pad.pitch, { name: e.currentTarget.value.trim() }));
                    // The list redraws, so the focus goes back to the same field.
                    if (kept && label) queueMicrotask(() => list?.querySelector<HTMLInputElement>(`[aria-label="${label}"]`)?.focus());
                  }}
                  onKeyDown={(e) => { if (e.key === "Enter") e.currentTarget.dispatchEvent(new Event("change", { bubbles: true })); }} />
                <button class="icon-button h-6 w-6 shrink-0" aria-label={`Remove ${padLabel(pad)}`} title="Remove the pad"
                  onClick={() => remove(pad)}>
                  <UiIcon name="close" size={12} />
                </button>
              </div>
              <div class="flex min-w-0 flex-wrap items-center gap-1.5 pl-9.5">
                <button class="chip-button hover:chip-button-hover min-w-0 max-w-full truncate text-[11px]" data-pad-sound aria-label={`Change the sound of ${padLabel(pad)}`}
                  aria-pressed={picking() === pad.pitch} title={pad.sound} onClick={() => setPicking((p) => (p === pad.pitch ? null : pad.pitch))}>
                  {soundName(pad.sound)}
                </button>
                <Show when={props.padControls}>
                  {(controls) => <div class="ml-auto flex min-w-0 flex-wrap items-center justify-end gap-1">{controls()(pad)}</div>}
                </Show>
              </div>
              <div class="grid grid-cols-[2.5rem_1fr_3rem] items-center gap-x-1.5 gap-y-0.5 pl-9.5 text-[10px] text-(--color-text-muted)">
                <span>Level</span>
                <input type="range" class="h-1 min-w-0 accent-(--color-accent)" min="-24" max="6" step="0.5" aria-label={`Level of ${padLabel(pad)}`}
                  value={Number.isFinite(pad.levelDb) ? pad.levelDb : -24}
                  onInput={(e) => write(updatePad(props.kit, pad.pitch, { levelDb: Number(e.currentTarget.value) }), false)} />
                <span class="tabular text-right">{Number.isFinite(pad.levelDb) ? `${pad.levelDb > 0 ? "+" : ""}${pad.levelDb.toFixed(1)} dB` : "Off"}</span>
                <span>Pan</span>
                <input type="range" class="h-1 min-w-0 accent-(--color-accent)" min="-1" max="1" step="0.05" aria-label={`Pan of ${padLabel(pad)}`} value={pad.pan}
                  onInput={(e) => write(updatePad(props.kit, pad.pitch, { pan: Number(e.currentTarget.value) }), false)} />
                <span class="tabular text-right">{formatPan(pad.pan)}</span>
              </div>
              <Show when={picking() === pad.pitch}><Picker /></Show>
            </li>
          )}
        </For>
      </ul>
      <Show when={nextFreePitch(props.kit) != null}>
        <button class="self-start rounded border border-dashed border-(--color-border) px-2 py-1 text-[11px] text-(--color-text-muted) hover:bg-(--color-hover) hover:text-(--color-text)"
          aria-pressed={picking() === "new"} onClick={() => setPicking((p) => (p === "new" ? null : "new"))}>
          + Add pad
        </button>
      </Show>
      <Show when={picking() === "new"}>
        <p class="text-[11px] text-(--color-text-muted)">Choose the new pad's sound. It goes on the next free row.</p>
        <Picker />
      </Show>
    </div>
  );
}

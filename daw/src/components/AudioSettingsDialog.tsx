import { For, Show, createEffect, on, onMount, type JSX } from "solid-js";

import {
  RECORD_OFFSET_RANGE,
  bufferLabel,
  formatRate,
  latencyLabel,
  type AudioSettingsApi,
} from "../audioSettings";
import { closeOnEscape } from "../escapeDismiss";
import type { InputDevice } from "../project";
import { parseDecimal } from "../units";
import DecimalInput from "./DecimalInput";
import UiIcon from "./UiIcon";

interface Props {
  audio: AudioSettingsApi;
  inputDevices: InputDevice[];
  /** The input recording uses, or null for the system input. */
  inputDevice: string | null;
  onSelectInputDevice: (name: string | null) => void;
  onClose: () => void;
}

const SYSTEM = "";

/** The Audio settings: the output and its sample rate and buffer, the input
 *  recording uses, the latency the system reports, and the Record offset. A
 *  change takes effect at once. */
export default function AudioSettingsDialog(props: Props): JSX.Element {
  closeOnEscape(() => props.onClose());
  onMount(() => void props.audio.refresh(props.inputDevice));
  createEffect(on(() => props.inputDevice, (device) => void props.audio.refresh(device), { defer: true }));

  const status = () => props.audio.status();
  const settings = () => status().settings;
  const playing = () => props.audio.devices().find((d) => d.name === status().device);
  const systemOutput = () => props.audio.devices().find((d) => d.isDefault)?.name;
  const rate = () => status().sampleRate || playing()?.currentRate || 44_100;

  const label = "text-[10px] font-medium uppercase tracking-wider text-(--color-text-muted)";
  const select = "w-full rounded border border-(--color-border) bg-(--color-bg) px-2 py-1.5 text-xs text-(--color-text) outline-none focus:border-(--color-accent)";
  const field = "w-16 rounded border border-(--color-border) bg-(--color-bg) px-1.5 py-1 text-right font-mono text-xs text-(--color-text) outline-none focus:border-(--color-accent)";

  return (
    <div
      class="absolute inset-0 z-50 flex items-start justify-center bg-(--color-scrim) backdrop-blur-sm px-4 pb-4 pt-[min(8vh,72px)]"
      onClick={() => props.onClose()}
      role="dialog"
      aria-modal="true"
      aria-labelledby="audio-dialog-title"
    >
      <div
        class="flex max-h-[calc(100vh-min(8vh,72px)-1rem)] w-full max-w-[460px] flex-col overflow-hidden rounded-lg border border-(--color-border-strong) bg-(--color-surface) shadow-2xl"
        onClick={(event) => event.stopPropagation()}
      >
        <header class="flex shrink-0 items-center border-b border-(--color-border) px-5 py-3">
          <h2 id="audio-dialog-title" class="text-sm font-semibold">Audio</h2>
          <button class="icon-button ml-auto grid h-6 w-6 place-items-center rounded" onClick={() => props.onClose()} aria-label="Close Audio settings (Esc)">
            <UiIcon name="close" size={14} />
          </button>
        </header>

        <div class="flex flex-col gap-4 overflow-y-auto p-5 text-xs">
          <Show when={status().missing}>
            {(name) => (
              <p class="rounded-md border border-(--color-warning)/50 bg-(--color-warning)/10 px-3 py-2 text-(--color-text)" role="status">
                The output {name()} is gone. Lovelace plays through the system output until it is back.
              </p>
            )}
          </Show>
          <Show when={status().error}>
            {(error) => <p class="rounded-md border border-(--color-danger)/50 bg-(--color-danger)/10 px-3 py-2 text-(--color-text)" role="alert">{error()}</p>}
          </Show>

          <section class="flex flex-col gap-1.5">
            <label class={label} for="audio-output">Output</label>
            <select id="audio-output" class={select} value={settings().outputDevice ?? SYSTEM}
              onChange={(event) => void props.audio.apply({ outputDevice: event.currentTarget.value || null })}>
              <option value={SYSTEM}>System output{systemOutput() ? ` (${systemOutput()})` : ""}</option>
              <For each={props.audio.devices()}>{(device) => <option value={device.name}>{device.name}</option>}</For>
              <Show when={status().missing}>{(name) => <option value={name()}>{name()} (not connected)</option>}</Show>
            </select>
          </section>

          <div class="grid grid-cols-2 gap-3">
            <section class="flex flex-col gap-1.5">
              <label class={label} for="audio-rate">Sample rate</label>
              <select id="audio-rate" class={select} value={String(settings().sampleRate ?? SYSTEM)}
                onChange={(event) => void props.audio.apply({ sampleRate: event.currentTarget.value ? Number(event.currentTarget.value) : null })}>
                <option value={SYSTEM}>As the output runs{playing() ? ` (${formatRate(playing()!.currentRate)})` : ""}</option>
                <For each={playing()?.sampleRates ?? []}>{(hz) => <option value={String(hz)}>{formatRate(hz)}</option>}</For>
              </select>
            </section>
            <section class="flex flex-col gap-1.5">
              <label class={label} for="audio-buffer">Buffer</label>
              <select id="audio-buffer" class={select} value={String(settings().bufferFrames ?? SYSTEM)}
                onChange={(event) => void props.audio.apply({ bufferFrames: event.currentTarget.value ? Number(event.currentTarget.value) : null })}>
                <option value={SYSTEM}>As the output has it{status().bufferFrames && settings().bufferFrames == null ? ` (${status().bufferFrames})` : ""}</option>
                <For each={playing()?.bufferSizes ?? []}>{(frames) => <option value={String(frames)}>{bufferLabel(frames, rate())}</option>}</For>
              </select>
            </section>
          </div>
          <Show when={status().mixRate !== rate()}>
            <p class="-mt-2 text-[11px] text-(--color-text-muted)">
              Lovelace mixes at {formatRate(status().mixRate)}. The output converts it to {formatRate(rate())}.
            </p>
          </Show>

          <section class="flex flex-col gap-1.5">
            <label class={label} for="audio-input">Input</label>
            <select id="audio-input" class={select} value={props.inputDevice ?? SYSTEM}
              onChange={(event) => props.onSelectInputDevice(event.currentTarget.value || null)}>
              <option value={SYSTEM}>System input</option>
              <For each={props.inputDevices}>{(device) => <option value={device.name}>{device.name}</option>}</For>
            </select>
          </section>

          <section class="flex flex-col gap-1.5" aria-labelledby="audio-latency">
            <h3 id="audio-latency" class={label}>Latency</h3>
            <dl class="grid grid-cols-3 gap-2 rounded-md border border-(--color-border) bg-(--color-bg)/60 px-3 py-2">
              <div>
                <dt class="text-[10px] uppercase tracking-wider text-(--color-text-muted)">Output</dt>
                <dd class="font-mono text-(--color-text)">{latencyLabel(status().outputLatencyMs)}</dd>
              </div>
              <div>
                <dt class="text-[10px] uppercase tracking-wider text-(--color-text-muted)">Input</dt>
                <dd class="font-mono text-(--color-text)">{latencyLabel(props.audio.inputLatencyMs())}</dd>
              </div>
              <label class="flex flex-col">
                <span class="text-[10px] uppercase tracking-wider text-(--color-text-muted)">Record offset</span>
                <span class="flex items-center gap-1">
                  <DecimalInput class={field} aria-label="Record offset in ms" value={settings().recordOffsetMs}
                    min={RECORD_OFFSET_RANGE.min} max={RECORD_OFFSET_RANGE.max} step={0.5}
                    onChange={(event) => {
                      const value = parseDecimal(event.currentTarget.value);
                      if (!Number.isFinite(value)) return;
                      const clamped = Math.min(RECORD_OFFSET_RANGE.max, Math.max(RECORD_OFFSET_RANGE.min, value));
                      void props.audio.apply({ recordOffsetMs: clamped });
                    }} />
                  <span class="text-(--color-text-muted)">ms</span>
                </span>
              </label>
            </dl>
            <p class="text-[11px] text-(--color-text-muted)">
              A recorded take moves earlier by the output and input latency. If takes still land late, raise the Record offset.
            </p>
          </section>
        </div>

        <footer class="flex shrink-0 items-center justify-end gap-2 border-t border-(--color-border) px-5 py-3">
          <button class="rounded-md bg-(--color-accent)/20 px-3 py-1.5 text-xs font-medium text-(--color-accent-bright)" onClick={() => props.onClose()}>
            Done
          </button>
        </footer>
      </div>
    </div>
  );
}

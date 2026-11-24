import { failureReason } from "../failureReason";
import { For, Show, createEffect, createSignal, on, onMount, type JSX } from "solid-js";

import { closeOnEscape } from "../escapeDismiss";
import {
  EXPORT_FORMATS,
  EXPORT_RATES,
  maxRate,
  stemChoice,
  LOUDNESS_PRESETS,
  ceilingSentence,
  exportOptions,
  exportRange,
  loadExportSettings,
  reportRows,
  saveExportSettings,
  stemsSentence,
  type ExportReport,
  type ExportSettings,
  type LoudnessReport,
} from "../exportSettings";
import { fileName, reportExportFailure } from "../fileFeedback";
import { exportMix, exportStemsWithOptions, measureLoudness, pickExportPath, pickStemsFolder } from "../project";
import type { Session } from "../types";
import { formatDbNumber, formatDbtp, formatDecimal, formatLufs, parseDecimal } from "../units";
import DecimalInput from "./DecimalInput";
import UiIcon from "./UiIcon";

interface Props {
  session: Session;
  /** The loop region in beats, or null when none is set. */
  loopRegion: readonly [number, number] | null;
  projectName: string;
  /** Called with a short status line after a file was written. */
  onExported?: (label: string) => void;
  onClose: () => void;
}

interface Result {
  mix: ExportReport;
  stems: ExportReport[] | null;
  settings: ExportSettings;
}

const TARGET_RANGE = { min: -70, max: 0 };
const CEILING_RANGE = { min: -20, max: 0 };

const clamp = (value: number, range: { min: number; max: number }) => Math.min(range.max, Math.max(range.min, value));

export default function ExportDialog(props: Props): JSX.Element {
  closeOnEscape(() => props.onClose());

  const [settings, setSettings] = createSignal<ExportSettings>(loadExportSettings());
  const [busy, setBusy] = createSignal<"measuring" | "exporting" | null>(null);
  const [measured, setMeasured] = createSignal<LoudnessReport | null>(null);
  /** Why the last measurement failed, or null. */
  const [measureFailed, setMeasureFailed] = createSignal<string | null>(null);
  const [result, setResult] = createSignal<Result | null>(null);
  const update = (patch: Partial<ExportSettings>) => setSettings((current) => ({ ...current, ...patch }));
  createEffect(() => saveExportSettings(settings()));

  const hasLoop = () => exportRange("loop", props.loopRegion) != null;
  const scope = () => (hasLoop() ? settings().scope : "song");
  const range = () => exportRange(scope(), props.loopRegion);
  // A measurement belongs to one range of the song.
  createEffect(on(range, () => { setMeasured(null); setMeasureFailed(null); }, { defer: true }));

  const beatsPerBar = () => Math.max(1, props.session.time_signature[0]);
  const loopLabel = () => {
    const region = exportRange("loop", props.loopRegion);
    if (!region) return "";
    const bar = (beat: number) => formatDecimal(beat / beatsPerBar() + 1);
    return `bars ${bar(region[0])}–${bar(region[1])}`;
  };

  let exportButton: HTMLButtonElement | undefined;
  onMount(() => queueMicrotask(() => exportButton?.focus()));

  async function measure() {
    if (busy()) return;
    setBusy("measuring");
    setMeasureFailed(null);
    try {
      setMeasured(await measureLoudness(props.session, range()));
    } catch (error) {
      console.error("loudness measurement failed", error);
      setMeasured(null);
      setMeasureFailed(`Couldn't measure the song.${failureReason(error)}`);
    } finally {
      setBusy(null);
    }
  }

  async function runExport() {
    if (busy()) return;
    const chosen = settings();
    const exportedRange = range();
    const name = exportedRange ? `${props.projectName} (loop region)` : props.projectName;
    const path = await pickExportPath(name, chosen.format);
    if (!path) return;
    const wantsStems = chosen.stems && (chosen.stemTracks || chosen.stemBuses || chosen.stemGroups);
    const dir = wantsStems ? await pickStemsFolder() : null;
    if (wantsStems && !dir) return;

    setBusy("exporting");
    setResult(null);
    const options = exportOptions(chosen);
    try {
      const mix = await exportMix(props.session, path, exportedRange, options);
      setResult({ mix, stems: null, settings: chosen });
      props.onExported?.(`exported ${fileName(mix.path)}`);
      if (dir) {
        try {
          const stems = await exportStemsWithOptions(props.session, dir, options, stemChoice(chosen), exportedRange);
          setResult({ mix, stems, settings: chosen });
        } catch (error) {
          reportExportFailure("the stems", error);
        }
      }
    } catch (error) {
      reportExportFailure("the audio file", error);
    } finally {
      setBusy(null);
    }
  }

  const label = "text-[10px] font-medium uppercase tracking-wider text-(--color-text-muted)";
  const option = "toggle rounded-md border border-(--color-border) px-2.5 py-1 text-xs";
  const field = "w-16 rounded border border-(--color-border) bg-(--color-bg) px-1.5 py-1 text-right font-mono text-xs text-(--color-text) outline-none focus:border-(--color-accent)";

  return (
    <div
      class="absolute inset-0 z-50 flex items-start justify-center bg-(--color-scrim) backdrop-blur-sm px-4 pb-4 pt-[min(8vh,72px)]"
      onClick={() => props.onClose()}
      role="dialog"
      aria-modal="true"
      aria-labelledby="export-dialog-title"
    >
      <div
        class="flex max-h-[calc(100vh-min(8vh,72px)-1rem)] w-full max-w-[520px] flex-col overflow-hidden rounded-lg border border-(--color-border-strong) bg-(--color-surface) shadow-2xl"
        onClick={(event) => event.stopPropagation()}
      >
        <header class="flex shrink-0 items-center border-b border-(--color-border) px-5 py-3">
          <h2 id="export-dialog-title" class="text-sm font-semibold">Export audio</h2>
          <button class="icon-button ml-auto grid h-6 w-6 place-items-center rounded" onClick={() => props.onClose()} aria-label="Close export (Esc)">
            <UiIcon name="close" size={14} />
          </button>
        </header>

        <div class="flex flex-col gap-4 overflow-y-auto p-5 text-xs">
          <section class="flex flex-col gap-1.5" aria-labelledby="export-what">
            <h3 id="export-what" class={label}>What</h3>
            <div class="flex flex-wrap gap-1.5">
              <button class={option} aria-pressed={scope() === "song"} onClick={() => update({ scope: "song" })}>Whole song</button>
              <Show when={hasLoop()}>
                <button class={option} aria-pressed={scope() === "loop"} onClick={() => update({ scope: "loop" })}>
                  Loop region <span class="text-(--color-text-muted)">· {loopLabel()}</span>
                </button>
              </Show>
              <button class={`${option} ml-auto`} aria-pressed={settings().stems} onClick={() => update({ stems: !settings().stems })}>
                Also export stems
              </button>
            </div>
            <Show when={settings().stems}>
              <div class="flex flex-wrap items-center gap-1.5" role="group" aria-label="Stems">
                <span class="text-(--color-text-dim)">Stems of</span>
                <button class={option} aria-pressed={settings().stemTracks} onClick={() => update({ stemTracks: !settings().stemTracks })}>Tracks</button>
                <button class={option} aria-pressed={settings().stemBuses} onClick={() => update({ stemBuses: !settings().stemBuses })}>Buses</button>
                <button class={option} aria-pressed={settings().stemGroups} onClick={() => update({ stemGroups: !settings().stemGroups })}>Groups</button>
              </div>
              <p class="text-[11px] text-(--color-text-muted)">
                {scope() === "loop" ? "Stems cover the loop region, like the mix. " : ""}
                Track stems add up to the mix before the master effects. A bus stem holds what the bus plays. A group stem is the sum of its tracks.
              </p>
            </Show>
          </section>

          <section class="flex flex-col gap-1.5" aria-labelledby="export-format">
            <h3 id="export-format" class={label}>Format</h3>
            <div class="flex flex-wrap gap-1.5">
              <For each={EXPORT_FORMATS}>{(format) => (
                <button class={option} aria-pressed={settings().format === format.value} onClick={() => update({ format: format.value })}>
                  {format.label}
                </button>
              )}</For>
            </div>
          </section>

          <section class="flex flex-col gap-1.5" aria-labelledby="export-rate">
            <h3 id="export-rate" class={label}>Sample rate</h3>
            <div class="flex flex-wrap gap-1.5">
              <For each={EXPORT_RATES}>{(rate) => (
                <button class={option} aria-pressed={Math.min(settings().sampleRate, maxRate(settings().format)) === rate.value}
                  disabled={rate.value > maxRate(settings().format)}
                  onClick={() => update({ sampleRate: rate.value })}>
                  {rate.label}
                </button>
              )}</For>
            </div>
            <Show when={settings().sampleRate > maxRate(settings().format)}>
              <p class="text-[11px] text-(--color-text-muted)">MP3 holds at most 48 kHz, so this file is 48 kHz.</p>
            </Show>
          </section>

          <section class="flex flex-col gap-1.5" aria-labelledby="export-loudness">
            <h3 id="export-loudness" class={label}>Loudness</h3>
            <div class="flex flex-wrap gap-1.5">
              <button class={option} aria-pressed={settings().loudness === "off"} onClick={() => update({ loudness: "off" })}>Off</button>
              <For each={LOUDNESS_PRESETS}>{(preset) => (
                <button class={option} aria-pressed={settings().loudness === preset.value} onClick={() => update({ loudness: preset.value })}>
                  {preset.label} <span class="text-(--color-text-muted)">{formatDbNumber(preset.lufs)} LUFS</span>
                </button>
              )}</For>
              <button class={option} aria-pressed={settings().loudness === "custom"} onClick={() => update({ loudness: "custom" })}>Custom</button>
            </div>
            <Show when={settings().loudness !== "off"}>
              <div class="flex flex-wrap items-center gap-x-4 gap-y-1.5 pt-1">
                <Show when={settings().loudness === "custom"}>
                  <label class="flex items-center gap-1.5">
                    <span class="text-(--color-text-dim)">Target</span>
                    <DecimalInput class={field} aria-label="Target loudness in LUFS" value={settings().customLufs}
                      min={TARGET_RANGE.min} max={TARGET_RANGE.max} step={0.5}
                      onInput={(event) => {
                        const value = parseDecimal(event.currentTarget.value);
                        if (Number.isFinite(value)) update({ customLufs: clamp(value, TARGET_RANGE) });
                      }} />
                    <span class="text-(--color-text-muted)">LUFS</span>
                  </label>
                </Show>
                <label class="flex items-center gap-1.5">
                  <span class="text-(--color-text-dim)">True-peak ceiling</span>
                  <DecimalInput class={field} aria-label="True-peak ceiling in dBTP" value={settings().ceilingDbtp}
                    min={CEILING_RANGE.min} max={CEILING_RANGE.max} step={0.1}
                    onInput={(event) => {
                      const value = parseDecimal(event.currentTarget.value);
                      if (Number.isFinite(value)) update({ ceilingDbtp: clamp(value, CEILING_RANGE) });
                    }} />
                  <span class="text-(--color-text-muted)">dBTP</span>
                </label>
              </div>
            </Show>
          </section>

          <section class="flex items-center gap-3 rounded-md border border-(--color-border) bg-(--color-bg)/60 px-3 py-2" aria-label="Current loudness">
            <button class="chip-button hover:chip-button-hover" disabled={busy() != null} onClick={() => void measure()}>
              Measure
            </button>
            <p class="text-(--color-text-dim)" role="status">
              <Show when={busy() === "measuring"} fallback={
                <Show when={measured()} fallback={<span class="text-(--color-text-muted)">{measureFailed() ?? "Shows the loudness now, before any change."}</span>}>
                  {(report) => <>Now <span class="font-mono text-(--color-text)">{formatLufs(report().integrated_lufs)}</span>, true peak <span class="font-mono text-(--color-text)">{formatDbtp(report().true_peak_dbtp)}</span></>}
                </Show>
              }>Measuring…</Show>
            </p>
          </section>

          <Show when={result()}>
            {(done) => (
              <section class="flex flex-col gap-2 rounded-md border border-(--color-accent)/50 bg-(--color-accent)/10 px-3 py-2.5" aria-label="Export result" role="status">
                <p class="truncate font-medium text-(--color-text)">Wrote {fileName(done().mix.path)}</p>
                <dl class="grid grid-cols-4 gap-2">
                  <For each={reportRows(done().mix)}>{(row) => (
                    <div>
                      <dt class="text-[10px] uppercase tracking-wider text-(--color-text-muted)">{row.label}</dt>
                      <dd class="font-mono text-(--color-text)">{row.value}</dd>
                    </div>
                  )}</For>
                </dl>
                <Show when={ceilingSentence(done().mix, done().settings)}>
                  {(sentence) => <p class="text-(--color-text-dim)">{sentence()}</p>}
                </Show>
                <Show when={done().stems}>
                  {(stems) => <p class="text-(--color-text-dim)">{stemsSentence(stems())}</p>}
                </Show>
              </section>
            )}
          </Show>
        </div>

        <footer class="flex shrink-0 items-center justify-end gap-2 border-t border-(--color-border) px-5 py-3">
          <Show when={busy() === "exporting"}>
            <span class="mr-auto text-(--color-text-muted) text-xs" role="status">Exporting…</span>
          </Show>
          <button class="rounded-md px-3 py-1.5 text-xs text-(--color-text-muted) hover:bg-(--color-hover)" onClick={() => props.onClose()}>
            {result() ? "Done" : "Cancel"}
          </button>
          <button ref={exportButton}
            class="rounded-md bg-(--color-accent)/20 px-3 py-1.5 text-xs font-medium text-(--color-accent-bright) disabled:opacity-40"
            disabled={busy() != null}
            onClick={() => void runExport()}>
            Export…
          </button>
        </footer>
      </div>
    </div>
  );
}

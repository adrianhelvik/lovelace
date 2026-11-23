// The Audio settings as the page sees them: the output, its sample rate and
// buffer, the latencies the system reports, the Record offset, and the CPU
// meter. The engine keeps the settings in the profile folder
// (daw/src-tauri/src/audio_device.rs) and answers a change with an
// `audio://status` event once the new output plays.
//
// A plain browser has no engine. There the settings work on a few made-up
// outputs, so the dialog can be seen and tried.

import { createSignal } from "solid-js";
import { invoke, isTauri } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

import { removeOnCleanup } from "./subscription";
import { showToast } from "./toasts";

export interface AudioSettings {
  /** The output's name. `null` follows the system output. */
  outputDevice: string | null;
  /** `null` keeps the rate the output runs at. */
  sampleRate: number | null;
  /** `null` keeps the output's own buffer size. */
  bufferFrames: number | null;
  /** Moves a recorded take earlier by this many ms. Negative moves it later. */
  recordOffsetMs: number;
}

export interface OutputDevice {
  name: string;
  isDefault: boolean;
  currentRate: number;
  sampleRates: number[];
  bufferSizes: number[];
}

export interface AudioStatus {
  settings: AudioSettings;
  /** The output that plays, or null when none could be opened. */
  device: string | null;
  /** The chosen output that is gone, while the system output plays. */
  missing: string | null;
  sampleRate: number;
  bufferFrames: number | null;
  /** The rate Lovelace mixes at. The output converts it to `sampleRate`. */
  mixRate: number;
  outputLatencyMs: number | null;
  error: string | null;
}

/** The CPU meter: the share of the buffer's time the audio uses, over the
 *  last second. 1 is the whole buffer. */
export interface CpuReading {
  average: number;
  worst: number;
  /** Buffers in the last second that came late, so the sound dropped out. */
  late: number;
}

export const DEFAULT_SETTINGS: AudioSettings = { outputDevice: null, sampleRate: null, bufferFrames: null, recordOffsetMs: 0 };
export const RECORD_OFFSET_RANGE = { min: -200, max: 200 };

/** The outputs of a plain browser, which has no engine. */
const BUILT_IN_OUTPUT: OutputDevice = { name: "Built-in Output", isDefault: true, currentRate: 48_000, sampleRates: [44_100, 48_000, 96_000], bufferSizes: [128, 256, 512, 1024, 2048] };
export const BROWSER_OUTPUTS: OutputDevice[] = [
  BUILT_IN_OUTPUT,
  { name: "Studio Interface", isDefault: false, currentRate: 44_100, sampleRates: [44_100, 48_000, 88_200, 96_000, 192_000], bufferSizes: [64, 128, 256, 512, 1024, 2048] },
];

const BROWSER_STATUS: AudioStatus = {
  settings: DEFAULT_SETTINGS,
  device: BUILT_IN_OUTPUT.name,
  missing: null,
  sampleRate: 48_000,
  bufferFrames: 512,
  mixRate: 44_100,
  outputLatencyMs: 13.2,
  error: null,
};

const IDLE_CPU: CpuReading = { average: 0, worst: 0, late: 0 };

export function formatRate(hz: number): string {
  const khz = hz / 1000;
  return `${Number.isInteger(khz) ? khz : khz.toFixed(1)} kHz`;
}

export function bufferLabel(frames: number, rate: number): string {
  return `${frames} samples · ${((frames * 1000) / Math.max(1, rate)).toFixed(1)} ms`;
}

export function latencyLabel(ms: number | null): string {
  return ms == null ? "Not reported" : `${ms.toFixed(1)} ms`;
}

const percent = (share: number) => `${Math.round(share * 100)}%`;

export function cpuLabel(reading: CpuReading): string {
  const parts = [`CPU ${percent(reading.average)}.`, `Worst buffer ${percent(reading.worst)} in the last second.`];
  if (reading.late > 0) {
    parts.push(`${reading.late} ${reading.late === 1 ? "buffer was" : "buffers were"} late, and the sound dropped out.`);
  }
  return parts.join(" ");
}

/** What the settings module needs from the backend. */
export interface AudioBridge {
  invoke: <T>(command: string, args?: Record<string, unknown>) => Promise<T>;
  listen: (event: string, handler: (payload: unknown) => void) => Promise<() => void>;
  /** Shows a notice, such as an output that is gone. */
  notify: (message: string) => void;
}

const tauriBridge = (): AudioBridge => ({
  invoke: (command, args) => invoke(command, args),
  listen: (event, handler) => listen(event, (e) => handler(e.payload)),
  notify: (message) => showToast(message, "warn"),
});

export interface AudioSettingsApi {
  status: () => AudioStatus;
  devices: () => OutputDevice[];
  /** The latency the system reports for the input recording uses, in ms. */
  inputLatencyMs: () => number | null;
  cpu: () => CpuReading;
  /** Reads the outputs, what plays, and the latency of the input `inputDevice`
   *  (or the system input). */
  refresh: (inputDevice?: string | null) => Promise<void>;
  /** Changes some settings. The engine opens the output at once. */
  apply: (patch: Partial<AudioSettings>) => Promise<void>;
}

/** The Audio settings. `bridge` is the engine; `null` is a plain browser. */
export function createAudioSettings(bridge: AudioBridge | null = isTauri() ? tauriBridge() : null): AudioSettingsApi {
  const [status, setStatus] = createSignal<AudioStatus>(bridge ? { ...BROWSER_STATUS, device: null, outputLatencyMs: null } : BROWSER_STATUS);
  const [devices, setDevices] = createSignal<OutputDevice[]>([]);
  const [inputLatencyMs, setInputLatencyMs] = createSignal<number | null>(null);
  const [cpu, setCpu] = createSignal<CpuReading>(IDLE_CPU);

  if (bridge) {
    removeOnCleanup(bridge.listen("audio://status", (payload) => setStatus(payload as AudioStatus)));
    removeOnCleanup(bridge.listen("audio://notice", (payload) => bridge.notify(String(payload))));
    removeOnCleanup(bridge.listen("transport://cpu", (payload) => setCpu(payload as CpuReading)));
  }

  async function refresh(inputDevice: string | null = null) {
    if (!bridge) {
      setDevices(BROWSER_OUTPUTS);
      setInputLatencyMs(5.8);
      return;
    }
    const [current, outputs, input] = await Promise.all([
      bridge.invoke<AudioStatus>("audio_status"),
      bridge.invoke<OutputDevice[]>("list_output_devices"),
      bridge.invoke<number | null>("input_latency_ms", { device: inputDevice }).catch(() => null),
    ]);
    setStatus(current);
    setDevices(outputs);
    setInputLatencyMs(input);
  }

  async function apply(patch: Partial<AudioSettings>) {
    const settings = { ...status().settings, ...patch };
    if (!bridge) {
      const device = BROWSER_OUTPUTS.find((d) => d.name === settings.outputDevice) ?? BUILT_IN_OUTPUT;
      setStatus({
        ...status(),
        settings,
        device: device.name,
        sampleRate: settings.sampleRate != null && device.sampleRates.includes(settings.sampleRate) ? settings.sampleRate : device.currentRate,
        bufferFrames: settings.bufferFrames ?? 512,
      });
      return;
    }
    setStatus({ ...status(), settings });
    await bridge.invoke("set_audio_settings", { settings });
  }

  return { status, devices, inputLatencyMs, cpu, refresh, apply };
}

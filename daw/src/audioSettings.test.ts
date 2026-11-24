import { createRoot } from "solid-js";
import { describe, expect, it, vi } from "vitest";

import {
  BROWSER_OUTPUTS,
  bufferLabel,
  cpuLabel,
  createAudioSettings,
  formatRate,
  latencyLabel,
  type AudioBridge,
  type AudioStatus,
  type OutputDevice,
} from "./audioSettings";

const scarlett: OutputDevice = { name: "Scarlett 2i2", isDefault: false, currentRate: 48_000, sampleRates: [44_100, 48_000, 96_000], bufferSizes: [64, 128, 256, 512] };
const speakers: OutputDevice = { name: "MacBook Pro Speakers", isDefault: true, currentRate: 48_000, sampleRates: [44_100, 48_000], bufferSizes: [512, 1024] };
const playing: AudioStatus = {
  settings: { outputDevice: null, sampleRate: null, bufferFrames: null, recordOffsetMs: 0 },
  device: "MacBook Pro Speakers",
  missing: null,
  sampleRate: 48_000,
  bufferFrames: 512,
  mixRate: 44_100,
  outputLatencyMs: 12.4,
  error: null,
};

/** A backend that answers with `status` and `devices`, and hands each event
 *  listener to the test. */
function fakeBridge(devices: OutputDevice[] = [speakers, scarlett]) {
  const listeners = new Map<string, (payload: unknown) => void>();
  const sent: unknown[] = [];
  const bridge: AudioBridge = {
    invoke: vi.fn((command: string, args?: Record<string, unknown>) => {
      if (command === "audio_status") return Promise.resolve(playing);
      if (command === "list_output_devices") return Promise.resolve(devices);
      if (command === "set_audio_settings") { sent.push(args?.settings); return Promise.resolve(null); }
      if (command === "input_latency_ms") return Promise.resolve(7.25);
      return Promise.reject(new Error(`unexpected ${command}`));
    }) as AudioBridge["invoke"],
    listen: (event, handler) => { listeners.set(event, handler); return Promise.resolve(() => listeners.delete(event)); },
    notify: vi.fn(),
  };
  const emit = (event: string, payload: unknown) => listeners.get(event)?.(payload);
  return { bridge, sent, emit };
}

const settle = () => new Promise((resolve) => setTimeout(resolve, 0));

describe("audio settings", () => {
  it("says rates, buffers, latency and CPU in a musician's words", () => {
    expect(formatRate(44_100)).toBe("44.1 kHz");
    expect(formatRate(48_000)).toBe("48 kHz");
    expect(bufferLabel(256, 48_000)).toBe("256 samples · 5.3 ms");
    expect(latencyLabel(12.44)).toBe("12.4 ms");
    expect(latencyLabel(null)).toBe("Not reported");
    expect(cpuLabel({ average: 0.123, worst: 0.4, late: 0 })).toBe("CPU 12%. Worst buffer 40% in the last second.");
    expect(cpuLabel({ average: 0.5, worst: 1.3, late: 2 })).toBe("CPU 50%. Worst buffer 130% in the last second. 2 buffers were late, and the sound dropped out.");
  });

  it("reads what plays and the outputs there are", async () => {
    const { bridge } = fakeBridge();
    await createRoot(async (dispose) => {
      const audio = createAudioSettings(bridge);
      await audio.refresh();
      expect(audio.status().device).toBe("MacBook Pro Speakers");
      expect(audio.devices().map((d) => d.name)).toEqual(["MacBook Pro Speakers", "Scarlett 2i2"]);
      expect(audio.inputLatencyMs()).toBe(7.25);
      dispose();
    });
  });

  it("sends a change at once and shows the output the engine opened", async () => {
    const { bridge, sent, emit } = fakeBridge();
    await createRoot(async (dispose) => {
      const audio = createAudioSettings(bridge);
      await audio.refresh();
      await audio.apply({ outputDevice: "Scarlett 2i2", bufferFrames: 128 });
      expect(sent).toEqual([{ outputDevice: "Scarlett 2i2", sampleRate: null, bufferFrames: 128, recordOffsetMs: 0 }]);
      emit("audio://status", { ...playing, device: "Scarlett 2i2", bufferFrames: 128, settings: sent[0] });
      expect(audio.status().device).toBe("Scarlett 2i2");
      expect(audio.status().bufferFrames).toBe(128);
      dispose();
    });
  });

  it("tells the person when the chosen output is gone", async () => {
    const { bridge, emit } = fakeBridge();
    await createRoot(async (dispose) => {
      createAudioSettings(bridge);
      await settle();
      emit("audio://notice", "The output Scarlett 2i2 is gone. Lovelace plays through the system output until it is back.");
      expect(bridge.notify).toHaveBeenCalledWith("The output Scarlett 2i2 is gone. Lovelace plays through the system output until it is back.");
      dispose();
    });
  });

  it("keeps the CPU meter's last reading", async () => {
    const { bridge, emit } = fakeBridge();
    await createRoot(async (dispose) => {
      const audio = createAudioSettings(bridge);
      await settle();
      emit("transport://cpu", { average: 0.2, worst: 0.35, late: 0 });
      expect(audio.cpu()).toEqual({ average: 0.2, worst: 0.35, late: 0 });
      dispose();
    });
  });

  it("gives a plain browser stand-in outputs, so the dialog can be seen there", async () => {
    await createRoot(async (dispose) => {
      const audio = createAudioSettings(null);
      await audio.refresh();
      expect(audio.devices()).toEqual(BROWSER_OUTPUTS);
      await audio.apply({ outputDevice: BROWSER_OUTPUTS[1]!.name, sampleRate: 96_000, bufferFrames: 64 });
      expect(audio.status().device).toBe(BROWSER_OUTPUTS[1]!.name);
      expect(audio.status().sampleRate).toBe(96_000);
      expect(audio.status().bufferFrames).toBe(64);
      dispose();
    });
  });
});

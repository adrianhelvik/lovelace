import { describe, expect, it, beforeEach } from "vitest";
import { createNotePreview } from "./preview";
import { resonanceToQ } from "./synthShape";

// A minimal Web-Audio mock that records what the preview builds, so we can
// assert the auditioned voice actually takes the instrument's oscillator,
// filter, and envelope — the see→grab→hear loop's "hear" half.

class FakeParam {
  value = 0;
  events: { kind: string; v: number; t: number }[] = [];
  setValueAtTime(v: number, t: number) {
    this.value = v;
    this.events.push({ kind: "set", v, t });
  }
  linearRampToValueAtTime(v: number, t: number) {
    this.value = v;
    this.events.push({ kind: "ramp", v, t });
  }
  setTargetAtTime(v: number, t: number) {
    this.value = v;
    this.events.push({ kind: "target", v, t });
  }
  cancelScheduledValues() {}
}
class FakeOsc {
  type = "sine";
  frequency = new FakeParam();
  detune = new FakeParam();
  setPeriodicWave() {}
  connect(n: unknown) {
    return n;
  }
  start() {}
  stop() {}
  disconnect() {}
  onended: (() => void) | null = null;
}
class FakeBiquad {
  type = "allpass";
  frequency = new FakeParam();
  Q = new FakeParam();
  connect(n: unknown) {
    return n;
  }
  disconnect() {}
}
class FakeGain {
  gain = new FakeParam();
  connect(n: unknown) {
    return n;
  }
  disconnect() {}
}
class FakePanner {
  pan = new FakeParam();
  connect(n: unknown) {
    return n;
  }
  disconnect() {}
}
class FakeCtx {
  currentTime = 0;
  state = "running";
  static last: FakeCtx | null = null;
  oscs: FakeOsc[] = [];
  biquads: FakeBiquad[] = [];
  panners: FakePanner[] = [];
  destination = {};
  constructor() {
    FakeCtx.last = this;
  }
  createOscillator() {
    const o = new FakeOsc();
    this.oscs.push(o);
    return o;
  }
  createBiquadFilter() {
    const b = new FakeBiquad();
    this.biquads.push(b);
    return b;
  }
  createGain() {
    return new FakeGain();
  }
  createStereoPanner() {
    const p = new FakePanner();
    this.panners.push(p);
    return p;
  }
  resume() {}
  close() {}
}

beforeEach(() => {
  (globalThis as unknown as { window: unknown }).window = { AudioContext: FakeCtx };
  FakeCtx.last = null;
});

describe("note preview reflects the instrument", () => {
  it("uses the instrument's oscillator, filter, and ADSR", () => {
    const preview = createNotePreview();
    preview.setInstrument("square(@pitch) -> lpf(800, 0.6) -> adsr(0.02, 0.1, 0.5, 0.3)");
    preview.setSounding(new Map([[60, 0.8]]));

    const ctx = FakeCtx.last!;
    expect(ctx.oscs[ctx.oscs.length-1]!.type).toBe("square");
    const bq = ctx.biquads[ctx.biquads.length-1]!;
    expect(bq.type).toBe("lowpass");
    expect(bq.frequency.value).toBeCloseTo(800, 0);
    expect(bq.Q.value).toBeCloseTo(resonanceToQ(0.6), 2);
  });

  it("places a voice at its per-note pan and moves it when re-sounded", () => {
    const preview = createNotePreview();
    preview.setInstrument("saw(@pitch)");
    preview.setSounding(new Map([[60, { velocity: 0.8, pan: -1 }]]));
    const panner = FakeCtx.last!.panners[FakeCtx.last!.panners.length - 1]!;
    expect(panner.pan.value).toBeCloseTo(-1);
    // A sustaining voice's pan follows a redrawn value (Pan-lane drag).
    preview.setSounding(new Map([[60, { velocity: 0.8, pan: 0.5 }]]));
    expect(panner.pan.value).toBeCloseTo(0.5);
  });

  it("centres a voice when given the bare-number (velocity-only) form", () => {
    const preview = createNotePreview();
    preview.setInstrument("saw(@pitch)");
    preview.setSounding(new Map([[62, 0.7]]));
    expect(FakeCtx.last!.panners[FakeCtx.last!.panners.length - 1]!.pan.value).toBe(0);
  });

  it("maps a highpass instrument to a highpass biquad", () => {
    const preview = createNotePreview();
    preview.setInstrument("saw(@pitch) -> hpf(2000, 0.3)");
    preview.setSounding(new Map([[64, 0.7]]));
    expect(FakeCtx.last!.biquads[FakeCtx.last!.biquads.length-1]!.type).toBe("highpass");
    expect(FakeCtx.last!.oscs[FakeCtx.last!.oscs.length-1]!.type).toBe("sawtooth");
  });

  it("opens an lpf_vel cutoff with velocity (brighter hard notes)", () => {
    const preview = createNotePreview();
    preview.setInstrument("saw(@pitch) -> lpf_vel(300hz, 6000hz, 0.4)");
    preview.setSounding(new Map([[60, 0.2]]));
    const quiet = FakeCtx.last!.biquads[FakeCtx.last!.biquads.length - 1]!.frequency.value;
    preview.setSounding(new Map()); // release
    preview.setSounding(new Map([[60, 1.0]]));
    const loud = FakeCtx.last!.biquads[FakeCtx.last!.biquads.length - 1]!.frequency.value;
    expect(quiet).toBeCloseTo(300 + 0.2 * 6000, 0); // 1500 Hz
    expect(loud).toBeCloseTo(300 + 1.0 * 6000, 0); // 6300 Hz
    expect(loud).toBeGreaterThan(quiet * 2);
  });

  it("falls back to a gentle lowpass when the instrument has no filter", () => {
    const preview = createNotePreview();
    preview.setInstrument("sine(@pitch) -> adsr(0.01, 0.1, 1, 0.2)");
    preview.setSounding(new Map([[60, 1]]));
    const ctx = FakeCtx.last!;
    expect(ctx.oscs[ctx.oscs.length-1]!.type).toBe("sine");
    expect(ctx.biquads[ctx.biquads.length-1]!.frequency.value).toBe(3200);
  });

  it("applies a pitch bend to sounding voices and to voices started later", () => {
    const preview = createNotePreview();
    preview.setInstrument("saw(@pitch)");
    preview.setSounding(new Map([[60, 1]]));
    const ctx = FakeCtx.last!;
    const first = ctx.oscs[ctx.oscs.length - 1]!;
    // A +2 semitone bend → +200 cents on the sounding voice's detune.
    preview.setBend(2);
    expect(first.detune.value).toBeCloseTo(200, 6);
    // A voice started afterwards inherits the current bend.
    preview.setSounding(new Map([[60, 1], [64, 1]]));
    const second = ctx.oscs[ctx.oscs.length - 1]!;
    expect(second.detune.value).toBeCloseTo(200, 6);
  });
});

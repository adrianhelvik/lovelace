// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from "@solidjs/testing-library";
import { afterEach, describe, expect, it, vi } from "vitest";
import { createDefaultEffect, effectDef } from "../effects";
import type { AutoPoint, EffectSpec, Note, Track } from "../types";
import MotionPanel, { type MotionPanelProps } from "./MotionPanel";

afterEach(cleanup);

const note: Note = { pitch: 64, start_beats: 0, length_beats: 2, velocity: 0.8 };

function makeTrack(effects: Track["effects"] = []): Track {
  return { id: 5, name: "Lead", instrument: "saw(@pitch)", clips: [], effects };
}

function renderPanel(overrides: Partial<MotionPanelProps> = {}) {
  const callbacks = {
    onChangeEffects: vi.fn(),
    onTransformNotes: vi.fn<(transform: (note: Note) => Note) => void>(),
    onBeginEdit: vi.fn(),
    onClose: vi.fn(),
    onShowAutomation: vi.fn(),
  };
  const props: MotionPanelProps = {
    track: makeTrack(),
    notes: [note],
    scopeLabel: "Selected clips",
    phraseStart: 4,
    phraseEnd: 12,
    songBeats: 16,
    beatsPerBar: 4,
    bpm: 120,
    trackColor: "#5b9dff",
    ...callbacks,
    ...overrides,
  };
  const view = render(() => <MotionPanel {...props} />);
  return { ...callbacks, ...view };
}

const devices = [
  ["vibrato", "Vibrato"],
  ["tremolo", "Tremolo"],
  ["lpf", "Low-pass filter"],
  ["drive", "Overdrive"],
  ["delay", "Delay"],
] as const;

describe("MotionPanel", () => {
  it("opens on existing automation without mutating it", () => {
    const points: AutoPoint[] = [{ beat: 0, value: 0 }, { beat: 8, value: 0.4 }, { beat: 16, value: 0.2 }];
    const onChangeEffects = vi.fn<(effects: EffectSpec[]) => void>();
    renderPanel({
      track: makeTrack([{ kind: "tremolo", params: [4, 0.5, 1], enabled: true, param_automation: { 1: points } }]),
      onChangeEffects,
    });

    expect(screen.getByRole("dialog", { name: "Motion · Lead" })).not.toBeNull();
    expect(screen.getByRole("tab", { name: "Tremolo" }).getAttribute("aria-selected")).toBe("true");
    expect(onChangeEffects).not.toHaveBeenCalled();
  });

  it.each(["vibrato", "tremolo"] as const)("opens %s on its musical Depth lane", (kind) => {
    renderPanel({ track: makeTrack([createDefaultEffect(kind)]) });

    expect(screen.getByLabelText("Depth motion canvas")).not.toBeNull();
    expect(screen.getByRole("button", { name: "Edit Depth automation" }).getAttribute("aria-pressed")).toBe("true");
  });

  it.each(devices)("adds the real %s device only on the Add action", (kind, label) => {
    const { onChangeEffects, onBeginEdit } = renderPanel();
    fireEvent.click(screen.getByRole("tab", { name: label }));
    expect(onChangeEffects).not.toHaveBeenCalled();

    fireEvent.click(screen.getByRole("button", { name: `Add ${effectDef(kind)!.label}` }));

    expect(onBeginEdit).toHaveBeenCalledOnce();
    expect(onChangeEffects).toHaveBeenCalledWith([createDefaultEffect(kind)]);
  });

  it("applies a shape to the selected parameter and phrase", () => {
    const onChangeEffects = vi.fn<(effects: EffectSpec[]) => void>();
    renderPanel({ track: makeTrack([createDefaultEffect("lpf")]), onChangeEffects });

    fireEvent.click(screen.getByRole("button", { name: "Apply Rise to Tone" }));

    expect(onChangeEffects).toHaveBeenCalledWith([{
      ...createDefaultEffect("lpf"),
      param_automation: {
        0: [
          { beat: 0, value: 20, curve: undefined },
          { beat: 4, value: 20, curve: undefined },
          { beat: 12, value: 2000, curve: undefined },
        ],
      },
    }]);
  });

  it("splices shapes into the phrase and preserves automation outside it", () => {
    const existing: AutoPoint[] = [
      { beat: 1, value: 400, curve: "exponential" },
      { beat: 7, value: 1200, curve: "exponential" },
      { beat: 14, value: 3200, curve: "exponential" },
    ];
    const onChangeEffects = vi.fn<(effects: EffectSpec[]) => void>();
    renderPanel({
      track: makeTrack([{ ...createDefaultEffect("lpf"), param_automation: { 0: existing } }]),
      onChangeEffects,
    });

    fireEvent.click(screen.getByRole("button", { name: "Apply Swell to Tone" }));

    const points = onChangeEffects.mock.calls[0]![0][0]!.param_automation![0] as AutoPoint[];
    expect(points.find((point) => point.beat === 1)?.value).toBe(400);
    expect(points.find((point) => point.beat === 14)?.value).toBe(3200);
    expect(points.some((point) => point.beat === 7)).toBe(false);
    expect(points.filter((point) => point.beat >= 4 && point.beat <= 12).map((point) => point.beat)).toEqual([4, 8, 12]);
    expect(points.every((point) => point.curve === "exponential")).toBe(true);
  });

  it("locks Pulse points to whole beats", () => {
    const onChangeEffects = vi.fn<(effects: EffectSpec[]) => void>();
    renderPanel({ track: makeTrack([createDefaultEffect("delay")]), onChangeEffects });

    fireEvent.click(screen.getByRole("button", { name: "Apply Pulse to Time" }));

    const points = onChangeEffects.mock.calls[0]![0][0]!.param_automation![0] as AutoPoint[];
    expect(points.map((point) => point.beat)).toEqual([0, 4, 5, 6, 7, 8, 9, 10, 11, 12]);
    expect(points.slice(1).map((point) => point.value)).toEqual([0.25, 0.02, 0.25, 0.02, 0.25, 0.02, 0.25, 0.02, 0.25]);
    expect(points.every((point) => point.curve === "step")).toBe(true);
  });

  it("keeps outside easing when Pulse replaces only the selected phrase", () => {
    const existing: AutoPoint[] = [
      { beat: 1, value: 0.1, curve: "exponential" },
      { beat: 7, value: 0.4, curve: "exponential" },
      { beat: 14, value: 0.2, curve: "exponential" },
    ];
    const onChangeEffects = vi.fn<(effects: EffectSpec[]) => void>();
    renderPanel({
      track: makeTrack([{ ...createDefaultEffect("delay"), param_automation: { 0: existing } }]),
      onChangeEffects,
    });

    fireEvent.click(screen.getByRole("button", { name: "Apply Pulse to Time" }));

    const points = onChangeEffects.mock.calls[0]![0][0]!.param_automation![0] as AutoPoint[];
    expect(points.find((point) => point.beat === 1)?.value).toBe(0.1);
    expect(points.find((point) => point.beat === 14)?.value).toBe(0.2);
    expect(points.every((point) => point.curve === "exponential")).toBe(true);
    expect(points.find((point) => Math.abs(point.beat - 4.98) < 1e-8)?.value).toBeCloseTo(0.7 / 3);
    expect(points.some((point) => point.beat === 5 && point.value === 0.02)).toBe(true);
    expect(points.length).toBeLessThanOrEqual(65);
  });

  it("shifts an automated timing curve while preserving curve metadata", () => {
    const onChangeEffects = vi.fn<(effects: EffectSpec[]) => void>();
    renderPanel({
      track: makeTrack([{
        kind: "delay",
        params: [0.25, 0.35, 0.3],
        param_automation: { 0: [{ beat: 0, value: 0.1, curve: "exponential" }, { beat: 16, value: 0.3, curve: "exponential" }] },
      }]),
      onChangeEffects,
    });

    fireEvent.input(screen.getByRole("slider", { name: "Delay Time curve" }), { target: { value: "0.4" } });

    const changed = onChangeEffects.mock.calls[0]![0][0]!;
    expect(changed.params).toEqual([0.25, 0.35, 0.3]);
    expect(changed.param_automation![0]![0]).toMatchObject({ beat: 0, value: 0.3, curve: "exponential" });
    expect(changed.param_automation![0]![1]).toMatchObject({ beat: 16, curve: "exponential" });
    expect(changed.param_automation![0]![1]!.value).toBeCloseTo(0.5);
  });

  it("scales an automated intensity curve from its audible peak", () => {
    const onChangeEffects = vi.fn<(effects: EffectSpec[]) => void>();
    renderPanel({
      track: makeTrack([{
        kind: "tremolo",
        params: [4, 0.5, 1],
        param_automation: { 1: [{ beat: 0, value: 0 }, { beat: 16, value: 0.5 }] },
      }]),
      onChangeEffects,
    });

    fireEvent.input(screen.getByRole("slider", { name: "Tremolo Depth curve" }), { target: { value: "0.8" } });

    expect(onChangeEffects.mock.calls[0]![0][0]!.param_automation![1]).toEqual([
      { beat: 0, value: 0 },
      { beat: 16, value: 0.8 },
    ]);
  });

  it.each([
    ["vibrato", [6], "Vibrato Mix", "0.5", [6, 0.003, 0.5]],
    ["tremolo", [4], "Tremolo Mix", "0.5", [4, 0.7, 0.5]],
    ["lpf", [1200], "Low-pass filter Tone", "1600", [1600, 0.5]],
    ["drive", [0.2], "Overdrive Amount", "0.4", [0.4, 1]],
    ["delay", [0.2], "Delay Mix", "0.6", [0.2, 0.4, 0.6]],
  ] as const)("fills native defaults for imported %s shorthand", (kind, params, slider, value, expected) => {
    const untouched: AutoPoint[] = [{ beat: 0, value: 0.1 }, { beat: 16, value: 0.2 }];
    const onChangeEffects = vi.fn<(effects: EffectSpec[]) => void>();
    renderPanel({
      track: makeTrack([{ kind, params: [...params], param_automation: { 8: untouched } }]),
      onChangeEffects,
    });

    fireEvent.input(screen.getByRole("slider", { name: slider }), { target: { value } });

    expect(onChangeEffects).toHaveBeenCalledWith([{
      kind,
      params: [...expected],
      param_automation: { 8: untouched },
    }]);
    return Promise.resolve();
  });

  it("switches every parameter into the canvas and track lane", () => {
    const onShowAutomation = vi.fn();
    renderPanel({ track: makeTrack([createDefaultEffect("delay")]), onShowAutomation });

    fireEvent.click(screen.getByRole("button", { name: "Edit Feedback automation" }));
    fireEvent.click(screen.getByRole("button", { name: "Track lane" }));

    expect(onShowAutomation).toHaveBeenCalledWith(0, 1);
    expect(screen.getByLabelText("Feedback motion canvas")).not.toBeNull();
  });

  it("chooses among multiple instances without changing either", () => {
    const onChangeEffects = vi.fn<(effects: EffectSpec[]) => void>();
    const onShowAutomation = vi.fn();
    renderPanel({
      track: makeTrack([createDefaultEffect("delay"), createDefaultEffect("delay")]),
      onChangeEffects,
      onShowAutomation,
    });

    fireEvent.change(screen.getByRole("combobox", { name: "Delay instance" }), { target: { value: "1" } });
    fireEvent.click(screen.getByRole("button", { name: "Track lane" }));

    expect(onChangeEffects).not.toHaveBeenCalled();
    expect(onShowAutomation).toHaveBeenCalledWith(1, 0);
  });

  it("routes Notes transformations through the panel contract", () => {
    const { onTransformNotes, onBeginEdit } = renderPanel();
    fireEvent.click(screen.getByRole("tab", { name: "Notes" }));
    fireEvent.click(screen.getByRole("button", { name: "Enable" }));

    expect(onBeginEdit).toHaveBeenCalledOnce();
    expect(onTransformNotes).toHaveBeenCalledOnce();
    const transform = onTransformNotes.mock.calls[0]![0];
    expect(transform(note).expression?.bend).toBeDefined();
  });
});

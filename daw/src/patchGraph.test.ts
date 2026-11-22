import { describe, expect, it } from "vitest";
import {
  BOX_GAP,
  MIX_BOX_ID,
  OUTPUT_BOX_ID,
  buildPatchGraph,
  busBoxId,
  effectBoxId,
  effectSummary,
  faderBoxId,
  layoutPatchGraph,
  soundBoxId,
  soundEffectBoxId,
  soundStages,
  type PatchCable,
  type PatchGraph,
  type PatchLayout,
  type Point,
  type Rect,
} from "./patchGraph";
import { normalizePhraseWorkspace } from "./phraseWorkspace";
import { demoProject } from "./project";
import type { EffectSpec, Session, Track } from "./types";

const fx = (kind: string, params: number[], enabled = true): EffectSpec => ({ kind, params, enabled });
const track = (id: number, name: string, extra: Partial<Track> = {}): Track => ({ id, name, instrument: "saw(@pitch)", clips: [], ...extra });
const session = (tracks: Track[], extra: Partial<Session> = {}): Session => ({ bpm: 120, time_signature: [4, 4], tracks, ...extra });

const cablesFrom = (graph: PatchGraph, from: string) => graph.cables.filter((c) => c.from === from);
const cable = (graph: PatchGraph, from: string, to: string): PatchCable | undefined =>
  graph.cables.find((c) => c.from === from && c.to === to);
const rowKinds = (graph: PatchGraph, rowId: string) => graph.rows.find((r) => r.id === rowId)!.boxIds.map((id) => {
  const box = graph.boxes.get(id)!;
  return box.kind === "effect" ? `${box.owner.kind === "sound" ? "sound-effect" : "effect"}:${box.effect.kind}` : box.kind;
});

/** The demo as the desktop app ships it: the kick and the pad each play
 *  through a bus, the pad's effects sit on its bus, and the kick bus ducks
 *  the pad bus. */
function rustDemo(): Session {
  const base = session([
    track(1, "Kick", { instrument: "kick(0.9)" }),
    track(2, "Bass", { instrument: "saw(@pitch) -> lpf(420 + @velocity*600, 0.5)", effects: [fx("drive", [0.3])] }),
    track(8, "Sub", { instrument: "sine(@pitch) -> lpf(180, 0.3)" }),
    track(3, "Pad", { instrument: "supersaw(@pitch, 9, 20, 0.9)", volume: 0.825 }),
    track(4, "Lead", { effects: [fx("delay", [0.3629, 0.28, 0.24]), fx("reverb", [0.6, 0.25, 0.18])], pan: -0.1 }),
    track(5, "Arp", { effects: [fx("hpf", [480, 0.1]), fx("delay", [0.1814, 0.3, 0.22]), fx("reverb", [0.5, 0.3, 0.16])] }),
    track(6, "Hats", { instrument: "hat(0.05)" }),
  ], {
    master_effects: [fx("compress", [-16, 3, 0.008, 0.14, 10.5]), fx("limit", [-1, 0.05])],
    buses: [
      { id: 1, name: "kick_bus", inputs: [1], effects: [] },
      { id: 2, name: "pad_bus", inputs: [3], effects: [fx("lpf", [2400, 0.2]), fx("chorus", [0.3, 5, 0.3]), fx("reverb", [0.7, 0.26, 0.22])] },
    ],
    ducks: [{ trigger: "kick_bus", target: "pad_bus", amount_db: -8, attack_ms: 4, release_ms: 190 }],
  });
  return normalizePhraseWorkspace(base);
}

describe("buildPatchGraph on the demo song", () => {
  it("gives the browser demo one row per track, in track order, and the master last", async () => {
    const graph = buildPatchGraph(normalizePhraseWorkspace(await demoProject()));
    expect(graph.rows.map((r) => r.id)).toEqual(["track:1", "track:2", "track:8", "track:3", "track:4", "track:5", "track:6", "master"]);
    expect(rowKinds(graph, "track:3")).toEqual(["sound", "effect:hpf", "effect:eq_peak", "effect:lpf", "effect:chorus", "effect:reverb", "effect:width", "fader"]);
    expect(rowKinds(graph, "master")).toEqual(["mix", "effect:gain", "effect:limit", "output"]);
    expect(graph.problems).toEqual([]);
  });

  it("plays every track of the browser demo straight into the master, since it has no buses", async () => {
    const demo = normalizePhraseWorkspace(await demoProject());
    const graph = buildPatchGraph(demo);
    for (const t of demo.tracks) {
      const routes = cablesFrom(graph, faderBoxId(t.id)).filter((c) => c.kind !== "duck");
      expect(routes.map((c) => [c.kind, c.to])).toEqual([["route", MIX_BOX_ID]]);
    }
  });

  it("draws the kick ducking the pad and the sub straight from track to track", async () => {
    const graph = buildPatchGraph(normalizePhraseWorkspace(await demoProject()));
    expect(graph.cables.filter((c) => c.kind === "duck").map((c) => [c.from, c.to, c.kind === "duck" && c.amountDb])).toEqual([
      [faderBoxId(1), faderBoxId(3), -6.5],
      [faderBoxId(1), faderBoxId(8), -8],
    ]);
  });

  it("names each sound box after the sound the track's phrases play", async () => {
    const graph = buildPatchGraph(normalizePhraseWorkspace(await demoProject()));
    const sound = graph.boxes.get(soundBoxId(3))!;
    expect(sound.kind === "sound" && sound.sounds.map((s) => s.expression)).toEqual(["supersaw(@pitch, 7, 18, 0.8) -> adsr(0.45, 0.8, 0.85, 1.4)"]);
  });

  it("routes the kick and the pad through their buses and not straight to the master", () => {
    const graph = buildPatchGraph(rustDemo());
    expect(cablesFrom(graph, faderBoxId(1)).map((c) => [c.kind, c.to])).toEqual([["route", busBoxId(1)]]);
    expect(cablesFrom(graph, faderBoxId(3)).map((c) => [c.kind, c.to])).toEqual([["route", busBoxId(2)]]);
    expect(cablesFrom(graph, faderBoxId(2)).map((c) => c.to)).toEqual([MIX_BOX_ID]);
  });

  it("puts the pad's effects on its bus row and leaves the pad's own row bare", () => {
    const graph = buildPatchGraph(rustDemo());
    expect(rowKinds(graph, "track:3")).toEqual(["sound", "fader"]);
    expect(rowKinds(graph, "bus:2")).toEqual(["bus", "effect:lpf", "effect:chorus", "effect:reverb"]);
    expect(cable(graph, effectBoxId({ kind: "bus", busId: 2 }, 2), MIX_BOX_ID)).toMatchObject({ kind: "route", busId: 2, levelDb: 0, audible: true });
  });

  it("draws the kick bus ducking the pad bus as a duck cable with its amount", () => {
    const graph = buildPatchGraph(rustDemo());
    expect(graph.cables.filter((c) => c.kind === "duck")).toEqual([
      { kind: "duck", id: "duck0", from: busBoxId(1), to: busBoxId(2), duckIndex: 0, amountDb: -8, audible: true },
    ]);
  });
});

describe("buildPatchGraph routing rules", () => {
  it("keeps a track's cable to the master when it sends a copy to a bus", () => {
    const s = session([track(1, "Lead", { sends: [{ bus: "verb", gain_db: -6 }] })], {
      buses: [{ id: 1, name: "verb", inputs: [], effects: [fx("reverb", [0.6, 0.5, 0.3])] }],
    });
    const graph = buildPatchGraph(s);
    expect(cablesFrom(graph, faderBoxId(1))).toEqual([
      expect.objectContaining({ kind: "send", to: busBoxId(1), trackId: 1, sendIndex: 0, levelDb: -6 }),
      expect.objectContaining({ kind: "route", to: MIX_BOX_ID, trackId: 1 }),
    ]);
  });

  it("keeps a bus input's cable to its bus when the track also sends a copy to another bus", () => {
    const s = session([track(1, "Snare", { sends: [{ bus: "verb" }] })], {
      buses: [{ id: 1, name: "drums", inputs: [1] }, { id: 2, name: "verb", inputs: [] }],
    });
    const graph = buildPatchGraph(s);
    expect(cablesFrom(graph, faderBoxId(1)).map((c) => [c.kind, c.to])).toEqual([["route", busBoxId(1)], ["send", busBoxId(2)]]);
  });

  it("plays a send set above 0 dB at 0 dB, as the engine caps it", () => {
    const s = session([track(1, "Lead", { sends: [{ bus: "verb", gain_db: 3 }] })], { buses: [{ id: 1, name: "verb", inputs: [] }] });
    expect(buildPatchGraph(s).cables.find((c) => c.kind === "send")).toMatchObject({ levelDb: 0 });
  });

  it("marks a bus that nothing feeds as silent", () => {
    const s = session([track(1, "Lead")], { buses: [{ id: 1, name: "spare", inputs: [] }] });
    const graph = buildPatchGraph(s);
    expect(graph.boxes.get(busBoxId(1))).toMatchObject({ fed: false });
    expect(cable(graph, busBoxId(1), MIX_BOX_ID)).toMatchObject({ audible: false });
  });

  it("carries the bus level from the master mix onto the bus cable", () => {
    const s = session([track(1, "Kick")], { buses: [{ id: 1, name: "drums", inputs: [1] }], master_mix: [{ bus: "drums", gain_db: -3 }] });
    expect(cable(buildPatchGraph(s), busBoxId(1), MIX_BOX_ID)).toMatchObject({ levelDb: -3 });
  });

  it("joins two track faders with a duck that uses their t_<id> names", () => {
    const s = session([track(1, "Kick"), track(2, "Bass")], { ducks: [{ trigger: "t_1", target: "t_2", amount_db: -6 }] });
    expect(buildPatchGraph(s).cables.find((c) => c.kind === "duck")).toMatchObject({ from: faderBoxId(1), to: faderBoxId(2), amountDb: -6 });
  });

  it("reports a send to a missing bus and a duck with an unknown end instead of drawing them", () => {
    const s = session([track(1, "Lead", { sends: [{ bus: "gone" }] })], { ducks: [{ trigger: "nobody", target: "t_1", amount_db: -3 }] });
    const graph = buildPatchGraph(s);
    expect(graph.cables.some((c) => c.kind === "send" || c.kind === "duck")).toBe(false);
    expect(graph.problems).toHaveLength(2);
  });

  it("shows a folder's members and not the folder, and silences the members of a muted folder", () => {
    const s = session([track(9, "Drums", { is_group: true, muted: true }), track(1, "Kick", { group_id: 9 }), track(2, "Bass")]);
    const graph = buildPatchGraph(s);
    expect(graph.rows.map((r) => r.id)).toEqual(["track:1", "track:2", "master"]);
    expect(graph.rows[0]!.groupName).toBe("Drums");
    expect(cable(graph, faderBoxId(1), MIX_BOX_ID)!.audible).toBe(false);
    expect(cable(graph, faderBoxId(2), MIX_BOX_ID)!.audible).toBe(true);
  });

  it("silences the tracks that are not soloed while another one is", () => {
    const graph = buildPatchGraph(session([track(1, "Kick", { solo: true }), track(2, "Bass"), track(3, "Click", { solo_defeat: true })]));
    expect([1, 2, 3].map((id) => cable(graph, faderBoxId(id), MIX_BOX_ID)!.audible)).toEqual([true, false, true]);
  });
});

describe("buildPatchGraph effects", () => {
  it("shows the effects after a sound's adsr inside the sound, with a place to insert before each", () => {
    const s = session([track(1, "Pad", { instrument: "saw(@pitch) -> adsr(0.01, 0.2, 0.5, 0.3) -> chorus(0.3, 5, 0.3)", effects: [fx("reverb", [0.6, 0.5, 0.3])] })]);
    const graph = buildPatchGraph(s);
    expect(rowKinds(graph, "track:1")).toEqual(["sound", "sound-effect:chorus", "effect:reverb", "fader"]);
    expect(graph.rows[0]!.soundBoxIds).toEqual([soundBoxId(1), soundEffectBoxId(1, 0)]);
    const owner = { kind: "track" as const, trackId: 1 };
    expect(cable(graph, soundBoxId(1), soundEffectBoxId(1, 0))).toMatchObject({ kind: "chain", insert: { owner: { kind: "sound", trackId: 1 }, index: 0 } });
    expect(cable(graph, soundEffectBoxId(1, 0), effectBoxId(owner, 0))).toMatchObject({ insert: { owner, index: 0 } });
    expect(cable(graph, effectBoxId(owner, 0), faderBoxId(1))).toMatchObject({ insert: { owner, index: 1 } });
  });

  it("does not split the sounds of a track whose phrases play several sounds", () => {
    const s: Session = session([track(1, "Keys", { clips: [
      { id: 1, start_bars: 0, length_bars: 1, notes: [], pattern_id: 1 },
      { id: 2, start_bars: 1, length_bars: 1, notes: [], pattern_id: 2 },
    ] })], {
      patterns: [{ id: 1, notes: [], length_beats: 4, instrument_id: 1 }, { id: 2, notes: [], length_beats: 4, instrument_id: 2 }],
      instruments: [
        { id: 1, name: "Piano", expression: "sine(@pitch) -> adsr(0.01, 0.1, 0.5, 0.2) -> chorus(0.3, 5, 0.3)", kind: "melodic" },
        { id: 2, name: "Organ", expression: "square(@pitch)", kind: "melodic" },
      ],
    });
    const graph = buildPatchGraph(s);
    const sound = graph.boxes.get(soundBoxId(1))!;
    expect(sound.kind === "sound" && sound.sounds.map((x) => x.name)).toEqual(["Piano", "Organ"]);
    expect(rowKinds(graph, "track:1")).toEqual(["sound", "fader"]);
  });

  it("marks switched-off effects and bypassed chains", () => {
    const s = session([
      track(1, "A", { effects: [fx("lpf", [1000, 0.3], false), fx("drive", [0.3])] }),
      track(2, "B", { effects: [fx("drive", [0.3])], fx_bypass: true }),
    ], { master_effects: [fx("limit", [-1, 0.05])], master_fx_bypass: true });
    const graph = buildPatchGraph(s);
    const bypass = (id: string) => { const box = graph.boxes.get(id)!; return box.kind === "effect" ? box.bypass : "not an effect"; };
    expect(bypass(effectBoxId({ kind: "track", trackId: 1 }, 0))).toBe("off");
    expect(bypass(effectBoxId({ kind: "track", trackId: 1 }, 1))).toBe(null);
    expect(bypass(effectBoxId({ kind: "track", trackId: 2 }, 0))).toBe("chain");
    expect(bypass(effectBoxId({ kind: "master" }, 0))).toBe("chain");
  });

  it("reads a track's shared chain, which the engine plays instead of its own list", () => {
    const s = session([track(1, "A", { effects: [fx("drive", [0.3])], effect_chain_id: 5 })], { effect_chains: [{ id: 5, effects: [fx("reverb", [0.6, 0.5, 0.3])] }] });
    expect(rowKinds(buildPatchGraph(s), "track:1")).toEqual(["sound", "effect:reverb", "fader"]);
  });

  it("lets a new effect go at the end of a bus chain and the master chain", () => {
    const s = session([track(1, "A")], { buses: [{ id: 1, name: "b", inputs: [1] }] });
    const graph = buildPatchGraph(s);
    expect(cable(graph, busBoxId(1), MIX_BOX_ID)).toMatchObject({ insert: { owner: { kind: "bus", busId: 1 }, index: 0 } });
    expect(cable(graph, MIX_BOX_ID, OUTPUT_BOX_ID)).toMatchObject({ insert: { owner: { kind: "master" }, index: 0 } });
  });
});

describe("layoutPatchGraph", () => {
  const overlaps = (a: { x: number; y: number; width: number; height: number }, b: typeof a) =>
    a.x < b.x + b.width && b.x < a.x + a.width && a.y < b.y + b.height && b.y < a.y + a.height;

  it("lines up the faders, keeps boxes apart and runs every signal cable to the right", () => {
    const graph = buildPatchGraph(rustDemo());
    const layout = layoutPatchGraph(graph);
    const faders = [...graph.boxes.values()].filter((b) => b.kind === "fader").map((b) => layout.boxes.get(b.id)!.x);
    expect(new Set(faders).size).toBe(1);
    const rects = [...layout.boxes.values()];
    rects.forEach((a, i) => rects.slice(i + 1).forEach((b) => expect(overlaps(a, b)).toBe(false)));
    for (const c of graph.cables.filter((x) => x.kind !== "duck")) {
      const points = layout.cables.get(c.id)!;
      points.slice(1).forEach((p, i) => expect(p.x, c.id).toBeGreaterThanOrEqual(points[i]!.x));
      expect(points[points.length - 1]!.x, c.id).toBeGreaterThan(points[0]!.x);
    }
  });

  it("puts the buses right of the faders, near the tracks that feed them, and the master at the far right", () => {
    const graph = buildPatchGraph(rustDemo());
    const layout = layoutPatchGraph(graph);
    const faderRight = layout.boxes.get(faderBoxId(1))!.x + layout.boxes.get(faderBoxId(1))!.width;
    expect(layout.boxes.get(busBoxId(1))!.x).toBeGreaterThan(faderRight);
    expect(layout.rows.get("bus:1")!.y).toBe(layout.rows.get("track:1")!.y);
    expect(layout.rows.get("bus:2")!.y).toBe(layout.rows.get("track:3")!.y);
    const rightmost = Math.max(...[...layout.boxes.entries()].filter(([id]) => !id.startsWith("master")).map(([, r]) => r.x + r.width));
    expect(layout.boxes.get(MIX_BOX_ID)!.x).toBeGreaterThan(rightmost);
  });

  it("keeps two buses fed by the same track from sitting on each other", () => {
    const s = session([track(1, "A", { sends: [{ bus: "b" }] })], { buses: [{ id: 1, name: "a", inputs: [1] }, { id: 2, name: "b", inputs: [] }] });
    const layout = layoutPatchGraph(buildPatchGraph(s));
    expect(Math.abs(layout.rows.get("bus:1")!.y - layout.rows.get("bus:2")!.y)).toBeGreaterThanOrEqual(104);
  });

  it("wraps the sound and its own effects in one outline that stops before the track's effects", () => {
    const s = session([track(1, "Pad", { instrument: "saw(@pitch) -> adsr(0.01, 0.2, 0.5, 0.3) -> chorus(0.3, 5, 0.3)", effects: [fx("reverb", [0.6, 0.5, 0.3])] })]);
    const graph = buildPatchGraph(s);
    const layout = layoutPatchGraph(graph);
    const outline = layout.soundOutlines.get("track:1")!;
    for (const id of [soundBoxId(1), soundEffectBoxId(1, 0)]) {
      const r = layout.boxes.get(id)!;
      expect(r.x).toBeGreaterThan(outline.x);
      expect(r.x + r.width).toBeLessThan(outline.x + outline.width);
    }
    const reverb = layout.boxes.get(effectBoxId({ kind: "track", trackId: 1 }, 0))!;
    expect(reverb.x - (outline.x + outline.width)).toBeGreaterThanOrEqual(BOX_GAP / 2);
  });

  it("lays out thirty tracks in thirty rows with the master in the middle", () => {
    const tracks = Array.from({ length: 30 }, (_, i) => track(i + 1, `T${i + 1}`, { effects: i % 3 === 0 ? [fx("drive", [0.3])] : [] }));
    const graph = buildPatchGraph(session(tracks));
    const layout = layoutPatchGraph(graph);
    expect(layout.height).toBe(30 * 104);
    const master = layout.rows.get("master")!;
    expect(master.y).toBeGreaterThan(layout.height / 2 - 104);
    expect(master.y).toBeLessThan(layout.height / 2);
  });
});

/** Each cable that runs through a box it does not connect to, as
 *  "cable id crosses box id". A cable may touch the boxes at its two ends. */
function crossings(graph: PatchGraph, layout: PatchLayout): string[] {
  const hits: string[] = [];
  for (const c of graph.cables) {
    const points = layout.cables.get(c.id)!;
    for (const [id, rect] of layout.boxes) {
      if (id === c.from || id === c.to) continue;
      if (points.slice(1).some((p, i) => segmentHitsRect(points[i]!, p, rect))) hits.push(`${c.id} crosses ${id}`);
    }
  }
  return hits;
}

/** Whether the segment from `a` to `b` passes inside `r`, by clipping the
 *  segment to the rectangle. */
function segmentHitsRect(a: Point, b: Point, r: Rect): boolean {
  let t0 = 0, t1 = 1;
  const dx = b.x - a.x, dy = b.y - a.y;
  const edges: [number, number][] = [[-dx, a.x - r.x], [dx, r.x + r.width - a.x], [-dy, a.y - r.y], [dy, r.y + r.height - a.y]];
  for (const [p, q] of edges) {
    if (p === 0) { if (q <= 0) return false; continue; }
    const t = q / p;
    if (p < 0) t0 = Math.max(t0, t); else t1 = Math.min(t1, t);
    if (t0 >= t1) return false;
  }
  return true;
}

describe("cable routing", () => {
  it("finds a cable that runs through a box, so the check below can fail", () => {
    const graph = buildPatchGraph(session([track(1, "A"), track(2, "B")]));
    const layout = layoutPatchGraph(graph);
    const a = layout.boxes.get(faderBoxId(1))!, b = layout.boxes.get(faderBoxId(2))!;
    layout.cables.set(graph.cables[0]!.id, [{ x: a.x - 10, y: b.y + 10 }, { x: b.x + b.width + 10, y: b.y + 10 }]);
    expect(crossings(graph, layout).length).toBeGreaterThan(0);
  });

  it("runs no cable of the demo through a box it does not connect to", () => {
    const graph = buildPatchGraph(rustDemo());
    expect(crossings(graph, layoutPatchGraph(graph))).toEqual([]);
  });

  it("runs no cable of the demo through a box when tracks also send copies to the buses", () => {
    const demo = rustDemo();
    const s: Session = {
      ...demo,
      tracks: demo.tracks.map((t) => (t.name === "Lead" || t.name === "Arp" ? { ...t, sends: [{ bus: "pad_bus", gain_db: -9 }] } : t)),
      ducks: [...(demo.ducks ?? []), { trigger: "t_1", target: "t_2", amount_db: -4 }, { trigger: "t_1", target: "t_6", amount_db: -3 }],
    };
    const graph = buildPatchGraph(s);
    expect(crossings(graph, layoutPatchGraph(graph))).toEqual([]);
  });

  it("runs no cable through a box in a song with thirty tracks, four buses, sends and ducks", () => {
    const tracks = Array.from({ length: 30 }, (_, i) => track(i + 1, `T${i + 1}`, {
      effects: Array.from({ length: i % 4 }, () => fx("drive", [0.3])),
      sends: i % 5 === 0 ? [{ bus: "verb", gain_db: -12 }] : i % 7 === 0 ? [{ bus: "delay" }] : [],
    }));
    const s = session(tracks, {
      buses: [
        { id: 1, name: "drums", inputs: [1, 2, 3, 4, 5], effects: [fx("compress", [-16, 3, 0.008, 0.14, 10.5])] },
        { id: 2, name: "verb", inputs: [], effects: [fx("reverb", [0.7, 0.26, 0.22]), fx("lpf", [6000, 0.1])] },
        { id: 3, name: "keys", inputs: [20, 21, 22], effects: [fx("chorus", [0.3, 5, 0.3]), fx("hpf", [200, 0.1]), fx("delay", [0.3, 0.3, 0.2])] },
        { id: 4, name: "delay", inputs: [], effects: [fx("delay", [0.25, 0.4, 0.3])] },
      ],
      ducks: [
        { trigger: "t_1", target: "keys", amount_db: -6 },
        { trigger: "drums", target: "t_12", amount_db: -4 },
        { trigger: "t_30", target: "t_2", amount_db: -3 },
        { trigger: "verb", target: "delay", amount_db: -2 },
      ],
    });
    const graph = buildPatchGraph(s);
    const layout = layoutPatchGraph(graph);
    expect(crossings(graph, layout)).toEqual([]);
    const rects = [...layout.boxes.entries()];
    rects.forEach(([a, ra], i) => rects.slice(i + 1).forEach(([b, rb]) =>
      expect(ra.x < rb.x + rb.width && rb.x < ra.x + ra.width && ra.y < rb.y + rb.height && rb.y < ra.y + ra.height, `${a} on ${b}`).toBe(false)));
  });

  it("brings every cable into the master through one point on the mix", () => {
    const graph = buildPatchGraph(rustDemo());
    const layout = layoutPatchGraph(graph);
    const ends = graph.cables.filter((c) => c.to === MIX_BOX_ID).map((c) => { const points = layout.cables.get(c.id)!; return points[points.length - 1]!; });
    expect(new Set(ends.map((p) => `${p.x},${p.y}`)).size).toBe(1);
  });
});

describe("soundStages", () => {
  it("says the source and the main stages in plain words", () => {
    expect(soundStages("supersaw(@pitch, 9, 20, 0.9) -> lpf(1200, 0.3) -> adsr(0.01, 0.2, 0.5, 0.3)")).toBe("supersaw → low-pass → envelope");
    expect(soundStages("saw(@pitch) -> lpf(420 + @velocity*600, 0.5)")).toBe("saw → low-pass");
    expect(soundStages("kick(0.9)")).toBe("kick drum");
  });

  it("leaves out the sound's own effects, which have boxes of their own", () => {
    expect(soundStages("saw(@pitch) -> adsr(0.01, 0.2, 0.5, 0.3) -> chorus(0.3, 5, 0.3)")).toBe("saw → envelope");
  });

  it("says nothing for an expression it cannot read", () => {
    expect(soundStages("not a synth")).toBeUndefined();
    expect(soundStages("")).toBeUndefined();
    expect(soundStages(undefined)).toBeUndefined();
  });
});

describe("effectSummary", () => {
  it("says the settings that tell most about an effect", () => {
    expect(effectSummary(fx("lpf", [2400, 0.2]))).toBe("2.4 kHz · resonance 0.2");
    expect(effectSummary(fx("compress", [-16, 3, 0.008, 0.14]))).toBe("−16 dB · 3:1");
    expect(effectSummary(fx("delay", [0.3629, 0.28, 0.24]))).toBe("363 ms · feedback 0.28");
    expect(effectSummary(fx("delay", [0.3629, 0.28, 0.24, 0.75]))).toBe("1/8 dotted · feedback 0.28");
    expect(effectSummary(fx("reverb", [0.7, 0.26, 0.22]))).toBe("size 0.7 · mix 0.22");
  });

  it("says a setting that a curve drives is automated", () => {
    expect(effectSummary({ ...fx("lpf", [2400, 0.2]), param_automation: { 0: [{ beat: 0, value: 1 }, { beat: 4, value: 2 }] } })).toBe("cutoff auto · resonance 0.2");
  });
});

import { expect, it } from "vitest";
import { KIT_PRESETS } from "./presets";
import { GM_KIT, drumKitAsPads, parseKit } from "./kit";
import { appendDrumTrack } from "./sessionCreate";
import { addSoundToWorkspace } from "./phraseWorkspace";
import type { Session } from "./types";

const empty = { bpm: 120, time_signature: [4, 4], tracks: [], instruments: [], patterns: [] } as unknown as Session;

it("gives every drum kit the picker offers pads a person can edit", () => {
  for (const preset of KIT_PRESETS) expect(parseKit(preset.expression), preset.name).not.toBeNull();
});

it("gives a new drum track the GM kit of pads, named Drums", () => {
  const { session } = appendDrumTrack(empty);
  expect(parseKit(session.tracks[0]!.instrument)?.pads.map((pad) => pad.pitch)).toEqual(GM_KIT.pads.map((pad) => pad.pitch));
  expect(session.tracks[0]!.name).toBe("Drums 1");
});

it("turns the built-in drum kit into pads and keeps the effects after it", () => {
  expect(parseKit(drumKitAsPads("drum_kit()")!)?.pads).toHaveLength(11);
  expect(parseKit(drumKitAsPads("drum_kit() -> reverb(0.3)")!)?.after).toBe(" -> reverb(0.3)");
  expect(drumKitAsPads("saw(@pitch)")).toBeNull();
});

it("adds a second sound when the sidebar adds a sound the song already has", () => {
  const gm = KIT_PRESETS.find((preset) => preset.name === "GM drum kit")!;
  const once = addSoundToWorkspace(empty, gm.expression, gm.name);
  const twice = addSoundToWorkspace(once, gm.expression, gm.name);
  expect(twice.instruments!.map((sound) => sound.name)).toEqual(["GM drum kit", "GM drum kit 2"]);
});

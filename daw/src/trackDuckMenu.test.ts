import { expect, it } from "vitest";
import { parseKit } from "./kit";
import { duckTriggerItems } from "./trackDuckMenu";
import type { PadsOf } from "./trackDucks";
import type { Track } from "./types";

const track = (id: number, name: string, instrument = "sine(@pitch)"): Track => ({ id, name, instrument, clips: [] });
const drums = track(4, "Drums", 'kit {\n  C2: pad("Kick", kick(0.72)),\n  F#2: pad("Closed hat", hat(0.035)),\n}');
const bass = track(2, "Bass");
const padsOf: PadsOf = (t) => parseKit(t.instrument)?.pads ?? [];

it("lists the suggested pad once, at the top", () => {
  const labels = duckTriggerItems(bass, [drums, bass], [], padsOf, () => {})
    .flatMap((item) => (item.type === "item" ? [item.label] : []));
  expect(labels).toEqual(["Drums ▸ Kick plays", "Drums plays", "Drums ▸ Closed hat plays"]);
});

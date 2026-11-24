import { describe, expect, it, vi } from "vitest";
import { parseKit } from "./kit";
import type { MenuItem } from "./contextMenu";
import { duckTargetItems, duckTriggerItems } from "./trackDuckMenu";
import type { PadsOf } from "./trackDucks";
import type { Duck, Track } from "./types";

const track = (id: number, name: string, instrument = "sine(@pitch)"): Track => ({ id, name, instrument, clips: [] });
const drums = track(4, "Drums", 'kit {\n  C2: pad("Kick", kick(0.72)),\n  F#2: pad("Closed hat", hat(0.035)),\n}');
const bass = track(2, "Bass");
const padsOf: PadsOf = (t) => parseKit(t.instrument)?.pads ?? [];

it("lists the suggested pad once, at the top", () => {
  const labels = duckTriggerItems(bass, [drums, bass], [], padsOf, () => {})
    .flatMap((item) => (item.type === "item" ? [item.label] : []));
  expect(labels).toEqual(["Drums ▸ Kick plays", "Drums plays", "Drums ▸ Closed hat plays"]);
});

describe("the menu on a pad that picks what it ducks", () => {
  const keys = track(3, "Keys");
  const folder: Track = { ...track(9, "Folder"), is_group: true };
  const items = (ducks: Duck[] = [], tracks = [drums, keys, bass, folder]) => duckTargetItems(drums, 36, "Kick", tracks, ducks, () => {});
  const rows = (menu: MenuItem[]) => menu.flatMap((item) => (item.type === "item" ? [[item.label, item.hint ?? "", !!item.disabled]] : []));

  it("lists the other tracks but no folder, a bass first and suggested", () => {
    expect(rows(items())).toEqual([
      ["While Kick plays, make quieter:", "", true], ["Bass", "Suggested", false], ["Keys", "", false],
    ]);
  });

  it("shows a track the pad already ducks as taken, and suggests nothing then", () => {
    const ducks: Duck[] = [{ trigger: "t_4", trigger_pad: 36, target: "t_2", amount_db: -8 }];
    expect(rows(items(ducks)).slice(1)).toEqual([["Keys", "", false], ["Bass", "Already", true]]);
  });

  it("still offers a track that another pad of the kit ducks", () => {
    const ducks: Duck[] = [{ trigger: "t_4", trigger_pad: 42, target: "t_2", amount_db: -8 }];
    expect(rows(items(ducks))[1]).toEqual(["Bass", "Suggested", false]);
  });

  it("hands the picked track's id to the caller", () => {
    const onPick = vi.fn();
    const menu = duckTargetItems(drums, 36, "Kick", [drums, bass], [], onPick);
    const pick = menu.find((item): item is Extract<MenuItem, { type: "item" }> => item.type === "item" && item.label === "Bass");
    pick!.onSelect();
    expect(onPick).toHaveBeenCalledWith(2);
  });

  it("says so when there is no other track", () => {
    expect(rows(items([], [drums, folder]))).toEqual([["No other tracks to duck", "", true]]);
  });
});

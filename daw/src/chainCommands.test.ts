import { describe, expect, it } from "vitest";
import { chainCommands, chainDestination } from "./chainCommands";
import type { UserEffectChain } from "./effects";

const vocal: UserEffectChain = { name: "Vocal", description: "", chain: [{ kind: "comp", params: [-18, 4], enabled: true }] };

describe("adding a saved chain from the command palette", () => {
  it("offers one entry per saved chain, with the chain's name", () => {
    expect(chainCommands([vocal, { ...vocal, name: "Drums" }]).map((c) => c.label)).toEqual(["Add chain: Vocal", "Add chain: Drums"]);
  });

  it("adds the chain to the track, bus or master the Track panel shows", () => {
    expect(chainDestination({ kind: "track", trackId: 3 }, 1)).toEqual({ kind: "track", trackId: 3 });
    expect(chainDestination({ kind: "bus", busId: 2 }, 1)).toEqual({ kind: "bus", busId: 2 });
    expect(chainDestination({ kind: "master" }, 1)).toEqual({ kind: "master" });
  });

  it("adds the chain to the selected track when the Track panel shows no track, bus or master", () => {
    expect(chainDestination(null, 1)).toEqual({ kind: "track", trackId: 1 });
    expect(chainDestination({ kind: "sound" }, 1)).toEqual({ kind: "track", trackId: 1 });
  });

  it("has no place for the chain without a Track panel or one selected track", () => {
    expect(chainDestination(null, null)).toBeNull();
  });
});

// @vitest-environment jsdom
import { describe, expect, it } from "vitest";
import { dragHitOf, dropLineOf, placeOfHit } from "./effectDrag";

function element(html: string, selector: string): Element {
  document.body.innerHTML = html;
  return document.querySelector(selector)!;
}

describe("what a dragged effect row is over", () => {
  it("reads a row and the half of it under the pointer", () => {
    const name = element(`<li data-effect-key="own:2"><span id="name">Delay</span></li>`, "#name");
    expect(dragHitOf(name, -1)).toEqual({ kind: "row", group: "own", index: 2, half: "upper" });
    expect(dragHitOf(name, 1)).toEqual({ kind: "row", group: "own", index: 2, half: "lower" });
  });

  it("reads a track header, a mixer strip and a bus strip", () => {
    expect(dragHitOf(element(`<div data-track-id="7"><b id="x"></b></div>`, "#x"), 0)).toEqual({ kind: "track", trackId: 7 });
    expect(dragHitOf(element(`<div data-mixer-strip="3"><b id="x"></b></div>`, "#x"), 0)).toEqual({ kind: "track", trackId: 3 });
    expect(dragHitOf(element(`<div data-bus-strip="Reverb"><b id="x"></b></div>`, "#x"), 0)).toEqual({ kind: "bus", busName: "Reverb" });
  });

  it("reads the master strip", () => {
    expect(dragHitOf(element(`<div data-master-strip><b id="x"></b></div>`, "#x"), 0)).toEqual({ kind: "master" });
  });

  it("is nothing over the rest of the page", () => {
    expect(dragHitOf(element(`<main id="x"></main>`, "#x"), 0)).toBeNull();
    expect(dragHitOf(null, 0)).toBeNull();
  });
});

describe("where a dragged effect row lands", () => {
  const shape = { sound: 1, own: 3, addGroup: "own" as const };

  it("lands before a row from its upper half and after it from its lower half", () => {
    expect(placeOfHit({ kind: "row", group: "own", index: 0, half: "upper" }, shape)).toEqual({ group: "own", index: 0 });
    expect(placeOfHit({ kind: "row", group: "own", index: 0, half: "lower" }, shape)).toEqual({ group: "own", index: 1 });
  });

  it("lands in the sound only from the sound's own places", () => {
    expect(placeOfHit({ kind: "into-sound" }, shape)).toEqual({ group: "sound", index: 1 });
    expect(placeOfHit({ kind: "caption", group: "sound" }, shape)).toEqual({ group: "sound", index: 0 });
    expect(placeOfHit({ kind: "end" }, shape)).toEqual({ group: "own", index: 3 });
  });

  it("draws the line above the row a drop goes before, and below the last row at the end", () => {
    expect(dropLineOf({ group: "own", index: 0 }, shape)).toEqual({ key: "own:0", edge: "before" });
    expect(dropLineOf({ group: "own", index: 3 }, shape)).toEqual({ key: "own:2", edge: "after" });
    expect(dropLineOf({ group: "sound", index: 0 }, { sound: 0, own: 2, addGroup: "own" })).toBeNull();
  });
});

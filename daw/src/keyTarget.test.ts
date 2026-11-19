// @vitest-environment jsdom
import { afterEach, describe, expect, it } from "vitest";

import { keyBelongsToField } from "./keyTarget";

afterEach(() => { document.body.innerHTML = ""; });

const make = (html: string) => {
  document.body.innerHTML = html;
  return document.body.firstElementChild;
};

describe("keyBelongsToField", () => {
  it("gives a text field every key, Space included", () => {
    expect(keyBelongsToField(" ", make("<input>"))).toBe(true);
    expect(keyBelongsToField("z", make("<textarea></textarea>"))).toBe(true);
  });

  it("lets Space play and stop while a slider has focus", () => {
    expect(keyBelongsToField(" ", make('<input type="range">'))).toBe(false);
  });

  it("keeps the arrow keys on a focused slider", () => {
    expect(keyBelongsToField("ArrowLeft", make('<input type="range">'))).toBe(true);
  });

  it("gives the app every key on the page and on buttons", () => {
    expect(keyBelongsToField(" ", document.body)).toBe(false);
    expect(keyBelongsToField("ArrowLeft", make("<button>x</button>"))).toBe(false);
  });
});

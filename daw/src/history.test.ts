import { describe, expect, it } from "vitest";

import { createSessionHistory } from "./history";
import type { Session } from "./types";

const blank: Session = {
  bpm: 120,
  time_signature: [4, 4],
  tracks: [],
};

describe("session recovery history", () => {
  it("restores as dirty without manufacturing a blank undo step", () => {
    const history = createSessionHistory(blank);
    const recovered = { ...blank, bpm: 132 };

    history.restoreSession(recovered);
    expect(history.session()).toBe(recovered);
    expect(history.isDirty()).toBe(true);
    expect(history.canUndo()).toBe(false);

    history.markSaved(recovered);
    expect(history.isDirty()).toBe(false);
  });
});

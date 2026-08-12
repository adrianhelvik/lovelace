// @vitest-environment jsdom
import { fireEvent, render, screen } from "@solidjs/testing-library";
import { describe, expect, it, vi } from "vitest";

import TrackAudibilityButtons from "./components/TrackAudibilityButtons";

describe("track audibility controls", () => {
  it("preserves Alt-click as the exclusive-solo gesture", async () => {
    const onToggleSolo = vi.fn();

    render(() => (
      <TrackAudibilityButtons
        trackName="Lead"
        muted={false}
        solo={false}
        soloDefeat={false}
        collapsed={false}
        onToggleMute={() => {}}
        onToggleSolo={onToggleSolo}
      />
    ));

    await fireEvent.click(screen.getByRole("button", { name: "solo track Lead" }), {
      altKey: true,
    });

    expect(onToggleSolo).toHaveBeenCalledWith(true);
  });
});

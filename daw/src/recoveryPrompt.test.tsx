// @vitest-environment jsdom
import { fireEvent, render, waitFor } from "@solidjs/testing-library";
import { describe, expect, it, vi } from "vitest";

import RecoveryPrompt from "./components/RecoveryPrompt";
import type { RecoveryDraft } from "./recovery";

const draft: RecoveryDraft = {
  version: 1,
  project_path: null,
  updated_at_ms: Date.UTC(2026, 7, 12, 10, 30),
  source_draft: {
    text: "song unfinished {",
    baseline: "song safe { }",
  },
  recording_draft: null,
  session: {
    bpm: 120,
    time_signature: [4, 4],
    tracks: [
      {
        id: 1,
        name: "Lead",
        instrument: "sine(@pitch)",
        clips: [
          {
            id: 1,
            start_bars: 0,
            length_bars: 1,
            notes: [
              {
                pitch: 60,
                start_beats: 0,
                length_beats: 1,
                velocity: 0.8,
              },
            ],
          },
        ],
      },
    ],
  },
};

describe("startup recovery prompt", () => {
  it("makes recovery primary and exposes what will be restored", async () => {
    const recover = vi.fn();
    const discard = vi.fn();
    const view = render(() => (
      <RecoveryPrompt
        draft={draft}
        busy={false}
        onRecover={recover}
        onDiscard={discard}
      />
    ));

    expect(view.getByRole("dialog").textContent).toContain("Untitled sketch");
    expect(view.getByRole("dialog").textContent).toContain(
      "1 track·1 clip·1 note",
    );
    expect(view.getByRole("dialog").textContent).toContain(
      "Includes an unapplied Lovelace source draft",
    );
    const recoverButton = view.getByRole("button", { name: "Recover work" });
    await waitFor(() => expect(document.activeElement).toBe(recoverButton));
    await fireEvent.click(recoverButton);
    expect(recover).toHaveBeenCalledOnce();
    expect(discard).not.toHaveBeenCalled();
  });

  it("discards only through the explicit secondary action", async () => {
    const recover = vi.fn();
    const discard = vi.fn();
    const view = render(() => (
      <RecoveryPrompt
        draft={{ ...draft, source_draft: null }}
        busy={false}
        onRecover={recover}
        onDiscard={discard}
      />
    ));

    await fireEvent.keyDown(view.getByRole("dialog"), { key: "Escape" });
    expect(recover).not.toHaveBeenCalled();
    expect(discard).not.toHaveBeenCalled();
    await fireEvent.click(
      view.getByRole("button", { name: "Discard recovery" }),
    );
    expect(discard).toHaveBeenCalledOnce();
  });

  it("makes an interrupted take explicit before recovery", () => {
    const view = render(() => (
      <RecoveryPrompt
        draft={{
          ...draft,
          source_draft: null,
          recording_draft: {
            segment_paths: ["/recovery/take-1.wav"],
            target_track_id: 1,
            sample_rate: 48_000,
            channels: 1,
            duration_secs: 6.25,
            start_beat: 4,
            latency_hint_ms: 0,
          },
        }}
        busy={false}
        onRecover={() => {}}
        onDiscard={() => {}}
      />
    ));

    expect(view.getByRole("dialog").textContent).toContain(
      "Includes 6.3s from an interrupted microphone take",
    );
    expect(
      view.getByRole("button", { name: "Recover work + take" }),
    ).toBeTruthy();
  });
});

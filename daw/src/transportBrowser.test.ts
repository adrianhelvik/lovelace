import { createRoot } from "solid-js";
import { expect, it, vi } from "vitest";

import { createTransport, sameLoop } from "./transport";
import type { Session } from "./types";

// A plain browser has no engine.
vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn(), isTauri: () => false }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(() => Promise.resolve(() => {})) }));

const session: Session = { bpm: 120, time_signature: [4, 4], tracks: [] };

it("remembers a loop it was told in a plain browser, so playback does not send it again", async () => {
  await createRoot(async (dispose) => {
    const transport = createTransport();
    const loop = transport.loopFor(session);
    expect(await transport.sendLoop(loop)).toBe(true);
    expect(sameLoop(loop, transport.engineLoop())).toBe(true);
    dispose();
  });
});

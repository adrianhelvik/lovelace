import { invoke } from "@tauri-apps/api/core";
import { createRoot, createSignal } from "solid-js";
import { describe, expect, it, vi } from "vitest";

import { createLaceSourceDocument } from "./laceSource";
import type { Session } from "./types";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));

const session = (bpm: number): Session => ({
  bpm,
  time_signature: [4, 4],
  master_volume: 1,
  tracks: [],
});

describe("source document synchronization", () => {
  it("does not emit while closed and ignores an older session response", async () => {
    let resolveFirst: (source: string) => void = () => {};
    const first = new Promise<string>((resolve) => {
      resolveFirst = resolve;
    });
    vi.mocked(invoke)
      .mockImplementationOnce(() => first)
      .mockResolvedValueOnce("second source");

    let dispose = () => {};
    let setActive!: (active: boolean) => void;
    let setSession!: (session: Session) => void;
    let source!: () => string;
    createRoot((rootDispose) => {
      dispose = rootDispose;
      const [active, updateActive] = createSignal(false);
      const [current, updateSession] = createSignal<Session | null>(session(120));
      setActive = updateActive;
      setSession = updateSession;
      source = createLaceSourceDocument(current, active).source;
    });

    expect(invoke).not.toHaveBeenCalled();
    setActive(true);
    setSession(session(128));
    await Promise.resolve();
    await Promise.resolve();
    expect(source()).toBe("second source");

    resolveFirst("stale first source");
    await Promise.resolve();
    await Promise.resolve();
    expect(source()).toBe("second source");
    dispose();
  });
});

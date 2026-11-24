import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { createStatusLabel, reportExportFailure, saveOrReport } from "./fileFeedback";
import { rejectedWith } from "./testing/rejectedWith";
import { dismissToast, toastList } from "./toasts";

describe("save feedback", () => {
  let log: { mockRestore: () => void };
  beforeEach(() => { log = vi.spyOn(console, "error").mockImplementation(() => {}); });
  afterEach(() => {
    for (const toast of toastList()) dismissToast(toast.id);
    log.mockRestore();
  });

  it("returns the saved path and shows no error", async () => {
    await expect(saveOrReport("/songs/demo.lvld", () => Promise.resolve("/songs/demo.lvld"))).resolves.toBe("/songs/demo.lvld");
    expect(toastList()).toEqual([]);
  });

  it("shows an error toast with the file name when the write fails", async () => {
    const raw = "io: Permission denied (os error 13)";
    await expect(saveOrReport("/songs/demo.lvld", rejectedWith(raw))).resolves.toBeNull();
    expect(toastList()).toMatchObject([{ kind: "error", message: "Couldn't save demo.lvld. You don't have permission to write there." }]);
    expect(log).toHaveBeenCalledWith("save failed", raw);
  });

  it("shows a general sentence when the file is not known yet", async () => {
    await saveOrReport(null, () => Promise.reject(new Error("json: key must be a string")));
    expect(toastList()).toMatchObject([{ kind: "error", message: 'Couldn\'t save the project. The error says: "json: key must be a string". Try again.' }]);
  });

  it("says the engine is missing in a plain browser, and where to save instead", async () => {
    await saveOrReport(null, () => Promise.reject(new TypeError("Cannot read properties of undefined (reading 'invoke')")));
    expect(toastList()).toMatchObject([{ kind: "error", message: "Couldn't save the project. This browser has no Lovelace engine. Open the project in the Lovelace app." }]);
  });

  it("returns null without a toast when the save dialog is cancelled", async () => {
    await expect(saveOrReport(null, () => Promise.resolve(null))).resolves.toBeNull();
    expect(toastList()).toEqual([]);
  });
});

describe("export feedback", () => {
  afterEach(() => { for (const toast of toastList()) dismissToast(toast.id); });

  it("shows an export failure as an error toast", () => {
    const log = vi.spyOn(console, "error").mockImplementation(() => {});
    reportExportFailure("the audio file", "io: No space left on device (os error 28)");
    expect(toastList()).toMatchObject([{ kind: "error", message: "Couldn't export the audio file. The disk is full." }]);
    log.mockRestore();
  });
});

describe("header status label", () => {
  beforeEach(() => vi.useFakeTimers());
  afterEach(() => vi.useRealTimers());

  it("keeps a second export's progress label when the first export's label expires", () => {
    let label: string | null = null;
    const status = createStatusLabel((next) => { label = next; });
    const first = status.begin("rendering…");
    first.finish("bounced a.wav");
    vi.advanceTimersByTime(1000);
    status.begin("rendering…");
    vi.advanceTimersByTime(4000);
    expect(label).toBe("rendering…");
  });

  it("does not clear a newer label when an older export is cancelled", () => {
    let label: string | null = null;
    const status = createStatusLabel((next) => { label = next; });
    const first = status.begin("rendering…");
    status.begin("rendering stems…");
    first.clear();
    first.finish("bounced a.wav");
    expect(label).toBe("rendering stems…");
  });

  it("clears its own finished label after a while", () => {
    let label: string | null = null;
    const status = createStatusLabel((next) => { label = next; });
    status.begin("rendering…").finish("bounced a.wav");
    expect(label).toBe("bounced a.wav");
    vi.advanceTimersByTime(4000);
    expect(label).toBeNull();
  });
});

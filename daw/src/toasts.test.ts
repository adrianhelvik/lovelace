import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { dismissToast, showToast, toastList } from "./toasts";

describe("toasts", () => {
  beforeEach(() => vi.useFakeTimers());
  afterEach(() => {
    for (const toast of toastList()) dismissToast(toast.id);
    vi.useRealTimers();
  });

  it("collapses an identical visible toast into one with a count", () => {
    const first = showToast("Couldn't play Bass.", "error");
    const second = showToast("Couldn't play Bass.", "error");
    expect(second).toBe(first);
    expect(toastList()).toHaveLength(1);
    expect(toastList()[0]).toMatchObject({ message: "Couldn't play Bass.", count: 2 });
  });

  it("keeps a repeated toast visible for a full lifetime after the repeat", () => {
    showToast("Saved.", "info");
    vi.advanceTimersByTime(2000);
    showToast("Saved.", "info");
    vi.advanceTimersByTime(2000);
    expect(toastList()).toHaveLength(1);
    vi.advanceTimersByTime(1500);
    expect(toastList()).toHaveLength(0);
  });

  it("shows a different message as its own toast", () => {
    showToast("Saved.", "info");
    showToast("Exported song.wav.", "info");
    expect(toastList().map((toast) => toast.message)).toEqual(["Saved.", "Exported song.wav."]);
  });

  it("shows the same message of another kind as its own toast", () => {
    showToast("One.", "info");
    showToast("One.", "warn");
    expect(toastList().map((toast) => `${toast.kind} ${toast.message}`)).toEqual(["info One.", "warn One."]);
  });

  it("keeps an error longer than an info toast", () => {
    showToast("Saved.", "info");
    showToast("Couldn't save the project.", "error");
    vi.advanceTimersByTime(3500);
    expect(toastList().map((toast) => toast.kind)).toEqual(["error"]);
  });
});

it("keeps at most two notices on screen, the newest ones", () => {
  for (const toast of toastList()) dismissToast(toast.id);
  showToast("one"); showToast("two"); showToast("three");
  expect(toastList().map((t) => t.message)).toEqual(["two", "three"]);
  for (const toast of toastList()) dismissToast(toast.id);
});

import { createRoot } from "solid-js";
import { expect, it, vi } from "vitest";
import { removeOnCleanup } from "./subscription";

it("removes a subscription when its owner is disposed", async () => {
  const unsubscribe = vi.fn();
  const dispose = createRoot((dispose) => {
    removeOnCleanup(Promise.resolve(unsubscribe));
    return dispose;
  });
  await Promise.resolve();
  expect(unsubscribe).not.toHaveBeenCalled();
  dispose();
  expect(unsubscribe).toHaveBeenCalledOnce();
});

it("removes a subscription at once when it arrives after its owner was disposed", async () => {
  const unsubscribe = vi.fn();
  let arrive!: (value: () => void) => void;
  const dispose = createRoot((dispose) => {
    removeOnCleanup(new Promise((resolve) => { arrive = resolve; }));
    return dispose;
  });
  dispose();
  arrive(unsubscribe);
  await Promise.resolve();
  expect(unsubscribe).toHaveBeenCalledOnce();
});

it("hands a failed registration to its handler", async () => {
  const failed = vi.fn();
  createRoot(() => removeOnCleanup(Promise.reject(new Error("outside the desktop app")), failed));
  await Promise.resolve();
  await Promise.resolve();
  expect(failed).toHaveBeenCalledOnce();
});

// @vitest-environment jsdom
import { afterEach, expect, it, vi } from "vitest";

const invoke = vi.fn(() => Promise.resolve(undefined));
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
const { logUncaughtPageErrors } = await import("./pageErrors");
const { toastList } = await import("./toasts");

let stop: (() => void) | undefined;
afterEach(() => { stop?.(); invoke.mockClear(); });

it("writes an uncaught error with its stack to the log and says so", () => {
  stop = logUncaughtPageErrors();
  const error = new Error("editor target lost");
  window.dispatchEvent(new ErrorEvent("error", { error, message: error.message }));
  expect(invoke).toHaveBeenCalledWith("log_page_error", { text: expect.stringContaining("editor target lost") as string });
  expect((invoke.mock.calls[0] as unknown as [string, { text: string }])[1].text).toContain("pageErrors.test.ts");
  expect(toastList().some((t) => t.message.includes("editor target lost") && t.message.includes("page-errors.log"))).toBe(true);
});

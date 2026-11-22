// @vitest-environment jsdom
import { cleanup, render, screen } from "@solidjs/testing-library";
import { afterEach, expect, it } from "vitest";
import { dismissToast, showToast, toastList } from "../toasts";
import ToastHost from "./ToastHost";

afterEach(() => { cleanup(); for (const toast of toastList()) dismissToast(toast.id); });

it("keeps notices away from the top bar's buttons, at the bottom of the window", () => {
  render(() => <ToastHost />);
  showToast("Couldn't play Saw Bass 1.", "error");
  const host = screen.getByRole("status");
  expect(host.className).toMatch(/\bbottom-/);
  expect(host.className).not.toMatch(/\btop-/);
});

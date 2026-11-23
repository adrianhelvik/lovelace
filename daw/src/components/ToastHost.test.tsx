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

it("shows the notices at the top while a full-height view keeps its controls at the bottom", () => {
  const view = render(() => <ToastHost placement="top" />);
  expect(view.container.querySelector("[role=status]")!.className).toContain("top-");
  expect(view.container.querySelector("[role=status]")!.className).not.toContain("bottom-14");
});

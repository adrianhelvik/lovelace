// @vitest-environment jsdom
import { fireEvent, render, screen, waitFor } from "@solidjs/testing-library";
import { afterEach, describe, expect, it, vi } from "vitest";
import { choose, closeChoiceDialog, confirmAction, enterNumber, enterText } from "../choiceDialog";
import ChoiceDialogHost from "./ChoiceDialogHost";

const unmounts: Array<() => void> = [];
afterEach(() => {
  closeChoiceDialog();
  while (unmounts.length) unmounts.pop()!();
});

function renderHost() {
  const view = render(() => <ChoiceDialogHost />);
  unmounts.push(view.unmount);
}

describe("ChoiceDialogHost", () => {
  it("shows no error before anything is typed, and shows it after a try to submit", async () => {
    renderHost();
    void enterText({ title: "Go to bar", label: "Bar", submitLabel: "Go", validate: (value) => (/^\d+$/.test(value) ? null : "Enter a bar like 5.") });
    const go = await screen.findByRole("button", { name: "Go" });
    expect(screen.queryByRole("alert")).toBeNull();
    await fireEvent.click(go);
    expect(screen.getByRole("alert").textContent).toBe("Enter a bar like 5.");
  });

  const request = () => choose({
    title: "Apply phrase",
    options: [
      { value: "resize", label: "Resize clips", primary: true },
      { value: "keep", label: "Keep clip lengths" },
    ],
  });

  it.each([["Resize clips", "resize"], ["Keep clip lengths", "keep"]] as const)(
    "resolves %s explicitly",
    async (label, expected) => {
      renderHost();
      const result = request();
      await fireEvent.click(await screen.findByRole("button", { name: label }));
      await expect(result).resolves.toBe(expected);
    },
  );

  it("returns null from Cancel", async () => {
    renderHost();
    const result = request();
    await fireEvent.click(await screen.findByRole("button", { name: "Cancel" }));
    await expect(result).resolves.toBeNull();
  });

  it("returns null from Escape and restores focus", async () => {
    const trigger = document.createElement("button");
    document.body.append(trigger);
    trigger.focus();
    renderHost();
    const result = request();
    await screen.findByRole("dialog");
    fireEvent.keyDown(window, { key: "Escape" });
    await expect(result).resolves.toBeNull();
    await waitFor(() => expect(document.activeElement).toBe(trigger));
    trigger.remove();
  });

  it.each([" ", "Delete"])("does not leak %s to app shortcuts", async (key) => {
    const appShortcut = vi.fn();
    window.addEventListener("keydown", appShortcut);
    renderHost();
    const result = request();
    const primary = await screen.findByRole("button", { name: "Resize clips" });
    primary.focus();
    fireEvent.keyDown(primary, { key });
    expect(appShortcut).not.toHaveBeenCalled();
    closeChoiceDialog();
    await result;
    window.removeEventListener("keydown", appShortcut);
  });

  it("resolves a pending choice as cancelled when its host unmounts", async () => {
    renderHost();
    const result = request();
    await screen.findByRole("dialog");
    unmounts.pop()!();
    await expect(result).resolves.toBeNull();
  });

  it("selects initial text and submits a single-line entry with Enter", async () => {
    renderHost();
    const result = enterText({ title: "Rename clip", label: "Clip name", value: "Verse" });
    const input = await screen.findByRole("textbox", { name: "Clip name" }) as HTMLInputElement;
    await waitFor(() => expect(document.activeElement).toBe(input));
    expect([input.selectionStart, input.selectionEnd]).toEqual([0, 5]);
    fireEvent.input(input, { target: { value: "Chorus" } });
    fireEvent.keyDown(input, { key: "Enter" });
    await expect(result).resolves.toBe("Chorus");
  });

  it("keeps multiline Enter as content and submits with modifier-Enter", async () => {
    renderHost();
    const result = enterText({ title: "Comment", label: "Comment", multiline: true, value: "First" });
    const input = await screen.findByRole("textbox", { name: "Comment" });
    fireEvent.keyDown(input, { key: "Enter" });
    expect(screen.getByRole("dialog")).toBeTruthy();
    fireEvent.input(input, { target: { value: "First\nSecond" } });
    fireEvent.keyDown(input, { key: "Enter", ctrlKey: true });
    await expect(result).resolves.toBe("First\nSecond");
  });

  it("validates and resolves numeric input as a number", async () => {
    renderHost();
    const result = enterNumber({ title: "Go to bar", label: "Bar", value: 1, min: 1, max: 16 });
    const input = await screen.findByRole("spinbutton", { name: "Bar" });
    fireEvent.input(input, { target: { value: "0" } });
    expect(screen.getByRole("alert").textContent).toContain("1 or more");
    expect(screen.getByRole("button", { name: "OK" }).hasAttribute("disabled")).toBe(true);
    fireEvent.input(input, { target: { value: "4.5" } });
    fireEvent.submit(input.closest("form")!);
    await expect(result).resolves.toBe(4.5);
  });

  it("traps Tab across every enabled entry control and Escape cancels", async () => {
    renderHost();
    const result = enterText({ title: "Rename", label: "Name" });
    const input = await screen.findByRole("textbox", { name: "Name" });
    const save = screen.getByRole("button", { name: "OK" });
    save.focus();
    fireEvent.keyDown(window, { key: "Tab" });
    expect(document.activeElement).toBe(input);
    fireEvent.keyDown(window, { key: "Escape" });
    await expect(result).resolves.toBeNull();
  });

  describe("confirmAction", () => {
    const ask = () => confirmAction({ title: 'Remove the preset "Warm pad"?', confirmLabel: "Remove" });

    it("shows the title with one action button and Cancel, and focuses Cancel so Enter keeps the work", async () => {
      renderHost();
      const result = ask();
      const dialog = await screen.findByRole("dialog", { name: 'Remove the preset "Warm pad"?' });
      const buttons = [...dialog.querySelectorAll("button")].map((button) => button.textContent);
      expect(buttons).toEqual(["Cancel", "Remove"]);
      const cancel = screen.getByRole("button", { name: "Cancel" });
      await waitFor(() => expect(document.activeElement).toBe(cancel));
      // A browser turns Enter on a focused button into a click.
      fireEvent.click(document.activeElement!);
      await expect(result).resolves.toBe(false);
    });

    it("resolves true from the action button", async () => {
      renderHost();
      const result = ask();
      await fireEvent.click(await screen.findByRole("button", { name: "Remove" }));
      await expect(result).resolves.toBe(true);
      expect(screen.queryByRole("dialog")).toBeNull();
    });

    it("resolves false from Cancel and from Escape", async () => {
      renderHost();
      const cancelled = ask();
      await fireEvent.click(await screen.findByRole("button", { name: "Cancel" }));
      await expect(cancelled).resolves.toBe(false);
      const escaped = ask();
      await screen.findByRole("dialog");
      fireEvent.keyDown(window, { key: "Escape" });
      await expect(escaped).resolves.toBe(false);
    });
  });
});

// @vitest-environment jsdom
// A parent may hand a component a different callback after it has rendered.
// The component must call the one it was last given, not the one it began with.
import { cleanup, fireEvent, render, screen } from "@solidjs/testing-library";
import { createSignal } from "solid-js";
import { afterEach, describe, expect, it, vi } from "vitest";
import AddIntentMenu from "./AddIntentMenu";
import BrowserAuditionBar from "./BrowserAuditionBar";
import ProjectInfoOverlay from "./ProjectInfoOverlay";

afterEach(cleanup);

describe("a callback the parent swaps after the first render", () => {
  it("is the one a menu choice in AddIntentMenu calls", () => {
    const first = vi.fn();
    const second = vi.fn();
    const [current, setCurrent] = createSignal(first);
    render(() => <AddIntentMenu onAddDrums={current()} onAddAudio={vi.fn()} onOpenDsl={vi.fn()} />);
    setCurrent(() => second);
    fireEvent.click(screen.getByRole("button", { name: "More" }));
    fireEvent.click(screen.getByRole("menuitem", { name: /drums/i }));
    expect(first).not.toHaveBeenCalled();
    expect(second).toHaveBeenCalledTimes(1);
  });

  it("is the one the audition bar's accept and cancel buttons call", () => {
    const oldAccept = vi.fn();
    const oldCancel = vi.fn();
    const [accept, setAccept] = createSignal(oldAccept);
    const [cancel, setCancel] = createSignal(oldCancel);
    render(() => <BrowserAuditionBar itemName="Glass" trackName="Lead" acceptLabel="Use" onAccept={accept()} onCancel={cancel()} />);
    const newAccept = vi.fn();
    const newCancel = vi.fn();
    setAccept(() => newAccept);
    setCancel(() => newCancel);
    fireEvent.click(screen.getByRole("button", { name: "Use" }));
    fireEvent.click(screen.getByRole("button", { name: "Cancel preview" }));
    expect(oldAccept).not.toHaveBeenCalled();
    expect(oldCancel).not.toHaveBeenCalled();
    expect(newAccept).toHaveBeenCalledTimes(1);
    expect(newCancel).toHaveBeenCalledTimes(1);
  });

  it("is the one the project info Close button calls", () => {
    const first = vi.fn();
    const second = vi.fn();
    const [onClose, setOnClose] = createSignal(first);
    render(() => (
      <ProjectInfoOverlay title="" author="" notes="" trackCount={0} clipCount={0} bpm={120}
        onChangeTitle={vi.fn()} onChangeAuthor={vi.fn()} onChangeNotes={vi.fn()} onClose={onClose()} />
    ));
    setOnClose(() => second);
    fireEvent.click(screen.getByRole("button", { name: /close project info/i }));
    expect(first).not.toHaveBeenCalled();
    expect(second).toHaveBeenCalledTimes(1);
  });
});

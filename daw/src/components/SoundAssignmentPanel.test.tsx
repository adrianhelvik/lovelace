// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from "@solidjs/testing-library";
import { afterEach, expect, it, vi } from "vitest";
import { migrateSessionToProject } from "../projectDocument";
import SoundAssignmentPanel from "./SoundAssignmentPanel";

afterEach(cleanup);

function setup(phraseIds = [10, 11], auditioningPhraseId?: number) {
  const project = migrateSessionToProject({ bpm: 120, time_signature: [4, 4], tracks: [] });
  project.patterns = [
    { id: 10, name: "Hook", notes: [], length_beats: 4, instrument_id: 40 },
    { id: 11, name: "Bass", notes: [], length_beats: 4, instrument_id: 41 },
    { id: 12, name: "Other song phrase", notes: [], length_beats: 4, instrument_id: 40 },
    { id: 13, name: "Recording", notes: [], length_beats: 4, audio: "file(\"x.wav\")" },
  ];
  project.instruments = [
    { id: 40, name: "Sine", expression: "sine(@pitch)", kind: "melodic" },
    { id: 41, name: "Saw", expression: "saw(@pitch)", kind: "melodic" },
  ];
  const onAudition = vi.fn();
  const onAssign = vi.fn(); const onEditShared = vi.fn(); const onMakePrivate = vi.fn(); const onClose = vi.fn();
  render(() => <SoundAssignmentPanel project={project} phraseIds={phraseIds}
    onAudition={onAudition} auditioningPhraseId={auditioningPhraseId} onAssign={onAssign} onEditShared={onEditShared} onMakePrivate={onMakePrivate} onClose={onClose} />);
  return { onAssign, onEditShared, onMakePrivate, onClose, onAudition };
}

it("assigns only the chosen phrase and uses correct IDs for shared edits and private variations", () => {
  const { onAssign, onEditShared, onMakePrivate } = setup();
  expect(screen.getByText("Shared by 2 phrases")).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Assign Saw to Hook" }));
  expect(onAssign).toHaveBeenLastCalledWith(10, 41);
  fireEvent.click(screen.getByRole("button", { name: "Bass" }));
  fireEvent.click(screen.getByRole("button", { name: "Assign Sine to Bass" }));
  expect(onAssign).toHaveBeenLastCalledWith(11, 40);
  fireEvent.click(screen.getByRole("button", { name: "Edit shared sound Saw" }));
  expect(onEditShared).toHaveBeenCalledWith(41, 11);
  fireEvent.click(screen.getByRole("button", { name: "Make a private copy of the sound for Bass" }));
  expect(onMakePrivate).toHaveBeenCalledWith(11);
});

it("does not offer instrument assignment for audio phrases", () => {
  const { onAssign } = setup([13]);
  expect(screen.getByText("Audio phrase")).toBeTruthy();
  expect(screen.queryByRole("button", { name: /Assign Sine/ })).toBeNull();
  expect(onAssign).not.toHaveBeenCalled();
});

it("consumes Escape and outside dismissal without activating the underlying control", () => {
  const { onClose } = setup([10]);
  const downstreamKey = vi.fn();
  window.addEventListener("keydown", downstreamKey);
  fireEvent.keyDown(window, { key: "Escape" });
  expect(onClose).toHaveBeenCalledOnce();
  expect(downstreamKey).not.toHaveBeenCalled();
  window.removeEventListener("keydown", downstreamKey);
  const outside = document.createElement("button");
  document.body.appendChild(outside);
  const activate = vi.fn();
  outside.addEventListener("click", activate);
  fireEvent.pointerDown(outside);
  fireEvent.click(outside);
  expect(onClose).toHaveBeenCalledTimes(2);
  expect(activate).not.toHaveBeenCalled();
  outside.remove();
});


it("auditions the selected phrase explicitly and exposes its stop state", () => {
  const { onAudition } = setup([10, 11], 11);
  fireEvent.click(screen.getByRole("button", { name: "Assign Saw to Hook" }));
  expect(onAudition).not.toHaveBeenCalled();
  fireEvent.click(screen.getByRole("button", { name: "Audition Hook" }));
  expect(onAudition).toHaveBeenLastCalledWith(10);
  fireEvent.click(screen.getByRole("button", { name: "Bass" }));
  expect(onAudition).toHaveBeenCalledTimes(1);
  const stop = screen.getByRole("button", { name: "Stop Bass" });
  expect(stop.getAttribute("aria-pressed")).toBe("true");
  fireEvent.click(stop);
  expect(onAudition).toHaveBeenLastCalledWith(11);
});

// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from "@solidjs/testing-library";
import { afterEach, expect, it, vi } from "vitest";
import GroupHeader from "./GroupHeader";

afterEach(cleanup);

it("sets the group's volume, mute and solo, each control named after the group", async () => {
  const onChangeVolume = vi.fn(), onToggleMute = vi.fn(), onToggleSolo = vi.fn();
  render(() => (
    <GroupHeader track={{ id: 9, name: "Drums", instrument: "", clips: [], volume: 1, is_group: true }} color="#fff" width={240} height={32}
      childCount={2} selected={false} onSelect={() => {}} onToggleCollapse={() => {}} onRename={() => {}}
      onToggleMute={onToggleMute} onToggleSolo={onToggleSolo} onChangeVolume={onChangeVolume}
      onChangeColor={() => {}} onUngroup={() => {}} onAddTrack={() => {}} onRemove={() => {}} />
  ));
  await fireEvent.input(screen.getByRole("slider", { name: "Drums volume" }), { target: { value: "0.5" } });
  expect(onChangeVolume).toHaveBeenCalledWith(0.5);
  await fireEvent.click(screen.getByRole("button", { name: "Mute group Drums" }));
  expect(onToggleMute).toHaveBeenCalled();
  await fireEvent.click(screen.getByRole("button", { name: "Solo group Drums" }));
  expect(onToggleSolo).toHaveBeenCalled();
});

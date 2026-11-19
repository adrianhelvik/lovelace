// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from "@solidjs/testing-library";
import { afterEach, expect, it, vi } from "vitest";
import EffectRack from "./EffectRack";

Element.prototype.scrollIntoView = vi.fn();

afterEach(cleanup);

it("closes on Escape and marks the key as used for the workspace shortcuts", () => {
  const close = vi.fn();
  const workspaceActed: boolean[] = [];
  const workspace = (event: KeyboardEvent) => { if (event.key === "Escape") workspaceActed.push(!event.defaultPrevented); };
  window.addEventListener("keydown", workspace);
  render(() => <EffectRack trackName="Lead" trackColor="#fff" effects={[]} onChangeParams={() => {}} onChangeChain={() => {}} onAutomateParam={() => {}} onClose={close} />);
  fireEvent.keyDown(document.body, { key: "Escape" });
  expect(close).toHaveBeenCalledOnce();
  expect(workspaceActed).toEqual([false]);
  window.removeEventListener("keydown", workspace);
});

it("closes the picker before closing the rack", () => {
  const close = vi.fn();
  render(() => <EffectRack trackName="Lead" trackColor="#fff" effects={[]} onChangeParams={() => {}} onChangeChain={() => {}} onAutomateParam={() => {}} onClose={close} />);
  fireEvent.click(screen.getByRole("button", { name: "+ Add effect" }));
  fireEvent.keyDown(document.body, { key: "Escape" });
  expect(close).not.toHaveBeenCalled();
  fireEvent.keyDown(document.body, { key: "Escape" });
  expect(close).toHaveBeenCalledOnce();
});

it("reports each effect's on switch as pressed only while the effect is on", () => {
  render(() => <EffectRack trackName="Lead" trackColor="#fff"
    effects={[{ kind: "lpf", params: [1000] }, { kind: "reverb", params: [0.3], enabled: false }]}
    onChangeParams={() => {}} onChangeChain={() => {}} onAutomateParam={() => {}} onClose={() => {}} />);
  const switches = screen.getAllByRole("button", { name: /^Turn .* on$/ });
  expect(switches.map((button) => button.getAttribute("aria-pressed"))).toEqual(["true", "false"]);
});

it("lets a click outside the rack reach its button and keeps the rack open", () => {
  const close = vi.fn(), play = vi.fn();
  render(() => <>
    <button onClick={play}>Play</button>
    <EffectRack trackName="Lead" trackColor="#fff" effects={[]} onChangeParams={() => {}} onChangeChain={() => {}} onAutomateParam={() => {}} onClose={close} />
  </>);
  const button = screen.getByRole("button", { name: "Play" });
  fireEvent.pointerDown(button);
  fireEvent.click(button);
  expect(play).toHaveBeenCalledOnce();
  expect(close).not.toHaveBeenCalled();
});

it("lets Space pressed inside the rack reach the app's play shortcut", () => {
  const playShortcut = vi.fn();
  const listener = (event: KeyboardEvent) => { if (event.code === "Space") playShortcut(); };
  window.addEventListener("keydown", listener);
  render(() => <EffectRack trackName="Lead" trackColor="#fff" effects={[]} onChangeParams={() => {}} onChangeChain={() => {}} onAutomateParam={() => {}} onClose={() => {}} />);
  fireEvent.keyDown(screen.getByRole("button", { name: "close effect rack (Esc)" }), { key: " ", code: "Space" });
  expect(playShortcut).toHaveBeenCalledOnce();
  window.removeEventListener("keydown", listener);
});

it("sets a typed effect value", () => {
  const change = vi.fn();
  render(() => <EffectRack trackName="Lead" trackColor="#fff" effects={[{ kind: "lpf", params: [1000] }]}
    onChangeParams={change} onChangeChain={() => {}} onAutomateParam={() => {}} onClose={() => {}} />);
  const field = screen.getByRole("spinbutton", { name: "cutoff value" });
  fireEvent.focus(field);
  fireEvent.input(field, { target: { value: "440" } });
  fireEvent.keyDown(field, { key: "Enter" });
  expect(change).toHaveBeenLastCalledWith([{ kind: "lpf", params: [440] }]);
});

it("cancels a typed effect value with Escape and keeps the rack open", () => {
  const close = vi.fn(), change = vi.fn();
  render(() => <EffectRack trackName="Lead" trackColor="#fff" effects={[{ kind: "lpf", params: [1000] }]}
    onChangeParams={change} onChangeChain={() => {}} onAutomateParam={() => {}} onClose={close} />);
  const field = screen.getByRole("spinbutton", { name: "cutoff value" });
  fireEvent.focus(field);
  fireEvent.input(field, { target: { value: "440" } });
  fireEvent.keyDown(field, { key: "Escape" });
  expect(change).not.toHaveBeenCalled();
  expect(close).not.toHaveBeenCalled();
});

it("moves a cutoff slider on a log scale", () => {
  const change = vi.fn();
  render(() => <EffectRack trackName="Lead" trackColor="#fff" effects={[{ kind: "lpf", params: [1000] }]}
    onChangeParams={change} onChangeChain={() => {}} onAutomateParam={() => {}} onClose={() => {}} />);
  // The low-pass cutoff runs from 20 Hz to 18000 Hz. Their geometric mean is 600 Hz.
  fireEvent.input(screen.getByRole("slider", { name: "cutoff slider" }), { target: { value: "0.5" } });
  expect(change).toHaveBeenLastCalledWith([{ kind: "lpf", params: [600] }]);
});

it("titles a bus rack with the bus and shows no Automate button when automation has no editor", () => {
  render(() => <EffectRack scopeLabel="pad_bus effects" trackColor="#fff" effects={[{ kind: "lpf", params: [2400, 0.2] }]}
    onChangeParams={() => {}} onChangeChain={() => {}} onClose={() => {}} />);
  expect(screen.getByRole("dialog", { name: "pad_bus effects" })).not.toBeNull();
  expect(screen.queryByRole("button", { name: "Automate cutoff" })).toBeNull();
  expect(screen.queryByRole("button", { name: "Bypass chain" })).toBeNull();
});

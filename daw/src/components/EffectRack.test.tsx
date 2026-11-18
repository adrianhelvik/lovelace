// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from "@solidjs/testing-library";
import { afterEach, expect, it, vi } from "vitest";
import EffectRack from "./EffectRack";

Element.prototype.scrollIntoView = vi.fn();

afterEach(cleanup);

it("captures Escape before underlying editor shortcuts", () => {
  const close = vi.fn();
  const underlying = vi.fn();
  window.addEventListener("keydown", underlying);
  render(() => <EffectRack trackName="Lead" trackColor="#fff" effects={[]} onChangeParams={() => {}} onChangeChain={() => {}} onAutomateParam={() => {}} onClose={close} />);
  fireEvent.keyDown(window, { key: "Escape" });
  expect(close).toHaveBeenCalledOnce();
  expect(underlying).not.toHaveBeenCalled();
  window.removeEventListener("keydown", underlying);
});

it("closes the picker before closing the rack", () => {
  const close = vi.fn();
  render(() => <EffectRack trackName="Lead" trackColor="#fff" effects={[]} onChangeParams={() => {}} onChangeChain={() => {}} onAutomateParam={() => {}} onClose={close} />);
  fireEvent.click(screen.getByRole("button", { name: "+ Add effect" }));
  fireEvent.keyDown(window, { key: "Escape" });
  expect(close).not.toHaveBeenCalled();
  fireEvent.keyDown(window, { key: "Escape" });
  expect(close).toHaveBeenCalledOnce();
});

it("reports each effect's on switch as pressed only while the effect is on", () => {
  render(() => <EffectRack trackName="Lead" trackColor="#fff"
    effects={[{ kind: "lpf", params: [1000] }, { kind: "reverb", params: [0.3], enabled: false }]}
    onChangeParams={() => {}} onChangeChain={() => {}} onAutomateParam={() => {}} onClose={() => {}} />);
  const switches = screen.getAllByRole("button", { name: /^Turn .* on$/ });
  expect(switches.map((button) => button.getAttribute("aria-pressed"))).toEqual(["true", "false"]);
});

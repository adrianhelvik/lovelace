// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { connectMenuBar, runMenuAction, windowTitle, type MenuHandlers } from "./menuBar";
import { isTextEntry } from "./keyTarget";

function handlers(): MenuHandlers {
  return {
    openDemo: vi.fn(), exportStems: vi.fn(), exportMidi: vi.fn(), toggleMixer: vi.fn(), togglePatch: vi.fn(), toggleMixCheck: vi.fn(),
    toggleSounds: vi.fn(), showShortcuts: vi.fn(), openAudioSettings: vi.fn(), openRecent: vi.fn(),
  };
}

let keys: KeyboardEvent[] = [];
const record = (event: KeyboardEvent) => keys.push(event);
beforeEach(() => {
  keys = [];
  window.addEventListener("keydown", record);
});
afterEach(() => {
  window.removeEventListener("keydown", record);
  document.body.innerHTML = "";
});

const chord = (event: KeyboardEvent) => ({
  key: event.key, mod: event.metaKey || event.ctrlKey, shift: event.shiftKey, target: event.target,
});

describe("a menu click runs what its shortcut runs", () => {
  it("presses ⌘Z for Undo, on the page rather than on a text field", () => {
    const field = document.body.appendChild(document.createElement("input"));
    field.focus();
    runMenuAction("undo", handlers());
    expect(keys.map(chord)).toEqual([{ key: "z", mod: true, shift: false, target: document.body }]);
  });

  it("presses the shortcut of each item that has one", () => {
    const expected: Record<string, { key: string; mod: boolean; shift: boolean }> = {
      new: { key: "n", mod: true, shift: false },
      open: { key: "o", mod: true, shift: false },
      save: { key: "s", mod: true, shift: false },
      "save-as": { key: "S", mod: true, shift: true },
      "export-audio": { key: "b", mod: true, shift: false },
      redo: { key: "Z", mod: true, shift: true },
      cut: { key: "x", mod: true, shift: false },
      copy: { key: "c", mod: true, shift: false },
      paste: { key: "v", mod: true, shift: false },
      duplicate: { key: "d", mod: true, shift: false },
      "select-all": { key: "a", mod: true, shift: false },
      delete: { key: "Backspace", mod: false, shift: false },
      "view-source": { key: "L", mod: true, shift: true },
    };
    for (const [action, want] of Object.entries(expected)) {
      keys = [];
      runMenuAction(action, handlers());
      expect(keys.map(chord), action).toEqual([{ ...want, target: document.body }]);
    }
  });

  it("calls the handler of an item without a shortcut", () => {
    const h = handlers();
    runMenuAction("open-demo", h);
    runMenuAction("export-stems", h);
    runMenuAction("export-midi", h);
    runMenuAction("view-mixer", h);
    runMenuAction("view-patch", h);
    runMenuAction("view-mix-check", h);
    runMenuAction("view-sounds", h);
    runMenuAction("view-shortcuts", h);
    runMenuAction("help-shortcuts", h);
    expect(h.openDemo).toHaveBeenCalledOnce();
    expect(h.exportStems).toHaveBeenCalledOnce();
    expect(h.exportMidi).toHaveBeenCalledOnce();
    expect(h.toggleMixer).toHaveBeenCalledOnce();
    expect(h.togglePatch).toHaveBeenCalledOnce();
    expect(h.toggleMixCheck).toHaveBeenCalledOnce();
    expect(h.toggleSounds).toHaveBeenCalledOnce();
    expect(h.showShortcuts).toHaveBeenCalledTimes(2);
    expect(keys).toEqual([]);
  });

  it("ignores an item it does not know", () => {
    expect(() => runMenuAction("format-disk", handlers())).not.toThrow();
    expect(keys).toEqual([]);
  });
});

describe("isTextEntry", () => {
  const make = (html: string) => {
    document.body.innerHTML = html;
    return document.body.firstElementChild;
  };

  it("is true where typing edits text", () => {
    expect(isTextEntry(make("<input>"))).toBe(true);
    expect(isTextEntry(make('<input type="search">'))).toBe(true);
    expect(isTextEntry(make("<textarea></textarea>"))).toBe(true);
    expect(isTextEntry(make('<div contenteditable="true"></div>'))).toBe(true);
  });

  it("is false for sliders, buttons and the page", () => {
    expect(isTextEntry(make('<input type="range">'))).toBe(false);
    expect(isTextEntry(make('<input type="checkbox">'))).toBe(false);
    expect(isTextEntry(make("<button>Play</button>"))).toBe(false);
    expect(isTextEntry(document.body)).toBe(false);
    expect(isTextEntry(null)).toBe(false);
  });
});

describe("connectMenuBar", () => {
  function connect(h = handlers()) {
    const listeners = new Map<string, (event: { payload: string }) => void>();
    const invoke = vi.fn(() => Promise.resolve(undefined));
    const listen = vi.fn((name: string, fn: (event: { payload: string }) => void) => {
      listeners.set(name, fn);
      return Promise.resolve(() => listeners.delete(name));
    });
    const ready = connectMenuBar(h, { invoke, listen });
    return { h, invoke, listeners, ready };
  }

  it("leaves no listener behind when the backend refuses one of its menu events", async () => {
    const listeners = new Map<string, (event: { payload: string }) => void>();
    const invoke = vi.fn(() => Promise.resolve(undefined));
    const listen = vi.fn((name: string, fn: (event: { payload: string }) => void) => {
      if (name === "menu://open-recent") return Promise.reject(new Error("no such event"));
      listeners.set(name, fn);
      return Promise.resolve(() => listeners.delete(name));
    });
    await expect(connectMenuBar(handlers(), { invoke, listen })).rejects.toThrow("no such event");
    expect([...listeners.keys()]).toEqual([]);
    document.body.innerHTML = '<input id="a">';
    (document.getElementById("a") as HTMLInputElement).focus();
    expect(invoke).not.toHaveBeenCalled();
  });

  it("tells the menu when a text field gets or loses focus, once per change", async () => {
    const { invoke, ready } = connect();
    const disconnect = await ready;
    document.body.innerHTML = '<input id="a"><input id="b"><button id="c">x</button>';
    (document.getElementById("a") as HTMLInputElement).focus();
    (document.getElementById("b") as HTMLInputElement).focus();
    (document.getElementById("c") as HTMLButtonElement).focus();
    await vi.waitFor(() => expect(invoke).toHaveBeenCalledTimes(2));
    expect(invoke.mock.calls).toEqual([
      ["menu_set_text_editing", { editing: true }],
      ["menu_set_text_editing", { editing: false }],
    ]);
    disconnect();
  });

  it("runs menu clicks and opens recent projects", async () => {
    const { h, listeners, ready } = connect();
    const disconnect = await ready;
    listeners.get("menu://action")!({ payload: "export-stems" });
    listeners.get("menu://open-recent")!({ payload: "/songs/Night Drive.lvld" });
    expect(h.exportStems).toHaveBeenCalledOnce();
    expect(h.openRecent).toHaveBeenCalledWith("/songs/Night Drive.lvld");
    disconnect();
    expect(listeners.size).toBe(0);
  });
});

describe("windowTitle", () => {
  it("names the project, then the app", () => {
    expect(windowTitle("Night Drive", false)).toBe("Night Drive — Lovelace");
  });

  it("marks unsaved changes", () => {
    expect(windowTitle("Night Drive", true)).toBe("Night Drive (edited) — Lovelace");
  });
});

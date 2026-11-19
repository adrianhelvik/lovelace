/// <reference types="vite/client" />
import { expect, it } from "vitest";

// Only the playback owner starts or stops the song and the phrase player, and
// it sends one transport command at a time. A re-render of the playing song
// (`retime`, `toggleMetronome`, `liveSwap`) starts it again, and a pause and a
// mixer change are commands too, so each counts here. The
// owner is `playback.ts`. `transport.ts` and `phrasePlayback.ts` implement the
// two players. Every other source file must ask the owner.
const ALLOWED = new Set(["./playback.ts", "./transport.ts", "./phrasePlayback.ts"]);
const SOURCES = import.meta.glob<string>(["./**/*.ts", "./**/*.tsx", "!./**/*.test.ts", "!./**/*.test.tsx", "!./testing/**"],
  { query: "?raw", import: "default", eager: true });

/** Every place in `text` that starts or stops a player, or takes the start or
 *  stop function of one. Comments count too, so a call cannot hide in a line
 *  that also holds a comment. */
export function playerStartsAndStops(text: string): string[] {
  const players = new Set(["transport", "phrasePlayback"]);
  for (const match of text.matchAll(/\b(\w+)\s*=\s*create(?:Transport|PhrasePlayback)\s*\(/g)) players.add(match[1]!);
  const names = [...players].join("|");
  const calls = "stop|play|resume|pause|retime|toggleMetronome|liveSwap|setMix|sendLoop";
  const access = new RegExp(`\\b(?:${names})\\s*\\??\\.\\s*(?:${calls})\\b|\\b(?:${names})\\s*\\[\\s*["'\`](?:${calls})`, "g");
  const destructure = new RegExp(`\\{[^}]*\\b(?:${calls})\\b[^}]*\\}\\s*=\\s*(?:${names})\\b`, "g");
  return [...text.matchAll(access), ...text.matchAll(destructure)].map((match) => match[0]);
}

it("finds every form of a start or stop of a player", () => {
  expect(playerStartsAndStops("void transport.stop();")).toHaveLength(1);
  expect(playerStartsAndStops("stopTransport: transport.stop,")).toHaveLength(1);
  expect(playerStartsAndStops("deps.transport?.play(session)")).toHaveLength(1);
  expect(playerStartsAndStops("phrasePlayback.play({ phraseId })")).toHaveLength(1);
  expect(playerStartsAndStops('transport["stop"]()')).toHaveLength(1);
  expect(playerStartsAndStops("const { stop } = phrasePlayback;")).toHaveLength(1);
  expect(playerStartsAndStops("const engine = createTransport(); engine.play(s);")).toHaveLength(1);
  expect(playerStartsAndStops("void transport.retime(session);")).toHaveLength(1);
  expect(playerStartsAndStops("transport.toggleMetronome(s);")).toHaveLength(1);
  expect(playerStartsAndStops("void transport.setMix(edited);")).toHaveLength(1);
  expect(playerStartsAndStops("await transport.liveSwap(s, region[1]);")).toHaveLength(1);
  expect(playerStartsAndStops("transport.state(); transport.seek(0, 120); transport.needsRetime(s); phrasePlayback.active();")).toHaveLength(0);
});

it("lets only the playback owner start or stop the song and the phrase player", () => {
  expect(Object.keys(SOURCES)).toContain("./App.tsx");
  expect(Object.keys(SOURCES)).toContain("./components/PhraseCanvas.tsx");
  const found = Object.entries(SOURCES)
    .filter(([file]) => !ALLOWED.has(file))
    .flatMap(([file, text]) => playerStartsAndStops(text).map((call) => `${file}: ${call}`));
  expect(found).toEqual([]);
});

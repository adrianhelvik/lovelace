import { expect, it } from "vitest";
import { TAKE_CANCELLED, transportErrorSentence } from "./playbackMessages";

it("turns each transport error into a sentence without the engine's words", () => {
  const raws = [
    "session has no tracks",
    "cannot represent 1.37 beats as a clean musical fraction",
    "render: unknown function `wobble`",
    "audio device disconnected",
  ];
  const sentences = raws.map(transportErrorSentence);
  expect(new Set(sentences).size).toBe(raws.length);
  for (const [index, sentence] of sentences.entries()) {
    expect(sentence).not.toContain(raws[index]!.split(":")[0]!);
    expect(sentence).toMatch(/^[A-Z].*\.$/);
    expect(sentence).not.toContain(";");
  }
  expect(TAKE_CANCELLED).not.toContain(";");
});

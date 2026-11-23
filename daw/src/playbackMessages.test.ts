import { expect, it } from "vitest";
import { TAKE_CANCELLED, transportErrorSentence } from "./playbackMessages";

it("turns each transport error into a sentence without the engine's words", () => {
  const raws = [
    "session has no tracks",
    "cannot represent 1.37 beats as a clean musical fraction",
    "render: unknown function `wobble`",
    "render: [line 3] Runtime error: failed to load the audio file: I/O error: No such file or directory (os error 2) (path: /Takes/vox.wav)",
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

it("says an audio file is missing when the engine cannot find one", () => {
  expect(transportErrorSentence("render: [line 3] Runtime error: failed to load the audio file: I/O error: No such file or directory (os error 2) (path: /Takes/vox.wav)"))
    .toBe("An audio file of this song is missing, so its track is silent.");
});

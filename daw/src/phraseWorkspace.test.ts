import { describe, expect, it } from "vitest";
import { effectiveClipNotes, type Note, type Session } from "./types";
import {
  assignPhraseInstrument,
  createOrReuseInstrument,
  createPhrase,
  createPhraseVariation,
  createPrivateInstrumentVariation,
  duplicatePlacement,
  makeClipVariation,
  normalizePhraseWorkspace,
  placePhrase,
  placementsForPhrase,
  refusesNoteEdit,
  updatePhraseNotes,
  updatePhraseContent,
  updateInstrumentDefinition,
} from "./phraseWorkspace";

const note = (pitch: number): Note => ({
  pitch, start_beats: 0, length_beats: 1, velocity: 0.8,
});

const legacy = (): Session => ({
  bpm: 120,
  time_signature: [4, 4],
  tracks: [
    { id: 7, name: "A", instrument: "sine(@pitch)", clips: [
      { id: 40, start_bars: 0, length_bars: 1, notes: [note(60)] },
      { id: 41, start_bars: 2, length_bars: 1, notes: [note(60)] },
    ] },
    { id: 8, name: "B", instrument: "sine(@pitch)", clips: [
      { id: 42, start_bars: 0, length_bars: 1, notes: [note(67)] },
    ] },
  ],
});

describe("phrase workspace migration", () => {
  it("preserves old sounds but never merges independent clips into one phrase", () => {
    const result = normalizePhraseWorkspace(legacy());
    expect(result.instruments).toHaveLength(1);
    expect(result.patterns).toHaveLength(3);
    expect(new Set(result.tracks.flatMap((track) => track.clips.map((clip) => clip.pattern_id))).size).toBe(3);
    expect(normalizePhraseWorkspace(result)).toBe(result);
  });

  it("keeps sounds from empty legacy lanes available on the shared shelf", () => {
    const input = legacy();
    input.tracks.push({ id: 12, name: "Unused lead", instrument: "triangle(@pitch)", clips: [] });
    const result = normalizePhraseWorkspace(input);
    expect(result.instruments!.some((sound) => sound.expression === "triangle(@pitch)")).toBe(true);
    expect(normalizePhraseWorkspace(result)).toBe(result);
  });

  it("keeps existing links and allocates beyond colliding legacy ids", () => {
    const input = legacy();
    input.patterns = [{ id: 42, source_name: "riff", notes: [note(70)], length_beats: 4 }];
    input.tracks[0]!.clips[0]!.pattern_id = 42;
    const result = normalizePhraseWorkspace(input);
    expect(result.tracks[0]?.clips[0]?.pattern_id).toBe(42);
    expect(result.patterns!.map(({ id }) => id)).toEqual([42, 43, 44]);
  });

  it("splits a legacy shared pattern whose tracks supplied different sounds", () => {
    const input = legacy();
    input.tracks[1]!.instrument = "saw(@pitch)";
    input.patterns = [{ id: 9, source_name: "riff", notes: [note(70)], length_beats: 4 }];
    input.tracks[0]!.clips = [{ ...input.tracks[0]!.clips[0]!, pattern_id: 9 }];
    input.tracks[1]!.clips = [{ ...input.tracks[1]!.clips[0]!, pattern_id: 9 }];
    const result = normalizePhraseWorkspace(input);
    const ids = result.tracks.map((track) => track.clips[0]!.pattern_id!);
    expect(ids[0]).not.toBe(ids[1]);
    expect(result.patterns!.find(({ id }) => id === ids[0])!.instrument_id)
      .not.toBe(result.patterns!.find(({ id }) => id === ids[1])!.instrument_id);
    expect(result.patterns!.map(({ notes }) => notes)).toEqual([[note(70)], [note(70)]]);
  });

  it("does not resurrect a stale track fallback after a global sound edit", () => {
    const migrated = normalizePhraseWorkspace(legacy());
    const soundId = migrated.patterns![0]!.instrument_id!;
    const edited = updateInstrumentDefinition(migrated, soundId, { expression: "square(@pitch)" });
    const normalized = normalizePhraseWorkspace(edited);
    expect(normalized).toBe(edited);
    expect(normalized.instruments).toHaveLength(1);
    expect(normalized.instruments![0]?.expression).toBe("square(@pitch)");
  });

  it("preserves legacy loop playback when a short cell spans many bars", () => {
    const input = legacy();
    input.tracks[0]!.clips = [{
      id: 90,
      start_bars: 0,
      length_bars: 14,
      notes: [note(36), { ...note(38), start_beats: 2 }],
      loop: true,
    }];
    input.tracks[1]!.clips = [];
    const before = effectiveClipNotes(input.tracks[0]!.clips[0]!, 4);
    const migrated = normalizePhraseWorkspace(input);
    const placement = migrated.tracks[0]!.clips[0]!;
    expect(migrated.patterns!.find(({ id }) => id === placement.pattern_id)!.length_beats).toBe(4);
    expect(placement.loop_unit_beats).toBe(4);
    expect(effectiveClipNotes(placement, 4)).toEqual(before);
  });

  it("preserves an existing explicit loop unit during standalone migration", () => {
    const input = legacy();
    input.tracks[0]!.clips = [{
      ...input.tracks[0]!.clips[0]!,
      length_bars: 8,
      loop: true,
      loop_unit_beats: 6,
    }];
    input.tracks[1]!.clips = [];
    const migrated = normalizePhraseWorkspace(input);
    expect(migrated.patterns![0]?.length_beats).toBe(6);
    expect(migrated.tracks[0]?.clips[0]?.loop_unit_beats).toBe(6);
  });
});

describe("shared phrase authority", () => {
  it("updates the phrase and every linked placement cache", () => {
    let session = normalizePhraseWorkspace(legacy());
    const phraseId = session.tracks[0]!.clips[0]!.pattern_id!;
    session = placePhrase(session, phraseId, { trackId: 8, startBars: 3 }).session;
    const notes = [note(72), note(76)];
    const updated = updatePhraseNotes(session, phraseId, notes);
    expect(placementsForPhrase(updated, phraseId)).toHaveLength(2);
    expect(placementsForPhrase(updated, phraseId).every(({ clip }) => clip.notes === notes)).toBe(true);
  });

  it("updates length and audio authority with all placement caches immediately", () => {
    let session = normalizePhraseWorkspace(legacy());
    const phraseId = session.tracks[0]!.clips[0]!.pattern_id!;
    session = placePhrase(session, phraseId, { trackId: 8, startBars: 3 }).session;
    const audio = 'file("take.wav") |> window(1, 3)';
    const updated = updatePhraseContent(session, phraseId, {
      notes: [],
      audio,
      lengthBeats: 8,
      name: "Take",
    });
    const phrase = updated.patterns!.find(({ id }) => id === phraseId)!;
    expect(phrase).toMatchObject({ notes: [], audio, length_beats: 8, name: "Take" });
    const placements = placementsForPhrase(updated, phraseId).map(({ clip }) => clip);
    expect(placements).toHaveLength(2);
    expect(placements.every((clip) => clip.notes === phrase.notes
      && clip.audio === audio && clip.loop_unit_beats === 8)).toBe(true);
  });

  it("grows a clip that plays the phrase once, and leaves a looped clip alone", () => {
    let session = normalizePhraseWorkspace(legacy());
    const phraseId = session.tracks[1]!.clips[0]!.pattern_id!;
    session = placePhrase(session, phraseId, { trackId: 8, startBars: 8, lengthBars: 3 }).session;
    const updated = updatePhraseContent(session, phraseId, { lengthBeats: 16 });
    const [once, looped] = placementsForPhrase(updated, phraseId).map(({ clip }) => clip);
    expect(once).toMatchObject({ start_bars: 0, length_bars: 4, loop_unit_beats: 16 });
    expect(looped).toMatchObject({ start_bars: 8, length_bars: 3, loop_unit_beats: 16 });
  });

  it("stops a growing clip where the next clip on its track starts", () => {
    const session = normalizePhraseWorkspace(legacy());
    const first = session.tracks[0]!.clips[0]!;
    const updated = updatePhraseContent(session, first.pattern_id!, { lengthBeats: 16 });
    expect(updated.tracks[0]?.clips[0]).toMatchObject({ start_bars: 0, length_bars: 2 });
    expect(updated.tracks[0]?.clips[1]).toMatchObject({ start_bars: 2, length_bars: 1 });
  });

  it("shrinks a clip that plays the phrase once", () => {
    let session = normalizePhraseWorkspace(legacy());
    const phraseId = session.tracks[1]!.clips[0]!.pattern_id!;
    session = updatePhraseContent(session, phraseId, { lengthBeats: 16 });
    const updated = updatePhraseContent(session, phraseId, { lengthBeats: 8 });
    expect(updated.tracks[1]?.clips[0]).toMatchObject({ length_bars: 2, loop_unit_beats: 8 });
  });

  it("can clear phrase audio and linked audio caches explicitly", () => {
    const session = normalizePhraseWorkspace(legacy());
    const phraseId = session.patterns![0]!.id;
    const withAudio = updatePhraseContent(session, phraseId, { audio: 'file("take.wav")' });
    const cleared = updatePhraseContent(withAudio, phraseId, { audio: undefined });
    expect(cleared.patterns![0]!.audio).toBeUndefined();
    expect(placementsForPhrase(cleared, phraseId).every(({ clip }) => clip.audio === undefined)).toBe(true);
  });

  it("looks up phrase placements without treating a colliding clip ID as a phrase", () => {
    const session = normalizePhraseWorkspace(legacy());
    const first = session.tracks[0]!.clips[0]!;
    const secondPhraseId = session.patterns!.find((phrase) => phrase.id !== first.pattern_id)!.id;
    first.id = secondPhraseId;
    expect(placementsForPhrase(session, secondPhraseId).every(({ clip }) => clip.pattern_id === secondPhraseId)).toBe(true);
    expect(placementsForPhrase(session, secondPhraseId).some(({ clip }) => clip === first)).toBe(false);
  });

  it("alt-duplicates a placement while retaining the phrase reference", () => {
    const session = normalizePhraseWorkspace(legacy());
    const source = session.tracks[0]!.clips[0]!;
    const result = duplicatePlacement(session, source.id, { startBars: 5 });
    const copy = result.session.tracks[0]!.clips.find(({ id }) => id === result.clipId)!;
    expect(copy.pattern_id).toBe(source.pattern_id);
    expect(copy.start_bars).toBe(5);
    expect(placementsForPhrase(result.session, source.pattern_id!)).toHaveLength(2);
  });

  it("creates a phrase variation without creating a placement", () => {
    const session = normalizePhraseWorkspace(legacy());
    const sourceId = session.tracks[0]!.clips[0]!.pattern_id!;
    const result = createPhraseVariation(session, sourceId);
    expect(result.session.patterns).toHaveLength(session.patterns!.length + 1);
    expect(placementsForPhrase(result.session, result.phraseId!)).toEqual([]);
  });

  it("always gives placements a positive length", () => {
    const session = normalizePhraseWorkspace(legacy());
    const result = placePhrase(session, session.patterns![0]!.id, { lengthBars: 0 });
    const placed = result.session.tracks.find(({ id }) => id === result.trackId)!
      .clips.find(({ id }) => id === result.clipId)!;
    expect(placed.length_bars).toBeGreaterThan(0);
  });

  it("names each new track after the phrase's sound, never twice the same", () => {
    const session = normalizePhraseWorkspace(legacy());
    const phrase = session.patterns![0]!;
    const sound = session.instruments!.find(({ id }) => id === phrase.instrument_id)!;
    const first = placePhrase(session, phrase.id);
    const second = placePhrase(first.session, phrase.id);
    const name = (result: typeof first) => result.session.tracks.find(({ id }) => id === result.trackId)!.name;
    expect(name(first).toLowerCase()).toBe(`${sound.name} 1`.toLowerCase());
    expect(name(second)).not.toBe(name(first));
  });

  it("repeats after the phrase's trailing silence rather than its last note", () => {
    const session = normalizePhraseWorkspace(legacy());
    const phrase = { ...session.patterns![0]!, length_beats: 8, notes: [note(60)] };
    const withPhrase = { ...session, patterns: session.patterns!.map((item) => item.id === phrase.id ? phrase : item) };
    const result = placePhrase(withPhrase, phrase.id, { lengthBars: 4 });
    const placed = result.session.tracks.find(({ id }) => id === result.trackId)!
      .clips.find(({ id }) => id === result.clipId)!;
    const starts = effectiveClipNotes({ ...placed, loop: true }, 4).map(({ start_beats }) => start_beats);
    expect(placed.loop_unit_beats).toBe(8);
    expect(starts).toEqual([0, 8]);
  });

  it("keeps legacy note-derived repeat units when no phrase unit is cached", () => {
    const clip = { id: 1, start_bars: 0, length_bars: 3, notes: [note(60)], loop: true };
    expect(effectiveClipNotes(clip, 4).map(({ start_beats }) => start_beats)).toEqual([0, 4, 8]);
  });
});

describe("a new phrase", () => {
  it("is four bars long", () => {
    const session = normalizePhraseWorkspace(legacy());
    const created = createPhrase(session, { instrumentId: session.instruments![0]!.id, canvasPosition: { x: 0, y: 0 } });
    expect(created.session.patterns!.find(({ id }) => id === created.phraseId)!.length_beats).toBe(16);
  });

  it("is one bar long for a drum kit", () => {
    const kit = createOrReuseInstrument(normalizePhraseWorkspace(legacy()), { name: "Kit", expression: "drum_kit()", kind: "drums" });
    const created = createPhrase(kit.session, { instrumentId: kit.instrumentId, canvasPosition: { x: 0, y: 0 } });
    expect(created.session.patterns!.find(({ id }) => id === created.phraseId)!.length_beats).toBe(4);
  });
});

describe("global and private sounds", () => {
  it("makes a new sound unless asked to reuse one that reads the same, and never reuses a library sound", () => {
    const session = normalizePhraseWorkspace(legacy());
    expect(createOrReuseInstrument(session, { name: "Other name", expression: "sine(@pitch)", kind: "melodic" }).reused).toBe(false);
    expect(createOrReuseInstrument(session, { name: "Other name", expression: "sine(@pitch)", kind: "melodic" }, { reuseIdenticalExpression: true }).reused).toBe(true);
    const library = { ...session, instruments: (session.instruments ?? []).map((sound) => ({ ...sound, library: true })) };
    expect(createOrReuseInstrument(library, { name: "Other name", expression: "sine(@pitch)", kind: "melodic" }, { reuseIdenticalExpression: true }).reused).toBe(false);
  });

  it("makes a private instrument variation for only one phrase", () => {
    const session = normalizePhraseWorkspace(legacy());
    const first = session.patterns![0]!;
    const second = session.patterns![1]!;
    expect(first.instrument_id).toBe(second.instrument_id);
    const result = createPrivateInstrumentVariation(session, first.id, { expression: "saw(@pitch)" });
    expect(result.session.patterns![0]!.instrument_id).toBe(result.instrumentId);
    expect(result.session.patterns![1]!.instrument_id).toBe(second.instrument_id);
  });

  it("soft-accepts drum notes and refuses misleading audio assignment", () => {
    let session = normalizePhraseWorkspace(legacy());
    const drum = createOrReuseInstrument(session, { name: "Kit", expression: "drum_kit()", kind: "drums" });
    session = drum.session;
    expect(assignPhraseInstrument(session, session.patterns![0]!.id, drum.instrumentId).compatibility).toBe("soft");
    session = { ...session, patterns: session.patterns!.map((phrase, i) => i === 0 ? { ...phrase, audio: 'file("x.wav")' } : phrase) };
    const unavailable = assignPhraseInstrument(session, session.patterns![0]!.id, drum.instrumentId);
    expect(unavailable.compatibility).toBe("unavailable");
    expect(unavailable.session).toBe(session);
  });
});


describe("phrase placement target eligibility", () => {
  it.each(["locked", "is_group"] as const)("rejects %s target without changing or allocating anything", (flag) => {
    const session = normalizePhraseWorkspace(legacy());
    session.tracks[1]![flag] = true;
    const before = structuredClone(session);
    const result = placePhrase(session, session.patterns![0]!.id, { trackId: 8, startBars: 3 });
    expect(result).toEqual({ session });
    expect(result.session).toBe(session);
    expect(session).toEqual(before);
    expect(result.clipId).toBeUndefined();
    expect(result.trackId).toBeUndefined();
  });

  it("rejects a missing explicit target without creating a replacement lane", () => {
    const session = normalizePhraseWorkspace(legacy());
    expect(placePhrase(session, session.patterns![0]!.id, { trackId: 999 })).toEqual({ session });
  });
});

it("renames inherited placement labels while preserving custom occurrence names", () => {
  const session = normalizePhraseWorkspace(legacy());
  const phrase = session.patterns![0]!;
  const clip = session.tracks[0]!.clips[0]!;
  session.tracks[0]!.clips = [
    { ...clip, name: phrase.name },
    { ...clip, id: 99, name: "Chorus entrance" },
  ];
  const next = updatePhraseContent(session, phrase.id, { name: "Bass answer" });
  expect(next.patterns![0]?.name).toBe("Bass answer");
  expect(next.tracks[0]?.clips.map((clip) => clip.name)).toEqual(["Bass answer", "Chorus entrance"]);
});

describe("independent phrase variations", () => {
  it("places repeated variations outside phrase and caller-supplied song bounds", () => {
    let session = normalizePhraseWorkspace(legacy());
    const sourceId = session.patterns![0]!.id;
    const placements = session.tracks;
    const song = { x: 0, y: 160, width: 248, height: 112 };
    const overlap = (a: { x: number; y: number; width: number; height: number }, b: typeof a) =>
      a.x < b.x + b.width && a.x + a.width > b.x && a.y < b.y + b.height && a.y + a.height > b.y;
    for (let index = 0; index < 12; index++) {
      const before = session;
      const result = createPhraseVariation(session, sourceId, { occupiedCards: [song] });
      session = result.session;
      const created = session.patterns!.find(({ id }) => id === result.phraseId)!;
      const bounds = { ...created.canvas_position!, width: 204, height: 126 };
      expect(overlap(bounds, song)).toBe(false);
      for (const phrase of before.patterns!) expect(overlap(bounds, { ...phrase.canvas_position!, width: 204, height: 126 })).toBe(false);
      expect(session.tracks).toBe(placements);
    }
  });

  it("deeply copies expression content while sharing instrument identity and honoring explicit position", () => {
    const session = normalizePhraseWorkspace(legacy());
    const source = session.patterns![0]!;
    source.notes[0]!.expression = { bend: { from: 0, to: 7, curve: "linear", points: [{ position: 0, value: 0 }, { position: 1, value: 7 }] } };
    source.notes[0]!.attributes = { cutoff: 400 };
    const position = { x: 8, y: 9 };
    const result = createPhraseVariation(session, source.id, { canvasPosition: position });
    const variation = result.session.patterns!.find(({ id }) => id === result.phraseId)!;
    expect(variation.canvas_position).toEqual(position);
    expect(variation.instrument_id).toBe(source.instrument_id);
    variation.notes[0]!.expression!.bend!.points![1]!.value = 12;
    variation.notes[0]!.attributes!.cutoff = 900;
    variation.canvas_position!.x = 100;
    expect(source.notes[0]?.expression?.bend?.points?.[1]?.value).toBe(7);
    expect(source.notes[0]?.attributes?.cutoff).toBe(400);
    expect(position.x).toBe(8);
    expect(result.session.tracks).toBe(session.tracks);
  });
});

describe("phrases that hold audio", () => {
  const withAudio = (): Session => ({
    bpm: 120,
    time_signature: [4, 4],
    instruments: [],
    patterns: [{ id: 3, name: "voice", notes: [], length_beats: 4, audio: 'file("/takes/voice.wav")', canvas_position: { x: 0, y: 0 } }],
    tracks: [{ id: 1, name: "voice", instrument: "sine(440)", clips: [
      { id: 9, start_bars: 0, length_bars: 1, notes: [], pattern_id: 3, loop_unit_beats: 4, audio: 'file("/takes/voice.wav")' },
    ] }],
  });

  it("refuses to give notes to a phrase that holds audio", () => {
    const session = withAudio();
    expect(updatePhraseNotes(session, 3, [note(60)])).toBe(session);
    expect(updatePhraseContent(session, 3, { notes: [note(60)], audio: 'file("/takes/voice.wav")' })).toBe(session);
  });

  it("refuses notes that come with an edit dropping the audio", () => {
    const session = withAudio();
    expect(updatePhraseContent(session, 3, { notes: [note(60)], audio: undefined })).toBe(session);
  });

  it("still takes other edits of a phrase that holds audio", () => {
    const renamed = updatePhraseContent(withAudio(), 3, { name: "lead vocal", notes: [] });
    expect(renamed.patterns![0]).toMatchObject({ name: "lead vocal", audio: 'file("/takes/voice.wav")', notes: [] });
  });

  it("refuses a clip note edit when the clip or its phrase holds audio", () => {
    const audio = 'file("/takes/voice.wav")';
    expect(refusesNoteEdit({ notes: [note(60)], audio: undefined }, { audio }, null)).toBe(true);
    expect(refusesNoteEdit({ notes: [note(60)], audio: undefined }, { audio: undefined }, { audio })).toBe(true);
    expect(refusesNoteEdit({ notes: [note(60)], audio }, null, null)).toBe(true);
    expect(refusesNoteEdit({ notes: [], audio }, { audio }, { audio })).toBe(false);
    expect(refusesNoteEdit({ notes: [note(60)], audio: undefined }, { audio: undefined }, { audio: undefined })).toBe(false);
  });
});

it("gives a clip made into a variation the variation's name, and keeps a name the person gave it", () => {
  const session = normalizePhraseWorkspace(legacy());
  const phrase = session.patterns![0]!;
  const clip = session.tracks[0]!.clips[0]!;
  session.tracks[0]!.clips = [{ ...clip, name: phrase.name }, { ...clip, id: 99, name: "Chorus entrance" }];
  const inherited = makeClipVariation(session, clip.id);
  const made = inherited.patterns!.find((p) => p.id === inherited.tracks[0]!.clips[0]!.pattern_id)!;
  expect(made.id).not.toBe(phrase.id);
  expect(made.name).toBe(`${phrase.name} variation`);
  expect(inherited.tracks[0]!.clips[0]).toMatchObject({ pattern_id: made.id, name: made.name });
  const custom = makeClipVariation(session, 99);
  expect(custom.tracks[0]!.clips[1]!.name).toBe("Chorus entrance");
});

import { describe, expect, it } from "vitest";

import { prepareEffectAudition, preparePresetAudition, prepareSharedPresetAudition, prepareStandalonePresetAudition, sharedPresetContext } from "./presetAudition";
import type { Session } from "./types";

const session: Session = {
  bpm: 120,
  time_signature: [4, 4],
  master_volume: 1,
  tracks: [
    {
      id: 1,
      name: "Lead",
      instrument: "sine(@pitch)",
      clips: [
        {
          id: 10,
          start_bars: 0,
          length_bars: 1,
          notes: [
            {
              pitch: 67,
              start_beats: 0,
              length_beats: 1,
              velocity: 0.8,
            },
          ],
        },
      ],
    },
    { id: 2, name: "Bass", instrument: "saw(@pitch)", clips: [] },
  ],
};

describe("preset audition isolation", () => {
  it("plays an existing shared sound's preferred phrase through a candidate voice", () => {
    const shared: Session = {
      ...session,
      instruments: [{ id: 9, name: "Lead sound", expression: "sine(@pitch)", kind: "melodic" }],
      patterns: [
        { id: 20, name: "First idea", instrument_id: 9, length_beats: 2,
          notes: [{ pitch: 64, start_beats: 0, length_beats: 1, velocity: 0.7 }] },
        { id: 21, name: "Chosen melody", instrument_id: 9, length_beats: 4,
          notes: [{ pitch: 74, start_beats: 0.5, length_beats: 1, velocity: 0.9 }] },
      ],
    };

    const audition = prepareSharedPresetAudition(shared, 9, "drum_kit()", 21)!;
    expect(sharedPresetContext(shared, 9, 21)?.materialLabel).toBe("Chosen melody");
    expect(audition.trackId).toBe(3);
    expect(audition.notes).toEqual(shared.patterns![1]!.notes);
    expect(audition.maxBeats).toBe(4);
    expect(audition.session.tracks.find(({ id }) => id === audition.trackId))
      .toMatchObject({ instrument: "drum_kit()", drum_view: true });
    expect(audition.session.tracks.some(({ id }) => id === 1)).toBe(false);
    expect(shared.instruments![0]?.expression).toBe("sine(@pitch)");
    expect(shared.tracks[0]?.instrument).toBe("sine(@pitch)");
  });

  it("uses another playable shared phrase before falling back to the standalone C4 note", () => {
    const shared: Session = {
      ...session,
      instruments: [{ id: 9, name: "Lead sound", expression: "sine(@pitch)", kind: "melodic" }],
      patterns: [
        { id: 20, name: "Empty idea", instrument_id: 9, length_beats: 2, notes: [] },
        { id: 21, name: "Usable idea", instrument_id: 9, length_beats: 3,
          notes: [{ pitch: 72, start_beats: 0, length_beats: 1, velocity: 0.8 }] },
      ],
    };
    expect(prepareSharedPresetAudition(shared, 9, "square(@pitch)", 20)?.notes[0]?.pitch).toBe(72);
    shared.patterns = [shared.patterns![0]!];
    const fallback = prepareSharedPresetAudition(shared, 9, "square(@pitch)")!;
    expect(fallback.trackId).toBe(1);
    expect(fallback.notes).toEqual(prepareStandalonePresetAudition("square(@pitch)").notes);
    expect(sharedPresetContext(shared, 9)?.materialLabel).toBe("Reference · C4");
    expect(prepareSharedPresetAudition(shared, 999, "square(@pitch)")).toBeNull();
  });

  it("auditions without a destination or song state and creates a fresh scratch voice", () => {
    const first = prepareStandalonePresetAudition("sine(@pitch)");
    first.session.tracks[0]!.muted = true;
    const next = prepareStandalonePresetAudition("saw(@pitch)");
    expect(next.session.tracks).toHaveLength(1);
    expect(next.session.tracks[0]!.id).toBe(1);
    expect(next.session.tracks[0]!.muted).toBeUndefined();
    expect(next.session.tracks[0]!.instrument).toBe("saw(@pitch)");
    expect(next.notes.length).toBeGreaterThan(0);
    expect(next.session.tracks[0]!.clips).toEqual([]);
  });
  it("prepares the candidate against real track material without mutating the project", () => {
    const audition = preparePresetAudition(session, 1, "square(@pitch)");

    expect(audition?.fallbackPitch).toBe(67);
    expect(audition?.kind).toBe("notes");
    expect(audition?.notes).toEqual(session.tracks[0]?.clips[0]?.notes);
    expect(audition?.maxBeats).toBe(4);
    expect(audition?.session.tracks[0]?.instrument).toBe("square(@pitch)");
    expect(audition?.session.tracks[1]).toBe(session.tracks[1]);
    expect(session.tracks[0]?.instrument).toBe("sine(@pitch)");
  });

  it("uses middle C for an empty track and rejects a missing destination", () => {
    expect(preparePresetAudition(session, 2, "tri(@pitch)")?.fallbackPitch).toBe(60);
    expect(preparePresetAudition(session, 2, "tri(@pitch)")?.notes).toEqual([]);
    expect(preparePresetAudition(session, 99, "tri(@pitch)")).toBeNull();
  });

  it("previews appended effects without touching the project chain", () => {
    const effect = { kind: "lpf", params: [1200, 0.5] };
    const audition = prepareEffectAudition(session, 1, [effect]);

    expect(audition?.kind).toBe("notes");
    if (!audition || audition.kind !== "notes") {
      throw new Error("expected note-material effect preview");
    }
    expect(audition.fallbackPitch).toBe(67);
    expect(audition?.session.tracks[0]?.effects).toEqual([effect]);
    expect(audition?.session.tracks[1]).toBe(session.tracks[1]);
    expect(session.tracks[0]?.effects).toBeUndefined();
    expect(prepareEffectAudition(session, 99, [effect])).toBeNull();
  });

  it("auditions through a shared effect-chain reference without mutating it", () => {
    const shared: Session = {
      ...session,
      effect_chains: [
        {
          id: 7,
          source_name: "Shared",
          effects: [{ kind: "drive", params: [0.2] }],
        },
      ],
      tracks: session.tracks.map((track) => ({
        ...track,
        effect_chain_id: 7,
        effects: [{ kind: "drive", params: [0.2] }],
      })),
    };
    const audition = prepareEffectAudition(shared, 1, [
      { kind: "reverb", params: [0.6, 0.3, 0.2] },
    ]);

    expect(audition?.session.effect_chains?.[0]?.effects).toHaveLength(2);
    expect(audition?.session.tracks[1]?.effects).toHaveLength(2);
    expect(shared.effect_chains?.[0]?.effects).toHaveLength(1);
    expect(shared.tracks[1]?.effects).toHaveLength(1);
  });

  it("uses a bounded real region for an audio-only effect destination", () => {
    const audio: Session = {
      ...session,
      tracks: [
        {
          id: 4,
          name: "Vocal",
          instrument: "sine(@pitch)",
          clips: [
            {
              id: 41,
              start_bars: 6,
              length_bars: 4,
              notes: [],
              audio: 'file("take.wav")',
            },
          ],
        },
      ],
    };
    const effect = { kind: "drive", params: [0.4] };
    const audition = prepareEffectAudition(audio, 4, [effect]);

    expect(audition?.kind).toBe("audio");
    expect(audition?.maxBeats).toBe(8);
    expect(audition?.session.tracks[0]?.effects).toEqual([effect]);
    expect(audio.tracks[0]?.effects).toBeUndefined();
  });
});

it("names a picker audition after the sound, so an error says which sound did not play", () => {
  expect(prepareStandalonePresetAudition("sine(@pitch)", "Sub Sine").session.tracks[0]!.name).toBe("Sub Sine");
});

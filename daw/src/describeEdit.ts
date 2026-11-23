import type { ProjectDocument, SongDocument, Track } from "./types";

/** Edits keep unchanged parts by reference, so a reference check is cheap.
 *  A rebuilt object with the same content counts as unchanged. */
function differs(a: unknown, b: unknown): boolean {
  return a !== b && JSON.stringify(a) !== JSON.stringify(b);
}

const TRACK_FIELDS: ReadonlyArray<[keyof Track, string]> = [
  ["volume", "volume"], ["pan", "pan"], ["muted", "mute"], ["solo", "solo"],
  ["effects", "effects"], ["effect_chain_id", "effects"], ["sends", "sends"],
  ["instrument", "sound"], ["clips", "clips"], ["transpose", "transpose"],
  ["swing", "swing"], ["color", "color"],
];

function describeTrack(before: Track, after: Track): string | undefined {
  if (before.name !== after.name) return `Rename ${before.name} to ${after.name}`;
  const changed = TRACK_FIELDS.filter(([field]) => differs(before[field], after[field]));
  if (changed.length === 1) return `${after.name} ${changed[0][1]}`;
  if (changed.length > 1) return `${after.name} settings`;
  return differs(before, after) ? `${after.name} settings` : undefined;
}

function describeSong(before: SongDocument, after: SongDocument): string | undefined {
  if (before.name !== after.name) return `Rename ${before.name} to ${after.name}`;
  if (before.bpm !== after.bpm || differs(before.tempo_changes, after.tempo_changes)) return "Tempo";
  if (differs(before.time_signature, after.time_signature)) return "Time signature";
  const added = after.tracks.filter((track) => !before.tracks.some(({ id }) => id === track.id));
  const removed = before.tracks.filter((track) => !after.tracks.some(({ id }) => id === track.id));
  const joined = (group: Track) => after.tracks.filter((t) => t.group_id === group.id && before.tracks.find(({ id }) => id === t.id)?.group_id !== group.id).length;
  if (added.length === 1 && removed.length === 0 && added[0].is_group && joined(added[0]) > 0) {
    const n = joined(added[0]);
    return `Group ${n} ${n === 1 ? "track" : "tracks"}`;
  }
  if (removed.length === 1 && added.length === 0 && removed[0].is_group) return `Ungroup ${removed[0].name}`;
  if (added.length === 1 && removed.length === 0) return `Add track ${added[0].name}`;
  if (removed.length === 1 && added.length === 0) return `Delete track ${removed[0].name}`;
  if (added.length || removed.length) return "Tracks";
  const busesAdded = (after.buses ?? []).filter((bus) => !(before.buses ?? []).some(({ id }) => id === bus.id));
  const busesRemoved = (before.buses ?? []).filter((bus) => !(after.buses ?? []).some(({ id }) => id === bus.id));
  if (busesAdded.length === 1 && !busesRemoved.length) return `Add bus ${busesAdded[0].name}`;
  if (busesRemoved.length === 1 && !busesAdded.length) return `Remove bus ${busesRemoved[0].name}`;
  const renamedBus = (after.buses ?? []).find((bus) => (before.buses ?? []).some((old) => old.id === bus.id && old.name !== bus.name));
  if (renamedBus) return `Rename bus ${before.buses!.find(({ id }) => id === renamedBus.id)!.name} to ${renamedBus.name}`;
  const tracks = after.tracks.flatMap((track) => {
    const old = before.tracks.find(({ id }) => id === track.id);
    const label = old && describeTrack(old, track);
    return label ? [label] : [];
  });
  if (tracks.length === 1) return tracks[0];
  if (tracks.length > 1) return "Several tracks";
  if (before.master_volume !== after.master_volume) return "Master volume";
  if (before.master_pan !== after.master_pan) return "Master pan";
  if (differs(before.master_effects, after.master_effects)) return "Master effects";
  if (differs(before.buses, after.buses) || differs(before.master_mix, after.master_mix)) return "Buses";
  if (differs(before.sections, after.sections)) return "Sections";
  if (differs(before.markers, after.markers)) return "Markers";
  if (differs(before.loop_region, after.loop_region)) return "Loop";
  if (differs(before.canvas_position, after.canvas_position)) return `Move ${after.name}`;
  return differs(before, after) ? `${after.name} settings` : undefined;
}

/**
 * A short name for what changed between two versions of a project, such as
 * "Saw Bass volume" or "Phrase 2 notes". Undo and redo show it, so the
 * user can see what came back or went away.
 */
export function describeEdit(before: ProjectDocument, after: ProjectDocument): string | null {
  const songsAdded = after.songs.filter((song) => !before.songs.some(({ id }) => id === song.id));
  const songsRemoved = before.songs.filter((song) => !after.songs.some(({ id }) => id === song.id));
  if (songsAdded.length === 1 && !songsRemoved.length) return `Add song ${songsAdded[0].name}`;
  if (songsRemoved.length === 1 && !songsAdded.length) return `Delete song ${songsRemoved[0].name}`;

  const songs = after.songs.flatMap((song) => {
    const old = before.songs.find(({ id }) => id === song.id);
    const label = old && describeSong(old, song);
    return label ? [label] : [];
  });

  const phrasesAdded = after.patterns.filter((phrase) => !before.patterns.some(({ id }) => id === phrase.id));
  const phrasesRemoved = before.patterns.filter((phrase) => !after.patterns.some(({ id }) => id === phrase.id));
  const phraseName = (phrase: { id: number; name?: string }) => phrase.name ?? `Phrase ${phrase.id}`;
  if (phrasesAdded.length === 1 && !phrasesRemoved.length) {
    const added = phraseName(phrasesAdded[0]);
    const source = before.patterns.find((phrase) => `${phraseName(phrase)} variation` === added);
    return source ? `Make variation of ${phraseName(source)}` : `New phrase ${added}`;
  }
  if (phrasesRemoved.length === 1 && !phrasesAdded.length) return `Delete phrase ${phraseName(phrasesRemoved[0])}`;
  const phrases = after.patterns.flatMap((phrase) => {
    const old = before.patterns.find(({ id }) => id === phrase.id);
    if (!old || !differs(old, phrase)) return [];
    if (old.name !== phrase.name) return [`Rename ${phraseName(old)} to ${phraseName(phrase)}`];
    if (differs(old.notes, phrase.notes)) return [`${phraseName(phrase)} notes`];
    if (old.instrument_id !== phrase.instrument_id) return [`${phraseName(phrase)} sound`];
    if (old.length_beats !== phrase.length_beats) return [`${phraseName(phrase)} length`];
    if (differs(old.canvas_position, phrase.canvas_position)) return [`Move ${phraseName(phrase)}`];
    return [`${phraseName(phrase)} settings`];
  });

  const instrumentsAdded = after.instruments.filter((sound) => !before.instruments.some(({ id }) => id === sound.id));
  const instrumentsRemoved = before.instruments.filter((sound) => !after.instruments.some(({ id }) => id === sound.id));
  const instruments = after.instruments.flatMap((sound) => {
    const old = before.instruments.find(({ id }) => id === sound.id);
    if (!old || !differs(old, sound)) return [];
    return [old.name !== sound.name ? `Rename ${old.name} to ${sound.name}` : `${sound.name} sound`];
  });

  // A phrase edit also rewrites the notes of every clip that plays it. The
  // phrase is what the user touched, so it names the edit.
  if (phrases.length === 1) return phrases[0];
  if (instrumentsAdded.length === 1 && !instrumentsRemoved.length) return `Add sound ${instrumentsAdded[0].name}`;
  if (instrumentsRemoved.length === 1 && !instrumentsAdded.length) return `Delete sound ${instrumentsRemoved[0].name}`;
  if (instruments.length === 1) return instruments[0];
  if (songs.length === 1) return songs[0];
  if (differs(before.loose_placements, after.loose_placements)) return "Phrase cards";
  if (before.title !== after.title) return "Project title";
  // Several things changed in one step. Name them, or count them.
  const several = [...phrases, ...instruments, ...songs];
  if (phrases.length > 1 && phrases.every((label) => label.endsWith(" notes"))) {
    return `${joinNames(phrases.map((label) => label.slice(0, -" notes".length)))} notes`;
  }
  if (several.length > 0) return several.length <= 2 ? several.join(" and ") : `${several[0]} and ${several.length - 1} more`;
  if (phrasesAdded.length || phrasesRemoved.length) return "Phrases";
  if (instrumentsAdded.length || instrumentsRemoved.length) return "Sounds";
  if (songsAdded.length || songsRemoved.length) return "Songs";
  return differs(before, after) ? "Project settings" : null;
}

/** "A", "A and B", "A, B and C". */
function joinNames(names: readonly string[]): string {
  return names.length <= 1 ? names[0] ?? "" : `${names.slice(0, -1).join(", ")} and ${names[names.length - 1]}`;
}

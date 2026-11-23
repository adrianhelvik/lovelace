import type { InstrumentDefinition, Pattern, ProjectDocument } from "./types";

/** Where a phrase plays: on one track of one song, or as a card on the
 *  canvas. */
type PhrasePlace = string;

const songPlace = (songId: number, trackId: number): PhrasePlace => `song:${songId}:track:${trackId}`;
const CANVAS: PhrasePlace = "canvas";

/** The places each phrase plays, in song, track, clip order, then the
 *  canvas. */
function phrasePlaces(project: ProjectDocument): Map<number, PhrasePlace[]> {
  const places = new Map<number, PhrasePlace[]>();
  const add = (phraseId: number | undefined, place: PhrasePlace) => {
    if (phraseId == null) return;
    const list = places.get(phraseId) ?? [];
    if (!list.includes(place)) list.push(place);
    places.set(phraseId, list);
  };
  for (const song of project.songs) {
    for (const track of song.tracks) for (const clip of track.clips) add(clip.pattern_id, songPlace(song.id, track.id));
  }
  for (const card of project.loose_placements ?? []) add(card.clip.pattern_id, CANVAS);
  return places;
}

/** Where a sound plays: through the phrases of one track, or through one
 *  phrase on the canvas or nowhere. */
function soundPlace(phraseId: number, places: Map<number, PhrasePlace[]>): string {
  const place = places.get(phraseId)?.[0];
  return place == null || place === CANVAS ? `phrase:${phraseId}` : place;
}

const nextIdAfter = (ids: Iterable<number>) => Math.max(0, ...ids) + 1;

/** The place that keeps `owned` when it plays in several: one it already
 *  played in before the edit, else the first. */
function keeper<T>(places: readonly T[], before: readonly T[] | undefined): T {
  return places.find((place) => before?.includes(place)) ?? places[0]!;
}

/** Each song owns what it plays. A phrase plays on one track of one song, or
 *  on the canvas. A sound plays through the phrases of one track, or through
 *  one canvas phrase. A library sound is never played: it is where new sounds
 *  start. Wherever an edit made two places share a phrase or a sound, such
 *  as duplicating a track or pasting a clip into another song, the place that
 *  already had it keeps it and the new place gets its own copy. Repeats of a
 *  phrase on one track stay one phrase.
 *
 *  `previous` is the project before the edit. Without it, the first place in
 *  song, track and canvas order keeps what is shared. */
export function giveEachPlaceItsOwnMaterial(project: ProjectDocument, previous?: ProjectDocument): ProjectDocument {
  let patterns = project.patterns;
  let instruments = project.instruments;
  let songs = project.songs;
  let loose = project.loose_placements;

  // Phrases first, so each phrase has one place before sounds are split.
  const places = phrasePlaces(project);
  const placesBefore = previous ? phrasePlaces(previous) : undefined;
  let nextPhrase = nextIdAfter(patterns.map(({ id }) => id));
  const moved = new Map<string, number>(); // `${place}|${old phrase id}` → copy's id
  for (const [phraseId, list] of places) {
    if (list.length < 2) continue;
    const source = patterns.find(({ id }) => id === phraseId);
    if (!source) continue;
    const keep = keeper(list, placesBefore?.get(phraseId));
    for (const place of list) {
      if (place === keep) continue;
      const id = nextPhrase++;
      moved.set(`${place}|${phraseId}`, id);
      patterns = [...patterns, { ...structuredClone(source), id, source_name: undefined }];
    }
  }
  if (moved.size > 0) {
    songs = songs.map((song) => ({
      ...song,
      tracks: song.tracks.map((track) => ({
        ...track,
        clips: track.clips.map((clip) => {
          const id = clip.pattern_id == null ? undefined : moved.get(`${songPlace(song.id, track.id)}|${clip.pattern_id}`);
          return id == null ? clip : { ...clip, pattern_id: id };
        }),
      })),
    }));
    loose = loose?.map((card) => {
      const id = card.clip.pattern_id == null ? undefined : moved.get(`${CANVAS}|${card.clip.pattern_id}`);
      return id == null ? card : { ...card, clip: { ...card.clip, pattern_id: id } };
    });
  }

  // Then sounds.
  const settled: ProjectDocument = { ...project, patterns, songs, loose_placements: loose };
  const settledPlaces = phrasePlaces(settled);
  const soundPlacesBefore = previous ? soundPlaces(previous, phrasePlaces(previous)) : undefined;
  const library = new Set(instruments.filter((sound) => sound.library).map(({ id }) => id));
  const uses = soundPlaces(settled, settledPlaces);
  let nextSound = nextIdAfter(instruments.map(({ id }) => id));
  const reassigned = new Map<number, number>(); // phrase id → its own sound's id
  for (const [soundId, byPlace] of uses) {
    const source = instruments.find(({ id }) => id === soundId);
    if (!source) continue;
    const list = [...byPlace.keys()];
    if (!library.has(soundId) && list.length < 2) continue;
    const keep = library.has(soundId) ? null : keeper(list, soundPlacesBefore?.get(soundId) && [...soundPlacesBefore.get(soundId)!.keys()]);
    for (const place of list) {
      if (place === keep) continue;
      const copy: InstrumentDefinition = { id: nextSound++, name: source.name, expression: source.expression, kind: source.kind };
      instruments = [...instruments, copy];
      for (const phraseId of byPlace.get(place)!) reassigned.set(phraseId, copy.id);
    }
  }
  if (reassigned.size > 0) {
    patterns = patterns.map((phrase) => {
      const id = reassigned.get(phrase.id);
      return id == null ? phrase : { ...phrase, instrument_id: id };
    });
  }

  if (moved.size === 0 && reassigned.size === 0) return project;
  return { ...project, patterns, instruments, songs, loose_placements: loose };
}

/** For each sound, the phrases that play it, by the place they play in. */
function soundPlaces(project: ProjectDocument, places: Map<number, PhrasePlace[]>): Map<number, Map<string, number[]>> {
  const uses = new Map<number, Map<string, number[]>>();
  for (const phrase of project.patterns as Pattern[]) {
    if (phrase.instrument_id == null || phrase.audio != null) continue;
    const byPlace = uses.get(phrase.instrument_id) ?? new Map<string, number[]>();
    const place = soundPlace(phrase.id, places);
    byPlace.set(place, [...(byPlace.get(place) ?? []), phrase.id]);
    uses.set(phrase.instrument_id, byPlace);
  }
  return uses;
}

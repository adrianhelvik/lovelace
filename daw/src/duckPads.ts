// The pads a duck can listen to: the pads of the kit each track plays. A
// track plays its own sound, or the sounds of the phrases it places.

import { isKit, parseKit } from "./kit";
import { trackSounds } from "./patchGraph";
import { ducksWithoutPads, type PadsOf } from "./trackDucks";
import type { Session, Track } from "./types";

/** The pads of the first kit each track of `session` plays. */
export function padsOfSession(session: Session): PadsOf {
  return (track: Track) => {
    for (const sound of trackSounds(session, track)) {
      const kit = sound.expression == null ? null : parseKit(sound.expression);
      if (kit) return kit.pads;
    }
    return [];
  };
}

/** Whether `track` plays a kit whose text cannot be read. */
function playsUnreadableKit(session: Session, track: Track): boolean {
  return trackSounds(session, track).some((sound) => sound.expression != null && isKit(sound.expression) && !parseKit(sound.expression));
}

/** `session` without the ducks on pads its kits no longer have. The same
 *  session when every such duck still has its pad. */
export function withoutDucksOnMissingPads(session: Session): Session {
  const ducks = session.ducks ?? [];
  if (!ducks.some((duck) => duck.trigger_pad != null)) return session;
  const kept = ducksWithoutPads(ducks, session.tracks, padsOfSession(session), (track) => playsUnreadableKit(session, track));
  return kept.length === ducks.length ? session : { ...session, ducks: kept };
}

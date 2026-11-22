import { trackEffects, trackSounds } from "./patchGraph";
import { readSoundExpressionEffects } from "./soundExpressionEffects";
import type { Session, Track } from "./types";

/**
 * How many effects a track runs: those inside the sounds it plays, and those
 * on the track. This is the number of rows the Track panel lists, so the
 * mixer strip, the track header and the panel show the same count. A
 * switched-off effect still counts, because the panel still lists it.
 */
export function trackEffectCount(session: Session, track: Track): number {
  const inSounds = trackSounds(session, track)
    .reduce((count, sound) => count + (sound.expression ? readSoundExpressionEffects(sound.expression).effects.length : 0), 0);
  return inSounds + trackEffects(session, track).length;
}

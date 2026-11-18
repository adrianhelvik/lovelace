import type { Session } from "./types";

/** The mixer fields of a session, in the shape `transport_set_mix` reads.
 *  Sent on every fader, pan, mute or solo change while playing, so it leaves
 *  out the notes and clips the mixer never needs. */
export interface MixView {
  bpm: number;
  time_signature: [number, number];
  tempo_changes: NonNullable<Session["tempo_changes"]>;
  sections: NonNullable<Session["sections"]>;
  tracks: {
    id: number;
    is_group: boolean;
    group_id: number | null;
    volume: number;
    pan: number;
    muted: boolean;
    solo: boolean;
    solo_defeat: boolean;
    automation: Record<string, unknown>;
  }[];
  master_volume: number;
  master_pan: number;
  master_muted: boolean;
  master_automation: NonNullable<Session["master_automation"]>;
}

const MIX_CURVES = ["volume", "pan"] as const;

export function mixViewOf(session: Session): MixView {
  return {
    bpm: session.bpm,
    time_signature: session.time_signature,
    tempo_changes: session.tempo_changes ?? [],
    sections: session.sections ?? [],
    tracks: session.tracks.map((t) => {
      const automation: Record<string, unknown> = {};
      for (const key of MIX_CURVES) {
        const curve = t.automation?.[key];
        if (curve) automation[key] = curve;
      }
      return {
        id: t.id,
        is_group: t.is_group ?? false,
        group_id: t.group_id ?? null,
        volume: t.volume ?? 1,
        pan: t.pan ?? 0,
        muted: t.muted ?? false,
        solo: t.solo ?? false,
        solo_defeat: t.solo_defeat ?? false,
        automation,
      };
    }),
    master_volume: session.master_volume ?? 1,
    master_pan: session.master_pan ?? 0,
    master_muted: session.master_muted ?? false,
    master_automation: session.master_automation ?? {},
  };
}

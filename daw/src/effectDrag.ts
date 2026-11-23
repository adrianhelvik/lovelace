// Where a dragged effect row lands.
//
// The Track panel drags rows with pointer events, not the browser's drag and
// drop, so the drag works the same in every web view. Each pointer move asks
// what is under the pointer, and this module turns that element into a place.
//
// Inside the panel a drop moves the row. On a track header, a mixer strip, a
// bus strip or the master strip a drop adds a copy of the effect there.

import type { EffectOwner } from "./patchGraph";
import type { RowGroup, RowPlace } from "./trackPanel";
import type { Session } from "./types";

/** What is under the pointer during a row drag. */
export type DragHit =
  | { kind: "row"; group: RowGroup; index: number; half: "upper" | "lower" }
  | { kind: "caption"; group: RowGroup }
  | { kind: "into-sound" }
  | { kind: "end" }
  | { kind: "track"; trackId: number }
  | { kind: "bus"; busName: string }
  | { kind: "master" };

/** The attributes the panel puts on its drop places. */
export const DROP_ATTR = {
  row: "data-effect-key",
  caption: "data-caption",
  intoSound: "data-drop-into-sound",
  end: "data-drop-end",
} as const;

/** The elements outside the panel that take a copy of a dropped row. */
export const COPY_PLACES = "[data-track-id], [data-mixer-strip], [data-bus-strip], [data-master-strip]";

/** The pixels a pointer moves before a press on a row becomes a drag. A
 *  shorter move stays a click, which opens the row. */
export const DRAG_START_DISTANCE = 4;

/** What `element`, the element under the pointer at height `clientY`, is a
 *  part of. Null when it is none of the places a row can go. */
export function dragHitOf(element: Element | null, clientY: number): DragHit | null {
  if (!element) return null;
  const row = element.closest(`[${DROP_ATTR.row}]`);
  if (row) {
    const [group, index] = (row.getAttribute(DROP_ATTR.row) ?? "").split(":");
    if ((group === "sound" || group === "own") && index != null && /^\d+$/.test(index)) {
      const rect = row.getBoundingClientRect();
      return { kind: "row", group, index: Number(index), half: clientY < rect.top + rect.height / 2 ? "upper" : "lower" };
    }
  }
  const caption = element.closest(`[${DROP_ATTR.caption}]`)?.getAttribute(DROP_ATTR.caption);
  if (caption === "sound" || caption === "own") return { kind: "caption", group: caption };
  if (element.closest(`[${DROP_ATTR.intoSound}]`)) return { kind: "into-sound" };
  if (element.closest(`[${DROP_ATTR.end}]`)) return { kind: "end" };
  const track = element.closest("[data-track-id], [data-mixer-strip]");
  if (track) {
    const id = Number(track.getAttribute("data-track-id") ?? track.getAttribute("data-mixer-strip"));
    if (Number.isFinite(id)) return { kind: "track", trackId: id };
  }
  const bus = element.closest("[data-bus-strip]")?.getAttribute("data-bus-strip");
  if (bus) return { kind: "bus", busName: bus };
  if (element.closest("[data-master-strip]")) return { kind: "master" };
  return null;
}

/** The track, bus or master a hit outside the panel copies a row to. Null
 *  for a hit inside the panel, or for a track or bus the song does not
 *  have. */
export function copyOwnerOfHit(hit: DragHit, session: Session): EffectOwner | null {
  switch (hit.kind) {
    case "track": return session.tracks.some((t) => t.id === hit.trackId) ? { kind: "track", trackId: hit.trackId } : null;
    case "bus": {
      const id = session.buses?.find((b) => b.name === hit.busName)?.id;
      return id == null ? null : { kind: "bus", busId: id };
    }
    case "master": return { kind: "master" };
    default: return null;
  }
}

/** The lengths of the panel's two groups, and the group "+ Add effect" adds
 *  to, which is where "put it last" puts a row. */
export interface PanelShape { sound: number; own: number; addGroup: RowGroup }

/** The place in the panel's list a hit stands for, or null for a hit outside
 *  the list. A row's upper half is the place before it and its lower half the
 *  place after it. A caption is the top of its group. */
export function placeOfHit(hit: DragHit, shape: PanelShape): RowPlace | null {
  switch (hit.kind) {
    case "row": return { group: hit.group, index: hit.index + (hit.half === "lower" ? 1 : 0) };
    case "caption": return { group: hit.group, index: 0 };
    case "into-sound": return { group: "sound", index: shape.sound };
    case "end": return { group: shape.addGroup, index: shape[shape.addGroup] };
    default: return null;
  }
}

/** The line a drop at `place` draws: above or below one row. A place at the
 *  end of a group draws below its last row. Null for an empty group, whose
 *  caption or drop box lights up instead. */
export function dropLineOf(place: RowPlace, shape: PanelShape): { key: string; edge: "before" | "after" } | null {
  const length = shape[place.group];
  if (place.index < length) return { key: `${place.group}:${place.index}`, edge: "before" };
  if (length > 0) return { key: `${place.group}:${length - 1}`, edge: "after" };
  return null;
}

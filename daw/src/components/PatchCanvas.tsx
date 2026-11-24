import { For, Match, Show, Switch, createEffect, createMemo, createSignal, on, onCleanup, onMount, untrack, type JSX } from "solid-js";
import { Portal } from "solid-js/web";
import { fitCanvasView } from "../canvasView";
import { menuItem, menuSeparator, openContextMenuAt } from "../contextMenu";
import { EFFECT_CHAIN_MIME, EFFECT_MIME, effectLabel } from "../effects";
import { droppedEffects, newEffectFor } from "../sendBus";
import { closeOnEscape } from "../escapeDismiss";
import {
  BOX_GAP,
  MASTER_ROW_ID,
  OUTLINE_PAD,
  OUTPUT_BOX_ID,
  ROW_PITCH,
  SIDECHAIN_PORT_X,
  buildPatchGraph,
  busBoxId,
  cablePath,
  editableTrackSound,
  effectBoxId,
  effectShortLabel,
  effectSummaryParts,
  faderBoxId,
  layoutPatchGraph,
  ownerEffects,
  soundBoxId,
  soundStages,
  type EffectOwner,
  type EffectSlot,
  type PatchBox,
  type PatchCable,
  type Point,
  type Rect,
} from "../patchGraph";
import {
  addBus,
  addTrackDuck,
  addTrackWithSound,
  insertEffects,
  insertRefusal,
  makeTrackSoundPrivate,
  moveChangesNothing,
  moveEffect,
  moveRefusal,
  replaceTrackSound,
  takesSound,
  withTrackSoundExpression,
  removeEffect,
  removeSend,
  renameBus,
  replaceEffect,
  routeTrackToBus,
  routeTrackToMaster,
  setEffectEnabled,
  setEffectModulators,
  setEffectParam,
  setSendLevel,
  withOwnerEffects,
} from "../patchEdits";
import { resetEffect } from "../trackPanel";
import { EffectControls } from "./EffectRow";
import { meterOf, type GainReduction } from "../gainReduction";
import { modulationOf, type ModulationValues } from "../modulationValues";
import { followChoices } from "../modulators";
import { withBusLevel } from "../busRouting";
import { PRESET_NAME_MIME } from "../presets";
import { padsOfSession } from "../duckPads";
import { alreadyDucks, withDuckChanged } from "../trackDucks";
import type { Duck, Session, Track } from "../types";
import { formatDb, formatGainDb, formatPan, parseDecimal } from "../units";
import DecimalInput from "./DecimalInput";
import DuckPopover from "./DuckPopover";
import { anchorOf, createPopoverPlacement, type AnchorRect } from "../popoverPlacement";
import EffectPicker from "./EffectPicker";
import InlineEdit from "./InlineEdit";
import SoundPicker from "./SoundPicker";
import { MeterBarV } from "./Meter";
import { single } from "../lists";
import UiIcon from "./UiIcon";

export interface PatchCanvasProps {
  session: Session;
  /** The live gain reduction of the effects on tracks, buses and the master. */
  gainReduction?: GainReduction;
  /** The values modulators move, while the song plays. */
  modulation?: ModulationValues;
  /** A track's colour, by its place in `session.tracks`. */
  trackColor: (index: number) => string;
  /** A track's playback peak after its fader, linear. 0 while stopped. */
  trackLevel?: (trackId: number) => number;
  /** A bus's playback peak after its effects and its level in the master
   *  mix, linear. 0 while stopped. */
  busLevel?: (busId: number) => number;
  /** Apply an edit. Each call is its own undo step, unless `live` is set:
   *  then it joins the step of the gesture in progress. */
  onEdit: (update: (session: Session) => Session, options?: { live?: boolean }) => void;
  /** A pointer gesture starts and ends. Every live edit in between is one
   *  undo step. */
  onGestureStart?: () => void;
  onGestureEnd?: () => void;
  onChangeVolume: (trackId: number, volume: number) => void;
  onChangePan: (trackId: number, pan: number) => void;
  onToggleMute: (trackId: number) => void;
  onToggleSolo: (trackId: number, exclusive?: boolean) => void;
  onChangeMasterVolume: (volume: number) => void;
  onToggleMasterMute: () => void;
  /** Open the sound editor for a track's sound. */
  onOpenSound: (trackId: number) => void;
  /** Play a sound the sound picker offers, on the track it would replace. */
  onAuditionSound?: (trackId: number, expression: string) => void;
  /** Remove a bus as one undo step, with a notice. */
  onRemoveBus?: (busId: number) => void;
  /** Open a bus's effects in the Track panel. */
  onOpenBusEffects?: (busId: number) => void;
  onClose: () => void;
}

const VOL_MAX = 1.5;
/** The drag type the Sounds browser gives a sound. Its data is the sound's
 *  expression. */
const INSTRUMENT_MIME = "application/x-lovelace-instrument";
const DRAG_THRESHOLD = 4;

/** Where a sound from the Sounds browser lands: on a track's sound box, or
 *  below the rows as a new track. */
type SoundTarget = { kind: "track"; trackId: number } | { kind: "new" };

type Drag =
  /** `refusal` says why the place under the pointer does not take the effect. */
  | { kind: "effect"; from: EffectSlot; boxId: string; at: Point; offset: Point; copy: boolean; target: EffectSlot | null; refusal: string | null }
  | { kind: "browser"; target: EffectSlot | null; refusal: string | null }
  | { kind: "sound"; target: SoundTarget | null }
  | { kind: "route"; trackId: number; at: Point; target: string | null }
  | { kind: "duck"; trackId: number; at: Point; target: number | null };

type Popover =
  | { kind: "effect"; owner: EffectOwner; index: number; at: Anchor }
  | { kind: "picker"; slot: EffectSlot; at: Anchor; replace?: boolean }
  | { kind: "sound-picker"; trackId: number }
  | { kind: "send"; trackId: number; sendIndex: number; at: Anchor }
  | { kind: "duck"; duckIndex: number; at: Anchor };

type Anchor = AnchorRect;

/** The song's signal path as boxes and cables. It reads the session and edits
 *  it through `onEdit`, and keeps no song state of its own. */
/** Below this zoom the boxes show their names only, so the text stays
 *  readable. Zooming in shows each effect's values again. */
const COMPACT_BELOW = 0.95;

export default function PatchCanvas(props: PatchCanvasProps): JSX.Element {
  let viewport!: HTMLDivElement;
  let root!: HTMLDivElement;
  const padsOf = createMemo(() => padsOfSession(props.session));
  const graph = createMemo(() => buildPatchGraph(props.session));
  const layout = createMemo(() => layoutPatchGraph(graph()));
  const [view, setView] = createSignal({ x: 0, y: 0, zoom: 1 });
  const [drag, setDrag] = createSignal<Drag | null>(null);
  const [popover, setPopover] = createSignal<Popover | null>(null);
  const [selected, setSelected] = createSignal<string | null>(null);
  const [hoverCable, setHoverCable] = createSignal<string | null>(null);

  const tracks = () => props.session.tracks;
  const trackById = (id: number) => tracks().find((t) => t.id === id);
  const trackIndex = (id: number) => tracks().findIndex((t) => t.id === id);
  const busById = (id: number) => props.session.buses?.find((b) => b.id === id);
  const colorOfRow = (rowId: string) => {
    const row = graph().rows.find((r) => r.id === rowId);
    if (row?.kind === "track") return props.trackColor(trackIndex(row.trackId!));
    if (row?.kind === "bus") return "var(--color-bus)";
    return "var(--color-accent)";
  };
  const ownerName = (owner: EffectOwner) => owner.kind === "sound" ? `the ${trackById(owner.trackId)?.name ?? ""} sound`
    : owner.kind === "track" ? trackById(owner.trackId)?.name ?? "track"
    : owner.kind === "bus" ? busById(owner.busId)?.name ?? "bus" : "Master";
  /** How many phrases outside the track play the track's shared sound. */
  const otherUses = (trackId: number) => {
    const box = graph().boxes.get(soundBoxId(trackId));
    return box?.kind === "sound" ? box.otherUses : 0;
  };
  const boxName = (id: string): string => {
    const box = graph().boxes.get(id);
    if (!box) return "";
    switch (box.kind) {
      case "sound": return `${trackById(box.trackId)?.name ?? ""} sound`;
      case "effect": return `${effectLabel(box.effect.kind)} on ${ownerName(box.owner)}`;
      case "fader": return `${trackById(box.trackId)?.name ?? ""} fader`;
      case "bus": return box.name;
      case "mix": return "the master mix";
      case "output": return "the master output";
    }
  };

  // ── View: fit, pan, zoom ──────────────────────────────────────────────
  const contentItems = (): Rect[] => [...layout().boxes.values(), ...layout().soundOutlines.values(), layout().masterOutline];
  function fit() {
    const next = fitCanvasView(contentItems(), viewport.clientWidth, viewport.clientHeight, 40);
    if (next) setView(next);
  }
  const toWorld = (clientX: number, clientY: number): Point => {
    const rect = viewport.getBoundingClientRect();
    const v = view();
    return { x: (clientX - rect.left - v.x) / v.zoom, y: (clientY - rect.top - v.y) / v.zoom };
  };
  const zoomAt = (clientX: number, clientY: number, zoom: number, from = view()) => {
    const rect = viewport.getBoundingClientRect();
    const next = Math.max(0.1, Math.min(1.8, zoom));
    const ax = clientX - rect.left, ay = clientY - rect.top;
    const wx = (ax - from.x) / from.zoom, wy = (ay - from.y) / from.zoom;
    setView({ zoom: next, x: ax - wx * next, y: ay - wy * next });
  };
  // A new row or box, such as a new bus, can fall outside the view. The view
  // fits again when the graph changes shape. A change of a value keeps the
  // person's own pan and zoom.
  const shape = createMemo(() => graph().rows.map((row) => `${row.id}:${row.boxIds.length}`).join("|"));
  createEffect(on(shape, () => { if (viewport && viewport.clientWidth > 0) fit(); }, { defer: true }));
  onMount(() => {
    let fitted = false;
    const tryFit = () => {
      if (fitted || viewport.clientWidth <= 0 || viewport.clientHeight <= 0) return;
      fitted = true;
      fit();
    };
    tryFit();
    const observer = typeof ResizeObserver === "undefined" ? undefined : new ResizeObserver(tryFit);
    observer?.observe(viewport);
    const wheel = (event: WheelEvent) => {
      event.preventDefault();
      if (event.ctrlKey || event.metaKey) zoomAt(event.clientX, event.clientY, view().zoom * Math.exp(-event.deltaY * 0.002));
      else setView((v) => ({ ...v, x: v.x - event.deltaX, y: v.y - event.deltaY }));
    };
    let pinchStart = view();
    const gestureStart = (event: Event) => { event.preventDefault(); pinchStart = view(); };
    const gestureChange = (event: Event) => {
      const gesture = event as Event & { scale?: number; clientX?: number; clientY?: number };
      event.preventDefault();
      if (typeof gesture.scale !== "number" || gesture.scale <= 0) return;
      zoomAt(gesture.clientX ?? 0, gesture.clientY ?? 0, pinchStart.zoom * gesture.scale, pinchStart);
    };
    viewport.addEventListener("wheel", wheel, { passive: false });
    viewport.addEventListener("gesturestart", gestureStart);
    viewport.addEventListener("gesturechange", gestureChange);
    root.focus({ preventScroll: true });
    onCleanup(() => {
      observer?.disconnect();
      viewport.removeEventListener("wheel", wheel);
      viewport.removeEventListener("gesturestart", gestureStart);
      viewport.removeEventListener("gesturechange", gestureChange);
    });
  });

  function startPan(event: PointerEvent) {
    const onBackground = event.target === viewport || (event.target as Element).hasAttribute?.("data-patch-background");
    if (!(event.button === 1 || (event.button === 0 && onBackground))) return;
    event.preventDefault();
    setSelected(null);
    const start = { x: event.clientX, y: event.clientY };
    const origin = view();
    track(event, (move) => setView({ ...origin, x: origin.x + move.clientX - start.x, y: origin.y + move.clientY - start.y }));
  }

  /** Follow one pointer until it lifts. Escape ends the gesture with
   *  `done(null)`, so a cancelled drag changes nothing. */
  function track(event: PointerEvent, move: (e: PointerEvent) => void, done?: (e: PointerEvent | null) => void) {
    const owner = window;
    const onMove = (e: PointerEvent) => { if (e.pointerId === event.pointerId) move(e); };
    const onUp = (e: PointerEvent) => { if (e.pointerId !== event.pointerId) return; cleanup(); done?.(e); };
    const onCancel = () => { cleanup(); done?.(null); };
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== "Escape") return;
      e.preventDefault();
      e.stopImmediatePropagation();
      onCancel();
    };
    const cleanup = () => {
      owner.removeEventListener("pointermove", onMove);
      owner.removeEventListener("pointerup", onUp);
      owner.removeEventListener("pointercancel", onCancel);
      owner.removeEventListener("blur", onCancel);
      owner.removeEventListener("keydown", onKey, true);
    };
    owner.addEventListener("pointermove", onMove);
    owner.addEventListener("pointerup", onUp);
    owner.addEventListener("pointercancel", onCancel);
    owner.addEventListener("blur", onCancel);
    owner.addEventListener("keydown", onKey, true);
  }

  // ── Where a drop lands ────────────────────────────────────────────────
  /** The place in an effect chain under a point, or null over a place that
   *  takes no effect, such as empty space or a track that plays several
   *  sounds. Inside a sound's outline the place is in the sound. */
  function slotAt(p: Point): EffectSlot | null {
    for (const row of graph().rows) {
      const band = layout().rows.get(row.id)!;
      if (p.y < band.y || p.y >= band.y + ROW_PITCH) continue;
      const boxes = row.boxIds.map((id) => ({ box: graph().boxes.get(id)!, rect: layout().boxes.get(id)! }));
      const first = boxes[0]?.rect, last = boxes[boxes.length - 1]?.rect;
      if (!first || !last) continue;
      if (p.x < first.x - BOX_GAP || p.x > last.x + last.width + BOX_GAP * 2) continue;
      let owner: EffectOwner;
      if (row.kind === "track") {
        const outline = layout().soundOutlines.get(row.id)!;
        if (p.x < outline.x + outline.width) {
          if (!editableTrackSound(props.session, row.trackId!)) return null;
          const own = row.soundBoxIds.slice(1).map((id) => layout().boxes.get(id)!);
          return { owner: { kind: "sound", trackId: row.trackId! }, index: own.filter((rect) => rect.x + rect.width / 2 < p.x).length };
        }
        owner = { kind: "track", trackId: row.trackId! };
      } else if (row.kind === "bus") owner = { kind: "bus", busId: row.busId! };
      else owner = { kind: "master" };
      const effects = boxes.filter(({ box }) => box.kind === "effect");
      const index = effects.filter(({ rect }) => rect.x + rect.width / 2 < p.x).length;
      return { owner, index };
    }
    return null;
  }
  /** The x of the gap that a slot stands for, for the drop marker. */
  function slotMarker(slot: EffectSlot): { x: number; y: number } | null {
    const rowId = rowOf(slot.owner);
    const row = graph().rows.find((r) => r.id === rowId);
    if (!row) return null;
    const band = layout().rows.get(rowId)!;
    const count = ownerEffects(props.session, slot.owner).length;
    const after = slot.index < count ? effectBoxId(slot.owner, slot.index) : undefined;
    if (after) return { x: layout().boxes.get(after)!.x - BOX_GAP / 2, y: band.y };
    if (slot.owner.kind === "sound") {
      const lastId = row.soundBoxIds[row.soundBoxIds.length - 1];
      if (lastId === undefined) return null;
      const last = layout().boxes.get(lastId)!;
      return { x: last.x + last.width + OUTLINE_PAD / 2, y: band.y };
    }
    const tail = slot.owner.kind === "track" ? faderBoxId(slot.owner.trackId) : slot.owner.kind === "master" ? OUTPUT_BOX_ID : undefined;
    if (tail) return { x: layout().boxes.get(tail)!.x - BOX_GAP / 2, y: band.y };
    const lastId = row.boxIds[row.boxIds.length - 1];
    if (lastId === undefined) return null;
    const last = layout().boxes.get(lastId)!;
    return { x: last.x + last.width + BOX_GAP / 2, y: band.y };
  }
  const rowOf = (owner: EffectOwner) => owner.kind === "track" || owner.kind === "sound" ? `track:${owner.trackId}`
    : owner.kind === "bus" ? `bus:${owner.busId}` : MASTER_ROW_ID;
  /** Where a sound from the browser lands: a sound box that takes it, or the
   *  empty space below the track rows, where it makes a new track. */
  function soundTargetAt(p: Point): SoundTarget | null {
    for (const row of graph().rows) {
      if (row.kind !== "track" || !inside(p, layout().boxes.get(soundBoxId(row.trackId!))!, 4)) continue;
      return takesSound(props.session, row.trackId!) ? { kind: "track", trackId: row.trackId! } : null;
    }
    return p.y >= newTrackY() && p.x <= newTrackRight() ? { kind: "new" } : null;
  }
  /** The top of the space below the track rows, and how far right it goes. */
  const newTrackY = () => graph().rows.filter((r) => r.kind === "track").length * ROW_PITCH;
  const newTrackRight = () => {
    const faders = graph().rows.filter((r) => r.kind === "track").map((r) => layout().rows.get(r.id)!);
    return faders.length ? Math.max(...faders.map((r) => r.x + r.width)) : 400;
  };
  const inside = (p: Point, r: Rect, pad = 0) => p.x >= r.x - pad && p.x <= r.x + r.width + pad && p.y >= r.y - pad && p.y <= r.y + r.height + pad;
  function routeTargetAt(p: Point): string | null {
    for (const bus of props.session.buses ?? []) if (inside(p, layout().boxes.get(busBoxId(bus.id))!, 6)) return busBoxId(bus.id);
    return inside(p, layout().masterOutline, 6) ? MASTER_ROW_ID : null;
  }
  function duckTargetAt(trigger: number, p: Point): number | null {
    for (const t of tracks()) {
      if (t.is_group || t.id === trigger || !canDuck(trigger, t.id)) continue;
      if (inside(p, layout().boxes.get(faderBoxId(t.id))!, 4)) return t.id;
    }
    return null;
  }
  const canDuck = (trigger: number, target: number) => {
    const a = trackById(trigger), b = trackById(target);
    return !!a && !!b && a.id !== b.id && !b.is_group && !alreadyDucks(a, b, props.session.ducks ?? []);
  };

  /** Whether a box takes the drop in progress. Undefined when no drag runs. */
  function dropState(id: string): "valid" | "invalid" | undefined {
    const d = drag();
    if (!d) return undefined;
    const box = graph().boxes.get(id)!;
    if (d.kind === "route") return box.kind === "bus" || box.rowId === MASTER_ROW_ID ? "valid" : "invalid";
    if (d.kind === "duck") return box.kind === "fader" && canDuck(d.trackId, box.trackId) ? "valid" : box.kind === "fader" && box.trackId === d.trackId ? undefined : "invalid";
    if (d.kind === "sound") return box.kind !== "sound" ? undefined : takesSound(props.session, box.trackId) ? "valid" : "invalid";
    return box.kind === "sound" && !editableTrackSound(props.session, box.trackId) ? "invalid" : undefined;
  }

  // ── Gestures on boxes ─────────────────────────────────────────────────
  let suppressClick = false;
  function startEffectDrag(event: PointerEvent, box: Extract<PatchBox, { kind: "effect" }>) {
    if (event.button !== 0) return;
    event.stopPropagation();
    const start = { x: event.clientX, y: event.clientY };
    const rect = layout().boxes.get(box.id)!;
    const grab = toWorld(event.clientX, event.clientY);
    const offset = { x: grab.x - rect.x, y: grab.y - rect.y };
    const from = { owner: box.owner, index: box.index };
    let moved = false;
    // eslint-disable-next-line solid/reactivity -- runs on a later pointer event, outside any tracking scope; it must read the live session then
    track(event, (move) => {
      moved ||= Math.hypot(move.clientX - start.x, move.clientY - start.y) > DRAG_THRESHOLD;
      if (!moved) return;
      const at = toWorld(move.clientX, move.clientY);
      const slot = slotAt(at);
      const refusal = slot && moveRefusal(props.session, from, slot);
      setDrag({ kind: "effect", from, boxId: box.id, at, offset, copy: move.altKey, target: refusal ? null : slot, refusal });
    },
    // eslint-disable-next-line solid/reactivity -- runs on a later pointer event, outside any tracking scope; it must read the live session then
    (end) => {
      const d = drag();
      setDrag(null);
      if (!moved) return;
      suppressClick = true;
      if (!end || d?.kind !== "effect" || !d.target) return;
      const copy = end.altKey || d.copy;
      if (!copy && moveChangesNothing(d.from, d.target)) return;
      const target = d.target;
      props.onEdit((s) => moveEffect(s, from, target, copy));
      setSelected(null);
    });
  }

  function startPortDrag(event: PointerEvent, kind: "route" | "duck", trackId: number) {
    if (event.button !== 0) return;
    event.preventDefault();
    event.stopPropagation();
    const start = { x: event.clientX, y: event.clientY };
    let moved = false;
    // eslint-disable-next-line solid/reactivity -- runs on a later pointer event, outside any tracking scope; it must read the live session then
    track(event, (move) => {
      moved ||= Math.hypot(move.clientX - start.x, move.clientY - start.y) > DRAG_THRESHOLD;
      if (!moved) return;
      const at = toWorld(move.clientX, move.clientY);
      setDrag(kind === "route" ? { kind, trackId, at, target: routeTargetAt(at) } : { kind, trackId, at, target: duckTargetAt(trackId, at) });
    },
    // eslint-disable-next-line solid/reactivity -- runs on a later pointer event, outside any tracking scope; it must read the live session then
    (end) => {
      const d = drag();
      setDrag(null);
      if (!moved) return;
      suppressClick = true;
      if (!end || !d) return;
      if (d.kind === "route" && d.target) {
        const target = d.target;
        if (target === MASTER_ROW_ID) props.onEdit((s) => routeTrackToMaster(s, trackId));
        else {
          const busId = graph().boxes.get(target)!;
          if (busId.kind === "bus") props.onEdit((s) => routeTrackToBus(s, trackId, busId.busId));
        }
      } else if (d.kind === "duck" && d.target != null) {
        const target = d.target;
        props.onEdit((s) => addTrackDuck(s, trackId, target));
      }
    });
  }

  /** The output port's click: the same choices as a drag, in a menu. */
  function routeMenu(event: MouseEvent, trackId: number) {
    if (suppressClick) { suppressClick = false; return; }
    const t = trackById(trackId);
    if (!t) return;
    const buses = props.session.buses ?? [];
    // The menu stays open a moment. Its rows act on the handler it opened with.
    const edit = props.onEdit;
    const rect = (event.currentTarget as HTMLElement).getBoundingClientRect();
    openContextMenuAt(rect.right + 4, rect.top, [
      menuItem(`${t.name} plays through…`, () => {}, { disabled: true }),
      menuSeparator,
      ...buses.map((bus) => menuItem(bus.name, () => edit((s) => routeTrackToBus(s, trackId, bus.id)),
        (bus.inputs ?? []).includes(trackId) ? { disabled: true, hint: "Already" } : undefined)),
      menuItem("Master", () => edit((s) => routeTrackToMaster(s, trackId)),
        buses.some((bus) => (bus.inputs ?? []).includes(trackId)) ? undefined : { disabled: true, hint: "Already" }),
      menuSeparator,
      menuItem("New bus", () => edit((s) => {
        const next = addBus(s);
        const buses = next.buses ?? [];
        const added = buses[buses.length - 1];
        return added ? routeTrackToBus(next, trackId, added.id) : next;
      })),
    ]);
  }
  function duckMenu(event: MouseEvent, trackId: number) {
    if (suppressClick) { suppressClick = false; return; }
    const t = trackById(trackId);
    if (!t) return;
    const rect = (event.currentTarget as HTMLElement).getBoundingClientRect();
    const others = tracks().filter((o) => !o.is_group && o.id !== trackId);
    const edit = props.onEdit;
    openContextMenuAt(rect.left, rect.bottom + 4, [
      menuItem(`While ${t.name} plays, lower…`, () => {}, { disabled: true }),
      menuSeparator,
      ...(others.length === 0 ? [menuItem("No other tracks", () => {}, { disabled: true })] : others.map((o) => canDuck(trackId, o.id)
        ? menuItem(o.name, () => edit((s) => addTrackDuck(s, trackId, o.id)))
        : menuItem(o.name, () => {}, { disabled: true, hint: "Already" }))),
    ]);
  }

  // ── Drops from the Sounds browser ─────────────────────────────────────
  const carriesEffects = (event: DragEvent) => {
    const types = [...(event.dataTransfer?.types ?? [])];
    return types.includes(EFFECT_MIME) || types.includes(EFFECT_CHAIN_MIME);
  };
  const carriesSound = (event: DragEvent) => [...(event.dataTransfer?.types ?? [])].includes(INSTRUMENT_MIME);
  function browserDragOver(event: DragEvent) {
    if (carriesSound(event)) {
      event.preventDefault();
      const target = soundTargetAt(toWorld(event.clientX, event.clientY));
      if (event.dataTransfer) event.dataTransfer.dropEffect = target ? "copy" : "none";
      setDrag({ kind: "sound", target });
      return;
    }
    if (!carriesEffects(event)) return;
    event.preventDefault();
    const slot = slotAt(toWorld(event.clientX, event.clientY));
    // A drag shows its kind but not its content, so a chain's settings are
    // checked on the drop. A sound's place refuses only when the track plays
    // several sounds.
    const refusal = slot && insertRefusal(props.session, slot, []);
    const target = refusal ? null : slot;
    if (event.dataTransfer) event.dataTransfer.dropEffect = target ? "copy" : "none";
    setDrag({ kind: "browser", target, refusal });
  }
  function browserDrop(event: DragEvent) {
    const d = drag();
    setDrag(null);
    if (carriesSound(event)) {
      event.preventDefault();
      const target = d?.kind === "sound" ? d.target : soundTargetAt(toWorld(event.clientX, event.clientY));
      const expression = event.dataTransfer?.getData(INSTRUMENT_MIME);
      if (!target || !expression) return;
      const sound = { expression, name: event.dataTransfer?.getData(PRESET_NAME_MIME) || undefined };
      props.onEdit((s) => (target.kind === "track" ? replaceTrackSound(s, target.trackId, sound) : addTrackWithSound(s, sound)));
      return;
    }
    if (!carriesEffects(event)) return;
    event.preventDefault();
    const target = d?.kind === "browser" ? d.target : slotAt(toWorld(event.clientX, event.clientY));
    if (!target) return;
    const effects = droppedEffects(props.session, target.owner, event.dataTransfer);
    if (!effects) return;
    if (insertRefusal(props.session, target, effects)) return;
    props.onEdit((s) => insertEffects(s, target, effects));
  }

  /** The sound box's menu: replace the sound, open it in the sound editor,
   *  or give the track a private copy of a shared sound. */
  function soundMenu(x: number, y: number, trackId: number) {
    const t = trackById(trackId);
    if (!t) return;
    const uses = otherUses(trackId);
    const edit = props.onEdit;
    const openSound = props.onOpenSound;
    openContextMenuAt(x, y, [
      menuItem("Change…", () => setPopover({ kind: "sound-picker", trackId }),
        takesSound(props.session, trackId) ? undefined : { disabled: true, hint: t.locked ? "Locked" : "Audio" }),
      menuItem("Open in the Track panel", () => openSound(trackId)),
      menuSeparator,
      menuItem("Make a private copy", () => edit((s) => makeTrackSoundPrivate(s, trackId)),
        uses > 0 ? { hint: `${uses} more` } : { disabled: true, hint: "Not shared" }),
    ]);
  }
  /** The track whose sound box a browser drag is over. */
  const soundDropTarget = () => { const d = drag(); return d?.kind === "sound" && d.target?.kind === "track" ? d.target.trackId : null; };

  /** The bus box's menu: rename, open its effects, or remove it. */
  function busMenu(x: number, y: number, busId: number, rename: () => void) {
    setSelected(busBoxId(busId));
    const openBusEffects = props.onOpenBusEffects;
    const removeBus = props.onRemoveBus;
    openContextMenuAt(x, y, [
      menuItem("Rename…", rename),
      menuItem("Open effects", () => openBusEffects?.(busId), openBusEffects ? undefined : { disabled: true }),
      menuSeparator,
      menuItem("Remove bus", () => removeBus?.(busId), { danger: true, disabled: !removeBus, hint: "Delete" }),
    ]);
  }

  // ── Popovers ──────────────────────────────────────────────────────────
  function openEffect(event: MouseEvent, box: Extract<PatchBox, { kind: "effect" }>) {
    if (suppressClick) { suppressClick = false; return; }
    setSelected(box.id);
    setPopover({ kind: "effect", owner: box.owner, index: box.index, at: anchorOf(event.currentTarget as Element) });
  }

  // ── Keys ──────────────────────────────────────────────────────────────
  // eslint-disable-next-line solid/reactivity -- the Escape press calls this later, outside any tracking scope, and reads props.onClose then
  closeOnEscape(() => props.onClose());
  function onKeyDown(event: KeyboardEvent) {
    const target = event.target as HTMLElement;
    if (target.closest("input, textarea, [contenteditable=true]")) return;
    if (event.key !== "Delete" && event.key !== "Backspace") return;
    const id = selected();
    const box = id ? graph().boxes.get(id) : undefined;
    if (box?.kind === "bus" && props.onRemoveBus) {
      event.preventDefault();
      event.stopPropagation();
      setSelected(null);
      props.onRemoveBus(box.busId);
      return;
    }
    if (box?.kind !== "effect") return;
    event.preventDefault();
    event.stopPropagation();
    const { owner, index } = box;
    setSelected(null);
    setPopover(null);
    props.onEdit((s) => removeEffect(s, owner, index));
  }

  // ── Cables ────────────────────────────────────────────────────────────
  const pointsOf = (c: PatchCable) => layout().cables.get(c.id) ?? [];
  const cableColor = (c: PatchCable) => {
    if (c.kind === "duck") return "var(--color-warning)";
    if (c.kind === "send") return "var(--color-bus)";
    return colorOfRow(graph().boxes.get(c.from)!.rowId);
  };
  const cableIds = createMemo(() => graph().cables.map((c) => c.id));
  const cableById = (id: string) => graph().cables.find((c) => c.id === id);
  const boxIds = createMemo(() => [...graph().boxes.keys()]);

  const transform = () => `translate(${view().x}px, ${view().y}px) scale(${view().zoom})`;
  const masterLabel = () => props.session.master_muted ? "muted" : formatGainDb(props.session.master_volume ?? 1);

  return (
    <div
      ref={root}
      tabIndex={-1}
      class="absolute inset-0 z-40 flex flex-col bg-(--color-bg) outline-none"
      role="dialog"
      aria-label="Patch canvas"
      onKeyDown={onKeyDown}
    >
      <header class="flex h-9 shrink-0 items-center gap-2 border-b border-(--color-border-strong) bg-(--color-surface) px-3">
        <UiIcon name="patch" size={15} class="text-(--color-text-muted)" />
        <h2 class="text-sm font-semibold">Patch</h2>
        <span class="min-w-0 truncate text-[11px] text-(--color-text-muted)" title="Signal flows left to right. Drag effects to move them, drag a fader's ports to route or duck, drop a sound on a sound box to swap it.">
          Signal flows left to right. Drag effects to move them, drag a fader's ports to route or duck, drop a sound on a sound box to swap it.
        </span>
        <Show when={graph().problems.length > 0}>
          <span class="text-[11px] text-(--color-warning)" title={graph().problems.join("\n")}>
            {graph().problems.length} {graph().problems.length === 1 ? "reference" : "references"} the engine cannot follow
          </span>
        </Show>
        <span class="ml-auto" />
        <button class="chip-button hover:chip-button-hover shrink-0 whitespace-nowrap text-[11px]" onClick={() => props.onEdit(addBus)} title="Add an empty bus">+ Bus</button>
        <button class="icon-button !h-7 !w-7" aria-label="Zoom out" title="Zoom out" onClick={() => zoomAt(viewport.getBoundingClientRect().left + viewport.clientWidth / 2, viewport.getBoundingClientRect().top + viewport.clientHeight / 2, view().zoom / 1.25)}><UiIcon name="zoomOut" size={15} /></button>
        <span class="w-10 text-center font-mono text-[11px] tabular text-(--color-text-muted)" aria-label="Zoom">{Math.round(view().zoom * 100)}%</span>
        <button class="icon-button !h-7 !w-7" aria-label="Zoom in" title="Zoom in" onClick={() => zoomAt(viewport.getBoundingClientRect().left + viewport.clientWidth / 2, viewport.getBoundingClientRect().top + viewport.clientHeight / 2, view().zoom * 1.25)}><UiIcon name="zoomIn" size={15} /></button>
        <button class="icon-button !h-7 !w-7" aria-label="Fit to the window" title="Fit to the window" onClick={fit}><UiIcon name="fit" size={15} /></button>
        <button class="chip-button hover:chip-button-hover" onClick={() => props.onClose()} title="Close (Esc)">Close</button>
      </header>

      <div
        ref={viewport}
        class="relative min-h-0 flex-1 overflow-hidden"
        style={{
          "background-image": "radial-gradient(var(--color-canvas-dot) 1px, transparent 1px)",
          "background-size": `${24 * view().zoom}px ${24 * view().zoom}px`,
          "background-position": `${view().x}px ${view().y}px`,
          cursor: drag()?.kind === "route" || drag()?.kind === "duck" ? "crosshair" : undefined,
        }}
        onPointerDown={startPan}
        onDragOver={browserDragOver}
        onDragLeave={(event) => { if (!event.relatedTarget || !viewport.contains(event.relatedTarget as Node)) setDrag((d) => (d?.kind === "browser" || d?.kind === "sound" ? null : d)); }}
        onDrop={browserDrop}
      >
        <div class="absolute left-0 top-0 origin-top-left" style={{ transform: transform(), "--patch-zoom": String(view().zoom) }} data-patch-background data-patch-world data-compact={view().zoom < COMPACT_BELOW ? "" : undefined}>
          {/* The outlines that hold a sound with its own effects, and the master. */}
          <For each={[...layout().soundOutlines.entries()]}>
            {([rowId, r]) => {
              const trackId = () => graph().rows.find((row) => row.id === rowId)?.trackId ?? -1;
              const editable = () => !!editableTrackSound(props.session, trackId());
              const targeted = () => { const d = drag(); return (d?.kind === "effect" || d?.kind === "browser") && d.target?.owner.kind === "sound" && d.target.owner.trackId === trackId(); };
              return (
                <div class="absolute rounded-xl border pointer-events-none"
                  classList={{ "opacity-40": !!drag() && drag()!.kind !== "duck" && drag()!.kind !== "route" && drag()!.kind !== "sound" && !editable(),
                    "ring-2 ring-(--color-accent-bright)": targeted() }}
                  style={{ left: `${r.x}px`, top: `${r.y}px`, width: `${r.width}px`, height: `${r.height}px`,
                    "border-color": `color-mix(in srgb, ${colorOfRow(rowId)} 45%, transparent)`,
                    background: `color-mix(in srgb, ${colorOfRow(rowId)} 7%, transparent)` }} />
              );
            }}
          </For>
          {/* A shared sound says how many other phrases play it. An edit of
              the sound changes them too. */}
          <For each={graph().rows.filter((r) => r.kind === "track" && otherUses(r.trackId!) > 0)}>
            {(row) => {
              const outline = () => layout().soundOutlines.get(row.id)!;
              const uses = () => otherUses(row.trackId!);
              return (
                <span class="absolute -translate-x-full whitespace-nowrap rounded-full border border-(--color-warning)/50 bg-(--color-bg) px-1.5 text-[10px] leading-4 text-(--color-warning)"
                  data-shared-sound={row.trackId}
                  title={`This sound also plays in ${uses()} other ${uses() === 1 ? "phrase" : "phrases"}. A change here changes it there too. To change it here only, choose "Make a private copy" in the sound's menu.`}
                  style={{ left: `${outline().x + outline().width - 6}px`, top: `${outline().y - 8}px` }}>
                  Shared · {uses()} more
                </span>
              );
            }}
          </For>
          <div class="absolute rounded-xl border pointer-events-none transition-shadow"
            classList={{ "ring-2 ring-(--color-accent-bright)": drag()?.kind === "route" && (drag() as { target: string | null }).target === MASTER_ROW_ID }}
            style={{ left: `${layout().masterOutline.x}px`, top: `${layout().masterOutline.y}px`, width: `${layout().masterOutline.width}px`, height: `${layout().masterOutline.height}px`,
              "border-color": "color-mix(in srgb, var(--color-accent) 40%, transparent)", background: "color-mix(in srgb, var(--color-accent) 6%, transparent)" }}>
            <span class="absolute -top-4 left-2 text-[10px] uppercase tracking-wider text-(--color-accent-bright)">Master</span>
          </div>
          {/* Row labels for folder members. */}
          <For each={graph().rows.filter((r) => r.groupName)}>
            {(row) => (
              <span class="absolute -translate-y-full whitespace-nowrap text-[10px] leading-none text-(--color-text-muted) pointer-events-none" title={`In the folder ${row.groupName}. The folder's mute, solo and volume apply too.`}
                style={{ left: `${layout().soundOutlines.get(row.id)!.x + 4}px`, top: `${layout().soundOutlines.get(row.id)!.y - 2}px` }}>
                <UiIcon name="folder" size={9} class="inline align-[-1px]" /> {row.groupName}
              </span>
            )}
          </For>

          <svg class="absolute left-0 top-0 overflow-visible" width={layout().width} height={layout().height} style={{ "pointer-events": "none" }} aria-hidden="true">
            <defs>
              <marker id="patch-duck-arrow" viewBox="0 0 8 8" refX="7" refY="4" markerWidth="7" markerHeight="7" orient="auto-start-reverse">
                <path d="M0,0 L8,4 L0,8 Z" fill="var(--color-warning)" />
              </marker>
            </defs>
            <For each={cableIds()}>
              {(id) => {
                const c = () => cableById(id);
                return (
                  <Show when={c()}>
                    {(cable) => {
                      const d = () => cablePath(pointsOf(cable()));
                      const dimmed = () => {
                        const g = drag();
                        if (!g) return false;
                        if (g.kind === "route") return cable().kind !== "route" || (cable() as { trackId?: number }).trackId !== g.trackId;
                        if (g.kind === "duck") return cable().kind !== "duck";
                        return false;
                      };
                      return (
                        <g data-cable={id} data-cable-kind={cable().kind} opacity={dimmed() ? 0.25 : cable().audible ? 1 : 0.35}>
                          <path d={d()} fill="none" stroke={cableColor(cable())}
                            stroke-width={cable().kind === "send" ? 1.4 : cable().kind === "duck" ? 1.6 : hoverCable() === id ? 3 : 2.2}
                            stroke-dasharray={cable().kind === "duck" ? "5 4" : cable().kind === "send" ? "1 0" : undefined}
                            stroke-linecap="round" marker-end={cable().kind === "duck" ? "url(#patch-duck-arrow)" : undefined} />
                          <path d={d()} fill="none" stroke="transparent" stroke-width="14" style={{ "pointer-events": "stroke" }}
                            onPointerEnter={() => setHoverCable(id)} onPointerLeave={() => setHoverCable((h) => (h === id ? null : h))} />
                        </g>
                      );
                    }}
                  </Show>
                );
              }}
            </For>
            {/* The cable a port drag pulls out. */}
            <Show when={(() => { const d = drag(); return d && (d.kind === "route" || d.kind === "duck") ? d : null; })()}>
              {(d) => {
                const from = () => layout().boxes.get(faderBoxId(d().trackId))!;
                const path = () => {
                  const f = from();
                  const start = d().kind === "route" ? { x: f.x + f.width, y: f.y + f.height / 2 } : { x: f.x + f.width * SIDECHAIN_PORT_X, y: f.y + f.height };
                  const end = d().at;
                  return d().kind === "route"
                    ? `M${start.x},${start.y} C${start.x + 60},${start.y} ${end.x - 60},${end.y} ${end.x},${end.y}`
                    : `M${start.x},${start.y} C${start.x},${start.y + 50} ${end.x + 50},${end.y} ${end.x},${end.y}`;
                };
                return <path d={path()} fill="none" stroke={d().kind === "duck" ? "var(--color-warning)" : colorOfRow(`track:${d().trackId}`)} stroke-width="2" stroke-dasharray={d().kind === "duck" ? "5 4" : undefined} />;
              }}
            </Show>
          </svg>

          <For each={boxIds()}>
            {(id) => (
              <Show when={graph().boxes.get(id)}>
                {(box) => {
                  const rect = () => layout().boxes.get(id)!;
                  const color = () => colorOfRow(box().rowId);
                  const state = () => dropState(id);
                  const isDragged = () => { const d = drag(); return d?.kind === "effect" && d.boxId === id && !d.copy; };
                  return (
                    <div
                      class="absolute transition-opacity"
                      classList={{ "opacity-30": state() === "invalid" || isDragged() }}
                      style={{ left: `${rect().x}px`, top: `${rect().y}px`, width: `${rect().width}px`, height: `${rect().height}px` }}
                      data-box={id}
                      data-drop={state()}
                    >
                      <Switch>
                        <Match when={box().kind === "sound" && (box() as Extract<PatchBox, { kind: "sound" }>)}>
                          {(sound) => (
                            <div class="relative h-full w-full" data-patch-sound={sound().trackId}
                              onContextMenu={(event) => { event.preventDefault(); soundMenu(event.clientX, event.clientY, sound().trackId); }}>
                            <button
                              class="flex h-full w-full flex-col items-start justify-center gap-0.5 rounded-lg border bg-(--color-surface) px-2.5 pr-6 text-left transition-[background-color,box-shadow] hover:bg-(--color-panel)"
                              style={{ "border-color": state() === "valid" ? "var(--color-accent-bright)" : color(),
                                "box-shadow": soundDropTarget() === sound().trackId
                                  ? `inset 3px 0 0 ${color()}, 0 0 0 2px var(--color-accent-bright), 0 0 16px color-mix(in srgb, var(--color-accent-bright) 55%, transparent)`
                                  : `inset 3px 0 0 ${color()}` }}
                              aria-label={`${trackById(sound().trackId)?.name ?? ""} sound: ${sound().sounds.map((s) => s.name).join(", ")}. Open the sound editor.`}
                              title={state() === "valid" ? "Drop to use this sound on the track" : "Open the sound editor. Drop a sound from the browser here to swap it."}
                              onClick={() => props.onOpenSound(sound().trackId)}
                            >
                              <span class="flex items-center gap-1 text-[10px] uppercase tracking-wider text-(--color-text-muted)"><UiIcon name="sound" size={11} /> Sound</span>
                              <span class="w-full truncate text-xs font-semibold text-(--color-text)">
                                {single(sound().sounds)?.name ?? `${sound().sounds.length} sounds`}
                              </span>
                              <Show when={soundStages(single(sound().sounds)?.expression)}>
                                {(stages) => (
                                  <span class="patch-detail w-full truncate text-[10px] text-(--color-text-dim)" title={stages()}>{stages()}</span>
                                )}
                              </Show>
                              <Show when={sound().sounds.length > 1}>
                                <span class="w-full truncate text-[10px] text-(--color-text-dim)" title={`${sound().sounds.map((s) => s.name).join(", ")}. Each phrase plays its own sound, with its own effects.`}>
                                  {sound().sounds.map((s) => s.name).join(", ")}
                                </span>
                              </Show>
                            </button>
                            <button class="absolute right-1 top-1 grid h-5 w-5 place-items-center rounded text-(--color-text-muted) hover:bg-(--color-hover) hover:text-(--color-text)"
                              aria-label={`${trackById(sound().trackId)?.name ?? ""} sound options`}
                              title="Change the sound, or make a private copy"
                              onPointerDown={(event) => event.stopPropagation()}
                              onClick={(event) => { const r = event.currentTarget.getBoundingClientRect(); soundMenu(r.left, r.bottom + 4, sound().trackId); }}>
                              <UiIcon name="more" size={13} />
                            </button>
                            </div>
                          )}
                        </Match>
                        <Match when={box().kind === "effect" && (box() as Extract<PatchBox, { kind: "effect" }>)}>
                          {(fx) => {
                            const bypassed = () => fx().bypass != null;
                            const ofSound = () => fx().owner.kind === "sound";
                            return (
                              <div role="group" aria-label={boxName(id)}
                                class="relative h-full w-full rounded-md border bg-(--color-surface)"
                                classList={{ "ring-2 ring-(--color-accent-bright)": selected() === id, "border-dashed": bypassed() || ofSound() }}
                                style={{ "border-color": bypassed() ? "var(--color-border-strong)" : color() }}>
                                {/* A switched-off effect lets the signal pass straight through. */}
                                <Show when={bypassed()}>
                                  <div class="pointer-events-none absolute left-0 right-0 top-1/2 h-0.5 -translate-y-1/2" style={{ background: color(), opacity: 0.8 }} />
                                </Show>
                                <button
                                  class="relative flex h-full w-full cursor-grab flex-col items-start justify-center rounded-md px-2 pr-6 text-left hover:bg-(--color-hover) active:cursor-grabbing"
                                  classList={{ "opacity-45": bypassed() }}
                                  aria-label={`${boxName(id)}${fx().bypass === "off" ? ", switched off" : fx().bypass === "chain" ? ", bypassed with its chain" : ""}. Open its settings.`}
                                  title={ofSound()
                                    ? `${effectLabel(fx().effect.kind)}, part of the sound. It plays once on the sum of the notes and travels with the sound. Click for its settings, drag to move it.`
                                    : `${effectLabel(fx().effect.kind)}. Click for its settings, drag to move it, Alt-drag to copy it.`}
                                  onPointerDown={(event) => startEffectDrag(event, fx())}
                                  onClick={(event) => openEffect(event, fx())}
                                >
                                  <span class="w-full truncate text-[11px] font-medium text-(--color-text)" classList={{ "line-through": bypassed() }}>{effectShortLabel(fx().effect.kind)}</span>
                                  <For each={effectSummaryParts(fx().effect)}>{(part) => <span class="patch-detail w-full truncate font-mono text-[10px] leading-tight text-(--color-text-dim)">{part}</span>}</For>
                                </button>
                                <Show when={!ofSound()}>
                                <button
                                  class="absolute right-1.5 top-1.5 h-3 w-3 rounded-full border"
                                  style={{ background: fx().effect.enabled !== false ? "var(--color-play)" : "transparent", "border-color": fx().effect.enabled !== false ? "var(--color-play)" : "var(--color-text-muted)" }}
                                  aria-label={`Turn ${effectLabel(fx().effect.kind)} on ${ownerName(fx().owner)} on`}
                                  aria-pressed={fx().effect.enabled !== false}
                                  title={fx().bypass === "chain" ? "The whole chain is bypassed" : fx().effect.enabled !== false ? "Switch off" : "Switch on"}
                                  onPointerDown={(event) => event.stopPropagation()}
                                  onClick={() => { const { owner, index, effect } = fx(); props.onEdit((s) => setEffectEnabled(s, owner, index, effect.enabled === false)); }}
                                />
                                </Show>
                              </div>
                            );
                          }}
                        </Match>
                        <Match when={box().kind === "fader" && (box() as Extract<PatchBox, { kind: "fader" }>)}>
                          {(fader) => <FaderBox
                            track={trackById(fader().trackId)!}
                            color={color()}
                            level={props.trackLevel?.(fader().trackId) ?? 0}
                            dropState={state()}
                            props={props}
                            onRoutePointerDown={(event) => startPortDrag(event, "route", fader().trackId)}
                            onRouteClick={(event) => routeMenu(event, fader().trackId)}
                            onDuckPointerDown={(event) => startPortDrag(event, "duck", fader().trackId)}
                            onDuckClick={(event) => duckMenu(event, fader().trackId)}
                          />}
                        </Match>
                        <Match when={box().kind === "bus" && (box() as Extract<PatchBox, { kind: "bus" }>)}>
                          {(bus) => {
                            const [renameRequest, setRenameRequest] = createSignal(0);
                            return (
                            <div role="group" aria-label={`Bus ${bus().name}`} tabIndex={0}
                              class="flex h-full w-full gap-2 rounded-lg border bg-(--color-bus-tint) py-1.5 pl-2.5 pr-3 transition-shadow outline-none"
                              classList={{ "ring-2 ring-(--color-bus)": (state() === "valid" && (drag() as { target?: unknown })?.target === id) || selected() === id }}
                              title="Click to select. Delete removes the bus. Right-click for more."
                              onClick={(event) => { if (!(event.target as HTMLElement).closest("input")) { setSelected(id); (event.currentTarget as HTMLElement).focus(); } }}
                              onFocus={() => setSelected(id)}
                              onContextMenu={(event) => { event.preventDefault(); busMenu(event.clientX, event.clientY, bus().busId, () => setRenameRequest((n) => n + 1)); }}
                              style={{ "border-color": "var(--color-bus)", "box-shadow": state() === "valid" ? "0 0 0 1px var(--color-bus), 0 0 12px color-mix(in srgb, var(--color-bus) 50%, transparent)" : undefined }}>
                              <div class="flex min-w-0 flex-1 flex-col justify-center gap-1">
                              <div class="patch-detail flex items-center gap-1 text-[10px] uppercase tracking-wider text-(--color-bus)">bus</div>
                              <InlineEdit value={bus().name} class="text-xs font-semibold" fullWidth editRequest={renameRequest()}
                                onCommit={(name) => { const busId = bus().busId; props.onEdit((s) => renameBus(s, busId, name)); }} />
                              <label class="flex items-center gap-1 font-mono text-[10px] text-(--color-text-dim)" title="The bus level in the master mix">
                                <DecimalInput step="0.5"
                                  class="w-12 rounded border border-(--color-border) bg-(--color-panel) px-1 text-right tabular text-(--color-text)"
                                  aria-label={`${bus().name} level in dB`}
                                  value={bus().levelDb}
                                  onPointerDown={(event) => event.stopPropagation()}
                                  onChange={(event) => {
                                    const value = parseDecimal(event.currentTarget.value);
                                    const name = bus().name;
                                    if (Number.isFinite(value)) props.onEdit((s) => ({ ...s, master_mix: withBusLevel(s.master_mix ?? [], name, value) }));
                                  }} />
                                <span>dB</span>
                                <Show when={!bus().fed}><span class="ml-auto text-(--color-text-muted)" title="Nothing feeds this bus, so the engine leaves it out of the mix.">silent</span></Show>
                              </label>
                              </div>
                              <MeterBarV level={props.busLevel?.(bus().busId) ?? 0} label={`${bus().name} playback level`} />
                            </div>
                            );
                          }}
                        </Match>
                        <Match when={box().kind === "mix"}>
                          <div class="flex h-full w-full items-center justify-center rounded-full border text-[10px] uppercase tracking-wider text-(--color-accent-bright)"
                            style={{ "border-color": "var(--color-accent)", "box-shadow": state() === "valid" ? "0 0 12px color-mix(in srgb, var(--color-accent) 60%, transparent)" : undefined }}
                            title="Every track and bus that reaches the master is summed here">
                            Mix
                          </div>
                        </Match>
                        <Match when={box().kind === "output"}>
                          <div role="group" aria-label="Master output" class="flex h-full w-full flex-col justify-center gap-1 rounded-lg border bg-(--color-surface) px-2.5" style={{ "border-color": "var(--color-accent)" }}>
                            <div class="flex items-center gap-1.5">
                              <span class="text-[10px] uppercase tracking-wider text-(--color-accent-bright)">Out</span>
                              <span class="ml-auto font-mono text-[10px] tabular" classList={{ "text-(--color-danger)": !!props.session.master_muted, "text-(--color-text-dim)": !props.session.master_muted }}>{masterLabel()}</span>
                              <button class="toggle h-4 rounded border border-(--color-border) px-1 font-mono text-[10px] leading-none" aria-label="Mute master" aria-pressed={!!props.session.master_muted}
                                onClick={() => props.onToggleMasterMute()}>M</button>
                            </div>
                            <input type="range" min="0" max={VOL_MAX} step="0.01" value={props.session.master_volume ?? 1} aria-label="Master volume"
                              aria-valuetext={formatGainDb(props.session.master_volume ?? 1)}
                              class="h-1 w-full accent-(--color-accent)"
                              classList={{ "opacity-40": (props.session.master_automation?.volume?.length ?? 0) >= 2 }}
                              onPointerDown={(event) => { event.stopPropagation(); holdGesture(props); }}
                              onInput={(event) => props.onChangeMasterVolume(Number(event.currentTarget.value))}
                              onDblClick={() => props.onChangeMasterVolume(1)} />
                          </div>
                        </Match>
                      </Switch>
                    </div>
                  );
                }}
              </Show>
            )}
          </For>

          {/* Cable controls: "+" on cables that take an effect, and the
              level of each send and duck. */}
          <For each={cableIds()}>
            {(id) => (
              <Show when={cableById(id)}>
                {(cable) => {
                  const mid = () => layout().cableLabels.get(cable().id) ?? { x: 0, y: 0 };
                  const c = cable();
                  if (c.kind === "send") {
                    const t = () => trackById(c.trackId);
                    const busName = () => props.session.tracks.find((x) => x.id === c.trackId)?.sends?.[c.sendIndex]?.bus ?? "";
                    return (
                      <button class="absolute -translate-x-1/2 -translate-y-1/2 whitespace-nowrap rounded-full border border-(--color-bus) bg-(--color-bg) px-1.5 py-px font-mono text-[10px] text-(--color-bus) hover:bg-(--color-bus-tint)"
                        style={{ left: `${mid().x}px`, top: `${mid().y}px` }}
                        aria-label={`Send from ${t()?.name ?? ""} to ${busName()}, ${formatDb((cable() as typeof c).levelDb)}. Change or remove it.`}
                        title={`${t()?.name ?? ""} keeps its own path and sends a copy to ${busName()}.`}
                        onPointerDown={(event) => event.stopPropagation()}
                        onClick={(event) => setPopover({ kind: "send", trackId: c.trackId, sendIndex: c.sendIndex, at: anchorOf(event.currentTarget) })}>
                        send {formatDb((cable() as typeof c).levelDb)}
                      </button>
                    );
                  }
                  if (c.kind === "duck") {
                    const duck = () => props.session.ducks?.[c.duckIndex];
                    return (
                      <button class="absolute -translate-x-1/2 -translate-y-1/2 flex items-center gap-0.5 whitespace-nowrap rounded-full border border-(--color-warning)/60 bg-(--color-bg) px-1.5 py-px font-mono text-[10px] text-(--color-warning) hover:bg-(--color-hover)"
                        style={{ left: `${mid().x}px`, top: `${mid().y}px` }}
                        aria-label={`Duck: ${boxName(c.from)} lowers ${boxName(c.to)} by ${formatDb((cable() as typeof c).amountDb)}. Change or remove it.`}
                        title={`While ${boxName(c.from)} plays, ${boxName(c.to)} gets ${formatDb((cable() as typeof c).amountDb)} quieter.`}
                        onPointerDown={(event) => event.stopPropagation()}
                        onClick={(event) => { if (duck()) setPopover({ kind: "duck", duckIndex: c.duckIndex, at: anchorOf(event.currentTarget) }); }}>
                        <UiIcon name="duck" size={10} /> {formatDb((cable() as typeof c).amountDb)}
                      </button>
                    );
                  }
                  const insert = c.insert;
                  if (!insert) return null;
                  return (
                    <button
                      class="absolute grid h-5 w-5 -translate-x-1/2 -translate-y-1/2 place-items-center rounded-full border border-(--color-border-strong) bg-(--color-surface) text-(--color-text) opacity-0 transition-opacity hover:opacity-100 focus-visible:opacity-100"
                      classList={{ "opacity-100": hoverCable() === id }}
                      style={{ left: `${mid().x}px`, top: `${mid().y}px` }}
                      aria-label={`Add an effect between ${boxName(c.from)} and ${boxName(c.to)}`}
                      title="Add an effect here"
                      onPointerEnter={() => setHoverCable(id)}
                      onPointerLeave={() => setHoverCable((h) => (h === id ? null : h))}
                      onPointerDown={(event) => event.stopPropagation()}
                      onClick={(event) => setPopover({ kind: "picker", slot: insert, at: anchorOf(event.currentTarget) })}
                    >
                      <UiIcon name="plus" size={11} />
                    </button>
                  );
                }}
              </Show>
            )}
          </For>

          {/* "+" at the end of each sound that can hold effects. */}
          <For each={graph().rows.filter((r) => r.kind === "track" && !!editableTrackSound(props.session, r.trackId!))}>
            {(row) => {
              const outline = () => layout().soundOutlines.get(row.id)!;
              const slot = (): EffectSlot => ({ owner: { kind: "sound", trackId: row.trackId! }, index: row.soundBoxIds.length - 1 });
              return (
                <button
                  class="absolute grid h-4 w-4 -translate-x-1/2 -translate-y-1/2 place-items-center rounded-full border border-(--color-border-strong) bg-(--color-surface) text-(--color-text-muted) hover:text-(--color-text) focus-visible:text-(--color-text)"
                  style={{ left: `${outline().x + outline().width}px`, top: `${outline().y + outline().height - 10}px` }}
                  aria-label={`Add an effect to the end of ${ownerName(slot().owner)}`}
                  title="Add an effect to the sound. It travels with the sound."
                  onPointerDown={(event) => event.stopPropagation()}
                  onClick={(event) => setPopover({ kind: "picker", slot: slot(), at: anchorOf(event.currentTarget) })}
                >
                  <UiIcon name="plus" size={9} />
                </button>
              );
            }}
          </For>

          {/* Where a sound dropped below the rows makes a new track. */}
          <Show when={(() => { const d = drag(); return d?.kind === "sound" ? d : null; })()}>
            {(d) => (
              <div class="pointer-events-none absolute flex items-center gap-2 rounded-xl border border-dashed px-3 text-[11px]"
                data-new-track-target
                classList={{ "border-(--color-accent-bright) text-(--color-accent-bright) bg-(--color-accent)/8": d().target?.kind === "new",
                  "border-(--color-border-strong) text-(--color-text-muted)": d().target?.kind !== "new" }}
                style={{ left: `${OUTLINE_PAD}px`, top: `${newTrackY() + 8}px`, width: `${Math.max(240, newTrackRight() - OUTLINE_PAD)}px`, height: `${ROW_PITCH - 16}px` }}>
                <UiIcon name="plus" size={12} /> Drop here for a new track with this sound
              </div>
            )}
          </Show>

          {/* The drop marker of an effect drag. */}
          <Show when={(() => { const d = drag(); return (d?.kind === "effect" || d?.kind === "browser") && d.target ? d.target : null; })()}>
            {(slot) => {
              const marker = () => slotMarker(slot());
              return (
                <Show when={marker()}>
                  {(m) => <div class="pointer-events-none absolute w-1 rounded-full bg-(--color-accent-bright) shadow-[0_0_8px_var(--color-accent-bright)]"
                    data-drop-marker
                    style={{ left: `${m().x - 2}px`, top: `${m().y + 14}px`, height: `${ROW_PITCH - 28}px` }} />}
                </Show>
              );
            }}
          </Show>
          {/* The rows that take the dragged effect. */}
          <Show when={(() => { const d = drag(); return d?.kind === "effect" || d?.kind === "browser" ? d : null; })()}>
            {(d) => {
              const targetRow = () => {
                const t = d().target;
                // A sound's outline lights up on its own.
                if (!t || t.owner.kind === "sound") return null;
                return rowOf(t.owner);
              };
              return (
                <Show when={targetRow()}>
                  {(rowId) => {
                    const r = () => layout().rows.get(rowId())!;
                    return <div class="pointer-events-none absolute rounded-xl bg-(--color-accent)/8 ring-1 ring-(--color-accent)/40"
                      style={{ left: `${r().x - 6}px`, top: `${r().y + 4}px`, width: `${r().width + 12}px`, height: `${ROW_PITCH - 8}px` }} />;
                  }}
                </Show>
              );
            }}
          </Show>
          {/* Why the place under a dragged effect does not take it. */}
          <Show when={(() => { const d = drag(); return (d?.kind === "effect" || d?.kind === "browser") && d.refusal && "at" in d ? d : null; })()}>
            {(d) => (
              <div role="status" class="pointer-events-none absolute w-max max-w-[260px] rounded-md border border-(--color-warning)/60 bg-(--color-bg) px-2 py-1 text-[11px] leading-snug text-(--color-warning) shadow-xl"
                style={{ left: `${(d() as { at: Point }).at.x + 14}px`, top: `${(d() as { at: Point }).at.y + 40}px` }}>
                {d().refusal}
              </div>
            )}
          </Show>
          {/* The dragged effect follows the pointer. */}
          <Show when={(() => { const d = drag(); return d?.kind === "effect" ? d : null; })()}>
            {(d) => {
              const box = () => graph().boxes.get(d().boxId);
              return (
                <Show when={box()?.kind === "effect" && (box() as Extract<PatchBox, { kind: "effect" }>)}>
                  {(fx) => (
                    <div class="pointer-events-none absolute flex flex-col justify-center rounded-md border bg-(--color-surface) px-2 shadow-2xl"
                      style={{ left: `${d().at.x - d().offset.x}px`, top: `${d().at.y - d().offset.y}px`, width: `${layout().boxes.get(d().boxId)!.width}px`, height: `${layout().boxes.get(d().boxId)!.height}px`, "border-color": colorOfRow(fx().rowId) }}>
                      <span class="truncate text-[11px] font-medium">{d().copy ? "+ " : ""}{effectShortLabel(fx().effect.kind)}</span>
                      <span class="truncate font-mono text-[10px]" classList={{ "text-(--color-text-dim)": !d().refusal, "text-(--color-warning)": !!d().refusal }}
                        data-drag-hint>
                        {d().refusal ? "Cannot go in this sound" : d().target ? (d().copy ? "Copy here" : "Move here") : "Drop on a chain"}
                      </span>
                    </div>
                  )}
                </Show>
              );
            }}
          </Show>
        </div>
      </div>

      <Show when={popover()}>
        {(pop) => (
          <Switch>
            <Match when={pop().kind === "effect" && (pop() as Extract<Popover, { kind: "effect" }>)}>
              {(p) => <EffectPopover owner={p().owner} index={p().index} at={p().at} ownerName={ownerName(p().owner)} props={props}
                otherUses={(() => { const owner = p().owner; return owner.kind === "sound" ? otherUses(owner.trackId) : 0; })()}
                onReplace={() => setPopover({ kind: "picker", slot: { owner: p().owner, index: p().index }, at: p().at, replace: true })}
                onClose={() => setPopover(null)} />}
            </Match>
            <Match when={pop().kind === "picker" && (pop() as Extract<Popover, { kind: "picker" }>)}>
              {(p) => (
                <FloatingPanel at={p().at} width={320} label={p().replace ? "Replace the effect" : "Add an effect"} onClose={() => setPopover(null)}>
                  <EffectPicker class="h-[360px]" title={p().replace ? "Replace with…" : "Add an effect"} onPick={(kind) => {
                    const { slot, replace } = p();
                    setPopover(null);
                    props.onEdit((s) => (replace ? replaceEffect(s, slot.owner, slot.index, kind) : insertEffects(s, slot, [newEffectFor(s, slot.owner, kind)])));
                  }} />
                </FloatingPanel>
              )}
            </Match>
            <Match when={pop().kind === "sound-picker" && (pop() as Extract<Popover, { kind: "sound-picker" }>)}>
              {(p) => (
                <Show when={trackById(p().trackId)}>
                  {(t) => (
                    <SoundPicker title={`The sound of ${t().name}`} chooseLabel="Use sound"
                      current={{ expression: editableTrackSound(props.session, t().id)?.expression ?? t().instrument, name: editableTrackSound(props.session, t().id)?.name ?? t().name }}
                      onAudition={props.onAuditionSound ? (sound) => props.onAuditionSound!(t().id, sound.expression) : undefined}
                      onChoose={(sound) => { const id = t().id; setPopover(null); props.onEdit((s) => replaceTrackSound(s, id, { expression: sound.expression, name: sound.name })); }}
                      onShapeCurrent={(expression) => { const id = t().id; props.onEdit((s) => withTrackSoundExpression(s, id, expression), { live: true }); }}
                      onClose={() => setPopover(null)} />
                  )}
                </Show>
              )}
            </Match>
            <Match when={pop().kind === "send" && (pop() as Extract<Popover, { kind: "send" }>)}>
              {(p) => {
                const send = () => trackById(p().trackId)?.sends?.[p().sendIndex];
                return (
                  <Show when={send()}>
                    <FloatingPanel at={p().at} width={220} label={`Send from ${trackById(p().trackId)?.name ?? ""}`} onClose={() => setPopover(null)}>
                      <div class="flex flex-col gap-2 p-3 text-xs">
                        <p class="text-[11px] leading-snug">
                          <strong>{trackById(p().trackId)?.name}</strong> sends to <strong>{send()!.bus}</strong>.
                        </p>
                        <label class="flex items-center gap-2 font-mono text-(--color-text-dim)">
                          <span class="w-12">Level</span>
                          <DecimalInput step="0.5" class="w-16 rounded border border-(--color-border) bg-(--color-panel) px-1 text-right tabular text-(--color-text)"
                            aria-label={`Send level from ${trackById(p().trackId)?.name ?? ""} to ${send()!.bus}, in dB`}
                            value={send()!.gain_db ?? 0}
                            onChange={(event) => {
                              const value = parseDecimal(event.currentTarget.value);
                              const { trackId, sendIndex } = p();
                              if (Number.isFinite(value)) props.onEdit((s) => setSendLevel(s, trackId, sendIndex, value));
                            }} />
                          <span>dB</span>
                        </label>
                        <Show when={(send()!.gain_db ?? 0) > 0}>
                          <p class="text-[10px] text-(--color-text-muted)">The engine plays a send at 0 dB at most.</p>
                        </Show>
                        <button class="mt-1 flex h-7 items-center justify-center gap-1.5 rounded border border-(--color-border) text-[11px] text-(--color-text-muted) hover:border-(--color-danger-border) hover:text-(--color-danger)"
                          onClick={() => { const { trackId, sendIndex } = p(); setPopover(null); props.onEdit((s) => removeSend(s, trackId, sendIndex)); }}>
                          <UiIcon name="trash" size={12} /> Remove send
                        </button>
                      </div>
                    </FloatingPanel>
                  </Show>
                );
              }}
            </Match>
            <Match when={pop().kind === "duck" && (pop() as Extract<Popover, { kind: "duck" }>)}>
              {(p) => (
                <Show when={props.session.ducks?.[p().duckIndex]}>
                  {(duck) => <DuckPopover duck={duck()} tracks={props.session.tracks} padsOf={padsOf()} anchor={p().at}
                    onChange={(patch) => { const index = p().duckIndex; props.onEdit((s) => ({ ...s, ducks: withDuckChanged(s.ducks ?? [], index, patch) })); }}
                    onRemove={() => { const index = p().duckIndex; props.onEdit((s) => ({ ...s, ducks: (s.ducks ?? []).filter((_: Duck, at: number) => at !== index) })); }}
                    onClose={() => setPopover(null)} />}
                </Show>
              )}
            </Match>
          </Switch>
        )}
      </Show>
    </div>
  );
}

/** One undo step from a press on a slider until the pointer lifts, also
 *  when the value never changed. */
function holdGesture(gesture: Pick<PatchCanvasProps, "onGestureStart" | "onGestureEnd">) {
  gesture.onGestureStart?.();
  const end = () => {
    window.removeEventListener("pointerup", end, true);
    window.removeEventListener("pointercancel", end, true);
    gesture.onGestureEnd?.();
  };
  window.addEventListener("pointerup", end, true);
  window.addEventListener("pointercancel", end, true);
}

/** A track's fader: level, pan, mute, solo and a small meter, with the
 *  output port on the right and the sidechain port below. */
function FaderBox(p: {
  track: Track;
  color: string;
  level: number;
  dropState: "valid" | "invalid" | undefined;
  props: PatchCanvasProps;
  onRoutePointerDown: (event: PointerEvent) => void;
  onRouteClick: (event: MouseEvent) => void;
  onDuckPointerDown: (event: PointerEvent) => void;
  onDuckClick: (event: MouseEvent) => void;
}): JSX.Element {
  const volumeAutomated = () => (p.track.automation?.volume?.length ?? 0) >= 2;
  const panAutomated = () => (p.track.automation?.pan?.length ?? 0) >= 2;
  const stop = (event: PointerEvent) => event.stopPropagation();
  return (
    <div role="group" aria-label={`${p.track.name} fader`}
      class="relative flex h-full w-full gap-2 rounded-lg border bg-(--color-surface) py-1.5 pl-2.5 pr-3 transition-shadow"
      classList={{ "opacity-60": !!p.track.muted }}
      style={{ "border-color": p.dropState === "valid" ? "var(--color-warning)" : "var(--color-border-strong)", "box-shadow": p.dropState === "valid" ? "0 0 12px color-mix(in srgb, var(--color-warning) 45%, transparent)" : `inset 3px 0 0 ${p.color}` }}>
      <div class="flex min-w-0 flex-1 flex-col justify-between">
        <div class="flex items-center gap-1.5">
          <span class="h-2 w-2 shrink-0 rounded-full" style={{ background: p.color }} />
          <span class="min-w-0 flex-1 truncate text-xs font-semibold" title={p.track.name}>{p.track.name}</span>
          <span class="font-mono text-[10px] tabular text-(--color-text-dim)" title="Fader level">{volumeAutomated() ? "auto" : formatGainDb(p.track.volume ?? 1)}</span>
        </div>
        <input type="range" min="0" max={VOL_MAX} step="0.01" value={p.track.volume ?? 1}
          aria-label={`${p.track.name} volume`} aria-valuetext={formatGainDb(p.track.volume ?? 1)}
          class="h-1 w-full accent-(--color-accent)" classList={{ "opacity-40": volumeAutomated() }}
          title={volumeAutomated() ? "A curve sets the level. Edit it on the track lane." : "Level (double-click for 0 dB)"}
          onPointerDown={(event) => { stop(event); holdGesture(p.props); }}
          onInput={(event) => p.props.onChangeVolume(p.track.id, Number(event.currentTarget.value))}
          onDblClick={() => p.props.onChangeVolume(p.track.id, 1)} />
        <div class="flex items-center gap-1.5">
          <input type="range" min="-1" max="1" step="0.01" value={p.track.pan ?? 0}
            aria-label={`${p.track.name} pan`} aria-valuetext={formatPan(p.track.pan ?? 0)}
            class="h-1 w-14 accent-(--color-accent)" classList={{ "opacity-40": panAutomated() }}
            title={panAutomated() ? "A curve sets the pan. Edit it on the track lane." : "Pan (double-click to centre)"}
            onPointerDown={(event) => { stop(event); holdGesture(p.props); }}
            onInput={(event) => p.props.onChangePan(p.track.id, Number(event.currentTarget.value))}
            onDblClick={() => p.props.onChangePan(p.track.id, 0)} />
          <span class="w-7 font-mono text-[10px] tabular text-(--color-text-muted)">{panAutomated() ? "auto" : formatPan(p.track.pan ?? 0)}</span>
          <button class="toggle ml-auto h-5 w-5 rounded border border-(--color-border) text-[10px] font-bold leading-none" aria-label={`Mute ${p.track.name}`} aria-pressed={!!p.track.muted}
            onPointerDown={stop} onClick={() => p.props.onToggleMute(p.track.id)}>M</button>
          <button class="toggle h-5 w-5 rounded border border-(--color-border) text-[10px] font-bold leading-none" aria-label={`Solo ${p.track.name}`} aria-pressed={!!p.track.solo}
            onPointerDown={stop} onClick={(event) => p.props.onToggleSolo(p.track.id, event.altKey)}>S</button>
        </div>
      </div>
      <MeterBarV level={p.level} />
      {/* Output port: drag to a bus or the master. */}
      <button
        class="absolute -right-2 top-1/2 h-4 w-4 -translate-y-1/2 cursor-crosshair rounded-full border-2 bg-(--color-bg) hover:scale-125"
        style={{ "border-color": p.color }}
        aria-label={`Route ${p.track.name}: drag to a bus or the master, or click to choose`}
        title="Drag to a bus or the master"
        onPointerDown={(event) => p.onRoutePointerDown(event)}
        onClick={(event) => p.onRouteClick(event)}
      />
      {/* Sidechain port: drag to another track's fader to duck it. */}
      <button
        class="absolute -bottom-2 h-4 w-4 -translate-x-1/2 cursor-crosshair rounded-full border-2 border-(--color-warning) bg-(--color-bg) hover:scale-125"
        style={{ left: `${SIDECHAIN_PORT_X * 100}%` }}
        aria-label={`Duck another track while ${p.track.name} plays: drag to its fader, or click to choose`}
        title="Drag to another track's fader to lower it while this track plays"
        onPointerDown={(event) => p.onDuckPointerDown(event)}
        onClick={(event) => p.onDuckClick(event)}
      />
    </div>
  );
}

/** A small floating panel that closes on Escape or a press outside it. */
function FloatingPanel(p: { at: Anchor; width: number; label: string; onClose: () => void; children: JSX.Element }): JSX.Element {
  let panel: HTMLDivElement | undefined;
  // The size to assume until the panel is measured. The style below follows `width`.
  const place = createPopoverPlacement(() => p.at, () => panel, { width: untrack(() => p.width), height: 320 });
  closeOnEscape(() => p.onClose());
  const outside = (event: PointerEvent) => {
    if (event.target instanceof Node && panel?.contains(event.target)) return;
    p.onClose();
  };
  // A press that opened the panel must not close it at once.
  queueMicrotask(() => window.addEventListener("pointerdown", outside, true));
  onCleanup(() => window.removeEventListener("pointerdown", outside, true));
  return (
    <Portal>
      <div ref={panel} role="dialog" aria-label={p.label}
        class="fixed z-50 overflow-y-auto rounded-lg border border-(--color-border-strong) bg-(--color-surface) shadow-2xl"
        style={{ top: `${place().top}px`, left: `${place().left}px`, "max-height": `${place().maxHeight}px`, width: `${p.width}px` }}
        onKeyDown={(event) => { if (event.key !== "Escape") event.stopPropagation(); }}>
        {p.children}
      </div>
    </Portal>
  );
}

/** One effect's settings: on/off, every value, replace, reset and remove. A drag
 *  on a slider is one undo step. */
function EffectPopover(p: { owner: EffectOwner; index: number; at: Anchor; ownerName: string; otherUses: number; props: PatchCanvasProps; onReplace: () => void; onClose: () => void }): JSX.Element {
  const effect = () => ownerEffects(p.props.session, p.owner)[p.index];
  let gesture = false;
  const endGesture = () => { if (gesture) { gesture = false; p.props.onGestureEnd?.(); } };
  window.addEventListener("pointerup", endGesture);
  onCleanup(() => { window.removeEventListener("pointerup", endGesture); endGesture(); });
  return (
    <Show when={effect()}>
      {(fx) => (
        <FloatingPanel at={p.at} width={340} label={`${effectLabel(fx().kind)} on ${p.ownerName}`} onClose={p.onClose}>
          <div class="flex flex-col gap-2 p-3" onPointerDown={() => { if (!gesture) { gesture = true; p.props.onGestureStart?.(); } }}>
            <div class="flex items-center gap-2">
              <Show when={p.owner.kind !== "sound"}>
              <button class="toggle h-5 rounded px-1.5 text-[10px] font-semibold leading-none" aria-pressed={fx().enabled !== false}
                aria-label={`Turn ${effectLabel(fx().kind)} on`}
                onClick={() => { const { owner, index } = p; const on = fx().enabled === false; p.props.onEdit((s) => setEffectEnabled(s, owner, index, on)); }}>ON</button>
              </Show>
              <span class="text-sm font-semibold" classList={{ "line-through text-(--color-text-muted)": fx().enabled === false }}>{effectLabel(fx().kind)}</span>
              <span class="text-[11px] text-(--color-text-muted)">on {p.ownerName}</span>
            </div>
            <EffectControls effect={fx()}
              note={p.otherUses > 0 ? (
                <p class="rounded border border-(--color-warning)/40 px-2 py-1 text-[11px] leading-snug text-(--color-warning)">
                  This sound also plays in {p.otherUses} other {p.otherUses === 1 ? "phrase" : "phrases"}. A change here changes it there too.
                </p>
              ) : undefined}
              onParam={(paramIndex, next) => { const { owner, index } = p; p.props.onEdit((s) => setEffectParam(s, owner, index, paramIndex, next), { live: gesture }); }}
              onReplace={() => p.onReplace()}
              onReset={() => { const { owner, index } = p; p.props.onEdit((s) => withOwnerEffects(s, owner, ownerEffects(s, owner).map((e, i) => (i === index ? resetEffect(e) : e)))); }}
              onRemove={() => { const { owner, index } = p; p.onClose(); p.props.onEdit((s) => removeEffect(s, owner, index)); }}
              meter={meterOf(p.props.gainReduction, p.owner, p.index)}
              onModulators={p.owner.kind === "sound" ? undefined
                : (next) => { const { owner, index } = p; p.props.onEdit((s) => setEffectModulators(s, owner, index, next), { live: gesture }); }}
              followable={followChoices(p.props.session, p.owner)}
              liveValue={modulationOf(p.props.modulation, p.owner, p.index)}
              bpm={p.props.session.bpm} beatsPerBar={p.props.session.time_signature?.[0]} />
          </div>
        </FloatingPanel>
      )}
    </Show>
  );
}


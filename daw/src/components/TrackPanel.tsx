import { soundUseLabel } from "../soundUse";
import { FULLY_WET_NOTICE, busIsFedBySends, droppedEffects, newBusEffect, startsFullyWet } from "../sendBus";
import { For, Index, Show, createEffect, createMemo, createSignal, on, onCleanup, untrack, type JSX } from "solid-js";
import { Portal } from "solid-js/web";
import MixValueField from "./MixValueField";
import { resolveAutomationLane } from "../automationLane";
import { COPY_PLACES, DRAG_START_DISTANCE, copyOwnerOfHit, dragHitOf, dropLineOf, placeOfHit, type DragHit } from "../effectDrag";
import { busLevelDb } from "../busRouting";
import { confirmAction } from "../choiceDialog";
import { menuItem, menuSeparator, menuPosition, openContextMenu, openContextMenuAt, type MenuItem } from "../contextMenu";
import { copiedEffects, copyEffects, destinationLabel, effectDestinations, linkEffectsQuestion, pasteEffects, pastedNotice } from "../effectCopy";
import { EFFECT_CHAIN_MIME, EFFECT_MIME, type UserEffectChain } from "../effects";
import type { EffectOwner, SoundRef } from "../patchGraph";
import { routeTrackToBus, routeTrackToMaster } from "../patchEdits";
import { readSoundExpressionEffects, replaceSoundExpressionSource, writeSoundExpressionEffects } from "../soundExpressionEffects";
import {
  ownEffects,
  ownOwner,
  planAllEnabled,
  planBypass,
  planEnabled,
  planInsert,
  planMove,
  planModulators,
  planParam,
  planRemove,
  planReplace,
  planReset,
  trackPanelView,
  type PanelContext,
  type PanelEdit,
  type PanelFocus,
  type PanelPart,
  type PanelRow,
  type PanelSound,
  type PanelSubject,
  type RowGroup,
  type RowPlace,
} from "../trackPanel";
import { duckTargetChoices, duckTriggerChoices, ducksFromPad, ducksOnTrack } from "../trackDucks";
import { duckTargetItems, duckTriggerItems } from "../trackDuckMenu";
import { padsOfSession } from "../duckPads";
import type { Duck, EffectSpec, Send, Session } from "../types";
import { formatDb, formatGainDb, formatPan, parseDbText, parsePanText, parseVolumeText } from "../units";
import { meterOf, type GainReduction } from "../gainReduction";
import { modulationOf, type ModulationValues } from "../modulationValues";
import { followChoices } from "../modulators";
import BusRouteChip from "./BusRouteChip";
import EffectPicker from "./EffectPicker";
import EffectRow, { EffectControls, type DropMark } from "./EffectRow";
import InstrumentLibrary from "./InstrumentLibrary";
import KitPads from "./KitPads";
import TrackDuckChip from "./TrackDuckChip";
import TrackSends from "./TrackSends";
import { single } from "../lists";
import UiIcon from "./UiIcon";
import CurveButton from "./CurveButton";
import { curveRangeText, mixControlMenu } from "../mixControlMenu";
import { isTextEntry } from "../keyTarget";
import { drumKitAsPads, isBuiltInDrumKit, padLabel, parseKit, type Pad } from "../kit";
import { asHandler } from "../asHandler";

/** A row dragged with the pointer. `hit` is what the pointer is over, and
 *  `zone` the outline of a track or bus outside the panel it is over. */
interface RowDrag {
  row: PanelRow;
  startX: number;
  startY: number;
  x: number;
  y: number;
  started: boolean;
  hit: DragHit | null;
  zone: DOMRect | null;
}

/** What letting go of a dragged row does: move it in the list, or add a copy
 *  of its effect to another track or bus. */
type DragOutcome =
  | { kind: "move"; place: RowPlace; edit: PanelEdit }
  | { kind: "copy"; owner: EffectOwner; where: string };

export interface TrackPanelProps {
  session: Session;
  subject: PanelSubject;
  /** The part to show. */
  focus: PanelFocus;
  /** For a sound: the tracks of the song that play it. */
  playedBy?: readonly { id: number; name: string }[];
  /** Show a track in the panel. */
  onOpenTrack?: (trackId: number) => void;
  /** The track's colour. */
  color?: string;

  /** The sound the Sound part edits. Absent for a track that plays several
   *  sounds or an audio file. */
  sound?: PanelSound;
  /** Every sound a track plays, to choose the one to edit. */
  sounds?: SoundRef[];
  onPickSound?: (sound: SoundRef) => void;
  /** Write the sound. `discrete` makes the change its own undo step. */
  /** `name` comes with a sound picked from the library, which then takes
   *  that name. */
  onSoundChange: (expression: string, discrete: boolean, name?: string) => void;
  onMakePrivateCopy?: () => void;
  /** Choose which shared sound the phrase plays. */
  onChooseSound?: () => void;
  /** The sound's Change… button opens the sound picker, where each sound
   *  plays in the song. Without it, Change… opens the cards here. */
  onTrySounds?: () => void;
  onSaveSoundPreset?: (expression: string, name: string) => void;
  onAuditionPreset?: (expression: string, name?: string) => void;
  presetAuditionSource?: string;
  audition?: { playing: boolean; busy: boolean; disabled: boolean; label: string; onToggle: () => void };

  /** Apply an edit. Each call is its own undo step, unless `live` is set:
   *  then it joins the step of the gesture in progress. */
  onEdit: (update: (session: Session) => Session, options?: { live?: boolean }) => void;
  onGestureStart?: () => void;
  onGestureEnd?: () => void;
  /** Draw a curve for one value of one of the track's or the master's own
   *  effects. */
  onAutomate?: (effect: number, param: number) => void;
  /** Show the curve of value `param` of effect `effect` inside the track's
   *  sound on the track's lane. */
  onAutomateSound?: (effect: number, param: number) => void;
  /** Link this track's effects with another track's. Both then play one
   *  set of effects. */
  onShareChain?: (otherTrackId: number) => void;
  onMakeChainUnique?: () => void;
  onSaveChain?: (effects: EffectSpec[], defaultName: string) => void;
  /** The chains saved with "Save as chain…", for the Add effect picker. */
  savedChains?: readonly UserEffectChain[];

  onOpenBus: (busId: number) => void;
  /** A fader or a pan drag starts. Every change until the next one is one
   *  undo step. */
  onBeginEdit: () => void;
  onChangeVolume: (trackId: number, volume: number) => void;
  onChangePan: (trackId: number, pan: number) => void;
  onChangeTrackSends: (trackId: number, sends: Send[]) => void;
  onSendToNewBus: (trackId: number) => void;
  /** `pad` is the pitch of the pad of the trigger track's kit, for a duck
   *  that listens to that pad only. */
  onAddDuck: (targetId: number, triggerId: number, pad?: number) => void;
  onChangeDuck: (index: number, patch: Partial<Pick<Duck, "amount_db" | "attack_ms" | "release_ms">>) => void;
  onRemoveDuck: (index: number) => void;
  onChangeBusLevel: (busName: string, gainDb: number) => void;
  onChangeMasterVolume: (volume: number) => void;
  /** Show a track's volume or pan curve in the arrangement, or start one. */
  onOpenTrackCurve?: (trackId: number, param: "volume" | "pan") => void;
  /** Show the master volume curve, or start one. */
  onAutomateMasterVolume?: () => void;
  onUndo?: () => void;
  onRedo?: () => void;
  onClose: () => void;
  /** The live gain reduction of the effects on tracks, buses and the master. */
  gainReduction?: GainReduction;
  /** The values modulators move, while the song plays. */
  modulation?: ModulationValues;
}

const PART_TITLES: Record<PanelPart, string> = { sound: "Sound", effects: "Effects", output: "Output" };

/** One track's sound, effects and output, top to bottom in signal order.
 *  A bus and the master show their effects and output. */
export default function TrackPanel(props: TrackPanelProps): JSX.Element {
  const [rowDrag, setRowDrag] = createSignal<RowDrag | null>(null);
  const [dropAt, setDropAt] = createSignal<{ key: string; mark: Exclude<DropMark, null> } | { group: RowGroup | "end" } | null>(null);
  const [openKey, setOpenKey] = createSignal<string | null>(null);
  const [replacing, setReplacing] = createSignal<string | null>(null);
  const [adding, setAdding] = createSignal(false);
  const [notice, setNotice] = createSignal<{ text: string; tone: "warning" | "done" } | null>(null);
  const [collapsed, setCollapsed] = createSignal<ReadonlySet<PanelPart>>(new Set());
  const [current, setCurrent] = createSignal<PanelPart>(untrack(() => props.focus.part)); // the effect below follows later focus changes
  const [browsing, setBrowsing] = createSignal(false);
  const [coding, setCoding] = createSignal(false);
  const [codeDraft, setCodeDraft] = createSignal("");
  const partElements = new Map<PanelPart, HTMLElement>();
  /** The sound's Change… button. The focus goes back to it after a pick. */
  let changeSoundButton: HTMLButtonElement | undefined;

  const view = createMemo(() => trackPanelView(props.session, props.subject, props.sound));
  /** The pads of each track's kit, for the ducks a track takes part in. */
  const padsOf = createMemo(() => padsOfSession(props.session));
  const followable = createMemo(() => followChoices(props.session, props.subject));
  const ctx = (): PanelContext => ({ session: props.session, subject: props.subject, sound: props.sound });
  const track = () => (props.subject.kind === "track" ? props.session.tracks.find((t) => t.id === (props.subject as { trackId: number }).trackId) : undefined);
  const bus = () => (props.subject.kind === "bus" ? props.session.buses?.find((b) => b.id === (props.subject as { busId: number }).busId) : undefined);
  const title = () => track()?.name ?? (bus() ? `Bus ${bus()!.name}` : props.subject.kind === "master" ? "Master" : props.sound?.name ?? "Sound");
  /** What the panel shows, in one word, before its name. The master needs
   *  none, its name says it. */
  const kindLabel = () => props.subject.kind === "track" ? (track()?.is_group ? "Group" : "Track")
    : props.subject.kind === "sound" ? "Sound" : props.subject.kind === "bus" ? "Bus" : null;
  /** The name of the curve the track's lane shows, if it shows one. */
  const laneCurve = () => {
    const t = track();
    return t?.automation_view ? resolveAutomationLane(t, t.automation_view)?.range.label ?? null : null;
  };
  const ownColor = () => (props.subject.kind === "bus" ? "var(--color-bus)" : props.color ?? "var(--color-accent)");

  // A request for a part opens it and scrolls to it, also when it asks for
  // the part already shown.
  createEffect(on(() => [props.focus.part, props.focus.seq] as const, ([part]) => {
    setCurrent(part);
    setCollapsed((set) => { const next = new Set(set); next.delete(part); return next; });
    const focus = untrack(() => props.focus);
    // After the effect below that closes every row of a new subject.
    queueMicrotask(() => {
      partElements.get(part)?.scrollIntoView?.({ block: "start", behavior: "smooth" });
      const wanted = focusRow(focus);
      if (!wanted) return;
      setReplacing(null); setAdding(false); setOpenKey(wanted);
      focusInRow(wanted, focus.control);
    });
  }));
  /** The key of the effect row a focus request asks for, if any. */
  function focusRow(focus: PanelFocus): string | null {
    if (focus.part !== "effects" || !focus.effectRow) return null;
    const rows = [...view().soundRows, ...view().ownRows];
    const row = focus.effectRow === "first" ? rows[0] : rows[rows.length - 1];
    return row?.key ?? null;
  }
  function focusInRow(key: string, control?: string) {
    const row = partElements.get("effects")?.querySelector<HTMLElement>(`[data-effect-key="${key}"]`);
    const target = (control && row?.querySelector<HTMLElement>(`[aria-label="${control.replace(/["\\]/g, "\\$&")}"]`))
      || row?.querySelector<HTMLElement>("button[aria-expanded]");
    target?.focus();
  }
  // A new subject starts with every row closed.
  createEffect(on(() => JSON.stringify(props.subject), () => {
    setOpenKey(null); setReplacing(null); setAdding(false); setNotice(null); setBrowsing(false); setCoding(false);
  }, { defer: true }));

  let noticeTimer: ReturnType<typeof setTimeout> | undefined;
  /** Put the focus on the first control of the open effect, once it shows.
   *  Without it the focus would drop to the page when the picker closes. */
  const focusOpenEffect = () => requestAnimationFrame(() => {
    const effects = partElements.get("effects");
    const control = effects?.querySelector<HTMLElement>("[data-effect-controls] input, [data-effect-controls] select, [data-effect-controls] button");
    (control ?? effects?.querySelector<HTMLElement>("button"))?.focus();
  });
  const say = (message: string | null, tone: "warning" | "done" = "warning") => {
    setNotice(message ? { text: message, tone } : null);
    clearTimeout(noticeTimer);
    if (message) noticeTimer = setTimeout(() => setNotice(null), 6000);
  };
  onCleanup(() => clearTimeout(noticeTimer));

  // A drag on a slider is one undo step.
  let gesture = false;
  const startGesture = () => { if (!gesture) { gesture = true; props.onGestureStart?.(); } };
  const endGesture = () => { if (gesture) { gesture = false; props.onGestureEnd?.(); } };
  window.addEventListener("pointerup", endGesture);
  onCleanup(() => { window.removeEventListener("pointerup", endGesture); endGesture(); });

  function apply(edit: PanelEdit, live = false): boolean {
    switch (edit.kind) {
      case "session": props.onEdit(edit.update, { live }); say(null); return true;
      case "sound": props.onSoundChange(edit.expression, !live); say(null); return true;
      case "refused": say(edit.reason); return false;
      case "none": return false;
    }
  }

  const placeOf = (row: PanelRow): RowPlace => ({ group: row.group, index: row.index });
  const rowsOf = (group: RowGroup) => (group === "sound" ? view().soundRows : view().ownRows);

  /* eslint-disable solid/reactivity -- the menu is built when it opens, from an event handler, and each item runs on click, so it reads the props as they are then. Nothing here is tracked on purpose */
  function rowMenu(event: MouseEvent, row: PanelRow) {
    const rows = rowsOf(row.group);
    const items: MenuItem[] = [];
    if (row.crossMove) {
      const move = row.crossMove;
      items.push(menuItem(move.label, () => apply(planMove(ctx(), placeOf(row), move.to))), menuSeparator);
    }
    items.push(
      menuItem("Copy", () => copyRows([row]), { hint: "⌘C" }),
      menuSeparator,
      menuItem("Move up", () => apply(planMove(ctx(), placeOf(row), { group: row.group, index: row.index - 1 })), { disabled: row.index === 0 }),
      menuItem("Move down", () => apply(planMove(ctx(), placeOf(row), { group: row.group, index: row.index + 2 })), { disabled: row.index === rows.length - 1 }),
      menuSeparator,
      menuItem("Replace…", () => { setOpenKey(row.key); setReplacing(row.key); }),
      menuItem("Reset", () => apply(planReset(ctx(), placeOf(row)))),
      menuItem("Remove", () => removeRow(row), { danger: true }),
    );
    openContextMenu(event, items);
  }
  /* eslint-enable solid/reactivity */

  function removeRow(row: PanelRow) {
    if (openKey() === row.key) setOpenKey(null);
    apply(planRemove(ctx(), placeOf(row)));
  }

  // ── Copy and paste ──────────────────────────────────────────────────────

  function copyRows(rows: PanelRow[]) {
    copyEffects(rows.map((row) => row.effect));
    const only = single(rows);
    say(only ? `Copied ${only.label}.` : `Copied ${rows.length} effects.`, "done");
  }

  /** Add copies of `effects` after the effects `owner` already has. */
  function addCopies(owner: EffectOwner, effects: EffectSpec[]) {
    const where = destinationLabel(props.session, owner);
    props.onEdit((session) => pasteEffects(session, owner, effects));
    say(pastedNotice(effects.length, where), "done");
  }

  function paste() {
    const owner = ownOwner(props.subject), effects = copiedEffects();
    if (owner && effects) addCopies(owner, effects);
  }

  /* eslint-disable solid/reactivity -- the menu is built when it opens, from an event handler, and each item runs on click, so it reads the props as they are then. Nothing here is tracked on purpose */
  function copyToMenu(at: { x: number; y: number }) {
    const own = ownEffects(props.session, props.subject);
    openContextMenuAt(at.x, at.y, effectDestinations(props.session, ownOwner(props.subject))
      .map((place) => menuItem(place.label, () => addCopies(place.owner, own))));
  }

  function linkMenu(at: { x: number; y: number }) {
    const trackId = props.subject.kind === "track" ? props.subject.trackId : null;
    const from = track();
    if (trackId == null || !from) return;
    openContextMenuAt(at.x, at.y, props.session.tracks.filter((t) => t.id !== trackId).map((other) => menuItem(other.name, asHandler(async () => {
      if (await confirmAction(linkEffectsQuestion(from.name, other.name))) props.onShareChain!(other.id);
    }))));
  }

  function effectsMenu(event: MouseEvent) {
    const own = ownEffects(props.session, props.subject);
    const anyOn = own.some((fx) => fx.enabled !== false);
    const at = menuPosition(event);
    const pasting = copiedEffects();
    openContextMenu(event, [
      menuItem("Copy all effects", () => copyRows([...view().ownRows]), { disabled: own.length === 0 }),
      menuItem("Paste effects", paste, pasting ? { hint: `${pasting.length} · ⌘V` } : { disabled: true }),
      own.length > 0 && menuItem("Copy effects to…", () => copyToMenu(at)),
      menuSeparator,
      view().canShareChain && props.onShareChain && menuItem("Link effects with…", () => linkMenu(at)),
      view().sharedChain && props.onMakeChainUnique && menuItem("Make unique", () => props.onMakeChainUnique!()),
      view().canBypass && menuItem("Bypass all", () => apply(planBypass(ctx(), !view().bypassed)), { hint: view().bypassed ? "On" : undefined }),
      own.length > 0 && menuItem(anyOn ? "Turn all off" : "Turn all on", () => apply(planAllEnabled(ctx(), !anyOn))),
      own.length > 0 && props.onSaveChain && menuSeparator,
      own.length > 0 && props.onSaveChain && menuItem("Save as chain…", () => props.onSaveChain!(structuredClone(own), `${title()} effects`)),
    ]);
  }
  /* eslint-enable solid/reactivity */

  // ── Dragging a row ──────────────────────────────────────────────────────
  //
  // A row moves with pointer events, which behave the same in every web view.
  // A press becomes a drag after a short move. Each move asks what is under
  // the pointer: a place in the list moves the row there, and a track header,
  // a mixer strip, a bus strip or the master strip gets a copy of the effect.

  const shape = () => ({ sound: view().soundRows.length, own: view().ownRows.length, addGroup: view().addGroup });
  const dragging = () => rowDrag()?.started === true;

  const dragOutcome = createMemo((): DragOutcome | null => {
    const drag = rowDrag();
    if (!drag?.started || !drag.hit) return null;
    const place = placeOfHit(drag.hit, shape());
    if (place) return { kind: "move", place, edit: planMove(ctx(), placeOf(drag.row), place) };
    const owner = copyOwnerOfHit(drag.hit, props.session);
    const own = ownOwner(props.subject);
    if (!owner || (own && JSON.stringify(own) === JSON.stringify(owner))) return null;
    return { kind: "copy", owner, where: destinationLabel(props.session, owner) };
  });

  // A refused place says why while the pointer is over it.
  createEffect(on(dragOutcome, (outcome) => {
    if (outcome?.kind === "move" && outcome.edit.kind === "refused") { if (notice()?.text !== outcome.edit.reason) say(outcome.edit.reason); }
    else if (dragging() && notice()?.tone === "warning") say(null);
  }));

  // The click that ends a drag must not open the row under the pointer.
  let droppedAt = -Infinity;
  const justDropped = () => performance.now() - droppedAt < 300;

  function grabRow(event: PointerEvent, row: PanelRow) {
    if (event.button !== 0 || (event.target as Element | null)?.closest?.("[data-no-drag]")) return;
    setRowDrag({ row, startX: event.clientX, startY: event.clientY, x: event.clientX, y: event.clientY, started: false, hit: null, zone: null });
  }

  function moveDrag(event: PointerEvent) {
    const drag = rowDrag();
    if (!drag) return;
    if (!drag.started && Math.hypot(event.clientX - drag.startX, event.clientY - drag.startY) < DRAG_START_DISTANCE) return;
    if (!drag.started) setOpenKey(null);
    const under = document.elementFromPoint?.(event.clientX, event.clientY) ?? null;
    const hit = dragHitOf(under, event.clientY);
    const zone = hit && (hit.kind === "track" || hit.kind === "bus" || hit.kind === "master")
      ? under?.closest(COPY_PLACES)?.getBoundingClientRect() ?? null
      : null;
    setRowDrag({ ...drag, started: true, x: event.clientX, y: event.clientY, hit, zone });
  }

  function endDrag(event: PointerEvent) {
    const drag = rowDrag();
    if (!drag) return;
    if (drag.started) moveDrag(event);
    const outcome = dragOutcome();
    setRowDrag(null);
    if (!drag.started) return;
    droppedAt = performance.now();
    if (outcome?.kind === "move") { if (outcome.edit.kind === "refused") say(outcome.edit.reason); else apply(outcome.edit); }
    else if (outcome?.kind === "copy") addCopies(outcome.owner, [drag.row.effect]);
  }

  /** A cancelled drag leaves the effects where they were. */
  const cancelDrag = () => { if (rowDrag()) { setRowDrag(null); say(null); } };
  window.addEventListener("pointermove", moveDrag);
  window.addEventListener("pointerup", endDrag);
  window.addEventListener("pointercancel", cancelDrag);
  onCleanup(() => {
    window.removeEventListener("pointermove", moveDrag);
    window.removeEventListener("pointerup", endDrag);
    window.removeEventListener("pointercancel", cancelDrag);
  });

  /** The line a row shows: where the dragged row lands, or where effects
   *  dragged in from the Sounds browser land. */
  const markFor = (row: PanelRow): DropMark => {
    const outcome = dragOutcome();
    if (outcome?.kind === "move" && outcome.edit.kind !== "refused") {
      const line = dropLineOf(outcome.place, shape());
      return line?.key === row.key ? line.edge : null;
    }
    const at = dropAt();
    return at && "key" in at && at.key === row.key ? at.mark : null;
  };
  /** True when a drop now lands in `group` from the other group, or on the
   *  box at the end of the list. That place then lights up. */
  const groupTargeted = (group: RowGroup | "end") => {
    const drag = rowDrag(), outcome = dragOutcome();
    if (drag && outcome?.kind === "move") {
      if (group === "end") return drag.hit?.kind === "end";
      return outcome.place.group === group && group !== drag.row.group;
    }
    const at = dropAt();
    return !!at && "group" in at && at.group === group;
  };

  // ── Effects dragged in from the Sounds browser ─────────────────────────

  function dropPlace(target: { row: PanelRow; mark: Exclude<DropMark, null> } | { group: RowGroup | "end" }): RowPlace {
    if ("row" in target) return { group: target.row.group, index: target.row.index + (target.mark === "after" ? 1 : 0) };
    if (target.group === "end") return { group: view().addGroup, index: rowsOf(view().addGroup).length };
    return { group: target.group, index: 0 };
  }
  function planDrop(event: DragEvent, place: RowPlace): PanelEdit {
    const effects = droppedEffects(props.session, place.group === "own" ? ownOwner(props.subject) : null, event.dataTransfer);
    return effects ? planInsert(ctx(), place, effects) : { kind: "none" };
  }
  const isEffectDrag = (event: DragEvent) => {
    const types = Array.from(event.dataTransfer?.types ?? []);
    return types.includes(EFFECT_MIME) || types.includes(EFFECT_CHAIN_MIME);
  };
  function over(event: DragEvent, target: Parameters<typeof dropPlace>[0]) {
    if (!isEffectDrag(event)) return;
    event.preventDefault();
    event.stopPropagation();
    setDropAt("row" in target ? { key: target.row.key, mark: target.mark } : { group: target.group });
    if (event.dataTransfer) event.dataTransfer.dropEffect = "copy";
  }
  function drop(event: DragEvent, target: Parameters<typeof dropPlace>[0]) {
    if (!isEffectDrag(event)) return;
    event.preventDefault();
    event.stopPropagation();
    const edit = planDrop(event, dropPlace(target));
    setDropAt(null);
    if (edit.kind === "refused") say(edit.reason); else apply(edit);
  }

  // ── Parts ───────────────────────────────────────────────────────────────

  function Part(p: { part: PanelPart; actions?: JSX.Element; subtitle?: JSX.Element; children: JSX.Element }): JSX.Element {
    const open = () => !collapsed().has(p.part);
    const toggle = () => setCollapsed((set) => { const next = new Set(set); if (next.has(p.part)) next.delete(p.part); else next.add(p.part); return next; });
    return (
      <section ref={(element) => partElements.set(p.part, element)} class="relative pl-7" aria-label={PART_TITLES[p.part]}
        data-part={p.part} data-current={current() === p.part ? "true" : undefined}>
        <span class="absolute left-[10px] top-3 h-2.5 w-2.5 rounded-full border-2 bg-(--color-surface)"
          classList={{ "border-(--color-accent-bright)": current() === p.part, "border-(--color-border-strong)": current() !== p.part }} aria-hidden="true" />
        <header class="flex min-h-9 items-center gap-1 pr-2">
          <button class="flex min-w-0 items-center gap-1 py-2 text-[10px] font-semibold uppercase tracking-wider text-(--color-text-muted) hover:text-(--color-text)"
            aria-expanded={open()} aria-label={`${PART_TITLES[p.part]} part`} onClick={toggle}>
            <UiIcon name={open() ? "chevronDown" : "chevronRight"} size={11} />
            {PART_TITLES[p.part]}
          </button>
          <div class="ml-auto flex shrink-0 items-center gap-1">{p.actions}</div>
        </header>
        {p.subtitle}
        <Show when={open()}><div class="pb-3 pr-2">{p.children}</div></Show>
      </section>
    );
  }

  const soundEffects = () => (props.sound ? readSoundExpressionEffects(props.sound.expression).effects : []);
  const sourceExpression = () => (props.sound ? readSoundExpressionEffects(props.sound.expression).sourceExpression : "");
  const shared = () => (props.sound?.usageCount ?? 0) > 0;
  const scopeLabel = () => soundUseLabel(props.sound?.usageCount);

  /* eslint-disable solid/reactivity -- the menu is built when it opens, from an event handler, and each item runs on click, so it reads the props as they are then. Nothing here is tracked on purpose */
  function soundMenu(event: MouseEvent) {
    const sound = props.sound;
    if (!sound) return;
    openContextMenu(event, [
      props.onMakePrivateCopy && menuItem("Make a private copy", () => props.onMakePrivateCopy!(),
        (sound.usageCount ?? 0) > 1 ? undefined : { disabled: true, hint: shared() ? "Only here" : "Private" }),
      props.onChooseSound && menuItem("Choose sound…", () => props.onChooseSound!()),
      menuSeparator,
      ...(props.onPickSound && (props.sounds?.length ?? 0) > 1
        ? [...props.sounds!.filter((other) => other.expression != null && other.expression !== sound.expression)
          .map((other) => menuItem(`Edit ${other.name}`, () => props.onPickSound!(other))), menuSeparator]
        : []),
      menuItem(coding() ? "Hide the code" : "Edit as code", () => { setCodeDraft(sourceExpression()); setCoding((value) => !value); }),
    ]);
  }
  /* eslint-enable solid/reactivity */

  /** On a pad of the track's kit: the tracks the pad ducks, and a button that
   *  makes another track duck while the pad plays, such as the bass on the
   *  kick. */
  const PadDucks = (p: { pad: Pad }) => (
    <Show when={track()}>
      {(t) => {
        const ducks = () => ducksFromPad(t(), p.pad.pitch, props.session.ducks ?? []);
        const menu = (event: MouseEvent) => {
          const trigger = t(), pitch = p.pad.pitch, add = props.onAddDuck;
          openContextMenu(event, duckTargetItems(trigger, pitch, padLabel(p.pad), props.session.tracks, props.session.ducks ?? [],
            (targetId) => add(targetId, trigger.id, pitch)));
        };
        return (
          <>
            <For each={ducks()}>
              {(entry) => <TrackDuckChip duck={entry.duck} tracks={props.session.tracks} padsOf={padsOf()} fromTrigger class="max-w-40"
                onChange={(patch) => props.onChangeDuck(entry.index, patch)} onRemove={() => props.onRemoveDuck(entry.index)} />}
            </For>
            <Show when={duckTargetChoices(t(), props.session.tracks).length > 0}>
              <button class="chip-button hover:chip-button-hover flex items-center gap-1 text-[11px]" aria-haspopup="menu"
                aria-label={`Duck another track while ${padLabel(p.pad)} plays`}
                title={`Make another track, such as the bass, quieter each time ${padLabel(p.pad)} plays`} onClick={menu}>
                <UiIcon name="duck" size={11} />{ducks().length > 0 ? "+" : "Duck…"}
              </button>
            </Show>
          </>
        );
      }}
    </Show>
  );

  const SoundPart = () => (
    <Part part="sound"
      actions={<Show when={props.sound}>
        <Show when={props.audition}>
          {(audition) => (
            <button class="icon-button toggle h-6 w-6" disabled={audition().disabled} aria-pressed={audition().playing}
              aria-label={audition().playing ? "Stop listening" : audition().busy ? "Cancel listening" : "Listen to the sound"}
              title={audition().label} onClick={() => audition().onToggle()}>
              {audition().busy ? <span class="animate-pulse text-xs" aria-hidden="true">…</span> : <UiIcon name={audition().playing ? "stop" : "play"} size={13} />}
            </button>
          )}
        </Show>
        <button ref={changeSoundButton} class="toggle rounded border border-(--color-border) px-2 py-0.5 text-[11px]" aria-pressed={browsing()}
          title={props.onTrySounds ? "Try other sounds in the playing song" : undefined}
          onClick={() => { if (props.onTrySounds) { changeSoundButton?.focus(); props.onTrySounds(); } else setBrowsing((value) => !value); }}>Change…</button>
        <button class="icon-button h-6 w-6" aria-label="More for the sound" aria-haspopup="menu" onClick={soundMenu}><UiIcon name="more" size={13} /></button>
      </Show>}
      subtitle={<Show when={props.sound}>
        {(sound) => (
          <div class="-mt-1 mb-2 flex min-w-0 items-baseline gap-2 pr-2">
            <span class="truncate text-sm font-semibold" title={sound().name}>{sound().name}</span>
            <Show when={scopeLabel()}>{(label) => <span class="shrink-0 text-[10px]" classList={{ "text-(--color-sound)": shared(), "text-(--color-text-muted)": !shared() }} title={label().title}>{label().text}</span>}</Show>
          </div>
        )}
      </Show>}>
      <Show when={props.sound} fallback={
        <Show when={(props.sounds?.length ?? 0) > 0} fallback={<p class="text-[11px] text-(--color-text-muted)">This track has no sound to edit.</p>}>
          <p class="mb-2 text-[11px] text-(--color-text-muted)">This track plays {props.sounds!.length} sounds. Choose one to edit.</p>
          <ul class="flex flex-col gap-1">
            <For each={props.sounds}>
              {(sound) => (
                <li class="flex h-8 items-center gap-2 rounded border border-(--color-border) bg-(--color-bg)/60 px-2 text-xs">
                  <UiIcon name={sound.expression == null ? "audio" : "sound"} size={13} class="text-(--color-text-muted)" />
                  <span class="min-w-0 flex-1 truncate">{sound.name}</span>
                  <Show when={sound.expression != null && props.onPickSound} fallback={<span class="text-[10px] text-(--color-text-muted)">Audio</span>}>
                    <button class="chip-button hover:chip-button-hover text-[11px]" aria-label={`Edit ${sound.name}`} onClick={() => props.onPickSound!(sound)}>Edit</button>
                  </Show>
                </li>
              )}
            </For>
          </ul>
        </Show>
      }>
        {(sound) => (
          <div class="flex flex-col gap-2">
            <Show when={browsing()}>
              <div class="flex h-[min(440px,46dvh)] flex-col overflow-hidden rounded-lg border border-(--color-border)">
                <InstrumentLibrary embedded="browser" currentExpression={sourceExpression()} trackName={sound().name} trackColor="var(--color-sound)"
                  onClose={() => { setBrowsing(false); changeSoundButton?.focus(); }} onAudition={props.onAuditionPreset} auditionSource={props.presetAuditionSource}
                  onSelect={(next, name) => { props.onSoundChange(replaceSoundExpressionSource(sound().expression, next), true, name); setBrowsing(false); changeSoundButton?.focus(); }}
                  onTweakInstrument={() => {}} />
              </div>
            </Show>
            <Show when={!isBuiltInDrumKit(sourceExpression())} fallback={
              <div class="flex flex-col gap-2 rounded-lg border border-(--color-border) bg-(--color-bg)/55 p-3">
                <p class="text-[11px] leading-snug text-(--color-text-dim)">This kit plays a fixed set of drums. Turn it into pads to change a drum, add one or set its level. It sounds the same.</p>
                <button class="chip-button hover:chip-button-hover self-start text-[11px]"
                  onClick={() => { const pads = drumKitAsPads(sourceExpression()); if (pads) props.onSoundChange(replaceSoundExpressionSource(sound().expression, pads), true); }}>
                  Edit the pads
                </button>
              </div>
            }>
            <Show when={parseKit(sourceExpression())} fallback={
              <InstrumentLibrary embedded="controls" currentExpression={sourceExpression()} trackName={sound().name} trackColor="var(--color-sound)" onClose={() => {}}
                onSelect={(next, name) => props.onSoundChange(replaceSoundExpressionSource(sound().expression, next), true, name)}
                onTweakInstrument={(next) => props.onSoundChange(writeSoundExpressionEffects(next, soundEffects()), false)} />
            }>
              {(kit) => (
                <KitPads kit={kit()} onAudition={props.onAuditionPreset} auditionSource={props.presetAuditionSource}
                  padControls={track() && !track()!.is_group ? (pad) => <PadDucks pad={pad} /> : undefined}
                  onChange={(next, discrete) => props.onSoundChange(replaceSoundExpressionSource(sound().expression, next), discrete)} />
              )}
            </Show>
            </Show>
            <Show when={props.onSaveSoundPreset}>
              <button class="chip-button hover:chip-button-hover flex items-center justify-center gap-1 self-start text-[11px]"
                title="Keep this sound to use again. It shows under Your sounds in the sound picker."
                onClick={() => props.onSaveSoundPreset!(sound().expression, sound().name)}>
                <UiIcon name="save" size={12} /> Save as preset
              </button>
            </Show>
            <Show when={coding()}>
              <div class="flex flex-col gap-2 rounded-lg border border-(--color-border) bg-(--color-bg)/55 p-2">
                <textarea class="min-h-20 resize-y rounded border border-(--color-border) bg-(--color-bg) p-2 font-mono text-xs text-(--color-text) outline-none focus:border-(--color-accent)"
                  aria-label="Sound as code" spellcheck={false} value={codeDraft()} onInput={(e) => setCodeDraft(e.currentTarget.value)} />
                <div class="flex items-center justify-between gap-2">
                  <span class="text-[10px] text-(--color-text-dim)">The next preview or playback plays the new code.</span>
                  <button class="chip-button hover:chip-button-hover text-[11px]" disabled={!codeDraft().trim() || codeDraft() === sourceExpression()}
                    onClick={() => props.onSoundChange(replaceSoundExpressionSource(sound().expression, codeDraft()), true)}>Apply</button>
                </div>
              </div>
            </Show>
          </div>
        )}
      </Show>
    </Part>
  );

  // Index, not For: each edit makes new row objects, and a For would then
  // rebuild the slider under the pointer and end the drag.
  const Row = (p: { row: () => PanelRow }) => {
    const row = () => p.row();
    const effect = () => row().effect;
    return (
      <EffectRow rowKey={row().key} label={row().label} summary={row().summary} on={row().on && !view().bypassed}
        onSwitch={row().canSwitch ? (on) => apply(planEnabled(ctx(), placeOf(row()), on)) : undefined}
        open={openKey() === row().key}
        onToggleOpen={() => { if (justDropped()) return; setReplacing(null); setOpenKey((key) => (key === row().key ? null : row().key)); }}
        onMenu={(event) => rowMenu(event, row())}
        color={row().group === "sound" ? "var(--color-sound)" : ownColor()}
        dropMark={markFor(row())}
        lifted={dragging() && rowDrag()?.row.key === row().key}
        onGrab={(event) => grabRow(event, row())}
        onDragOver={(event, mark) => over(event, { row: row(), mark })}
        onDrop={(event, mark) => drop(event, { row: row(), mark })}>
        <Show when={replacing() !== row().key} fallback={
          <EffectPicker class="h-[300px]" title={`Replace ${row().label} with…`} onPick={(kind) => { setReplacing(null); apply(planReplace(ctx(), placeOf(row()), kind)); }} />
        }>
          <div onPointerDown={startGesture}>
            <EffectControls effect={effect()}
              note={row().group === "sound" && (props.sound?.usageCount ?? 0) > 1
                ? <p class="rounded border border-(--color-warning)/40 px-2 py-1 text-[11px] leading-snug text-(--color-warning)">This sound plays in {props.sound!.usageCount} phrases. A change here changes all of them.</p>
                : undefined}
              onParam={(param, value) => apply(planParam(ctx(), placeOf(row()), param, value), gesture)}
              onAutomate={!row().canAutomate ? undefined
                : row().group === "sound" ? (props.onAutomateSound ? (param) => props.onAutomateSound!(row().index, param) : undefined)
                : props.onAutomate ? (param) => props.onAutomate!(row().index, param) : undefined}
              onReplace={() => setReplacing(row().key)}
              onReset={() => apply(planReset(ctx(), placeOf(row())))}
              onRemove={() => removeRow(row())}
              meter={row().group === "own" ? meterOf(props.gainReduction, props.subject, row().index) : undefined}
              onModulators={row().group === "own" && props.subject.kind !== "sound" ? (next) => apply(planModulators(ctx(), placeOf(row()), next), gesture) : undefined}
              followable={followable()}
              liveValue={row().group === "own" ? modulationOf(props.modulation, props.subject, row().index) : undefined}
              off={!row().on || view().bypassed}
              bpm={props.session.bpm} beatsPerBar={props.session.time_signature?.[0]} />
          </div>
        </Show>
      </EffectRow>
    );
  };

  const Caption = (p: { group: RowGroup; text: string }) => (
    <li class="list-none rounded px-1 pb-0.5 pt-1.5 text-[10px] text-(--color-text-muted) transition-colors"
      classList={{ "bg-(--color-accent)/20 text-(--color-text) outline outline-1 outline-(--color-accent-bright)": groupTargeted(p.group), "text-(--color-sound)": p.group === "sound" }}
      data-caption={p.group} data-lit={groupTargeted(p.group) ? "true" : undefined}
      onDragOver={(event) => over(event, { group: p.group })} onDrop={(event) => drop(event, { group: p.group })}>
      {p.text}
    </li>
  );

  const EffectsPart = () => (
    <Part part="effects"
      actions={<>
        <Show when={view().bypassed}><span class="rounded bg-(--color-warning)/15 px-1.5 py-0.5 text-[10px] text-(--color-warning)">Bypassed</span></Show>
        <Show when={props.subject.kind !== "sound"}>
          <button class="icon-button h-6 w-6" aria-label="More for the effects" aria-haspopup="menu" onClick={effectsMenu}><UiIcon name="more" size={13} /></button>
        </Show>
      </>}>
      <Show when={view().bypassed}>
        <div class="mb-2 flex items-center gap-2 rounded border border-(--color-warning)/40 px-2 py-1 text-[11px] text-(--color-warning)">
          <span class="flex-1">Bypassed. These effects do not play.</span>
          <button class="chip-button hover:chip-button-hover text-[11px]" onClick={() => apply(planBypass(ctx(), false))}>Play them</button>
        </div>
      </Show>
      <ul class="flex flex-col gap-1" aria-label={`Effects of ${title()}`}
        onDragOver={(event) => over(event, { group: "end" })} onDragLeave={() => setDropAt(null)}
        onDrop={(event) => drop(event, { group: "end" })}>
        <Show when={view().soundCaption}>{(text) => <Caption group="sound" text={text()} />}</Show>
        <Index each={view().soundRows}>{(row) => <Row row={row} />}</Index>
        <Show when={view().ownCaption}>{(text) => <Caption group="own" text={text()} />}</Show>
        <Show when={view().sharedChain}>
          {(chain) => (
            <li class="flex list-none items-center gap-2 rounded border border-(--color-accent)/40 bg-(--color-accent)/10 px-2 py-1 text-[11px]">
              <UiIcon name="link" size={12} class="text-(--color-accent-bright)" />
              <span class="flex-1" title="A change here changes every track that shares the chain">Shared chain · {chain().count} tracks</span>
              <Show when={props.onMakeChainUnique}><button class="chip-button hover:chip-button-hover text-[11px]" onClick={() => props.onMakeChainUnique!()}>Make unique</button></Show>
            </li>
          )}
        </Show>
        <Index each={view().ownRows}>{(row) => <Row row={row} />}</Index>
        <Show when={view().soundRows.length + view().ownRows.length === 0}>
          <li class="list-none rounded border border-dashed border-(--color-border) px-3 py-3 text-center text-[11px] text-(--color-text-muted)">No effects. The sound plays through unchanged.</li>
        </Show>
        <Show when={dragging()}>
          <li class="list-none rounded border border-dashed px-2 py-1.5 text-center text-[10px] text-(--color-text-muted)" data-drop-end
            classList={{ "border-(--color-accent-bright) bg-(--color-accent)/15 text-(--color-text)": groupTargeted("end"), "border-(--color-border)": !groupTargeted("end") }}>
            Drop here to put it last
          </li>
        </Show>
        <Show when={dragging() && rowDrag()?.row.group === "own" && view().soundDropBox}>
          <li class="list-none rounded border border-dashed px-2 py-2 text-center text-[10px] text-(--color-sound) transition-colors" data-drop-into-sound
            data-lit={rowDrag()?.hit?.kind === "into-sound" ? "true" : undefined}
            classList={{ "border-(--color-sound) bg-(--color-sound)/15": rowDrag()?.hit?.kind === "into-sound", "border-(--color-sound)/40": rowDrag()?.hit?.kind !== "into-sound" }}>
            <span class="block font-medium">Drop here to put it in the sound</span>
            <span class="block text-(--color-text-muted)">It then goes wherever the sound plays</span>
          </li>
        </Show>
      </ul>
      <Show when={notice()}>
        {(shown) => <p role="status" class="mt-2 rounded border px-2 py-1 text-[11px] leading-snug"
          classList={{ "border-(--color-warning)/40 text-(--color-warning)": shown().tone === "warning", "border-(--color-border) text-(--color-text-dim)": shown().tone === "done" }}>{shown().text}</p>}
      </Show>
      <div class="mt-2">
        <Show when={adding()} fallback={
          <button class="chip-button hover:chip-button-hover w-full text-[11px]" onClick={() => setAdding(true)}>+ Add effect</button>
        }>
          <EffectPicker class="h-[320px]" title="Add an effect" onPick={(kind) => {
            setAdding(false);
            const group = view().addGroup, index = rowsOf(group).length;
            const fedBySends = !!bus() && busIsFedBySends(props.session, bus()!);
            const effect = newBusEffect(kind, fedBySends);
            if (apply(planInsert(ctx(), { group, index }, [effect]))) {
              setOpenKey(`${group}:${index}`);
              focusOpenEffect();
              if (startsFullyWet(kind, fedBySends)) say(FULLY_WET_NOTICE, "done");
            }
          }} chains={props.savedChains} onPickChain={(chain) => {
            setAdding(false);
            const group = view().addGroup;
            apply(planInsert(ctx(), { group, index: rowsOf(group).length }, structuredClone(chain.chain)));
          }} />
          <button class="chip-button hover:chip-button-hover mt-1 w-full text-[11px]" onClick={() => setAdding(false)}>Cancel</button>
        </Show>
      </div>
    </Part>
  );

  const OutputPart = () => (
    <Part part="output">
      <div class="flex flex-col gap-2">
        <Show when={track()}>
          {(t) => {
            const ducks = () => ducksOnTrack(t(), props.session.ducks ?? []);
            const throughBuses = () => (props.session.buses ?? []).filter((b) => (b.inputs ?? []).includes(t().id));
            /* eslint-disable solid/reactivity -- the menu is built when it opens, from an event handler, and each item runs on click, so it reads the props as they are then. Nothing here is tracked on purpose */
            const routeMenu = (event: MouseEvent) => openContextMenu(event, [
              menuItem("Master", () => { const id = t().id; props.onEdit((s) => routeTrackToMaster(s, id)); }, { hint: throughBuses().length === 0 ? "Now" : undefined }),
              ...(props.session.buses ?? []).map((b) => menuItem(`Bus ${b.name}`, () => { const id = t().id; props.onEdit((s) => routeTrackToBus(s, id, b.id)); },
                { hint: throughBuses().some((x) => x.id === b.id) ? "Now" : undefined })),
            ]);
            const duckMenu = (event: MouseEvent) => openContextMenu(event, duckTriggerItems(t(), props.session.tracks, props.session.ducks ?? [],
              padsOf(), (...pick) => props.onAddDuck(t().id, ...pick)));
            /* eslint-enable solid/reactivity */
            return (
              <>
                <OutputSlider label="Volume" value={t().volume ?? 1} min={0} max={1.5} step={0.01} reset={1} text={formatGainDb(t().volume ?? 1)} parse={parseVolumeText}
                  onBegin={props.onBeginEdit} onInput={(v) => props.onChangeVolume(t().id, v)}
                  control={{ kind: "volume", owner: t().name, automated: (t().automation?.volume?.length ?? 0) >= 2,
                    curveText: curveRangeText("volume", t().automation?.volume),
                    onAutomate: props.onOpenTrackCurve ? () => props.onOpenTrackCurve!(t().id, "volume") : undefined }} />
                <OutputSlider label="Pan" value={t().pan ?? 0} min={-1} max={1} step={0.01} reset={0} text={formatPan(t().pan ?? 0)} parse={parsePanText}
                  onBegin={props.onBeginEdit} onInput={(v) => props.onChangePan(t().id, v)}
                  control={{ kind: "pan", owner: t().name, automated: (t().automation?.pan?.length ?? 0) >= 2,
                    curveText: curveRangeText("pan", t().automation?.pan),
                    onAutomate: props.onOpenTrackCurve ? () => props.onOpenTrackCurve!(t().id, "pan") : undefined }} />
                <OutputLine label="Goes to">
                  <Show when={throughBuses().length > 0} fallback={<span class="text-[11px]">Master</span>}>
                    <For each={throughBuses()}>{(b) => <BusRouteChip bus={b} ducks={props.session.ducks ?? []} tracks={props.session.tracks} onOpen={() => props.onOpenBus(b.id)} />}</For>
                  </Show>
                  <Show when={(props.session.buses?.length ?? 0) > 0}>
                    <button class="chip-button hover:chip-button-hover ml-auto text-[11px]" aria-haspopup="menu" aria-label={`Change where ${t().name} goes`} onClick={routeMenu}>Change…</button>
                  </Show>
                </OutputLine>
                <OutputLine label="Sends">
                  <div class="min-w-0 flex-1">
                    <TrackSends track={t()} buses={props.session.buses ?? []} onChangeSends={(sends) => props.onChangeTrackSends(t().id, sends)}
                      onSendToNewBus={() => props.onSendToNewBus(t().id)} onOpenBus={props.onOpenBus} />
                  </div>
                </OutputLine>
                <OutputLine label="Ducked by">
                  <div class="flex min-w-0 flex-1 flex-wrap gap-1">
                    <For each={ducks()} fallback={<span class="text-[11px] text-(--color-text-muted)">Nothing</span>}>
                      {(entry) => <TrackDuckChip duck={entry.duck} tracks={props.session.tracks} padsOf={padsOf()}
                        onChange={(patch) => props.onChangeDuck(entry.index, patch)} onRemove={() => props.onRemoveDuck(entry.index)} />}
                    </For>
                  </div>
                  <Show when={duckTriggerChoices(t(), props.session.tracks).length > 0}>
                    <button class="chip-button hover:chip-button-hover text-[11px]" aria-haspopup="menu" aria-label={`Duck ${t().name} when another track plays`} onClick={duckMenu}>+ Duck</button>
                  </Show>
                </OutputLine>
              </>
            );
          }}
        </Show>
        <Show when={bus()}>
          {(b) => {
            const ducks = () => (props.session.ducks ?? []).flatMap((duck, index) => (duck.target === b().name ? [{ duck, index }] : []));
            const level = () => busLevelDb(b(), props.session.master_mix);
            return (
              <>
                <OutputSlider label="Level" value={level()} min={-48} max={6} step={0.5} reset={0} text={formatDb(level())} parse={parseDbText}
                  onBegin={props.onBeginEdit} onInput={(v) => props.onChangeBusLevel(b().name, v)} />
                <OutputLine label="Goes to"><span class="text-[11px]">Master</span></OutputLine>
                <OutputLine label="Ducked by">
                  <div class="flex min-w-0 flex-1 flex-wrap gap-1">
                    <For each={ducks()} fallback={<span class="text-[11px] text-(--color-text-muted)">Nothing</span>}>
                      {(entry) => <TrackDuckChip duck={entry.duck} tracks={props.session.tracks} padsOf={padsOf()}
                        onChange={(patch) => props.onChangeDuck(entry.index, patch)} onRemove={() => props.onRemoveDuck(entry.index)} />}
                    </For>
                  </div>
                </OutputLine>
              </>
            );
          }}
        </Show>
        <Show when={props.subject.kind === "master"}>
          <OutputSlider label="Volume" value={props.session.master_volume ?? 1} min={0} max={1.5} step={0.01} reset={1} text={formatGainDb(props.session.master_volume ?? 1)} parse={parseVolumeText}
            onBegin={props.onBeginEdit} onInput={(v) => props.onChangeMasterVolume(v)}
            control={{ kind: "volume", owner: "Master", automated: (props.session.master_automation?.volume?.length ?? 0) >= 2,
              curveText: curveRangeText("volume", props.session.master_automation?.volume),
              onAutomate: props.onAutomateMasterVolume }} />
          <OutputLine label="Goes to"><span class="text-[11px]">The output</span></OutputLine>
        </Show>
      </div>
    </Part>
  );

  function onKeyDown(event: KeyboardEvent) {
    const typing = isTextEntry(event.target);
    if (!typing && (event.metaKey || event.ctrlKey) && event.key.toLowerCase() === "z") {
      event.preventDefault(); event.stopPropagation();
      if (event.shiftKey) props.onRedo?.(); else props.onUndo?.();
      return;
    }
    // Space plays the sound alone while the panel has one to play. Else it
    // reaches the app, which plays the song.
    if (!typing && event.code === "Space" && props.audition && !props.audition.disabled) {
      event.preventDefault(); event.stopPropagation();
      props.audition.onToggle();
      return;
    }
    if (event.key === "Escape") {
      // A field or a menu inside the panel that took the key keeps it.
      if (event.defaultPrevented) return;
      event.preventDefault(); event.stopPropagation();
      // Escape in a text field leaves the field and nothing else.
      if (typing) { (event.target as HTMLElement).blur(); return; }
      if (replacing()) setReplacing(null);
      else if (adding()) setAdding(false);
      else if (browsing()) setBrowsing(false);
      else props.onClose();
      return;
    }
    // ⌘C copies the effect row that has the focus. ⌘V adds the copied
    // effects to this track, bus or the master.
    const command = (event.metaKey || event.ctrlKey) && !event.shiftKey && !event.altKey;
    if (!typing && command && event.key.toLowerCase() === "c") {
      const key = (event.target as Element | null)?.closest?.("[data-effect-key]")?.getAttribute("data-effect-key");
      const row = [...view().soundRows, ...view().ownRows].find((r) => r.key === key);
      if (row) { event.preventDefault(); event.stopPropagation(); copyRows([row]); }
      return;
    }
    if (!typing && command && event.key.toLowerCase() === "v" && ownOwner(props.subject) && copiedEffects()) {
      event.preventDefault(); event.stopPropagation();
      paste();
      return;
    }
    if (typing) event.stopPropagation();
  }

  return (
    <div class="flex h-full min-h-0 w-full flex-col bg-(--color-surface)" role="region" aria-label={`Track panel · ${title()}`}
      onKeyDown={onKeyDown}>
      <header class="flex h-10 shrink-0 items-center gap-2 border-b border-(--color-border) px-3">
        <span class="h-2.5 w-2.5 shrink-0 rounded-full" style={{ "background-color": props.subject.kind === "track" ? ownColor() : props.subject.kind === "bus" ? "var(--color-bus)" : props.subject.kind === "sound" ? "var(--color-sound)" : "var(--color-accent)" }} />
        <h2 class="min-w-0 flex-1 truncate text-sm font-semibold" aria-label={title()}>
          <Show when={kindLabel()}>
            {(kind) => <span class="mr-1.5 text-[10px] font-medium uppercase tracking-wider"
              classList={{ "text-(--color-bus)": !!bus(), "text-(--color-sound)": props.subject.kind === "sound", "text-(--color-text-muted)": !bus() && props.subject.kind !== "sound" }}>{kind()}</span>}
          </Show>
          {bus() ? bus()!.name : title()}
        </h2>
      </header>
      <Show when={props.subject.kind === "sound" && props.playedBy}>
        {(tracks) => (
          <div role="group" aria-label="Tracks that play this sound" class="flex shrink-0 flex-wrap items-center gap-1 border-b border-(--color-border) px-3 py-1.5 text-[11px] text-(--color-text-dim)">
            <span>{tracks().length > 0 ? "Played by" : "No track in this song plays it yet."}</span>
            <For each={tracks()}>
              {(t) => (
                <button class="chip-button hover:chip-button-hover text-[11px]" aria-label={`Open the track ${t.name}`}
                  title="Show this track's effects, output, sends and ducks" onClick={() => props.onOpenTrack?.(t.id)}>
                  {t.name}
                </button>
              )}
            </For>
          </div>
        )}
      </Show>
      <Show when={laneCurve()}>
        {(label) => (
          <p role="status" aria-label="Curve in the lane" class="flex shrink-0 items-center gap-1.5 border-b border-(--color-border) px-3 py-1 text-[11px] text-(--color-text-dim)">
            <UiIcon name="automation" size={12} class="shrink-0 text-(--color-accent-bright)" />
            <span class="min-w-0 truncate">The lane shows the {label()} curve</span>
          </p>
        )}
      </Show>
      <div class="relative min-h-0 flex-1 overflow-y-auto pr-1 pt-1 [scrollbar-gutter:stable]">
        <div class="pointer-events-none absolute bottom-3 left-[14px] top-3 w-px bg-(--color-border-strong)" aria-hidden="true" />
        <Show when={view().parts.includes("sound")}><SoundPart /></Show>
        <Show when={view().parts.includes("effects")}><EffectsPart /></Show>
        <Show when={view().parts.includes("output")}><OutputPart /></Show>
      </div>
      <Show when={dragging() && rowDrag()}>
        {(drag) => (
          <Portal>
            <Show when={dragOutcome()?.kind === "copy" && drag().zone}>
              {(zone) => <div class="pointer-events-none fixed z-[200] rounded border-2 border-(--color-accent-bright) bg-(--color-accent)/15"
                style={{ left: `${zone().left}px`, top: `${zone().top}px`, width: `${zone().width}px`, height: `${zone().height}px` }} />}
            </Show>
            <div class="pointer-events-none fixed z-[201] rounded border border-(--color-border-strong) bg-(--color-surface) px-2 py-1 text-[11px] shadow-xl"
              style={{ left: `${drag().x + 12}px`, top: `${drag().y + 10}px` }} data-drag-ghost>
              {(() => { const outcome = dragOutcome(); return outcome?.kind === "copy" ? `Copy ${drag().row.label} to ${outcome.where}` : drag().row.label; })()}
            </div>
          </Portal>
        )}
      </Show>
    </div>
  );
}

/** One labelled line of the Output part. */
function OutputLine(p: { label: string; children: JSX.Element }): JSX.Element {
  return (
    <div class="flex min-h-7 items-start gap-2">
      <span class="w-16 shrink-0 pt-1 text-[10px] text-(--color-text-muted)">{p.label}</span>
      <div class="flex min-w-0 flex-1 flex-wrap items-center gap-1 pt-0.5">{p.children}</div>
    </div>
  );
}

/** A fader or a pan slider with its value in words. A double-click sets it
 *  back to `reset`. With `control`, a right-click opens its menu and a curve
 *  button sits beside it. While a curve sets the value, the slider is off and
 *  its text says so. */
function OutputSlider(p: {
  label: string; value: number; min: number; max: number; step: number; reset: number; text: string;
  /** The value of a typed text, or null when it is not one. */
  parse: (text: string) => number | null;
  onBegin: () => void; onInput: (value: number) => void;
  control?: { kind: "volume" | "pan"; owner: string; automated: boolean; curveText?: string | null; onAutomate?: () => void };
}): JSX.Element {
  const automated = () => !!p.control?.automated;
  const openMenu = (event: MouseEvent) => {
    if (!p.control) return;
    openContextMenu(event, mixControlMenu({
      kind: p.control.kind, owner: p.control.owner, value: p.value, max: p.control.kind === "volume" ? p.max : undefined,
      automated: p.control.automated, onAutomate: p.control.onAutomate,
      onChange: (value) => { p.onBegin(); p.onInput(value); },
    }));
  };
  return (
    <div class="output-row-box"><div class="output-row flex h-7 items-center gap-2" onContextMenu={openMenu}>
      <span class="w-16 shrink-0 text-[10px] text-(--color-text-muted)">{p.label}</span>
      <input type="range" class="h-1 min-w-0 flex-1 accent-(--color-accent)" classList={{ "opacity-40": automated() }}
        aria-label={p.label} aria-valuetext={automated() ? "set by a curve" : p.text}
        min={p.min} max={p.max} step={p.step} value={p.value} disabled={automated()}
        onPointerDown={() => p.onBegin()} onKeyDown={() => p.onBegin()}
        onInput={(e) => p.onInput(Number(e.currentTarget.value))}
        onDblClick={() => { p.onBegin(); p.onInput(p.reset); }}
        title={automated() ? `A curve sets the ${p.control!.kind}${p.control!.curveText ? `, ${p.control!.curveText}` : ""}` : "Drag or use the arrow keys · double-click to reset · right-click for more"} />
      <MixValueField label={`${p.label} value`} value={p.value} format={() => p.text} parse={(text) => {
          const value = p.parse(text);
          return value == null ? null : Math.max(p.min, Math.min(p.max, value));
        }}
        onCommit={(value) => { p.onBegin(); p.onInput(value); }}
        disabled={automated()} disabledText="curve"
        class={`w-16 shrink-0 ${automated() ? "text-(--color-accent-bright)" : "text-(--color-text-dim)"}`} />
      <Show when={p.control?.onAutomate}>
        <CurveButton subject={`${p.control!.owner} ${p.control!.kind}`} automated={automated()} onClick={() => p.control!.onAutomate!()} />
      </Show>
    </div></div>
  );
}

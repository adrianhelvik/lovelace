import { soundUseLabel } from "../soundUse";
import { For, Index, Show, createEffect, createMemo, createSignal, on, onCleanup, type JSX } from "solid-js";
import { busLevelDb } from "../busRouting";
import { confirmAction } from "../choiceDialog";
import { menuItem, menuSeparator, menuPosition, openContextMenu, openContextMenuAt, type MenuItem } from "../contextMenu";
import { copiedEffects, copyEffects, destinationLabel, effectDestinations, linkEffectsQuestion, pasteEffects, pastedNotice } from "../effectCopy";
import { EFFECT_CHAIN_MIME, EFFECT_MIME, createDefaultEffect, effectsFromDrag, type UserEffectChain } from "../effects";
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
  planParam,
  planRemove,
  planReplace,
  planReset,
  trackPanelView,
  type PanelContext,
  type PanelEdit,
  type PanelPart,
  type PanelRow,
  type PanelSound,
  type PanelSubject,
  type RowGroup,
  type RowPlace,
} from "../trackPanel";
import { alreadyDucks, duckTriggerChoices, ducksOnTrack } from "../trackDucks";
import type { Duck, EffectSpec, Send, Session } from "../types";
import { formatDb, formatGainDb, formatPan } from "../units";
import { meterOf, type GainReduction } from "../gainReduction";
import BusRouteChip from "./BusRouteChip";
import EffectPicker from "./EffectPicker";
import EffectRow, { EffectControls, type DropMark } from "./EffectRow";
import InstrumentLibrary from "./InstrumentLibrary";
import KitPads from "./KitPads";
import TrackDuckChip from "./TrackDuckChip";
import TrackSends from "./TrackSends";
import UiIcon from "./UiIcon";
import { isTextEntry } from "../keyTarget";
import { parseKit } from "../kit";

/** The drag type of a row dragged inside the panel. */
const ROW_MIME = "application/x-lovelace-panel-effect";

export interface TrackPanelProps {
  session: Session;
  subject: PanelSubject;
  /** The part to show. Each new `seq` opens the part and scrolls to it. */
  focus: { part: PanelPart; seq: number };
  /** The track's colour. */
  color?: string;

  /** The sound the Sound part edits. Absent for a track that plays several
   *  sounds or an audio file. */
  sound?: PanelSound;
  /** Every sound a track plays, to choose the one to edit. */
  sounds?: SoundRef[];
  onPickSound?: (sound: SoundRef) => void;
  /** Write the sound. `discrete` makes the change its own undo step. */
  onSoundChange: (expression: string, discrete: boolean) => void;
  onMakePrivateCopy?: () => void;
  /** Choose which shared sound the phrase plays. */
  onChooseSound?: () => void;
  onSaveSoundPreset?: (expression: string, name: string) => void;
  onAuditionPreset?: (expression: string) => void;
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
  onAddDuck: (targetId: number, triggerId: number) => void;
  onChangeDuck: (index: number, patch: Partial<Pick<Duck, "amount_db" | "attack_ms" | "release_ms">>) => void;
  onRemoveDuck: (index: number) => void;
  onChangeBusLevel: (busName: string, gainDb: number) => void;
  onChangeMasterVolume: (volume: number) => void;
  onUndo?: () => void;
  onRedo?: () => void;
  onClose: () => void;
  /** The live gain reduction of the effects on tracks, buses and the master. */
  gainReduction?: GainReduction;
}

const PART_TITLES: Record<PanelPart, string> = { sound: "Sound", effects: "Effects", output: "Output" };

/** One track's sound, effects and output, top to bottom in signal order.
 *  A bus and the master show their effects and output. */
export default function TrackPanel(props: TrackPanelProps): JSX.Element {
  const [dragFrom, setDragFrom] = createSignal<RowPlace | null>(null);
  const [dropAt, setDropAt] = createSignal<{ key: string; mark: Exclude<DropMark, null> } | { group: RowGroup | "end" } | null>(null);
  const [openKey, setOpenKey] = createSignal<string | null>(null);
  const [replacing, setReplacing] = createSignal<string | null>(null);
  const [adding, setAdding] = createSignal(false);
  const [notice, setNotice] = createSignal<{ text: string; tone: "warning" | "done" } | null>(null);
  const [collapsed, setCollapsed] = createSignal<ReadonlySet<PanelPart>>(new Set());
  const [current, setCurrent] = createSignal<PanelPart>(props.focus.part);
  const [browsing, setBrowsing] = createSignal(false);
  const [coding, setCoding] = createSignal(false);
  const [codeDraft, setCodeDraft] = createSignal("");
  const partElements = new Map<PanelPart, HTMLElement>();

  const view = createMemo(() => trackPanelView(props.session, props.subject, props.sound, dragFrom() != null));
  const ctx = (): PanelContext => ({ session: props.session, subject: props.subject, sound: props.sound });
  const track = () => (props.subject.kind === "track" ? props.session.tracks.find((t) => t.id === (props.subject as { trackId: number }).trackId) : undefined);
  const bus = () => (props.subject.kind === "bus" ? props.session.buses?.find((b) => b.id === (props.subject as { busId: number }).busId) : undefined);
  const title = () => track()?.name ?? (bus() ? `Bus ${bus()!.name}` : props.subject.kind === "master" ? "Master" : props.sound?.name ?? "Sound");
  const ownColor = () => (props.subject.kind === "bus" ? "var(--color-bus)" : props.color ?? "var(--color-accent)");

  // A request for a part opens it and scrolls to it, also when it asks for
  // the part already shown.
  createEffect(on(() => [props.focus.part, props.focus.seq] as const, ([part]) => {
    setCurrent(part);
    setCollapsed((set) => { const next = new Set(set); next.delete(part); return next; });
    queueMicrotask(() => partElements.get(part)?.scrollIntoView?.({ block: "start", behavior: "smooth" }));
  }));
  // A new subject starts with every row closed.
  createEffect(on(() => JSON.stringify(props.subject), () => {
    setOpenKey(null); setReplacing(null); setAdding(false); setNotice(null); setBrowsing(false); setCoding(false);
  }, { defer: true }));

  let noticeTimer: ReturnType<typeof setTimeout> | undefined;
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

  function removeRow(row: PanelRow) {
    if (openKey() === row.key) setOpenKey(null);
    apply(planRemove(ctx(), placeOf(row)));
  }

  // ── Copy and paste ──────────────────────────────────────────────────────

  function copyRows(rows: PanelRow[]) {
    copyEffects(rows.map((row) => row.effect));
    say(rows.length === 1 ? `Copied ${rows[0]!.label}.` : `Copied ${rows.length} effects.`, "done");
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

  function copyToMenu(at: { x: number; y: number }) {
    const own = ownEffects(props.session, props.subject);
    openContextMenuAt(at.x, at.y, effectDestinations(props.session, ownOwner(props.subject))
      .map((place) => menuItem(place.label, () => addCopies(place.owner, own))));
  }

  function linkMenu(at: { x: number; y: number }) {
    const trackId = props.subject.kind === "track" ? props.subject.trackId : null;
    const from = track();
    if (trackId == null || !from) return;
    openContextMenuAt(at.x, at.y, props.session.tracks.filter((t) => t.id !== trackId).map((other) => menuItem(other.name, async () => {
      if (await confirmAction(linkEffectsQuestion(from.name, other.name))) props.onShareChain!(other.id);
    })));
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

  // ── Drag and drop ───────────────────────────────────────────────────────

  function dropPlace(target: { row: PanelRow; mark: Exclude<DropMark, null> } | { group: RowGroup | "end" }): RowPlace {
    if ("row" in target) return { group: target.row.group, index: target.row.index + (target.mark === "after" ? 1 : 0) };
    if (target.group === "end") return { group: view().addGroup, index: rowsOf(view().addGroup).length };
    return { group: target.group, index: 0 };
  }
  function planDrop(event: DragEvent, place: RowPlace): PanelEdit {
    const from = dragFrom();
    if (from) return planMove(ctx(), from, place);
    const effects = effectsFromDrag(event.dataTransfer);
    return effects ? planInsert(ctx(), place, effects) : { kind: "none" };
  }
  function over(event: DragEvent, target: Parameters<typeof dropPlace>[0]) {
    event.preventDefault();
    event.stopPropagation();
    setDropAt("row" in target ? { key: target.row.key, mark: target.mark } : { group: target.group });
    const edit = planDrop(event, dropPlace(target));
    if (event.dataTransfer) event.dataTransfer.dropEffect = edit.kind === "refused" ? "none" : dragFrom() ? "move" : "copy";
    if (edit.kind === "refused") { if (notice()?.text !== edit.reason) say(edit.reason); } else if (notice()) say(null);
  }
  function drop(event: DragEvent, target: Parameters<typeof dropPlace>[0]) {
    event.preventDefault();
    event.stopPropagation();
    const edit = planDrop(event, dropPlace(target));
    setDragFrom(null); setDropAt(null);
    if (edit.kind === "refused") say(edit.reason); else apply(edit);
  }
  function startDrag(event: DragEvent, row: PanelRow) {
    setDragFrom(placeOf(row));
    event.dataTransfer?.setData(ROW_MIME, row.key);
    if (event.dataTransfer) event.dataTransfer.effectAllowed = "move";
  }
  const isEffectDrag = (event: DragEvent) => {
    const types = Array.from(event.dataTransfer?.types ?? []);
    return types.includes(EFFECT_MIME) || types.includes(EFFECT_CHAIN_MIME);
  };
  const endDrag = () => { setDragFrom(null); setDropAt(null); };
  const markFor = (row: PanelRow): DropMark => { const at = dropAt(); return at && "key" in at && at.key === row.key ? at.mark : null; };
  const groupTargeted = (group: RowGroup | "end") => { const at = dropAt(); return !!at && "group" in at && at.group === group; };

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

  function soundMenu(event: MouseEvent) {
    const sound = props.sound;
    if (!sound) return;
    openContextMenu(event, [
      props.onMakePrivateCopy && menuItem("Make a private copy", () => props.onMakePrivateCopy!(),
        (sound.usageCount ?? 0) > 1 ? undefined : { disabled: true, hint: shared() ? "Only here" : "Private" }),
      props.onChooseSound && menuItem("Choose sound…", () => props.onChooseSound!()),
      props.onSaveSoundPreset && menuItem("Save as preset…", () => props.onSaveSoundPreset!(sound.expression, sound.name)),
      menuSeparator,
      ...(props.onPickSound && (props.sounds?.length ?? 0) > 1
        ? [...props.sounds!.filter((other) => other.expression != null && other.expression !== sound.expression)
          .map((other) => menuItem(`Edit ${other.name}`, () => props.onPickSound!(other))), menuSeparator]
        : []),
      menuItem(coding() ? "Hide the code" : "Edit as code", () => { setCodeDraft(sourceExpression()); setCoding((value) => !value); }),
    ]);
  }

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
        <button class="toggle rounded border border-(--color-border) px-2 py-0.5 text-[11px]" aria-pressed={browsing()} onClick={() => setBrowsing((value) => !value)}>Change…</button>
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
              <div class="max-h-[46dvh] overflow-hidden rounded-lg border border-(--color-border)">
                <InstrumentLibrary embedded="browser" currentExpression={sourceExpression()} trackName={sound().name} trackColor="var(--color-sound)"
                  onClose={() => setBrowsing(false)} onAudition={props.onAuditionPreset} auditionSource={props.presetAuditionSource}
                  onSelect={(next) => { props.onSoundChange(replaceSoundExpressionSource(sound().expression, next), true); setBrowsing(false); }}
                  onTweakInstrument={() => {}} />
              </div>
            </Show>
            <Show when={parseKit(sourceExpression())} fallback={
              <InstrumentLibrary embedded="controls" currentExpression={sourceExpression()} trackName={sound().name} trackColor="var(--color-sound)" onClose={() => {}}
                onSelect={(next) => props.onSoundChange(replaceSoundExpressionSource(sound().expression, next), true)}
                onTweakInstrument={(next) => props.onSoundChange(writeSoundExpressionEffects(next, soundEffects()), false)} />
            }>
              {(kit) => (
                <KitPads kit={kit()} onAudition={props.onAuditionPreset} auditionSource={props.presetAuditionSource}
                  onChange={(next, discrete) => props.onSoundChange(replaceSoundExpressionSource(sound().expression, next), discrete)} />
              )}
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
    const row = p.row;
    const effect = () => row().effect;
    return (
      <EffectRow rowKey={row().key} label={row().label} summary={row().summary} on={row().on && !view().bypassed}
        onSwitch={row().canSwitch ? (on) => apply(planEnabled(ctx(), placeOf(row()), on)) : undefined}
        open={openKey() === row().key}
        onToggleOpen={() => { setReplacing(null); setOpenKey((key) => (key === row().key ? null : row().key)); }}
        onMenu={(event) => rowMenu(event, row())}
        color={row().group === "sound" ? "var(--color-sound)" : ownColor()}
        dropMark={markFor(row())}
        onDragStart={(event) => startDrag(event, row())} onDragEnd={endDrag}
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
              onAutomate={row().canAutomate && props.onAutomate ? (param) => props.onAutomate!(row().index, param) : undefined}
              onReplace={() => setReplacing(row().key)}
              onReset={() => apply(planReset(ctx(), placeOf(row())))}
              onRemove={() => removeRow(row())}
              meter={row().group === "own" ? meterOf(props.gainReduction, props.subject, row().index) : undefined}
              bpm={props.session.bpm} beatsPerBar={props.session.time_signature?.[0]} />
          </div>
        </Show>
      </EffectRow>
    );
  };

  const Caption = (p: { group: RowGroup; text: string }) => (
    <li class="list-none rounded px-1 pb-0.5 pt-1.5 text-[10px] text-(--color-text-muted)"
      classList={{ "bg-(--color-accent)/15 text-(--color-text)": groupTargeted(p.group), "text-(--color-sound)": p.group === "sound" }}
      data-caption={p.group}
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
        onDragOver={(event) => { if (dragFrom() || isEffectDrag(event)) over(event, { group: "end" }); }}
        onDrop={(event) => { if (dragFrom() || isEffectDrag(event)) drop(event, { group: "end" }); }}>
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
        <Show when={dragFrom()}>
          <li class="list-none rounded border border-dashed px-2 py-1.5 text-center text-[10px] text-(--color-text-muted)"
            classList={{ "border-(--color-accent-bright)": groupTargeted("end"), "border-(--color-border)": !groupTargeted("end") }}
            onDragOver={(event) => over(event, { group: "end" })} onDrop={(event) => drop(event, { group: "end" })}>
            Drop here to put it last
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
            if (apply(planInsert(ctx(), { group, index }, [createDefaultEffect(kind)]))) setOpenKey(`${group}:${index}`);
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
            const routeMenu = (event: MouseEvent) => openContextMenu(event, [
              menuItem("Master", () => { const id = t().id; props.onEdit((s) => routeTrackToMaster(s, id)); }, { hint: throughBuses().length === 0 ? "Now" : undefined }),
              ...(props.session.buses ?? []).map((b) => menuItem(`Bus ${b.name}`, () => { const id = t().id; props.onEdit((s) => routeTrackToBus(s, id, b.id)); },
                { hint: throughBuses().some((x) => x.id === b.id) ? "Now" : undefined })),
            ]);
            const duckMenu = (event: MouseEvent) => openContextMenu(event, duckTriggerChoices(t(), props.session.tracks).map((trigger) =>
              menuItem(trigger.name, () => props.onAddDuck(t().id, trigger.id),
                alreadyDucks(trigger, t(), props.session.ducks ?? []) ? { disabled: true, hint: "Already" } : undefined)));
            return (
              <>
                <OutputSlider label="Volume" value={t().volume ?? 1} min={0} max={1.5} step={0.01} reset={1} text={formatGainDb(t().volume ?? 1)}
                  onBegin={props.onBeginEdit} onInput={(v) => props.onChangeVolume(t().id, v)} />
                <OutputSlider label="Pan" value={t().pan ?? 0} min={-1} max={1} step={0.01} reset={0} text={formatPan(t().pan ?? 0)}
                  onBegin={props.onBeginEdit} onInput={(v) => props.onChangePan(t().id, v)} />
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
                      {(entry) => <TrackDuckChip duck={entry.duck} tracks={props.session.tracks}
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
                <OutputSlider label="Level" value={level()} min={-48} max={6} step={0.5} reset={0} text={formatDb(level())}
                  onBegin={props.onBeginEdit} onInput={(v) => props.onChangeBusLevel(b().name, v)} />
                <OutputLine label="Goes to"><span class="text-[11px]">Master</span></OutputLine>
                <OutputLine label="Ducked by">
                  <div class="flex min-w-0 flex-1 flex-wrap gap-1">
                    <For each={ducks()} fallback={<span class="text-[11px] text-(--color-text-muted)">Nothing</span>}>
                      {(entry) => <TrackDuckChip duck={entry.duck} tracks={props.session.tracks}
                        onChange={(patch) => props.onChangeDuck(entry.index, patch)} onRemove={() => props.onRemoveDuck(entry.index)} />}
                    </For>
                  </div>
                </OutputLine>
              </>
            );
          }}
        </Show>
        <Show when={props.subject.kind === "master"}>
          <OutputSlider label="Volume" value={props.session.master_volume ?? 1} min={0} max={1.5} step={0.01} reset={1} text={formatGainDb(props.session.master_volume ?? 1)}
            onBegin={props.onBeginEdit} onInput={(v) => props.onChangeMasterVolume(v)} />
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
      event.preventDefault(); event.stopPropagation();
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
          <Show when={bus()} fallback={title()}>
            <span class="mr-1.5 text-[10px] font-medium uppercase tracking-wider text-(--color-bus)">Bus</span>{bus()!.name}
          </Show>
        </h2>
      </header>
      <div class="relative min-h-0 flex-1 overflow-y-auto pr-1 pt-1 [scrollbar-gutter:stable]">
        <div class="pointer-events-none absolute bottom-3 left-[14px] top-3 w-px bg-(--color-border-strong)" aria-hidden="true" />
        <Show when={view().parts.includes("sound")}><SoundPart /></Show>
        <Show when={view().parts.includes("effects")}><EffectsPart /></Show>
        <Show when={view().parts.includes("output")}><OutputPart /></Show>
      </div>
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
 *  back to `reset`. */
function OutputSlider(p: { label: string; value: number; min: number; max: number; step: number; reset: number; text: string; onBegin: () => void; onInput: (value: number) => void }): JSX.Element {
  return (
    <label class="flex h-7 items-center gap-2">
      <span class="w-16 shrink-0 text-[10px] text-(--color-text-muted)">{p.label}</span>
      <input type="range" class="h-1 min-w-0 flex-1 accent-(--color-accent)" aria-label={p.label} aria-valuetext={p.text}
        min={p.min} max={p.max} step={p.step} value={p.value}
        onPointerDown={() => p.onBegin()} onKeyDown={() => p.onBegin()}
        onInput={(e) => p.onInput(Number(e.currentTarget.value))}
        onDblClick={() => { p.onBegin(); p.onInput(p.reset); }} title="Drag or use the arrow keys · double-click to reset" />
      <span class="w-14 shrink-0 text-right font-mono text-[10px] tabular text-(--color-text-dim)">{p.text}</span>
    </label>
  );
}

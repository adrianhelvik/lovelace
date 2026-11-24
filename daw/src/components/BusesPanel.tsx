import { For, Show, type JSX } from "solid-js";
import { closeOnEscape } from "../escapeDismiss";
import type { Bus, Duck, MasterMixEntry, Send, Session } from "../types";
import DecimalInput from "./DecimalInput";
import { formatDb } from "../units";
import { duckEndLabel, duckNameFor } from "../trackDucks";
import { busNameFromText } from "../busRouting";

interface Props {
  session: Session;
  /** Persist the bus list (the panel owns mutation; edits flip Bus.modified so
   *  emit switches from verbatim source to synthesized-from-fields). */
  onChangeBuses: (buses: Bus[]) => void;
  /** Persist the master mix-matrix (per-bus gains summed into the master). */
  onChangeMasterMix: (mix: MasterMixEntry[]) => void;
  /** Give bus `busId` a new name. The master mix, the sends and the ducks
   *  that use the old name follow it. */
  onRenameBus: (busId: number, name: string) => void;
  /** Remove a bus as one undo step. */
  onRemoveBus: (busId: number) => void;
  /** Open the shared EffectRack bound to this bus's FX chain. */
  onEditBusFx: (busId: number) => void;
  /** Persist a track's aux sends (Tier 3.2). Edits flip Send.modified. */
  onChangeTrackSends: (trackId: number, sends: Send[]) => void;
  /** Persist the sidechain duck rules (Tier 3.3). Edits flip Duck.modified. */
  onChangeDucks: (ducks: Duck[]) => void;
  onClose: () => void;
}

/** Next free bus id. */
function nextBusId(buses: Bus[]): number {
  return buses.reduce((m, b) => Math.max(m, b.id), 0) + 1;
}

export default function BusesPanel(props: Props): JSX.Element {
  const buses = () => props.session.buses ?? [];
  const masterMix = () => props.session.master_mix ?? [];
  const tracks = () => props.session.tracks.filter((t) => !t.is_group);

  // eslint-disable-next-line solid/reactivity -- the Escape press calls this later, outside any tracking scope, and reads props.onClose then
  closeOnEscape(() => props.onClose());

  /** Replace bus `id`, flagging it modified so emit synthesizes from fields. */
  function updateBus(id: number, patch: Partial<Bus>) {
    props.onChangeBuses(buses().map((b) => (b.id === id ? { ...b, ...patch, modified: true } : b)));
  }

  function addBus() {
    const id = nextBusId(buses());
    const name = `bus_${id}`;
    // UI-authored bus: no source, so it always synthesizes.
    props.onChangeBuses([...buses(), { id, name, inputs: [], effects: [], modified: true }]);
  }

  function toggleInput(b: Bus, trackId: number) {
    const cur = new Set(b.inputs ?? []);
    if (cur.has(trackId)) cur.delete(trackId);
    else cur.add(trackId);
    updateBus(b.id, { inputs: [...cur] });
  }

  /** The master-mix gain (dB) for a bus, or null when it isn't in the matrix. */
  const mixGain = (busName: string): number | null => {
    const e = masterMix().find((m) => m.bus === busName);
    return e ? e.gain_db : null;
  };

  function setMixGain(busName: string, gainDb: number | null) {
    const rest = masterMix().filter((m) => m.bus !== busName);
    props.onChangeMasterMix(gainDb == null ? rest : [...rest, { bus: busName, gain_db: gainDb }]);
  }

  // --- Sends (Tier 3.2) --------------------------------------------------
  const ducks = () => props.session.ducks ?? [];
  /** All routing target names: buses (preferred) then tracks. */
  const busNames = () => buses().map((b) => b.name);
  /** Every end a duck can have: the buses by name, then the tracks by
   *  `t_<id>`, which stays right when a track is renamed. */
  const duckEnds = () => [
    ...busNames().map((name) => ({ value: name, label: name })),
    ...tracks().map((t) => ({ value: duckNameFor(t), label: t.name })),
  ];
  /** The choices for one duck end. A duck that names a track by its track
   *  name keeps that name as a choice, so the field shows what it holds. */
  const duckEndChoices = (current: string) => {
    const ends = duckEnds();
    return ends.some((end) => end.value === current)
      ? ends
      : [...ends, { value: current, label: duckEndLabel(current, tracks()) }];
  };

  function addSend(trackId: number) {
    const t = props.session.tracks.find((x) => x.id === trackId);
    const firstBus = busNames()[0];
    if (!t || !firstBus) return;
    props.onChangeTrackSends(trackId, [...(t.sends ?? []), { bus: firstBus, modified: true }]);
  }
  function updateSend(trackId: number, idx: number, patch: Partial<Send>) {
    const t = props.session.tracks.find((x) => x.id === trackId);
    if (!t) return;
    props.onChangeTrackSends(trackId, (t.sends ?? []).map((s, i) => (i === idx ? { ...s, ...patch, modified: true } : s)));
  }
  function removeSend(trackId: number, idx: number) {
    const t = props.session.tracks.find((x) => x.id === trackId);
    if (!t) return;
    props.onChangeTrackSends(trackId, (t.sends ?? []).filter((_, i) => i !== idx));
  }

  // --- Ducks (Tier 3.3) --------------------------------------------------
  function addDuck() {
    const names = duckEnds().map((end) => end.value);
    const [trigger, second] = names;
    if (trigger === undefined) return;
    props.onChangeDucks([
      ...ducks(),
      { trigger, target: second ?? trigger, amount_db: -6, modified: true },
    ]);
  }
  function updateDuck(idx: number, patch: Partial<Duck>) {
    props.onChangeDucks(ducks().map((d, i) => (i === idx ? { ...d, ...patch, modified: true } : d)));
  }
  function removeDuck(idx: number) {
    props.onChangeDucks(ducks().filter((_, i) => i !== idx));
  }

  return (
    <div
      class="absolute inset-0 z-40 flex items-start justify-center bg-(--color-scrim) backdrop-blur-sm px-4 pb-4 pt-[min(8vh,72px)]"
      onClick={() => props.onClose()}
      role="dialog"
      aria-modal="true"
      aria-label="Buses"
    >
      <div
        class="w-full max-w-[760px] max-h-[calc(100vh-min(8vh,72px)-1rem)] flex flex-col bg-(--color-surface) rounded-lg border border-(--color-border-strong) shadow-2xl overflow-hidden"
        onClick={(e) => e.stopPropagation()}
      >
        <header class="flex items-center gap-3 px-5 py-3 border-b border-(--color-border)">
          <h2 class="text-sm font-semibold text-(--color-text)">Buses & master mix</h2>
          <span class="text-[11px] text-(--color-text-muted)">summing groups with their own FX; the master sums the buses at per-bus gains</span>
          <button class="ml-auto chip-button hover:chip-button-hover px-2" onClick={addBus}>+ Add bus</button>
          <button class="text-(--color-text-muted) hover:text-(--color-text) w-6 h-6 rounded hover:bg-(--color-panel-hi)" onClick={() => props.onClose()} title="close (Esc)">✕</button>
        </header>

        <div class="flex-1 min-h-0 overflow-auto p-4 flex flex-col gap-3">
          <Show
            when={buses().length > 0}
            fallback={<div class="text-[11px] text-(--color-text-muted) p-4 text-center">No buses yet. Add one to route several tracks through a shared FX group.</div>}
          >
            <For each={buses()}>
              {(b) => (
                <div class="border border-(--color-border) rounded-md p-3 bg-(--color-bg)">
                  <div class="flex items-center gap-2 mb-2">
                    <input
                      class="bg-(--color-panel) border border-(--color-border) rounded px-2 py-0.5 text-xs text-(--color-text) font-semibold w-44 outline-none focus:border-(--color-accent)"
                      value={b.name}
                      title="bus name (referenced by the master mix + ducks)"
                      onChange={(e) => {
                        const input = e.currentTarget;
                        const next = busNameFromText(input.value);
                        if (!next || next === b.name || buses().some((x) => x.name === next)) {
                          input.value = b.name;
                          return;
                        }
                        props.onRenameBus(b.id, next);
                      }}
                    />
                    <Show when={!b.modified && b.source}>
                      <span class="text-[10px] uppercase tracking-wide text-(--color-text-muted)" title="imported verbatim — emits byte-identically until edited">imported</span>
                    </Show>
                    <button
                      class="chip-button hover:chip-button-hover text-[11px]"
                      onClick={() => props.onEditBusFx(b.id)}
                      title="Edit this bus's effects"
                    >
                      FX{(b.effects?.length ?? 0) > 0 ? ` · ${b.effects!.length}` : ""}
                    </button>
                    <div class="ml-auto flex items-center gap-1.5 text-[10px] font-mono text-(--color-text-muted)">
                      <span title="this bus's gain into the master (dB)">master</span>
                      <Show
                        when={mixGain(b.name) != null}
                        fallback={
                          <button class="chip-button hover:chip-button-hover px-1.5" onClick={() => setMixGain(b.name, 0)} title="add this bus to the master mix-matrix">+ add to mix</button>
                        }
                      >
                        <DecimalInput

                          step="0.5"
                          class="w-16 bg-(--color-panel) border border-(--color-border) rounded px-1 text-right tabular"
                          value={mixGain(b.name)}
                          onChange={(e) => {
                            const v = Number(e.currentTarget.value);
                            if (Number.isFinite(v)) setMixGain(b.name, v);
                          }}
                        />
                        <span>dB</span>
                        <button class="text-(--color-text-muted) hover:text-(--color-danger)" title="remove from master mix (master sums it at unity by default)" onClick={() => setMixGain(b.name, null)}>×</button>
                      </Show>
                    </div>
                    <button class="chip-button hover:chip-button-hover ml-1 px-1.5 hover:text-(--color-danger)" aria-label={`Remove bus ${b.name}`} title="Remove this bus. Its tracks play into the master." onClick={() => props.onRemoveBus(b.id)}>Remove</button>
                  </div>
                  {/* Input track routing */}
                  <div class="text-[10px] text-(--color-text-muted) mb-1">inputs ({(b.inputs ?? []).length} tracks)</div>
                  <div class="flex flex-wrap gap-1">
                    <For each={tracks()}>
                      {(t) => {
                        const on = () => (b.inputs ?? []).includes(t.id);
                        return (
                          <button
                            class="toggle text-[10px] px-1.5 py-0.5 rounded border border-(--color-border)"
                            aria-pressed={on()}
                            onClick={() => toggleInput(b, t.id)}
                            title={on() ? `remove ${t.name} from this bus` : `route ${t.name} into this bus`}
                          >
                            {t.name}
                          </button>
                        );
                      }}
                    </For>
                  </div>
                </div>
              )}
            </For>
          </Show>
          <Show when={masterMix().length > 0}>
            <div class="text-[10px] text-(--color-text-muted) mt-2">
              Master mix-matrix: {masterMix().map((m) => `${m.bus} ${formatDb(m.gain_db)}`).join(" · ")}
            </div>
          </Show>

          {/* Sends (Tier 3.2) — route an aux copy of a track into a bus. */}
          <div class="mt-4 border-t border-(--color-border) pt-3">
            <div class="text-xs font-semibold text-(--color-text) mb-1">Sends</div>
            <Show
              when={busNames().length > 0}
              fallback={<div class="text-[11px] text-(--color-text-muted)">Add a bus first — sends route an aux copy of a track into a bus.</div>}
            >
              <div class="flex flex-col gap-1.5">
                <For each={tracks()}>
                  {(t) => (
                    <div class="flex items-center gap-2 text-[11px]">
                      <span class="w-32 shrink-0 truncate text-(--color-text)" title={t.name}>{t.name}</span>
                      <div class="flex flex-wrap items-center gap-1.5">
                        <For each={t.sends ?? []}>
                          {(s, i) => (
                            <span class="flex items-center gap-1 px-1.5 py-0.5 rounded bg-(--color-panel) border border-(--color-border) font-mono">
                              →
                              <select
                                class="bg-transparent text-(--color-text) outline-none"
                                value={s.bus}
                                onChange={(e) => updateSend(t.id, i(), { bus: e.currentTarget.value })}
                              >
                                <For each={busNames()}>{(bn) => <option value={bn}>{bn}</option>}</For>
                              </select>
                              <DecimalInput

                                step="0.5"
                                class="w-12 bg-(--color-bg) border border-(--color-border) rounded px-1 text-right tabular"
                                value={s.gain_db ?? 0}
                                title="send gain (dB)"
                                onChange={(e) => {
                                  const v = Number(e.currentTarget.value);
                                  updateSend(t.id, i(), { gain_db: Number.isFinite(v) ? v : undefined });
                                }}
                              />
                              <span class="text-(--color-text-muted)">dB</span>
                              <button class="text-(--color-text-muted) hover:text-(--color-danger)" title="remove send" onClick={() => removeSend(t.id, i())}>×</button>
                            </span>
                          )}
                        </For>
                        <button class="chip-button hover:chip-button-hover px-1.5" onClick={() => addSend(t.id)} title={`route ${t.name} into a bus`}>+ send</button>
                      </div>
                    </div>
                  )}
                </For>
              </div>
            </Show>
          </div>

          {/* Ducks (Tier 3.3) — sidechain: trigger ducks target's level. */}
          <div class="mt-4 border-t border-(--color-border) pt-3">
            <div class="flex items-center gap-2 mb-1">
              <span class="text-xs font-semibold text-(--color-text)">Sidechain ducking</span>
              <button class="ml-auto chip-button hover:chip-button-hover px-1.5" onClick={addDuck} disabled={duckEnds().length === 0} title="add a sidechain duck rule">+ Add duck</button>
            </div>
            <Show
              when={ducks().length > 0}
              fallback={<div class="text-[11px] text-(--color-text-muted)">No ducks. A duck reduces the target's level whenever the trigger is loud (classic kick→bass pumping).</div>}
            >
              <div class="flex flex-col gap-1.5">
                <For each={ducks()}>
                  {(d, i) => (
                    <div class="flex flex-wrap items-center gap-1.5 text-[11px] font-mono">
                      <span class="text-(--color-text-muted)">trigger</span>
                      <select class="bg-(--color-panel) border border-(--color-border) rounded px-1 text-(--color-text)" value={d.trigger} onChange={(e) => updateDuck(i(), { trigger: e.currentTarget.value })}>
                        <For each={duckEndChoices(d.trigger)}>{(end) => <option value={end.value} selected={end.value === d.trigger}>{end.label}</option>}</For>
                      </select>
                      <span class="text-(--color-text-muted)">→ ducks</span>
                      <select class="bg-(--color-panel) border border-(--color-border) rounded px-1 text-(--color-text)" value={d.target} onChange={(e) => updateDuck(i(), { target: e.currentTarget.value })}>
                        <For each={duckEndChoices(d.target)}>{(end) => <option value={end.value} selected={end.value === d.target}>{end.label}</option>}</For>
                      </select>
                      <DecimalInput  step="0.5" class="w-14 bg-(--color-panel) border border-(--color-border) rounded px-1 text-right tabular" value={d.amount_db} title="gain reduction (dB)" onChange={(e) => { const v = Number(e.currentTarget.value); if (Number.isFinite(v)) updateDuck(i(), { amount_db: v }); }} />
                      <span class="text-(--color-text-muted)">dB</span>
                      <span class="text-(--color-text-muted) ml-1">atk</span>
                      <DecimalInput  min="0" class="w-12 bg-(--color-panel) border border-(--color-border) rounded px-1 text-right tabular" value={d.attack_ms ?? ""} placeholder="—" title="attack (ms)" onChange={(e) => { const t = e.currentTarget.value.trim(); updateDuck(i(), { attack_ms: t === "" ? undefined : Number(t) }); }} />
                      <span class="text-(--color-text-muted)">rel</span>
                      <DecimalInput  min="0" class="w-12 bg-(--color-panel) border border-(--color-border) rounded px-1 text-right tabular" value={d.release_ms ?? ""} placeholder="—" title="release (ms)" onChange={(e) => { const t = e.currentTarget.value.trim(); updateDuck(i(), { release_ms: t === "" ? undefined : Number(t) }); }} />
                      <button class="text-(--color-text-muted) hover:text-(--color-danger) ml-1" title="delete duck" onClick={() => removeDuck(i())}>×</button>
                    </div>
                  )}
                </For>
              </div>
            </Show>
          </div>
        </div>
      </div>
    </div>
  );
}

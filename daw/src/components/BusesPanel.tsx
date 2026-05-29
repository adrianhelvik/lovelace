import { For, Show, onCleanup, onMount, type JSX } from "solid-js";
import type { Bus, MasterMixEntry, Session } from "../types";

interface Props {
  session: Session;
  /** Persist the bus list (the panel owns mutation; edits flip Bus.modified so
   *  emit switches from verbatim source to synthesized-from-fields). */
  onChangeBuses: (buses: Bus[]) => void;
  /** Persist the master mix-matrix (per-bus gains summed into the master). */
  onChangeMasterMix: (mix: MasterMixEntry[]) => void;
  /** Open the shared EffectRack bound to this bus's FX chain. */
  onEditBusFx: (busId: number) => void;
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

  function onKeyDown(e: KeyboardEvent) {
    if (e.key === "Escape") {
      e.stopPropagation();
      props.onClose();
    }
  }
  onMount(() => {
    window.addEventListener("keydown", onKeyDown);
    onCleanup(() => window.removeEventListener("keydown", onKeyDown));
  });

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

  function removeBus(b: Bus) {
    props.onChangeBuses(buses().filter((x) => x.id !== b.id));
    // Drop any master-mix row referencing it.
    props.onChangeMasterMix(masterMix().filter((m) => m.bus !== b.name));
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

  return (
    <div
      class="absolute inset-0 z-40 flex items-center justify-center bg-black/50 backdrop-blur-sm p-4"
      onClick={props.onClose}
      role="dialog"
      aria-modal="true"
      aria-label="Buses"
    >
      <div
        class="w-full max-w-[760px] max-h-[90vh] flex flex-col bg-(--color-surface) rounded-lg border border-(--color-border-strong) shadow-2xl overflow-hidden"
        onClick={(e) => e.stopPropagation()}
      >
        <header class="flex items-center gap-3 px-5 py-3 border-b border-(--color-border)">
          <h2 class="text-sm font-semibold text-(--color-text)">Buses & master mix</h2>
          <span class="text-[11px] text-(--color-text-muted)">summing groups with their own FX; the master sums the buses at per-bus gains</span>
          <button class="ml-auto chip-button hover:chip-button-hover px-2" onClick={addBus}>+ Add bus</button>
          <button class="text-(--color-text-muted) hover:text-(--color-text) w-6 h-6 rounded hover:bg-(--color-panel-hi)" onClick={props.onClose} title="close (Esc)">✕</button>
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
                        const old = b.name;
                        const next = e.currentTarget.value.trim();
                        if (!next || next === old) return;
                        updateBus(b.id, { name: next });
                        // Keep the master-mix reference pointing at the renamed bus.
                        props.onChangeMasterMix(masterMix().map((m) => (m.bus === old ? { ...m, bus: next } : m)));
                      }}
                    />
                    <Show when={!b.modified && b.source}>
                      <span class="text-[9px] uppercase tracking-wide text-(--color-text-muted)" title="imported verbatim — emits byte-identically until edited">imported</span>
                    </Show>
                    <button
                      class="chip-button hover:chip-button-hover text-[11px]"
                      onClick={() => props.onEditBusFx(b.id)}
                      title="edit this bus's FX chain"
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
                        <input
                          type="number"
                          step="0.5"
                          class="w-16 bg-(--color-panel) border border-(--color-border) rounded px-1 text-right tabular"
                          value={mixGain(b.name)!}
                          onChange={(e) => {
                            const v = Number(e.currentTarget.value);
                            if (Number.isFinite(v)) setMixGain(b.name, v);
                          }}
                        />
                        <span>dB</span>
                        <button class="text-(--color-text-muted) hover:text-red-300" title="remove from master mix (master sums it at unity by default)" onClick={() => setMixGain(b.name, null)}>×</button>
                      </Show>
                    </div>
                    <button class="text-(--color-text-muted) hover:text-red-300 ml-1" title="delete bus" onClick={() => removeBus(b)}>🗑</button>
                  </div>
                  {/* Input track routing */}
                  <div class="text-[10px] text-(--color-text-muted) mb-1">inputs ({(b.inputs ?? []).length} tracks)</div>
                  <div class="flex flex-wrap gap-1">
                    <For each={tracks()}>
                      {(t) => {
                        const on = () => (b.inputs ?? []).includes(t.id);
                        return (
                          <button
                            class="text-[10px] px-1.5 py-0.5 rounded border"
                            classList={{
                              "bg-(--color-accent) text-[#18130a] border-(--color-accent-bright)": on(),
                              "bg-(--color-panel) text-(--color-text-muted) border-(--color-border) hover:text-(--color-text)": !on(),
                            }}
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
              Master mix-matrix: {masterMix().map((m) => `${m.bus} ${m.gain_db >= 0 ? "+" : ""}${m.gain_db}dB`).join(" · ")}
            </div>
          </Show>
        </div>
      </div>
    </div>
  );
}

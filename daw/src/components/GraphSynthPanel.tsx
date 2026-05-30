import { For, Show, createSignal, onCleanup, onMount, type JSX } from "solid-js";
import type { GraphSynth, GraphNode, GraphMod, Session } from "../types";
import SynthShape from "./SynthShape";

/** A single chain expression that scans a graph synth's whole body — all node
 *  bodies plus `out` — so the shape view finds an envelope/filter wherever it
 *  lives, not only in `out`. */
function synthBodyExpr(g: GraphSynth): string {
  return [...(g.nodes ?? []).map((n) => n.value), g.out ?? ""].filter(Boolean).join(" -> ");
}

interface Props {
  session: Session;
  /** Persist the graph-synth list (the panel owns mutation; edits flip
   *  GraphSynth.modified so emit synthesizes from fields instead of the verbatim
   *  imported source). */
  onChange: (graphSynths: GraphSynth[]) => void;
  onClose: () => void;
}

/** Sibling names referenced (as whole-word idents) by `value` — the inferred
 *  graph topology the Tier 4.1 doc describes (a value naming a sibling = an edge). */
function referencedSiblings(value: string, siblingNames: string[]): string[] {
  return siblingNames.filter((n) => n && new RegExp(`\\b${n.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")}\\b`).test(value));
}

export default function GraphSynthPanel(props: Props): JSX.Element {
  const synths = () => props.session.graph_synths ?? [];
  const [selectedName, setSelectedName] = createSignal<string | null>(null);
  const sel = (): GraphSynth | null => {
    const list = synths();
    const name = selectedName();
    return list.find((g) => g.name === name) ?? list[0] ?? null;
  };
  /** Which tracks use a given graph synth (by source_synth name). */
  const usedByCount = (name: string) =>
    props.session.tracks.filter((t) => t.source_synth === name).length;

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

  /** Replace the synth `name`, flagging it modified so emit synthesizes. */
  function updateSynth(name: string, patch: Partial<GraphSynth>) {
    props.onChange(synths().map((g) => (g.name === name ? { ...g, ...patch, modified: true } : g)));
  }

  function updateNode(g: GraphSynth, idx: number, patch: Partial<GraphNode>) {
    updateSynth(g.name, { nodes: (g.nodes ?? []).map((n, i) => (i === idx ? { ...n, ...patch } : n)) });
  }
  function addNode(g: GraphSynth) {
    updateSynth(g.name, { nodes: [...(g.nodes ?? []), { name: `node${(g.nodes?.length ?? 0) + 1}`, value: "sine(@pitch)" }] });
  }
  function removeNode(g: GraphSynth, idx: number) {
    updateSynth(g.name, { nodes: (g.nodes ?? []).filter((_, i) => i !== idx) });
  }
  function updateMod(g: GraphSynth, idx: number, patch: Partial<GraphMod>) {
    updateSynth(g.name, { mods: (g.mods ?? []).map((m, i) => (i === idx ? { ...m, ...patch } : m)) });
  }
  function addMod(g: GraphSynth) {
    updateSynth(g.name, { mods: [...(g.mods ?? []), { name: `mod${(g.mods?.length ?? 0) + 1}`, value: 'lfo(2, "sine")' }] });
  }
  function removeMod(g: GraphSynth, idx: number) {
    updateSynth(g.name, { mods: (g.mods ?? []).filter((_, i) => i !== idx) });
  }

  /** All sibling decl names in a synth (nodes + mods) — for topology hints. */
  const siblingNames = (g: GraphSynth) => [...(g.nodes ?? []).map((n) => n.name), ...(g.mods ?? []).map((m) => m.name)];

  return (
    <div
      class="absolute inset-0 z-50 flex items-center justify-center bg-black/50 backdrop-blur-sm p-4"
      onClick={props.onClose}
      role="dialog"
      aria-modal="true"
      aria-label="Graph synths"
    >
      <div
        class="w-full max-w-[820px] max-h-[90vh] flex flex-col bg-(--color-surface) rounded-lg border border-(--color-border-strong) shadow-2xl overflow-hidden"
        onClick={(e) => e.stopPropagation()}
      >
        <header class="flex items-center gap-3 px-5 py-3 border-b border-(--color-border)">
          <h2 class="text-sm font-semibold text-(--color-text)">Graph synths</h2>
          <span class="text-[11px] text-(--color-text-muted)">node-graph synth bodies — edit each node's expression; references to sibling nodes wire them together</span>
          <button class="ml-auto text-(--color-text-muted) hover:text-(--color-text) w-6 h-6 rounded hover:bg-(--color-panel-hi)" onClick={props.onClose} title="close (Esc)">✕</button>
        </header>

        <Show
          when={synths().length > 0}
          fallback={<div class="p-6 text-[11px] text-(--color-text-muted) text-center">No graph synths in this project. They're authored in `.lace` as <span class="font-mono">synth NAME {"{ node… out = … }"}</span> and become editable here on import.</div>}
        >
          <div class="flex-1 min-h-0 flex">
            {/* Synth list */}
            <div class="w-48 shrink-0 border-r border-(--color-border) overflow-auto">
              <For each={synths()}>
                {(g) => (
                  <div
                    class="px-3 py-2 border-b border-(--color-border) cursor-pointer text-xs"
                    classList={{ "bg-(--color-panel-hi)": sel()?.name === g.name, "hover:bg-(--color-panel)": sel()?.name !== g.name }}
                    onClick={() => setSelectedName(g.name)}
                  >
                    <div class="font-mono font-semibold text-(--color-text) truncate">{g.name}</div>
                    <div class="text-[10px] text-(--color-text-muted) mt-0.5">
                      {(g.nodes?.length ?? 0)} node{(g.nodes?.length ?? 0) === 1 ? "" : "s"} · {usedByCount(g.name)} track{usedByCount(g.name) === 1 ? "" : "s"}
                      <Show when={!g.modified && g.source}> · <span title="imported verbatim — emits byte-identically until edited">imported</span></Show>
                    </div>
                  </div>
                )}
              </For>
            </div>

            {/* Node / mod / out editor for the selected synth */}
            <div class="flex-1 min-w-0 overflow-auto p-4">
              <Show when={sel()} fallback={<div class="text-[11px] text-(--color-text-muted)">Select a graph synth.</div>}>
                {(() => {
                  const g = sel()!;
                  const render = (kind: "node" | "mod", item: GraphNode, i: number) => {
                    const uses = () => referencedSiblings(item.value, siblingNames(g).filter((n) => n !== item.name));
                    return (
                      <div class="flex items-start gap-2 mb-1.5">
                        <span class="text-[10px] font-mono text-(--color-text-muted) w-7 pt-1.5 shrink-0">{kind}</span>
                        <input
                          class="w-28 shrink-0 bg-(--color-panel) border border-(--color-border) rounded px-2 py-1 text-xs font-mono text-(--color-accent-bright) outline-none focus:border-(--color-accent)"
                          value={item.name}
                          title="node name (referenced by sibling nodes / out)"
                          onChange={(e) => kind === "node" ? updateNode(g, i, { name: e.currentTarget.value.trim() }) : updateMod(g, i, { name: e.currentTarget.value.trim() })}
                        />
                        <span class="pt-1.5 text-(--color-text-muted)">=</span>
                        <div class="flex-1 min-w-0">
                          <input
                            class="w-full bg-(--color-panel) border border-(--color-border) rounded px-2 py-1 text-xs font-mono text-(--color-text) outline-none focus:border-(--color-accent)"
                            value={item.value}
                            title="the node's expression (Lovelace source)"
                            onChange={(e) => kind === "node" ? updateNode(g, i, { value: e.currentTarget.value }) : updateMod(g, i, { value: e.currentTarget.value })}
                          />
                          <Show when={uses().length > 0}>
                            <div class="text-[9px] text-(--color-text-muted) mt-0.5 pl-1">↳ wires from: {uses().join(", ")}</div>
                          </Show>
                        </div>
                        <button class="text-(--color-text-muted) hover:text-red-300 pt-1.5" title={`remove ${kind}`} onClick={() => kind === "node" ? removeNode(g, i) : removeMod(g, i)}>×</button>
                      </div>
                    );
                  };
                  return (
                    <>
                      <SynthShape expression={synthBodyExpr(g)} />
                      <div class="flex items-center gap-2 mb-2">
                        <span class="text-xs font-semibold text-(--color-text)">Nodes</span>
                        <button class="chip-button hover:chip-button-hover px-1.5 text-[11px]" onClick={() => addNode(g)}>+ node</button>
                        <span class="text-xs font-semibold text-(--color-text) ml-3">Mods</span>
                        <button class="chip-button hover:chip-button-hover px-1.5 text-[11px]" onClick={() => addMod(g)}>+ mod</button>
                      </div>
                      <For each={g.nodes ?? []}>{(n, i) => render("node", n, i())}</For>
                      <For each={g.mods ?? []}>{(m, i) => render("mod", m, i())}</For>
                      <div class="flex items-start gap-2 mt-3 pt-3 border-t border-(--color-border)">
                        <span class="text-[10px] font-mono text-(--color-text) w-7 pt-1.5 shrink-0 font-semibold">out</span>
                        <span class="pt-1.5 text-(--color-text-muted) pl-[7.5rem]">=</span>
                        <input
                          class="flex-1 min-w-0 bg-(--color-panel) border border-(--color-border) rounded px-2 py-1 text-xs font-mono text-(--color-text) outline-none focus:border-(--color-accent)"
                          value={g.out ?? ""}
                          title="the synth's output expression"
                          onChange={(e) => updateSynth(g.name, { out: e.currentTarget.value })}
                        />
                      </div>
                    </>
                  );
                })()}
              </Show>
            </div>
          </div>
        </Show>
      </div>
    </div>
  );
}

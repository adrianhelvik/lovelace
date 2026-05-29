import { For, Show, onCleanup, onMount, type JSX } from "solid-js";
import type { PreservedKind, Session } from "../types";

interface Props {
  session: Session;
  onClose: () => void;
}

/** Friendly label + one-line explanation per preserved-region kind. */
const KIND_INFO: Record<PreservedKind, { label: string; note: string }> = {
  Bus: { label: "Bus", note: "now editable in Buses — preserved verbatim until edited" },
  Master: { label: "Master block", note: "master mix-matrix — preserved verbatim until edited" },
  Duck: { label: "Sidechain duck", note: "now editable in Buses → ducking — preserved verbatim until edited" },
  Send: { label: "Send", note: "now editable in Buses → sends — preserved verbatim until edited" },
  GraphSynth: { label: "Graph synth", note: "now editable in Synths — preserved verbatim until edited" },
  RandomConst: { label: "Random const", note: "a top-level random(...) const — preserved verbatim (not baked to a midpoint)" },
  MidSongCtx: { label: "Mid-song ctx", note: "a tempo/time change the model couldn't represent — preserved verbatim" },
  Other: { label: "Other", note: "an unmapped top-level item — preserved verbatim" },
};

export default function PreservedPanel(props: Props): JSX.Element {
  const regions = () => props.session.preserved?.regions ?? [];
  const songName = () => props.session.preserved?.song_name;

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

  return (
    <div
      class="absolute inset-0 z-50 flex items-center justify-center bg-black/50 backdrop-blur-sm p-4"
      onClick={props.onClose}
      role="dialog"
      aria-modal="true"
      aria-label="Preserved regions"
    >
      <div
        class="w-full max-w-[720px] max-h-[90vh] flex flex-col bg-(--color-surface) rounded-lg border border-(--color-border-strong) shadow-2xl overflow-hidden"
        onClick={(e) => e.stopPropagation()}
      >
        <header class="flex items-center gap-3 px-5 py-3 border-b border-(--color-border)">
          <h2 class="text-sm font-semibold text-(--color-text)">Preserved .lace regions</h2>
          <span class="text-[11px] text-(--color-text-muted)">verbatim source that round-trips byte-for-byte — the non-destructive guarantee</span>
          <button class="ml-auto text-(--color-text-muted) hover:text-(--color-text) w-6 h-6 rounded hover:bg-(--color-panel-hi)" onClick={props.onClose} title="close (Esc)">✕</button>
        </header>
        <div class="flex-1 min-h-0 overflow-auto p-4 flex flex-col gap-3 text-xs">
          <Show when={songName()}>
            <div class="text-[11px] text-(--color-text-muted)">
              Original song name: <span class="font-mono text-(--color-text)">{songName()}</span>
            </div>
          </Show>
          <Show
            when={regions().length > 0}
            fallback={<div class="text-[11px] text-(--color-text-muted) text-center p-4">Nothing preserved — every construct in this project is fully modelled and editable.</div>}
          >
            <For each={regions()}>
              {(r) => (
                <div class="border border-(--color-border) rounded-md overflow-hidden">
                  <div class="flex items-center gap-2 px-3 py-1.5 bg-(--color-panel) border-b border-(--color-border)">
                    <span class="text-[10px] uppercase tracking-wide font-semibold text-(--color-accent-bright)">{KIND_INFO[r.kind]?.label ?? r.kind}</span>
                    <Show when={r.label}>
                      <span class="font-mono text-(--color-text)">{r.label}</span>
                    </Show>
                    <span class="ml-auto text-[10px] text-(--color-text-muted) truncate max-w-[55%]" title={KIND_INFO[r.kind]?.note}>{KIND_INFO[r.kind]?.note}</span>
                  </div>
                  <pre class="p-3 bg-(--color-bg) font-mono text-[11px] whitespace-pre-wrap overflow-auto max-h-48 text-(--color-text-dim)">{r.source}</pre>
                </div>
              )}
            </For>
          </Show>
        </div>
      </div>
    </div>
  );
}

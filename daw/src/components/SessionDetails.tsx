import { Show, type JSX } from "solid-js";
import type { Session } from "../types";
import { emitLaceSource } from "../laceSource";
import { asHandler } from "../asHandler";

interface Props {
  session: Session;
  emitted: string;
  onEmit: (lace: string) => void;
}

export default function SessionDetails(props: Props): JSX.Element {
  async function refresh() {
    try {
      const lace = await emitLaceSource(props.session);
      props.onEmit(lace);
    } catch (e) {
      const msg = String(e);
      if (msg.includes("invoke") && msg.includes("undefined")) {
        props.onEmit("(Tauri IPC not available — run inside the desktop app)");
      } else {
        props.onEmit(`error: ${msg}`);
      }
    }
  }

  return (
    <details class="bg-(--color-surface) border-t border-(--color-border) shrink-0 group">
      <summary class="cursor-pointer text-xs text-(--color-text-muted) hover:text-(--color-text) px-5 py-2 select-none flex items-center gap-2">
        <span class="inline-block transition-transform group-open:rotate-90" aria-hidden="true">▸</span>
        <span>Inspector</span>
        <span class="text-[10px] text-(--color-text-muted)/80 group-open:hidden">— session JSON · emitted .lace</span>
      </summary>
      <div class="px-5 pb-4 grid grid-cols-2 gap-4 text-xs">
        <section>
          <div class="text-(--color-text-muted) mb-1">session</div>
          <pre class="p-3 bg-(--color-bg) border border-(--color-border) rounded font-mono whitespace-pre-wrap overflow-auto max-h-64">
            {JSON.stringify(props.session, null, 2)}
          </pre>
        </section>
        <section>
          <div class="text-(--color-text-muted) mb-1 flex items-center gap-2">
            emitted .lace
            <button
              class="ml-auto chip-button hover:chip-button-hover text-[10px] py-0.5 px-2"
              onClick={asHandler(refresh)}
            >
              refresh
            </button>
          </div>
          <pre class="p-3 bg-(--color-bg) border border-(--color-border) rounded font-mono whitespace-pre-wrap overflow-auto max-h-64">
            <Show when={props.emitted} fallback="(click refresh)">
              {props.emitted}
            </Show>
          </pre>
        </section>
      </div>
    </details>
  );
}

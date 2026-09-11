import { For, Show, createMemo, createSignal, onCleanup, onMount, type JSX } from "solid-js";
import { Portal } from "solid-js/web";

export interface Command {
  id: string;
  label: string;
  group: string;
  keywords?: string;
  shortcut?: string;
  disabled?: boolean;
  run: () => void;
}

export function filterCommands(commands: Command[], query: string): Command[] {
  const terms = query.toLowerCase().trim().split(/\s+/).filter(Boolean);
  return commands.filter((command) => !command.disabled && terms.every((term) => `${command.label} ${command.group} ${command.keywords ?? ""}`.toLowerCase().includes(term)));
}

export default function CommandPalette(props: { commands: Command[]; onClose: () => void }): JSX.Element {
  const [query, setQuery] = createSignal("");
  const [active, setActive] = createSignal(0);
  const matches = createMemo(() => filterCommands(props.commands, query()));
  let input!: HTMLInputElement;
  let list!: HTMLDivElement;
  let previousFocus: HTMLElement | null = null;
  onMount(() => {
    previousFocus = document.activeElement as HTMLElement | null;
    input.focus();
    onCleanup(() => previousFocus?.isConnected && previousFocus.focus());
  });
  function execute(command: Command) {
    props.onClose();
    command.run();
  }
  function move(delta: number) {
    const length = matches().length;
    if (!length) return;
    const next = (active() + delta + length) % length;
    setActive(next);
    list.querySelector(`[data-command-index="${next}"]`)?.scrollIntoView?.({ block: "nearest" });
  }
  return (
    <Portal>
      <div class="fixed inset-0 z-[2000] flex items-start justify-center bg-black/45 px-4 pt-[min(16vh,130px)] backdrop-blur-[3px]" onPointerDown={(e) => { if (e.target === e.currentTarget) props.onClose(); }}>
        <section role="dialog" aria-modal="true" aria-label="Commands" class="w-full max-w-lg overflow-hidden rounded-xl border border-(--color-border-strong) bg-(--color-surface) shadow-2xl"
          onKeyDown={(e) => {
            e.stopPropagation();
            if (e.key === "Escape") { e.preventDefault(); props.onClose(); }
            if (e.key === "ArrowDown") { e.preventDefault(); move(1); }
            if (e.key === "ArrowUp") { e.preventDefault(); move(-1); }
            if (e.key === "Enter" && matches()[active()]) { e.preventDefault(); execute(matches()[active()]!); }
            if (e.key === "Tab") { e.preventDefault(); move(e.shiftKey ? -1 : 1); }
          }}>
          <div class="flex items-center gap-3 border-b border-(--color-border) px-4 py-3">
            <svg width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" class="text-(--color-accent)" aria-hidden="true"><circle cx="6.5" cy="6.5" r="4.5"/><path d="m10 10 4 4"/></svg>
            <input ref={input} role="combobox" aria-label="Find a command" aria-expanded="true" aria-controls="command-results" aria-activedescendant={matches().length ? `command-${matches()[active()]?.id}` : undefined}
              class="min-w-0 flex-1 bg-transparent text-sm text-(--color-text) outline-none placeholder:text-(--color-text-muted)" placeholder="What do you want to do?" value={query()}
              onInput={(e) => { setQuery(e.currentTarget.value); setActive(0); }} />
            <button class="rounded border border-(--color-border) px-1.5 py-0.5 text-[10px] text-(--color-text-muted)" onClick={props.onClose} aria-label="Close commands">esc</button>
          </div>
          <div ref={list} id="command-results" role="listbox" aria-label="Matching commands" class="max-h-[min(55vh,440px)] overflow-y-auto p-1.5">
            <For each={matches()}>{(command, index) => (
              <button id={`command-${command.id}`} data-command-index={index()} role="option" aria-selected={active() === index()} tabIndex={-1}
                class="flex w-full items-center gap-3 rounded-md px-3 py-2.5 text-left text-xs" classList={{ "bg-(--color-accent)/15 text-(--color-text)": active() === index(), "text-(--color-text-dim)": active() !== index() }}
                onPointerMove={() => setActive(index())} onClick={() => execute(command)}>
                <span class="min-w-0 flex-1 truncate">{command.label}</span>
                <span class="text-[10px] text-(--color-text-muted)">{command.group}</span>
                <Show when={command.shortcut}><kbd class="min-w-8 text-right text-[10px] text-(--color-text-muted)">{command.shortcut}</kbd></Show>
              </button>
            )}</For>
            <Show when={matches().length === 0}><p class="px-3 py-8 text-center text-xs text-(--color-text-muted)">No matching commands</p></Show>
          </div>
        </section>
      </div>
    </Portal>
  );
}

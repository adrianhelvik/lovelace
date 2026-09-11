import { Show, createSignal, onCleanup, type JSX } from "solid-js";
import UiIcon from "./UiIcon";

interface Props {
  compact?: boolean;
  volume: number;
  volumeAutomated: boolean;
  pan: number;
  panAutomated: boolean;
  muted: boolean;
  onChangeVolume: (next: number) => void;
  onChangePan: (next: number) => void;
  onToggleMute: () => void;
}

function panLabel(pan: number): string {
  if (pan === 0) return "C";
  return `${pan < 0 ? "L" : "R"}${Math.abs(pan * 100).toFixed(0)}`;
}

export default function MasterOutputPopover(props: Props): JSX.Element {
  const [open, setOpen] = createSignal(false);
  let popoverRef: HTMLDivElement | undefined;

  function dismissOnOutsideClick(event: PointerEvent) {
    if (!open()) return;
    if (popoverRef && event.target instanceof Node && popoverRef.contains(event.target)) return;
    setOpen(false);
  }

  function dismissOnEscape(event: KeyboardEvent) {
    if (event.key === "Escape") setOpen(false);
  }

  window.addEventListener("pointerdown", dismissOnOutsideClick, true);
  window.addEventListener("keydown", dismissOnEscape, true);
  onCleanup(() => {
    window.removeEventListener("pointerdown", dismissOnOutsideClick, true);
    window.removeEventListener("keydown", dismissOnEscape, true);
  });

  const volumeLabel = () => props.volumeAutomated ? "auto" : props.volume.toFixed(2);
  const balanceLabel = () => props.panAutomated ? "auto" : panLabel(props.pan);

  return (
    <div class="relative" ref={popoverRef}>
      <button
        class={props.compact
          ? "grid h-7 w-7 place-items-center rounded-md font-mono text-(--color-text-muted) transition-colors hover:bg-(--color-panel)/70 hover:text-(--color-text) focus-visible:outline focus-visible:outline-2 focus-visible:outline-(--color-accent)"
          : "h-9 px-2.5 rounded-md border bg-(--color-panel) font-mono tabular text-[10px] transition-colors hover:bg-(--color-panel-hi)"}
        classList={{
          "border-(--color-border) text-(--color-text-dim)": !props.muted && !open(),
          "border-(--color-accent) text-(--color-accent-bright)": open() && !props.muted,
          "border-red-500 text-red-200 bg-red-900/30": props.muted,
        }}
        onClick={() => setOpen((current) => !current)}
        aria-label="master output controls"
        aria-expanded={open()}
        title="master volume, pan, and mute"
      >
        <Show when={props.compact} fallback={<>Master {volumeLabel()} · {balanceLabel()} <span aria-hidden="true">▾</span></>}>
          <UiIcon name={props.muted ? "mute" : "volume"} size={16} />
        </Show>
      </button>

      <Show when={open()}>
        <div class="absolute top-full right-0 mt-1 z-50 w-72 rounded-lg border border-(--color-border-strong) bg-(--color-surface) shadow-2xl p-3 text-xs">
          <div class="flex items-center justify-between">
            <h2 class="text-[10px] uppercase tracking-wider text-(--color-text-muted)">Master output</h2>
            <button
              class="min-h-8 px-2.5 rounded border font-mono text-[10px] uppercase tracking-wider transition-colors"
              classList={{
                "border-red-500 bg-red-900/40 text-red-200": props.muted,
                "border-(--color-border) bg-(--color-panel) text-(--color-text-dim) hover:bg-(--color-panel-hi)": !props.muted,
              }}
              onClick={props.onToggleMute}
              aria-pressed={props.muted}
            >
              {props.muted ? "Unmute" : "Mute"}
            </button>
          </div>

          <label
            class="mt-3 flex items-center gap-2 font-mono text-(--color-text-dim)"
            classList={{ "opacity-40": props.muted || props.volumeAutomated }}
          >
            <span class="w-12">Volume</span>
            <input
              aria-label="master volume"
              type="range"
              min="0"
              max="1.5"
              step="0.01"
              value={props.volume}
              onInput={(event) => props.onChangeVolume(Number(event.currentTarget.value))}
              onDblClick={() => props.onChangeVolume(1)}
              class="min-w-0 flex-1 accent-(--color-accent)"
            />
            <span class="w-8 text-right tabular">{volumeLabel()}</span>
          </label>

          <label
            class="mt-3 flex items-center gap-2 font-mono text-(--color-text-dim)"
            classList={{ "opacity-40": props.muted || props.panAutomated }}
          >
            <span class="w-12">Pan</span>
            <input
              aria-label="master pan"
              type="range"
              min="-1"
              max="1"
              step="0.01"
              value={props.pan}
              onInput={(event) => props.onChangePan(Number(event.currentTarget.value))}
              onDblClick={() => props.onChangePan(0)}
              class="min-w-0 flex-1 accent-(--color-accent)"
            />
            <span class="w-8 text-right tabular">{balanceLabel()}</span>
          </label>

          <p class="mt-3 border-t border-(--color-border) pt-2 text-[10px] leading-relaxed text-(--color-text-muted)">
            The mixer keeps these controls visible for continuous balancing.
          </p>
        </div>
      </Show>
    </div>
  );
}

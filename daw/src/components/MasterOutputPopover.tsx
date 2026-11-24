import { Show, createSignal, onCleanup, type JSX } from "solid-js";
import { closeOnEscape } from "../escapeDismiss";
import UiIcon from "./UiIcon";
import { formatGainDb, formatPan } from "../units";
import { openContextMenu } from "../contextMenu";
import { mixControlMenu } from "../mixControlMenu";
import CurveButton from "./CurveButton";
import PanSlider from "./PanSlider";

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
  /** The number of master effects that are switched on. */
  effectCount?: number;
  /** Open the master's effects in the Track panel. Without it the button is
   *  left out. */
  onOpenEffects?: () => void;
  /** Show the master volume curve, or start one. */
  onAutomateVolume?: () => void;
  /** Show the master pan curve, or start one. */
  onAutomatePan?: () => void;
}


export default function MasterOutputPopover(props: Props): JSX.Element {
  const [open, setOpen] = createSignal(false);
  let popoverRef: HTMLDivElement | undefined;

  function dismissOnOutsideClick(event: PointerEvent) {
    if (!open()) return;
    if (popoverRef && event.target instanceof Node && popoverRef.contains(event.target)) return;
    setOpen(false);
  }

  closeOnEscape(() => setOpen(false), open);

  window.addEventListener("pointerdown", dismissOnOutsideClick, true);
  onCleanup(() => window.removeEventListener("pointerdown", dismissOnOutsideClick, true));

  const volumeLabel = () => props.volumeAutomated ? "curve" : formatGainDb(props.volume);
  const balanceLabel = () => props.panAutomated ? "curve" : formatPan(props.pan);

  return (
    <div class="relative" ref={popoverRef}>
      <button
        class={props.compact
          ? "grid h-7 w-7 place-items-center rounded-md font-mono text-(--color-text-muted) transition-colors hover:bg-(--color-panel)/70 hover:text-(--color-text) focus-visible:outline focus-visible:outline-2 focus-visible:outline-(--color-accent)"
          : "h-9 px-2.5 rounded-md border bg-(--color-panel) font-mono tabular text-[10px] transition-colors hover:bg-(--color-panel-hi)"}
        classList={{
          "border-(--color-border) text-(--color-text-dim)": !props.muted && !open(),
          "border-(--color-accent) text-(--color-accent-bright)": open() && !props.muted,
          "border-(--color-danger-border) text-(--color-danger) bg-(--color-danger-tint)": props.muted,
        }}
        onClick={() => setOpen((current) => !current)}
        aria-label="master output controls"
        aria-expanded={open()}
        title="Master volume, pan and mute"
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
              class="toggle inline-flex min-h-8 items-center gap-1.5 px-2.5 rounded border border-(--color-border) font-mono text-[10px] uppercase tracking-wider"
              onClick={() => props.onToggleMute()}
              aria-pressed={props.muted}
            >
              <UiIcon name={props.muted ? "mute" : "volume"} size={13} />
              Mute
            </button>
          </div>

          <div
            class="mt-3 flex items-center gap-2 font-mono text-(--color-text-dim)"
            onContextMenu={(event) => openContextMenu(event, mixControlMenu({
              kind: "volume", owner: "Master", value: props.volume, max: 1.5, automated: props.volumeAutomated,
              onChange: props.onChangeVolume, onAutomate: props.onAutomateVolume,
            }))}
          >
            <span class="w-12">Volume</span>
            <input
              aria-label="master volume"
              type="range"
              min="0"
              max="1.5"
              step="0.01"
              value={props.volume}
              disabled={props.volumeAutomated}
              onInput={(event) => props.onChangeVolume(Number(event.currentTarget.value))}
              onDblClick={() => props.onChangeVolume(1)}
              class="min-w-0 flex-1 accent-(--color-accent)"
              classList={{ "opacity-40": props.muted || props.volumeAutomated }}
            />
            <span class="w-14 text-right tabular" classList={{ "text-(--color-accent-bright)": props.volumeAutomated }}>{volumeLabel()}</span>
            <Show when={props.onAutomateVolume}>
              <CurveButton subject="master volume" automated={props.volumeAutomated} onClick={() => { setOpen(false); props.onAutomateVolume!(); }} />
            </Show>
          </div>

          <div class="mt-3 flex items-center gap-2 font-mono text-(--color-text-dim)">
            <span class="w-12">Pan</span>
            <div class="min-w-0 flex-1" classList={{ "opacity-40": props.muted }}>
              <PanSlider value={props.pan} label="master pan" owner="Master" automated={props.panAutomated}
                onAutomate={props.onAutomatePan ? () => { setOpen(false); props.onAutomatePan!(); } : undefined}
                onChange={props.onChangePan} />
            </div>
            <span class="w-14 text-right tabular" classList={{ "text-(--color-accent-bright)": props.panAutomated }}>{balanceLabel()}</span>
            <Show when={props.onAutomatePan}>
              <CurveButton subject="master pan" automated={props.panAutomated} onClick={() => { setOpen(false); props.onAutomatePan!(); }} />
            </Show>
          </div>

          <Show when={props.onOpenEffects}>
            <div class="mt-3 border-t border-(--color-border) pt-2">
              <button
                class="chip-button hover:chip-button-hover font-mono text-[10px]"
                onClick={() => {
                  setOpen(false);
                  props.onOpenEffects!();
                }}
                title="Open the effects on the master in the Track panel"
              >
                Effects ({props.effectCount ?? 0})
              </button>
            </div>
          </Show>
        </div>
      </Show>
    </div>
  );
}

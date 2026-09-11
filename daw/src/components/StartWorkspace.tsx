import { For, createSignal, type JSX } from "solid-js";
import UiIcon from "./UiIcon";

interface Props {
  onAddInstrument: () => void;
  onAddSample: () => void;
  onAddDrums: () => void;
  onAddAudio: () => void;
  onOpenDsl: () => void;
  onOpen: () => void;
  onOpenDemo: () => void;
  onDropInstrument?: (expression: string) => void;
}

export default function StartWorkspace(props: Props): JSX.Element {
  const [hovering, setHovering] = createSignal(false);
  const actions = [
    { icon: "sound", name: "Add an instrument", run: props.onAddInstrument },
    { icon: "wave", name: "Add a sample", run: props.onAddSample },
    { icon: "grid", name: "Program drums", run: props.onAddDrums },
    { icon: "mic", name: "Record audio", run: props.onAddAudio },
    { icon: "code", name: "Write Lovelace", run: props.onOpenDsl },
  ];
  return <section class="flex-1 min-h-0 flex flex-col items-center justify-center gap-8 overflow-y-auto bg-(--color-bg) p-6 transition-colors" aria-label="Start workspace"
    classList={{ "bg-(--color-accent)/10": hovering() }}
    onDragOver={(e) => { if (props.onDropInstrument && e.dataTransfer?.types.includes("application/x-lovelace-instrument")) { e.preventDefault(); e.dataTransfer.dropEffect = "copy"; setHovering(true); } }}
    onDragLeave={(e) => { if (!e.currentTarget.contains(e.relatedTarget as Node)) setHovering(false); }}
    onDrop={(e) => { setHovering(false); const expression = e.dataTransfer?.getData("application/x-lovelace-instrument"); if (expression && props.onDropInstrument) { e.preventDefault(); props.onDropInstrument(expression); } }}>
    <div class="text-(--color-accent)/50" aria-hidden="true"><UiIcon name="sound" size={72}/></div>
    <div class="flex flex-wrap justify-center gap-3" role="toolbar" aria-label="Create music">
      <For each={actions}>{action => <button class="group relative flex h-16 w-16 items-center justify-center rounded-2xl border border-(--color-border) text-(--color-text-dim) transition-colors hover:border-(--color-accent)/50 hover:bg-(--color-accent)/10 hover:text-(--color-accent-bright) focus-visible:outline-2 focus-visible:outline-(--color-accent-bright)" onClick={action.run} aria-label={action.name} title={action.name}>
        <UiIcon name={action.icon} size={25}/>
        <span class="pointer-events-none absolute top-full mt-2 whitespace-nowrap text-[10px] opacity-0 group-hover:opacity-100 group-focus-visible:opacity-100">{action.name}</span>
      </button>}</For>
    </div>
    <div class="mt-4 flex gap-3">
      <button class="icon-button" onClick={props.onOpen} title="Open project, MIDI, or Lovelace…" aria-label="Open project, MIDI, or Lovelace…"><UiIcon name="folder"/></button>
      <button class="icon-button" onClick={props.onOpenDemo} title="Explore Copper Sunrise demo" aria-label="Explore Copper Sunrise demo"><UiIcon name="sparkle"/></button>
    </div>
  </section>;
}

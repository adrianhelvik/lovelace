import type { JSX } from "solid-js";

interface Props {
  onAddInstrument: () => void;
  onAddSample: () => void;
  onAddDrums: () => void;
  onAddAudio: () => void;
  onOpenDsl: () => void;
  onOpen: () => void;
  onOpenDemo: () => void;
}

/** Blank-project state. It asks for musical intent before exposing the full
 * arrangement, keeping the first sound close while preserving familiar Open
 * and an explicit route to the bundled demo. */
export default function StartWorkspace(props: Props): JSX.Element {
  return (
    <section
      class="flex-1 min-h-0 overflow-y-auto bg-(--color-bg) px-6 py-10"
      aria-labelledby="start-workspace-title"
    >
      <div class="mx-auto max-w-4xl min-h-full flex flex-col justify-center">
        <div class="max-w-2xl">
          <p class="text-xs font-semibold tracking-[0.16em] uppercase text-(--color-accent-bright)">
            Blank project
          </p>
          <h2
            id="start-workspace-title"
            class="mt-2 text-3xl font-semibold tracking-tight text-(--color-text)"
          >
            Make your first sound
          </h2>
          <p class="mt-3 text-sm leading-6 text-(--color-text-muted)">
            Begin with an instrument, bring in audio, or open something you
            already made. Tempo and routing can wait until the idea needs them.
          </p>
        </div>

        <div class="mt-8 grid grid-cols-1 md:grid-cols-3 gap-3">
          <button
            class="md:col-span-2 min-h-36 rounded-xl border-2 border-(--color-accent) bg-(--color-panel-hi) px-6 py-5 text-left hover:bg-(--color-surface) focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-(--color-accent-bright) transition-colors"
            onClick={props.onAddInstrument}
          >
            <span class="block text-lg font-semibold text-(--color-text)">
              Add an instrument
            </span>
            <span class="mt-2 block max-w-lg text-sm leading-5 text-(--color-text-muted)">
              Creates a one-bar clip, opens sound search, and puts note entry
              under your hands.
            </span>
            <span class="mt-5 inline-block text-xs font-semibold text-(--color-accent-bright)">
              Start composing →
            </span>
          </button>

          <button
            class="min-h-36 rounded-xl border border-(--color-border-strong) bg-(--color-surface) px-5 py-5 text-left hover:border-(--color-text-muted) hover:bg-(--color-panel-hi) focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-(--color-accent-bright) transition-colors"
            onClick={props.onAddSample}
          >
            <span class="block text-base font-semibold text-(--color-text)">
              Add a sample
            </span>
            <span class="mt-2 block text-sm leading-5 text-(--color-text-muted)">
              Choose a WAV and hear it from bar one. You can also drop audio
              onto this window.
            </span>
          </button>
        </div>

        <div class="mt-3 grid grid-cols-1 gap-3 sm:grid-cols-3">
          <button
            class="min-h-24 rounded-lg border border-(--color-border) bg-(--color-surface) px-4 py-3 text-left transition-colors hover:border-(--color-border-strong) hover:bg-(--color-panel-hi)"
            onClick={props.onAddDrums}
          >
            <span class="block text-sm font-semibold text-(--color-text)">
              Program drums
            </span>
            <span class="mt-1 block text-xs leading-4 text-(--color-text-muted)">
              Start with a one-bar kick voice and labelled step grid.
            </span>
          </button>
          <button
            class="min-h-24 rounded-lg border border-(--color-border) bg-(--color-surface) px-4 py-3 text-left transition-colors hover:border-(--color-border-strong) hover:bg-(--color-panel-hi)"
            onClick={props.onAddAudio}
          >
            <span class="block text-sm font-semibold text-(--color-text)">
              Record audio
            </span>
            <span class="mt-1 block text-xs leading-4 text-(--color-text-muted)">
              Creates an armed lane; check the input meter, then Record.
            </span>
          </button>
          <button
            class="min-h-24 rounded-lg border border-(--color-border) bg-(--color-surface) px-4 py-3 text-left transition-colors hover:border-(--color-border-strong) hover:bg-(--color-panel-hi)"
            onClick={props.onOpenDsl}
          >
            <span class="block text-sm font-semibold text-(--color-text)">
              Write Lovelace
            </span>
            <span class="mt-1 block text-xs leading-4 text-(--color-text-muted)">
              Starts a valid track and puts the source editor under your hands.
            </span>
          </button>
        </div>

        <div class="mt-4 flex flex-wrap items-center gap-2 text-xs">
          <button
            class="chip-button hover:chip-button-hover min-h-9 px-4"
            onClick={props.onOpen}
          >
            Open project, MIDI, or Lovelace…
          </button>
          <button
            class="chip-button hover:chip-button-hover min-h-9 px-4"
            onClick={props.onOpenDemo}
          >
            Explore Copper Sunrise demo
          </button>
          <span class="ml-auto text-(--color-text-muted)">
            Space plays · ? shows shortcuts
          </span>
        </div>
      </div>
    </section>
  );
}

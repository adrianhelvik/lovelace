import { For, Show, createMemo, createSignal, onCleanup, onMount, type JSX } from "solid-js";
import { closeOnEscape } from "../escapeDismiss";

interface Props {
  onClose: () => void;
}

const MOD = "⌘/Ctrl";

const SECTIONS: Array<{ title: string; items: Array<[string, string]> }> = [
  {
    title: "Transport",
    items: [
      ["Space", "Play / stop (stop rewinds to the start)"],
      ["Shift-Space", "Stop · seek to bar 0 · play (always plays from the top)"],
      ["Alt-Space", "Stop · seek to the loop region's start · play (else bar 0)"],
      ["P", "Pause / resume — hold the playhead in place (vs Space which rewinds)"],
      ["Esc", "Close or clear one thing at a time: motion panel → piano roll → mixer → open song → selected phrase → clip selection → track selection. With nothing left, stop."],
      ["L", "Toggle loop"],
      ["Shift-L", "Loop the selected clips. With no clips selected, turn the loop on or off."],
      ["Shift-I", "Set loop in-point to the playhead (creates a 1-bar region if none is set)"],
      ["Shift-O", "Set loop out-point to the playhead (creates a 1-bar region if none is set)"],
      ["M", "Mute selected clip(s) — else selected track(s) — else show/hide the mixer"],
      ["Shift-M", "Always toggle the mixer (skips the mute behaviour)"],
      ["⌘/Ctrl-Shift-M", "Master output mute — silence the bounce without losing the fader position"],
      ["S", "Solo selected track(s) (no-op without a track selection)"],
      ["Options ▾ → Follow playhead", "Scroll the arrangement to keep the playhead in view (also N)"],
    ],
  },
  {
    title: "Project",
    items: [
      [`${MOD}-N`, "New project"],
      [`${MOD}-O`, "Open project (or import a .mid file)"],
      [`${MOD}-S`, "Save"],
      [`${MOD}-Shift-S`, "Save as…"],
      [`${MOD}-B`, "Bounce to .wav"],
      ["Project menu → Export MIDI…", "Export to a Standard MIDI File"],
      [`${MOD}-Z`, "Undo"],
      [`${MOD}-Shift-Z / ${MOD}-Y`, "Redo"],
      ["?", "This help"],
      [`${MOD}-P`, "Project info — title / author / notes"],
      [`${MOD}-K`, "Find a command"],
      [`${MOD}-F / /`, "Find clip — fuzzy-jump to any clip in the session"],
      [`${MOD}-Shift-L`, "Show / hide the Lovelace source workspace"],
    ],
  },
  {
    title: "Arrangement",
    items: [
      [`${MOD}-Shift-T`, "Start an instrument sketch · add another track later"],
      ["click track header", "Select the track (shift = range · ⌘/Ctrl = toggle · Esc = clear)"],
      ["click / shift-click clip", "Select · add to selection"],
      [`${MOD}-A`, "Select all clips"],
      [`${MOD}-Shift-A`, "Invert the clip selection (everything except the current selection)"],
      [`${MOD}-D`, "Duplicate selected clip(s)"],
      [`${MOD}-C / ${MOD}-X`, "Copy / cut selected clip(s)"],
      [`${MOD}-V`, "Paste clip(s) at the playhead"],
      [`${MOD}-E`, "Split selected clip at the playhead"],
      [`${MOD}-J`, "Consolidate selected clips on a track into one"],
      [`${MOD}-G  ·  ${MOD}-Shift-G`, "Group selected tracks into a folder · ungroup the selected folder"],
      ["←/→  ·  ↑/↓", "Nudge selected clip(s) by the snap grid / to the adjacent track"],
      ["Tab  ·  Shift-Tab", "Step to the next / previous clip on the same track (wraps)"],
      ["Enter", "Open the selected clip in the piano roll (with a track selected: opens its earliest clip)"],
      ["G", "Goto bar — prompt for a bar number (e.g. 5 or 5.1) and seek"],
      ["K", "Toggle the metronome (Click)"],
      ["T", "Tap tempo — tap repeatedly to set the BPM"],
      ["N", "Toggle follow-playhead (auto-scroll during playback)"],
      ["Q  ·  Shift-Q  ·  Alt-Q", "Quantize the selected clips to 1/8 · 1/16 · 1/4 notes"],
      [`${MOD}-Shift-B`, "Toggle FX bypass on selected track(s) (or whole mix if none selected)"],
      ["Backspace / Delete", "Remove the selected clips. With no clips selected, remove the selected tracks."],
      ["F2", "Rename the selected clip (or the selected track when no clip is)"],
      [`${MOD}-I`, "Insert blank time the length of the loop region at its start (ripple)"],
      [`${MOD}-Shift-D`, "Duplicate the loop region's content (push later material right)"],
      [`${MOD}-Shift-Backspace`, "Delete the loop region's bars and close the gap"],
      [`${MOD}-= / ${MOD}-- / ${MOD}-0`, "Zoom in / out / reset"],
      [`${MOD}-Wheel`, "Smooth zoom the arrangement timeline"],
      ["F", "Zoom horizontally to fit the whole arrangement"],
      ["Z", "Zoom horizontally to fit the current selection (clips → tracks)"],
      ["C", "Centre the arrangement on the playhead"],
      ["middle-click + drag", "Pan the arrangement viewport (hand tool)"],
      ["click ruler", "Seek · drag the ruler to set a loop region"],
      ["Options ▾ → Loop region", "This bar · Whole song · ← bar · bar → · Half · Double · Snap · Clear"],
      ["right-click ruler", "Add a marker · ripple-edit the loop region (insert / duplicate / delete time)"],
      ["1 … 9  ·  0", "Jump to the Nth marker (0 = 10th)"],
      ["Alt-← / Alt-→", "Jump to the previous / next marker"],
      ["B", "Drop a marker at the playhead bar"],
      ["A", "Audition the selected clip — seek to its start and play"],
      ["Home  ·  R", "Rewind — seek to song start (bar 0)"],
      ["End", "Seek to song end"],
      ["[ / ]", "Seek to the selected clip's start / end (multi: earliest / latest)"],
      [", / .", "Nudge the playhead one bar earlier / later"],
      ["double-click clip", "Open the piano roll"],
      ["right-click clip", "Context menu — edit · dup · split · trim · slice · copy · colour · fades · crossfade · mute · loop · delete"],
      ["drag clip / right edge", "Move (selection moves together) / resize"],
      ["Alt-drag clip", "Free move/resize — bypasses both magnetic snap and the grid"],
      ["right-click empty lane", "Create clip · paste · ripple-edit the loop region · add marker"],
      ["Clip grid", "Off · 1 bar · 1/2 bar · 1/4 bar · 1/8 bar · 1/16 bar"],
    ],
  },
  {
    title: "Piano roll",
    items: [
      ["click empty grid", "Add a note (in Step mode: a fixed one-cell note)"],
      ["⚙ → Entry → Step  ·  ⚙ → View → Drum lanes", "Click cells to toggle fixed-length notes · show drum names on the rows (turns on Step)"],
      ["drag in Step mode", "Paint cells along the path (add or remove — locked to the first cell's state)"],
      ["middle-click + drag", "Pan the piano-roll viewport (hand tool)"],
      [`${MOD}-wheel / pinch`, "Zoom the grid around the cursor (shares the arrangement's zoom level)"],
      ["right-click piano-keys row", "Per-pitch menu — Select / Mute / Fill 1/4·1/8·1/16·1/32 / Clear"],
      ["click ruler", "Move the playhead"],
      ["drag note / right edge", "Move / resize (a selection moves together)"],
      ["⌥-drag note", "Copy the selected notes and drag the copies"],
      ["… while dragging: Shift", "Lock pitch (horizontal only)"],
      ["… while dragging: ⌘/Ctrl", "Lock time (vertical only)"],
      ["… ⌥ pressed mid-drag", "Fine grid while held — move / resize at 16× the visible grid"],
      ["right-click note", "Context menu — mute · select-on-pitch · ratchet ×2…×8 · delete (acts on the selection)"],
      [`${MOD}-drag / Shift-drag grid`, "Rubber-band select — fresh selection / add to the selection"],
      ["Shift-click note", "Toggle the note in / out of the selection"],
      [`${MOD}-A`, "Select all notes"],
      [`${MOD}-C / ${MOD}-X / ${MOD}-V`, "Copy / cut / paste notes"],
      [`${MOD}-D`, "Duplicate selected notes (offset by their span)"],
      ["←/→", "Nudge selection by one grid cell"],
      ["↑/↓", "Transpose selection by one scale degree (semitone with scale off)"],
      ["⇧↑/↓ · ⌥↑/↓", "Transpose by octave · by chromatic semitone"],
      ["Backspace / Delete", "Delete selection"],
      ["M", "Mute / un-mute the note selection (toggles)"],
      ["1 … 9  ·  0", "Set selection velocity — 1=10%, 5=50%, 9=90%, 0=100%"],
      ["Alt-wheel on a note", "Fine-adjust velocity ±5% (Shift = ±10%; fans across a multi-selection)"],
      ["Q", "Quantize the selection (or all notes when nothing's selected)"],
      ["H", "Toggle ghost notes (faint other-clips overlay)"],
      ["Tab / Shift-Tab", "Step to the next / previous clip on this track without leaving the piano roll"],
      ["⚙ → Note tools", "Quantize · Humanize · Legato · Strum · Join · Reverse · Invert · Length · Velocity · Chop · Roll · Arpeggiate"],
      ["drag velocity bar", "Set a note's velocity (Shift-drag = ramp across notes)"],
      ["Ghost notes", "Faint notes from other clips show the surrounding arrangement"],
      ["⚙ → Key & scale", "Highlight the rows in the scale. New and dragged notes snap to it."],
      ["⚙ → View → Pitch-class colours", "Colour notes by pitch: every C one colour, every C♯ another"],
      ["⚙ → Key & scale → Chord stamp", "Each click adds the whole chord, rooted on that row"],
      ["Colour swatch", "Pick a clip colour (overrides the track colour)"],
      ["Clip settings → T", "Transpose the clip in semitones without changing its notes (double-click resets)"],
      ["Clip settings → G", "Clip volume in dB, at most 0 dB (double-click resets)"],
      ["Clip settings → F", "Fade-in and fade-out in beats. Lowers note velocities at the edges (double-click clears)."],
      ["Loop", "Tile the clip's content to fill its length (also ⟳ on the clip)"],
    ],
  },
  {
    title: "Tracks",
    items: [
      ["right-click header", "Track context menu (mute · solo · move · dup · group · automation · remove)"],
      ["Alt-click S (solo)", "Solo only this track (clear other solos)"],
      ["track header → ⋯", "Move · duplicate · group · configure · remove"],
      ["Sound name · effects icon", "Edit the track sound · open the track effects"],
      [`${MOD}-G  ·  ${MOD}-Shift-G`, "Group selected tracks into a folder · ungroup the selected folder"],
      ["folder caret ▾/▸", "Show / hide the folder's member tracks (folder M/S/volume fold into them)"],
      ["right-click header → Show … automation", "Edit a volume / pan / fx-param curve on the lane (click = add point, drag = move, right-click point = delete)"],
      ["effect rack param → ⌇", "Automate an effect parameter — opens a curve on the track lane"],
      ["meter (right edge)", "Per-track output level during playback (also in the mixer)"],
      ["right-click header → Set track delay…", "Per-track timing offset in ms (-ve = earlier, +ve = later)"],
    ],
  },
  {
    title: "Browser & library",
    items: [
      ["Shift-B  ·  Sounds button", "Show or hide the sound browser"],
      ["Browser search → ↓", "Filter, focus, and audition the first instrument or effect result"],
      ["Enter again / Esc", "Commit the auditioned choice / cancel without changing the project"],
      ["Sound name (track header)", "Edit the track sound or pick a preset"],
      ["Effect ON  ·  Bypass chain", "Turn one effect on or off · bypass every effect on the track (the effects stay)"],
      ["Effect rack ↑ / ↓ / ✕", "Reorder · remove an effect"],
      ["Track list (sound browser)", "The track the next sound goes to, or a new phrase"],
      ["drag tile → track header", "Apply instrument / append effect to that track"],
      ["drag mixer strip name", "Reorder the strip — an accent line shows the drop position"],
      ["drop .wav from Finder", "Import as an audio phrase or clip where it is dropped: the canvas, a song or a track"],
      ["drop .mid from Finder", "Import as a phrase where it is dropped: the canvas, a song or a track"],
    ],
  },
];

export default function ShortcutsOverlay(props: Props): JSX.Element {
  const [query, setQuery] = createSignal("");
  const [category, setCategory] = createSignal<string | null>(null);
  const visibleSections = createMemo(() => {
    const terms = query().toLocaleLowerCase().trim().split(/\s+/).filter(Boolean);
    return SECTIONS.filter((section) => category() === null || category() === section.title)
      .map((section) => ({
        ...section,
        items: section.items.filter(([keys, description]) =>
          terms.every((term) => `${section.title} ${keys} ${description}`.toLocaleLowerCase().includes(term))),
      }))
      .filter((section) => section.items.length > 0);
  });
  const resultCount = createMemo(() => visibleSections().reduce((total, section) => total + section.items.length, 0));
  let searchInput!: HTMLInputElement;
  let dialog!: HTMLDivElement;
  let previousFocus: HTMLElement | null = null;

  // The dialog's own key handler covers Escape while focus is inside it.
  closeOnEscape(() => props.onClose());
  function onKeyDown(e: KeyboardEvent) {
    e.stopPropagation();
    if (e.key === "Escape") {
      e.preventDefault();
      props.onClose();
    } else if (e.key === "Tab") {
      const focusable = Array.from(dialog.querySelectorAll<HTMLElement>("button, input"));
      const first = focusable[0];
      const last = focusable[focusable.length - 1];
      if (e.shiftKey && document.activeElement === first) {
        e.preventDefault();
        last?.focus();
      } else if (!e.shiftKey && document.activeElement === last) {
        e.preventDefault();
        first?.focus();
      }
    }
  }
  onMount(() => {
    previousFocus = document.activeElement as HTMLElement | null;
    searchInput.focus();
    onCleanup(() => previousFocus?.isConnected && previousFocus.focus());
  });

  return (
    <div
      class="absolute inset-0 z-50 flex items-center justify-center bg-black/50 backdrop-blur-sm p-4"
      onPointerDown={(event) => { if (event.target === event.currentTarget) props.onClose(); }}
      role="dialog"
      aria-modal="true"
      aria-labelledby="shortcuts-title"
      onKeyDown={onKeyDown}
    >
      <div
        ref={dialog}
        class="w-full max-w-[760px] max-h-[90vh] flex flex-col bg-(--color-surface) rounded-lg border border-(--color-border-strong) shadow-2xl overflow-hidden"
      >
        <header class="flex items-center gap-3 px-5 py-3 border-b border-(--color-border) shrink-0">
          <div>
            <h2 id="shortcuts-title" class="text-sm font-semibold">Keyboard shortcuts</h2>
            <p class="text-[11px] text-(--color-text-muted)">Find an action, then get back to your music.</p>
          </div>
          <button
            class="ml-auto chip-button hover:chip-button-hover"
            onClick={props.onClose}
            aria-label="Close shortcuts"
          >
            Close <kbd class="ml-2 text-[10px] text-(--color-text-muted)">Esc</kbd>
          </button>
        </header>
        <div class="shrink-0 border-b border-(--color-border) px-5 py-3">
          <label for="shortcut-search" class="sr-only">Search shortcuts</label>
          <input
            ref={searchInput}
            id="shortcut-search"
            type="search"
            value={query()}
            onInput={(event) => setQuery(event.currentTarget.value)}
            placeholder="Search actions or keys, e.g. quantize or Shift-Space"
            class="w-full rounded-md border border-(--color-border-strong) bg-(--color-bg) px-3 py-2 text-xs text-(--color-text) outline-none placeholder:text-(--color-text-muted) focus:border-(--color-accent-bright)"
          />
          <div class="mt-3 flex flex-wrap items-center gap-1.5" role="group" aria-label="Shortcut category">
            <button class="rounded px-2.5 py-1 text-[11px] focus-visible:outline focus-visible:outline-2 focus-visible:outline-(--color-accent-bright)" classList={{ "bg-(--color-accent)/20 text-(--color-accent-bright)": category() === null, "text-(--color-text-dim) hover:bg-(--color-panel)": category() !== null }} aria-pressed={category() === null} onClick={() => setCategory(null)}>All</button>
            <For each={SECTIONS}>{(section) => (
              <button class="rounded px-2.5 py-1 text-[11px] focus-visible:outline focus-visible:outline-2 focus-visible:outline-(--color-accent-bright)" classList={{ "bg-(--color-accent)/20 text-(--color-accent-bright)": category() === section.title, "text-(--color-text-dim) hover:bg-(--color-panel)": category() !== section.title }} aria-pressed={category() === section.title} onClick={() => setCategory(section.title)}>{section.title}</button>
            )}</For>
          </div>
        </div>
        <div class="flex-1 min-h-0 overflow-y-auto p-5">
          <p role="status" class="mb-4 text-[11px] text-(--color-text-muted)">{resultCount()} {resultCount() === 1 ? "shortcut" : "shortcuts"}</p>
          <Show when={resultCount() === 0}>
            <div class="rounded-md border border-(--color-border) bg-(--color-panel)/30 px-4 py-8 text-center text-xs text-(--color-text-dim)">
              <p>No shortcuts match. Try a different action or key.</p>
              <button class="mt-3 rounded border border-(--color-border-strong) px-3 py-1.5 text-(--color-text) hover:bg-(--color-panel) focus-visible:outline focus-visible:outline-2 focus-visible:outline-(--color-accent-bright)" onClick={() => { setQuery(""); setCategory(null); searchInput.focus(); }}>Clear search and filter</button>
            </div>
          </Show>
          <div class="grid grid-cols-1 gap-x-8 gap-y-5 sm:grid-cols-2">
          <For each={visibleSections()}>
            {(section) => (
              <div>
                <h3 class="text-[11px] uppercase tracking-wider text-(--color-text-muted) mb-2">
                  {section.title}
                </h3>
                <dl class="space-y-1">
                  <For each={section.items}>
                    {([keys, desc]) => (
                      <div class="flex flex-col gap-0.5 border-b border-(--color-border) py-1.5 text-xs last:border-b-0">
                        <dt class="font-mono text-(--color-text)">{keys}</dt>
                        <dd class="leading-relaxed text-(--color-text-dim)">{desc}</dd>
                      </div>
                    )}
                  </For>
                </dl>
              </div>
            )}
          </For>
          </div>
        </div>
      </div>
    </div>
  );
}

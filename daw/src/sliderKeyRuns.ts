// One undo step for a run of key presses on one slider.

/** The keys that move a slider. */
const STEP_KEYS = new Set(["ArrowLeft", "ArrowRight", "ArrowUp", "ArrowDown", "PageUp", "PageDown", "Home", "End"]);

/** The pause, in milliseconds, that ends a run of presses. */
export const KEY_RUN_IDLE_MS = 1000;

const isSlider = (target: EventTarget | null): target is HTMLElement =>
  target instanceof HTMLElement
  && ((target instanceof HTMLInputElement && target.type === "range") || target.getAttribute("role") === "slider");

/**
 * Makes each run of key presses on one slider one undo step. The first press
 * opens a step, and the step closes after a pause, when focus leaves the
 * slider, or when another slider gets a press. Returns a function that stops
 * listening.
 */
export function listenForSliderKeyRuns(
  target: Window,
  steps: { openStep: () => void; closeStep: () => void; stepOpen: () => boolean },
  idleMs = KEY_RUN_IDLE_MS,
): () => void {
  let slider: HTMLElement | null = null;
  let owned = false;
  let timer: ReturnType<typeof setTimeout> | undefined;
  const end = () => {
    clearTimeout(timer);
    slider?.removeEventListener("blur", end);
    slider = null;
    if (owned) { owned = false; steps.closeStep(); }
  };
  const onKeyDown = (event: KeyboardEvent) => {
    if (!STEP_KEYS.has(event.key) || !isSlider(event.target) || event.metaKey || event.ctrlKey) return;
    if (slider !== event.target) {
      end();
      slider = event.target;
      slider.addEventListener("blur", end);
      if (!steps.stepOpen()) { steps.openStep(); owned = true; }
    }
    clearTimeout(timer);
    timer = setTimeout(end, idleMs);
  };
  target.addEventListener("keydown", onKeyDown, true);
  return () => { target.removeEventListener("keydown", onKeyDown, true); end(); };
}

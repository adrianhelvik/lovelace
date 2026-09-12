export interface SplitResizeDependencies {
  getHeight: () => number;
  setHeight: (height: number) => void;
  getBounds: () => { min: number; max: number };
  keyboardStep?: number;
}

export interface SplitResizeController {
  begin: (event: PointerEvent) => void;
  keydown: (event: KeyboardEvent) => void;
  dispose: () => void;
}

/** Owns one horizontal separator gesture, including rollback on interruption. */
export function createSplitResizeController(deps: SplitResizeDependencies): SplitResizeController {
  let cleanup: (() => void) | undefined;
  let rollback: (() => void) | undefined;

  const clamp = (height: number) => {
    const { min, max } = deps.getBounds();
    return Math.max(min, Math.min(Math.max(min, max), height));
  };

  function finish(commit: boolean) {
    const restore = rollback;
    cleanup?.();
    cleanup = undefined;
    rollback = undefined;
    if (!commit) restore?.();
  }

  return {
    begin(event) {
      if (event.button !== 0) return;
      event.preventDefault();
      finish(false);
      const owner = (event.currentTarget as HTMLElement).ownerDocument.defaultView!;
      const pointerId = event.pointerId;
      const startY = event.clientY;
      const startHeight = deps.getHeight();
      rollback = () => deps.setHeight(startHeight);
      const move = (next: PointerEvent) => {
        if (next.pointerId !== pointerId) return;
        deps.setHeight(clamp(startHeight + startY - next.clientY));
      };
      const up = (next: PointerEvent) => { if (next.pointerId === pointerId) finish(true); };
      const cancelPointer = (next: PointerEvent) => { if (next.pointerId === pointerId) finish(false); };
      const key = (next: KeyboardEvent) => {
        if (next.key !== "Escape") return;
        next.preventDefault(); next.stopImmediatePropagation(); finish(false);
      };
      const cancel = () => finish(false);
      cleanup = () => {
        owner.removeEventListener("pointermove", move);
        owner.removeEventListener("pointerup", up);
        owner.removeEventListener("pointercancel", cancelPointer);
        owner.removeEventListener("keydown", key, true);
        owner.removeEventListener("blur", cancel);
      };
      owner.addEventListener("pointermove", move);
      owner.addEventListener("pointerup", up);
      owner.addEventListener("pointercancel", cancelPointer);
      owner.addEventListener("keydown", key, true);
      owner.addEventListener("blur", cancel);
    },
    keydown(event) {
      if (event.key !== "ArrowUp" && event.key !== "ArrowDown") return;
      event.preventDefault();
      const delta = (deps.keyboardStep ?? 24) * (event.key === "ArrowUp" ? 1 : -1);
      deps.setHeight(clamp(deps.getHeight() + delta));
    },
    dispose() { finish(false); },
  };
}

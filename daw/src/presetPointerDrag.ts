/** A sound dragged out of a picker with the pointer, onto the canvas or a
 *  lane behind it. The picker turns see-through while the drag lasts, so the
 *  place under the pointer can take the drop. A press that moves less than
 *  `MOVE_PX` stays a click. */
export interface PresetPointerDrag {
  /** Call from the row's pointerdown. */
  start(event: PointerEvent, preset: { expression: string; name: string }): void;
  /** Ends a drag in progress, as on unmount. */
  dispose(): void;
}

const MOVE_PX = 6;

export function createPresetPointerDrag(options: {
  /** Returns true when the drop was taken and the picker should close. */
  onDrop: (preset: { expression: string; name: string }, clientX: number, clientY: number) => boolean | void;
  onDragging: (dragging: boolean) => void;
  onTaken: () => void;
}): PresetPointerDrag {
  let cancel: (() => void) | undefined;
  let clearClickGuard: (() => void) | undefined;

  function start(event: PointerEvent, preset: { expression: string; name: string }) {
    if (event.button !== 0 || !event.isPrimary) return;
    cancel?.();
    clearClickGuard?.();
    const owner = (event.currentTarget as HTMLElement).ownerDocument.defaultView;
    if (!owner) return;
    const pointerId = event.pointerId;
    const startX = event.clientX;
    const startY = event.clientY;
    let moved = false;
    const cleanup = () => {
      owner.removeEventListener("pointermove", move);
      owner.removeEventListener("pointerup", up);
      owner.removeEventListener("pointercancel", abort);
      owner.removeEventListener("blur", abort);
      owner.removeEventListener("keydown", key);
      cancel = undefined;
      options.onDragging(false);
    };
    // The click that ends a drag must not also pick the row.
    const guardClick = () => {
      const swallow = (click: MouseEvent) => {
        click.preventDefault();
        click.stopImmediatePropagation();
        clearClickGuard?.();
      };
      const timer = owner.setTimeout(() => clearClickGuard?.(), 250);
      owner.addEventListener("click", swallow, true);
      clearClickGuard = () => {
        owner.clearTimeout(timer);
        owner.removeEventListener("click", swallow, true);
        clearClickGuard = undefined;
      };
    };
    const move = (next: PointerEvent) => {
      if (next.pointerId !== pointerId) return;
      if (!moved && Math.hypot(next.clientX - startX, next.clientY - startY) >= MOVE_PX) {
        moved = true;
        options.onDragging(true);
      }
      if (moved) next.preventDefault();
    };
    const up = (next: PointerEvent) => {
      if (next.pointerId !== pointerId) return;
      if (moved) {
        next.preventDefault();
        guardClick();
        // The picker stays see-through while the drop target is found.
        const taken = options.onDrop({ expression: preset.expression, name: preset.name }, next.clientX, next.clientY);
        cleanup();
        if (taken) options.onTaken();
      } else cleanup();
    };
    const abort = () => { if (moved) guardClick(); cleanup(); };
    const key = (next: KeyboardEvent) => { if (next.key === "Escape") abort(); };
    cancel = cleanup;
    owner.addEventListener("pointermove", move, { passive: false });
    owner.addEventListener("pointerup", up);
    owner.addEventListener("pointercancel", abort);
    owner.addEventListener("blur", abort);
    owner.addEventListener("keydown", key);
  }

  return {
    start,
    dispose() {
      cancel?.();
      clearClickGuard?.();
    },
  };
}

/** Pointer travel (px) before a right-button press becomes a sweep. Below it,
 *  the press is a right-click, so a trackpad wobble opens the menu. */
const SWEEP_THRESHOLD_PX = 12;

/** A right-button sweep stages placement deletion, then commits once on release.
 *  Each clip it crosses gets a red outline, and a hint by the pointer says how
 *  many clips release deletes. */
export function installArrangementErase(root: HTMLElement, options: {
  canErase: (id: number) => boolean;
  remove: (ids: ReadonlySet<number>) => void;
  menu: (target: Element, event: MouseEvent) => void;
  viewport?: () => DOMRect;
}) {
  const owner = root.ownerDocument.defaultView!;
  let cancel: (() => void) | undefined;
  let suppressMenu = false;
  const context = (event: MouseEvent) => {
    if (!suppressMenu) return;
    event.preventDefault();
    event.stopImmediatePropagation();
  };
  const down = (event: PointerEvent) => {
    suppressMenu = false;
    const controlClick = event.button === 0 && event.ctrlKey;
    if ((event.button !== 2 && !controlClick) || !(event.target instanceof Element)) return;
    const target = event.target;
    if (!target.closest('[data-track-lane],[data-arrangement-empty]') || target.closest('button,input,select,[data-automation-active]')) return;
    cancel?.();
    suppressMenu = true;
    event.preventDefault();
    event.stopImmediatePropagation();
    const start = { x: event.clientX, y: event.clientY };
    let previous = start;
    let swept = false;
    const erased = new Map<HTMLElement, { outline: string; opacity: string }>();
    const ids = new Set<number>();
    const hint = root.ownerDocument.createElement('div');
    hint.setAttribute('role', 'status');
    hint.style.cssText = 'position:fixed;z-index:60;pointer-events:none;padding:2px 6px;border-radius:4px;font-size:11px;'
      + 'background:var(--color-danger-tint);color:var(--color-danger);border:1px solid var(--color-danger-border)';
    const showHint = (at: { x: number; y: number }) => {
      hint.textContent = ids.size === 0 ? 'Sweep over clips to delete them' : `Release to delete ${ids.size} clip${ids.size === 1 ? '' : 's'} · Esc cancels`;
      hint.style.left = `${at.x + 14}px`;
      hint.style.top = `${at.y + 14}px`;
      if (!hint.isConnected) root.ownerDocument.body.append(hint);
    };
    const sweep = (next: { x: number; y: number }) => {
      const viewport = options.viewport?.();
      for (const element of root.querySelectorAll<HTMLElement>('[data-clip-id]')) {
        const id = Number(element.dataset.clipId);
        if (ids.has(id) || !options.canErase(id)) continue;
        let rect = element.getBoundingClientRect();
        if (viewport) {
          const left = Math.max(rect.left, viewport.left);
          const top = Math.max(rect.top, viewport.top);
          rect = new DOMRect(
            left, top,
            Math.max(0, Math.min(rect.right, viewport.right) - left),
            Math.max(0, Math.min(rect.bottom, viewport.bottom) - top),
          );
        }
        if (!segmentHitsRect(previous, next, rect)) continue;
        ids.add(id);
        erased.set(element, { outline: element.style.outline, opacity: element.style.opacity });
        element.setAttribute('data-erase-pending', '');
        element.style.outline = '2px solid var(--color-danger)';
        element.style.opacity = '0.45';
      }
      previous = next;
      showHint(next);
    };
    const move = (next: PointerEvent) => {
      if (next.pointerId !== event.pointerId) return;
      if (!(next.buttons & (controlClick ? 1 : 2))) {
        cleanup();
        return;
      }
      if (!swept && Math.hypot(next.clientX - start.x, next.clientY - start.y) < SWEEP_THRESHOLD_PX) return;
      swept = true;
      next.preventDefault();
      sweep({ x: next.clientX, y: next.clientY });
    };
    const cleanup = () => {
      owner.removeEventListener('pointermove', move, true);
      owner.removeEventListener('pointerup', up, true);
      owner.removeEventListener('pointercancel', abort, true);
      owner.removeEventListener('blur', cleanup);
      owner.removeEventListener('keydown', key, true);
      erased.forEach((style, element) => {
        element.removeAttribute('data-erase-pending');
        element.style.outline = style.outline;
        element.style.opacity = style.opacity;
      });
      hint.remove();
      cancel = undefined;
    };
    const up = (next: PointerEvent) => {
      if (next.pointerId !== event.pointerId || next.button !== event.button) return;
      next.preventDefault();
      next.stopImmediatePropagation();
      swept ||= Math.hypot(next.clientX - start.x, next.clientY - start.y) >= SWEEP_THRESHOLD_PX;
      if (swept) sweep({ x: next.clientX, y: next.clientY });
      cleanup();
      if (swept) {
        if (ids.size > 0) options.remove(ids);
      } else {
        options.menu(target, next);
      }
    };
    const abort = (next: PointerEvent) => {
      if (next.pointerId === event.pointerId) cleanup();
    };
    const key = (next: KeyboardEvent) => {
      if (next.key !== 'Escape') return;
      next.preventDefault();
      next.stopImmediatePropagation();
      cleanup();
    };
    cancel = cleanup;
    owner.addEventListener('pointermove', move, true);
    owner.addEventListener('pointerup', up, true);
    owner.addEventListener('pointercancel', abort, true);
    owner.addEventListener('blur', cleanup);
    owner.addEventListener('keydown', key, true);
  };
  root.addEventListener('pointerdown', down, true);
  root.addEventListener('contextmenu', context, true);
  return () => {
    cancel?.();
    root.removeEventListener('pointerdown', down, true);
    root.removeEventListener('contextmenu', context, true);
  };
}

function segmentHitsRect(a: { x: number; y: number }, b: { x: number; y: number }, rect: DOMRect) {
  if (rect.width <= 0 || rect.height <= 0) return false;
  let lo = 0;
  let hi = 1;
  const axes: Array<[start: number, delta: number, min: number, max: number]> = [
    [a.x, b.x - a.x, rect.left, rect.right],
    [a.y, b.y - a.y, rect.top, rect.bottom],
  ];
  for (const [start, delta, min, max] of axes) {
    if (delta === 0) {
      if (start < min || start > max) return false;
      continue;
    }
    const t1 = (min - start) / delta;
    const t2 = (max - start) / delta;
    lo = Math.max(lo, Math.min(t1, t2));
    hi = Math.min(hi, Math.max(t1, t2));
    if (lo > hi) return false;
  }
  return true;
}

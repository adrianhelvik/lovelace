/** A right-button sweep stages placement deletion, then commits once on release. */
export function installArrangementErase(root: HTMLElement, options: {
  canErase: (id: number) => boolean;
  remove: (ids: ReadonlySet<number>) => void;
  menu: (target: Element, event: MouseEvent) => void;
}) {
  const owner = root.ownerDocument.defaultView!;
  let cancel: (() => void) | undefined;
  let suppressMenu = false;
  const context = (event: MouseEvent) => {
    if (!suppressMenu) return;
    event.preventDefault(); event.stopImmediatePropagation();
  };
  const down = (event: PointerEvent) => {
    suppressMenu = false;
    if (event.button !== 2 || !(event.target instanceof Element)) return;
    const target = event.target;
    if (!target.closest('[data-track-lane],[data-arrangement-empty]') || target.closest('button,input,select,[data-automation-active]')) return;
    cancel?.(); suppressMenu = true;
    event.preventDefault(); event.stopImmediatePropagation();
    const start = { x: event.clientX, y: event.clientY };
    let previous = start;
    let swept = false;
    const erased = new Map<HTMLElement, string>();
    const ids = new Set<number>();
    const sweep = (next: { x: number; y: number }) => {
      for (const element of root.querySelectorAll<HTMLElement>('[data-clip-id]')) {
        const id = Number(element.dataset.clipId);
        if (ids.has(id) || !options.canErase(id)) continue;
        const rect = element.getBoundingClientRect();
        if (!segmentHitsRect(previous, next, rect)) continue;
        ids.add(id); erased.set(element, element.style.opacity); element.style.opacity = '0';
      }
      previous = next;
    };
    const move = (next: PointerEvent) => {
      if (next.pointerId !== event.pointerId) return;
      if (!(next.buttons & 2)) { cleanup(); return; }
      if (!swept && Math.hypot(next.clientX - start.x, next.clientY - start.y) < 4) return;
      swept = true; next.preventDefault();
      sweep({ x: next.clientX, y: next.clientY });
    };
    const cleanup = () => {
      owner.removeEventListener('pointermove', move, true);
      owner.removeEventListener('pointerup', up, true);
      owner.removeEventListener('pointercancel', abort, true);
      owner.removeEventListener('blur', cleanup);
      owner.removeEventListener('keydown', key, true);
      erased.forEach((opacity, element) => element.style.opacity = opacity);
      cancel = undefined;
    };
    const up = (next: PointerEvent) => {
      if (next.pointerId !== event.pointerId || next.button !== 2) return;
      next.preventDefault(); next.stopImmediatePropagation();
      if (swept) sweep({ x: next.clientX, y: next.clientY });
      cleanup();
      if (swept) options.remove(ids);
      else options.menu(target, next);
    };
    const abort = (next: PointerEvent) => { if (next.pointerId === event.pointerId) cleanup(); };
    const key = (next: KeyboardEvent) => { if (next.key === 'Escape') { next.preventDefault(); cleanup(); } };
    cancel = cleanup;
    owner.addEventListener('pointermove', move, true);
    owner.addEventListener('pointerup', up, true);
    owner.addEventListener('pointercancel', abort, true);
    owner.addEventListener('blur', cleanup);
    owner.addEventListener('keydown', key, true);
  };
  root.addEventListener('pointerdown', down, true);
  root.addEventListener('contextmenu', context, true);
  return () => { cancel?.(); root.removeEventListener('pointerdown', down, true); root.removeEventListener('contextmenu', context, true); };
}

function segmentHitsRect(a: { x: number; y: number }, b: { x: number; y: number }, rect: DOMRect) {
  if (rect.width <= 0 || rect.height <= 0) return false;
  let lo = 0, hi = 1;
  for (const [start, delta, min, max] of [[a.x, b.x-a.x, rect.left, rect.right], [a.y, b.y-a.y, rect.top, rect.bottom]]) {
    if (delta === 0) { if (start < min || start > max) return false; continue; }
    const t1 = (min-start)/delta, t2 = (max-start)/delta;
    lo = Math.max(lo, Math.min(t1,t2)); hi = Math.min(hi, Math.max(t1,t2));
    if (lo > hi) return false;
  }
  return true;
}

// @vitest-environment jsdom
import { afterEach, expect, it, vi } from 'vitest';
import { installArrangementErase } from './arrangementErase';
let dispose: (() => void) | undefined;
afterEach(() => { dispose?.(); document.body.innerHTML = ''; });
function setup(viewport?: () => DOMRect) {
  const root = document.createElement('div');
  root.innerHTML = '<div data-track-lane="1"><div data-clip-id="1"></div><div data-clip-id="2"></div><div data-clip-id="3"></div></div>';
  document.body.append(root);
  const clips = [...root.querySelectorAll<HTMLElement>('[data-clip-id]')];
  clips.forEach((clip, i) => vi.spyOn(clip, 'getBoundingClientRect').mockReturnValue(new DOMRect(i * 40, 0, 30, 30)));
  const remove = vi.fn(), menu = vi.fn();
  dispose = installArrangementErase(root, { canErase: id => id !== 2, remove, menu, viewport });
  return { root, clips, remove, menu };
}
function pointer(target: EventTarget, type: string, x: number, extra = {}) {
  const event = new MouseEvent(type, { bubbles: true, cancelable: true, button: 2, buttons: type === 'pointerup' ? 0 : 2, clientX: x, clientY: 15, ...extra });
  Object.defineProperty(event, 'pointerId', { value: 1 });
  target.dispatchEvent(event);
}
it('sweeps across clips between events, skips locks and commits once', () => {
  const { clips, remove, menu } = setup();
  pointer(clips[0]!, 'pointerdown', 10);
  pointer(window, 'pointermove', 105);
  expect(clips.map(c => c.hasAttribute('data-erase-pending'))).toEqual([true, false, true]);
  expect(remove).not.toHaveBeenCalled();
  pointer(window, 'pointerup', 105);
  expect(remove).toHaveBeenCalledExactlyOnceWith(new Set([1, 3]));
  expect(menu).not.toHaveBeenCalled();
  expect(clips[0]!.hasAttribute('data-erase-pending')).toBe(false);
});
it('keeps the clips it will delete in view and says what release does', () => {
  const { clips } = setup();
  pointer(clips[0]!, 'pointerdown', 10);
  pointer(window, 'pointermove', 105);
  expect(clips[0]!.style.opacity).not.toBe('0');
  expect(clips[0]?.style.outline).toContain('var(--color-danger)');
  expect(document.body.textContent).toContain('Release to delete 2 clips');
  pointer(window, 'pointerup', 105);
  expect(clips[0]!.style.outline).toBe('');
  expect(document.body.textContent).not.toContain('Release to delete');
});
it('treats a small wobble during a right-click as a click, not a sweep', () => {
  const { clips, remove, menu } = setup();
  pointer(clips[0]!, 'pointerdown', 10);
  pointer(window, 'pointermove', 18);
  pointer(window, 'pointerup', 18);
  expect(remove).not.toHaveBeenCalled();
  expect(menu).toHaveBeenCalledOnce();
});
it('preserves stationary right-click menus without erasing', () => {
  const { clips, remove, menu } = setup();
  pointer(clips[0]!, 'pointerdown', 10);
  const context = new MouseEvent('contextmenu', { bubbles: true, cancelable: true });
  clips[0]!.dispatchEvent(context);
  expect(context.defaultPrevented).toBe(true);
  pointer(window, 'pointerup', 10);
  expect(menu).toHaveBeenCalledOnce();
  expect(remove).not.toHaveBeenCalled();
});
it.each(['Escape', 'blur', 'pointercancel'])('cancels the entire sweep on %s', (kind) => {
  const { clips, remove } = setup();
  pointer(clips[0]!, 'pointerdown', 10); pointer(window, 'pointermove', 105);
  if (kind === 'Escape') window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' }));
  else if (kind === 'blur') window.dispatchEvent(new Event('blur'));
  else pointer(window, 'pointercancel', 105);
  pointer(window, 'pointerup', 105);
  expect(remove).not.toHaveBeenCalled();
  expect(clips.every(c => !c.hasAttribute('data-erase-pending') && c.style.outline === '')).toBe(true);
  expect(document.body.textContent).not.toContain('Release to delete');
});
it('ignores left clicks and automation lanes', () => {
  const { root, clips, remove, menu } = setup();
  pointer(clips[0]!, 'pointerdown', 10, { button: 0 });
  pointer(window, 'pointermove', 105); pointer(window, 'pointerup', 105);
  root.firstElementChild!.setAttribute('data-automation-active', 'true');
  pointer(clips[0]!, 'pointerdown', 10); pointer(window, 'pointermove', 105); pointer(window, 'pointerup', 105);
  expect(remove).not.toHaveBeenCalled(); expect(menu).not.toHaveBeenCalled();
});
it('can start in empty arrangement space and sweep into placements', () => {
  const { root, clips, remove } = setup();
  const empty = document.createElement('div'); empty.dataset.arrangementEmpty = 'true'; root.append(empty);
  pointer(empty, 'pointerdown', -20); pointer(window, 'pointermove', 105); pointer(window, 'pointerup', 105);
  expect(remove).toHaveBeenCalledExactlyOnceWith(new Set([1, 3]));
  expect(clips[0]!.hasAttribute('data-erase-pending')).toBe(false);
});

it('recognizes a sweep reported only at release', () => {
  const { root, remove, menu } = setup();
  pointer(root.firstElementChild!, 'pointerdown', -20);
  pointer(window, 'pointerup', 105);
  expect(remove).toHaveBeenCalledExactlyOnceWith(new Set([1, 3]));
  expect(menu).not.toHaveBeenCalled();
});
it('supports macOS Control-click sweeps', () => {
  const { root, remove, menu } = setup();
  pointer(root.firstElementChild!, 'pointerdown', -20, { button: 0, buttons: 1, ctrlKey: true });
  pointer(window, 'pointermove', 105, { button: 0, buttons: 1, ctrlKey: true });
  pointer(window, 'pointerup', 105, { button: 0, ctrlKey: true });
  expect(remove).toHaveBeenCalledExactlyOnceWith(new Set([1, 3]));
  expect(menu).not.toHaveBeenCalled();
});
it('consumes Escape so cancelling does not dismiss the song', () => {
  const { clips, remove } = setup();
  const workspaceKey = vi.fn();
  window.addEventListener('keydown', workspaceKey);
  try {
    pointer(clips[0]!, 'pointerdown', 10);
    pointer(window, 'pointermove', 105);
    window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', cancelable: true }));
    expect(workspaceKey).not.toHaveBeenCalled();
    expect(remove).not.toHaveBeenCalled();
  } finally {
    window.removeEventListener('keydown', workspaceKey);
  }
});

it('only erases the visible portion of clips beyond sticky track headers', () => {
  const { root, clips, remove } = setup(() => new DOMRect(90, 0, 100, 30));
  pointer(root.firstElementChild!, 'pointerdown', -20);
  pointer(window, 'pointermove', 85);
  expect(clips.every(clip => clip.style.opacity === '')).toBe(true);
  pointer(window, 'pointermove', 105);
  pointer(window, 'pointerup', 105);
  expect(remove).toHaveBeenCalledExactlyOnceWith(new Set([3]));
});
it('does not create a deletion transaction when a sweep misses every clip', () => {
  const { root, remove, menu } = setup();
  pointer(root.firstElementChild!, 'pointerdown', 140);
  pointer(window, 'pointermove', 200);
  pointer(window, 'pointerup', 200);
  expect(remove).not.toHaveBeenCalled();
  expect(menu).not.toHaveBeenCalled();
});

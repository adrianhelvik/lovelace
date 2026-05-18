# Lovelace DAW — Sprint 324: Middle-click pan in the arrangement

FL Studio, Reaper, Bitwig, and Logic all use middle-click drag as the
"hand tool" navigation gesture in their main timeline — press the wheel,
drag, and the viewport tracks the cursor. We had ⌘+/− zoom (sprint 169)
and ⌘+wheel zoom (sprint 169), but no drag-pan. Trackpad users can
two-finger scroll; mouse users without a horizontal-wheel had to grab
the scrollbar by hand. This sprint adds the gesture.

## Behaviour

- **Middle-click + drag** anywhere inside the arrangement scroll area
  pans the viewport. The pointer locks to the press position so the
  content visibly tracks the cursor (counter-scroll on both axes).
- Releasing the middle button ends the gesture. `pointercancel` is
  treated like up so a context-switch doesn't strand the pan state.
- Left-click drag is unaffected — the gesture is `e.button === 1`
  exclusive. Right-click context menus, clip drags, and rubber-band
  selection all behave as before.
- The arrangement's existing ⌘+wheel zoom is unchanged; the two
  gestures don't share modifier keys.

## Why middle-click specifically

DAWs converged on this binding because:
- It's modifier-free — no Space-bar-and-drag (Photoshop convention)
  fighting with the Space-bar play/pause shortcut.
- It can't collide with any single-button input device's primary action.
- Trackpad users get nothing new, but they already have two-finger
  scroll; the gesture is for mouse users.

Other candidates rejected: Space-bar drag conflicts with play/pause;
Alt-drag conflicts with snap-bypass for clip moves (sprint 132);
right-drag would steal the right-click context menus.

## Implementation

`daw/src/components/Arrangement.tsx`:

- New module-scoped `panStart: { x, y, sx, sy } | null` capturing the
  pointer's clientX/Y and the scroll container's scrollLeft/Top at
  press time.
- `onPanPointerDown(e)`: early-return on `e.button !== 1`; otherwise
  records `panStart` and calls `setPointerCapture` so motion outside
  the element still routes to us.
- `onPanPointerMove(e)`: when `panStart` is set, applies the inverse
  delta to `scrollEl.scrollLeft` / `scrollTop`. No-op when not panning.
- `onPanPointerUp()`: clears `panStart`.
- The outer scroll container wires all three handlers + `pointercancel`.

The Arrangement scroll container already had `onWheel` for ⌘+wheel
zoom; the new handlers compose with it. The inner clip / track-header
elements still own their own `pointerdown` for left-click drags — they
short-circuit on `e.button !== 0` so middle-click bubbles up to the
container's handler without interference.

No backend, schema, or types changes — pure event-handler addition.

## Not done / follow-ups

- The piano-roll could use the same gesture; deferred so the sprint
  stays a one-file change. The piano-roll has a more complex inner
  pointer-event web (note moves, marquee, velocity strip, paint mode),
  so adding pan there needs a small coexistence dance.
- No cursor change to "grabbing" during the pan. Browsers don't lock
  the cursor on middle-button drag like they do on grabbing-cursor; a
  proper visual change would need a top-level CSS toggle. Not painful
  enough to fight CSS for.
- No pan-momentum / inertia. The gesture is instant — release and the
  viewport stops. FL Studio behaves the same; Bitwig has slight
  inertia. Skipped.

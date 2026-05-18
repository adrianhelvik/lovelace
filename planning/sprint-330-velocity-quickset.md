# Lovelace DAW — Sprint 330: 1–9 / 0 set selected-note velocity

Ableton, FL Studio, Logic, Bitwig — they all bind the number keys to
quick velocity sets on the note selection while the piano roll is
focused. Adrian's been working without it; this sprint adds the
shortcut.

## Behaviour

- With the piano roll open and **at least one note selected**, pressing
  `1`–`9` sets every selected note's velocity to `N × 0.1` (so 1=10%,
  5=50%, 9=90%). Pressing `0` sets it to 100% (the "max" key, matching
  Ableton's convention).
- With **no selection** the digit keys do nothing — same gate the M / Q
  shortcuts already use, so a stray keypress can't accidentally flatten
  every velocity in the clip.
- The arrangement-level **marker jump** shortcut (sprint 77) also binds
  1–9 / 0, but its handler explicitly skips when the piano roll is open
  (`editingClipId() != null`). The two don't collide.
- Editing inputs (text fields, the clip-name InlineEdit) are still
  guarded — the piano roll's onKeyDown bails on `INPUT` / `TEXTAREA`
  targets at the top of the function. So typing a velocity-style digit
  inside a name field doesn't fire.

## Why 0 = 100% (not 0%)

Three conventions exist:
- Ableton / Bitwig: `0` = max (top of the keyboard row).
- FL Studio: `0` = zero (literal).
- Logic: no 0 binding.

A "set everything to silent" is rarely what the user wants
mid-composition, while "set everything to full" is common after a
fade-out experiment or a humanize that went too far. Going with the
Ableton convention.

## Implementation

`daw/src/components/PianoRoll.tsx`:

- New branch in `onKeyDown` between the `H` ghost-toggle and the
  `selection().size === 0` early-return:
  ```ts
  if (!mod && /^[0-9]$/.test(e.key) && selection().size > 0) {
    e.preventDefault();
    const v = e.key === "0" ? 1.0 : Number(e.key) / 10;
    const sel = selection();
    commitNotes(props.clip.notes.map((n, i) =>
      sel.has(i) ? { ...n, velocity: v } : n
    ));
    return;
  }
  ```
- The `commitNotes` route gives us the same history-coalescing the
  marker-jump and arrow nudges enjoy.

`daw/src/components/ShortcutsOverlay.tsx`:
- One new line in the Piano-roll section: `"1 … 9  ·  0  →  Set
  selection velocity — 1=10%, 5=50%, 9=90%, 0=100%"`.

No backend / schema / types changes.

## Not done / follow-ups

- No modifier variants (Shift-N for half-step, Alt-N for "subtract").
  The keys are already heavily used; the next sprint can add a Shift-
  digit for fine 5% increments if needed.
- The velocity strip below the notes doesn't animate the change. The
  notes themselves do, since their fill brightens with velocity.

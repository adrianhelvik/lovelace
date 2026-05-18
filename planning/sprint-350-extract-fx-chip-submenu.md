# Lovelace DAW — Sprint 350: Extract fx-chip submenu builder

Sprints 343–349 grew the same four-section right-click submenu onto
three "fx chip" surfaces (track header, mixer per-track strip, mixer
master strip) by copy-paste. Each copy was ~60 LOC of the same
construction: enumerate automated params → list presets → conditional
bypass row → open-rack footer, with brittle separator bookkeeping
between sections.

Three copies of essentially the same code is a maintenance hazard —
sprint 349 already had a follow-up note pointing at it. This sprint
extracts the builder into a single helper, replacing the three
inlined blocks with one call each.

## Behaviour

No behavioural change. Every existing surface still opens the same
four-section submenu with the same labels, ordering, and separator
behavior. Verified by typecheck + build.

## Implementation

New file `daw/src/fxChipMenu.ts` exports `buildFxChipMenu(opts)`. The
options bag captures:

- `effects` + `automationView` + `onSetAutomationView` — drives the
  automation-jump rows.
- `userEffectChains` + `onSaveChainAsPreset` + `onAppendEffectChain`
  — drives the preset section.
- `bypass` + `onToggleBypass` — drives the bypass row.
- `onOpenRack` — drives the always-present footer.
- `isMaster` flag — flips labels between "FX chain" and "master FX
  chain", and "effect rack" / "master rack".

All preset / bypass / append handlers are optional, so surfaces that
don't carry the full state (only automation) get only the automation
section + open-rack footer.

`daw/src/components/TrackHeader.tsx` and
`daw/src/components/Mixer.tsx` (both strip + master) now call
`buildFxChipMenu` with their respective handler families — three
~60-LOC blocks collapse to ~15-LOC `openContextMenu(e, buildFxChipMenu({…}))`
shapes each.

## Not done / follow-ups

- The helper's `userEffectChains` is `ReadonlyArray<UserEffectChain>`;
  the existing prop on TrackHeader uses a structural alias so the
  call site casts. Could narrow if we drop the alias and just import
  `UserEffectChain` everywhere that touches the menu.
- `onOpenRack` is mandatory because every surface has it today. If a
  future surface wanted to expose the submenu without a rack of its
  own (e.g. a context-only sidebar listing), we'd loosen this to
  optional and drop the footer when absent.
- The "Save FX chain as preset…" label flips based on `isMaster` but
  doesn't take an override. Could grow a `labels: { save?, append? }`
  knob if a fourth surface wanted bespoke wording.

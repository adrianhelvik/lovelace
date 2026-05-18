// Shared right-click submenu builder for every "fx chip" surface in the
// DAW (track header, mixer per-track strip, mixer master strip).
//
// Sprints 343 / 345 / 346 / 348 / 349 all grew the same four-section
// submenu independently — automation jump → preset save/append → bypass
// toggle → open-rack fallback. Three near-identical copies of ~50 LOC
// each ended up scattered across components. This module unifies them.
//
// The helper returns a `MenuItem` array ready to hand to `openContextMenu`,
// with empty sections cleanly collapsed (no stacked separators).

import type { MenuItem } from "./contextMenu";
import { menuItem, menuSeparator } from "./contextMenu";
import { effectDef } from "./effects";
import type { UserEffectChain } from "./effects";
import type { EffectSpec } from "./types";

export interface FxChipMenuOptions {
  /** The chain whose param automations seed the "Show … automation" rows. */
  effects: EffectSpec[];
  /** Currently-visible automation curve key (`fx:i:j`), if any. The submenu
   *  uses this to flip individual entries between "Show …" and "Hide …". */
  automationView: string | undefined;
  /** Set / clear the visible automation curve. Pass `undefined` to hide. */
  onSetAutomationView: (key: string | undefined) => void;
  /** When true, the chain is master-level — labels say "master FX chain"
   *  instead of "FX chain", and the "open rack" footer reads accordingly.
   *  Defaults to `false` (per-track chain). */
  isMaster?: boolean;
  /** User-effect-chain library to surface as "Append <preset>" entries.
   *  When omitted or empty, the preset section is hidden. */
  userEffectChains?: ReadonlyArray<UserEffectChain>;
  /** Save the current chain as a preset. When omitted, the "Save …" entry
   *  is hidden (some surfaces don't carry a save handler). */
  onSaveChainAsPreset?: () => void;
  /** Append a preset's chain to the current chain. When omitted, the
   *  append entries are hidden even if presets exist. */
  onAppendEffectChain?: (chain: EffectSpec[]) => void;
  /** Whole-chain bypass state + setter. When omitted, the bypass row is
   *  hidden (some surfaces don't expose chain-level bypass). */
  bypass?: boolean;
  onToggleBypass?: () => void;
  /** Open the full effect-rack modal for this chain. The footer falls
   *  back to "(empty)" wording when the chain has no effects. */
  onOpenRack: () => void;
}

/** Build the four-section submenu. `false` items are dropped by
 *  `openContextMenu`, so conditional separators stay tidy when a section
 *  is empty. */
export function buildFxChipMenu(opts: FxChipMenuOptions): Array<MenuItem | false> {
  const chainWord = opts.isMaster ? "master FX chain" : "FX chain";
  const rackLabel = opts.isMaster ? "master rack" : "effect rack";
  const fxCount = opts.effects.filter((fx) => fx.enabled !== false).length;
  const fxTotal = opts.effects.length;

  // (1) Automation jump entries — one per automated param.
  const automationItems: MenuItem[] = opts.effects.flatMap((fx, ei) =>
    Object.keys(fx.param_automation ?? {})
      .map(Number)
      .filter((pj) => (fx.param_automation?.[pj]?.length ?? 0) >= 2)
      .sort((a, b) => a - b)
      .map((pj) => {
        const key = `fx:${ei}:${pj}`;
        const def = effectDef(fx.kind);
        const name = `${def?.label ?? fx.kind} · ${def?.params[pj]?.name ?? `arg ${pj + 1}`}`;
        return menuItem(
          opts.automationView === key
            ? `Hide ${name} automation`
            : `Show ${name} automation`,
          () => opts.onSetAutomationView(opts.automationView === key ? undefined : key),
        );
      }),
  );

  // (2) Preset section — save + append-per-preset.
  const presetItems: Array<MenuItem | false> = [];
  if (opts.onSaveChainAsPreset && fxTotal > 0) {
    const label = opts.isMaster ? "Save master FX chain as preset…" : "Save FX chain as preset…";
    presetItems.push(menuItem(label, opts.onSaveChainAsPreset));
  }
  if (opts.onAppendEffectChain && opts.userEffectChains) {
    for (const p of opts.userEffectChains) {
      const n = p.chain.length;
      presetItems.push(menuItem(`Append "${p.name}" (${n} fx)`, () => opts.onAppendEffectChain!(p.chain)));
    }
  }

  // (3) Bypass toggle — only meaningful with ≥1 effect.
  const bypassItem: MenuItem | false =
    opts.onToggleBypass && fxTotal > 0
      ? menuItem(
          opts.bypass ? `Re-enable ${chainWord}` : `Bypass ${chainWord}`,
          opts.onToggleBypass,
        )
      : false;

  // (4) Open rack — always included so the submenu is never a dead-end.
  const openRackItem = menuItem(
    fxCount > 0 ? `Open ${rackLabel}…` : `Open ${rackLabel} (empty)…`,
    opts.onOpenRack,
  );

  const sectionsHaveContent =
    automationItems.length > 0 || presetItems.length > 0 || bypassItem !== false;

  return [
    ...automationItems,
    automationItems.length > 0 && presetItems.length > 0 && menuSeparator,
    ...presetItems,
    (automationItems.length > 0 || presetItems.length > 0) && bypassItem !== false && menuSeparator,
    bypassItem,
    sectionsHaveContent && menuSeparator,
    openRackItem,
  ];
}

// Tier-1 plugins in the DAW.
//
// Plugin packages are Lovelace `.lace` files in the plugins directory that
// export instruments and effects. The backend's `list_plugins` command scans
// them and returns each device's parameter schema; this module fetches that
// once at startup and reshapes it for the two pickers:
//
//   - instruments → InstrumentPreset entries (a "Plugins" category in the
//     Instrument Library), whose `expression` is a ready-to-edit call with
//     default arguments.
//   - effects → EffectDef entries registered into the EffectRack catalog, so
//     plugin effects get the same auto-generated knobs as built-ins.
//
// Imports are resolved entirely on the backend (it scans the session for the
// device names referenced), so picking a plugin here only needs to set the
// instrument string / add the effect — there is no import bookkeeping to do.

import { invoke } from "@tauri-apps/api/core";
import { createSignal } from "solid-js";
import type { EffectDef, EffectParam } from "./effects";
import { registerPluginEffects } from "./effects";
import type { InstrumentPreset } from "./presets";

/** One tunable parameter of a plugin device (mirrors the backend's serde). */
export interface PluginParam {
  name: string;
  default: number | null;
  min: number | null;
  max: number | null;
  unit: string | null;
}

export interface PluginDevice {
  name: string;
  /** "instrument" | "effect". */
  kind: string;
  params: PluginParam[];
  /** Package file stem — the import path the backend uses. */
  import_path: string;
}

export interface PluginPackage {
  name: string;
  devices: PluginDevice[];
}

const [packages, setPackages] = createSignal<PluginPackage[]>([]);

/** All discovered plugin packages (reactive). */
export const pluginPackages = packages;

/** Fetch the plugin catalog from the backend and register effect defs. Safe to
 *  call more than once (e.g. to refresh after editing a pack). Never throws —
 *  on failure the catalog is simply left empty. */
export async function loadPlugins(): Promise<void> {
  try {
    const pkgs = await invoke<PluginPackage[]>("list_plugins");
    setPackages(pkgs);
    registerPluginEffects(pkgs.flatMap(pluginEffectDefs));
  } catch (err) {
    console.error("failed to load plugins:", err);
    setPackages([]);
    registerPluginEffects([]);
  }
}

/** Pretty unit label from the backend's lowercase hint. */
function unitLabel(unit: string | null): string | undefined {
  if (!unit) return undefined;
  return { hz: "Hz", khz: "kHz", db: "dB", ms: "ms", s: "s" }[unit] ?? unit;
}

/** A readable slider step for a `[min, max]` span. */
function niceStep(min: number, max: number): number {
  const span = Math.abs(max - min);
  if (span >= 100) return 1;
  if (span >= 10) return 0.1;
  return 0.01;
}

/** Resolve a param's effective min/max/default/step, filling sensible bounds
 *  when the declaration only gave some of them (e.g. a default with no range). */
function paramRange(p: PluginParam): { min: number; max: number; def: number; step: number } {
  const def = p.default ?? p.min ?? 0;
  const min = p.min ?? Math.min(0, def);
  const max = p.max ?? (def > 0 ? def * 2 : 1);
  return { min, max, def, step: niceStep(min, max) };
}

/** Convert one plugin package's effect devices into EffectRack catalog defs. */
function pluginEffectDefs(pkg: PluginPackage): EffectDef[] {
  return pkg.devices
    .filter((d) => d.kind === "effect")
    .map((d) => ({
      kind: d.name,
      label: d.name,
      description: `Plugin effect · ${pkg.name}.lace`,
      isPlugin: true,
      params: d.params.map((p): EffectParam => {
        const r = paramRange(p);
        return { name: p.name, min: r.min, max: r.max, step: r.step, default: r.def, unit: unitLabel(p.unit) };
      }),
    }));
}

/** Format a numeric default compactly for an instrument call expression. */
function fmt(n: number): string {
  return Number.isInteger(n) ? String(n) : String(Number(n.toFixed(4)));
}

/** The instrument call a picked plugin instrument drops into the track, with
 *  every parameter spelled out at its default so it is ready to tweak in the
 *  track header (e.g. `round_bass(cutoff: 1200, res: 0.4, punch: 0.18)`). */
export function instrumentCall(device: PluginDevice): string {
  if (device.params.length === 0) return `${device.name}()`;
  const args = device.params.map((p) => `${p.name}: ${fmt(p.default ?? p.min ?? 0)}`).join(", ");
  return `${device.name}(${args})`;
}

/** Plugin instruments as Instrument-Library presets (reactive). */
export function pluginInstrumentPresets(): InstrumentPreset[] {
  return packages().flatMap((pkg) =>
    pkg.devices
      .filter((d) => d.kind === "instrument")
      .map((d) => ({
        category: "Plugins",
        name: d.name,
        description: `Plugin instrument · ${pkg.name}.lace`,
        expression: instrumentCall(d),
      })),
  );
}

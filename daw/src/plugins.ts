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

/** A resolved, slider-ready control spec for one plugin parameter. */
export interface PluginParamControl {
  name: string;
  min: number;
  max: number;
  step: number;
  default: number;
  unit?: string;
}

/** Slider specs for a device's params, in declaration order. */
export function paramControls(device: PluginDevice): PluginParamControl[] {
  return device.params.map((p) => {
    const r = paramRange(p);
    return { name: p.name, min: r.min, max: r.max, step: r.step, default: r.def, unit: unitLabel(p.unit) };
  });
}

/** Whether every param of a device carries numeric info (so it can be knobbed
 *  without risking the rewrite mangling a string-valued param). */
function allParamsNumeric(device: PluginDevice): boolean {
  return device.params.every((p) => p.default != null || p.min != null || p.max != null);
}

/** Split a comma-separated arg list, respecting nested ()/[]/{} so a call like
 *  `lpf(1000, 0.5)` passed as an argument isn't split mid-way. */
function splitTopLevel(inner: string): string[] {
  const out: string[] = [];
  let depth = 0;
  let start = 0;
  for (let i = 0; i < inner.length; i++) {
    const c = inner[i];
    if (c === "(" || c === "[" || c === "{") depth++;
    else if (c === ")" || c === "]" || c === "}") depth--;
    else if (c === "," && depth === 0) {
      out.push(inner.slice(start, i));
      start = i + 1;
    }
  }
  out.push(inner.slice(start));
  return out.map((s) => s.trim()).filter((s) => s !== "");
}

interface ParsedCall {
  name: string;
  /** Index just after the opening `(`. */
  argStart: number;
  /** Index of the matching closing `)`. */
  argEnd: number;
  args: { key?: string; raw: string }[];
}

/** Parse the leading `name( … )` call of an expression, balancing parens so a
 *  trailing chain (`-> lpf(…)`) is left untouched. Returns null if the
 *  expression doesn't start with a call. */
function parseCall(expr: string): ParsedCall | null {
  const m = expr.match(/^\s*([A-Za-z_][A-Za-z0-9_]*)\s*\(/);
  if (!m) return null;
  const open = m[0].length - 1;
  let depth = 0;
  let end = -1;
  for (let i = open; i < expr.length; i++) {
    if (expr[i] === "(") depth++;
    else if (expr[i] === ")" && --depth === 0) {
      end = i;
      break;
    }
  }
  if (end < 0) return null;
  const args = splitTopLevel(expr.slice(open + 1, end)).map((a) => {
    const km = a.match(/^([A-Za-z_][A-Za-z0-9_]*)\s*:\s*([\s\S]+)$/);
    return km ? { key: km[1]!, raw: km[2]!.trim() } : { raw: a };
  });
  return { name: m[1]!, argStart: open + 1, argEnd: end, args };
}

/** If `expr` begins with a call to a knobbable plugin instrument, return that
 *  device; otherwise undefined. "Knobbable" = the leading call names a plugin
 *  instrument whose params are all numeric. */
export function instrumentDevice(expr: string): PluginDevice | undefined {
  const call = parseCall(expr);
  if (!call) return undefined;
  const device = packages()
    .flatMap((p) => p.devices)
    .find((d) => d.kind === "instrument" && d.name === call.name);
  return device && allParamsNumeric(device) ? device : undefined;
}

/** Current value of each of `device`'s params as written in `expr` — named args
 *  win, then positional by index, then the param's default. */
export function instrumentParamValues(expr: string, device: PluginDevice): number[] {
  return instrumentParams(expr, device).map(([, value]) => value);
}

function instrumentParams(expr: string, device: PluginDevice): Array<[PluginParam, number]> {
  const call = parseCall(expr);
  const positional = call ? call.args.filter((a) => a.key == null) : [];
  return device.params.map((p, i) => {
    let raw: string | undefined;
    if (call) {
      const named = call.args.find((a) => a.key === p.name);
      raw = named ? named.raw : positional[i]?.raw;
    }
    const v = raw != null ? Number(raw) : NaN;
    return [p, Number.isFinite(v) ? v : (p.default ?? p.min ?? 0)];
  });
}

/** Rewrite `expr` so `device`'s param at `paramIndex` becomes `value`, keeping
 *  every other param at its current value and preserving any trailing chain
 *  after the call. Args are normalised to named form. */
export function withInstrumentParam(
  expr: string,
  device: PluginDevice,
  paramIndex: number,
  value: number,
): string {
  const inner = instrumentParams(expr, device)
    .map(([p, current], i) => `${p.name}: ${fmt(i === paramIndex ? value : current)}`)
    .join(", ");
  const call = parseCall(expr);
  if (!call) return `${device.name}(${inner})`;
  return expr.slice(0, call.argStart) + inner + expr.slice(call.argEnd);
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

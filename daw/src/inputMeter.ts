// Pure helpers for the input level meter (sprint 572). Kept Tauri/Solid-free so
// the meter math and its arm/record state machine are unit-testable headless.

import type { InputDevice } from "./project";

/** Map a linear input peak to a 0..1 meter fill fraction. `sqrt` gives a touch
 *  more resolution at quiet levels — consistent with the mixer's `Meter`
 *  (`barPos`) and `MeterBarV`, so all the DAW's meters read the same. */
export function meterFillFraction(level: number): number {
  return Math.min(1, Math.sqrt(Math.max(0, level)));
}

/** Whether the input is at/over the clipping warning threshold (red). Matches
 *  `MeterBarV`'s `danger` cutoff. */
export function meterIsClipping(level: number): boolean {
  return level > 0.98;
}

/** Linear peak → dBFS label (peak), clamped to a -inf-friendly floor. Mirrors
 *  `Meter.tsx`'s `linearToDb` so the input meter's tooltip matches the mixer. */
export function inputLevelDb(level: number): string {
  if (level <= 1e-4) return "−∞";
  const db = 20 * Math.log10(level);
  return `${db >= 0 ? "+" : ""}${db.toFixed(1)}`;
}

/** Peak-hold decay: rise instantly to a new peak, fall back gradually. `factor`
 *  is the per-tick multiplier applied to the previous value (0..1). Keeps the
 *  meter from flickering between polls — the backend reports only the freshest
 *  block peak, so the frontend owns the smoothing. */
export function decayLevel(prev: number, next: number, factor: number): number {
  const decayed = Math.max(0, prev) * Math.max(0, Math.min(1, factor));
  return Math.max(next, decayed);
}

/** Whether the frontend should be polling `get_input_level` and showing the
 *  meter: any time a track is armed *or* a take is in flight. */
export function meterActive(armed: boolean, recording: boolean): boolean {
  return armed || recording;
}

/** Whether the *standalone* backend monitor stream should be running. Only when
 *  armed and NOT recording — during a take the capture stream feeds the same
 *  level, so opening the monitor too would double-open the device. */
export function backendMeterActive(armed: boolean, recording: boolean): boolean {
  return armed && !recording;
}

/** Whether input monitoring (passthrough) is actually audible right now: the
 *  user toggle is on AND there's a live input stream (armed or recording) to
 *  feed it. The backend enable flag is harmless without a stream (the ring just
 *  stays empty), but this mirrors what the singer will actually hear — used to
 *  light the MON chip. Sprint 575. */
export function monitoringEffective(
  monitorEnabled: boolean,
  armed: boolean,
  recording: boolean,
): boolean {
  return monitorEnabled && (armed || recording);
}

/** The device name to show as the active/checked item in the picker: the user's
 *  choice if it's still present, else the device the host marks default, else
 *  the first available, else null. Mirrors the backend `resolve_device_name`
 *  fallback so the checkmark reflects what would actually open. */
export function activeInputDevice(
  requested: string | null,
  devices: InputDevice[],
): string | null {
  if (requested && devices.some((d) => d.name === requested)) return requested;
  const def = devices.find((d) => d.is_default);
  if (def) return def.name;
  return devices[0]?.name ?? null;
}

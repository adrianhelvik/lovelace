/**
 * What the dynamics effects do to the level of a steady tone: the output
 * peak for each input peak, in dBFS. Each function is a port of one
 * processor's steady state:
 * - `compress`: `Compressor` in `src/stdlib/fx.rs`,
 * - `gate`: `Gate` in the same file,
 * - `clip`: `SoftClipper` in `src/stdlib/dynamics.rs`,
 * - `limit`: `Limiter` in `src/stdlib/fx.rs`.
 *
 * `effectResponse.fixture.test.ts` checks them against the real processors.
 */

const clamp = (x: number, lo: number, hi: number) => Math.min(hi, Math.max(lo, x));
const toDb = (gain: number) => 20 * Math.log10(Math.max(gain, 1e-12));
const fromDb = (db: number) => 10 ** (db / 20);

/** The quietest level a level picture shows. A gate that is shut gives this. */
export const SILENT_DB = -120;

/** The sample rate the pictures assume. */
const SAMPLE_RATE = 48000;

/** How far one sample moves a one-pole follower with time constant `seconds`. */
const stepOf = (seconds: number) => 1 - Math.exp(-1 / (seconds * SAMPLE_RATE));

/** Points on one half cycle of a sine, for the averages below. */
const HALF_CYCLE = Array.from({ length: 512 }, (_, i) => Math.sin((Math.PI * (i + 0.5)) / 512));

/**
 * The level the compressor's peak detector settles at for a steady sine, as
 * a share of the sine's peak. The follower rises with the attack and falls
 * with the release, so with a slow attack it settles under the peak, where
 * its rises and falls over a cycle cancel out.
 */
export function peakDetectorShare(attack: number, release: number): number {
  const up = stepOf(Math.max(attack, 0.0001));
  const down = stepOf(Math.max(release, 0.001));
  const drift = (level: number) => {
    let sum = 0;
    for (const s of HALF_CYCLE) sum += s > level ? up * (s - level) : down * (s - level);
    return sum;
  };
  let lo = 0, hi = 1;
  for (let i = 0; i < 40; i++) {
    const mid = (lo + hi) / 2;
    if (drift(mid) > 0) lo = mid; else hi = mid;
  }
  return (lo + hi) / 2;
}

/** The gain reduction in dB the compressor's curve gives a detected level,
 *  with a soft knee `knee` dB wide around the threshold (`knee_reduction_db`). */
export function kneeReduction(levelDb: number, threshold: number, ratio: number, knee: number): number {
  const over = levelDb - threshold;
  const slope = 1 - 1 / ratio;
  if (2 * over <= -knee) return 0;
  if (2 * Math.abs(over) < knee) {
    const x = over + knee * 0.5;
    return (slope * x * x) / (2 * knee);
  }
  return slope * over;
}

/** The settings of a compressor, with the engine's values for those a stored
 *  effect leaves out. */
export function compressorSettings(params: readonly number[]) {
  return {
    threshold: params[0] ?? -20,
    ratio: Math.max(params[1] ?? 4, 1),
    attack: params[2] ?? 0.01,
    release: params[3] ?? 0.1,
    makeup: params[4] ?? 0,
    knee: Math.max(params[5] ?? 6, 0),
    rms: (params[6] ?? 0) >= 0.5,
    mix: clamp(params[8] ?? 1, 0, 1),
  };
}

/** The RMS of a sine is its peak less 3 dB. */
const SINE_RMS_DB = toDb(Math.SQRT1_2);

/** A function from a steady tone's input peak to its output peak, both in
 *  dBFS, for one dynamics effect. Null for a kind that has none. */
export function levelCurve(kind: string, params: readonly number[]): ((inputDb: number) => number) | null {
  switch (kind) {
    case "compress": {
      const s = compressorSettings(params);
      const detectedOffset = s.rms ? SINE_RMS_DB : toDb(peakDetectorShare(s.attack, s.release));
      return (input) => {
        const gain = fromDb(s.makeup - kneeReduction(input + detectedOffset, s.threshold, s.ratio, s.knee));
        return input + toDb(1 + s.mix * (gain - 1));
      };
    }
    case "gate": {
      // The gate opens while a sample is at or above the threshold and closes
      // while it is under it, so a sine opens it for part of each cycle. Its
      // gain settles where the opening and the closing over a cycle cancel.
      const threshold = Math.max(fromDb(clamp(params[0] ?? -36, -80, 0)), 1e-6);
      const open = stepOf(clamp(params[1] ?? 0.004, 0.0001, 0.2));
      const close = stepOf(clamp(params[2] ?? 0.08, 0.001, 1));
      return (input) => {
        const peak = fromDb(input);
        if (peak < threshold) return SILENT_DB;
        const share = 1 - (2 / Math.PI) * Math.asin(threshold / peak);
        const gain = (share * open) / (share * open + (1 - share) * close);
        return Math.max(input + toDb(gain), SILENT_DB);
      };
    }
    case "clip": {
      const ceiling = fromDb(Math.min(params[0] ?? -1, 0));
      const knee = ceiling * (1 - clamp(params[1] ?? 0.2, 0, 1));
      return (input) => {
        const x = fromDb(input);
        if (x <= knee) return input;
        const room = ceiling - knee;
        return toDb(room <= 0 ? ceiling : knee + room * Math.tanh((x - knee) / room));
      };
    }
    case "limit": {
      // The limiter aims 0.1 dB under the ceiling, so that the level between
      // two samples stays under it too.
      const target = Math.min(params[0] ?? -1, 0) - 0.1;
      return (input) => Math.min(input, target);
    }
  }
  return null;
}

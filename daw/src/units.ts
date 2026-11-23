// How the DAW writes numbers and units on screen.
//
// Numbers always use a point as the decimal separator, whatever the system
// locale. They are musical and technical values that mirror the Lovelace
// source, where `0.3` is the only valid spelling, so the GUI and the code show
// the same literal. Units follow one spacing rule: a space before dB, Hz, ms,
// st, ct and s, none before %.

const MINUS = "−";

/** `value` with at most `maxDecimals` places, trailing zeros dropped. */
export function formatDecimal(value: number, maxDecimals = 2): string {
  const text = Number(value.toFixed(maxDecimals)).toString();
  return text === "-0" ? "0" : text;
}

/** Reads a number typed with either a point or a comma as decimal separator. */
export function parseDecimal(text: string): number {
  const normalized = text.trim().replace(MINUS, "-").replace(",", ".");
  return normalized === "" ? NaN : Number(normalized);
}

function signed(text: string, value: number): string {
  if (value > 0) return `+${text}`;
  return text.startsWith("-") ? `${MINUS}${text.slice(1)}` : text;
}

/** Linear gain to decibels. Anything at or below 1e-4 counts as silence. */
export function gainToDb(gain: number): number {
  return gain <= 1e-4 ? -Infinity : 20 * Math.log10(gain);
}

/** Linear gain as "+0.0 dB", "−6.0 dB" or "−∞ dB". */
export function formatGainDb(gain: number): string {
  const db = gainToDb(gain);
  if (db === -Infinity) return `${MINUS}∞ dB`;
  const text = db.toFixed(1) === "-0.0" ? "0.0" : db.toFixed(1);
  return `${text.startsWith("-") ? text.replace("-", MINUS) : `+${text}`} dB`;
}

/** Decibels as "+3 dB" or "−1.5 dB". */
export function formatDb(db: number): string {
  return `${formatDbNumber(db)} dB`;
}

/** Decibels as a signed number without the unit, "+3" or "−1.5", for a
 *  narrow readout whose label or tooltip gives the unit. */
export function formatDbNumber(db: number): string {
  return signed(formatDecimal(db, 1), db);
}

const plural = (value: number, one: string, many: string) => `${formatDecimal(value)} ${value === 1 ? one : many}`;

export const formatBars = (bars: number) => plural(bars, "bar", "bars");
export const formatBeats = (beats: number) => plural(beats, "beat", "beats");

/** A length in beats as whole bars plus the beats left over: "2 bars 1 beat". */
export function formatBarsAndBeats(beats: number, beatsPerBar: number): string {
  const perBar = Math.max(1, beatsPerBar);
  const bars = Math.floor((beats + 1e-6) / perBar);
  const rest = beats - bars * perBar;
  if (Math.abs(rest) < 1e-6) return formatBars(bars);
  return bars === 0 ? formatBeats(rest) : `${formatBars(bars)} ${formatBeats(rest)}`;
}

export const formatHz = (hz: number) => `${formatDecimal(hz, 1)} Hz`;
export const formatMs = (ms: number) => `${formatDecimal(ms, 1)} ms`;
export const formatSemitones = (st: number) => `${signed(formatDecimal(st, 1), st)} st`;
/** Cents as a signed whole number: "+12 ct", "−8 ct", "0 ct". */
export function formatCents(cents: number): string {
  const whole = Math.round(cents);
  return `${signed(String(whole === 0 ? 0 : whole), whole)} ct`;
}
/** Seconds with at most `maxDecimals` places: "1.5 s", "2 s". */
export const formatSeconds = (seconds: number, maxDecimals = 2) => `${formatDecimal(seconds, maxDecimals)} s`;
/** A 0..1 fraction as a whole percentage: 0.62 → "62%". */
export const formatPercent = (fraction: number) => `${Math.round(fraction * 100)}%`;

/** Loudness with one decimal: "−14.2 LUFS". Null or not finite means
 *  silence, written as "–". */
export function formatLufs(lufs: number | null | undefined): string {
  if (lufs == null || !Number.isFinite(lufs)) return "–";
  return `${signedFixed(lufs)} LUFS`;
}

/** A true peak with one decimal: "−1.0 dBTP". Null or not finite means
 *  silence, written as "–". */
export function formatDbtp(dbtp: number | null | undefined): string {
  if (dbtp == null || !Number.isFinite(dbtp)) return "–";
  return `${signedFixed(dbtp)} dBTP`;
}

/** One fixed decimal with a real minus sign, no plus sign. */
function signedFixed(value: number): string {
  const text = value.toFixed(1);
  if (text === "-0.0") return "0.0";
  return text.startsWith("-") ? `${MINUS}${text.slice(1)}` : text;
}

/** Pan from −1 (left) to 1 (right) as "L40", "C" or "R25". A pan that rounds
 *  to 0% is centre. */
export function formatPan(pan: number): string {
  const percent = Math.round(Math.abs(pan) * 100);
  if (percent === 0) return "C";
  return `${pan < 0 ? "L" : "R"}${percent}`;
}

/** A typed volume in decibels, such as "-3", "−3 dB" or "-inf", as a linear
 *  gain. Null when the text is not a level. */
export function parseVolumeText(text: string): number | null {
  const clean = text.trim().replace(/db$/i, "").trim();
  if (/^[-−]?\s*(inf|∞)$/i.test(clean)) return 0;
  const db = parseDecimal(clean);
  return Number.isFinite(db) ? 10 ** (db / 20) : null;
}

/** A typed pan, such as "C", "L20", "R35" or "-20", from −1 (left) to 1
 *  (right). Null when the text is not a pan. */
export function parsePanText(text: string): number | null {
  const clean = text.trim().toUpperCase();
  if (clean === "C") return 0;
  const side = /^([LR])\s*(\d+(?:[.,]\d+)?)$/.exec(clean);
  const percent = side ? (side[1] === "L" ? -1 : 1) * parseDecimal(side[2] ?? "") : parseDecimal(clean);
  if (!Number.isFinite(percent)) return null;
  return Math.max(-1, Math.min(1, percent / 100));
}

/** A typed level in decibels, such as "-3" or "+1.5 dB". Null when the text
 *  is not a level. */
export function parseDbText(text: string): number | null {
  const db = parseDecimal(text.trim().replace(/db$/i, "").trim());
  return Number.isFinite(db) ? db : null;
}

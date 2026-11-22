/** The drawing area of an effect picture, in the units of its SVG view box:
 *  the whole picture and the plot inside the margins for the labels. */
export interface PictureFrame {
  width: number;
  height: number;
  left: number;
  right: number;
  top: number;
  bottom: number;
}

export const plotWidth = (f: PictureFrame) => f.right - f.left;
export const plotHeight = (f: PictureFrame) => f.bottom - f.top;

/** The lowest and the highest frequency a frequency picture shows. */
export const LOWEST_HZ = 20;
export const HIGHEST_HZ = 20000;
const OCTAVES = Math.log(HIGHEST_HZ / LOWEST_HZ);

/** The x of `freq` on a log axis from 20 Hz to 20 kHz. */
export const freqToX = (f: PictureFrame, freq: number) =>
  f.left + (Math.log(Math.min(HIGHEST_HZ, Math.max(LOWEST_HZ, freq)) / LOWEST_HZ) / OCTAVES) * plotWidth(f);

/** `freq` moved by `dx` units along the log axis. */
export const shiftFreq = (f: PictureFrame, freq: number, dx: number) => freq * Math.exp((dx / plotWidth(f)) * OCTAVES);

/** The y of `db` on an axis from `min` at the bottom to `max` at the top,
 *  held inside the plot. */
export const dbToY = (f: PictureFrame, db: number, min: number, max: number) =>
  f.bottom - ((Math.min(max, Math.max(min, db)) - min) / (max - min)) * plotHeight(f);

/** The x of `db` on an axis from `min` at the left to `max` at the right. */
export const dbToX = (f: PictureFrame, db: number, min: number, max: number) =>
  f.left + ((Math.min(max, Math.max(min, db)) - min) / (max - min)) * plotWidth(f);

/** A path through `points`, rounded to a tenth of a unit. */
export const pathOf = (points: readonly (readonly [number, number])[]) =>
  points.map(([x, y], i) => `${i === 0 ? "M" : "L"}${x.toFixed(1)} ${y.toFixed(1)}`).join(" ");

/** A frequency as the axis labels write it: "200", "1k", "10k". */
export const hzLabel = (freq: number) => (freq >= 1000 ? `${freq / 1000}k` : `${freq}`);

/** A frequency as a value: "120 Hz", "2.4 kHz". */
export const hzText = (freq: number) =>
  freq >= 1000 ? `${(freq / 1000).toFixed(freq >= 10000 ? 1 : 2).replace(/\.?0+$/, "")} kHz` : `${Math.round(freq)} Hz`;

/** A level change as a value, with a real minus sign: "−3.5 dB". */
export const dbText = (db: number, digits = 1) => `${db < 0 ? "−" : db > 0 ? "+" : ""}${Math.abs(db).toFixed(digits)} dB`;

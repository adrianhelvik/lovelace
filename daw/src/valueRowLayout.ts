/**
 * The layout of one value row: a label, a slider and a number field, often
 * with a curve button after them. Effects and sounds share this rule, so a
 * row fits the Track panel at its narrowest.
 *
 * Each column has a smallest and a largest width in px. In a wide row the
 * slider gets the spare room. In a narrow row the label and the number field
 * shrink to their smallest widths, and a long label is cut with "…".
 */
export const VALUE_COLUMNS = {
  /** Fits a nine-letter name, such as "resonance", in 10 px mono. */
  label: { min: 56, max: 80 },
  slider: { min: 48 },
  /** Fits "18000 Hz". */
  number: { min: 60, max: 88 },
} as const;

/** The space between two columns, and between a row and its curve button. */
export const VALUE_GAP = 6;

/** The width of the curve button after a row. */
export const CURVE_BUTTON_WIDTH = 24;

/** The CSS `grid-template-columns` of a value row. */
export function valueColumnsTemplate(): string {
  const { label, slider, number } = VALUE_COLUMNS;
  return `minmax(${label.min}px, ${label.max}px) minmax(${slider.min}px, 1fr) minmax(${number.min}px, ${number.max}px)`;
}

/** The narrowest a value row can be, with its curve button. */
export function narrowestValueRow(): number {
  const { label, slider, number } = VALUE_COLUMNS;
  return label.min + slider.min + number.min + 2 * VALUE_GAP + VALUE_GAP + CURVE_BUTTON_WIDTH;
}

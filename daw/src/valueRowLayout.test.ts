import { expect, it } from "vitest";
import { VALUE_COLUMNS, narrowestValueRow, valueColumnsTemplate } from "./valueRowLayout";

/** The room for values in an open effect row when the Track panel is 288 px
 *  wide, as at a 960 px window. The panel's padding and the row's border and
 *  padding take the rest. Measured in the app. */
const ROOM_IN_A_288_PX_PANEL = 219;

it("fits a value row and its curve button in a 288 px Track panel", () => {
  expect(narrowestValueRow()).toBeLessThanOrEqual(ROOM_IN_A_288_PX_PANEL);
});

it("gives the slider all the room the label and the number do not need", () => {
  expect(valueColumnsTemplate()).toBe(`minmax(${VALUE_COLUMNS.label.min}px, ${VALUE_COLUMNS.label.max}px) minmax(${VALUE_COLUMNS.slider.min}px, 1fr) minmax(${VALUE_COLUMNS.number.min}px, ${VALUE_COLUMNS.number.max}px)`);
});

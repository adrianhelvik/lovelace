import { keepBarAndBeat } from "./barPosition";

const onBarLine = (beat: number, beatsPerBar: number) => Math.abs(beat / beatsPerBar - Math.round(beat / beatsPerBar)) < 1e-6;

/** "5.3": a position as bar.beat, both counted from 1. */
function position(beat: number, beatsPerBar: number): string {
  const bar = Math.floor(beat / beatsPerBar + 1e-9);
  const inBar = beat - bar * beatsPerBar;
  const beatNumber = Math.floor(inBar + 1e-9) + 1;
  return beatNumber === 1 && Math.abs(inBar) < 1e-6 ? `${bar + 1}` : `${bar + 1}.${beatNumber}`;
}

/** How a loop reads to a person: "bars 5–8" or "bar 5" on the bar grid, and
 *  "from 5.3 to 8.2" off it. Bars and beats count from 1. */
export function loopLabel([start, end]: readonly [number, number], beatsPerBar: number): string {
  if (onBarLine(start, beatsPerBar) && onBarLine(end, beatsPerBar)) {
    const first = Math.round(start / beatsPerBar) + 1;
    const last = Math.round(end / beatsPerBar);
    return last <= first ? `bar ${first}` : `bars ${first}–${last}`;
  }
  return `from ${position(start, beatsPerBar)} to ${position(end, beatsPerBar)}`;
}

/** The loop a typed start bar and end bar give, both counted from 1. "5" and
 *  "8" loop bars 5 to 8. */
export function loopFromTypedBars(startText: string, endText: string, beatsPerBar: number):
  { loop: [number, number] } | { error: string } {
  const read = (text: string) => (/^\s*\d+\s*$/.test(text) ? Number(text) : null);
  const first = read(startText);
  const last = read(endText);
  if (first == null || last == null || first < 1 || last < 1) return { error: "Type a bar number, like 5." };
  if (last < first) return { error: "The end bar comes before the start bar." };
  return { loop: [(first - 1) * beatsPerBar, last * beatsPerBar] };
}

/** The loop after the bar length changed from `oldBeatsPerBar` to
 *  `newBeatsPerBar`. A loop on the bar grid keeps its bars. Off the grid,
 *  each end keeps its bar and its beat in the bar. */
export function loopAfterMeterChange([start, end]: readonly [number, number], oldBeatsPerBar: number, newBeatsPerBar: number): [number, number] {
  const from = keepBarAndBeat(start, oldBeatsPerBar, newBeatsPerBar);
  const to = keepBarAndBeat(end, oldBeatsPerBar, newBeatsPerBar);
  return [from, to > from ? to : from + newBeatsPerBar];
}

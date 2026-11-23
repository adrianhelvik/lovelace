import { formatBarsAndBeats } from "./units";

/** How many beats the note editor shows when it opens: the phrase, and a
 *  little room after it to add more. The room is a bar for a short phrase
 *  and a quarter of a long one, in whole bars. It never passes the clip. */
export function rollViewBeats(phraseBeats: number, clipBeats: number, beatsPerBar: number): number {
  const perBar = Math.max(1, beatsPerBar);
  const phraseBars = phraseBeats / perBar;
  const roomBars = phraseBars <= 4 ? 1 : Math.ceil(phraseBars / 4);
  const shown = Math.ceil(phraseBars - 1e-9) * perBar + roomBars * perBar;
  return Math.min(clipBeats, Math.max(phraseBeats, shown));
}

/** The word after a phrase's length in bars: "bar" for one, else "bars".
 *  A length off the bar grid also says it in bars and beats, such as
 *  "bars · 10 bars 2 beats", since 10.667 bars says little. */
export function phraseLengthUnit(bars: number, beatsPerBar: number): string {
  if (Math.abs(bars - 1) < 1e-9) return "bar";
  const beats = bars * beatsPerBar;
  const onGrid = Math.abs(bars - Math.round(bars)) < 1e-6;
  return onGrid ? "bars" : `bars · ${formatBarsAndBeats(beats, beatsPerBar)}`;
}

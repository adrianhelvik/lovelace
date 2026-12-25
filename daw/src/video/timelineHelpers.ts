export function clampTime(time: number, duration: number): number {
  return Math.min(duration, Math.max(0, time));
}

export function stepFrame(time: number, direction: -1 | 1, fps: number, duration: number): number {
  const frame = time * fps;
  const epsilon = 1e-7;
  const next = direction === 1 ? Math.floor(frame + epsilon) + 1 : Math.ceil(frame - epsilon) - 1;
  return clampTime(next / fps, duration);
}

export function snapEndpoint(time: number, min: number, max: number, fps: number): number | null {
  const first = Math.ceil(min * fps - 1e-7);
  const last = Math.floor(max * fps + 1e-7);
  if (first > last) return null;
  return Math.min(last, Math.max(first, Math.round(time * fps))) / fps;
}

export function timeInSeconds(
  source: string,
  secondsAt: (beats: number) => number,
  beatsPerBar: number,
  bpm?: number | null,
): number | null {
  const literal = /^([+-]?(?:\d+\.?\d*|\.\d+)(?:[eE][+-]?\d+)?)(ms|s|beats?|bars?)?$/.exec(source.trim());
  if (!literal) return null;
  const value = Number(literal[1]);
  if (!Number.isFinite(value) || value < 0) return null;

  const unit = literal[2];
  if (unit === "ms") return value / 1000;
  if (!unit || unit === "s") return value;

  if (bpm != null && bpm > 0) return (unit.startsWith("bar") ? value * 4 : value) * 60 / bpm;
  const seconds = secondsAt(unit.startsWith("bar") ? value * beatsPerBar : value);
  return Number.isFinite(seconds) && seconds >= 0 ? seconds : null;
}

interface Timing {
  model: { timeline: { bpm: number | null; cues: { name: string; time: string }[] } | null };
  info: { clock?: { sections?: [string, number][] } };
  secondsAt: (beats: number) => number;
  beatsPerBar: number;
}

/** The identifier of a section, as in strok-core: "Big Drop" is `big_drop`. */
function sectionIdent(name: string): string {
  const ident = name.toLowerCase().replace(/[^\p{Alphabetic}\p{N}]+/gu, "_").replace(/^_|_$/g, "");
  return !ident ? "untitled_section" : /^[0-9]/.test(ident) ? `section_${ident}` : ident;
}

/** Read a time, or a moment that has a name: `drop`, `chorus.2`, `drop-1beat`. */
export function momentInSeconds(raw: string, { model, info, secondsAt, beatsPerBar }: Timing): number | null {
  const bpm = model.timeline?.bpm;
  const cues = model.timeline?.cues ?? [];
  const time = raw.trim();
  const literal = timeInSeconds(time, secondsAt, beatsPerBar, bpm);
  if (literal !== null) return literal;
  const within = (known: number) => (moment: string) =>
    momentInSeconds(moment, { model: { timeline: { bpm: bpm ?? null, cues: cues.slice(0, known) } }, info, secondsAt, beatsPerBar });

  // A cue can only use the ones above it, so this always ends.
  const cue = cues.findIndex(({ name }) => name === time);
  if (cue >= 0) return within(cue)(cues[cue]?.time ?? "");
  const [, section, nth] = /^(.+?)(?:\.(\d+))?$/.exec(time) ?? [];
  const sections = info.clock?.sections ?? [];
  const written = sections.filter(([name]) => name === section);
  const starts = written.length ? written : sections.filter(([name]) => sectionIdent(name) === section);
  const start = starts[Number(nth ?? 1) - 1];
  if (start) return start[1];

  const [, from, sign, amount] = /^(.+)([+-])([\d.]+\w*)$/.exec(time) ?? [];
  if (!from || !amount) return null;
  const base = within(cues.length)(from);
  if (base === null) return null;
  const direction = sign === "-" ? -1 : 1;
  const beats = /^([\d.]+)(beats?|bars?)$/.exec(amount);
  if (!beats || (bpm != null && bpm > 0)) {
    const length = timeInSeconds(amount, secondsAt, beatsPerBar, bpm);
    return length === null ? null : Math.max(0, base + direction * length);
  }
  const count = Number(beats[1]) * (beats[2]?.startsWith("bar") ? beatsPerBar : 1);
  return secondsAt(Math.max(0, beatAt(base, secondsAt) + direction * count));
}

/** The beat that plays at a time. The tempo can change along the way. */
function beatAt(time: number, secondsAt: (beats: number) => number): number {
  let low = 0, high = 1;
  while (secondsAt(high) < time && high < 1e6) high *= 2;
  for (let step = 0; step < 48; step++) {
    const middle = (low + high) / 2;
    if (secondsAt(middle) < time) low = middle;
    else high = middle;
  }
  return high;
}

export function rulerStep(duration: number, rulerWidth: number): number {
  const target = duration / Math.max(1, Math.floor(rulerWidth / 76));
  const magnitude = 10 ** Math.floor(Math.log10(target));
  return ([1, 2, 5, 10].find((multiple) => multiple * magnitude >= target) ?? 10) * magnitude;
}

export function formatTimecode(time: number, fps: number): string {
  const rate = Math.max(1, Math.round(fps));
  const frames = Math.floor(time * fps + 1e-7);
  const seconds = Math.floor(frames / rate);
  const fields = [Math.floor(seconds / 60), seconds % 60, frames % rate];
  return fields.map((field) => String(field).padStart(2, "0")).join(":");
}

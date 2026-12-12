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

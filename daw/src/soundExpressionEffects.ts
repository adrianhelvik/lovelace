import { createDefaultEffect, effectDef } from "./effects";
import type { EffectSpec } from "./types";

export const SOUND_EFFECTS_MARKER = "/* lovelace:sound-effects */";

export interface SoundExpressionParts {
  sourceExpression: string;
  effects: EffectSpec[];
}

/** Split only arrows at expression depth zero. Strings and comments are kept
 * byte-for-byte, so an unsupported synth expression can safely pass through. */
function splitStages(expression: string): string[] {
  const arrows = scan(expression).arrows;
  return arrows.map((at, index) => expression.slice(index ? arrows[index - 1]! + 2 : 0, at))
    .concat(expression.slice((arrows.length ? arrows[arrows.length - 1]! : -2) + 2));
}

function scan(expression: string): { arrows: number[]; marker: number } {
  const arrows: number[] = [];
  let marker = -1, depth = 0, quote = "", escaped = false, blockDepth = 0, lineComment = false;
  for (let i = 0; i < expression.length; i++) {
    const c = expression[i]!, n = expression[i + 1];
    if (lineComment) { if (c === "\n") lineComment = false; continue; }
    if (quote) {
      if (escaped) escaped = false;
      else if (c === "\\") escaped = true;
      else if (c === quote) quote = "";
      continue;
    }
    if (blockDepth) {
      if (c === "/" && n === "*") { blockDepth++; i++; }
      else if (c === "*" && n === "/") { blockDepth--; i++; }
      continue;
    }
    if (c === '"' || c === "'") { quote = c; continue; }
    if (depth === 0 && expression.startsWith(SOUND_EFFECTS_MARKER, i)) { marker = i; i += SOUND_EFFECTS_MARKER.length - 1; continue; }
    if (c === "/" && n === "/") { lineComment = true; i++; continue; }
    if (c === "/" && n === "*") { blockDepth = 1; i++; continue; }
    if (c === "(" || c === "[" || c === "{") depth++;
    else if (c === ")" || c === "]" || c === "}") depth = Math.max(0, depth - 1);
    else if (depth === 0 && c === "-" && n === ">") { arrows.push(i); i++; }
  }
  return { arrows, marker };
}

function numericEffect(stage: string): EffectSpec | null {
  const match = stage.trim().match(/^([A-Za-z_][A-Za-z0-9_]*)\s*\(([\s\S]*)\)$/);
  if (!match) return null;
  const def = effectDef(match[1]!);
  if (!def) return null;
  const raw = match[2]!.trim();
  const args = raw === "" ? [] : raw.split(",").map((arg) => arg.trim());
  const numeric = /^[+-]?(?:\d+(?:\.\d*)?|\.\d+)(?:[eE][+-]?\d+)?$/;
  if (args.length !== def.params.length || args.some((arg) => !numeric.test(arg))) return null;
  return { kind: match[1]!, params: args.map(Number) };
}

/** Read the explicitly managed sound-FX suffix. Existing expressions are only
 * inferred when effects follow an ADSR voice boundary; filters and envelopes
 * that form the instrument itself are never silently pulled into the rack. */
export function readSoundExpressionEffects(expression: string): SoundExpressionParts {
  const markerAt = scan(expression).marker;
  if (markerAt >= 0) {
    const sourceExpression = expression.slice(0, markerAt).trim().replace(/\s*->\s*$/, "");
    const suffix = expression.slice(markerAt + SOUND_EFFECTS_MARKER.length).trim().replace(/^->\s*/, "");
    const effects = splitStages(suffix).map(numericEffect);
    return effects.every((effect) => effect != null)
      ? { sourceExpression, effects: effects as EffectSpec[] }
      : { sourceExpression: expression, effects: [] };
  }
  const stages = splitStages(expression);
  let boundary = -1;
  for (let i = stages.length - 1; i >= 0; i--) {
    if (/^\s*adsr\s*\(/.test(stages[i]!)) { boundary = i; break; }
  }
  if (boundary < 0 || boundary === stages.length - 1) return { sourceExpression: expression, effects: [] };
  const parsed = stages.slice(boundary + 1).map(numericEffect);
  if (!parsed.every((effect) => effect != null)) return { sourceExpression: expression, effects: [] };
  return {
    sourceExpression: expression.slice(0, scan(expression).arrows[boundary]).replace(/\s+$/, ""),
    effects: parsed as EffectSpec[],
  };
}

export function writeSoundExpressionEffects(expression: string, effects: EffectSpec[]): string {
  const { sourceExpression } = readSoundExpressionEffects(expression);
  const valid = effects.filter((effect) => effect != null && effectDef(effect.kind)
    && Array.isArray(effect.params) && effect.params.length === effectDef(effect.kind)!.params.length
    && effect.params.every(Number.isFinite) && effect.enabled !== false);
  if (valid.length === 0) return sourceExpression;
  const suffix = valid.map((effect) => `${effect.kind}(${effect.params.join(", ")})`).join(" -> ");
  const source = sourceExpression.trim();
  const separator = /\/\/[^\n]*$/.test(source) ? "\n" : " ";
  return `${source}${separator}${SOUND_EFFECTS_MARKER} -> ${suffix}`;
}

/** Append one catalog effect to a sound expression without touching its source. */
export function appendSoundExpressionEffect(expression: string, kind: string): string {
  if (!effectDef(kind)) return expression;
  const current = readSoundExpressionEffects(expression).effects;
  return writeSoundExpressionEffects(expression, [...current, createDefaultEffect(kind)]);
}

/** Append a serialized browser chain, ignoring non-catalog entries. */
export function appendSoundExpressionEffects(expression: string, effects: EffectSpec[]): string {
  const valid = effects.filter((effect) => {
    const def = effectDef(effect?.kind);
    return !!def && Array.isArray(effect.params) && effect.params.length === def.params.length
      && effect.params.every(Number.isFinite) && effect.enabled !== false;
  });
  if (valid.length === 0) return expression;
  return writeSoundExpressionEffects(expression, [...readSoundExpressionEffects(expression).effects, ...valid]);
}

/** Replace the instrument source while retaining both the chosen source's own
 * post-envelope effects and the rack already attached to the current sound. */
export function replaceSoundExpressionSource(currentExpression: string, newSource: string): string {
  const retained = readSoundExpressionEffects(currentExpression).effects;
  const chosen = readSoundExpressionEffects(newSource);
  if (retained.length === 0) return newSource;
  return writeSoundExpressionEffects(chosen.sourceExpression, [...chosen.effects, ...retained]);
}

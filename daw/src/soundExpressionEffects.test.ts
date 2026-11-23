import { describe, expect, it } from "vitest";
import { readSoundExpressionEffects, replaceSoundExpressionSource, writeSoundExpressionEffects } from "./soundExpressionEffects";

describe("sound expression effects", () => {
  it("leaves an unmarked voice chain intact", () => {
    const expression = "saw(@pitch) -> lpf(900, 0.4) -> adsr(0.01, 0.2, 0.7, 0.3)";
    expect(readSoundExpressionEffects(expression)).toEqual({ sourceExpression: expression, effects: [] });
  });

  it("recognises a conservative numeric suffix after ADSR", () => {
    const expression = "saw(@pitch) -> adsr(0.01, 0.2, 0.7, 0.3) -> reverb(0.7, 0.5, 0.3)";
    expect(readSoundExpressionEffects(expression).effects).toEqual([{ kind: "reverb", params: [0.7, 0.5, 0.3] }]);
  });

  it("preserves opaque source while round-tripping managed effects", () => {
    const source = 'fm(sine(@pitch), custom("a -> b", 2)) -> mystery(foo(1, 2))';
    const written = writeSoundExpressionEffects(source, [{ kind: "saturate", params: [0.4] }]);
    expect(readSoundExpressionEffects(written)).toEqual({ sourceExpression: source, effects: [{ kind: "saturate", params: [0.4] }] });
    expect(writeSoundExpressionEffects(written, [])).toBe(source);
  });

  it("does not edit a marked suffix containing unsupported source", () => {
    const expression = "saw(@pitch) /* lovelace:sound-effects */ -> plugin_fx(modulator)";
    expect(readSoundExpressionEffects(expression)).toEqual({ sourceExpression: expression, effects: [] });
  });

  it("does not mistake marker text inside a quoted path for the marker", () => {
    const expression = 'file("samples/* lovelace:sound-effects */.wav") -> adsr(0.1, 0.2, 0.8, 0.3)';
    expect(readSoundExpressionEffects(expression)).toEqual({ sourceExpression: expression, effects: [] });
  });

  it("ignores malformed and bypassed dropped effects", async () => {
    const { appendSoundExpressionEffects } = await import("./soundExpressionEffects");
    const source = "sine(@pitch)";
    expect(appendSoundExpressionEffects(source, [
      { kind: "saturate", params: undefined as unknown as number[] },
      { kind: "saturate", params: [0.5], enabled: false },
    ])).toBe(source);
  });

  it("removing the managed suffix restores the exact opaque source", () => {
    const source = '  custom_voice("x -> y", nested(1, 2))  ';
    const managed = writeSoundExpressionEffects(source, [{ kind: "saturate", params: [0.4] }]);
    expect(writeSoundExpressionEffects(managed, [])).toBe(source.trim());
  });

  it("ignores marker comments nested inside source calls", () => {
    const expression = "custom(foo(/* lovelace:sound-effects */ 1)) -> adsr(0.1, 0.2, 0.8, 0.3)";
    expect(readSoundExpressionEffects(expression)).toEqual({ sourceExpression: expression, effects: [] });
  });

  it("ignores arrows in line comments and places managed effects on a live line", () => {
    const source = "sine(@pitch) // -> adsr(1, 2, 3, 4)";
    const written = writeSoundExpressionEffects(source, [{ kind: "saturate", params: [0.4] }]);
    expect(written).toContain("\n/* lovelace:sound-effects */ -> saturate(0.4)");
    expect(readSoundExpressionEffects(written).effects).toHaveLength(1);
  });

  it("ignores arrows and marker text in nested block comments", () => {
    const expression = "sine(@pitch) /* outer /* lovelace:sound-effects */ -> fake() */ -> adsr(0.1, 0.2, 0.8, 0.3)";
    expect(readSoundExpressionEffects(expression)).toEqual({ sourceExpression: expression, effects: [] });
  });

  it("round-trips finite scientific and leading-decimal parameters", () => {
    const expression = "sine(@pitch) /* lovelace:sound-effects */ -> saturate(1e-7)";
    expect(readSoundExpressionEffects(expression).effects[0]?.params).toEqual([1e-7]);
    expect(readSoundExpressionEffects("sine(@pitch) /* lovelace:sound-effects */ -> saturate(.25)").effects[0]?.params).toEqual([.25]);
  });

  it("keeps a preset's delay before the sound's existing rack", () => {
    const current = "sine(@pitch) /* lovelace:sound-effects */ -> chorus(0.3, 2, 0.5)";
    const preset = "saw(@pitch) -> adsr(0.01, 0.2, 0.7, 0.3) -> delay(0.2, 0.3, 0.4)";
    expect(readSoundExpressionEffects(replaceSoundExpressionSource(current, preset)).effects.map(({ kind }) => kind)).toEqual(["delay", "chorus"]);
  });

  it("keeps a chosen preset byte-for-byte when there is no prior rack", () => {
    const preset = "saw(@pitch) -> adsr(0.01, 0.2, 0.7, 0.3) -> delay(0.2, 0.3, 0.4)";
    expect(replaceSoundExpressionSource("sine(@pitch)", preset)).toBe(preset);
  });
});

describe("a curve on an effect inside a sound", () => {
  const curve = [{ beat: 0, value: 8000 }, { beat: 4, value: 200 }];

  it("writes the curve into the sound's text, in beats, and reads it back", () => {
    const text = writeSoundExpressionEffects("saw(@pitch)", [{ kind: "lpf", params: [8000, 0.4], param_automation: { 0: curve } }]);
    expect(text).toBe("saw(@pitch) /* lovelace:sound-effects */ -> lpf(line { 0: 8000, 4beats: 200 }, 0.4)");
    const [effect] = readSoundExpressionEffects(text).effects;
    expect(effect).toEqual({ kind: "lpf", params: [8000, 0.4], param_automation: { 0: curve } });
  });

  it("keeps the curve's shape", () => {
    const shaped = curve.map((point) => ({ ...point, curve: "exponential" as const }));
    const text = writeSoundExpressionEffects("saw(@pitch)", [{ kind: "lpf", params: [8000, 0.4], param_automation: { 0: shaped } }]);
    expect(text).toContain('lpf(curve("exponential") { 0: 8000, 4beats: 200 }, 0.4)');
    expect(readSoundExpressionEffects(text).effects[0]!.param_automation![0]!.map((p) => p.curve)).toEqual(["exponential", "exponential"]);
  });
});

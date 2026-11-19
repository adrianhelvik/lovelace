import { describe, it, expect } from "vitest";
import {
  isSampleInstrument,
  parseSampleEdit,
  buildSampleEdit,
  nudgeSampleTranspose,
  resetSampleTranspose,
  setSampleStretch,
  setSampleTrim,
  toggleSampleReverse,
  setSampleFade,
  toggleSampleNormalize,
  nudgeSampleGain,
  resetSampleGain,
  parseSampleWarp,
  buildSampleInstrument,
  clipTimeMap,
  type ClipTimeMap,
  readVocalEdit,
  samplePath,
  vocalReadOnlyReason,
  writeVocalEdit,
  type SampleEdit,
} from "./warp";
import { readSoundExpressionEffects } from "./soundExpressionEffects";
import fixtures from "./vocalFixtures.json";
import { defaultVocalEdit, formatVocalArgs, type VocalEdit } from "./vocal";

describe("isSampleInstrument", () => {
  it("recognizes sample instruments and rejects synths", () => {
    expect(isSampleInstrument('file("vox.wav")')).toBe(true);
    expect(isSampleInstrument('file("vox.wav") -> adsr(0,0,1,0)')).toBe(true);
    expect(isSampleInstrument('gain(file("v.wav"), -3) -> reverb(0.3)')).toBe(true);
    expect(isSampleInstrument("saw(440hz) -> lpf(1000hz)")).toBe(false);
    expect(isSampleInstrument("sine(220hz)")).toBe(false);
  });
});

describe("parse / build round-trip", () => {
  it("a bare sample stays bare", () => {
    const e = parseSampleEdit('file("takes/v.wav")')!;
    expect(e.path).toBe("takes/v.wav");
    expect(buildSampleEdit(e)).toBe('file("takes/v.wav")');
  });

  it("reads every wrapper in the full canonical chain", () => {
    const expr =
      'gain(normalize(fade(pitch(stretch(reverse(trim(file("v.wav"), 2.5, 6)), 1.5), -3), 0.02, 0.1)), -4) -> adsr(0,0,1,0.1)';
    const e = parseSampleEdit(expr)!;
    expect(e).toMatchObject({
      path: "v.wav",
      trimStart: 2.5,
      trimEnd: 6,
      reverse: true,
      factor: 1.5,
      semitones: -3,
      fadeIn: 0.02,
      fadeOut: 0.1,
      normalize: true,
      gainDb: -4,
      tail: "adsr(0,0,1,0.1)",
    } satisfies Partial<SampleEdit>);
    // Round-trips to the same canonical form.
    expect(buildSampleEdit(e)).toBe(expr);
  });

  it("omits identity wrappers", () => {
    const e: SampleEdit = {
      path: "v.wav",
      trimStart: null,
      trimEnd: null,
      reverse: false,
      factor: 1,
      semitones: 0,
      fadeIn: 0,
      fadeOut: 0,
      normalize: false,
      gainDb: 0,
      tail: "",
    };
    expect(buildSampleEdit(e)).toBe('file("v.wav")');
  });

  it("returns null for non-sample expressions", () => {
    expect(parseSampleEdit("saw(440hz) -> lpf(1000hz)")).toBeNull();
    expect(parseSampleWarp("sine(220hz)")).toBeNull();
  });

  it("emits canonical order regardless of edit application order", () => {
    let expr = 'file("v.wav")';
    expr = nudgeSampleGain(expr, -3);
    expr = toggleSampleReverse(expr);
    expr = setSampleTrim(expr, 1, 2);
    expr = nudgeSampleTranspose(expr, 5);
    // Innermost→outermost: trim, reverse, pitch, gain.
    expect(expr).toBe('gain(pitch(reverse(trim(file("v.wav"), 1, 2)), 5), -3)');
  });
});

describe("warp helpers preserve other edits (the data-loss guard)", () => {
  // The bug this prevents: the old buildSampleInstrument knew only path/
  // semitones/factor, so running Transpose after adding a trim/fade/gain would
  // silently drop them. Every warp helper must now round-trip the full chain.
  const full =
    'gain(normalize(fade(trim(file("v.wav"), 1, 5), 0.01, 0.05)), -6) -> adsr(0,0,1,0)';

  it("nudgeSampleTranspose keeps trim/fade/normalize/gain", () => {
    const out = nudgeSampleTranspose(full, 7);
    const e = parseSampleEdit(out)!;
    expect(e.semitones).toBe(7);
    expect(e).toMatchObject({ trimStart: 1, trimEnd: 5, fadeIn: 0.01, fadeOut: 0.05, normalize: true, gainDb: -6 });
  });

  it("setSampleStretch keeps the rest", () => {
    const e = parseSampleEdit(setSampleStretch(full, 2))!;
    expect(e.factor).toBe(2);
    expect(e.normalize).toBe(true);
    expect(e.gainDb).toBe(-6);
  });

  it("resetSampleTranspose only clears the transpose", () => {
    const withPitch = nudgeSampleTranspose(full, 4);
    const e = parseSampleEdit(resetSampleTranspose(withPitch))!;
    expect(e.semitones).toBe(0);
    expect(e.gainDb).toBe(-6);
    expect(e.trimStart).toBe(1);
  });
});

describe("clip-edit helpers", () => {
  it("setSampleTrim sets and clears, normalizing inverted/negative input", () => {
    let expr = setSampleTrim('file("v.wav")', 6, 2); // inverted → sorted
    expect(expr).toBe('trim(file("v.wav"), 2, 6)');
    expr = setSampleTrim(expr, -1, 3); // negative start clamps to 0
    expect(expr).toBe('trim(file("v.wav"), 0, 3)');
    expr = setSampleTrim(expr, null, null); // clear
    expect(expr).toBe('file("v.wav")');
  });

  it("toggleSampleReverse flips on and off", () => {
    const on = toggleSampleReverse('file("v.wav")');
    expect(on).toBe('reverse(file("v.wav"))');
    expect(toggleSampleReverse(on)).toBe('file("v.wav")');
  });

  it("setSampleFade sets both edges and clears at zero", () => {
    let expr = setSampleFade('file("v.wav")', 0.02, 0.1);
    expect(expr).toBe('fade(file("v.wav"), 0.02, 0.1)');
    expr = setSampleFade(expr, 0, 0);
    expect(expr).toBe('file("v.wav")');
  });

  it("toggleSampleNormalize flips", () => {
    const on = toggleSampleNormalize('file("v.wav")');
    expect(on).toBe('normalize(file("v.wav"))');
    expect(toggleSampleNormalize(on)).toBe('file("v.wav")');
  });

  it("nudgeSampleGain accumulates and clamps; reset clears", () => {
    let expr = nudgeSampleGain('file("v.wav")', -3);
    expr = nudgeSampleGain(expr, -3);
    expect(expr).toBe('gain(file("v.wav"), -6)');
    expr = nudgeSampleGain(expr, 1000); // clamps to +40
    expect(expr).toBe('gain(file("v.wav"), 40)');
    expect(resetSampleGain(expr)).toBe('file("v.wav")');
  });

  it("helpers are no-ops on non-sample expressions", () => {
    const synth = "saw(440hz) -> lpf(1000hz)";
    expect(toggleSampleReverse(synth)).toBe(synth);
    expect(nudgeSampleGain(synth, -3)).toBe(synth);
    expect(setSampleTrim(synth, 1, 2)).toBe(synth);
  });
});

describe("backward-compatible warp view", () => {
  it("parseSampleWarp projects the warp fields", () => {
    const w = parseSampleWarp('pitch(stretch(file("v.wav"), 1.5), -3) -> adsr(0,0,1,0)')!;
    expect(w).toEqual({ path: "v.wav", semitones: -3, factor: 1.5, tail: "adsr(0,0,1,0)" });
  });

  it("buildSampleInstrument emits the warp-only chain", () => {
    expect(buildSampleInstrument({ path: "v.wav", semitones: 12, factor: 1, tail: "" })).toBe(
      'pitch(file("v.wav"), 12)',
    );
  });
});

describe("vocal wrapper", () => {
  const full =
    'gain(fade(trim(vocal(file("v.wav"), key: "A minor", tune: 0.8, notes: [{ at: 1, length: 0.5, pitch: 62 }]), 2, 6), 0.01, 0.05), -3) -> adsr(0,0,1,0)';

  it("reads the vocal text as the innermost wrapper and keeps the path", () => {
    const e = parseSampleEdit(full)!;
    expect(e).toMatchObject({
      path: "v.wav",
      vocal: 'key: "A minor", tune: 0.8, notes: [{ at: 1, length: 0.5, pitch: 62 }]',
      trimStart: 2,
      trimEnd: 6,
      fadeIn: 0.01,
      fadeOut: 0.05,
      gainDb: -3,
      tail: "adsr(0,0,1,0)",
    } satisfies Partial<SampleEdit>);
    expect(buildSampleEdit(e)).toBe(full);
    expect(samplePath(full)).toBe("v.wav");
  });

  it("keeps the vocal text through the other edit helpers", () => {
    expect(setSampleTrim(full, 1, 3)).toContain('trim(vocal(file("v.wav"), key: "A minor"');
    expect(parseSampleEdit(nudgeSampleTranspose(full, 2))!.vocal).toBe(parseSampleEdit(full)!.vocal);
  });

  it("reads and writes every fixture through a clip expression", () => {
    for (const fixture of fixtures) {
      expect(readVocalEdit(fixture.text)).toEqual(fixture.edit);
      expect(writeVocalEdit('file("take.wav")', fixture.edit as VocalEdit)).toBe(fixture.text);
    }
  });

  it("writes the vocal edit innermost and keeps every other wrapper", () => {
    const next = writeVocalEdit('gain(trim(file("v.wav"), 2, 6), -3)', { ...defaultVocalEdit(), tune: 1 });
    expect(next).toBe('gain(trim(vocal(file("v.wav"), tune: 1), 2, 6), -3)');
  });

  it("removes the wrapper for a neutral edit", () => {
    expect(writeVocalEdit(full, defaultVocalEdit())).toBe(
      'gain(fade(trim(file("v.wav"), 2, 6), 0.01, 0.05), -3) -> adsr(0,0,1,0)',
    );
  });

  it("gives the default edit to a sample with no vocal wrapper", () => {
    expect(readVocalEdit('trim(file("v.wav"), 1, 2)')).toEqual(defaultVocalEdit());
    expect(readVocalEdit('vocal(file("v.wav"))')).toEqual(defaultVocalEdit());
    expect(readVocalEdit("saw(440hz)")).toBeNull();
  });

  it("returns null for vocal text the editor does not model, and other edits leave it alone", () => {
    const handWritten = 'trim(vocal(file("v.wav"), tune: amount * 2), 1, 2)';
    expect(readVocalEdit(handWritten)).toBeNull();
    expect(setSampleTrim(handWritten, 0, 4)).toBe('trim(vocal(file("v.wav"), tune: amount * 2), 0, 4)');
  });

  it("returns null for a vocal wrapper that is not directly around the file", () => {
    expect(readVocalEdit('vocal(trim(file("v.wav"), 1, 2), tune: 1)')).toBeNull();
  });

  it("does not mistake a path or key that says vocal for the wrapper", () => {
    expect(readVocalEdit('file("vocal(take).wav")')).toEqual(defaultVocalEdit());
    expect(samplePath('file("my \\"vocal\\".wav")')).toBe('my "vocal".wav');
  });
});

describe("vocal edits change only the source", () => {
  const tune = { ...defaultVocalEdit(), tune: 1 };

  it("keeps a wrapper argument the reader does not understand", () => {
    expect(writeVocalEdit('gain(file("take.wav"), -3 - 3)', tune)).toBe('gain(vocal(file("take.wav"), tune: 1), -3 - 3)');
  });

  it("keeps both trims of a clip trimmed twice", () => {
    expect(writeVocalEdit('trim(trim(file("take.wav"), 1, 5), 1, 2)', tune))
      .toBe('trim(trim(vocal(file("take.wav"), tune: 1), 1, 5), 1, 2)');
  });

  it("keeps wrappers it does not know, their spacing and the chain after the arrow", () => {
    expect(writeVocalEdit('wobble( file( "take.wav" ) , speed: 2 ) -> reverb(0.3)', tune))
      .toBe('wobble( vocal(file( "take.wav" ), tune: 1) , speed: 2 ) -> reverb(0.3)');
  });

  it("finds the file in a path with quotes, backslashes and parentheses", () => {
    const expr = 'gain(file("C:\\\\takes\\\\a \\"(b)\\".wav"), 2)';
    const written = writeVocalEdit(expr, tune);
    expect(written).toBe('gain(vocal(file("C:\\\\takes\\\\a \\"(b)\\".wav"), tune: 1), 2)');
    expect(readVocalEdit(written)).toEqual(tune);
  });

  it("goes back to the bare file for a neutral edit and touches nothing else", () => {
    expect(writeVocalEdit('gain(vocal(file("take.wav"), tune: 1), -3 - 3)', defaultVocalEdit())).toBe('gain(file("take.wav"), -3 - 3)');
  });

  it("only looks for the source before the arrow", () => {
    const expr = 'file("take.wav") -> convolve(file("room.wav"))';
    expect(vocalReadOnlyReason(expr)).toBeNull();
    expect(writeVocalEdit(expr, tune)).toBe('vocal(file("take.wav"), tune: 1) -> convolve(file("room.wav"))');
  });

  it("is read-only and says why when there is no single file it can change", () => {
    const cases: [string, string][] = [
      ['mix(file("a.wav"), file("b.wav"))', "This clip uses more than one file, so the editor cannot tell which take to change."],
      ["file(take)", "The file in this clip has no written path, so the editor cannot open the take."],
      ["saw(440hz)", "This clip has no file, so there is no take to edit."],
      ['vocal(trim(file("v.wav"), 1, 2), tune: 1)', "The vocal edit in this clip is not directly around its file, so the editor leaves it alone."],
      ['vocal(file("v.wav"), tune: amount * 2)', "This vocal edit was written in source. Change it in the source editor."],
    ];
    for (const [expr, reason] of cases) {
      expect(vocalReadOnlyReason(expr), expr).toBe(reason);
      expect(readVocalEdit(expr), expr).toBeNull();
      expect(writeVocalEdit(expr, tune), expr).toBe(expr);
    }
  });

  it("does not take a word that ends in file for the file", () => {
    expect(writeVocalEdit('mix(wavetable_file("w.wav"), file("take.wav"))', tune)).toBe('mix(wavetable_file("w.wav"), vocal(file("take.wav"), tune: 1))');
  });

  it("changes nothing outside the source, for any chain of wrappers", () => {
    let state = 11;
    const next = () => { state = (state * 1103515245 + 12345) % 2147483648; return state / 2147483648; };
    const pick = <T,>(items: readonly T[]) => items[Math.floor(next() * items.length)]!;
    const space = () => pick(["", " ", "  "]);
    const wrappers: ((inner: string) => string)[] = [
      (inner) => `trim(${space()}${inner},${space()}1, 2)`,
      (inner) => `gain(${inner}, -3 - 3)`,
      (inner) => `reverse(${inner})`,
      (inner) => `stretch(${inner}, amount)`,
      (inner) => `wobble(${inner}, label: "a (b) \\"c\\"", depth: [1, (2)])`,
      (inner) => `pitch(${space()}${inner}${space()}, 2)`,
    ];
    const sources = ['file("take.wav")', 'file( "a \\"(b)\\".wav" )', 'vocal(file("take.wav"), tune: 0.5)'];
    for (let round = 0; round < 300; round++) {
      const source = pick(sources);
      let expr = source;
      for (let depth = Math.floor(next() * 5); depth > 0; depth--) expr = pick(wrappers)(expr);
      if (next() < 0.3) expr += " -> adsr(0, 0, 1, 0)";
      const at = expr.indexOf(source);
      const edit = { ...defaultVocalEdit(), tune: Math.round(next() * 100) / 100, harmony: pick([0, 2]) };
      const written = writeVocalEdit(expr, edit);
      const fileText = source.startsWith("vocal(") ? 'file("take.wav")' : source;
      const args = formatVocalArgs(edit);
      expect(written, expr).toBe(expr.slice(0, at) + (args ? `vocal(${fileText}, ${args})` : fileText) + expr.slice(at + source.length));
      expect(readVocalEdit(written), written).toEqual(edit);
    }
  });
});

describe("clipTimeMap", () => {
  const pairs = (expr: string, take: number) => {
    const map = clipTimeMap(expr, take)!;
    expect(map, expr).not.toBeNull();
    for (const seconds of [0, 0.4, 1.75, map.length]) {
      expect(map.toClip(map.toFile(seconds)), `${expr} at ${seconds}`).toBeCloseTo(seconds, 9);
    }
    return map;
  };

  it("maps clip time to file time and back for every mix of reverse, trim and stretch", () => {
    for (const reversed of [false, true]) {
      for (const trimmed of [false, true]) {
        for (const factor of [1, 2, 0.5]) {
          let expr = 'file("v.wav")';
          if (trimmed) expr = `trim(${expr}, 2, 6)`;
          if (reversed) expr = `reverse(${expr})`;
          if (factor !== 1) expr = `stretch(${expr}, ${factor})`;
          pairs(expr, 10);
        }
      }
    }
  });

  it("plays a reversed take from its end, with and without a trim", () => {
    const whole = pairs('reverse(file("take.wav"))', 10);
    expect(whole.toClip(2)).toBeCloseTo(8);
    expect(whole.toFile(8)).toBeCloseTo(2);
    const trimmed = pairs('stretch(reverse(trim(file("take.wav"), 2, 6)), 2)', 10);
    expect(trimmed.length).toBe(8);
    expect(trimmed.toFile(0)).toBe(6);
    expect(trimmed.toFile(8)).toBe(2);
  });

  it("holds a stretch factor to the range the engine applies, a quarter to four", () => {
    expect(pairs('stretch(file("take.wav"), 10)', 10).length).toBe(40);
    expect(pairs('stretch(file("take.wav"), 0.1)', 10).length).toBe(2.5);
    expect(pairs('stretch(file("take.wav"), 2)', 10).length).toBe(20);
  });

  it("follows a trim inside a trim", () => {
    const map = pairs('trim(trim(file("take.wav"), 1, 5), 1, 2)', 10);
    expect(map.toFile(0)).toBe(2);
    expect(map.length).toBe(1);
  });

  it("ends a trim at the end of the take", () => {
    expect(pairs('trim(file("take.wav"), 2, 60)', 10).length).toBe(8);
  });

  it("ignores wrappers that do not move time, whatever their arguments", () => {
    const map = pairs('gain(normalize(fade(pitch(vocal(file("v.wav"), tune: 1), 2), 0.1, 0.1)), -3 - 3)', 10);
    expect(map.toFile(3)).toBe(3);
  });

  it("does not guess when a wrapper or an argument is not one it knows", () => {
    for (const expr of [
      'wobble(trim(file("v.wav"), 1, 2))',
      'trim(file("v.wav"), 1 + 1, 2)',
      'stretch(file("v.wav"), amount)',
      'trim(file("v.wav"), 3, 2)',
      'mix(file("a.wav"), file("b.wav"))',
    ]) {
      expect(clipTimeMap(expr, 10), expr).toBeNull();
    }
    expect(clipTimeMap('reverse(file("v.wav"))', 0)).toBeNull();
  });
});

describe("numbers in the clip text", () => {
  it("never writes an exponent, NaN or Infinity for the clip edits", () => {
    for (const text of [
      setSampleTrim('file("a.wav")', 0, 1e21),
      setSampleStretch('file("a.wav")', Number.NaN),
      nudgeSampleGain('file("a.wav")', Number.NaN),
      setSampleFade('file("a.wav")', Number.POSITIVE_INFINITY, 1e-7),
    ]) {
      expect(text).not.toMatch(/e[+-]|NaN|Infinity/);
    }
  });
});

describe("comments in clip text", () => {
  const tune = { ...defaultVocalEdit(), tune: 1 };

  it("does not take a file inside a block comment for the take", () => {
    const expr = '{ /* file("wrong.wav") -> */ file("take.wav") }';
    expect(vocalReadOnlyReason(expr)).toBeNull();
    expect(samplePath(expr)).toBe("take.wav");
    expect(writeVocalEdit(expr, tune)).toBe('{ /* file("wrong.wav") -> */ vocal(file("take.wav"), tune: 1) }');
  });

  it("leaves a comment after the source alone", () => {
    const expr = 'trim(file("take.wav") /* file("b.wav") */, 1, 2) // file("c.wav")';
    expect(samplePath(expr)).toBe("take.wav");
    expect(writeVocalEdit(expr, tune)).toBe('trim(vocal(file("take.wav"), tune: 1) /* file("b.wav") */, 1, 2) // file("c.wav")');
    expect(clipTimeMap(expr, 10)!.toFile(0)).toBe(1);
  });

  it("reads a line comment with a quote in it as a comment", () => {
    const expr = 'gain(file("take.wav"), -3) // the "loud" take\n';
    expect(samplePath(expr)).toBe("take.wav");
    expect(writeVocalEdit(expr, tune)).toBe('gain(vocal(file("take.wav"), tune: 1), -3) // the "loud" take\n');
  });

  it("reads a string that holds a comment opener as a string", () => {
    const expr = 'file("a/*b.wav") -> reverb(0.3)';
    expect(samplePath(expr)).toBe("a/*b.wav");
    expect(writeVocalEdit(expr, tune)).toBe('vocal(file("a/*b.wav"), tune: 1) -> reverb(0.3)');
  });

  it("nests block comments as the language does", () => {
    const expr = '/* outer /* inner */ file("wrong.wav") */ file("take.wav")';
    expect(samplePath(expr)).toBe("take.wav");
    expect(vocalReadOnlyReason(expr)).toBeNull();
  });
});

describe("clipTimeMap after the arrow", () => {
  it("follows a take reversed by the arrow", () => {
    const map = clipTimeMap('file("take.wav") -> reverse', 10)!;
    expect(map.toClip(2)).toBeCloseTo(8);
    expect(map.toFile(8)).toBeCloseTo(2);
    expect(writeVocalEdit('file("take.wav") -> reverse', { ...defaultVocalEdit(), tune: 1 })).toBe('vocal(file("take.wav"), tune: 1) -> reverse');
  });

  it("keeps time through the DAW's effects and the stages that keep time", () => {
    const map = clipTimeMap('trim(file("take.wav"), 1, 3) -> lpf(2000, 0.4) -> adsr(0, 0, 1, 0) -> normalize -> reverb(0.3, 0.5, 0.4)', 10)!;
    expect(map.toFile(0.5)).toBe(1.5);
    expect(map.length).toBe(2);
  });

  it("does not guess the timing of a stage it does not know or that the engine rejects", () => {
    for (const expr of [
      'file("take.wav") -> wobble(2)',
      'file("take.wav") -> trim(1, 2)',
      'file("take.wav") -> stretch(2)',
      'file("take.wav") -> reverse()',
      'file("take.wav") -> my_effect',
    ]) {
      expect(clipTimeMap(expr, 10), expr).toBeNull();
    }
  });
});

describe("identifiers in clip text", () => {
  const tune = { ...defaultVocalEdit(), tune: 1 };

  it("does not take a name that ends in file, in any script, for file", () => {
    for (const expr of ['éfile("take.wav")', 'my_file("take.wav")', '_file("take.wav")', 'file2("take.wav")', 'fileé("take.wav")', 'x2file("take.wav")']) {
      expect(vocalReadOnlyReason(expr), expr).toBe("This clip has no file, so there is no take to edit.");
      expect(writeVocalEdit(expr, tune), expr).toBe(expr);
      expect(samplePath(expr), expr).toBeNull();
    }
  });

  it("does not take a method called file for the file function", () => {
    expect(vocalReadOnlyReason('take.file("take.wav")')).toBe("This clip has no file, so there is no take to edit.");
  });

  it("finds a real file right after an operator or a bracket with no space", () => {
    expect(writeVocalEdit('gain(file("take.wav"),-3)', tune)).toBe('gain(vocal(file("take.wav"), tune: 1),-3)');
    expect(writeVocalEdit('[file("take.wav")]', tune)).toBe('[vocal(file("take.wav"), tune: 1)]');
    expect(samplePath('0..file("take.wav")')).toBe("take.wav");
  });

  it("reads a call whose name uses letters beyond ASCII", () => {
    expect(clipTimeMap('trim(file("take.wav"), 1, 2) -> éffect(1)', 10)).toBeNull();
    expect(clipTimeMap('trim(file("take.wav"), 1, 2)', 10)!.toFile(0)).toBe(1);
  });
});

describe("stages after the arrow that the engine runs", () => {
  // Each stage the time map follows, with why the engine accepts it after a
  // sample (`OpCode::Arrow` in src/vm/dispatch.rs).
  const accepted: [string, string, (map: ClipTimeMap) => void][] = [
    ["reverse", "a bare native is called with the sample, and reverse(sample) plays it backwards", (map) => expect(map.toFile(0)).toBe(10)],
    ["normalize", "a bare native is called with the sample, and normalize(sample) keeps its time", (map) => expect(map.toFile(3)).toBe(3)],
    ["lpf(2000, 0.4)", "an effect of the DAW, called with its own parameters, joins the channel strip", (map) => expect(map.toFile(3)).toBe(3)],
    ["saturate(0.4)", "an effect of the DAW, called with its own parameters, joins the channel strip", (map) => expect(map.toFile(3)).toBe(3)],
    ["adsr(0, 0, 1, 0)", "adsr with its four arguments is None, and the arrow passes the sample through", (map) => expect(map.toFile(3)).toBe(3)],
    ["ar(0.1, 0.2)", "ar with its two arguments is None, and the arrow passes the sample through", (map) => expect(map.toFile(3)).toBe(3)],
  ];
  for (const [stage, reason, check] of accepted) {
    it(`follows "${stage}" because ${reason}`, () => {
      const map = clipTimeMap(`file("take.wav") -> ${stage}`, 10);
      expect(map).not.toBeNull();
      check(map!);
    });
  }

  it("does not follow a stage the engine does not run", () => {
    for (const stage of ["vocal", "lpf(2000)", "lpf", "adsr(0, 0, 1)", "ar(0.1)", "trim(1, 2)", "stretch(2)", "reverse()", "wobble(2)"]) {
      expect(clipTimeMap(`file("take.wav") -> ${stage}`, 10), stage).toBeNull();
    }
  });
});

describe("the effect rack's comment in clip text", () => {
  const marked = 'trim(file("take.wav"), 1, 3) /* lovelace:sound-effects */ -> saturate(0.4)';

  it("finds the source and writes a vocal edit in front of the comment", () => {
    expect(vocalReadOnlyReason(marked)).toBeNull();
    expect(writeVocalEdit(marked, { ...defaultVocalEdit(), tune: 1 }))
      .toBe('trim(vocal(file("take.wav"), tune: 1), 1, 3) /* lovelace:sound-effects */ -> saturate(0.4)');
  });

  it("follows the time through the comment and the effect", () => {
    const map = clipTimeMap(marked, 10)!;
    expect(map.toFile(0.5)).toBe(1.5);
    expect(map.length).toBe(2);
  });

  it("keeps the comment through the clip helpers, so the effect rack still finds its effects", () => {
    for (const edited of [setSampleTrim(marked, 0, 2), toggleSampleReverse(marked), nudgeSampleGain(marked, -3), setSampleStretch(marked, 2)]) {
      expect(edited).toContain(" /* lovelace:sound-effects */ -> saturate(0.4)");
      expect(readSoundExpressionEffects(edited).effects.map((effect) => effect.kind)).toEqual(["saturate"]);
    }
  });
});

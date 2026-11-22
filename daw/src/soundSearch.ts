const LOCAL_SEARCH_FILLER = new Set([
  "a",
  "an",
  "and",
  "for",
  "or",
  "please",
  "sound",
  "sounds",
  "the",
  "with",
]);

/** Everyday names for drum sounds, each turned into the word the sound
 *  names use. "hi-hat", "hihat" and "hh" all find "Noise Hat". */
const EVERYDAY_NAMES: ReadonlyArray<[RegExp, string]> = [
  [/\bhi[\s-]?hats?\b|\bhh\b|\bcymbals?\b/g, "hat"],
  [/\b(?:bass|kick)[\s-]?drums?\b|\bbd\b|\b808s?\b/g, "kick"],
  [/\bsnare[\s-]?drums?\b|\bsd\b/g, "snare"],
  [/\bclaps?\b/g, "snare"],
];

/** Tokens used by the ordinary, offline preset filter. Intent words such as
 * `less` and `more` remain significant so local search never reverses them. */
export function localSoundSearchTokens(query: string): string[] {
  return EVERYDAY_NAMES.reduce((text, [pattern, word]) => text.replace(pattern, word), query.toLowerCase())
    .match(/[\p{L}\p{N}]+/gu)
    ?.filter((token) => !LOCAL_SEARCH_FILLER.has(token)) ?? [];
}

/** Conservative local matching: every meaningful word must start a word of
 * the fields. This keeps exact search predictable while giving punctuation and
 * filler words sensible behavior. Semantic interpretation remains an explicit
 * opt-in action. */
export function matchesLocalSoundSearch(query: string, fields: readonly string[]): boolean {
  return rankSearch(query, [fields], (values) => ({ name: values.join(" ") })).length > 0;
}

/** Exported for local-vs-semantic evaluation without coupling benchmarks to
 *  UI. The first field is the name. */
export function rankLocalSoundSearch<T>(
  query: string,
  candidates: readonly T[],
  fields: (candidate: T) => readonly string[],
): T[] {
  return rankSearch(query, candidates, (candidate) => {
    const [name = "", ...text] = fields(candidate);
    return { name, text };
  });
}

/** The fields a ranked search reads, from the most telling to the least:
 *  the name, then everyday words people search with, then any other text
 *  such as a description. */
export interface SearchFields {
  name: string;
  words?: readonly string[];
  text?: readonly string[];
}

/** How much a token found in each field counts. A match in the name beats a
 *  match in the everyday words, which beats a match in the text. */
const FIELD_WEIGHT = { name: 4, words: 2, text: 1 } as const;

function wordsOf(value: string): string[] {
  return value.toLowerCase().match(/[\p{L}\p{N}]+/gu) ?? [];
}

/** True when a word of `words` starts with `token`, or with its singular.
 *  "eq" finds "EQ" and "equalizer", but not "frequencies". */
function wordStartFound(words: readonly string[], token: string): boolean {
  const singular = token.length > 3 && token.endsWith("s") ? token.slice(0, -1) : null;
  return words.some((word) => word.startsWith(token) || (singular != null && word.startsWith(singular)));
}

/** The candidates every query word finds, best first. A query word finds a
 *  candidate when a word of one of its fields starts with it. `everyday`
 *  turns phrases people type into the words the fields use, such as "low cut"
 *  into "lowcut". Candidates with the same score keep their order. */
export function rankSearch<T>(
  query: string,
  candidates: readonly T[],
  fields: (candidate: T) => SearchFields,
  everyday: ReadonlyArray<readonly [RegExp, string]> = EVERYDAY_NAMES,
): T[] {
  const rewritten = everyday.reduce((text, [pattern, word]) => text.replace(pattern, word), query.toLowerCase());
  const tokens = wordsOf(rewritten).filter((token) => !LOCAL_SEARCH_FILLER.has(token));
  if (tokens.length === 0) return [...candidates];
  return candidates
    .map((candidate, index) => {
      const f = fields(candidate);
      const name = wordsOf(f.name), words = (f.words ?? []).flatMap(wordsOf), text = (f.text ?? []).flatMap(wordsOf);
      let score = 0;
      for (const token of tokens) {
        const best = wordStartFound(name, token) ? FIELD_WEIGHT.name
          : wordStartFound(words, token) ? FIELD_WEIGHT.words
            : wordStartFound(text, token) ? FIELD_WEIGHT.text : 0;
        if (best === 0) return null;
        score += best;
      }
      return { candidate, index, score };
    })
    .filter((entry): entry is { candidate: T; index: number; score: number } => entry != null)
    .sort((a, b) => b.score - a.score || a.index - b.index)
    .map((entry) => entry.candidate);
}

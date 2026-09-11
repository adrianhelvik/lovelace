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

/** Tokens used by the ordinary, offline preset filter. Intent words such as
 * `less` and `more` remain significant so local search never reverses them. */
export function localSoundSearchTokens(query: string): string[] {
  return query
    .toLowerCase()
    .match(/[\p{L}\p{N}]+/gu)
    ?.filter((token) => !LOCAL_SEARCH_FILLER.has(token)) ?? [];
}

/** Conservative local matching: every meaningful word must occur. This keeps
 * exact search predictable while giving punctuation and filler words sensible
 * behavior. Semantic interpretation remains an explicit opt-in action. */
export function matchesLocalSoundSearch(query: string, fields: readonly string[]): boolean {
  const tokens = localSoundSearchTokens(query);
  if (tokens.length === 0) return true;
  const haystack = fields.join(" ").toLowerCase();
  return tokens.every((token) => haystack.includes(token));
}

/** Exported for local-vs-semantic evaluation without coupling benchmarks to UI. */
export function rankLocalSoundSearch<T>(
  query: string,
  candidates: readonly T[],
  fields: (candidate: T) => readonly string[],
): T[] {
  const tokens = localSoundSearchTokens(query);
  return candidates
    .map((candidate, index) => {
      const values = fields(candidate);
      const haystack = values.join(" ").toLowerCase();
      const score = tokens.reduce((sum, token) => sum + (haystack.includes(token) ? 1 : 0), 0);
      return { candidate, index, score, matches: tokens.length === 0 || score === tokens.length };
    })
    .filter((entry) => entry.matches)
    .sort((a, b) => b.score - a.score || a.index - b.index)
    .map((entry) => entry.candidate);
}

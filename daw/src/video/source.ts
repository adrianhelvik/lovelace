export interface Span {
  start: number;
  end: number;
}

export interface Token extends Span {
  text: string;
}

export interface Line extends Span {
  id: number;
  indent: string;
  tokens: Token[];
  comment: number | null;
}

export interface Block {
  head: Line;
  body: Line[];
}

export interface Edit extends Span {
  text: string;
}

function commentStart(line: string): number | null {
  let quoted = false;
  const first = line.length - line.trimStart().length;
  for (let i = first; i < line.length; i++) {
    if (line[i] === '"') quoted = !quoted;
    if (quoted) continue;
    if (line.startsWith("//", i) && line[i - 1] !== ":") return i;
    if (line[i] !== "#") continue;
    const hexLength = /^[a-f\d]*/i.exec(line.slice(i + 1))?.[0].length ?? 0;
    if (i === first || (hexLength !== 6 && hexLength !== 8)) return i;
    i += hexLength;
  }
  return null;
}

function tokenize(raw: string, offset: number): Token[] {
  const tokens: Token[] = [];
  let quoted = false;
  let depth = 0;
  let start = 0;
  for (let i = 0; i <= raw.length; i++) {
    const char = raw[i];
    if (char === undefined || (!quoted && depth === 0 && /\s/.test(char))) {
      if (i > start) tokens.push({ start: offset + start, end: offset + i, text: raw.slice(start, i) });
      start = i + 1;
      continue;
    }
    if (char === '"') quoted = !quoted;
    if (!quoted && char === "(") depth++;
    if (!quoted && char === ")") depth = Math.max(0, depth - 1);
  }
  return tokens;
}

export function readBlocks(source: string): Block[] {
  const blocks: Block[] = [];
  let start = 0;
  for (const [id, raw] of source.split("\n").entries()) {
    const commentAt = commentStart(raw);
    const tokens = tokenize(raw.slice(0, commentAt ?? undefined), start);
    const indent = raw.slice(0, raw.length - raw.trimStart().length);
    const end = Math.min(source.length, start + raw.length + 1);
    const line = { id, tokens, indent, start, end, comment: commentAt === null ? null : start + commentAt };
    start = end;
    if (tokens.length === 0) continue;
    if (indent === "") {
      blocks.push({ head: line, body: [] });
    } else {
      blocks[blocks.length - 1]?.body.push(line);
    }
  }
  return blocks;
}

export function attributes(source: string, line: Line, from: number): Map<string, Token> {
  const values = new Map<string, Token>();
  let key: string | undefined;
  let previous: Token | undefined;
  for (const token of line.tokens.slice(from)) {
    const assignment = /^([\w-]+)=/.exec(token.text);
    if (assignment?.[1]) {
      key = assignment[1];
      previous = { ...token, start: token.start + assignment[0].length, text: token.text.slice(assignment[0].length) };
    } else if (key && previous && continuesValue(key, previous.text, token.text)) {
      const start = previous.text ? previous.start : token.start;
      previous = { start, end: token.end, text: source.slice(start, token.end) };
    } else {
      if (/^[a-z]/i.test(token.text)) values.set(token.text, { ...token, text: "" });
      key = undefined;
      previous = undefined;
    }
    if (key && previous) values.set(key, previous);
  }
  return values;
}

function continuesValue(key: string, value: string, next: string): boolean {
  return !value || /[,\-+*/]$/.test(value) || /^[,+*/]/.test(next) || next === "-"
    || (key === "rotation" && next === "deg")
    || (key === "size" && (/x$/.test(value) || /^x(?:\d|$)/.test(next)));
}

export function changeAttribute(line: Line, key: string, value: string, previous?: Token): Edit {
  if (previous) return { start: previous.start, end: previous.end, text: value };
  const at = line.tokens[line.tokens.length - 1]?.end ?? line.start;
  return { start: at, end: at, text: ` ${key}=${value}` };
}

export function applyEdits(source: string, edits: Edit[]): string {
  for (const { start, end, text } of edits.slice().reverse().sort((a, b) => b.start - a.start)) {
    source = source.slice(0, start) + text + source.slice(end);
  }
  return source;
}

export function newline(source: string): string {
  return /\r?\n/.exec(source)?.[0] ?? "\n";
}

export function insertLines(source: string, at: number, lines: string[]): Edit {
  const eol = newline(source);
  const needsSeparator = at > 0 && source[at - 1] !== "\n";
  const needsTerminator = at < source.length || source.endsWith("\n");
  return { start: at, end: at, text: (needsSeparator ? eol : "") + lines.join(eol) + (needsTerminator ? eol : "") };
}

export function eraseLine(line: Line): Edit {
  // Leave an inline comment in place when its declaration is removed.
  return line.comment === null
    ? { start: line.start, end: line.end, text: "" }
    : { start: line.start + line.indent.length, end: line.comment, text: "" };
}

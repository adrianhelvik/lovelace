import {
  applyEdits, attributes, changeAttribute, eraseLine, insertLines, newline, readBlocks,
  type Block, type Edit, type Line, type Token,
} from "./source";

interface Point {
  x: number;
  y: number;
}

interface Size {
  width: number;
  height: number;
}

export interface VideoLayerPatch {
  position?: Point;
  size?: Size;
  rotation?: number;
  opacity?: number;
  blend?: string;
  blur?: number;
  fill?: string;
  text?: string;
  mediaOffset?: number;
  mediaSpeed?: number;
}

export interface VideoLayer {
  /** Zero-based physical line number in the current source. */
  id: number;
  name: string;
  kind: "place" | "group" | "instance";
  shape: string | null;
  position: (Point & { kind: "at" | "center" }) | null;
  size: Size | null;
  rotation: number | null;
  opacity: number | null;
  /** Null when nothing is said, or something that is not a known mode. */
  blend: string | null;
  blur: number | null;
  fill: string | null;
  text: string | null;
  media: {
    kind: "image" | "video";
    path: string;
    filename: string;
    offset: number | null;
    speed: number | null;
  } | null;
  editable: Record<keyof VideoLayerPatch, boolean>;
}

export interface VideoTrack {
  id: number;
  target: string;
  property: string;
  start: string;
  end: string;
  /** Null when it goes on from where the thing is. */
  from: string | null;
  /** Values it passes on the way. */
  through: string[];
  /** The last value. For something that enters or leaves, how it does so. */
  to: string;
  ease: string | null;
}

export interface VideoTimeline {
  duration: string | null;
  fps: number | null;
  bpm: number | null;
  cues: { name: string; time: string }[];
  tracks: VideoTrack[];
}

export interface VideoShot {
  id: number;
  path: string;
  duration: string | null;
  transition: string | null;
  section: string | null;
}

export interface VideoSource {
  width: number | null;
  height: number | null;
  layers: VideoLayer[];
  timeline: VideoTimeline | null;
  sequenceFps: number | null;
  shots: VideoShot[];
}

export const VIDEO_EASINGS = [
  "linear", "in", "out", "in-out", "in-quad", "out-quad", "in-out-quad",
  "in-cubic", "out-cubic", "in-out-cubic", "in-sine", "out-sine", "in-out-sine",
  "out-back", "in-out-back", "out-bounce", "out-elastic", "spring",
] as const;

export const VIDEO_BLENDS = [
  "normal", "multiply", "screen", "overlay", "darken", "lighten", "color-dodge", "color-burn",
  "hard-light", "soft-light", "difference", "exclusion", "hue", "saturation", "color", "luminosity",
];

const numberPattern = /[+-]?(?:\d+\.?\d*|\.\d+)(?:[eE][+-]?\d+)?/i.source;
const numberLiteral = new RegExp(`^${numberPattern}$`, "i");
const rotationLiteral = new RegExp(`^(${numberPattern})(\\s*deg)?$`, "i");
const coordinates = new RegExp(`^(${numberPattern})(\\s*,\\s*)(${numberPattern})$`, "i");
const dimensions = new RegExp(`^(${numberPattern})(\\s*x\\s*)(${numberPattern})$`, "i");
const timeLiteral = new RegExp(`^(${numberPattern})(ms|s|beats?|bars?)?$`, "i");
const identifier = /^[a-z][\w-]*$/i;
const hex = /^#(?:[a-f\d]{6}|[a-f\d]{8})$/i;
const simpleFill = (value: string) =>
  hex.test(value) || value === "none" || value === "transparent" || /^currentcolor$/i.test(value);
const keyword = (line: Line) => line.tokens[0]?.text;
const unquote = (value: string) => value.replace(/^"([^"]*)"$/, "$1");

function scalar(raw?: string): number | null {
  if (!raw || !numberLiteral.test(raw)) return null;
  const value = Number(raw);
  return Number.isFinite(value) ? value : null;
}

function pair(pattern: RegExp, raw?: string): [number, number] | null {
  const match = raw?.match(pattern);
  const first = scalar(match?.[1]);
  const second = scalar(match?.[3]);
  return first === null || second === null ? null : [first, second];
}

function measure(raw?: string): Size | null {
  const size = pair(dimensions, raw);
  return size ? { width: size[0], height: size[1] } : null;
}

function operation(block: Block | undefined, name: string): Line | undefined {
  return block?.body.slice().reverse().find((line) => keyword(line) === name);
}

function filename(path: string): string {
  return path.split(/[/\\]/).pop() ?? "";
}

function localMediaPath(path: string): boolean {
  const scheme = /^([a-z][\w+.-]*):/i.exec(path.trimStart())?.[1];
  const drive = /^[a-z]:[/\\]/i.test(path);
  return Boolean(filename(path))
    && (!scheme || drive)
    && !path.startsWith("//")
    && Array.from(path).every((char) => char !== '"' && char.charCodeAt(0) >= 32 && char.charCodeAt(0) !== 127);
}

function numericOperation(line: Line | undefined, fallback: number): number | null {
  if (!line) return fallback;
  if (line.tokens.length !== 2) return null;
  const value = scalar(line.tokens[1]?.text);
  return value === null ? null : Math.max(0, value);
}

type StyleName = "opacity" | "blend" | "blur";

/** A style is `opacity=0.5` on the line of a placement or `opacity 0.5` below
 * it. Groups only have the first, and a placement falls back to its shape. */
function readStyle(name: StyleName, attrs: Map<string, Token>, block?: Block, definition?: Block) {
  const attr = attrs.get(name);
  const own = attr ? undefined : operation(block, name);
  const line = own ?? operation(definition, name);
  const text = attr ? attr.text : line?.tokens.length === 2 ? line.tokens[1]?.text : undefined;
  return { attr, own, text, said: Boolean(attr ?? line) };
}

function readLayer(source: string, block: Block, shapes: Map<string, Block>) {
  const { head } = block;
  const kind = keyword(head);
  const name = head.tokens[1]?.text;
  if (!name || (kind !== "place" && kind !== "group" && kind !== "instance")) return null;

  const attrs = attributes(source, head, 2);
  const shape = attrs.get(kind === "instance" ? "from" : "shape")?.text ?? null;
  const definition = kind === "place" && shape ? shapes.get(shape) : undefined;
  const template = definition && attributes(source, definition.head, 2).get("template")?.text;
  const ownFill = kind === "place" ? operation(block, "fill") : undefined;
  const ownContent = kind === "place" ? operation(block, "content") : undefined;
  const content = ownContent ?? operation(definition, "content");
  const contentToken = content?.tokens[1]?.text;
  const textEditable = template === "text"
    && (!content || (content.tokens.length === 2 && /^"[^"]*"$/.test(contentToken ?? "")));
  const mediaKind = template === "image" || template === "video" ? template : null;
  const srcLine = mediaKind && (operation(block, "src") ?? operation(definition, "src"));
  const path = srcLine ? unquote(srcLine.tokens.slice(1).map(({ text }) => text).join(" ")) : "";
  const ownFrom = mediaKind === "video" ? operation(block, "from") : undefined;
  const ownSpeed = mediaKind === "video" ? operation(block, "speed") : undefined;
  const offsetValue = mediaKind === "video" ? numericOperation(ownFrom ?? operation(definition, "from"), 0) : null;
  const speed = mediaKind === "video" ? numericOperation(ownSpeed ?? operation(definition, "speed"), 1) : null;
  const media: VideoLayer["media"] = mediaKind && path
    ? { kind: mediaKind, path, filename: filename(path), offset: offsetValue, speed }
    : null;
  const localVideo = mediaKind === "video" && localMediaPath(path);
  const fillLine = ownFill ?? operation(definition, "fill");
  const style = (name: StyleName) =>
    readStyle(name, attrs, kind === "place" ? block : undefined, definition);
  const styles = { opacity: style("opacity"), blend: style("blend"), blur: style("blur") };
  const fill = fillLine?.tokens[1]?.text ?? null;
  const angle = attrs.get("rotation");
  const rotation = kind === "instance" ? null : scalar(angle?.text.match(rotationLiteral)?.[1]);
  const opacity = scalar(styles.opacity.text);
  const blur = scalar(styles.blur.text);
  const blend = VIDEO_BLENDS.find((mode) => mode === styles.blend.text) ?? null;
  const positionKey = kind === "place" && attrs.has("center") ? "center" : "at";
  const offset = attrs.get(positionKey);
  const at = pair(coordinates, offset?.text);
  const position = at ? { x: at[0], y: at[1], kind: positionKey } as const : null;
  const size = kind === "group" ? null : measure(attrs.get("size")?.text);
  const independentPosition = kind !== "place" || !["on", "from", "to", "above", "below"].some((key) => attrs.has(key));
  const independentSize = kind !== "place" || !["from", "to", "radius"].some((key) => attrs.has(key));
  const styleEditable = (name: StyleName, value: number | string | null) =>
    kind !== "instance" && (!styles[name].said || value !== null);

  const layer: VideoLayer = {
    id: head.id, name, kind, shape, position, size, rotation, opacity, blend, blur, fill,
    text: textEditable ? unquote(contentToken ?? "") : null, media,
    editable: {
      position: independentPosition && (!offset || position !== null),
      size: kind !== "group" && independentSize && (!attrs.has("size") || size !== null),
      rotation: kind !== "instance" && (!angle || rotation !== null),
      opacity: styleEditable("opacity", opacity),
      blend: styleEditable("blend", blend),
      blur: kind === "place" && styleEditable("blur", blur),
      fill: kind === "place" && !mediaKind && (!fillLine || (fillLine.tokens.length === 2 && fill !== null && simpleFill(fill))),
      text: textEditable,
      mediaOffset: localVideo && offsetValue !== null,
      mediaSpeed: localVideo && speed !== null,
    },
  };
  return { layer, attrs, positionKey, styles, ownFill, ownContent, ownFrom, ownSpeed };
}

function findShapes(blocks: Block[]): Map<string, Block> {
  const shapes = new Map<string, Block>();
  for (const block of blocks) {
    const name = block.head.tokens[1]?.text;
    if (name && keyword(block.head) === "shape") shapes.set(name, block);
  }
  return shapes;
}

export const VIDEO_LOOKS = ["fade", "rise", "fall", "left", "right", "pop", "type"];

export function isShowing(track: Pick<VideoTrack, "property">): boolean {
  return track.property === "enter" || track.property === "leave";
}

function readTrack(line: Line) {
  const [span, ...rest] = line.tokens;
  const [start, end] = span?.text.split("..") ?? [];
  const ease = rest.filter((token) => token.text.startsWith("ease="));
  const words = rest.filter((token) => !/^(ease|stagger|by)=/.test(token.text));
  const [target, property] = words;
  if (!span || !start || !end || !target) return null;
  const common = { id: line.id, target: target.text, start, end, ease: ease[ease.length - 1]?.text.slice(5) ?? null };

  if (property && isShowing({ property: property.text })) {
    if (words.length > 3) return null;
    const look = words[2] ?? null;
    const usual = target.text.includes(".") ? "pop" : "fade";
    const track: VideoTrack = { ...common, property: property.text, from: null, through: [], to: look?.text ?? usual };
    return { track, span, from: null, stops: [], to: look, verb: property, ease };
  }

  const alone = target.text === "scheme" || /\.(camera|exposure)$/.test(target.text);
  const values = words.slice(alone ? 1 : 2);
  const from = values[0]?.text === "->" ? null : values.shift();
  const stops = values.filter((_, index) => index % 2 === 1);
  const arrows = values.filter((_, index) => index % 2 === 0);
  const to = stops[stops.length - 1];
  if (from === undefined || !to || (!alone && !property) || arrows.length !== stops.length
    || arrows.some(({ text }) => text !== "->") || stops.some(({ text }) => text === "->")) return null;
  const track: VideoTrack = {
    ...common, property: alone ? "" : (property?.text ?? ""),
    from: from?.text ?? null, through: stops.slice(0, -1).map(({ text }) => text), to: to.text,
  };
  return { track, span, from, stops, to, verb: null, ease };
}

function readCue(line: Line) {
  const [, name, time] = line.tokens;
  return keyword(line) === "cue" && name && time ? { name: name.text, time: time.text } : null;
}

function readShot(source: string, line: Line): VideoShot | null {
  const path = line.tokens[1]?.text;
  if (keyword(line) !== "shot" || !path) return null;
  const attrs = attributes(source, line, 2);
  const section = attrs.get("section")?.text;
  return {
    id: line.id, path: unquote(path), duration: attrs.get("duration")?.text ?? null,
    transition: attrs.get("transition")?.text ?? null, section: section ? unquote(section) : null,
  };
}

export function parseVideoSource(source: string): VideoSource {
  const blocks = readBlocks(source);
  const shapes = findShapes(blocks);
  const canvas = blocks.find((block) => keyword(block.head) === "documentsize");
  const size = measure(canvas?.head.tokens[1]?.text);
  const timeline = blocks.find((block) => keyword(block.head) === "timeline");
  const timelineAttrs = timeline ? attributes(source, timeline.head, 1) : null;
  const sequences = blocks.filter((block) => keyword(block.head) === "sequence");
  const firstSequence = sequences[0];
  return {
    width: size?.width ?? null, height: size?.height ?? null,
    layers: blocks.flatMap((block) => readLayer(source, block, shapes)?.layer ?? []),
    timeline: timeline ? {
      duration: timelineAttrs?.get("duration")?.text ?? null,
      fps: scalar(timelineAttrs?.get("fps")?.text),
      bpm: scalar(timelineAttrs?.get("bpm")?.text),
      cues: timeline.body.flatMap((line) => readCue(line) ?? []),
      tracks: timeline.body.flatMap((line) => readTrack(line)?.track ?? []),
    } : null,
    sequenceFps: firstSequence ? scalar(attributes(source, firstSequence.head, 1).get("fps")?.text) : null,
    shots: sequences.flatMap((block) => block.body.flatMap((line) => readShot(source, line) ?? [])),
  };
}

function finitePair(first: number, second: number): boolean {
  return Number.isFinite(first) && Number.isFinite(second);
}

function formatPair(pattern: RegExp, original: string | undefined, first: number, second: number, separator: string): string {
  const match = original?.match(pattern);
  const left = match?.[1] !== undefined && Number(match[1]) === first ? match[1] : first;
  const right = match?.[3] !== undefined && Number(match[3]) === second ? match[3] : second;
  return `${left}${match?.[2] ?? separator}${right}`;
}

function lastLine(block: Block): Line {
  return block.body[block.body.length - 1] ?? block.head;
}

export function editVideoLayer(source: string, id: number, patch: VideoLayerPatch): string {
  const blocks = readBlocks(source);
  const block = blocks.find(({ head }) => head.id === id);
  const record = block && readLayer(source, block, findShapes(blocks));
  if (!block || !record) return source;
  const { layer, attrs, positionKey, styles, ownFill, ownContent, ownFrom, ownSpeed } = record;
  const { editable, kind } = layer;
  const edits: Edit[] = [];
  const operations: string[] = [];
  const attr = (key: string, value: string) => edits.push(changeAttribute(block.head, key, value, attrs.get(key)));
  const style = (key: string, value: string, line?: Line) => {
    const token = line?.tokens[1];
    if (token) edits.push({ ...token, text: value });
    else operations.push(`${block.body[0]?.indent ?? "  "}${key} ${value}`);
  };
  // Written where it already is, since saying it in both places is an error.
  const restyle = (name: StyleName, value: string) => {
    if (kind === "group" || styles[name].attr) attr(name, value);
    else style(name, value, styles[name].own);
  };
  const { position, size, rotation, opacity, blend, blur, fill, text, mediaOffset, mediaSpeed } = patch;
  if (editable.position && position && finitePair(position.x, position.y)
    && (position.x !== layer.position?.x || position.y !== layer.position?.y)) {
    attr(positionKey, formatPair(coordinates, attrs.get(positionKey)?.text, position.x, position.y, ","));
  }
  if (editable.size && size && finitePair(size.width, size.height)
    && (size.width !== layer.size?.width || size.height !== layer.size?.height)) {
    attr("size", formatPair(dimensions, attrs.get("size")?.text, size.width, size.height, "x"));
  }
  if (editable.rotation && rotation !== undefined && Number.isFinite(rotation) && rotation !== layer.rotation) {
    const previous = attrs.get("rotation");
    const suffix = previous ? (previous.text.match(rotationLiteral)?.[2] ?? "") : "deg";
    attr("rotation", `${rotation}${suffix}`);
  }
  if (editable.opacity && opacity !== undefined && opacity >= 0 && opacity <= 1 && opacity !== layer.opacity) {
    restyle("opacity", String(opacity));
  }
  if (editable.blend && blend !== undefined && VIDEO_BLENDS.includes(blend) && blend !== layer.blend) {
    restyle("blend", blend);
  }
  if (editable.blur && blur !== undefined && Number.isFinite(blur) && blur >= 0 && blur !== layer.blur) {
    restyle("blur", String(blur));
  }
  if (editable.fill && fill !== undefined && simpleFill(fill) && fill !== layer.fill) style("fill", fill, ownFill);
  if (editable.text && text !== undefined && !/["\r\n]/.test(text) && text !== layer.text) {
    style("content", `"${text}"`, ownContent);
  }
  if (editable.mediaOffset && mediaOffset !== undefined && Number.isFinite(mediaOffset)
    && mediaOffset >= 0 && mediaOffset !== layer.media?.offset) {
    style("from", String(mediaOffset), ownFrom);
  }
  if (editable.mediaSpeed && mediaSpeed !== undefined && Number.isFinite(mediaSpeed)
    && mediaSpeed >= 0 && mediaSpeed !== layer.media?.speed) {
    style("speed", String(mediaSpeed), ownSpeed);
  }
  if (operations.length) edits.push(insertLines(source, lastLine(block).end, operations));
  return applyEdits(source, edits);
}

export type VideoPrimitive = "rect" | "ellipse" | "text";
export interface VideoPrimitiveOptions extends Partial<Point>, Partial<Size> {
  name?: string;
  fill?: string;
  text?: string;
}

function uniqueName(blocks: Block[], preferred: string): string {
  const declarations = new Set(["place", "shape", "group", "instance", "frame", "boolean", "createlink", "component"]);
  const names = new Set(blocks.flatMap(({ head, body }) => [head, ...body].flatMap((line) => {
    const name = line.tokens[1]?.text;
    return declarations.has(keyword(line) ?? "") && name ? [name] : [];
  })));
  let name = preferred;
  for (let i = 2; names.has(name); i++) name = `${preferred}-${i}`;
  return name;
}

function appendBlock(source: string, lines: string[]): string {
  return applyEdits(source, [insertLines(source, source.length, source.trim() ? ["", ...lines] : lines)]);
}

export function addVideoPrimitive(source: string, kind: VideoPrimitive, options: VideoPrimitiveOptions = {}): string {
  const { name = kind, x = 40, y = 40, width = 160, height = 100, fill = "#7c89f5", text = "Text" } = options;
  if (!identifier.test(name) || !finitePair(x, y) || !finitePair(width, height) || width <= 0 || height <= 0
    || !simpleFill(fill) || (kind === "text" && /["\r\n]/.test(text))) return source;
  const safeName = uniqueName(readBlocks(source), name);
  const extra = kind === "text" ? [`  content "${text}"`, "  font-size 32"] : [];
  return appendBlock(source, [
    `shape ${safeName} template=${kind === "rect" ? "rectangle" : kind}`,
    ...extra,
    `  fill ${fill}`,
    `place ${safeName} shape=${safeName} at=${x},${y} size=${width}x${height}`,
  ]);
}

export function addVideoMedia(source: string, path: string, width: number, height: number): string {
  if (!localMediaPath(path) || !finitePair(width, height) || width <= 0 || height <= 0) return source;
  const file = filename(path);
  const extension = /\.(png|jpe?g|gif|webp|svg|mp4|mov|webm|m4v)$/i.exec(file)?.[1]?.toLowerCase();
  if (!extension) return source;

  const blocks = readBlocks(source);
  const canvas = blocks.find(({ head }) => keyword(head) === "documentsize");
  const size = measure(canvas?.head.tokens[1]?.text);
  const canvasWidth = size?.width ?? 100;
  const canvasHeight = size?.height ?? 100;
  if (canvasWidth <= 0 || canvasHeight <= 0) return source;
  const scale = Math.min(1, canvasWidth / width, canvasHeight / height);
  const fittedWidth = Number((width * scale).toPrecision(12));
  const fittedHeight = Number((height * scale).toPrecision(12));
  if (fittedWidth <= 0 || fittedHeight <= 0) return source;

  const template = /^(mp4|mov|webm|m4v)$/.test(extension) ? "video" : "image";
  const slug = file.slice(0, -(extension.length + 1)).toLowerCase().replace(/[^a-z0-9]+/g, "-").replace(/^-|-$/g, "");
  const preferred = /^[a-z]/.test(slug) ? slug : slug ? `${template}-${slug}` : template;
  const name = uniqueName(blocks, preferred);
  return appendBlock(source, [
    `shape ${name} template=${template}`,
    `  src "${path}"`,
    "  fit contain",
    `place ${name} shape=${name} center=${canvasWidth / 2},${canvasHeight / 2} size=${fittedWidth}x${fittedHeight}`,
  ]);
}

function layerBlock(blocks: Block[], id: number): Block | undefined {
  return blocks.find(({ head }) => head.id === id && head.tokens.length >= 2
    && ["place", "group", "instance"].includes(keyword(head) ?? ""));
}

export function deleteVideoLayer(source: string, id: number): string {
  const blocks = readBlocks(source);
  const block = layerBlock(blocks, id);
  if (!block) return source;
  const removed = [block.head, ...block.body];
  const namedNodes = ["place", "group", "instance", "frame", "boolean"];
  const names = new Set(removed.flatMap((line) => {
    const name = line.tokens[1]?.text;
    return name && namedNodes.includes(keyword(line) ?? "") ? [name] : [];
  }));
  const isReferenced = blocks.some((other) => {
    if (other === block) return false;
    if (keyword(other.head) === "timeline") {
      return other.body.some((line) => names.has(readTrack(line)?.track.target ?? ""));
    }
    return [other.head, ...other.body].some((line) => {
      if (keyword(line) !== "place") return false;
      const attrs = attributes(source, line, 2);
      return ["above", "below", "textpath", "at", "on"].some((key) => {
        const reference = attrs.get(key)?.text;
        const name = key === "at" || key === "on"
          ? /^[a-z][\w-]*\./i.exec(reference ?? "")?.[0].slice(0, -1) : reference;
        return names.has(name ?? "");
      });
    });
  });
  return isReferenced ? source : applyEdits(source, removed.map(eraseLine));
}

export function duplicateVideoLayer(source: string, id: number): string {
  const blocks = readBlocks(source);
  const block = layerBlock(blocks, id);
  const name = block?.head.tokens[1];
  // Nested groups can contain globally named placements and cross-references.
  if (!block || !name || (keyword(block.head) === "group" && block.body.length > 0)) return source;
  const { start } = block.head;
  const { end } = lastLine(block);
  const copy = source.slice(start, name.start) + uniqueName(blocks, `${name.text}-copy`) + source.slice(name.end, end);
  const separator = source[end - 1] === "\n" ? "" : newline(source);
  return applyEdits(source, [{ start: end, end, text: separator + copy }]);
}

function readTime(raw: string): { value: number; units: "seconds" | "beats" } | null {
  const match = raw.match(timeLiteral);
  const value = scalar(match?.[1]);
  if (value === null || value < 0) return null;
  switch (match?.[2]) {
    case "ms": return { value: value / 1000, units: "seconds" };
    case "bar":
    case "bars": return { value: value * 4, units: "beats" };
    case "beat":
    case "beats": return { value, units: "beats" };
    case "s":
    case undefined: return { value, units: "seconds" };
    default: return null;
  }
}

type ResolveSeconds = (time: string) => number | null;

function validSpan(start: string, end: string, timeline: Map<string, Token>, resolveSeconds?: ResolveSeconds): boolean {
  const first = readTime(start);
  const last = readTime(end);
  if (start.endsWith(".") || /\s|\.\./.test(start + end)) return false;
  if (first && last && first.units === last.units) return last.value >= first.value;
  const resolvedStart = resolveSeconds?.(start);
  const resolvedEnd = resolveSeconds?.(end);
  if (resolvedStart != null && resolvedEnd != null) return resolvedEnd >= resolvedStart;
  if (!first || !last) return false;
  const bpm = scalar(timeline.get("bpm")?.text);
  // An attached score can supply the tempo during native resolution.
  if (bpm === null && timeline.has("audio")) return true;
  const seconds = (time: typeof first) => time.units === "seconds" ? time.value : time.value * 60 / (bpm ?? 120);
  return seconds(last) >= seconds(first);
}

function positiveTime(value: string): boolean {
  return (readTime(value)?.value ?? 0) > 0;
}

function validEasing(ease: string): boolean {
  return ease === "ease" || VIDEO_EASINGS.some((curve) =>
    ease === curve || (curve !== "linear" && curve !== "spring" && ease === `ease-${curve}`));
}

function endpoint(track: Pick<VideoTrack, "target" | "property">, value: string): boolean {
  if (!value || /\s/.test(value)) return false;
  if (track.target === "scheme") return identifier.test(value);
  if (track.target === "token") return hex.test(value) || value === "transparent";
  if (track.target === "camera") {
    if (track.property === "zoom") return scalar(value) !== null;
    if (track.property === "pan") return pair(coordinates, value) !== null;
    const items = value.split(",");
    return track.property === "view" && items.length === 4 && items.every((item) => scalar(item) !== null);
  }
  switch (track.property) {
    case "enter":
    case "leave": return VIDEO_LOOKS.includes(value);
    case "at":
    case "offset": return pair(coordinates, value) !== null;
    case "size": return measure(value) !== null;
    case "scale": return scalar(value) !== null || pair(coordinates, value) !== null;
    case "rotation": return scalar(value.match(rotationLiteral)?.[1]) !== null;
    case "opacity":
    case "blur": return scalar(value) !== null;
    case "fill":
    case "stroke": return hex.test(value) || value === "transparent";
    default: return false;
  }
}

export function isVideoTrackLiteral(track: VideoTrack, edge: "from" | "to"): boolean {
  const value = track[edge];
  return value !== null && endpoint(track, value);
}

function timelineBlock(source: string): Block | undefined {
  return readBlocks(source).find(({ head }) => keyword(head) === "timeline");
}

/** Resize the page without rewriting any artwork or moving the origin. */
export function editVideoCanvas(source: string, size: Size): string {
  const declarations = readBlocks(source).filter(({ head }) => keyword(head) === "documentsize");
  const token = declarations[0]?.head.tokens[1];
  if (declarations.length !== 1 || !token || !measure(token.text)) return source;
  if (![size.width, size.height].every((value) => Number.isSafeInteger(value) && value > 0)) return source;
  return applyEdits(source, [{ ...token, text: `${size.width}x${size.height}` }]);
}

export function editVideoTimeline(source: string, patch: { duration?: string; fps?: number }): string {
  const { duration, fps } = patch;
  if ((duration !== undefined && !positiveTime(duration))
    || (fps !== undefined && (!Number.isFinite(fps) || fps <= 0))) return source;
  const block = timelineBlock(source);
  if (!block) return appendBlock(source, [`timeline duration=${duration ?? "6s"} fps=${fps ?? 30}`]);

  const attrs = attributes(source, block.head, 1);
  const edits: Edit[] = [];
  if (duration !== undefined) edits.push(changeAttribute(block.head, "duration", duration, attrs.get("duration")));
  if (fps !== undefined) edits.push(changeAttribute(block.head, "fps", String(fps), attrs.get("fps")));
  return applyEdits(source, edits);
}

export type VideoTrackPatch = Partial<Pick<VideoTrack, "start" | "end" | "through" | "to" | "ease"> & { from: string }>;

export function editVideoTrack(source: string, id: number, patch: VideoTrackPatch, resolveSeconds?: ResolveSeconds): string {
  const block = timelineBlock(source);
  const line = block?.body.find((entry) => entry.id === id);
  const parsed = line && readTrack(line);
  if (!parsed || !block || !line) return source;

  const { track, span, from, stops, to, verb, ease } = parsed;
  const edits: Edit[] = [];
  if (patch.start !== undefined || patch.end !== undefined) {
    const start = patch.start ?? track.start;
    const end = patch.end ?? track.end;
    if (validSpan(start, end, attributes(source, block.head, 1), resolveSeconds)) {
      edits.push({ ...span, text: `${start}..${end}` });
    }
  }
  if (patch.from !== undefined && from && endpoint(track, from.text) && endpoint(track, patch.from)) {
    edits.push({ ...from, text: patch.from });
  }
  patch.through?.forEach((value, index) => {
    const token = index < stops.length - 1 ? stops[index] : undefined;
    if (token && endpoint(track, token.text) && endpoint(track, value)) edits.push({ ...token, text: value });
  });
  if (patch.to !== undefined && endpoint(track, track.to) && endpoint(track, patch.to)) {
    if (to) edits.push({ ...to, text: patch.to });
    else if (verb) edits.push({ start: verb.end, end: verb.end, text: ` ${patch.to}` });
  }
  if (patch.ease === null) edits.push(...ease.map((token) => eraseAttribute(source, token.start, token.end)));
  if (typeof patch.ease === "string" && validEasing(patch.ease)) {
    const previous = ease[ease.length - 1];
    const value = previous && { ...previous, start: previous.start + 5, text: previous.text.slice(5) };
    edits.push(changeAttribute(line, "ease", patch.ease, value));
  }
  return applyEdits(source, edits);
}

export function addVideoTrack(source: string, track: Omit<VideoTrack, "id" | "through" | "from"> & { from: string }): string {
  const { target, property, start, end, from, to, ease } = track;
  if (!identifier.test(target) || (target === "scheme" ? property !== "" : !identifier.test(property.replace(/^\$/, "")))
    || !endpoint(track, from) || !endpoint(track, to) || (ease !== null && !validEasing(ease))) return source;

  const existing = timelineBlock(source);
  const attrs = existing ? attributes(source, existing.head, 1) : new Map<string, Token>();
  if (!validSpan(start, end, attrs)) return source;

  const indent = existing?.body[0]?.indent ?? "  ";
  const targetProperty = target === "scheme" ? target : `${target} ${property}`;
  const line = `${indent}${start}..${end} ${targetProperty} ${from} -> ${to}${ease ? ` ease=${ease}` : ""}`;
  if (!existing) {
    const estimatedDuration = readTime(end);
    const duration = (estimatedDuration?.units === "seconds" && estimatedDuration.value <= 6) || estimatedDuration?.value === 0
      ? "6s" : end;
    return appendBlock(source, [`timeline duration=${duration} fps=30`, line]);
  }
  return applyEdits(source, [insertLines(source, lastLine(existing).end, [line])]);
}

export function deleteVideoTrack(source: string, id: number): string {
  const line = timelineBlock(source)?.body.find((entry) => entry.id === id);
  return line && readTrack(line) ? applyEdits(source, [eraseLine(line)]) : source;
}

function validTransition(value: string): boolean {
  if (value === "cut") return true;
  if (/[\r\n]/.test(value)) return false;
  const call = /^(fade|crossfade|dissolve|wipe-left|wipe-right)\(([^()]*)\)$/.exec(value);
  const colon = /^(fade|crossfade|dissolve|wipe-left|wipe-right):([^\s]+)$/.exec(value);
  const match = call ?? colon;
  if (!match?.[2]) return false;
  const [duration, color, ...rest] = match[2].split(call ? "," : ":").map((part) => part.trim());
  if (!duration || !positiveTime(duration) || rest.length > 0) return false;
  return color === undefined || (match[1] === "fade" && (hex.test(color) || color === "transparent"));
}

export type VideoShotPatch = Partial<Pick<VideoShot, "duration" | "transition">>;

export function editVideoSequenceFps(source: string, fps: number): string {
  if (!Number.isFinite(fps) || fps <= 0) return source;
  const block = readBlocks(source).find(({ head }) => keyword(head) === "sequence");
  if (!block) return source;
  const attrs = attributes(source, block.head, 1);
  return applyEdits(source, [changeAttribute(block.head, "fps", String(fps), attrs.get("fps"))]);
}

function eraseAttribute(source: string, start: number, end: number): Edit {
  return { start: source[start - 1] === " " ? start - 1 : start, end, text: "" };
}

export function editVideoShot(source: string, id: number, patch: VideoShotPatch): string {
  const line = readBlocks(source)
    .filter(({ head }) => keyword(head) === "sequence")
    .flatMap(({ body }) => body)
    .find((entry) => entry.id === id && keyword(entry) === "shot");
  if (!line) return source;
  const attrs = attributes(source, line, 2);
  const edits: Edit[] = [];
  const set = (key: "duration" | "transition", valid: (value: string) => boolean) => {
    const value = patch[key];
    const previous = attrs.get(key);
    if (typeof value === "string" && valid(value)) edits.push(changeAttribute(line, key, value, previous));
    const assignments = line.tokens.filter((token) => token.text.startsWith(`${key}=`));
    // An earlier duplicate would become active after removing only the final assignment.
    if (value === null && previous && assignments.length === 1 && assignments[0]) {
      edits.push(eraseAttribute(source, assignments[0].start, previous.end));
    }
  };
  set("duration", positiveTime);
  set("transition", validTransition);
  return applyEdits(source, edits);
}

/** Keep the sequence's clock and its linked files intact. Drawing files
 * without timelines get a four-second hold so even stills work as shots. */
export function appendShots(source: string, files: { path: string; timed: boolean }[]): string {
  if (!files.length || files.some(({ path }) => !localMediaPath(path) || !/\.strok$/i.test(path))) return source;
  const blocks = readBlocks(source);
  const existing = blocks.find(({ head }) => keyword(head) === "sequence");
  if (!existing && blocks.some(({ head }) => keyword(head) !== "documentsize")) return source;
  const indent = existing?.body[0]?.indent ?? "  ";
  const shots = files.map(({ path, timed }) => `${indent}shot "${path}"${timed ? "" : " duration=4s"}`);
  if (!existing) return appendBlock(source, ["sequence fps=30", ...shots]);
  return applyEdits(source, [insertLines(source, lastLine(existing).end, shots)]);
}

export function arrangeShot(source: string, id: number, action: "earlier" | "later" | "remove"): string {
  const block = readBlocks(source).find(({ head }) => keyword(head) === "sequence");
  const shots = block?.body.filter((line) => keyword(line) === "shot") ?? [];
  const index = shots.findIndex((line) => line.id === id);
  const shot = shots[index];
  if (!shot || shots.length < 2) return source;
  if (action === "remove") return applyEdits(source, [eraseLine(shot)]);
  // Section-bound shots inherit their order from the score.
  const other = shots[index + (action === "earlier" ? -1 : 1)];
  if (!other || readShot(source, shot)?.section || readShot(source, other)?.section) return source;
  const row = (line: Line) => {
    const text = source.slice(line.start, line.end).replace(/\r?\n$/, "");
    return { start: line.start, end: line.start + text.length, text };
  };
  const a = row(shot), b = row(other);
  return applyEdits(source, [{ ...a, text: b.text }, { ...b, text: a.text }]);
}

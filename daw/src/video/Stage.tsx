import { createEffect, createMemo, createSignal, For, onCleanup, onMount, Show, type JSX } from "solid-js";
import { editVideoLayer, editVideoTrack, type VideoLayer, type VideoSource } from "./model";
import type { LayerBounds, PreviewInfo } from "./preview";

type Rect = NonNullable<LayerBounds["bbox"]>;
interface Target {
  layer: VideoLayer;
  box: Rect;
}

interface Props {
  info: PreviewInfo;
  model: VideoSource;
  source: string;
  image?: string;
  layers: LayerBounds[];
  selectedLine: number | null;
  select: (line: number | null) => void;
  edit: (source: string) => void;
  draft: (source: string | undefined) => void;
  reveal: (line: number) => void;
  suggestWidth: (width: number) => void;
  warn: (message: string) => void;
  playing: boolean;
}

interface Drag extends Target {
  source: string;
  resize: boolean;
  pointer: number;
  x: number;
  y: number;
  scale: number;
  dx: number;
  dy: number;
}

const round = (value: number) => Math.round(value * 100) / 100;
const point = (pair: string, dx: number, dy: number) => {
  const [x, y] = pair.split(",").map(Number);
  return x != null && y != null && Number.isFinite(x + y) ? `${round(x + dx)},${round(y + dy)}` : null;
};

/** Translate every value of each position track. Changing only the
 * placement would appear to have no effect once a track takes over. */
export function moveLayer(source: string, model: VideoSource, layer: VideoLayer, dx: number, dy: number) {
  if (!layer.editable.position) return source;
  const { x, y } = layer.position ?? { x: 0, y: 0 };
  let result = editVideoLayer(source, layer.id, { position: { x: round(x + dx), y: round(y + dy) } });
  for (const track of model.timeline?.tracks ?? []) {
    if (track.target !== layer.name || track.property !== "at") continue;
    const [from, to, ...through] = [track.from, track.to, ...track.through]
      .map((value) => value === null ? undefined : point(value, dx, dy));
    if (from === null || !to || !through.every((value) => typeof value === "string")) return source;
    result = editVideoTrack(result, track.id, { ...(from && { from }), through, to });
  }
  return result;
}

export default function Stage(props: Props) {
  let stage!: HTMLDivElement;
  const [available, setAvailable] = createSignal({ width: 640, height: 360 });
  const [drag, setDrag] = createSignal<Drag>();
  const [hover, setHover] = createSignal<number>();
  const scale = () => Math.min(available().width / props.info.width, available().height / props.info.height);
  const style = (box: Rect): JSX.CSSProperties => ({
    left: `${box[0] * scale()}px`, top: `${box[1] * scale()}px`,
    width: `${box[2] * scale()}px`, height: `${box[3] * scale()}px`,
  });
  const targets = createMemo(() => {
    const layers = new Map(props.model.layers.map((layer) => [layer.name, layer]));
    return props.layers.flatMap(({ name, bbox }) => {
      const layer = layers.get(name);
      return layer && bbox ? [{ layer, box: bbox }] : [];
    });
  });
  const selected = createMemo(() => {
    const track = props.model.timeline?.tracks.find((t) => t.id === props.selectedLine);
    return targets().find(({ layer }) => layer.id === props.selectedLine || layer.name === track?.target);
  });
  const currentBox = createMemo<Rect | undefined>(() => {
    const d = drag();
    if (!d) return selected()?.box;
    const [x, y, w, h] = d.box;
    if (!d.resize) return [x + d.dx, y + d.dy, w, h];
    const center = d.layer.position?.kind === "center";
    return [center ? x - d.dx : x, center ? y - d.dy : y, w + d.dx * (center ? 2 : 1), h + d.dy * (center ? 2 : 1)];
  });
  const resizable = (layer: VideoLayer) => layer.editable.size && layer.size && !layer.rotation
    && !props.model.timeline?.tracks.some((track) => track.target === layer.name && ["size", "rotation", "scale"].includes(track.property));

  onMount(() => {
    const observer = new ResizeObserver(([entry]) => {
      if (!entry) return;
      const { width, height } = entry.contentRect;
      setAvailable({ width: Math.max(1, width), height: Math.max(1, height) });
      props.suggestWidth(Math.max(64, Math.round(width * (window.devicePixelRatio || 1))));
    });
    observer.observe(stage);
    onCleanup(() => observer.disconnect());
  });

  function begin(event: PointerEvent, target: Target, resize = false) {
    if (event.button !== 0 || drag()) return;
    event.stopPropagation();
    props.select(target.layer.id);
    if (!resize && !target.layer.editable.position) return;
    stage.setPointerCapture?.(event.pointerId);
    setDrag({
      ...target, source: props.source, pointer: event.pointerId, x: event.clientX, y: event.clientY,
      scale: scale(), resize, dx: 0, dy: 0,
    });
  }

  function move(event: PointerEvent) {
    const d = drag();
    if (!d || d.pointer !== event.pointerId) return;
    let dx = (event.clientX - d.x) / d.scale;
    let dy = (event.clientY - d.y) / d.scale;
    if (event.shiftKey) {
      if (d.resize) dy = dx * d.box[3] / Math.max(1, d.box[2]);
      else if (Math.abs(dx) < Math.abs(dy)) dx = 0;
      else dy = 0;
    }
    if (d.resize) {
      const factor = d.layer.position?.kind === "center" ? 2 : 1;
      dx = Math.max((1 - d.box[2]) / factor, dx);
      dy = Math.max((1 - d.box[3]) / factor, dy);
    }
    setDrag({ ...d, dx: Math.round(dx), dy: Math.round(dy) });
  }

  const editedSource = createMemo(() => {
    const d = drag();
    if (!d || (!d.dx && !d.dy) || d.source !== props.source) return;
    if (!d.resize || !d.layer.size) return moveLayer(d.source, props.model, d.layer, d.dx, d.dy);
    const factor = d.layer.position?.kind === "center" ? 2 : 1;
    const width = Math.max(1, round(d.layer.size.width + factor * d.dx));
    const height = Math.max(1, round(d.layer.size.height + factor * d.dy));
    return editVideoLayer(d.source, d.layer.id, { size: { width, height } });
  });
  createEffect(() => props.draft(editedSource()));

  function finish(event: PointerEvent) {
    move(event);
    const d = drag();
    if (!d || event.pointerId !== d.pointer) return;
    const next = editedSource();
    setDrag(undefined);
    if (!next) return;
    if (next === d.source) props.warn("This layer uses an expression. Edit its position in Source.");
    else props.edit(next);
  }

  return (
    <div class="video-stage" ref={stage} onPointerMove={move} onPointerUp={finish}
      onPointerDown={() => props.select(null)} onPointerCancel={() => setDrag(undefined)}
      onLostPointerCapture={() => setDrag(undefined)}>
      <div class="video-paper" style={{ width: `${props.info.width * scale()}px`, height: `${props.info.height * scale()}px` }}>
        <Show when={props.image}>
          <img alt="Strøk preview" src={props.image} draggable={false} />
        </Show>
        <Show when={!props.playing}>
          <For each={targets()}>{(target) => (
            <button type="button" class="video-hit" style={style(target.box)}
              classList={{ movable: target.layer.editable.position, hovering: !drag() && hover() === target.layer.id }}
              aria-label={`Select ${target.layer.name} on stage`} title={target.layer.name}
              onPointerDown={(event) => begin(event, target)}
              onPointerEnter={() => setHover(target.layer.id)} onPointerLeave={() => setHover(undefined)}
              onClick={(event) => { if (event.detail === 0) props.select(target.layer.id); }}
              onDblClick={() => props.reveal(target.layer.id)} />
          )}</For>
          <Show when={currentBox()}>{(box) => (
            <div class="video-bounds" style={style(box())}>
              <Show when={drag()}>
                <span>{drag()?.resize ? `${round(box()[2])} × ${round(box()[3])}` : `${round(box()[0])}, ${round(box()[1])}`}</span>
              </Show>
              <Show when={selected() && resizable(selected()!.layer)}>
                <button class="video-handle" title="Resize · Shift keeps proportions" aria-label="Resize layer"
                  onPointerDown={(event) => begin(event, selected()!, true)} />
              </Show>
            </div>
          )}</Show>
        </Show>
      </div>
    </div>
  );
}

import { createMemo, For, Show, type JSX } from "solid-js";
import UiIcon from "../components/UiIcon";
import {
  addVideoTrack, arrangeShot, deleteVideoLayer, deleteVideoTrack, duplicateVideoLayer, editVideoCanvas, editVideoLayer, editVideoSequenceFps, editVideoShot,
  editVideoTimeline, editVideoTrack, isShowing, isVideoTrackLiteral, parseVideoSource, VIDEO_EASINGS, VIDEO_LOOKS,
  type VideoLayer, type VideoLayerPatch, type VideoShot, type VideoSource, type VideoTrack,
} from "./model";
import type { PreviewInfo } from "./preview";
import { momentInSeconds } from "./timelineHelpers";
import "./inspector.css";

interface InspectorProps {
  source: string;
  model: VideoSource;
  info: PreviewInfo;
  selectedLine: number | null;
  time: number;
  select: (line: number | null) => void;
  edit: (source: string) => void;
  reveal: (line: number) => void;
  warn: (message: string) => void;
  secondsAt: (beat: number) => number;
  beatsPerBar: number;
}

const propertyNames: Record<string, string> = {
  at: "Position", offset: "Offset", size: "Size", scale: "Scale", rotation: "Rotation",
  opacity: "Opacity", blur: "Blur", fill: "Fill", stroke: "Stroke", view: "View", pan: "Pan", zoom: "Zoom",
};
const kindNames = { place: "Placement", group: "Group", instance: "Instance" };
const transitions = [
  ["cut", "Cut"], ["fade", "Fade through color"], ["crossfade", "Crossfade"],
  ["wipe-left", "Wipe left"], ["wipe-right", "Wipe right"],
] as const;

function Field(props: {
  label: string;
  value: string;
  commit?: (value: string) => void;
  type?: "text" | "number";
  placeholder?: string;
  unit?: string;
  step?: string;
  title?: string;
}) {
  return (
    <label class="vi-field">
      <span>{props.label}</span>
      <span class="vi-input">
        <input
          type={props.type ?? "text"} step={props.step ?? "any"} value={props.value}
          placeholder={props.placeholder} readOnly={!props.commit} title={props.title} aria-label={props.label}
          onChange={(event) => {
            const value = event.currentTarget.value;
            if (value !== props.value) props.commit?.(value);
            event.currentTarget.value = props.value;
          }}
          onKeyDown={(event) => {
            if (event.key === "Escape") event.currentTarget.value = props.value;
            if (event.key === "Enter" || event.key === "Escape") {
              event.stopPropagation();
              event.preventDefault();
              event.currentTarget.blur();
            }
          }}
        />
        <Show when={props.unit}><span aria-hidden="true" class="vi-unit">{props.unit}</span></Show>
      </span>
    </label>
  );
}

function Action(props: {
  icon: string;
  label: string;
  run: () => void;
  danger?: boolean;
  quiet?: boolean;
}) {
  return (
    <button type="button" class="vi-action" classList={{ "vi-danger": props.danger, "vi-quiet": props.quiet }}
      onClick={() => props.run()} title={props.label} aria-label={props.label}>
      <UiIcon name={props.icon} size={14} />
      <Show when={!props.quiet}>{props.label}</Show>
    </button>
  );
}

function Section(props: { title: string; children: JSX.Element }) {
  return <section class="vi-section"><h3>{props.title}</h3>{props.children}</section>;
}

function Heading(props: { title: string; subtitle: string; icon: string; source?: () => void }) {
  return (
    <div class="vi-heading">
      <span class="vi-heading-icon"><UiIcon name={props.icon} size={18} /></span>
      <div class="vi-title"><h2 title={props.title}>{props.title}</h2><p title={props.subtitle}>{props.subtitle}</p></div>
      <Show when={props.source}>
        {(reveal) => <Action icon="code" label="Reveal in source" run={reveal()} quiet />}
      </Show>
    </div>
  );
}

function numeric(raw: string): number | null {
  const value = Number(raw);
  return raw.trim() && Number.isFinite(value) ? value : null;
}

function seconds(value: number): string {
  return `${Number(value.toFixed(6))}s`;
}

function parseTransition(raw: string | null): { kind: string; duration: string; color: string } {
  if (!raw || raw === "cut") return { kind: "cut", duration: "0.5s", color: "#000000" };
  const [kind = "cut", duration = "0.5s", color = "#000000"] = raw.replace(/\)$/, "").split(/[(:,]/).map((part) => part.trim());
  return { kind: kind === "dissolve" ? "crossfade" : kind, duration, color };
}

function trackKind({ target, property }: VideoTrack): string {
  if (property === "enter") return "Comes into view";
  if (property === "leave") return "Leaves the picture";
  const named = target.endsWith(".camera") ? "Camera" : target.endsWith(".exposure") ? "Exposure" : "Scheme";
  return `${propertyNames[property] ?? (property || named)} keyframes`;
}

function usualEasing({ property, to }: VideoTrack): string {
  if (property === "leave") return to === "type" ? "linear" : "in-cubic";
  if (property !== "enter" || to === "type") return "linear";
  return to === "pop" ? "out-back" : "out-cubic";
}

export default function Inspector(props: InspectorProps) {
  const layer = createMemo(() => props.model.layers.find(({ id }) => id === props.selectedLine));
  const track = createMemo(() => props.model.timeline?.tracks.find(({ id }) => id === props.selectedLine));
  const shot = createMemo(() => props.model.shots.find(({ id }) => id === props.selectedLine));
  const resolveTime = (raw: string) => momentInSeconds(raw, props);

  function commit(next: string, message: string): boolean {
    if (next === props.source) {
      props.warn(message);
      return false;
    }
    props.edit(next);
    return true;
  }

  function patchLayer(layer: VideoLayer, patch: VideoLayerPatch, message = "Enter a valid value for this layer.") {
    commit(editVideoLayer(props.source, layer.id, patch), message);
  }

  function addKey(layer: VideoLayer, property: string, value: string) {
    const frame = 1 / Math.max(1, props.info.fps > 0 ? props.info.fps : 30);
    const duration = props.model.timeline && props.info.duration > 0 ? props.info.duration : Math.max(6, props.time + 1);
    const start = Math.max(0, Math.min(props.time, duration - frame));
    const next = addVideoTrack(props.source, {
      target: layer.name, property, start: seconds(start), end: seconds(Math.min(duration, start + 1)),
      from: value, to: value, ease: "in-out",
    });
    if (!commit(next, "This property cannot be keyframed here.")) return;
    const tracks = parseVideoSource(next).timeline?.tracks ?? [];
    props.select(tracks[tracks.length - 1]?.id ?? null);
  }

  function layerControls(layer: () => VideoLayer) {
    const tracks = () => (props.model.timeline?.tracks ?? []).filter(({ target }) => target === layer().name);
    const canAnimate = () => layer().kind !== "instance" && props.model.shots.length === 0;
    const lock = (property: string, canEdit: boolean) => {
      const keys = () => tracks().filter((entry) => entry.property === property);
      return (
        <Show when={keys().length > 0} fallback={
          <Show when={!canEdit}><button type="button" class="vi-link" onClick={() => props.reveal(layer().id)}>
            <UiIcon name="lock" size={13} /> Edit in source
          </button></Show>
        }>
          <For each={keys()}>{(key, index) =>
            <button type="button" class="vi-link" onClick={() => props.select(key.id)}>
              <UiIcon name="automation" size={14} /> {index() === 0 ? "Edit keyframes" : `Keyframes ${index() + 1}`}
            </button>
          }</For>
        </Show>
      );
    };
    const editable = (property: string, field: keyof VideoLayerPatch) =>
      layer().editable[field] && !tracks().some((key) => key.property === property);
    const key = (property: string, value: () => string | null) =>
      <Show when={canAnimate() && value()}>{(endpoint) =>
        <Action quiet icon="automation" label={`Keyframe ${propertyNames[property]?.toLowerCase() ?? property} at playhead`}
          run={() => addKey(layer(), property, endpoint())} />
      }</Show>;
    const editNumber = (raw: string, makePatch: (value: number) => VideoLayerPatch) => {
      const value = numeric(raw);
      if (value === null) props.warn("Enter a number.");
      else patchLayer(layer(), makePatch(value));
    };
    const position = () => layer().position ?? { x: 0, y: 0, kind: "at" };
    const size = () => layer().size;
    const positionKey = () => {
      const point = position();
      if (point.kind === "at") return `${point.x},${point.y}`;
      const dimensions = size();
      return dimensions ? `${point.x - dimensions.width / 2},${point.y - dimensions.height / 2}` : null;
    };
    const color = () => layer().fill ?? "";
    return <>
      <Heading title={layer().name} subtitle={layer().shape ? `${kindNames[layer().kind]} · ${layer().shape}` : kindNames[layer().kind]}
        icon={layer().kind === "group" ? "folder" : layer().editable.text ? "text" : "tile"} source={() => props.reveal(layer().id)} />
      <Section title="Transform">
        <div class="vi-control-heading"><span>{position().kind === "center" ? "Center" : "Position"}</span>
          <Show when={editable("at", "position")}>{key("at", positionKey)}</Show>
        </div>
        <Show when={editable("at", "position")} fallback={lock("at", layer().editable.position)}>
          <div class="vi-columns">
            <Field label="X" type="number" step="1" value={String(position().x)} commit={(raw) =>
              editNumber(raw, (x) => ({ position: { x, y: position().y } }))} />
            <Field label="Y" type="number" step="1" value={String(position().y)} commit={(raw) =>
              editNumber(raw, (y) => ({ position: { x: position().x, y } }))} />
          </div>
        </Show>
        <Show when={layer().kind !== "group"}>
          <div class="vi-control-heading"><span>Size</span>
            <Show when={editable("size", "size")}>{key("size", () => {
              const dimensions = size();
              return dimensions ? `${dimensions.width}x${dimensions.height}` : null;
            })}</Show>
          </div>
          <Show when={editable("size", "size")} fallback={lock("size", layer().editable.size)}>
            <div class="vi-columns">
              <Field label="Width" type="number" step="1" value={String(size()?.width ?? "")} placeholder="Auto"
                commit={(raw) => {
                  const height = size()?.height ?? props.info.height;
                  editNumber(raw, (width) => ({ size: { width, height } }));
                }} />
              <Field label="Height" type="number" step="1" value={String(size()?.height ?? "")} placeholder="Auto"
                commit={(raw) => {
                  const width = size()?.width ?? props.info.width;
                  editNumber(raw, (height) => ({ size: { width, height } }));
                }} />
            </div>
          </Show>
        </Show>
        <Show when={layer().kind !== "instance"}>
          <Show when={editable("rotation", "rotation")} fallback={<>
            <div class="vi-control-heading">Rotation</div>{lock("rotation", layer().editable.rotation)}
          </>}>
            <div class="vi-inline">
              <Field label="Rotation" type="number" unit="°" step="1" value={String(layer().rotation ?? 0)}
                commit={(raw) => editNumber(raw, (rotation) => ({ rotation }))} />
              {key("rotation", () => String(layer().rotation ?? 0))}
            </div>
          </Show>
        </Show>
      </Section>
      <Show when={layer().kind !== "instance"}>
        <Section title="Appearance">
          <Show when={editable("opacity", "opacity")} fallback={<>
            <div class="vi-control-heading">Opacity</div>{lock("opacity", layer().editable.opacity)}
          </>}>
            <div class="vi-inline">
              <Field label="Opacity" type="number" unit="%" step="1" value={String(Math.round((layer().opacity ?? 1) * 10000) / 100)}
                commit={(raw) => editNumber(raw, (opacity) => ({ opacity: opacity / 100 }))} />
              {key("opacity", () => String(layer().opacity ?? 1))}
            </div>
          </Show>
          <Show when={layer().kind === "place" && !layer().media}>
            <Show when={editable("fill", "fill")} fallback={<>
              <div class="vi-control-heading">Fill</div>{lock("fill", layer().editable.fill)}
            </>}>
              <div class="vi-inline">
                <Field label="Fill" value={color()} placeholder="Default" commit={(fill) =>
                  patchLayer(layer(), { fill: fill.trim() }, "Use a six- or eight-digit hex color, none, or transparent.")} />
                <input class="vi-color" type="color" title="Choose fill color" aria-label="Choose fill color"
                  value={/^#[a-f\d]{6}(?:[a-f\d]{2})?$/i.test(color()) ? color().slice(0, 7) : "#000000"}
                  onChange={(event) => {
                    const alpha = color().length === 9 && color().startsWith("#") ? color().slice(7) : "";
                    const fill = event.currentTarget.value + alpha;
                    if (fill !== color()) patchLayer(layer(), { fill });
                  }} />
                {key("fill", () => /^#[a-f\d]{6}(?:[a-f\d]{2})?$/i.test(color()) ? color() : null)}
              </div>
            </Show>
          </Show>
        </Section>
      </Show>
      <Show when={layer().editable.text}>
        <Section title="Text">
          <Field label="Content" value={layer().text ?? ""} commit={(text) =>
            patchLayer(layer(), { text }, "Text can’t contain a quotation mark or a line break.")} />
        </Section>
      </Show>
      <Show when={layer().media}>{(media) =>
        <Section title="Media">
          <Field label="File" value={media().filename} title={media().path} />
          <Show when={media().kind === "video"}>
            <div class="vi-columns">
              <Field label="In point" type="number" unit="s" value={String(media().offset ?? "")}
                placeholder="Source" commit={layer().editable.mediaOffset ? (raw) =>
                  editNumber(raw, (mediaOffset) => ({ mediaOffset })) : undefined} />
              <Field label="Speed" type="number" unit="×" value={String(media().speed ?? "")}
                placeholder="Source" commit={layer().editable.mediaSpeed ? (raw) =>
                  editNumber(raw, (mediaSpeed) => ({ mediaSpeed })) : undefined} />
            </div>
            <Show when={!layer().editable.mediaOffset || !layer().editable.mediaSpeed}>
              <button type="button" class="vi-link" onClick={() => props.reveal(layer().id)}>
                <UiIcon name="lock" size={13} /> Edit playback in source
              </button>
            </Show>
          </Show>
        </Section>
      }</Show>
      <div class="vi-footer">
        <Action icon="duplicate" label="Duplicate" run={() => {
          const next = duplicateVideoLayer(props.source, layer().id);
          const index = props.model.layers.findIndex(({ id }) => id === layer().id);
          if (commit(next, "Use the source editor to duplicate groups with children.")) {
            props.select(parseVideoSource(next).layers[index + 1]?.id ?? null);
          }
        }} />
        <Action icon="trash" label="Delete" danger run={() => {
          if (commit(deleteVideoLayer(props.source, layer().id), "Another layer or keyframe track references this layer.")) props.select(null);
        }} />
      </div>
    </>;
  }

  function trackControls(track: () => VideoTrack) {
    const patch = (edit: Parameters<typeof editVideoTrack>[2], message: string) =>
      commit(editVideoTrack(props.source, track().id, edit, resolveTime), message);
    const easing = () => {
      const value = track().ease ?? usualEasing(track());
      return value === "ease" ? "in-out" : value.replace(/^ease-/, "");
    };
    return <>
      <Heading title={track().target} subtitle={trackKind(track())}
        icon="automation" source={() => props.reveal(track().id)} />
      <Section title="Timing">
        <div class="vi-columns">
          <Field label="Start" value={track().start} commit={(start) => patch({ start: start.trim() }, "Enter a start time before or at the end time.")} />
          <Field label="End" value={track().end} commit={(end) => patch({ end: end.trim() }, "Enter an end time at or after the start time.")} />
        </div>
        <p class="vi-hint">Use seconds, beats, bars, or the name of a moment.</p>
      </Section>
      <Section title="Values">
        <Show when={!isShowing(track())} fallback={
          <label class="vi-field"><span>Look</span>
            <select value={track().to} onChange={(event) => patch({ to: event.currentTarget.value }, "Choose how it moves.")}>
              <For each={VIDEO_LOOKS}>{(look) => <option value={look}>{look.replace(/^./, (value) => value.toUpperCase())}</option>}</For>
            </select>
          </label>
        }>
        <Show when={track().from !== null} fallback={<p class="vi-hint">Starts from where it already is.</p>}>
        <Field label="From" value={track().from ?? ""} commit={isVideoTrackLiteral(track(), "from") ? (from) =>
          patch({ from: from.trim() }, "Enter a literal value in the same format.") : undefined} />
        </Show>
        <Show when={track().through.length}><p class="vi-hint">On the way: {track().through.join(", then ")}</p></Show>
        <Field label="To" value={track().to} commit={isVideoTrackLiteral(track(), "to") ? (to) =>
          patch({ to: to.trim() }, "Enter a literal value in the same format.") : undefined} />
        </Show>
        <Show when={(track().from !== null && !isVideoTrackLiteral(track(), "from")) || !isVideoTrackLiteral(track(), "to")}>
          <button type="button" class="vi-link" onClick={() => props.reveal(track().id)}>
            <UiIcon name="lock" size={13} /> Edit expressions in source
          </button>
        </Show>
        <label class="vi-field"><span>Easing</span>
          <select value={easing()} onChange={(event) => patch({ ease: event.currentTarget.value }, "Choose a valid easing curve.")}>
            <For each={VIDEO_EASINGS}>{(ease) => <option value={ease}>{ease.replace(/-/g, " ").replace(/^./, (value) => value.toUpperCase())}</option>}</For>
          </select>
        </label>
      </Section>
      <div class="vi-footer">
        <Action icon="trash" label="Delete keyframes" danger run={() => {
          if (commit(deleteVideoTrack(props.source, track().id), "This track could not be deleted.")) props.select(null);
        }} />
      </div>
    </>;
  }

  function shotControls(shot: () => VideoShot) {
    const name = () => shot().path.split(/[/\\]/).pop() ?? shot().path;
    const transition = () => parseTransition(shot().transition);
    const index = () => props.model.shots.findIndex(({ id }) => id === shot().id);
    const match = () => props.info.shots[index()];
    const neighbor = (delta: number) => props.model.shots[index() + delta];
    const arrange = (action: "earlier" | "later" | "remove") => {
      const selected = action === "remove" ? null : neighbor(action === "earlier" ? -1 : 1)?.id ?? null;
      if (commit(arrangeShot(props.source, shot().id, action), "This shot follows the score.")) props.select(selected);
    };
    const patch = (edit: Parameters<typeof editVideoShot>[2], message: string) =>
      commit(editVideoShot(props.source, shot().id, edit), message);
    const setTransition = (kind: string, duration: string, color: string) => {
      const value = kind === "cut" ? "cut" : `${kind}(${duration}${kind === "fade" ? `,${color}` : ""})`;
      patch({ transition: value }, "Enter a positive transition duration and a hex color for fades.");
    };
    return <>
      <Heading title={name()} subtitle={shot().path} icon="tile" source={() => props.reveal(shot().id)} />
      <Section title="Timing">
        <Show when={match()}>{(range) => <p class="vi-hint">{seconds(range().start)} – {seconds(range().end)}</p>}</Show>
        <Show when={shot().section} fallback={
          <Field label="Duration" value={shot().duration ?? ""} placeholder="Use scene duration" commit={(value) =>
            patch({ duration: value.trim() || null }, "Enter a positive duration, such as 3s or 2bars.")} />
        }>{(section) => <Field label="Score section" value={section()} />}</Show>
      </Section>
      <Section title="Transition">
        <label class="vi-field"><span>Type</span>
          <select value={transition().kind} onChange={(event) =>
            setTransition(event.currentTarget.value, transition().duration, transition().color)}>
            <For each={transitions}>{([value, label]) => <option value={value}>{label}</option>}</For>
          </select>
        </label>
        <Show when={transition().kind !== "cut"}>
          <Field label="Transition duration" value={transition().duration} commit={(duration) =>
            setTransition(transition().kind, duration.trim(), transition().color)} />
        </Show>
        <Show when={transition().kind === "fade"}>
          <Field label="Color" value={transition().color} commit={(color) =>
            setTransition("fade", transition().duration, color.trim())} />
        </Show>
      </Section>
      <Show when={props.model.shots.length > 1}>
        <div class="vi-footer">
          <Show when={!shot().section && neighbor(-1) && !neighbor(-1)?.section}>
            <Action label="Move shot earlier" quiet icon="chevronUp" run={() => arrange("earlier")} />
          </Show>
          <Show when={!shot().section && neighbor(1) && !neighbor(1)?.section}>
            <Action label="Move shot later" quiet icon="chevronDown" run={() => arrange("later")} />
          </Show>
          <Action label="Remove shot" icon="trash" danger run={() => arrange("remove")} />
        </div>
      </Show>
    </>;
  }

  function documentControls() {
    const hasShots = () => props.model.shots.length > 0;
    const patch = (edit: Parameters<typeof editVideoTimeline>[1], message: string) =>
      commit(editVideoTimeline(props.source, edit), message);
    return <>
      <Heading title={hasShots() ? "Sequence" : "Composition"} subtitle={`${props.info.width} × ${props.info.height} px`} icon="tile" />
      <Show when={props.model.width && props.model.height}>
        <Section title="Canvas">
          <div class="vi-columns">
            <Field label="Width" type="number" step="1" unit="px" value={String(props.model.width)}
              commit={(raw) => commit(editVideoCanvas(props.source, { width: Number(raw), height: props.model.height! }),
                "Enter a positive whole number of pixels.")} />
            <Field label="Height" type="number" step="1" unit="px" value={String(props.model.height)}
              commit={(raw) => commit(editVideoCanvas(props.source, { height: Number(raw), width: props.model.width! }),
                "Enter a positive whole number of pixels.")} />
          </div>
        </Section>
      </Show>
      <Section title="Timing">
        <Field label="Duration" value={hasShots() ? seconds(props.info.duration) : (props.model.timeline?.duration ?? "")}
          placeholder={seconds(props.info.duration)}
          commit={hasShots() ? undefined : (duration) => patch({ duration: duration.trim() }, "Enter a positive duration, such as 6s or 4bars.")} />
        <Field label="Frame rate" type="number" unit="fps" step="1"
          value={String((hasShots() ? props.model.sequenceFps : props.model.timeline?.fps) ?? (props.info.fps || 30))}
          commit={(raw) => {
            const fps = numeric(raw) ?? 0;
            if (hasShots()) commit(editVideoSequenceFps(props.source, fps), "Enter a positive frame rate.");
            else patch({ fps }, "Enter a positive frame rate.");
          }} />
      </Section>
    </>;
  }

  return (
    <div class="video-inspector">
      <Show when={layer()} fallback={
        <Show when={track()} fallback={
          <Show when={shot()} fallback={documentControls()}>{shotControls}</Show>
        }>{trackControls}</Show>
      }>{layerControls}</Show>
    </div>
  );
}

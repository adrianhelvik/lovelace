import { createMemo, createSignal, For, Index, onCleanup, onMount, Show } from "solid-js";
import UiIcon from "../components/UiIcon";
import { editVideoTrack, type VideoSource, type VideoTrack } from "./model";
import type { PreviewInfo } from "./preview";
import { clampTime, formatTimecode, rulerStep, snapEndpoint, stepFrame, timeInSeconds } from "./timelineHelpers";
import "./timeline.css";

interface TimelineProps {
  model: VideoSource;
  info: PreviewInfo;
  time: number;
  playing: boolean;
  selectedLine: number | null;
  seek: (time: number) => void;
  select: (line: number) => void;
  edit: (source: string) => void;
  source: string;
  secondsAt: (beats: number) => number;
  beatsPerBar: number;
  togglePlayback: () => void;
}

type Endpoint = "start" | "end";
type Shot = PreviewInfo["shots"][number];
interface TrackRange {
  track: VideoTrack;
  start: number | null;
  end: number | null;
}

interface EndpointDrag {
  pointer: number;
  source: string;
  line: number;
  endpoint: Endpoint;
  clientX: number;
  scale: number;
  time: number;
  value: number;
  min: number;
  max: number;
}

function trackName({ target, property }: VideoTrack): string {
  return property ? `${target} · ${property}` : target;
}

export default function Timeline(props: TimelineProps) {
  const [width, setWidth] = createSignal(640);
  const [drag, setDrag] = createSignal<EndpointDrag>();
  let ruler!: HTMLDivElement;
  let scrub: { pointer: number; clientX: number } | undefined;

  const duration = () => props.info.duration > 0 ? props.info.duration : 1;
  const fps = () => props.info.fps > 0 ? props.info.fps : 30;
  const current = () => clampTime(props.time, duration());
  const percent = (time: number) => `${100 * clampTime(time, duration()) / duration()}%`;
  const resolve = (time: string) => timeInSeconds(time, props.secondsAt, props.beatsPerBar, props.model.timeline?.bpm);
  const tracks = createMemo<TrackRange[]>(() => (props.model.timeline?.tracks ?? []).map((track) => ({
    track, start: resolve(track.start), end: resolve(track.end),
  })));
  const selectedTrack = createMemo(() => tracks().find(({ track }) => track.id === props.selectedLine)?.track);
  const activeShots = createMemo(() => {
    const time = current();
    const shots = props.info.shots;
    const active = shots.filter((shot) => shot.start <= time && time < shot.end);
    return active.length || !shots.length ? active : shots.slice(-1);
  });
  const shotLanes = createMemo(() => {
    const lanes: { end: number; shots: { shot: Shot; index: number }[] }[] = [];
    props.info.shots.forEach((shot, index) => {
      let lane = lanes.find(({ end }) => end <= shot.start);
      if (!lane) {
        lane = { end: 0, shots: [] };
        lanes.push(lane);
      }
      lane.end = shot.end;
      lane.shots.push({ shot, index });
    });
    return lanes;
  });
  const step = createMemo(() => rulerStep(duration(), width()));
  const ticks = createMemo(() => {
    const interval = step();
    return Array.from(
      { length: Math.floor(duration() / interval + 1e-8) + 1 },
      (_, index) => index * interval,
    );
  });

  onMount(() => {
    setWidth(ruler.clientWidth || 640);
    if (typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(([entry]) => {
      if (entry) setWidth(entry.contentRect.width);
    });
    observer.observe(ruler);
    onCleanup(() => observer.disconnect());
  });

  function stepPlayhead(direction: -1 | 1) {
    props.seek(stepFrame(current(), direction, fps(), duration()));
  }

  function seekAt(clientX: number) {
    const bounds = ruler.getBoundingClientRect();
    if (bounds.width <= 0) return;
    props.seek(clampTime((clientX - bounds.left) * duration() / bounds.width, duration()));
  }

  function startScrub(event: PointerEvent & { currentTarget: HTMLDivElement }) {
    if (event.button !== 0 || scrub) return;
    event.currentTarget.focus({ preventScroll: true });
    event.currentTarget.setPointerCapture?.(event.pointerId);
    scrub = { pointer: event.pointerId, clientX: event.clientX };
    seekAt(event.clientX);
  }

  function moveScrub(event: PointerEvent) {
    if (!scrub || event.pointerId !== scrub.pointer || event.clientX === scrub.clientX) return;
    scrub.clientX = event.clientX;
    seekAt(event.clientX);
  }

  function endScrub(event: PointerEvent) {
    if (event.pointerId === scrub?.pointer) scrub = undefined;
  }

  function rulerKey(event: KeyboardEvent) {
    if (event.metaKey || event.ctrlKey || event.altKey || event.shiftKey) return;
    switch (event.key) {
      case "ArrowLeft": stepPlayhead(-1); break;
      case "ArrowRight": stepPlayhead(1); break;
      case "Home": props.seek(0); break;
      case "End": props.seek(duration()); break;
      case " ": props.togglePlayback(); break;
      default: return;
    }
    event.preventDefault();
    event.stopPropagation();
  }

  function endpointLimits(range: TrackRange, endpoint: Endpoint) {
    if (range.start === null || range.end === null) return null;
    const min = endpoint === "start" ? 0 : range.start;
    const max = endpoint === "end" ? duration() : Math.min(duration(), range.end);
    return min <= max ? { min, max } : null;
  }

  function applyEndpoint(line: number, endpoint: Endpoint, value: number) {
    const source = editVideoTrack(props.source, line, { [endpoint]: `${value}s` }, resolve);
    if (source !== props.source) props.edit(source);
  }

  function startEndpoint(event: PointerEvent & { currentTarget: HTMLButtonElement }, range: TrackRange, endpoint: Endpoint) {
    const time = range[endpoint];
    if (event.button !== 0 || time === null || drag()) return;
    const limits = endpointLimits(range, endpoint);
    const width = ruler.getBoundingClientRect().width;
    if (!limits || width <= 0) return;

    event.currentTarget.focus({ preventScroll: true });
    event.currentTarget.setPointerCapture?.(event.pointerId);
    props.select(range.track.id);
    setDrag({
      pointer: event.pointerId, source: props.source, line: range.track.id,
      endpoint, clientX: event.clientX, scale: duration() / width, time, value: time,
      ...limits,
    });
  }

  function movedEndpoint(event: PointerEvent, currentDrag: EndpointDrag): number {
    const delta = event.clientX - currentDrag.clientX;
    if (Math.abs(delta) < 2) return currentDrag.time;
    return snapEndpoint(currentDrag.time + delta * currentDrag.scale, currentDrag.min, currentDrag.max, fps()) ?? currentDrag.time;
  }

  function moveEndpoint(event: PointerEvent) {
    const currentDrag = drag();
    if (!currentDrag || event.pointerId !== currentDrag.pointer) return;
    const value = movedEndpoint(event, currentDrag);
    if (value !== currentDrag.value) setDrag({ ...currentDrag, value });
  }

  function cancelEndpoint(event?: PointerEvent) {
    if (!event || event.pointerId === drag()?.pointer) setDrag(undefined);
  }

  function endEndpoint(event: PointerEvent) {
    const currentDrag = drag();
    if (!currentDrag || event.pointerId !== currentDrag.pointer) return;
    setDrag(undefined);
    const { line, endpoint, source, time } = currentDrag;
    if (source !== props.source) return;
    const value = movedEndpoint(event, currentDrag);
    if (value !== time) applyEndpoint(line, endpoint, value);
  }

  function endpointKey(event: KeyboardEvent, range: TrackRange, endpoint: Endpoint) {
    if (event.key === "Escape" && drag()) {
      cancelEndpoint();
    } else {
      if (event.metaKey || event.ctrlKey || event.altKey || event.shiftKey || (event.key !== "ArrowLeft" && event.key !== "ArrowRight")) return;
      const time = range[endpoint];
      const limits = endpointLimits(range, endpoint);
      if (time === null || !limits) return;
      const direction = event.key === "ArrowLeft" ? -1 : 1;
      const stepped = stepFrame(time, direction, fps(), duration());
      const value = snapEndpoint(stepped, limits.min, limits.max, fps());
      if (value !== null && direction * (value - time) > 0) {
        props.select(range.track.id);
        applyEndpoint(range.track.id, endpoint, value);
      }
    }
    event.preventDefault();
    event.stopPropagation();
  }

  function displayedEndpoint(range: TrackRange, endpoint: Endpoint) {
    const currentDrag = drag();
    return currentDrag?.line === range.track.id && currentDrag.endpoint === endpoint ? currentDrag.value : range[endpoint];
  }

  function selectShot(shot: Shot, index: number) {
    const line = props.model.shots[index]?.id;
    if (line !== undefined) props.select(line);
    props.seek(shot.start);
  }

  return (
    <section class="video-timeline" aria-label="Video timeline" onKeyDown={(event) => {
      if ((event.key === " " || event.key === "Enter") && event.target instanceof HTMLButtonElement) {
        event.stopPropagation();
      }
    }}>
      <div class="video-timeline-toolbar">
        <div class="video-timeline-controls" role="group" aria-label="Picture transport">
          <button type="button" class="video-step-back" title="Previous frame" aria-label="Previous frame" onClick={() => stepPlayhead(-1)}>
            <UiIcon name="restart" size={15} />
          </button>
          <button type="button" class="video-play-toggle" title={props.playing ? "Pause picture" : "Play picture"}
            aria-label={props.playing ? "Pause picture" : "Play picture"} onClick={() => props.togglePlayback()}>
            <UiIcon name={props.playing ? "pause" : "play"} size={15} />
          </button>
          <button type="button" class="video-step-forward" title="Next frame" aria-label="Next frame" onClick={() => stepPlayhead(1)}>
            <UiIcon name="restart" size={15} />
          </button>
        </div>
        <output class="video-timeline-time" aria-label="Current time" aria-live="off">{formatTimecode(current(), fps())}</output>
        <span class="video-timeline-fps">{Number(fps().toFixed(3))} fps</span>
        <Show when={activeShots().length}>
          <span class="video-timeline-summary video-current-shot" aria-label="Current shot" title={activeShots().map((shot) => shot.name).join(" / ")}>
            {activeShots().map((shot) => shot.name).join(" / ")}
          </span>
        </Show>
        <Show when={selectedTrack()}>
          {(track) => <span class="video-timeline-summary video-current-track" title={trackName(track())}>
            <UiIcon name="automation" size={13} />
            <span>{trackName(track())}</span>
          </span>}
        </Show>
      </div>

      <div class="video-timeline-scroll">
        <div class="video-timeline-content">
          <div class="video-timeline-ruler-row">
            <span class="video-timeline-gutter video-timeline-ruler-label">Time</span>
            <div class="video-timeline-axis">
              <div ref={ruler} class="video-timeline-plot video-timeline-ruler" role="slider" tabindex="0" aria-label="Picture playhead"
                aria-valuemin={0} aria-valuemax={duration()} aria-valuenow={current()}
                aria-valuetext={`${formatTimecode(current(), fps())}, minutes seconds frames`}
                onPointerDown={startScrub} onPointerMove={moveScrub} onPointerUp={(event) => { moveScrub(event); endScrub(event); }}
                onPointerCancel={endScrub} onLostPointerCapture={endScrub} onKeyDown={rulerKey}>
                <For each={ticks()}>{(tick) => (
                  <span class="video-timeline-tick" style={{ left: percent(tick) }}>
                    <span classList={{ "is-last": duration() - tick < step() * 0.55 && tick > 0 }}>{Number(tick.toPrecision(10))}s</span>
                  </span>
                )}</For>
                <span class="video-timeline-playhead-cap" style={{ left: percent(current()) }} />
              </div>
            </div>
          </div>

          <div class="video-timeline-grid" aria-hidden="true">
            <For each={ticks()}>{(tick) => <span style={{ left: percent(tick) }} />}</For>
          </div>

          <For each={shotLanes()}>{(lane, laneIndex) => (
            <div class="video-timeline-row video-shot-row">
              <span class="video-timeline-gutter">{laneIndex() === 0 ? "Shots" : ""}</span>
              <div class="video-timeline-axis">
                <div class="video-timeline-plot">
                  <For each={lane.shots}>{({ shot, index }) => (
                    <button type="button" class="video-shot-span"
                      classList={{
                        "is-current": activeShots().includes(shot),
                        "is-selected": props.model.shots[index]?.id === props.selectedLine,
                      }}
                      style={{ left: percent(shot.start), right: `calc(100% - ${percent(shot.end)})` }}
                      title={`${shot.name} · ${shot.path}`} aria-label={`Shot: ${shot.name}`}
                      onClick={() => selectShot(shot, index)}>
                      <span>{shot.name}</span>
                    </button>
                  )}</For>
                </div>
              </div>
            </div>
          )}</For>

          <Index each={tracks()}>{(range) => (
            <div class="video-timeline-row video-keyframe-row" classList={{ "is-selected": range().track.id === props.selectedLine }}>
              <button type="button" class="video-timeline-gutter video-track-name" title={trackName(range().track)}
                aria-pressed={range().track.id === props.selectedLine} onClick={() => props.select(range().track.id)}>
                <strong>{range().track.target}</strong>
                <Show when={range().track.property}><span>{range().track.property}</span></Show>
              </button>
              <div class="video-timeline-axis">
                <div class="video-timeline-plot">
                  <Show when={range().start !== null && range().end !== null}>
                    <div class="video-keyframe-span" style={{
                      left: percent(displayedEndpoint(range(), "start") ?? 0),
                      right: `calc(100% - ${percent(displayedEndpoint(range(), "end") ?? 0)})`,
                    }} />
                    <For each={["start", "end"] as const}>{(endpoint) => (
                      <button type="button" class="video-keyframe" classList={{
                        "is-dragging": drag()?.line === range().track.id && drag()?.endpoint === endpoint,
                        "is-coincident": displayedEndpoint(range(), "start") === displayedEndpoint(range(), "end"),
                      }} data-endpoint={endpoint}
                        style={{ left: percent(displayedEndpoint(range(), endpoint) ?? 0) }}
                        title={`${trackName(range().track)} · ${endpoint} · ${formatTimecode(displayedEndpoint(range(), endpoint) ?? 0, fps())}`}
                        aria-label={`${trackName(range().track)} ${endpoint} keyframe`}
                        onClick={() => props.select(range().track.id)}
                        onPointerDown={(event) => startEndpoint(event, range(), endpoint)}
                        onPointerMove={moveEndpoint} onPointerUp={endEndpoint}
                        onPointerCancel={cancelEndpoint} onLostPointerCapture={cancelEndpoint}
                        onKeyDown={(event) => endpointKey(event, range(), endpoint)} />
                    )}</For>
                  </Show>
                </div>
              </div>
            </div>
          )}</Index>

          <Show when={!tracks().length && !shotLanes().length}>
            <div class="video-timeline-row video-timeline-empty">
              <span class="video-timeline-gutter">Keyframes</span>
              <div class="video-timeline-axis">No animation tracks</div>
            </div>
          </Show>
          <div class="video-timeline-needle" aria-hidden="true">
            <span style={{ left: percent(current()) }} />
          </div>
        </div>
      </div>
    </section>
  );
}

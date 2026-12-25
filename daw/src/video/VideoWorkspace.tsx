import { batch, createEffect, on, createMemo, createSignal, For, onCleanup, Show } from "solid-js";
import { invoke, isTauri } from "@tauri-apps/api/core";
import { open, save } from "@tauri-apps/plugin-dialog";
import UiIcon from "../components/UiIcon";
import { tempoMapOf, type SongTiming } from "../tempoMap";
import { sessionLengthBeats, type Session, type VideoDocument } from "../types";
import afterlight from "./afterlight.strok?raw";
import { addVideoMedia, addVideoPrimitive, appendShots, parseVideoSource, type VideoPrimitive } from "./model";
import { createVideoPreview, type Drawing, type PreviewInfo } from "./preview";
import { createPictureClock } from "./pictureClock";
import Inspector from "./Inspector";
import Stage from "./Stage";
import Timeline from "./Timeline";
import "./workspace.css";

interface Props {
  video?: VideoDocument;
  session: Session;
  timing: SongTiming;
  beat: number;
  playing: boolean;
  projectPath: string | null;
  seek: (beat: number) => void;
  stop: () => void;
  change: (next: VideoDocument | undefined, discrete: boolean) => void;
  notify: (message: string) => void;
  close: () => void;
}

const filters = [{ name: "Strøk drawing or sequence", extensions: ["strok"] }];
const fileName = (path: string) => path.split(/[\\/]/).pop() ?? path;
const blank = "documentsize 1280x720\n";
const primitiveNames = { rect: "Rectangle", ellipse: "Ellipse", text: "Text" };

function SourceEditor(props: { source: string; line: number | null; edit: (next: string) => void; select: (line: number) => void }) {
  let editor!: HTMLTextAreaElement;
  let gutter!: HTMLPreElement;
  let caretLine: number | null = null;
  const lines = createMemo(() => props.source.split("\n").map((_, index) => index + 1).join("\n"));
  const update = () => {
    caretLine = editor.value.slice(0, editor.selectionStart).split("\n").length - 1;
    props.select(caretLine);
  };
  function reveal(line: number | null) {
    if (line == null || line === caretLine || !editor) return;
    caretLine = line;
    const rows = editor.value.split("\n");
    const start = rows.slice(0, line).join("\n").length + (line ? 1 : 0);
    editor.focus({ preventScroll: true });
    editor.setSelectionRange(start, start + (rows[line]?.length ?? 0));
    editor.scrollTop = Math.max(0, 19 * line - editor.clientHeight / 3);
    editor.scrollLeft = 0;
  }
  createEffect(on(() => props.line, reveal));
  return (
    <div class="video-code">
      <pre ref={gutter} aria-hidden="true">{lines()}</pre>
      <textarea ref={editor} wrap="off" spellcheck={false} aria-label="Strøk source"
        value={props.source.replace(/\r\n/g, "\n")}
        onScroll={() => { gutter.scrollTop = editor.scrollTop; }}
        onClick={update} onKeyUp={update}
        onInput={() => {
          const text = editor.value;
          props.edit(props.source.includes("\r\n") ? text.replace(/\n/g, "\r\n") : text);
          update();
        }} />
    </div>
  );
}

export default function VideoWorkspace(props: Props) {
  const [selection, select] = createSignal<number | null>(null);
  const [sourceOpen, showSource] = createSignal(false);
  const [message, warn] = createSignal("");
  const [exporting, setExporting] = createSignal(false);
  const [width, setWidth] = createSignal(960);
  let disposed = false;
  let fileInput!: HTMLInputElement;
  onCleanup(() => { disposed = true; });
  const source = () => props.video?.source ?? afterlight;
  const model = createMemo(() => parseVideoSource(source()));
  const map = createMemo(() => tempoMapOf(props.timing));
  const songDuration = createMemo(() => map().secondsAt(sessionLengthBeats(props.session)));
  const drawing = createMemo<Drawing>(() => {
    const { bpm, time_signature: [beatsPerBar], tempo_changes } = props.timing;
    return {
      source: source(), path: props.video?.path ?? props.projectPath ?? undefined, bpm, beatsPerBar,
      duration: songDuration() || 6,
      changes: (tempo_changes ?? []).map(({ bar, bpm }) => [Math.max(0, Math.round(bar)) * beatsPerBar, bpm]),
    };
  });
  const fallback = createMemo<PreviewInfo>(() => ({
    width: Math.max(1, model().width ?? 1280), height: Math.max(1, model().height ?? 720),
    fps: model().timeline?.fps || 30, has_audio: false, shots: [],
    duration: Number.parseFloat(model().timeline?.duration ?? "") || songDuration() || 6,
  }));
  const info = (): PreviewInfo => preview.ready()?.info ?? fallback();
  const clock = createPictureClock({
    duration: () => info().duration, songTime: () => map().secondsAt(props.beat), songPlaying: () => props.playing,
    seekSong: (time) => props.seek(map().beatAt(time)), stopSong: () => props.stop(),
    soundtrack: (): number | undefined => info().has_audio ? preview.ready()?.id : undefined, warn,
  });
  const preview = createVideoPreview(() => drawing(), () => props.session, clock.time, clock.playing, width);
  const beatsPerBar = () => info().clock?.beats_per_bar ?? props.timing.time_signature[0];
  const secondsAt = createMemo(() => {
    const timing = info().clock;
    if (!timing) return map().secondsAt;
    // Resolved Strøk clocks may change tempo between DAW bar lines.
    return (beat: number) => {
      let seconds = 0, cursor = 0, bpm = timing.bpm;
      for (const [at, next] of timing.changes) {
        if (at >= beat) break;
        seconds += (at - cursor) * 60 / bpm;
        cursor = at;
        bpm = next;
      }
      return seconds + (beat - cursor) * 60 / bpm;
    };
  });
  const name = () => props.video?.path ? fileName(props.video.path) : props.video ? "Song video" : "Afterlight";
  const layers = createMemo(() => model().layers.slice().reverse());
  const currentTrack = createMemo(() => model().timeline?.tracks.find((t) => t.id === selection()));
  const selectedLayer = (id: number, name: string) => selection() === id || currentTrack()?.target === name;

  function edit(next: string, discrete = true) {
    if (source() === next) return;
    warn("");
    props.change({ ...props.video, source: next }, discrete);
  }

  function replace(next: VideoDocument | undefined) {
    if (disposed) return;
    batch(() => {
      clock.pause();
      select(null);
      warn("");
      props.change(next, true);
      clock.seek(0);
    });
  }

  function reveal(line: number) {
    select(line);
    showSource(true);
  }

  function add(kind: VideoPrimitive) {
    const { width, height } = info();
    const w = Math.round(width / 5);
    const h = kind === "ellipse" ? w : Math.round(height / 5);
    const next = addVideoPrimitive(source(), kind, {
      x: Math.round((width - w) / 2), y: Math.round((height - h) / 2), width: w, height: h,
      fill: kind === "text" ? "#ffffff" : kind === "rect" ? "#71c8bb" : "#f5a35b",
    });
    selectAdded(next);
  }

  function selectAdded(next: string) {
    edit(next);
    const nodes = parseVideoSource(next).layers;
    select(nodes[nodes.length - 1]?.id ?? null);
    showSource(false);
  }

  async function chooseShots() {
    try {
      const paths = await open({ filters, multiple: true, title: "Choose one or more Strøk scenes" });
      if (!paths?.length || disposed) return;
      const files = await Promise.all(paths.map(async (path) => {
        const scene = parseVideoSource(await invoke<string>("video_read", { path }));
        if (scene.shots.length) throw new Error("Choose individual scenes. A shot cannot contain another sequence.");
        return { path, timed: !!scene.timeline?.duration };
      }));
      if (disposed) return;
      const index = model().shots.length;
      const next = appendShots(props.video ? source() : blank, files);
      if (next === source() || next === blank) { warn("Choose local Strøk scenes to start the sequence."); return; }
      edit(next);
      select(parseVideoSource(next).shots[index]?.id ?? null);
      showSource(false);
    } catch (e) { warn(String(e)); }
  }

  async function addMedia() {
    try {
      const path = await open({ multiple: false, filters: [{
        name: "Image or video", extensions: ["png", "jpg", "jpeg", "gif", "webp", "svg", "mp4", "mov", "webm", "m4v"],
      }] });
      if (!path) return;
      const [width, height] = await invoke<[number, number]>("video_media_size", { path });
      if (disposed) return;
      const next = addVideoMedia(source(), path, width, height);
      if (next === source()) warn("This file cannot be placed in the scene.");
      else selectAdded(next);
    } catch (e) { warn(String(e)); }
  }

  async function readBrowserFile(file: File) {
    try { replace({ source: await file.text() }); }
    catch (e) { warn(String(e)); }
  }

  async function openDrawing() {
    if (!isTauri()) { fileInput.click(); return; }
    try {
      const path = await open({ filters, multiple: false });
      if (path) replace({ path, source: await invoke<string>("video_read", { path }) });
    } catch (e) { warn(String(e)); }
  }

  async function saveCopy() {
    const text = source();
    const defaultPath = name().replace(/\.strok$/i, "") + ".strok";
    if (!isTauri()) {
      const link = document.createElement("a");
      link.href = URL.createObjectURL(new Blob([text], { type: "text/plain" }));
      link.download = defaultPath;
      link.click();
      setTimeout(() => URL.revokeObjectURL(link.href), 1000);
      return;
    }
    try {
      const path = await save({ filters, defaultPath });
      if (!path) return;
      await invoke("video_write", { path, source: text });
      props.notify(`Saved ${fileName(path)}`);
    } catch (e) { warn(String(e)); }
  }

  async function renderToFile(format: "png" | "mp4") {
    const plan = preview.ready();
    if (!plan || exporting()) return;
    const time = clock.time();
    setExporting(true);
    try {
      const path = await save({
        filters: [{ name: format === "mp4" ? "MPEG-4 movie" : "PNG frame", extensions: [format] }],
        defaultPath: name().replace(/\.strok$/i, "") + "." + format,
      });
      if (!path || disposed) return;
      if (format === "mp4") await invoke("video_export", { id: plan.id, path, session: props.session });
      else await invoke("video_still", { id: plan.id, path, time });
      props.notify(`Exported ${fileName(path)}`);
    } catch (e) {
      if (disposed) props.notify(String(e));
      else warn(String(e));
    } finally { setExporting(false); }
  }

  const cannotExport = () => exporting() || !preview.ready() || preview.busy() || !!preview.error();

  return (
    <section class="video-workspace" aria-label="Video workspace" classList={{ "show-code": sourceOpen() }}>
      <div class="video-tools">
        <button class="v-button" onClick={() => props.close()} title="Return to music"><UiIcon name="back" size={15} /> Music</button>
        <span class="v-divider" />
        <span class="video-name" title={props.video?.path}>{name()}</span>
        <Show when={!props.video}>
          <button class="v-button v-attach" onClick={() => props.change({ source: source() }, true)} title="Keep this example with the song">Add to song</button>
        </Show>
        <button class="v-button" onClick={() => replace({ source: blank })} title="Start a blank drawing · Undo restores the current drawing">Blank</button>
        <button class="v-button" onClick={() => void openDrawing()} title="Import a Strøk drawing or sequence"><UiIcon name="folder" size={15} /> Open…</button>
        <input ref={fileInput} hidden type="file" accept=".strok" onChange={() => {
          const file = fileInput.files?.[0];
          if (file) void readBrowserFile(file);
          fileInput.value = "";
        }} />
        <Show when={isTauri() && (!props.video || source() === blank || model().shots.length)}>
          <button class="v-button" title="Choose Strøk files to use as shots" onClick={() => void chooseShots()}>
            {model().shots.length ? "Add shots…" : "Sequence…"}
          </button>
        </Show>
        <span class="v-divider" />
        <Show when={!model().shots.length}>
          <For each={["rect", "ellipse", "text"] as const}>{(kind) => (
            <button class="v-button v-shape" title={`Add ${primitiveNames[kind].toLowerCase()}`}
              aria-label={`Add ${primitiveNames[kind].toLowerCase()}`} onClick={() => add(kind)}>
              <UiIcon name={kind} size={15} /><span>{primitiveNames[kind]}</span>
            </button>
          )}</For>
          <Show when={isTauri()}>
            <button class="v-button v-shape" title="Add image or video" aria-label="Add image or video" onClick={() => void addMedia()}>
              <UiIcon name="media" size={15} /><span>Media</span>
            </button>
          </Show>
        </Show>
        <span class="video-spacer" />
        <button class="v-button" title="Save a standalone .strok file" onClick={() => void saveCopy()}><UiIcon name="save" size={14} /> Save copy</button>
        <button class="v-button" onClick={() => void renderToFile("png")} disabled={cannotExport()} title="Export current frame at full size">PNG</button>
        <button class="v-button v-export" onClick={() => void renderToFile("mp4")} disabled={cannotExport()}
          title={info().has_audio ? "Render with the Strøk soundtrack" : "Render with the song mix"}>
          <UiIcon name="video" size={15} />{exporting() ? "Rendering…" : "Export MP4"}
        </button>
      </div>
      <div class="video-main">
        <aside class="video-browser">
          <div class="video-tabs">
            <button class="v-button" aria-pressed={selection() == null} onClick={() => select(null)}>
              <UiIcon name="video" size={15} /> {model().shots.length ? "Sequence" : "Scene"}
            </button>
            <button class="v-button" title="Reload linked artwork and score from disk" aria-label="Reload linked files"
              onClick={preview.reload}><UiIcon name="reset" size={14} /></button>
          </div>
          <div class="video-stack">
            <p>{model().shots.length ? "Shots" : "Layers"}<span>{model().shots.length || layers().length}</span></p>
            <For each={model().shots}>{(shot, i) => (
              <button class="v-item" title={shot.path} aria-pressed={selection() === shot.id}
                onClick={() => { select(shot.id); clock.seek(info().shots[i()]?.start ?? 0); }} onDblClick={() => reveal(shot.id)}>
                <small>{String(i() + 1).padStart(2, "0")}</small>
                <span>{shot.section || fileName(shot.path).replace(/\.strok$/i, "")}</span>
                <small>{shot.duration}</small>
              </button>
            )}</For>
            <For each={layers()}>{(layer) => (
              <button class="v-item" aria-pressed={selectedLayer(layer.id, layer.name)} onClick={() => select(layer.id)}
                onDblClick={() => reveal(layer.id)} title={`${layer.kind} ${layer.name} · line ${layer.id + 1}`}>
                <Show when={layer.fill?.startsWith("#")} fallback={<UiIcon name={layer.kind} size={14} />}>
                  <i style={{ background: layer.fill ?? undefined }} />
                </Show>
                <span>{layer.name}</span>
                <Show when={model().timeline?.tracks.some((t) => t.target === layer.name)}><UiIcon name="automation" size={13} /></Show>
                <Show when={!layer.editable.position}><UiIcon name="lock" size={11} /></Show>
              </button>
            )}</For>
            <Show when={!layers().length && !model().shots.length}><div class="v-hint">Add a shape or text above to start drawing.</div></Show>
          </div>
          <Show when={props.video}>
            <button class="v-button v-remove" onClick={() => replace(undefined)} title="Remove this drawing from the song · Undo restores it">Remove from song</button>
          </Show>
        </aside>
        <div class="video-monitor">
          <Stage info={info()} model={model()} image={preview.image()} layers={preview.layers()} source={source()}
            playing={clock.playing()} selectedLine={selection()} select={select} edit={edit} reveal={reveal}
            draft={preview.setDraft} suggestWidth={setWidth} warn={warn} />
          <Show when={message() || preview.error() || info().note}>{(error) => (
            <div class="video-diagnostic" role="alert">
              <span>{error()}</span>
              <Show when={message()} fallback={<button class="v-button" onClick={() => showSource(true)}>Source</button>}>
                <button class="v-button" aria-label="Dismiss" onClick={() => warn("")}><UiIcon name="close" size={14} /></button>
              </Show>
            </div>
          )}</Show>
          <div class="video-readout">
            <span>{info().width} × {info().height}</span>
            <span>{preview.busy() ? "Preparing…" : preview.error() && preview.image() ? "Last valid frame" :
              info().has_audio ? "Strøk soundtrack" : "Song clock"}</span>
            <span>{info().duration.toFixed(2)} s</span>
          </div>
        </div>
        <aside class="video-properties">
          <div class="video-tabs">
            <button class="v-button" aria-pressed={!sourceOpen()} onClick={() => showSource(false)}><UiIcon name="settings" size={14} />Inspector</button>
            <button class="v-button" aria-pressed={sourceOpen()} onClick={() => showSource(true)}><UiIcon name="code" size={15} />Source</button>
          </div>
          <Show when={sourceOpen()} fallback={
            <Inspector source={source()} model={model()} info={info()} selectedLine={selection()} time={clock.time()}
              select={select} edit={edit} reveal={reveal} warn={warn} secondsAt={secondsAt()} beatsPerBar={beatsPerBar()} />
          }>
            <SourceEditor source={source()} line={selection()} edit={(next) => edit(next, false)} select={select} />
          </Show>
        </aside>
      </div>
      <Timeline source={source()} model={model()} info={info()} time={clock.time()} playing={clock.playing()}
        selectedLine={selection()} select={select} seek={clock.seek} togglePlayback={() => void clock.togglePlayback()}
        edit={edit} secondsAt={secondsAt()} beatsPerBar={beatsPerBar()} />
    </section>
  );
}

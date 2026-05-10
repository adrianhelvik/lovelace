import { createMemo, createSignal, onCleanup, onMount, Show } from "solid-js";

import type { Clip, EffectSpec, Session, Track } from "./types";
import { sessionLengthBeats } from "./types";
import { createTransport } from "./transport";
import { createSessionHistory } from "./history";
import { copyClip, pasteClip } from "./clipboard";
import {
  bounceToWav,
  newProject,
  openProject,
  saveProjectAs,
  saveProjectTo,
} from "./project";

const CLIP_SNAP_BARS = 0.25; // matches Clip.tsx / TrackLane.tsx

import Header from "./components/Header";
import TransportBar from "./components/TransportBar";
import Arrangement from "./components/Arrangement";
import SessionDetails from "./components/SessionDetails";
import PianoRoll from "./components/PianoRoll";
import InstrumentLibrary from "./components/InstrumentLibrary";
import EffectRack from "./components/EffectRack";
import ShortcutsOverlay from "./components/ShortcutsOverlay";

const DEFAULT_PIXELS_PER_BEAT = 64;
const MIN_PIXELS_PER_BEAT = 16;
const MAX_PIXELS_PER_BEAT = 256;
const ZOOM_FACTOR = 1.4;
const TRACK_COLORS = [
  "var(--color-track-1)",
  "var(--color-track-2)",
  "var(--color-track-3)",
  "var(--color-track-4)",
  "var(--color-track-5)",
  "var(--color-track-6)",
];

function updateClipInSession(
  session: Session,
  clipId: number,
  next: Clip,
): Session {
  return {
    ...session,
    tracks: session.tracks.map((t) => ({
      ...t,
      clips: t.clips.map((c) => (c.id === clipId ? next : c)),
    })),
  };
}

function findClipAndTrackIndex(
  session: Session,
  clipId: number,
): { trackIdx: number; clip: Clip } | null {
  for (let ti = 0; ti < session.tracks.length; ti++) {
    const c = session.tracks[ti].clips.find((c) => c.id === clipId);
    if (c) return { trackIdx: ti, clip: c };
  }
  return null;
}

function nextId(existing: number[]): number {
  return existing.length === 0 ? 1 : Math.max(...existing) + 1;
}

const DEFAULT_INSTRUMENTS = [
  "sine(@pitch) -> adsr(0.01, 0.1, 0.7, 0.2)",
  "saw(@pitch) -> lpf(800, 0.5) -> adsr(0.01, 0.2, 0.6, 0.3)",
  "square(@pitch) -> lpf(1500, 0.4) -> adsr(0.005, 0.15, 0.5, 0.25)",
  "triangle(@pitch) -> adsr(0.05, 0.3, 0.4, 0.4)",
  "saw(@pitch) -> lpf(2000, 0.7) -> drive(0.3) -> adsr(0.01, 0.2, 0.5, 0.3)",
];

export default function App() {
  const history = createSessionHistory(null);
  const session = history.session;
  const setSession = history.setSession;
  const [projectPath, setProjectPath] = createSignal<string | null>(null);
  const [emitted, setEmitted] = createSignal("");
  const [selectedClipId, setSelectedClipId] = createSignal<number | null>(null);
  const [editingClipId, setEditingClipId] = createSignal<number | null>(null);
  const [bounceStatus, setBounceStatus] = createSignal<string | null>(null);
  const [libraryTrackId, setLibraryTrackId] = createSignal<number | null>(null);
  const [effectRackTrackId, setEffectRackTrackId] = createSignal<number | null>(null);
  const [showShortcuts, setShowShortcuts] = createSignal(false);
  const [pixelsPerBeat, setPixelsPerBeat] = createSignal(DEFAULT_PIXELS_PER_BEAT);
  const [gridSubdivisions, setGridSubdivisions] = createSignal(4); // 1/16 note
  const transport = createTransport();

  function zoomIn() {
    setPixelsPerBeat((p) => Math.min(MAX_PIXELS_PER_BEAT, p * ZOOM_FACTOR));
  }
  function zoomOut() {
    setPixelsPerBeat((p) => Math.max(MIN_PIXELS_PER_BEAT, p / ZOOM_FACTOR));
  }
  function zoomReset() {
    setPixelsPerBeat(DEFAULT_PIXELS_PER_BEAT);
  }

  onMount(async () => {
    history.resetSession(await newProject());

    const beforeUnload = (e: BeforeUnloadEvent) => {
      if (history.isDirty()) {
        e.preventDefault();
        e.returnValue = "";
      }
    };
    window.addEventListener("beforeunload", beforeUnload);
    onCleanup(() => window.removeEventListener("beforeunload", beforeUnload));

    const handler = (e: KeyboardEvent) => {
      const target = e.target as HTMLElement | null;
      if (target && (target.tagName === "INPUT" || target.tagName === "TEXTAREA"))
        return;
      const mod = e.metaKey || e.ctrlKey;

      if (e.code === "Space" && !mod) {
        e.preventDefault();
        handlePlayPause();
        return;
      }
      if (e.key === "Escape") {
        // Esc is owned by the piano roll when it's open; otherwise stop transport
        if (editingClipId() == null) handleStop();
        return;
      }
      if ((e.key === "Backspace" || e.key === "Delete") && !mod) {
        // Delete selected clip from arrangement (piano roll handles its own delete)
        if (editingClipId() == null && selectedClipId() != null) {
          e.preventDefault();
          handleRemoveClip(selectedClipId()!);
          return;
        }
      }
      if (mod && (e.key === "s" || e.key === "S")) {
        e.preventDefault();
        if (e.shiftKey) handleSaveAs();
        else handleSave();
      } else if (mod && (e.key === "o" || e.key === "O")) {
        e.preventDefault();
        handleOpen();
      } else if (mod && (e.key === "n" || e.key === "N")) {
        e.preventDefault();
        handleNew();
      } else if (mod && e.shiftKey && (e.key === "T" || e.key === "t")) {
        e.preventDefault();
        handleAddTrack();
      } else if (mod && (e.key === "b" || e.key === "B")) {
        e.preventDefault();
        handleBounce();
      } else if (mod && (e.key === "d" || e.key === "D")) {
        e.preventDefault();
        if (editingClipId() == null && selectedClipId() != null) {
          handleDuplicateClip(selectedClipId()!);
        }
      } else if (mod && (e.key === "e" || e.key === "E")) {
        e.preventDefault();
        if (editingClipId() == null && selectedClipId() != null) {
          handleSplitClip(selectedClipId()!);
        }
      } else if (mod && (e.key === "c" || e.key === "C")) {
        // Piano roll owns C/X/V while it's open (note clipboard).
        if (editingClipId() == null && selectedClipId() != null) {
          e.preventDefault();
          handleCopyClip(selectedClipId()!);
        }
      } else if (mod && (e.key === "x" || e.key === "X")) {
        if (editingClipId() == null && selectedClipId() != null) {
          e.preventDefault();
          handleCutClip(selectedClipId()!);
        }
      } else if (mod && (e.key === "v" || e.key === "V")) {
        if (editingClipId() == null) {
          e.preventDefault();
          handlePasteClip();
        }
      } else if (mod && !e.shiftKey && (e.key === "z" || e.key === "Z")) {
        e.preventDefault();
        history.undo();
      } else if (
        mod &&
        ((e.shiftKey && (e.key === "z" || e.key === "Z")) ||
          e.key === "y" ||
          e.key === "Y")
      ) {
        e.preventDefault();
        history.redo();
      } else if (mod && (e.key === "=" || e.key === "+")) {
        e.preventDefault();
        zoomIn();
      } else if (mod && e.key === "-") {
        e.preventDefault();
        zoomOut();
      } else if (mod && e.key === "0") {
        e.preventDefault();
        zoomReset();
      } else if (!mod && (e.key === "l" || e.key === "L")) {
        e.preventDefault();
        transport.toggleLoop(bpm());
      } else if (!mod && e.key === "?") {
        e.preventDefault();
        setShowShortcuts((v) => !v);
      }
    };
    window.addEventListener("keydown", handler);
    onCleanup(() => window.removeEventListener("keydown", handler));
  });

  const beatsPerBar = createMemo(() => session()?.time_signature[0] ?? 4);
  const bpm = createMemo(() => session()?.bpm ?? 120);
  const masterVolume = createMemo(() => session()?.master_volume ?? 1.0);
  const totalBeats = createMemo(() => {
    const s = session();
    return s ? sessionLengthBeats(s) : 0;
  });

  function confirmDiscard(action: string): boolean {
    return (
      !history.isDirty() ||
      confirm(`You have unsaved changes. ${action} anyway?`)
    );
  }

  async function handleNew() {
    if (!confirmDiscard("Start a new project")) return;
    history.resetSession(await newProject());
    setProjectPath(null);
    setEmitted("");
    setSelectedClipId(null);
    setLibraryTrackId(null);
    setEffectRackTrackId(null);
    await transport.stop();
    await transport.clearLoop(bpm());
  }

  async function handleOpen() {
    if (!confirmDiscard("Open another project")) return;
    const result = await openProject();
    if (!result) return;
    history.resetSession(result.session);
    setProjectPath(result.path);
    setEmitted("");
    setSelectedClipId(null);
    setLibraryTrackId(null);
    setEffectRackTrackId(null);
    await transport.stop();
    await transport.clearLoop(bpm());
  }

  async function handleSave() {
    const s = session();
    if (!s) return;
    const path = projectPath();
    if (path) {
      await saveProjectTo(s, path);
      history.markSaved(s);
    } else {
      const result = await saveProjectAs(s);
      if (result) {
        setProjectPath(result.path);
        history.markSaved(s);
      }
    }
  }

  async function handleSaveAs() {
    const s = session();
    if (!s) return;
    const result = await saveProjectAs(s);
    if (result) {
      setProjectPath(result.path);
      history.markSaved(s);
    }
  }

  async function handleBounce() {
    const s = session();
    if (!s) return;
    setBounceStatus("rendering…");
    try {
      const result = await bounceToWav(s);
      if (result) {
        const slash = result.path.lastIndexOf("/");
        const name = slash >= 0 ? result.path.slice(slash + 1) : result.path;
        setBounceStatus(`bounced ${name}`);
        setTimeout(() => setBounceStatus(null), 4000);
      } else {
        setBounceStatus(null);
      }
    } catch (e) {
      setBounceStatus(`error: ${e}`);
      setTimeout(() => setBounceStatus(null), 6000);
    }
  }

  async function handlePlayPause() {
    const s = session();
    if (!s) return;
    if (transport.state() === "playing") {
      await transport.pause();
    } else {
      await transport.play(s);
    }
  }

  async function handleStop() {
    await transport.stop();
  }

  async function handleSeek(beat: number) {
    await transport.seek(beat, bpm());
  }

  function handleSelectClip(clipId: number) {
    setSelectedClipId(clipId);
  }

  async function handleChangeBpm(next: number) {
    const wasPlaying = transport.state() === "playing";
    history.beginTransaction();
    setSession((s) => (s ? { ...s, bpm: next } : s));
    if (wasPlaying) await transport.stop();
  }

  async function handleChangeTimeSignature(ts: [number, number]) {
    const wasPlaying = transport.state() === "playing";
    history.beginTransaction();
    setSession((s) => (s ? { ...s, time_signature: ts } : s));
    if (wasPlaying) await transport.stop();
  }

  function handleAddTrack() {
    history.beginTransaction();
    setSession((s) => {
      if (!s) return s;
      const trackIds = s.tracks.map((t) => t.id);
      const trackId = nextId(trackIds);
      const clipId = nextId(s.tracks.flatMap((t) => t.clips.map((c) => c.id)));
      const instrument =
        DEFAULT_INSTRUMENTS[s.tracks.length % DEFAULT_INSTRUMENTS.length];
      const track: Track = {
        id: trackId,
        name: `track ${trackId}`,
        instrument,
        clips: [
          {
            id: clipId,
            start_bars: 0,
            length_bars: 1,
            notes: [],
          },
        ],
      };
      return { ...s, tracks: [...s.tracks, track] };
    });
  }

  function handleMoveTrack(trackId: number, delta: -1 | 1) {
    history.beginTransaction();
    setSession((s) => {
      if (!s) return s;
      const i = s.tracks.findIndex((t) => t.id === trackId);
      const j = i + delta;
      if (i < 0 || j < 0 || j >= s.tracks.length) return s;
      const tracks = [...s.tracks];
      [tracks[i], tracks[j]] = [tracks[j], tracks[i]];
      return { ...s, tracks };
    });
  }

  function handleDuplicateTrack(trackId: number) {
    history.beginTransaction();
    setSession((s) => {
      if (!s) return s;
      const i = s.tracks.findIndex((t) => t.id === trackId);
      if (i < 0) return s;
      const src = s.tracks[i];
      const newTrackId = nextId(s.tracks.map((t) => t.id));
      let nextClipId = nextId(s.tracks.flatMap((t) => t.clips.map((c) => c.id)));
      const copy: Track = {
        ...src,
        id: newTrackId,
        name: `${src.name} copy`,
        effects: src.effects?.map((fx) => ({ ...fx, params: [...fx.params] })),
        clips: src.clips.map((c) => ({
          ...c,
          id: nextClipId++,
          notes: c.notes.map((n) => ({ ...n })),
        })),
      };
      const tracks = [...s.tracks];
      tracks.splice(i + 1, 0, copy);
      return { ...s, tracks };
    });
  }

  function handleRenameTrack(trackId: number, name: string) {
    history.beginTransaction();
    setSession((s) =>
      s
        ? {
            ...s,
            tracks: s.tracks.map((t) => (t.id === trackId ? { ...t, name } : t)),
          }
        : s,
    );
  }

  function handleChangeInstrument(trackId: number, instrument: string) {
    history.beginTransaction();
    setSession((s) =>
      s
        ? {
            ...s,
            tracks: s.tracks.map((t) =>
              t.id === trackId ? { ...t, instrument } : t,
            ),
          }
        : s,
    );
  }

  function setTrackEffects(trackId: number, effects: EffectSpec[]) {
    setSession((s) =>
      s
        ? {
            ...s,
            tracks: s.tracks.map((t) => (t.id === trackId ? { ...t, effects } : t)),
          }
        : s,
    );
  }
  /** Param tweaks coalesce in undo history. */
  function handleEffectsParamChange(trackId: number, effects: EffectSpec[]) {
    setTrackEffects(trackId, effects);
  }
  /** Add / remove / reorder is its own undo step. */
  function handleEffectsChainChange(trackId: number, effects: EffectSpec[]) {
    history.beginTransaction();
    setTrackEffects(trackId, effects);
  }

  function handleToggleMute(trackId: number) {
    history.beginTransaction();
    setSession((s) =>
      s
        ? {
            ...s,
            tracks: s.tracks.map((t) =>
              t.id === trackId ? { ...t, muted: !t.muted } : t,
            ),
          }
        : s,
    );
  }

  function handleChangeVolume(trackId: number, volume: number) {
    setSession((s) =>
      s
        ? {
            ...s,
            tracks: s.tracks.map((t) =>
              t.id === trackId ? { ...t, volume } : t,
            ),
          }
        : s,
    );
  }

  function handleChangeMasterVolume(volume: number) {
    setSession((s) => (s ? { ...s, master_volume: volume } : s));
  }

  function handleChangePan(trackId: number, pan: number) {
    setSession((s) =>
      s
        ? {
            ...s,
            tracks: s.tracks.map((t) =>
              t.id === trackId ? { ...t, pan } : t,
            ),
          }
        : s,
    );
  }

  function handleChangeTranspose(trackId: number, transpose: number) {
    history.beginTransaction();
    const clamped = Math.max(-48, Math.min(48, Math.round(transpose)));
    setSession((s) =>
      s
        ? {
            ...s,
            tracks: s.tracks.map((t) =>
              t.id === trackId ? { ...t, transpose: clamped } : t,
            ),
          }
        : s,
    );
  }

  function handleToggleSolo(trackId: number) {
    history.beginTransaction();
    setSession((s) =>
      s
        ? {
            ...s,
            tracks: s.tracks.map((t) =>
              t.id === trackId ? { ...t, solo: !t.solo } : t,
            ),
          }
        : s,
    );
  }

  function handleRemoveTrack(trackId: number) {
    history.beginTransaction();
    setSession((s) => {
      if (!s) return s;
      const removedClipIds = new Set(
        s.tracks.find((t) => t.id === trackId)?.clips.map((c) => c.id) ?? [],
      );
      const next = { ...s, tracks: s.tracks.filter((t) => t.id !== trackId) };
      // close piano roll if its clip was removed
      if (editingClipId() != null && removedClipIds.has(editingClipId()!)) {
        setEditingClipId(null);
      }
      if (selectedClipId() != null && removedClipIds.has(selectedClipId()!)) {
        setSelectedClipId(null);
      }
      if (libraryTrackId() === trackId) setLibraryTrackId(null);
      if (effectRackTrackId() === trackId) setEffectRackTrackId(null);
      return next;
    });
  }

  function handleOpenClip(clipId: number) {
    setSelectedClipId(clipId);
    setEditingClipId(clipId);
  }

  function handleClipChange(next: Clip) {
    setSession((s) => (s ? updateClipInSession(s, next.id, next) : s));
  }

  function handleToggleClipMute(clipId: number) {
    history.beginTransaction();
    setSession((s) =>
      s
        ? {
            ...s,
            tracks: s.tracks.map((t) => ({
              ...t,
              clips: t.clips.map((c) =>
                c.id === clipId ? { ...c, muted: !c.muted } : c,
              ),
            })),
          }
        : s,
    );
  }

  function handleCreateClipAt(trackId: number, startBars: number) {
    history.beginTransaction();
    setSession((s) => {
      if (!s) return s;
      const allClipIds = s.tracks.flatMap((t) => t.clips.map((c) => c.id));
      const newId = nextId(allClipIds);
      return {
        ...s,
        tracks: s.tracks.map((t) =>
          t.id === trackId
            ? {
                ...t,
                clips: [
                  ...t.clips,
                  {
                    id: newId,
                    start_bars: startBars,
                    length_bars: 1,
                    notes: [],
                  },
                ],
              }
            : t,
        ),
      };
    });
    setSelectedClipId(null);
  }

  function handleMoveClip(clipId: number, newStartBars: number) {
    setSession((s) =>
      s
        ? {
            ...s,
            tracks: s.tracks.map((t) => ({
              ...t,
              clips: t.clips.map((c) =>
                c.id === clipId ? { ...c, start_bars: newStartBars } : c,
              ),
            })),
          }
        : s,
    );
  }

  function handleResizeClip(clipId: number, newLengthBars: number) {
    setSession((s) =>
      s
        ? {
            ...s,
            tracks: s.tracks.map((t) => ({
              ...t,
              clips: t.clips.map((c) =>
                c.id === clipId ? { ...c, length_bars: newLengthBars } : c,
              ),
            })),
          }
        : s,
    );
  }

  function handleRemoveClip(clipId: number) {
    history.beginTransaction();
    setSession((s) =>
      s
        ? {
            ...s,
            tracks: s.tracks.map((t) => ({
              ...t,
              clips: t.clips.filter((c) => c.id !== clipId),
            })),
          }
        : s,
    );
    if (editingClipId() === clipId) setEditingClipId(null);
    if (selectedClipId() === clipId) setSelectedClipId(null);
  }

  function handleDuplicateClip(clipId: number) {
    const s = session();
    if (!s) return;
    const trackIdx = s.tracks.findIndex((t) => t.clips.some((c) => c.id === clipId));
    if (trackIdx < 0) return;
    const track = s.tracks[trackIdx];
    const src = track.clips.find((c) => c.id === clipId)!;
    // Place the copy right after the source; if that lands on another clip,
    // skip past it so duplicates land in free space (overlap is allowed now,
    // but stacking the copy exactly on top of a neighbour is rarely wanted).
    let start = src.start_bars + src.length_bars;
    const sorted = [...track.clips].sort((a, b) => a.start_bars - b.start_bars);
    let moved = true;
    while (moved) {
      moved = false;
      for (const c of sorted) {
        const cEnd = c.start_bars + c.length_bars;
        if (start < cEnd - 1e-9 && start + src.length_bars > c.start_bars + 1e-9) {
          start = cEnd;
          moved = true;
        }
      }
    }
    const newId = nextId(s.tracks.flatMap((t) => t.clips.map((c) => c.id)));
    const copy: Clip = {
      id: newId,
      start_bars: start,
      length_bars: src.length_bars,
      notes: src.notes.map((n) => ({ ...n })),
      name: src.name,
      muted: src.muted,
    };
    history.beginTransaction();
    setSession((cur) =>
      cur
        ? {
            ...cur,
            tracks: cur.tracks.map((t) =>
              t.id === track.id ? { ...t, clips: [...t.clips, copy] } : t,
            ),
          }
        : cur,
    );
    setSelectedClipId(newId);
  }

  /** Split the selected clip in two at the playhead (snapped to a quarter-bar). */
  function handleSplitClip(clipId: number) {
    const s = session();
    if (!s) return;
    const track = s.tracks.find((t) => t.clips.some((c) => c.id === clipId));
    if (!track) return;
    const clip = track.clips.find((c) => c.id === clipId)!;
    const bpb = s.time_signature[0];
    const snapBeats = 0.25 * bpb; // a quarter-bar in beats
    const clipStartBeats = clip.start_bars * bpb;
    const clipLenBeats = clip.length_bars * bpb;
    const rel = transport.positionBeats(s.bpm) - clipStartBeats;
    const splitBeats = Math.round(rel / snapBeats) * snapBeats;
    if (splitBeats <= 1e-6 || splitBeats >= clipLenBeats - 1e-6) return; // playhead must be strictly inside
    const splitBars = splitBeats / bpb;
    const newId = nextId(s.tracks.flatMap((t) => t.clips.map((c) => c.id)));
    const left: Clip = {
      ...clip,
      length_bars: splitBars,
      notes: clip.notes.filter((n) => n.start_beats < splitBeats - 1e-6).map((n) => ({ ...n })),
    };
    const right: Clip = {
      ...clip,
      id: newId,
      start_bars: clip.start_bars + splitBars,
      length_bars: clip.length_bars - splitBars,
      notes: clip.notes
        .filter((n) => n.start_beats >= splitBeats - 1e-6)
        .map((n) => ({ ...n, start_beats: n.start_beats - splitBeats })),
    };
    history.beginTransaction();
    setSession((cur) =>
      cur
        ? {
            ...cur,
            tracks: cur.tracks.map((t) =>
              t.id === track.id
                ? { ...t, clips: t.clips.flatMap((c) => (c.id === clipId ? [left, right] : [c])) }
                : t,
            ),
          }
        : cur,
    );
    setSelectedClipId(right.id);
  }

  function handleCopyClip(clipId: number) {
    const s = session();
    if (!s) return;
    const trackIdx = s.tracks.findIndex((t) => t.clips.some((c) => c.id === clipId));
    if (trackIdx < 0) return;
    const clip = s.tracks[trackIdx].clips.find((c) => c.id === clipId)!;
    copyClip(clip, trackIdx);
  }

  function handleCutClip(clipId: number) {
    handleCopyClip(clipId);
    handleRemoveClip(clipId);
  }

  /** Paste the buffered clip onto its original track (clamped to the track
   *  count) at the playhead, snapped to a quarter-bar. */
  function handlePasteClip() {
    const buf = pasteClip();
    const s = session();
    if (!buf || !s || s.tracks.length === 0) return;
    const trackIdx = Math.min(buf.trackIndex, s.tracks.length - 1);
    const bpb = s.time_signature[0];
    const playheadBars = transport.positionBeats(s.bpm) / bpb;
    const startBars = Math.max(0, Math.round(playheadBars / CLIP_SNAP_BARS) * CLIP_SNAP_BARS);
    const newId = nextId(s.tracks.flatMap((t) => t.clips.map((c) => c.id)));
    const copy: Clip = { ...buf.clip, id: newId, start_bars: startBars };
    history.beginTransaction();
    setSession((cur) =>
      cur
        ? {
            ...cur,
            tracks: cur.tracks.map((t, i) =>
              i === trackIdx ? { ...t, clips: [...t.clips, copy] } : t,
            ),
          }
        : cur,
    );
    setSelectedClipId(newId);
  }

  function handlePianoRollClose() {
    setEditingClipId(null);
  }

  const editingClipInfo = createMemo(() => {
    const id = editingClipId();
    const s = session();
    if (id == null || !s) return null;
    return findClipAndTrackIndex(s, id);
  });

  const projectName = () => {
    const path = projectPath();
    if (!path) return "untitled";
    const slash = path.lastIndexOf("/");
    return slash >= 0 ? path.slice(slash + 1) : path;
  };

  return (
    <main class="h-screen w-screen flex flex-col bg-(--color-bg) text-(--color-text) overflow-hidden">
      <Header
        projectName={projectName()}
        isDirty={history.isDirty()}
        bounceStatus={bounceStatus()}
        onNew={handleNew}
        onOpen={handleOpen}
        onSave={handleSave}
        onSaveAs={handleSaveAs}
        onBounce={handleBounce}
        onShowShortcuts={() => setShowShortcuts(true)}
      />
      <TransportBar
        state={transport.state()}
        positionBeats={transport.positionBeats(bpm())}
        totalBeats={totalBeats()}
        beatsPerBar={beatsPerBar()}
        bpm={bpm()}
        timeSignature={session()?.time_signature ?? [4, 4]}
        loopEnabled={transport.loopEnabled()}
        loopRegion={transport.loopRegion()}
        metronomeEnabled={transport.metronomeEnabled()}
        masterVolume={masterVolume()}
        level={transport.level()}
        onPlayPause={handlePlayPause}
        onStop={handleStop}
        onToggleLoop={() => transport.toggleLoop(bpm())}
        onClearLoop={() => transport.clearLoop(bpm())}
        onToggleMetronome={() => {
          const s = session();
          if (s) transport.toggleMetronome(s);
        }}
        onChangeMasterVolume={handleChangeMasterVolume}
        onChangeBpm={handleChangeBpm}
        onChangeTimeSignature={handleChangeTimeSignature}
      />

      <Show when={transport.error()}>
        <div class="px-5 py-2 bg-red-900/40 border-b border-red-800 text-red-200 text-xs shrink-0">
          {transport.error()}
        </div>
      </Show>

      <Show
        when={session()}
        fallback={
          <div class="flex-1 flex items-center justify-center text-(--color-text-muted)">
            Loading…
          </div>
        }
      >
        {(s) => (
          <>
            <div class="flex-1 min-h-0 relative flex flex-col">
              <Arrangement
                session={s()}
                pixelsPerBeat={pixelsPerBeat()}
                positionBeats={transport.positionBeats(bpm())}
                isPlaying={transport.state() === "playing"}
                selectedClipId={selectedClipId()}
                loopRegion={transport.loopRegion()}
                loopEnabled={transport.loopEnabled()}
                onSelectClip={handleSelectClip}
                onOpenClip={handleOpenClip}
                onToggleClipMute={handleToggleClipMute}
                onSeekBeat={handleSeek}
                onSetLoop={(a, b) => transport.setLoopRegion(a, b, bpm())}
                onAddTrack={handleAddTrack}
                onRenameTrack={handleRenameTrack}
                onChangeInstrument={handleChangeInstrument}
                onToggleMute={handleToggleMute}
                onToggleSolo={handleToggleSolo}
                onOpenLibrary={(trackId) => setLibraryTrackId(trackId)}
                onOpenEffectRack={(trackId) => setEffectRackTrackId(trackId)}
                onChangeVolume={handleChangeVolume}
                onChangePan={handleChangePan}
                onChangeTranspose={handleChangeTranspose}
                onMoveTrack={handleMoveTrack}
                onDuplicateTrack={handleDuplicateTrack}
                onRemoveTrack={handleRemoveTrack}
                onCreateClipAt={handleCreateClipAt}
                onMoveClip={handleMoveClip}
                onResizeClip={handleResizeClip}
              />
              <Show when={editingClipInfo()}>
                {(info) => (
                  <PianoRoll
                    clip={info().clip}
                    beatsPerBar={beatsPerBar()}
                    pixelsPerBeat={pixelsPerBeat()}
                    trackColor={TRACK_COLORS[info().trackIdx % TRACK_COLORS.length]}
                    gridSubdivisions={gridSubdivisions()}
                    onChangeGrid={setGridSubdivisions}
                    onChange={handleClipChange}
                    onClose={handlePianoRollClose}
                  />
                )}
              </Show>
              <Show when={(() => {
                const id = libraryTrackId();
                if (id == null) return null;
                const t = s().tracks.find((t) => t.id === id);
                return t ? { track: t, idx: s().tracks.indexOf(t) } : null;
              })()}>
                {(info) => (
                  <InstrumentLibrary
                    currentExpression={info().track.instrument}
                    trackName={info().track.name}
                    trackColor={TRACK_COLORS[info().idx % TRACK_COLORS.length]}
                    onSelect={(expr) =>
                      handleChangeInstrument(info().track.id, expr)
                    }
                    onClose={() => setLibraryTrackId(null)}
                  />
                )}
              </Show>
              <Show when={(() => {
                const id = effectRackTrackId();
                if (id == null) return null;
                const t = s().tracks.find((t) => t.id === id);
                return t ? { track: t, idx: s().tracks.indexOf(t) } : null;
              })()}>
                {(info) => (
                  <EffectRack
                    trackName={info().track.name}
                    trackColor={TRACK_COLORS[info().idx % TRACK_COLORS.length]}
                    effects={info().track.effects ?? []}
                    onChangeParams={(fx) =>
                      handleEffectsParamChange(info().track.id, fx)
                    }
                    onChangeChain={(fx) =>
                      handleEffectsChainChange(info().track.id, fx)
                    }
                    onClose={() => setEffectRackTrackId(null)}
                  />
                )}
              </Show>
            </div>
            <SessionDetails
              session={s()}
              emitted={emitted()}
              onEmit={setEmitted}
            />
          </>
        )}
      </Show>
      <Show when={showShortcuts()}>
        <ShortcutsOverlay onClose={() => setShowShortcuts(false)} />
      </Show>
    </main>
  );
}

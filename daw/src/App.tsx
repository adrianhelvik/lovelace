import { followSoundNames, newTrackName, soundName } from "./trackNames";
import { formatBars, formatDb, formatSemitones } from "./units";
import { songRegionDropAtPoint, songRegionSize } from "./components/songRegionGeometry";
import VideoWorkspace from "./video/VideoWorkspace";
import { describeEdit } from "./describeEdit";
import { failureReason } from "./failureReason";
import { trackEffectCount } from "./effectCount";
import { addLoosePhrase, removePlacement, setPlacementMuted, transferPlacement, type PlacementSource, type PlacementTarget } from "./canvasPlacements";
import { occurrencePreview } from "./occurrencePreview";
import { createStatusLabel, fileName, reportExportFailure, saveOrReport } from "./fileFeedback";
import { instrumentInput } from "./instrumentInput";
import SoundAssignmentPanel from "./components/SoundAssignmentPanel";
import PhraseUsagePanel from "./components/PhraseUsagePanel";
import type { PlaybackTarget } from "./playbackTarget";
import { createPlayback, sameSounding, type WaitingTake } from "./playback";
import { TAKE_CANCELLED, isMissingAudioError, transportErrorSentence } from "./playbackMessages";
import { removeOnCleanup } from "./subscription";
import { createEffect, createMemo, createSignal, getOwner, on, onCleanup, onMount, runWithOwner, Show, untrack } from "solid-js";
import { invoke, isTauri } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

import type { AutoPoint, Bus, Clip, Duck, EffectChain, EffectSpec, GraphSynth, Macro, Marker, MasterMixEntry, Note, Pattern, Section, Send, ProjectDocument, Session, TempoChange, Track, AudioPeaks, VideoDocument } from "./types";
import { effectiveClipNotes, sessionLengthBeats } from "./types";
import { createTransport } from "./transport";
import { sameTiming, tempoMapOf, type SongTiming } from "./tempoMap";
import { ducksWithoutTracks, withDuckChanged, withTrackDuck } from "./trackDucks";
import { padsOfSession, withoutDucksOnMissingPads } from "./duckPads";
import { removeBus, renameBus, withBusLevel } from "./busRouting";
import { recordIntoCurve, type RecSample } from "./automationRecord";
import { createBusMeters, createTrackMeters } from "./trackMeters";
import { createGainReduction } from "./gainReduction";
import { createModulationValues } from "./modulationValues";
import { createSongNavigation } from "./createSongNavigation";
import { presentationForSongOpen, songSwitchBlockedMessage, workspaceEscapeAction, workspaceHandlesKey, type ArrangementPresentation } from "./workspaceNavigation";
import { barAt, parseBarPosition } from "./barPosition";
import { AGENT_REQUEST_EVENT, createAgentLink, type AgentReply, type AgentRequest } from "./agentLink";
import { createProjectWorkspace } from "./createProjectWorkspace";
import { commitSongSession, createSong, renameSong, moveSong, projectSongSession, deletePhrase, removeLooseCard, deleteSong,
  duplicateSong, deleteInstrument, duplicateInstrument } from "./projectDocument";
import { importSongSession } from "./songImport";
import { importParsedSession, importAudio } from "./fileImport";
import { demoFileBrowser, draggedAudioFile, dragHasAudioFile, tauriFileBrowser } from "./fileBrowser";
import { prepareFileAudition } from "./fileAudition";
import { isKit, kitWithFileOnPad } from "./kit";
import { audioPathsOf, filesFoundBeside, replaceAudioPath } from "./missingFiles";
import MissingFiles from "./components/MissingFiles";
import { createSplitResizeController } from "./splitResizeGesture";
import {
  dropPointInPage, isMidiPath, nativeFileDropTarget, planNativeFileDrop, staggerCanvasDestination, type CanvasPointResolver, type NativeFileDropTarget,
} from "./nativeFileDrop";
import { loadCanvasView, saveCanvasView } from "./canvasView";
import { recoverySession } from "./recovery";
import { createDebouncer, sameSongRender } from "./liveEdit";
import { copyClips, hasClips, pasteClips } from "./clipboard";
import { DEFAULT_SNAP_BARS, MIN_CLIP_BARS, snapToGrid } from "./snap";
import { addUserEffectChain, effectDef, loadUserEffectChains, removeUserEffectChain } from "./effects";
import type { UserEffectChain } from "./effects";
import { DEFAULT_INSTRUMENTS, INSTRUMENT_PRESETS, loadFavorites, loadUserPresets, removeUserPreset, saveSoundAsPreset, toggleFavorite, userPresetList } from "./presets";
import { addUserPattern, loadUserPatterns, patternNameTaken, removeUserPattern, renameUserPattern } from "./patterns";
import { loadPlugins } from "./plugins";
import type { UserPattern } from "./patterns";
import type { InstrumentPreset } from "./presets";
import { deleteTime, duplicateTime, insertSilence, timeRangeLabels } from "./timeEdit";
import { PITCH_CLASS_NAMES, scaleByName, scaleIsActive, snapPitchToScale } from "./scales";
import { single } from "./lists";
import { applyTrackEffects, notesDiffer, propagatePatternNotes, replaceTrackEffectChain, updateClipInSession } from "./sessionEdit";
import { contextForClipSelection } from "./selectionContext";
import { assignPlacementSound } from "./placementSound";
import {
  bounceToWav,
  exportMidi,
  exportStems,
  demoProject,
  getRecents,
  newProject,
  startupRequest,
  openProject,
  openProjectAt,
  pickSampleFile,
  pushRecent,
  projectDir,
  readAudioDuration,
  readAudioPeaks,
  saveProjectAs,
  saveProjectTo,
  startRecording,
  checkpointRecording,
  cancelRecording,
  stopRecording,
  recoverRecordingCheckpoints,
  deleteRecordingCheckpoints,
  listInputDevices,
  startInputMeter,
  stopInputMeter,
  setInputMonitoring,
  getInputLevel,
  listMidiInputs,
  startMidiInput,
  stopMidiInput,
  type InputDevice,
} from "./project";
import { attachRecoveredRecording, recordedClip } from "./recordingClip";
import { createRecordingJournal } from "./recordingJournal";
import { createTrackPreview } from "./preview";
import { createPhraseAuditionScheduler } from "./phraseAudition";
import {
  type EffectAudition,
  prepareEffectAudition,
  preparePresetAudition,
  prepareSharedPresetAudition,
  prepareStandalonePresetAudition,
  sharedPresetContext,
} from "./presetAudition";
import {
  createLaceSourceDocument,
  emitLaceSource,
  evaluateLaceSource,
} from "./laceSource";
import {
  activeMidiPort,
  pitchBendSemitones,
  recordedMidiClip,
  SUSTAIN_DOWN_THRESHOLD,
  type MidiEvent,
  type TimedMidiEvent,
} from "./midiInput";
import {
  countInSeconds,
  countInLabel,
  scheduleCountInClicks,
  type CountInBars,
} from "./countIn";
import {
  decayLevel,
  meterActive,
  backendMeterActive,
  monitoringEffective,
  activeInputDevice,
} from "./inputMeter";
import {
  parseSampleEdit,
  nudgeSampleGain,
  resetSampleGain,
  setSampleFade,
  toggleSampleNormalize,
  toggleSampleReverse,
  nudgeSampleTranspose,
  setSampleStretch,
  samplePath,
  formatFollowArgs,
  setSampleFollow,
  type FollowEdit,
} from "./warp";
import { analyzeBeats, clipLengthBars, followForDrop, followLengthBeats, scaleFollowTempo, type BeatAnalysis } from "./clipTempo";
import { SLICE_SENSITIVITIES, clipAudioPlace, gridCuts, hitCuts, modeForHits, sliceAudioClip, slicesToKit } from "./slicing";
import { audioClipMaxBars, audioClipMinStartBars, trimAudioLeft, trimAudioRight } from "./audioTrim";
import { clipLaneMoves, clipMoveCommits, clipMoveMagnets, laneAtY, nudgeLaneMoves, readLaneBoxes, resizeNoteClipsRight, type LaneMove } from "./clipDrag";
import { cropClipNotesToSpan, fitClipLengthToNotes, trimClipLeadingSilence } from "./clipNoteEdits";
import {
  addEmptyClip,
  appendAudioTrack,
  appendDrumTrack,
  appendInstrumentTrack,
  appendSoundTrack,
  clipAddBlockedReason,
  NEW_PHRASE_BARS,
  nextId,
  startInstrumentSketch,
} from "./sessionCreate";

import Header from "./components/Header";
import TransportBar from "./components/TransportBar";
import SelectionBar from "./components/SelectionBar";
import Arrangement, { TRACK_HEADER_WIDTH } from "./components/Arrangement";
import PhraseCanvas, { type CanvasOpenSongOptions, type CanvasView } from "./components/PhraseCanvas";

import { createPhrasePlayback } from "./phrasePlayback";
import { createSoundAudition } from "./soundAudition";
import { resolveSoundAuditionContext } from "./soundAuditionContext";
import UiIcon from "./components/UiIcon";
import { reconcilePhraseEdits } from "./phraseReconcile";
import { clipEditorTarget, clipIdForEditor, phraseEditorClip, phraseEditorTarget,
  phraseIdForEditor, type EditorTarget } from "./editorTarget";
import { normalizePhraseWorkspace, getPhraseInstrument, createOrReuseInstrument, addSoundToWorkspace,
  createPhrase, updatePhraseContent, assignPhraseInstrument, createPrivateInstrumentVariation,
  createPhraseVariation, makeClipVariation, placePhrase, updateInstrumentDefinition, refusesNoteEdit } from "./phraseWorkspace";
import SessionDetails from "./components/SessionDetails";
import PianoRoll from "./components/PianoRoll";
import VocalEditor from "./components/VocalEditor";
import WarpEditor from "./components/WarpEditor";
import SoundPicker, { type PickedSound, type SoundPickerProps } from "./components/SoundPicker";
import MotionPanel from "./components/MotionPanel";
import CommandPalette, { type Command } from "./components/CommandPalette";
import { transformTrackNotes } from "./noteMotion";
import MacroPanel from "./components/MacroPanel";
import {
  applyMacro,
  bindMacroCc,
  ccToPosition,
  MacroCcBatch,
  macroBoundToCc,
  RESERVED_CC,
  macroCurveKey,
  unbindMacroCc,
  withMacroCurve,
} from "./macros";
import ShortcutsOverlay from "./components/ShortcutsOverlay";
import AutomationOverlay from "./components/AutomationOverlay";
import ProjectInfoOverlay from "./components/ProjectInfoOverlay";
import ExportDialog from "./components/ExportDialog";
import SectionsPanel from "./components/SectionsPanel";
import BusesPanel from "./components/BusesPanel";
import GraphSynthPanel from "./components/GraphSynthPanel";
import PreservedPanel from "./components/PreservedPanel";
import ClipFinder from "./components/ClipFinder";
import PatternManager from "./components/PatternManager";
import Mixer from "./components/Mixer";
import PatchCanvas from "./components/PatchCanvas";
import MixCheckPanel from "./components/MixCheckPanel";
import RightDock, { type DockTab } from "./components/RightDock";
import { createWindowWidth, rightDockLayout } from "./windowLayout";
import { linkedNotice, pasteEffects } from "./effectCopy";
import { addEffectCommands, chainCommands, chainDestination } from "./chainCommands";
import { listenForSliderKeyRuns } from "./sliderKeyRuns";
import { listenForUnclaimedContextMenu } from "./nativeContextMenu";
import { SendBusActions, sendToNewBus, type SendBusActionsValue, type SendBusKind } from "./sendBus";
import TrackPanel from "./components/TrackPanel";
import type { PanelFocus, PanelPart, PanelSubject } from "./trackPanel";
import ContextMenuHost from "./components/ContextMenuHost";
import ChoiceDialogHost from "./components/ChoiceDialogHost";
import BrowserSidebar from "./components/BrowserSidebar";
import { trackSounds } from "./patchGraph";
import { makeTrackSoundPrivate } from "./patchEdits";
import { appendSoundExpressionEffect, appendSoundExpressionEffects, readSoundExpressionEffects, replaceSoundExpressionSource, writeSoundExpressionEffects } from "./soundExpressionEffects";
import { createSoundTry } from "./soundTry";
import ToastHost from "./components/ToastHost";
import SourceWorkspace from "./components/SourceWorkspace";
import { CLIP_COLORS } from "./components/PianoRoll";
import { placeForNewPhrase } from "./soundTrack";
import { dropTracks, moveTracksToGroup, type TrackDrop } from "./trackGroups";
import { menuButtons, menuItem, menuSeparator, menuSubmenu, menuSwatches, openContextMenu } from "./contextMenu";
import { showToast } from "./toasts";
import { createAudioSettings } from "./audioSettings";
import AudioSettingsDialog from "./components/AudioSettingsDialog";
import { focusOpeningDialogs, modalDialogOpen } from "./modalDialogs";
import { listenForEscapeDuringDrags } from "./escapeCancelsDrag";
import { loopAfterMeterChange } from "./loopBars";
import { phrasePreviewSession } from "./phrasePreview";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { connectMenuBar, windowTitle } from "./menuBar";
import { isTextEntry, keyBelongsToField } from "./keyTarget";
import { choiceDialog, choose, confirmAction, enterNumber, enterText } from "./choiceDialog";
import {
  createRecoveryStore,
  createRecoveryWriter,
  recoveryDraft,
  type RecoverableRecordingDraft,
  type RecoverableSourceDraft,
  type RecoveryDraft,
} from "./recovery";
import RecoveryPrompt from "./components/RecoveryPrompt";
import { asHandler } from "./asHandler";
import { omit } from "./omit";

const DEFAULT_PIXELS_PER_BEAT = 64;
const MIN_PIXELS_PER_BEAT = 16;
const MAX_PIXELS_PER_BEAT = 256;
const ZOOM_FACTOR = 1.4;
/** How long after an editor opens a click still belongs to the gesture that
 *  opened it, in milliseconds. */
const OPENING_DOUBLE_CLICK_MS = 500;
/** How far the rest of a double-click may land from its first click, in CSS
 *  pixels: about what operating systems allow between the two clicks. */
const OPENING_CLICK_SLOP_PX = 6;
const TRACK_COLORS = [
  "var(--color-track-1)",
  "var(--color-track-2)",
  "var(--color-track-3)",
  "var(--color-track-4)",
  "var(--color-track-5)",
  "var(--color-track-6)",
] as const;

/** The sound a new instrument track takes, given how many tracks the song has. */
function defaultInstrument(trackCount: number): string {
  const sound = DEFAULT_INSTRUMENTS[trackCount % DEFAULT_INSTRUMENTS.length];
  if (sound === undefined) throw new Error("presets.json lists no newTrackInstruments");
  return sound;
}

// `updateClipInSession`, `notesDiffer`, `propagatePatternNotes` and
// `applyTrackEffects` live in ./sessionEdit — they are pure, run once per
// pointermove frame, and are unit-tested there for the reference-identity
// property the arrangement's `<For>` reconciliation depends on.

function findClipAndTrackIndex(
  session: Session,
  clipId: number,
): { trackIdx: number; track: Track; clip: Clip } | null {
  for (const [ti, track] of session.tracks.entries()) {
    const c = track.clips.find((c) => c.id === clipId);
    if (c) return { trackIdx: ti, track, clip: c };
  }
  return null;
}

/** The tracks of `session` that play the sound `instrumentId` in a phrase. */
function tracksPlayingSound(session: Session, instrumentId: number | undefined): { id: number; name: string }[] {
  if (instrumentId == null) return [];
  const phrases = new Set((session.patterns ?? []).filter((p) => p.instrument_id === instrumentId).map((p) => p.id));
  return session.tracks
    .filter((t) => !t.is_group && t.clips.some((c) => c.pattern_id != null && phrases.has(c.pattern_id)))
    .map((t) => ({ id: t.id, name: t.name }));
}

export default function App() {
  const workspace = createProjectWorkspace();
  const history = workspace.history;
  // A run of arrow-key presses on one slider undoes as one step.
  onMount(() => onCleanup(listenForSliderKeyRuns(window, history)));
  // A right-click no component claimed never opens the webview's "Reload" menu.
  onMount(() => onCleanup(listenForUnclaimedContextMenu(window)));
  /** The vocal editor counts seconds from the start of its clip, and the
   *  transport counts beats. A clip in the song follows the song's tempo map
   *  from its start beat. A phrase heard by itself plays at the song's
   *  starting tempo from beat 0. */
  const editorTempoMap = (inSong: boolean) =>
    tempoMapOf(inSong ? songTiming() : { bpm: bpm(), time_signature: [4, 4] });
  const editorBeatsToSeconds = (beat: number, startBeat: number, inSong: boolean) => {
    const map = editorTempoMap(inSong);
    return map.secondsAt(beat) - map.secondsAt(startBeat);
  };
  const editorSecondsToBeats = (seconds: number, startBeat: number, inSong: boolean) => {
    const map = editorTempoMap(inSong);
    return map.beatAt(map.secondsAt(startBeat) + seconds);
  };
  /** Waveform peaks of the audio files shown on canvas cards, by path. Each
   *  file is read once. */
  const [cardPeaks, setCardPeaks] = createSignal<Record<string, readonly number[]>>({});
  const requestedCardPeaks = new Set<string>();
  function cardAudioPeaks(audio: string): readonly number[] | undefined {
    const path = samplePath(audio);
    if (!path) return undefined;
    if (!requestedCardPeaks.has(path)) {
      requestedCardPeaks.add(path);
      void readAudioPeaks(path, 64).then((peaks) => { if (peaks) setCardPeaks((current) => ({ ...current, [path]: peaks.left })); });
    }
    return cardPeaks()[path];
  }
  /** The last press, click or double-click anywhere, and where it was. */
  let lastPress: { x: number; y: number; at: number } | null = null;
  const notePress = (event: MouseEvent) => { lastPress = { x: event.clientX, y: event.clientY, at: performance.now() }; };
  for (const type of ["pointerdown", "mousedown", "click", "dblclick"] as const) window.addEventListener(type, notePress, true);
  onCleanup(() => { for (const type of ["pointerdown", "mousedown", "click", "dblclick"] as const) window.removeEventListener(type, notePress, true); });
  /** The click that opened the last editor, while the rest of its double-click
   *  may still arrive. Null when the editor opened some other way. */
  let openingPress: { x: number; y: number; at: number } | null = null;
  /** Call as an editor opens. An editor opened by a click (a canvas card
   *  opens on its first click) guards against the rest of that double-click. */
  function noteEditorOpened() {
    const press = lastPress;
    openingPress = press && performance.now() - press.at <= OPENING_DOUBLE_CLICK_MS ? press : null;
  }
  /** The second click and the double-click of the gesture that opened an
   *  editor arrive over the new editor, where a click on the piano roll grid
   *  adds a note. Only those are stopped: a press at the opening click's spot
   *  within a double-click's time. Any other press reaches the editor at once,
   *  so the first deliberate click on a fresh grid draws. */
  function swallowOpeningClicks(element: HTMLElement) {
    const swallow = (event: Event) => {
      const press = openingPress;
      if (!press || performance.now() - press.at > OPENING_DOUBLE_CLICK_MS) return;
      if (event instanceof MouseEvent && Math.hypot(event.clientX - press.x, event.clientY - press.y) > OPENING_CLICK_SLOP_PX) return;
      event.stopPropagation();
      event.preventDefault();
    };
    for (const type of ["pointerdown", "pointerup", "mousedown", "mouseup", "click", "dblclick"]) element.addEventListener(type, swallow, true);
  }
  // Normalize for display without making a freshly opened project dirty.
  const session = createMemo(() => {
    const current = history.session();
    return current ? normalizePhraseWorkspace(current) : null;
  });
  const setSession: typeof history.setSession = (next) => history.setSession((current) => {
    const normalized = current ? normalizePhraseWorkspace(current) : null;
    const updated = typeof next === "function" ? next(normalized) : next;
    if (!normalized || !updated) return updated;
    return followSoundNames(normalized, reconcilePhraseEdits(normalized, updated, selectedPhraseId()));
  });
  /** Explicit phrase commands already maintain canonical/cache invariants and
   * must not pass through the legacy diff-inference compatibility boundary. */
  const setCanonicalSession: typeof history.setSession = (next) => history.setSession((current) => {
    const normalized = current ? normalizePhraseWorkspace(current) : null;
    const updated = typeof next === "function" ? next(normalized) : next;
    return normalized && updated ? followSoundNames(normalized, updated) : updated;
  });
  const [showArrangement, setShowArrangement] = createSignal(false);
  const [arrangementPresentation, setArrangementPresentation] = createSignal<ArrangementPresentation>("focused");
  const [arrangementSplitHeight, setArrangementSplitHeight] = createSignal(360);
  const [canvasView, setCanvasView] = createSignal<CanvasView>({ x: 0, y: 0, zoom: 1 });
  const [canvasViewResetKey, setCanvasViewResetKey] = createSignal(0);
  const [boundInitialCanvasView, setBoundInitialCanvasView] = createSignal(false);
  // A project opened with no saved canvas view has never been looked at here.
  // Its canvas frames all of its content and its arrangement fits the song.
  const [fitInitialCanvasView, setFitInitialCanvasView] = createSignal(false);
  let pendingArrangementFit = false;
  // Pause view persistence while replacing a project, so updates from the old
  // canvas cannot overwrite the view associated with the newly opened path.
  let canvasStoragePath: string | null = null;
  function restoreCanvasView(path: string | null) {
    canvasStoragePath = path;
    const saved = path ? loadCanvasView(path) : null;
    setCanvasView(saved ?? { x: 0, y: 0, zoom: 1 });
    setBoundInitialCanvasView(saved != null);
    setFitInitialCanvasView(saved == null);
    pendingArrangementFit = saved == null;
    queueMicrotask(applyPendingArrangementFit);
    setCanvasViewResetKey((key) => key + 1);
  }
  function updateCanvasView(view: CanvasView) {
    setCanvasView(view);
    if (canvasStoragePath) saveCanvasView(canvasStoragePath, view);
  }
  type SoundTarget = { kind: "shared"; instrumentId: number; phraseId?: number; songId?: number; trackId?: number }
    | { kind: "lane"; songId: number; trackId: number };
  const [soundTarget, setSoundTarget] = createSignal<SoundTarget | null>(null);
  const clearPanelSound = () => { stopSoundListening(); setSoundTarget(null); };
  // The right dock holds the Track panel and the Mix check, one at a time.
  const [dockOpen, setDockOpen] = createSignal(false);
  const [dockTab, setDockTab] = createSignal<DockTab>("track");
  /** Whose sound, effects and output the Track panel shows. */
  const [panelSubject, setPanelSubject] = createSignal<PanelSubject | null>(null);
  /** The part the Track panel scrolls to. Each request counts up `seq`, so
   *  a second request for the same part scrolls to it again. */
  const [panelFocus, setPanelFocus] = createSignal<PanelFocus>({ part: "sound", seq: 0 });
  function showPanel(subject: PanelSubject, part: PanelPart, row?: Pick<PanelFocus, "effectRow" | "control">) {
    setPanelSubject(subject);
    setPanelFocus((focus) => ({ part, seq: focus.seq + 1, ...row }));
    setDockTab("track"); setDockOpen(true);
  }
  function closeDock() { setDockOpen(false); clearPanelSound(); }
  /** Open the Track panel on a sound. The sound of a track in this song
   *  shows with the track's effects and output. */
  function openPanelOnSound(target: SoundTarget, part: PanelPart = "sound") {
    stopSoundListening(); setSoundTarget(target);
    setAddingSharedSound(false); setSoundAssignmentPhraseIds([]);
    const onTrack = target.trackId != null && target.songId === workspace.activeSongId();
    showPanel(onTrack ? { kind: "track", trackId: target.trackId! } : { kind: "sound" }, part);
  }
  /** The sound the Track panel edits for `trackId`: the one the panel shows
   *  now when it belongs to the track, else the one sound the track plays.
   *  Null when the track plays several sounds or an audio file. */
  function trackSoundTarget(trackId: number): SoundTarget | null {
    const current = session(), songId = workspace.activeSongId();
    const track = current?.tracks.find((t) => t.id === trackId);
    if (!current || !track || songId == null) return null;
    const shown = soundTarget();
    if (shown && shown.trackId === trackId && shown.songId === songId) return shown;
    const sounds = trackSounds(current, track);
    const only = single(sounds);
    if (!only || only.expression == null) return null;
    if (only.instrumentId == null) return { kind: "lane", songId, trackId };
    const phraseIds = [...new Set(track.clips.flatMap((clip) => (clip.pattern_id == null ? [] : [clip.pattern_id])))];
    return { kind: "shared", instrumentId: only.instrumentId, phraseId: phraseIds.length === 1 ? phraseIds[0] : undefined, songId, trackId };
  }
  /** Open the Track panel on a track, scrolled to `part`. */
  function openTrackPanel(trackId: number, part: PanelPart, row?: Pick<PanelFocus, "effectRow" | "control">) {
    const target = trackSoundTarget(trackId);
    if (target !== soundTarget()) { stopSoundListening(); setSoundTarget(target); }
    showPanel({ kind: "track", trackId }, part, row);
  }
  // The Track panel lets go of a track or a bus that is gone, and of a sound
  // that is no longer open.
  createEffect(() => {
    const subject = panelSubject(), current = session();
    if (!subject || !current) return;
    const gone = subject.kind === "track" ? !current.tracks.some((t) => t.id === subject.trackId)
      : subject.kind === "bus" ? !current.buses?.some((b) => b.id === subject.busId)
      : subject.kind === "sound" ? !soundTarget() : false;
    if (!gone) return;
    // An undo can take away the track the panel shows, such as a group. The
    // panel then shows the selected track, or the track of the selected
    // phrase, when there is one.
    const selectedTrack = [...selectedTrackIds()].map((id) => current.tracks.find((t) => t.id === id)).find((t) => t && !t.is_group)
      ?? current.tracks.find((t) => t.clips.some((c) => selectedClipIds().has(c.id)));
    setPanelSubject(subject.kind !== "sound" && selectedTrack ? { kind: "track", trackId: selectedTrack.id } : null);
  });
  /** While the Track panel shows, it follows the selected track. */
  function followTrackSelection(trackId: number) {
    if (!dockOpen() || dockTab() !== "track") return;
    const subject = panelSubject();
    if (subject?.kind === "track" && subject.trackId === trackId) return;
    const target = trackSoundTarget(trackId);
    if (target !== soundTarget()) { stopSoundListening(); setSoundTarget(target); }
    setPanelSubject({ kind: "track", trackId });
  }
  const [addingSharedSound, setAddingSharedSound] = createSignal(false);
  /** True while the sound picker for a new track is open. */
  const [addingTrackSound, setAddingTrackSound] = createSignal(false);
  const [selectedPhraseId, setSelectedPhraseId] = createSignal<number | null>(null);
  /** Select a phrase on the canvas. While the Track panel shows, it follows
   *  the selection to the phrase's sound, the same as it follows a selected
   *  track. The panel, the sound list and the phrase then agree. */
  function selectCanvasPhrase(phraseId: number | null) {
    setSelectedPhraseId(phraseId);
    // The last phrase clicked is what Space plays. While something plays,
    // that stays the target, so the switch keeps saying what is heard.
    if (phraseId != null && playback.playState() === "stopped") playback.chooseTarget({ kind: "phrase", id: phraseId });
    if (phraseId == null || !dockOpen() || dockTab() !== "track") return;
    const instrumentId = session()?.patterns?.find((phrase) => phrase.id === phraseId)?.instrument_id;
    if (instrumentId == null) return;
    const shown = soundTarget();
    if (shown?.kind === "shared" && shown.instrumentId === instrumentId) return;
    stopSoundListening();
    setSoundTarget({ kind: "shared", instrumentId, phraseId });
    setPanelSubject({ kind: "sound" });
  }
  createEffect(() => {
    const id = selectedPhraseId();
    if (id != null && !session()?.patterns?.some((phrase) => phrase.id === id)) setSelectedPhraseId(null);
  });
  let phraseWorkspaceEl: HTMLDivElement | undefined;
  let resolveCanvasPoint: CanvasPointResolver | null = null;
  const splitResize = createSplitResizeController({
    getHeight: arrangementSplitHeight,
    setHeight: setArrangementSplitHeight,
    getBounds: () => ({ min: 180, max: (phraseWorkspaceEl?.clientHeight ?? window.innerHeight) - 180 }),
  });
  onCleanup(splitResize.dispose);
  let dropInstrumentOnCanvas: ((expression: string, x: number, y: number, name?: string) => boolean) | null = null;
  let canvasCreationPosition: (() => { x: number; y: number }) | null = null;
  let phraseEditorEl: HTMLDivElement | undefined;
  let phraseOrigin: { left: number; top: number; width: number; height: number } | undefined;
  let phraseEntryZoom = 96;
  let phraseExitProgress = 1;
  let songExitProgress = 1;
  let phraseTransition: Animation | undefined;
  let phraseClosing = false;
  let songWorkspaceEl: HTMLDivElement | undefined;
  let songOrigin: CanvasOpenSongOptions["origin"];
  let songTransition: Animation | undefined;
  let songClosing = false;
  let clipDragCopy = false;
  const [projectPath, setProjectPath] = createSignal<string | null>(null);
  const recoveryStore = createRecoveryStore();
  let recoveryWarningShown = false;
  const recoveryWriter = createRecoveryWriter(
    recoveryStore,
    750,
    (error) => {
      console.error("recovery snapshot failed", error);
      if (recoveryWarningShown) return;
      recoveryWarningShown = true;
      showToast(
        `Crash recovery is unavailable: ${String(error)}`,
        "error",
        6000,
      );
    },
  );
  const [pendingRecovery, setPendingRecovery] =
    createSignal<RecoveryDraft | null>(null);
  const [recoveryBusy, setRecoveryBusy] = createSignal(false);
  const [recoveryTrackingReady, setRecoveryTrackingReady] =
    createSignal(false);
  const [sourceDraftState, setSourceDraftState] =
    createSignal<RecoverableSourceDraft | null>(null);
  const [recordingRecovery, setRecordingRecovery] =
    createSignal<RecoverableRecordingDraft | null>(null);
  const hasUnsavedWork = () =>
    history.isDirty() || sourceDraftState() != null || recordingRecovery() != null;
  const [showSource, setShowSource] = createSignal(false);
  const {
    source: emitted,
    setSource: setEmitted,
    loading: sourceLoading,
    error: sourceLoadError,
  // eslint-disable-next-line solid/reactivity -- createLaceSourceDocument reads the accessor inside its own effect
  } = createLaceSourceDocument(session, showSource);
  const [selectedClipIds, setSelectedClipIds] = createSignal<ReadonlySet<number>>(new Set<number>());
  const [selectedTrackIds, setSelectedTrackIds] = createSignal<ReadonlySet<number>>(new Set<number>());
  /** Anchor for shift-range track selection (the last plain-clicked track). */
  let trackSelectAnchor: number | null = null;
  /** Browser-sidebar destination. `null` means no target: the browser disables
   * mutating choices until selection or Add establishes one explicitly. */
  const [browserTargetTrackId, setBrowserTargetTrackId] = createSignal<number | null>(null);
  const [editorTarget, setEditorTarget] = createSignal<EditorTarget | null>(null);
  // Arrangement clip move-drag. `clipDragOrigins` holds each dragged clip's
  // start_bars at drag start; `clipDragDelta` is the live (bars) offset the
  // selected clips render with — both null when no drag is active.
  let clipDragOrigins: Map<number, number> | null = null;
  // Magnetic-snap targets (bars), captured at drag start: every non-dragged
  // clip's start & end, bar 0, the playhead, and each marker. Plus the anchor
  // clip's length so its trailing edge can snap too.
  let clipDragMagnets: number[] = [];
  let clipDragAnchorLen = 0;
  const [clipDragDelta, setClipDragDelta] = createSignal<number | null>(null);
  // Where each track holding a dragged clip lands, resolved from the pointer
  // against the drawn lanes. Null until the pointer moves.
  const [clipDragLaneMoves, setClipDragLaneMoves] = createSignal<Map<number, LaneMove> | null>(null);
  let clipDragAnchorTrackId = 0;
  let clipDragSourceTracks = new Set<number>();

  const selectClips = (ids: Iterable<number>) => setSelectedClipIds(new Set<number>(ids));
  const clearClipSelection = () => setSelectedClipIds(new Set<number>());
  const clearTrackSelection = () => {
    trackSelectAnchor = null;
    setSelectedTrackIds(new Set<number>());
    setBrowserTargetTrackId(null);
  };

  // A clip always carries its parent-track context. Keep Arrangement, Mixer,
  // and Browser aligned even after cross-track moves or programmatic clip
  // operations. Cross-track clip selections intentionally disable Browser
  // mutation because there is no single safe destination.
  createEffect(() => {
    const clipIds = selectedClipIds();
    const currentSession = session();
    if (clipIds.size === 0 || !currentSession) return;
    const context = contextForClipSelection(currentSession, clipIds);
    if (context.trackIds.length === 0) return;

    const currentTracks = untrack(selectedTrackIds);
    if (
      currentTracks.size !== context.trackIds.length ||
      context.trackIds.some((trackId) => !currentTracks.has(trackId))
    ) {
      setSelectedTrackIds(new Set(context.trackIds));
    }
    trackSelectAnchor =
      context.trackIds[context.trackIds.length - 1] ?? null;
    setBrowserTargetTrackId(context.browserTargetTrackId);
  });
  /** The one selected clip — or `null` when zero / many are selected. Used by
   *  ops that need an unambiguous target (split, the piano roll, …). */
  const soleSelectedClipId = (): number | null => {
    const s = selectedClipIds();
    return single([...s]) ?? null;
  };
  const allClipIds = (): number[] => {
    const s = session();
    return s ? s.tracks.flatMap((t) => t.clips.map((c) => c.id)) : [];
  };
  const [bounceStatus, setBounceStatus] = createSignal<string | null>(null);
  const status = createStatusLabel(setBounceStatus);
  const [soundAssignmentPhraseIds, setSoundAssignmentPhraseIds] = createSignal<number[]>([]);
  const [usagePhraseId, setUsagePhraseId] = createSignal<number | null>(null);
  const [revealedPlacementTrackId, setRevealedPlacementTrackId] = createSignal<number | null>(null);
  const [motionTarget, setMotionTarget] = createSignal<{ trackId: number; clipIds: Set<number>; selected: boolean } | null>(null);

  function openMotion(trackId: number, clipId?: number) {
    const track = session()?.tracks.find((t) => t.id === trackId);
    if (!track) return;
    const selected = clipId != null ? track.clips.filter((c) => c.id === clipId)
      : track.clips.filter((c) => selectedClipIds().has(c.id));
    setMotionTarget({ trackId, clipIds: new Set((selected.length ? selected : track.clips).map((c) => c.id)), selected: selected.length > 0 });
  }
  /** Track whose macro-knob panel is open (sprint 571), or null. */
  const [macroPanelTrackId, setMacroPanelTrackId] = createSignal<number | null>(null);
  /** MIDI CC learn (sprint 579): the macro index currently listening for the
   *  next incoming CC (on `macroPanelTrackId`'s track), or null. The next CC
   *  (controller ≠ 64) binds to it. */
  const [macroLearnIndex, setMacroLearnIndex] = createSignal<number | null>(null);

  // --- Microphone recording (sprint 567) ---------------------------------
  // `armedTrackId` is the track a fresh recording lands on; `recording` is
  // true while a capture is in flight; `recordElapsedMs` drives the red
  // transport indicator's timer. The capture runs in the Tauri backend; here
  // we only track the arm target, the wall-clock elapsed time, and (on stop)
  // turn the returned WAV into an audio clip.
  const [armedTrackId, setArmedTrackId] = createSignal<number | null>(null);
  const [recording, setRecording] = createSignal(false);
  const [recordElapsedMs, setRecordElapsedMs] = createSignal(0);
  let recordStartMs = 0;
  let recordTimer: ReturnType<typeof setInterval> | undefined;
  const recordingJournal = createRecordingJournal({
    checkpoint: checkpointRecording,
    persist: async (draft) => {
      setRecordingRecovery(draft);
      const current = session();
      if (!current || pendingRecovery() != null) return;
      recoveryWriter.schedule(
        recoveryDraft(
          projectSnapshot(),
          projectPath(),
          sourceDraftState(),
          Date.now(),
          { ...draft, target_song_id: workspace.activeSongId()! },
          workspace.activeSongId()!,
        ),
      );
      await recoveryWriter.flush();
    },
    reportError: (error) => {
      console.error("recording checkpoint failed", error);
      showToast(
        "Recording continues, but crash protection for this take could not update. Stop soon to preserve it.",
        "error",
        7000,
      );
    },
  });

  onCleanup(() => {
    if (recordTimer !== undefined) clearInterval(recordTimer);
    recordingJournal.dispose();
  });

  // --- Count-in (sprint 569) ---------------------------------------------
  // Before capture begins, play `countInBars` bars of metronome so the singer
  // has a tempo reference (forced clicks even when "Metro" is off — that's the
  // point). The input stream opens at the *start* of the count-in; the backend
  // trims the count-in duration off the front so the take is sample-accurate at
  // the target beat. `countingIn` gates the transport indicator's countdown.
  const [countInBars, setCountInBars] = createSignal<CountInBars>(1);
  const [countingIn, setCountingIn] = createSignal(false);
  const [countInText, setCountInText] = createSignal("");
  let countInCtx: AudioContext | undefined;
  let countInLabelTimer: ReturnType<typeof setInterval> | undefined;
  let countInDoneTimer: ReturnType<typeof setTimeout> | undefined;
  function teardownCountIn() {
    if (countInLabelTimer !== undefined) {
      clearInterval(countInLabelTimer);
      countInLabelTimer = undefined;
    }
    if (countInDoneTimer !== undefined) {
      clearTimeout(countInDoneTimer);
      countInDoneTimer = undefined;
    }
    if (countInCtx) {
      void countInCtx.close().catch(() => {});
      countInCtx = undefined;
    }
    setCountingIn(false);
    setCountInText("");
  }
  onCleanup(teardownCountIn);

  // --- Input device + live level meter (sprint 572) ----------------------
  // A singer should be able to pick their mic and see it register *before*
  // committing to a take. `inputDeviceName` is the chosen input (persisted in
  // the workspace blob); `inputDevices` is the enumerated list for the picker;
  // `inputLevel` is the smoothed peak driving the transport meter. The backend
  // runs a lightweight monitor stream while armed, and the capture stream feeds
  // the same level during a take (so the device is never opened twice).
  const [inputDeviceName, setInputDeviceName] = createSignal<string | null>(null);
  const [inputDevices, setInputDevices] = createSignal<InputDevice[]>([]);
  const [inputLevel, setInputLevel] = createSignal(0);
  // Input monitoring (passthrough): when on, the armed track's input is mixed
  // into the output so a singer hears themselves. Default OFF (feedback risk on
  // laptop speakers); persisted in the workspace blob (sprint 575).
  const [monitorEnabled, setMonitorEnabled] = createSignal(false);

  // Push the monitor toggle down to the backend passthrough gate. Runs on every
  // change (and once on mount); the flag is harmless without a live input
  // stream — the ring just stays empty — so we don't gate it on armed/recording.
  createEffect(() => {
    void setInputMonitoring(monitorEnabled());
  });
  onCleanup(() => void setInputMonitoring(false));

  /** Refresh the device list (called on mount and each time the Rec menu opens
   *  so a just-plugged-in interface shows up). */
  async function refreshInputDevices() {
    setInputDevices(await listInputDevices());
  }
  void refreshInputDevices();

  // Backend monitor stream: on while armed and not recording. During a take the
  // capture stream feeds the level instead, so we must NOT also open the monitor
  // (double-opening an input device is exclusive on some drivers).
  createEffect(() => {
    const run = backendMeterActive(armedTrackId() != null, recording());
    const device = inputDeviceName();
    if (run) void startInputMeter(device);
    else void stopInputMeter();
  });
  onCleanup(() => void stopInputMeter());

  // Poll the shared input peak while armed or recording, applying a peak-hold
  // decay so the meter is smooth between polls. Idle → level snaps to 0.
  const METER_POLL_MS = 33; // ~30 Hz, matching the mixer meters' rate
  const METER_DECAY = 0.82; // per-poll fall-off for the peak hold
  let inputMeterTimer: ReturnType<typeof setInterval> | undefined;
  createEffect(() => {
    const active = meterActive(armedTrackId() != null, recording());
    if (inputMeterTimer !== undefined) {
      clearInterval(inputMeterTimer);
      inputMeterTimer = undefined;
    }
    if (!active) {
      setInputLevel(0);
      return;
    }
    inputMeterTimer = setInterval(() => {
      void getInputLevel().then((lvl) =>
        setInputLevel((prev) => decayLevel(prev, lvl, METER_DECAY)),
      );
    }, METER_POLL_MS);
  });
  onCleanup(() => {
    if (inputMeterTimer !== undefined) clearInterval(inputMeterTimer);
  });

  // --- Live MIDI keyboard input (sprint 573) -----------------------------
  // Playing an attached MIDI controller sounds the **armed** track's
  // instrument (the same track a take lands on — mic *or* MIDI: whichever you
  // play produces its own clip). The backend forwards note-on/note-off over the
  // `midi://event` Tauri event; here we voice them through the same browser note
  // preview the piano roll uses (osc + filter + ADSR, velocity-sensitive,
  // polyphonic), sustained until note-off. While a take is rolling the events
  // are also captured, timestamped against the transport clock, into a MIDI clip
  // (quantize OFF — exact beats; the piano roll's quantize tooling can tidy up).
  const [midiInputs, setMidiInputs] = createSignal<string[]>([]);
  const [midiInputPort, setMidiInputPort] = createSignal<string | null>(null);
  const [midiActive, setMidiActive] = createSignal(false);
  // The App-owned native preview graph for live MIDI play (separate from the
  // piano roll's scrub client, so both can sound without stealing ownership).
  const midiPreview = createTrackPreview();
  // Browser sounds, effects, and patterns audition through their own native
  // graph so rapid comparison cannot steal held notes or mutate the Session.
  const browserPreview = isTauri() ? createTrackPreview() : null;
  const browserPhrase = browserPreview
    ? createPhraseAuditionScheduler((voices) =>
        browserPreview.setSounding(voices),
      )
    : null;
  let browserAuditionGeneration = 0;
  const phrasePlayback = createPhrasePlayback(isTauri() ? createTrackPreview() : null);
  let soundListenGeneration = 0;
  function soundAuditionContext() {
    const current = session(), target = soundTarget();
    return current && target ? resolveSoundAuditionContext(current, target, workspace.activeSongId()) : null;
  }
  const soundAudition = createSoundAudition(() => isTauri() ? createTrackPreview() : null, soundAuditionContext);
  function stopSoundListening() { soundListenGeneration++; soundAudition.stop(); }
  async function toggleSoundListening() {
    if (soundAudition.playing() || soundAudition.busy()) { stopSoundListening(); return; }
    if (!isTauri() || !soundAuditionContext() || recording() || countingIn()) return;
    const stopped = playback.stopAll();
    const generation = soundListenGeneration;
    const target = soundTarget();
    await stopped;
    if (generation !== soundListenGeneration || target !== soundTarget()) return;
    await soundAudition.start();
  }
  createEffect(() => {
    soundAuditionContext();
    untrack(() => soundAudition.refresh());
  });
  /** The idea that is being prepared or plays by itself. */
  const auditioningPhraseId = () => playback.playingPhraseId();
  const phrasePositionBeats = phrasePlayback.positionBeats;

  /** Stops the Track panel's and the browser's previews. The playback owner
   *  calls this before it starts or stops sound. */
  function stopPreviews() {
    stopSoundListening();
    browserAuditionGeneration += 1;
    browserPhrase?.stop();
    browserPreview?.stopAll();
  }
  /** How the sound picker plays sounds: the phrase that suits each kind of
   *  sound, and the picker's keyboard, through the browser's own voice. */
  const pickerPlayback: Pick<SoundPickerProps, "onAudition" | "onStopAudition" | "onPlayKeys"> = isTauri() ? {
    onAudition: (sound) => { void playBrowserAudition(prepareStandalonePresetAudition(sound.expression, sound.name, sound.category), 1); },
    onStopAudition: () => playback.stopAuditions(),
    onPlayKeys: (sound, pitches) => {
      if (!browserPreview) return;
      browserPhrase?.stop();
      const session = prepareStandalonePresetAudition(sound.expression, sound.name, sound.category).session;
      void browserPreview.setTrack(session, 1, "notes").then((ready) => { if (ready) browserPreview.setSounding(pitches); });
    },
  } : {};

  async function playBrowserAudition(
    audition: EffectAudition,
    trackId: number,
  ) {
    if (!browserPreview || !browserPhrase) return;
    playback.stopAuditions();
    const request = ++browserAuditionGeneration;
    browserPhrase.stop();
    browserPreview.stopAll();
    const ready = await browserPreview.setTrack(
      audition.session,
      trackId,
      audition.kind,
    );
    if (!ready || request !== browserAuditionGeneration) return;
    if (audition.kind === "notes") {
      browserPhrase.play(
        audition.notes,
        audition.session.bpm,
        audition.maxBeats,
        audition.fallbackPitch,
      );
    }
  }
  const fileBrowser = isTauri() ? tauriFileBrowser() : demoFileBrowser();

  /** The audio files of the open project that are gone from disk. */
  const [missingFiles, setMissingFiles] = createSignal<string[]>([]);
  async function checkMissingFiles() {
    const project = workspace.project();
    if (!project || !isTauri()) return;
    const paths = audioPathsOf(project);
    if (paths.length === 0) { setMissingFiles([]); return; }
    try {
      const missing = await invoke<string[]>("missing_audio_files", { paths });
      if (workspace.project() === project) setMissingFiles(missing);
    } catch (error) {
      console.error("couldn't look for missing audio files", error);
    }
  }
  /** Ask where the missing file at `from` went, and point every use of it
   *  there. The other missing files that are beside it there move too. */
  async function locateMissingFile(from: string) {
    const to = await pickSampleFile();
    if (!to) return;
    const beside = filesFoundBeside(to, missingFiles().filter((path) => path !== from));
    let found: { from: string; to: string }[] = [];
    if (beside.length > 0) {
      try {
        const stillMissing = new Set(await invoke<string[]>("missing_audio_files", { paths: beside.map((move) => move.to) }));
        found = beside.filter((move) => !stillMissing.has(move.to));
      } catch {
        found = [];
      }
    }
    workspace.editProject((project) => [{ from, to }, ...found].reduce((next, move) => replaceAudioPath(next, move.from, move.to), project));
    await checkMissingFiles();
  }
  /** Add the audio file at `path` at the playhead: as a clip on the browser's
   *  track when that is an audio track, else on a new track. Without a song
   *  open, it goes on the canvas. */
  function placeFileAtPlayhead(path: string) {
    const songId = workspace.activeSongId();
    const current = session();
    if (songId == null || !current) {
      void importFilesAt([path], { kind: "destination", destination: { kind: "canvas", position: canvasCreationPosition?.() ?? { x: 52, y: 48 }, bpm: current?.bpm ?? 120 } });
      return;
    }
    const offsetBars = Math.max(0, transport.positionBeats(songTiming()) / beatsPerBar());
    const track = current.tracks.find(({ id }) => id === browserTargetTrackId());
    const audioTrack = track != null && !track.is_group && !track.locked && track.clips.length > 0 && track.clips.every((clip) => clip.audio != null);
    void importFilesAt([path], { kind: "destination", destination: audioTrack
      ? { kind: "lane", songId, trackId: track.id, offsetBars }
      : { kind: "song", songId, offsetBars } });
  }
  function auditionPreset(trackId: number, instrument: string) {
    const current = untrack(session);
    if (!current) return;
    const audition = preparePresetAudition(current, trackId, instrument);
    if (!audition) return;
    void playBrowserAudition(audition, trackId);
  }
  function auditionEffects(trackId: number, effects: EffectSpec[]) {
    const current = untrack(session);
    if (!current) return;
    const audition = prepareEffectAudition(current, trackId, effects);
    if (!audition) return;
    void playBrowserAudition(audition, trackId);
  }
  function auditionPattern(trackId: number, pattern: UserPattern) {
    const current = untrack(session);
    if (!current) return;
    const beatsPerBar = Math.max(1, current.time_signature[0]);
    void playBrowserAudition(
      {
        kind: "notes",
        session: current,
        notes: pattern.notes,
        maxBeats: Math.min(
          8,
          Math.max(beatsPerBar, pattern.length_bars * beatsPerBar),
        ),
        fallbackPitch: pattern.notes[0]?.pitch ?? 60,
      },
      trackId,
    );
  }
  // The open piano roll registers its live-MIDI handler here (sprint 589); the
  // App forwards events to it only when no track is armed (armed recording wins).
  let rollMidiHandler: ((ev: MidiEvent) => void) | null = null;
  // Pitches with the *key physically down* → 0..1 velocity. Reconciled into the
  // preview on every event (polyphonic; note-off releases one pitch).
  const heldMidi = new Map<number, number>();
  // Sustain-pedal state (sprint 574). While the pedal is down, released keys
  // keep sounding: they move from `heldMidi` into `sustainedMidi` (pitch → 0..1
  // velocity) and only stop when the pedal lifts. `midiPedalDown` mirrors CC64.
  const sustainedMidi = new Map<number, number>();
  let midiPedalDown = false;
  // Reset every strand of live-MIDI voicing state (on disarm / take stop).
  function clearMidiVoicing() {
    heldMidi.clear();
    sustainedMidi.clear();
    midiPedalDown = false;
    midiPreview.setBend(0);
    midiPreview.stopAll();
  }
  // The union of physically-held and pedal-sustained pitches — what should be
  // sounding right now. Reconciled into the preview after each event.
  function reconcileMidiSounding() {
    const active = new Map<number, number>(sustainedMidi);
    for (const [pitch, vel] of heldMidi) active.set(pitch, vel);
    midiPreview.setSounding(active);
  }
  // The take buffer: timed events captured while `recording()` is true, plus the
  // beat the capture began (its clip origin). Reset at the start of each take.
  let midiTakeEvents: TimedMidiEvent[] = [];
  let midiTakeStartBeat = 0;
  let midiActivityTimer: ReturnType<typeof setTimeout> | undefined;
  /** Blink the copper MIDI-activity dot for a beat on each note event. */
  function pingMidiActivity() {
    setMidiActive(true);
    if (midiActivityTimer !== undefined) clearTimeout(midiActivityTimer);
    midiActivityTimer = setTimeout(() => setMidiActive(false), 150);
  }

  // CC → macro live control (sprint 579). A hardware knob emits a dense CC
  // stream; rather than resolving every mapping (and touching the audio graph)
  // per message, we coalesce into one knob update per animation frame. The
  // latest value per macro always wins and is never dropped — the flush reads
  // whatever's pending when the frame fires, and rAF always fires next frame.
  const pendingMacroCc = new MacroCcBatch();
  let macroCcRaf: number | null = null;
  function scheduleMacroCc(trackId: number, macroIndex: number, position: number) {
    pendingMacroCc.push(trackId, macroIndex, position);
    if (macroCcRaf !== null) return;
    macroCcRaf = requestAnimationFrame(() => {
      macroCcRaf = null;
      for (const p of pendingMacroCc.drain()) handleTurnMacro(p.trackId, p.macroIndex, p.position);
    });
  }
  /** The macros of a track by id (empty if the track / field is absent). */
  function macrosOf(trackId: number): Macro[] {
    return session()?.tracks.find((t) => t.id === trackId)?.macros ?? [];
  }

  async function refreshMidiInputs() {
    setMidiInputs(await listMidiInputs());
  }
  void refreshMidiInputs();

  /** Prepare the armed track's exact native graph for live MIDI, including its
   * inserts, sends, buses, and master effects. */
  createEffect(() => {
    const s = session();
    const id = armedTrackId();
    const tr = id != null ? s?.tracks.find((t) => t.id === id) : undefined;
    // Resolves false when superseded or failed; it never rejects.
    if (s && tr) void midiPreview.setTrack(s, tr.id);
  });

  /** Open the MIDI port while a track is armed OR the piano roll is open
   *  (sprint 589 — playing the controller with the roll open auditions without
   *  arming). Close it and release any held voices when neither is true or the
   *  port changes. */
  createEffect(() => {
    const wantOpen = armedTrackId() != null || editorTarget() != null;
    const port = midiInputPort();
    if (wantOpen) {
      void startMidiInput(port);
    } else {
      void stopMidiInput();
      clearMidiVoicing();
    }
  });
  onCleanup(() => {
    void stopMidiInput();
    if (midiActivityTimer !== undefined) clearTimeout(midiActivityTimer);
    if (macroCcRaf !== null) cancelAnimationFrame(macroCcRaf);
    midiPreview.dispose();
    playback.stopAuditions();
    browserPreview?.dispose();
    phrasePlayback.dispose();
    soundAudition.dispose();
  });

  /** Handle one live MIDI note event: sound it on the armed track's instrument
   *  and, if a take is rolling, capture it (with a transport-beat stamp). */
  function handleMidiEvent(ev: MidiEvent) {
    if (armedTrackId() == null) {
      // Nothing armed for recording → the open piano roll (if any) owns the
      // keyboard: it auditions through that track's timbre and, with step entry
      // on, writes what's played (sprint 589). Armed recording always wins this
      // precedence so a note is never voiced twice.
      if (rollMidiHandler) {
        pingMidiActivity();
        rollMidiHandler(ev);
      }
      return;
    }
    pingMidiActivity();

    // Pitch bend (sprint 574): bend every sounding preview voice, ±2 semitones
    // (GM default). Live-play only — the note model has no per-note pitch
    // automation to record it into (see sprint 574 notes), so it isn't captured.
    if (ev.kind === "bend") {
      midiPreview.setBend(pitchBendSemitones(ev.bend));
      return;
    }

    // Sustain pedal (CC64): down defers key-ups; up releases everything the
    // pedal was holding. Reserved — never a macro control.
    if (ev.kind === "cc" && ev.controller === RESERVED_CC) {
      const down = ev.value >= SUSTAIN_DOWN_THRESHOLD;
      if (down) {
        midiPedalDown = true;
      } else if (midiPedalDown) {
        midiPedalDown = false;
        sustainedMidi.clear(); // pedal lifts → release the pedal-held voices
        reconcileMidiSounding();
      }
      if (recording()) {
        midiTakeEvents.push({
          kind: "sustain",
          note: 0,
          velocity: ev.value,
          beat: transport.positionBeats(songTiming()),
        });
      }
      return;
    }

    // Any other CC (sprint 579): macro learn + live macro control.
    if (ev.kind === "cc") {
      // Learn: if a macro is listening, bind this controller to it — stealing
      // it from any other macro on that track (a CC drives ≤1 macro per track).
      // The learn target is the macro whose panel is open; binding is its own
      // undo step (a mapping change), like add/rename/remap.
      const learn = macroLearnIndex();
      const learnTrackId = macroPanelTrackId();
      if (learn != null && learnTrackId != null) {
        handleChangeMacros(
          learnTrackId,
          bindMacroCc(macrosOf(learnTrackId), learn, ev.controller),
        );
        setMacroLearnIndex(null);
        return;
      }
      // Response: move the ARMED track's macro bound to this controller (same
      // convention as live notes, which sound the armed track's instrument).
      // Different tracks may share a CC; only the armed one responds. The move
      // takes the same path as a knob drag — sliders move, audio re-voices —
      // and is NOT recorded as automation (macros are excluded, sprint 577).
      const armed = armedTrackId();
      if (armed != null) {
        const mi = macroBoundToCc(macrosOf(armed), ev.controller);
        if (mi >= 0) scheduleMacroCc(armed, mi, ccToPosition(ev.value));
      }
      return;
    }

    if (ev.kind === "on") {
      const vel = Math.max(0, Math.min(1, ev.velocity / 127));
      // Re-striking a pitch the pedal is still holding must retrigger cleanly:
      // drop it from the sounding set (releasing the old voice) before it
      // restarts, so we never leave a stuck voice.
      if (sustainedMidi.delete(ev.note) || heldMidi.has(ev.note)) {
        heldMidi.delete(ev.note);
        reconcileMidiSounding();
      }
      heldMidi.set(ev.note, vel);
    } else {
      // Key up: if the pedal is down the voice keeps sounding (moves to the
      // sustained set); otherwise it releases now.
      const vel = heldMidi.get(ev.note);
      heldMidi.delete(ev.note);
      if (midiPedalDown && vel !== undefined) sustainedMidi.set(ev.note, vel);
    }
    reconcileMidiSounding();

    // Capture into the take only once real capture is live (post count-in),
    // stamping the arrival beat off the transport clock — quantize is off, so we
    // store the exact beat and let the piano roll quantize later if wanted.
    if (recording()) {
      midiTakeEvents.push({
        kind: ev.kind,
        note: ev.note,
        velocity: ev.velocity,
        beat: transport.positionBeats(songTiming()),
      });
    }
  }

  // Outside the Tauri shell there is no live MIDI bridge, and the app still runs.
  onMount(() => removeOnCleanup(listen<MidiEvent>("midi://event", (e) => handleMidiEvent(e.payload))));

  /** Toggle the record-arm on a track. Arming a track auto-selects it as the
   *  recording target; re-arming the armed track disarms it. Only one track is
   *  armed at a time (mirrors most DAWs' default single-input behaviour). */
  function handleToggleRecordArm(trackId: number) {
    setArmedTrackId((cur) => (cur === trackId ? null : trackId));
  }

  /** Transport record button. Starts a capture on the armed track (falling
   *  back to the first non-group track if none is armed), timestamping the
   *  start against the transport clock so the take lands where the playhead
   *  was. If a capture is already running, stops it and drops the resulting
   *  WAV onto the armed track as an audio clip. */
  async function handleToggleRecord() {
    if (songNavigation.isTransitioning()) return;
    const s = session();
    if (!s) return;
    if (recording()) {
      await stopRecordingAndPlace();
      return;
    }
    if (countingIn()) {
      // Hitting Record during the count-in aborts it.
      await abandonTake();
      return;
    }
    // Choose (and remember) the arm target.
    let target = armedTrackId();
    if (target == null || !s.tracks.some((t) => t.id === target && !t.is_group)) {
      target = s.tracks.find((t) => !t.is_group)?.id ?? null;
      if (target != null) setArmedTrackId(target);
    }
    if (target == null) {
      showToast("No track to record onto — add an audio track first", "warn");
      return;
    }
    // A take records into the song, so the song is what plays while it does.
    const song = songTarget();
    if (song) playback.chooseTarget(song);
    // Until its capture begins, a press of Play or Stop cancels the take. A
    // cancel before the recording has opened ends the take once it has.
    const progress = { opened: false, cancelledByPress: null as boolean | null };
    const take = playback.prepareTake((byPress) => {
      progress.cancelledByPress = byPress;
      if (progress.opened) void abandonTake(byPress ? TAKE_CANCELLED : undefined);
    });
    waitingTake = take;
    const startBeat = transport.positionBeats(songTiming());
    // A MIDI take shares the same origin as the mic take (the count-in
    // boundary); reset the capture buffer so a previous take doesn't leak in.
    midiTakeStartBeat = startBeat;
    midiTakeEvents = [];
    const bpb = s.time_signature[0];
    // A count-in only makes sense from a standstill; if we're already rolling,
    // ride the current position (punch-in) with no count-in.
    const bars = transport.state() !== "playing" ? countInBars() : 0;
    const countSecs = countInSeconds(bars, bpb, s.bpm);
    try {
      // The stream opens now — during the count-in — so it's already running
      // when the boundary arrives. The backend trims `countSecs` off the front.
      await startRecording(
        startBeat,
        countSecs,
        activeInputDevice(inputDeviceName(), inputDevices()),
      );
      recordingJournal.start(target);
    } catch (e) {
      take.discard();
      if (waitingTake === take) waitingTake = null;
      showToast(`Couldn't start recording.${failureReason(e)}`, "error", 6000);
      return;
    }
    progress.opened = true;
    if (progress.cancelledByPress !== null) {
      await abandonTake(progress.cancelledByPress ? TAKE_CANCELLED : undefined);
      return;
    }
    if (countSecs > 0) {
      beginCountIn(s, bars, bpb, take);
    } else {
      void beginCapture(s, take);
    }
  }

  /** The take between a press of Record and the start of its capture. */
  let waitingTake: WaitingTake | null = null;

  /** Ends a take before it recorded anything: the count-in stops, the open
   *  capture is thrown away and nothing is placed. Recovery ownership is
   *  removed durably before its segment files are deleted. `reason` is shown
   *  when there is one. */
  async function abandonTake(reason?: string) {
    waitingTake?.discard();
    waitingTake = null;
    teardownCountIn();
    await recordingJournal.stop();
    try {
      const abandonedSegments = await cancelRecording();
      setRecordingRecovery(null);
      const current = session();
      if (current) {
        await publishCurrentRecovery(null, true);
      }
      await deleteRecordingCheckpoints(abandonedSegments);
    } catch (error) {
      showToast(
        `Capture stopped, but recovery cleanup could not finish: ${String(error)}`,
        "warn",
        6000,
      );
    } finally {
      recordingJournal.finish();
    }
    if (reason) showToast(reason, "info");
  }

  /** Flip into the live-capture state: start playback (punch-in) if stopped,
   *  light the red indicator, and run the elapsed timer. Shared by the plain
   *  record path and the tail of a count-in. */
  async function beginCapture(s: Session, take: WaitingTake) {
    // `handleToggleRecord` made the song the target, and the take starts it
    // here. When a press of Play or Stop cancelled the take, the cancel has
    // ended it, and nothing is captured.
    if (!await take.start(s)) return;
    if (waitingTake === take) waitingTake = null;
    recordStartMs = performance.now();
    setRecordElapsedMs(0);
    setRecording(true);
    recordTimer = setInterval(
      () => setRecordElapsedMs(performance.now() - recordStartMs),
      100,
    );
  }

  /** Run the metronome count-in, then hand off to `beginCapture`. Clicks are
   *  synthesised via the Web Audio API so they sound even when the transport
   *  metronome is off. The countdown label ticks down in `bar.beat` form. */
  function beginCountIn(s: Session, bars: number, bpb: number, take: WaitingTake) {
    setCountingIn(true);
    const bpm = s.bpm;
    const secPerBeat = bpm > 0 ? 60 / bpm : 0.5;
    try {
      countInCtx = new AudioContext();
      scheduleCountInClicks(countInCtx, bars, bpb, bpm, s.metronome_volume ?? 0.5);
    } catch {
      /* no AudioContext (headless / blocked) — the count-in still counts down */
    }
    const startedMs = performance.now();
    const tick = () => {
      const elapsedBeats = (performance.now() - startedMs) / 1000 / secPerBeat;
      setCountInText(countInLabel(elapsedBeats, bars, bpb) ?? "");
    };
    tick();
    countInLabelTimer = setInterval(tick, 50);
    countInDoneTimer = setTimeout(() => {
      teardownCountIn();
      void beginCapture(s, take);
    }, countInSeconds(bars, bpb, bpm) * 1000);
  }

  async function stopRecordingAndPlace() {
    if (recordTimer !== undefined) {
      clearInterval(recordTimer);
      recordTimer = undefined;
    }
    // Freeze the take's end beat and MIDI buffer *before* the awaits below (the
    // transport keeps rolling; a late event mustn't slip into the next take).
    const endBeat = transport.positionBeats(songTiming());
    const takeEvents = midiTakeEvents;
    midiTakeEvents = [];
    setRecording(false);
    await recordingJournal.stop();
    const checkpointDraft = recordingRecovery();
    // Release any voices still held on the controller (or the pedal) when the
    // take stops, and reset the bend.
    clearMidiVoicing();
    const s = session();
    // The mic side may fail (no input device) while a MIDI take still succeeds —
    // don't let a mic error discard the played notes. `result` stays null then.
    let result = null;
    try {
      result = await stopRecording(projectDir(projectPath()));
    } catch (e) {
      if (takeEvents.length === 0) {
        showToast(
          checkpointDraft
            ? `Recording could not finalize, but its ${checkpointDraft.duration_secs.toFixed(1)} s recovery prefix is safe: ${String(e)}`
            : `Recording failed: ${String(e)}`,
          "error",
          7000,
        );
        recordingJournal.finish();
        return;
      }
    }
    if (!s) {
      recordingJournal.finish();
      return;
    }
    const target = recordingJournal.target();
    recordingJournal.finish();
    if (target == null || !s.tracks.some((track) => track.id === target && !track.is_group)) {
      showToast(
        result
          ? `Take was saved at ${result.path}, but its armed track is no longer available`
          : "The recording target is no longer available",
        "error",
        7000,
      );
      return;
    }
    const bpb = s.time_signature[0];

    // An armed track captures whatever you played: a MIDI clip from the
    // controller and/or an audio clip from the mic. Ids are drawn fresh for
    // each so they never collide.
    const existingIds = s.tracks.flatMap((t) => t.clips.map((c) => c.id));
    const clipsToAdd: Clip[] = [];
    const selectIds: number[] = [];
    let midiNotes = 0;

    if (takeEvents.length > 0) {
      const midiId = nextId([...existingIds, ...clipsToAdd.map((c) => c.id)]);
      const midiClip = recordedMidiClip(midiId, takeEvents, midiTakeStartBeat, endBeat, bpb);
      if (midiClip) {
        clipsToAdd.push(midiClip);
        selectIds.push(midiId);
        midiNotes = midiClip.notes.length;
      }
    }
    if (result && result.duration_secs > 0) {
      const audioId = nextId([...existingIds, ...clipsToAdd.map((c) => c.id)]);
      clipsToAdd.push(recordedClip(audioId, result, s));
      selectIds.push(audioId);
    }

    if (clipsToAdd.length === 0) {
      showToast("Recording captured nothing", "warn");
      return;
    }

    const nextSession: Session = {
      ...s,
      tracks: s.tracks.map((t) =>
        t.id === target ? { ...t, clips: [...t.clips, ...clipsToAdd] } : t,
      ),
    };
    history.beginTransaction();
    setSession(nextSession);
    selectClips(selectIds);
    transport.invalidateRender();
    for (const c of clipsToAdd) {
      if (c.audio) void maybeFetchClipPeaks(c.id, c.audio);
    }
    const parts: string[] = [];
    if (midiNotes > 0) parts.push(`${midiNotes} note${midiNotes === 1 ? "" : "s"}`);
    if (result && result.duration_secs > 0) parts.push(`${result.duration_secs.toFixed(1)} s audio`);
    showToast(`Recorded ${parts.join(" + ")}`, "info");

    if (result) {
      const segments = checkpointDraft?.segment_paths ?? [];
      setRecordingRecovery(null);
      try {
        // Occupy both rotating slots before deleting the segment prefix. A
        // corrupt newest slot must still fall back to a Session that references
        // the normal final WAV, never to now-deleted recovery audio.
        await publishCurrentRecovery(null, true);
        await deleteRecordingCheckpoints(segments);
      } catch (error) {
        showToast(
          `Take is placed, but recovery cleanup could not finish: ${String(error)}`,
          "error",
          6500,
        );
      }
    }
  }

  /** Cached waveform thumbnails per track id, keyed by the file path so a
   *  re-pick refetches. Populated on session load + after every sample
   *  load. The Arrangement reads this to draw waveform bars on sample
   *  clips. Lives in memory only — re-derives from track instruments on
   *  next session load. */
  const SAMPLE_PEAKS_BUCKETS = 200;
  const [samplePeaks, setSamplePeaks] = createSignal<Record<number, { path: string; peaks: AudioPeaks }>>({});
  /** Get the cached peaks for a track id, or `undefined`. */
  const samplePeaksFor = (trackId: number): AudioPeaks | undefined =>
    samplePeaks()[trackId]?.peaks;
  /** Per-CLIP waveform peaks, keyed by clip id, for audio clips (`clip.audio`).
   *  Separate from the per-track cache above because each audio clip carries its
   *  own source expression. */
  const [clipPeaks, setClipPeaks] = createSignal<Record<number, { path: string; peaks: AudioPeaks }>>({});
  const clipPeaksFor = (clipId: number): AudioPeaks | undefined => clipPeaks()[clipId]?.peaks;
  /** Source WAV duration (seconds) per audio-clip id, keyed by clip id. Fetched
   *  alongside the peaks; used to clamp edge-trim to the source bounds and to
   *  compute which sub-window of the waveform a trimmed clip displays. */
  /** The hits and tempo of each audio clip's file, by path. Null while the
   *  detector runs or when it cannot read the file. */
  const [fileBeats, setFileBeats] = createSignal<Record<string, BeatAnalysis | null>>({});
  const [clipDurations, setClipDurations] = createSignal<Record<number, { path: string; secs: number }>>({});
  const clipDurationFor = (clipId: number): number | undefined => clipDurations()[clipId]?.secs;
  /** The fraction [start, end] of the source waveform a trimmed audio clip shows
   *  (0..1), or `undefined` when the clip plays the whole take (or its source
   *  duration isn't known yet). Drives the waveform thumbnail's slice so a
   *  trimmed clip renders only its retained material. */
  function clipSampleWindow(clip: Clip): { start: number; end: number } | undefined {
    if (!clip.audio) return undefined;
    const secs = clipDurationFor(clip.id);
    if (secs == null || secs <= 0) return undefined;
    const edit = parseSampleEdit(clip.audio);
    if (!edit) return undefined;
    const ts = Math.max(0, edit.trimStart ?? 0);
    const te = Math.min(secs, edit.trimEnd ?? secs);
    if (ts <= 1e-6 && te >= secs - 1e-6) return undefined; // whole take
    if (te <= ts) return undefined;
    return { start: ts / secs, end: te / secs };
  }
  /** Longest right-edge resize (bars) of an audio clip: its remaining source. */
  function clipMaxLengthBarsFor(clipId: number): number | undefined {
    const s = session();
    const clip = s?.tracks.flatMap((t) => t.clips).find((c) => c.id === clipId);
    if (!s || !clip?.audio) return undefined;
    return audioClipMaxBars(clip.audio, clipDurationFor(clipId), secondsPerBar(s), s.bpm);
  }
  function clipMinStartBarsFor(clipId: number): number | undefined {
    const s = session();
    const clip = s?.tracks.flatMap((t) => t.clips).find((c) => c.id === clipId);
    if (!s || !clip?.audio) return undefined;
    return audioClipMinStartBars(clip.audio, clip.start_bars, secondsPerBar(s), s.bpm);
  }
  /** `clipSampleWindow` by clip id — resolves the clip from the live session. */
  function clipWindowFor(clipId: number): { start: number; end: number } | undefined {
    const s = session();
    if (!s) return undefined;
    for (const t of s.tracks) {
      const c = t.clips.find((cc) => cc.id === clipId);
      if (c) return clipSampleWindow(c);
    }
    return undefined;
  }
  /** Read a track's `file("path")` from its instrument expression. */
  function samplePathFromInstrument(expr: string): string | null {
    const path = expr.match(/^\s*file\s*\(\s*"((?:[^"\\]|\\.)+)"/)?.[1];
    if (path === undefined) return null;
    return path.replace(/\\(.)/g, "$1");
  }
  /** When the session changes, re-derive which tracks are sample-based
   *  and fetch their peaks. New tracks (just loaded a sample) hit the
   *  cache miss path; tracks that changed instrument may lose their
   *  entry. Runs whenever `session().tracks` changes. */
  createEffect(() => {
    const s = session();
    if (!s) return;
    const liveClipIds = new Set<number>();
    for (const t of s.tracks) {
      void maybeFetchPeaks(t.id, t.instrument);
      for (const c of t.clips) {
        if (c.audio) {
          liveClipIds.add(c.id);
          void maybeFetchClipPeaks(c.id, c.audio);
        }
      }
    }
    // Drop peaks for clips that no longer exist or stopped being audio clips.
    setClipPeaks((cur) => {
      let changed = false;
      const next: Record<number, { path: string; peaks: AudioPeaks }> = {};
      for (const [k, v] of Object.entries(cur)) {
        if (liveClipIds.has(Number(k))) next[Number(k)] = v;
        else changed = true;
      }
      return changed ? next : cur;
    });
    setClipDurations((cur) => {
      let changed = false;
      const next: Record<number, { path: string; secs: number }> = {};
      for (const [k, v] of Object.entries(cur)) {
        if (liveClipIds.has(Number(k))) next[Number(k)] = v;
        else changed = true;
      }
      return changed ? next : cur;
    });
  });

  /** Kick off a peaks fetch for `trackId` if its instrument references a
   *  file we don't have cached. Silently no-ops on failure. */
  async function maybeFetchPeaks(trackId: number, instrument: string) {
    const path = samplePathFromInstrument(instrument);
    if (!path) {
      setSamplePeaks((cur) => {
        if (!(trackId in cur)) return cur;
        const next = { ...cur };
        delete next[trackId];
        return next;
      });
      return;
    }
    if (samplePeaks()[trackId]?.path === path) return;
    const peaks = await readAudioPeaks(path, SAMPLE_PEAKS_BUCKETS);
    if (!peaks) return;
    setSamplePeaks((cur) => ({ ...cur, [trackId]: { path, peaks } }));
  }

  /** Like `maybeFetchPeaks`, but for an audio clip's own `clip.audio` source,
   *  cached per clip id. */
  async function maybeFetchClipPeaks(clipId: number, audio: string) {
    const path = samplePath(audio);
    if (!path) return;
    // Source duration is per-source (not per-edit), so a re-trim of the same
    // file keeps the cached duration — refetch only when the path changes.
    if (clipDurations()[clipId]?.path !== path) {
      void readAudioDuration(path).then((secs) => {
        if (secs != null && secs > 0) {
          setClipDurations((cur) => ({ ...cur, [clipId]: { path, secs } }));
        }
      });
    }
    if (!(path in fileBeats())) {
      setFileBeats((cur) => ({ ...cur, [path]: null }));
      void analyzeBeats(path).then((found) => setFileBeats((cur) => ({ ...cur, [path]: found })));
    }
    if (clipPeaks()[clipId]?.path === path) return;
    const peaks = await readAudioPeaks(path, SAMPLE_PEAKS_BUCKETS);
    if (!peaks) return;
    setClipPeaks((cur) => ({ ...cur, [clipId]: { path, peaks } }));
  }
  const [showShortcuts, setShowShortcuts] = createSignal(false);
  const [showProjectInfo, setShowProjectInfo] = createSignal(false);
  const [showExport, setShowExport] = createSignal(false);
  const [showAudioSettings, setShowAudioSettings] = createSignal(false);
  const audioSettings = createAudioSettings();
  const [showSections, setShowSections] = createSignal(false);
  const [showBuses, setShowBuses] = createSignal(false);
  const [showGraphSynths, setShowGraphSynths] = createSignal(false);
  const [showPreserved, setShowPreserved] = createSignal(false);
  const [showClipFinder, setShowClipFinder] = createSignal(false);
  const [showCommands, setShowCommands] = createSignal(false);
  // Register before asynchronous startup; commands also work inside editors.
  onMount(() => {
    const commandShortcut = (event: KeyboardEvent) => {
      if (choiceDialog()) return;
      if (modalDialogOpen() && !showCommands()) return;
      if (!(event.metaKey || event.ctrlKey) || event.key.toLowerCase() !== "k") return;
      event.preventDefault();
      event.stopImmediatePropagation();
      setShowCommands((open) => !open);
    };
    window.addEventListener("keydown", commandShortcut, true);
    onCleanup(() => window.removeEventListener("keydown", commandShortcut, true));
    onCleanup(focusOpeningDialogs());
    onCleanup(listenForEscapeDuringDrags(window, { mark: () => history.mark(), revert: (at) => history.revert(at) }));
  });
  const [noteCommands, setNoteCommands] = createSignal<Command[]>([]);
  const [showPatternManager, setShowPatternManager] = createSignal(false);
  const [followPlayhead, setFollowPlayhead] = createSignal(true);
  // Arrangement-only view filter — when true, muted tracks are hidden from
  // the arrangement (mixer and emit are untouched). Lets the user focus on
  // audible material in large mixes without permanently removing tracks.
  const [hideMutedTracks, setHideMutedTracks] = createSignal(false);

  // Workspace persistence — remember the UI panel state across reloads. Reads
  // a JSON blob from localStorage on mount; saves the relevant signals back
  // (debounced) every time they change. localStorage isn't available outside
  // a browser context — every read/write is wrapped to fail silently there.
  const WORKSPACE_KEY = "lovelace-daw:workspace:v1";
  const [recents, setRecents] = createSignal<string[]>([]);
  const [userPresets, setUserPresets] = createSignal<InstrumentPreset[]>([]);
  const [userPatterns, setUserPatterns] = createSignal<UserPattern[]>([]);
  const [userEffectChains, setUserEffectChains] = createSignal<UserEffectChain[]>([]);
  const [favorites, setFavorites] = createSignal<ReadonlySet<string>>(new Set());
  const windowWidth = createWindowWidth();
  const dockLayout = () => rightDockLayout(windowWidth());
  const [showVideo, setShowVideo] = createSignal(false);
  const activeVideo = createMemo(() => workspace.project()?.songs.find((song) => song.id === workspace.activeSongId())?.video);
  function changeVideo(video: VideoDocument | undefined, discrete = true) {
    const id = workspace.activeSongId();
    workspace.editProject((project) => ({
      ...project,
      songs: project.songs.map((song) => song.id === id ? { ...song, video } : song),
    }), discrete);
    if (discrete) history.beginTransaction();
  }
  function toggleVideo() {
    const id = workspace.activeSongId();
    if (showVideo() || id == null) { setShowVideo(false); return; }
    playback.chooseTarget({ kind: "song", id });
    setShowVideo(true);
    setShowBrowser(false);
    setShowMixer(false);
    setShowPatch(false);
    setShowSource(false);
  }
  const [showMixer, setShowMixer] = createSignal(false);
  /** The playback problem the user closed. A different one shows again. */
  const [dismissedError, setDismissedError] = createSignal<string | null>(null);
  // The patch canvas and the mixer fill the same place, so one hides the other.
  const [showPatch, setShowPatch] = createSignal(false);
  createEffect(on(showMixer, (open) => { if (open) setShowPatch(false); }, { defer: true }));
  createEffect(on(showPatch, (open) => { if (open) setShowMixer(false); }, { defer: true }));
  // The mix check panel docks on the right. After its first opening it stays
  // mounted while closed, so its last report is there when it opens again.
  const showMixCheck = () => dockOpen() && dockTab() === "mix";
  const [mixCheckMounted, setMixCheckMounted] = createSignal(false);
  createEffect(() => { if (showMixCheck()) setMixCheckMounted(true); });
  const toggleMixCheck = () => {
    setShowVideo(false);
    if (showMixCheck()) { setDockOpen(false); return; }
    setDockTab("mix"); setDockOpen(true);
  };
  const [showBrowser, setShowBrowser] = createSignal(false);
  // Opening another workspace also works from the application menu.
  createEffect(() => {
    if (showBrowser() || showMixer() || showPatch() || showSource()) setShowVideo(false);
  });
  function openBrowserSidebar() {
    setShowSource(false);
    setShowBrowser(true);
  }
  function toggleBrowserSidebar() {
    setShowBrowser((open) => {
      if (!open) setShowSource(false);
      return !open;
    });
  }
  function toggleSourceWorkspace() {
    setShowSource((open) => {
      if (!open) {
        setShowBrowser(false);
      }
      return !open;
    });
  }
  /** Persisted width of the left browser sidebar (px) — drag-resizable. */
  const [browserWidth, setBrowserWidth] = createSignal(280);
  const [pixelsPerBeat, setPixelsPerBeat] = createSignal(DEFAULT_PIXELS_PER_BEAT);
  /** The note editor's zoom. It is its own, so zooming the notes leaves the
   *  song as it is. The first clip opened starts at the song's zoom. */
  const [rollPixelsPerBeat, setRollPixelsPerBeat] = createSignal(DEFAULT_PIXELS_PER_BEAT);
  let rollZoomChosen = false;
  /** True after a press in the song while the note editor is open, until a
   *  press in the editor. F then fits the song instead of the notes. */
  const [songHasFocus, setSongHasFocus] = createSignal(false);
  // The arrangement's scroll offset, mirrored into signals so the workspace
  // effect can persist it. The Arrangement reports back via `onScrollChange`
  // (debounced through a rAF in App's scroll listener).
  const [arrangementScrollLeft, setArrangementScrollLeft] = createSignal(0);
  const [arrangementScrollTop, setArrangementScrollTop] = createSignal(0);
  const [gridSubdivisions, setGridSubdivisions] = createSignal(4); // 1/16 note (piano roll)
  const [scaleRootPc, setScaleRootPc] = createSignal(0); // C
  const [scaleName, setScaleName] = createSignal("Chromatic"); // piano-roll scale
  const [chordName, setChordName] = createSignal("—"); // piano-roll chord stamp
  const [clipSnapBars, setClipSnapBars] = createSignal(DEFAULT_SNAP_BARS); // arrangement snap
  const transport = createTransport();
  // A song that fails on a missing file shows the list of missing files.
  createEffect(on(() => transport.error(), (error) => { if (error && isMissingAudioError(error)) void checkMissingFiles(); }));
  createEffect(() => { if (transport.error() == null) setDismissedError(null); });
  const playback = createPlayback({
    project: workspace.project, activeSongId: workspace.activeSongId, session, transport, phrasePlayback,
    enterSong: (songId) => songNavigation.openSong(songId),
    changingSong: () => songNavigation.isTransitioning(),
    stopPreviews,
    previewing: () => soundAudition.playing() || soundAudition.busy(),
    recording: () => recording() || countingIn(),
    capturing: recording,
    endTake: () => void stopRecordingAndPlace(),
    tell: (sentence) => showToast(sentence, "info"),
  });
  const playbackTarget = playback.target;
  const songTarget = (): PlaybackTarget | null => {
    const songId = workspace.activeSongId();
    return songId == null ? null : { kind: "song", id: songId };
  };
  /** The target an open editor shows: its idea, or the song of its clip. */
  const editorSubject = (): PlaybackTarget | null => {
    const phraseId = phraseIdForEditor(editorTarget());
    return phraseId != null ? { kind: "phrase", id: phraseId } : editorTarget() ? songTarget() : null;
  };
  // Per-track meters: the engine's live post-fader level of each mixer strip.
  const trackMeters = createTrackMeters({
    playing: () => transport.state() === "playing",
  });
  // Per-bus meters: the engine's live level of each bus after its effects.
  const busMeters = createBusMeters({
    playing: () => transport.state() === "playing",
  });
  // The gain reduction of each compressor, limiter, clipper and gate.
  const gainReduction = createGainReduction({
    playing: () => transport.state() === "playing",
  });
  // The values the modulators on effects move, while the song plays.
  const modulationValues = createModulationValues({
    playing: () => transport.state() === "playing",
  });

  // --- Live edits while playing ----------------------------------------------
  // The playback owner sends the mixer settings (fader, pan, mute, solo,
  // master, effect chains) on every edit, and they are heard at once. A
  // tempo, time-signature or swing change re-renders and keeps the bar and
  // beat, once the edits settle, so a BPM wheel spin re-renders once. Any
  // other edit reaches the playing song at once: an added effect, bus, send,
  // duck or track, and changed notes, which re-render in the background and
  // fade in when ready. Further edits in a burst follow once it settles.
  // Edits while stopped are picked up by the next Play.
  const LIVE_SWAP_DEBOUNCE_MS = 200;
  let editedSinceSwap = false;
  const liveSwapDebouncer = createDebouncer(LIVE_SWAP_DEBOUNCE_MS, () => {
    if (editedSinceSwap) playback.swapSong();
    editedSinceSwap = false;
  });
  const retimeDebouncer = createDebouncer(LIVE_SWAP_DEBOUNCE_MS, () => playback.retimeSong());
  const songRender = createMemo(session, null, { equals: sameSongRender });
  createEffect(() => {
    // Subscribe to edits that change the song; read transport state untracked
    // so this only fires on edits, not when playback starts/stops.
    const edited = songRender();
    if (edited && untrack(() => transport.needsRetime(edited))) {
      retimeDebouncer.trigger();
      return;
    }
    if (untrack(transport.state) !== "playing") return;
    if (liveSwapDebouncer.pending()) editedSinceSwap = true;
    else playback.swapSong();
    liveSwapDebouncer.trigger();
  });
  onCleanup(() => {
    liveSwapDebouncer.cancel();
    retimeDebouncer.cancel();
  });

  // While an idea plays, an edit to it re-renders the idea from where it is.
  // The song is not touched.
  const ideaSwapDebouncer = createDebouncer(LIVE_SWAP_DEBOUNCE_MS, playback.replayEditedIdea);
  createEffect(on(
    () => { const id = auditioningPhraseId(); return id == null ? undefined : session()?.patterns?.find((phrase) => phrase.id === id); },
    (phrase, previous) => { if (phrase && previous && phrase.id === previous.id && phrase !== previous) ideaSwapDebouncer.trigger(); },
    { defer: true },
  ));
  onCleanup(() => ideaSwapDebouncer.cancel());

  // Tap tempo — mirrors the transport bar's TAP button so the keyboard
  // shortcut (T) feels identical. Taps older than 2s drop out so a fresh
  // count-off resets the rolling average. (The transport bar keeps its own
  // identical buffer — they don't share state, so click-taps and key-taps
  // are independent count-offs, which matches user mental model.)
  const TAP_RESET_MS = 2000;
  const TAP_MAX_HISTORY = 5;
  let tapTimes: number[] = [];
  function tapTempo() {
    const now = performance.now();
    const lastTap = tapTimes[tapTimes.length - 1];
    if (lastTap !== undefined && now - lastTap > TAP_RESET_MS) {
      tapTimes = [];
    }
    tapTimes.push(now);
    if (tapTimes.length > TAP_MAX_HISTORY) tapTimes.shift();
    const [firstTap] = tapTimes;
    const latestTap = tapTimes[tapTimes.length - 1];
    if (tapTimes.length < 2 || firstTap === undefined || latestTap === undefined) return;
    const avgMs = (latestTap - firstTap) / (tapTimes.length - 1);
    const bpm = Math.round(60000 / avgMs);
    if (bpm >= 20 && bpm <= 300) void handleChangeBpm(bpm);
  }

  function zoomIn() {
    setPixelsPerBeat((p) => Math.min(MAX_PIXELS_PER_BEAT, p * ZOOM_FACTOR));
  }
  function zoomOut() {
    setPixelsPerBeat((p) => Math.max(MIN_PIXELS_PER_BEAT, p / ZOOM_FACTOR));
  }
  function zoomReset() {
    setPixelsPerBeat(DEFAULT_PIXELS_PER_BEAT);
  }

  // Held so we can imperatively scroll the arrangement (e.g. "zoom to
   // selection" wants the viewport to land on the selection's start). The
   // child <Arrangement> registers / unregisters its outer scroll div here.
  let arrangementScrollEl: HTMLDivElement | undefined;
  // Restore-once buffer for the persisted scroll: set during workspace
  // restore on mount, consumed the first time <Arrangement> registers its
  // scroll element (which can happen *after* the workspace restore since
  // the component mounts inside a `<Show when=…>`).
  let pendingArrangementScroll: { left: number; top: number } | null = null;

  /** Zoom horizontally to fit the bounding range of the selected clips (or
   *  selected tracks' clips) into the arrangement viewport, then scroll so
   *  the range's start aligns to the left. Falls back to `zoomToFit` when
   *  nothing useful is selected. Triggered by the Z shortcut. */
  function zoomToSelection() {
    const s = session();
    if (!s) return;
    const bpb = s.time_signature[0];
    let selectedClips: { start_bars: number; length_bars: number }[] = [];
    const clipSel = selectedClipIds();
    if (clipSel.size > 0) {
      selectedClips = s.tracks
        .flatMap((t) => t.clips)
        .filter((c) => clipSel.has(c.id));
    } else if (selectedTrackIds().size > 0) {
      const trackSel = selectedTrackIds();
      selectedClips = s.tracks
        .filter((t) => trackSel.has(t.id))
        .flatMap((t) => t.clips);
    }
    if (selectedClips.length === 0) {
      zoomToFit();
      return;
    }
    const startBar = Math.min(...selectedClips.map((c) => c.start_bars));
    const endBar = Math.max(...selectedClips.map((c) => c.start_bars + c.length_bars));
    const spanBars = endBar - startBar;
    if (spanBars <= 1e-6) return;
    // Add a quarter-bar of breathing room on each side so clip edges aren't
    // flush against the viewport border.
    const pad = Math.max(0.25, spanBars * 0.05);
    const totalBeats = (spanBars + pad * 2) * bpb;
    const availPx = Math.max(200, (arrangementScrollEl?.clientWidth ?? window.innerWidth) - TRACK_HEADER_WIDTH - 40);
    const wanted = availPx / totalBeats;
    const next = Math.max(MIN_PIXELS_PER_BEAT, Math.min(MAX_PIXELS_PER_BEAT, wanted));
    setPixelsPerBeat(next);
    // Scroll so the (padded) start lands at the viewport's left edge. Use
    // queueMicrotask to give the layout a chance to widen on the new zoom.
    queueMicrotask(() => {
      if (!arrangementScrollEl) return;
      const targetBeat = Math.max(0, (startBar - pad) * bpb);
      arrangementScrollEl.scrollLeft = Math.max(0, targetBeat * next);
    });
  }

  /** Show the session's persisted loop region, or no loop when the session
   *  has none. Used on every project load path (`new` / `open` /
   *  `open-recent` / startup re-open). The playback owner brings the engine
   *  in line. `setLoopRegion` always turns the loop on, so a saved loop that
   *  was off is toggled after it. */
  function restoreLoopFromSession(s: Session) {
    const lr = s.loop_region;
    if (lr && lr.end_beats > lr.start_beats) {
      transport.setLoopRegion(lr.start_beats, lr.end_beats);
      if (!lr.enabled) transport.toggleLoop();
    } else {
      transport.clearLoop();
    }
  }

  // Song loop state is authored in the document; the transport only mirrors it.
  function setSongLoop(start: number, end: number) {
    setSession((current) => current ? { ...current, loop_region: { start_beats: start, end_beats: end, enabled: true } } : current);
    transport.setLoopRegion(start, end);
  }
  function toggleSongLoop() {
    const loop = session()?.loop_region;
    if (!loop) return;
    setSession((current) => current ? { ...current, loop_region: { ...loop, enabled: !loop.enabled } } : current);
    transport.toggleLoop();
  }
  function clearSongLoop() {
    setSession((current) => current ? { ...current, loop_region: undefined } : current);
    transport.clearLoop();
  }
  function projectSnapshot(): ProjectDocument { return workspace.project()!; }
  function captureProjectForSave(): ProjectDocument { return workspace.project()!; }

  async function publishRecoverySnapshot(
    recordingDraft: RecoverableRecordingDraft | null,
    occupyBothSlots = false,
  ) {
    recoveryWriter.schedule(
      recoveryDraft(
        projectSnapshot(),
        projectPath(),
        sourceDraftState(),
        Date.now(),
        recordingDraft,
        workspace.activeSongId()!,
      ),
    );
    await recoveryWriter.flush();
    if (occupyBothSlots) await recoveryWriter.flush();
  }

  async function publishCurrentRecovery(
    recordingDraft: RecoverableRecordingDraft | null,
    occupyBothSlots = false,
  ) {
    if (!history.isDirty() && sourceDraftState() == null && recordingDraft == null) {
      await recoveryWriter.clear();
      return;
    }
    await publishRecoverySnapshot(recordingDraft, occupyBothSlots);
  }

  createEffect(() => {
    if (!recoveryTrackingReady()) return;
    const current = session();
    const sourceDraft = sourceDraftState();
    const recordingDraft = recordingRecovery();
    if (!current || pendingRecovery() != null) return;
    if (!history.isDirty() && sourceDraft == null && recordingDraft == null) {
      recoveryWriter.schedule(null);
      return;
    }
    recoveryWriter.schedule(
      recoveryDraft(
        projectSnapshot(),
        projectPath(),
        sourceDraft,
        Date.now(),
        recordingDraft,
        workspace.activeSongId()!,
      ),
    );
  });
  onCleanup(() => recoveryWriter.dispose());

  /** Fit the song into the arrangement once, for a project opened with no
   *  saved view. It waits until the arrangement is on screen with a width. */
  function applyPendingArrangementFit() {
    if (!pendingArrangementFit || !arrangementScrollEl || !session()) return;
    if (arrangementScrollEl.clientWidth <= TRACK_HEADER_WIDTH) return;
    pendingArrangementFit = false;
    pendingArrangementScroll = null;
    zoomToFit();
    arrangementScrollEl.scrollLeft = 0;
  }

  /** Zoom horizontally so the whole arranged content (bar 0 → last clip end +
   *  ~1 bar of breathing room) fits in the arrangement viewport, accounting
   *  for the sticky track-header column. Idempotent; no-op if there are no
   *  clips. Triggered by the F shortcut. */
  function zoomToFit() {
    const s = session();
    if (!s) return;
    const bpb = s.time_signature[0];
    const lastBar = s.tracks
      .flatMap((t) => t.clips)
      .reduce((m, c) => Math.max(m, c.start_bars + c.length_bars), 0);
    if (lastBar < 1e-6) return;
    const totalBeats = (lastBar + 1) * bpb;
    const availPx = Math.max(200, (arrangementScrollEl?.clientWidth ?? window.innerWidth) - TRACK_HEADER_WIDTH - 40);
    const wanted = availPx / totalBeats;
    setPixelsPerBeat(Math.max(MIN_PIXELS_PER_BEAT, Math.min(MAX_PIXELS_PER_BEAT, wanted)));
  }

  // OS-level MIDI and audio drops resolve to one explicit canvas, song, or
  // lane destination before asynchronous parsing begins. The captured project
  // identity prevents a slow file read from mutating a newly opened project.
  // Outside the Tauri shell (a browser smoke test) the OS drop is skipped. The
  // "Load sample…" picker still works there.
  /** Where a file dropped at the page point `x`, `y` on `hit` goes. */
  function fileDropTargetAt(hit: HTMLElement | null, x: number, y: number): NativeFileDropTarget {
    const dropProject = workspace.project();
    return dropProject ? nativeFileDropTarget({
      hit, clientX: x, clientY: y, project: dropProject, activeSongId: workspace.activeSongId(),
      resolveCanvasPoint: resolveCanvasPoint ?? undefined,
      arrangement: arrangementScrollEl ? { element: arrangementScrollEl, scrollLeft: arrangementScrollEl.scrollLeft,
        pixelsPerBeat: pixelsPerBeat(), beatsPerBar: beatsPerBar(), snapBars: clipSnapBars(), headerWidth: TRACK_HEADER_WIDTH } : undefined,
    }) : { kind: "nowhere" };
  }

  /** Import MIDI and audio files at `target`: an audio file becomes an audio
   *  phrase on the canvas, a clip on a track, or a new track with the clip. A
   *  file from Finder and a file from the Files tab go the same way. */
  async function importFilesAt(paths: readonly string[], target: NativeFileDropTarget) {
          const plan = planNativeFileDrop(paths, target);
          if (plan.warning) showToast(plan.warning, "warn");
          const destination = plan.destination;
          for (const [fileIndex, path] of plan.files.entries()) {
            const captured = workspace.project();
            if (!captured || !destination) return;
            const fileDestination = staggerCanvasDestination(destination, fileIndex);
            try {
              if (isMidiPath(path)) {
                const parsed = await invoke<Session>("import_midi", { path });
                if (workspace.project() !== captured) { showToast("The project changed while MIDI was opening. Drop it again.", "warn"); return; }
                let importedPhraseIds: number[] = [];
                workspace.editProject((project) => {
                  const known = new Set(project.patterns.map(({ id }) => id));
                  const result = importParsedSession(project, parsed, fileDestination);
                  importedPhraseIds = result.patterns.filter(({ id }) => !known.has(id)).map(({ id }) => id);
                  return result;
                });
                if (fileDestination.kind === "canvas" && importedPhraseIds[0] != null) {
                  setSelectedPhraseId(importedPhraseIds[0]);
                  playback.chooseTarget({ kind: "phrase", id: importedPhraseIds[0] });
                }
                showToast(`Imported ${importedPhraseIds.length} MIDI phrase${importedPhraseIds.length === 1 ? "" : "s"}.`, "info");
              } else {
                const [seconds, beats] = await Promise.all([readAudioDuration(path), analyzeBeats(path)]);
                if (workspace.project() !== captured) { showToast("The project changed while audio was opening. Drop it again.", "warn"); return; }
                if (seconds == null) throw new Error("Could not read the length of the audio file.");
                const meter = fileDestination.kind === "canvas" ? 4 : (projectSongSession(captured, fileDestination.songId)?.time_signature[0] ?? 4);
                const follow = beats ? followForDrop(beats, meter) : null;
                let importedPhraseId: number | undefined;
                workspace.editProject((project) => {
                  const known = new Set(project.patterns.map(({ id }) => id));
                  const result = importAudio(project, path, seconds, fileDestination, follow);
                  importedPhraseId = result.patterns.find(({ id }) => !known.has(id))?.id;
                  return result;
                });
                if (fileDestination.kind === "canvas" && importedPhraseId != null) {
                  setSelectedPhraseId(importedPhraseId);
                  playback.chooseTarget({ kind: "phrase", id: importedPhraseId });
                }
                showToast("Imported audio phrase.", "info");
              }
            } catch (error) {
              showToast(`File import failed: ${String(error)}`, "error");
              return;
            }
          }
  }

  onMount(() => {
    async function importDroppedFiles(event: { payload: { paths: string[]; position: { x: number; y: number } } }) {
      if (choiceDialog()) return;
      const drop = dropPointInPage(event.payload.position, {
        windows: /Windows/i.test(navigator.userAgent), devicePixelRatio: window.devicePixelRatio || 1,
      });
      const hit = document.elementFromPoint(drop.x, drop.y) as HTMLElement | null;
      await importFilesAt(event.payload.paths, fileDropTargetAt(hit, drop.x, drop.y));
    }

    removeOnCleanup(listen<{ paths: string[]; position: { x: number; y: number } }>(
        "tauri://drag-drop",
        asHandler(importDroppedFiles),
      ));
  });

  // A file dragged out of the Files tab lands where a file from Finder would.
  // A drum pad takes the drop itself before it reaches the page.
  onMount(() => {
    // A file let go over the browser it came from stays where it was.
    const overBrowser = (event: DragEvent) => !!(event.target as HTMLElement | null)?.closest?.('[aria-label="Sound browser"]');
    const over = (event: DragEvent) => {
      if (!dragHasAudioFile(event.dataTransfer) || choiceDialog() || overBrowser(event)) return;
      event.preventDefault();
      if (event.dataTransfer) event.dataTransfer.dropEffect = "copy";
    };
    const drop = (event: DragEvent) => {
      const path = draggedAudioFile(event.dataTransfer);
      if (path == null || choiceDialog() || overBrowser(event)) return;
      event.preventDefault();
      void importFilesAt([path], fileDropTargetAt(event.target as HTMLElement | null, event.clientX, event.clientY));
    };
    window.addEventListener("dragover", over);
    window.addEventListener("drop", drop);
    onCleanup(() => {
      window.removeEventListener("dragover", over);
      window.removeEventListener("drop", drop);
    });
  });

  let startupRecents: string[] = [];
  let recoveryStorageReady = true;

  /** Opens the project the app was started with, or else the most recent
   *  one. A missing recent project is skipped quietly. A missing project that
   *  was asked for is reported. */
  async function openStartupProject(requestedPath?: string) {
    const path = requestedPath ?? startupRecents[0];
    if (path == null) return;
    try {
      const result = await openProjectAt(path);
      setSelectedPhraseId(null);
      setEditorTarget(null);
      playback.stopAuditions();
      playback.chooseTarget(null);
      clearPanelSound();
      canvasStoragePath = null;
      workspace.resetProject(result.project);
      setProjectPath(result.path);
      restoreCanvasView(result.path);
      void checkMissingFiles();
      restoreLoopFromSession(session()!);
    } catch (error) {
      // Leave the blank project and let the user pick another.
      if (requestedPath != null) showToast(`Couldn't open ${requestedPath}.${failureReason(error)}`, "error", 6000);
    }
  }

  async function loadMeaningfulRecovery(): Promise<RecoveryDraft | null> {
    let draft: RecoveryDraft | null;
    try {
      draft = await recoveryStore.get();
    } catch (error) {
      console.error("couldn't read crash recovery", error);
      recoveryStorageReady = false;
      showToast(
        "Recovery storage is unavailable; existing recovery data was left untouched.",
        "error",
        6000,
      );
      return null;
    }
    if (
      !draft?.project_path ||
      draft.source_draft != null ||
      draft.recording_draft != null
    ) return draft;

    // A crash immediately after Save can leave an identical recovery slot.
    // Do not interrupt startup when the explicit project already contains the
    // complete snapshot.
    try {
      const saved = await openProjectAt(draft.project_path);
      if (JSON.stringify(saved.project) === JSON.stringify(draft.project)) {
        await recoveryWriter.clear();
        return null;
      }
    } catch {
      // The explicit file may have moved or become unreadable. The recovery is
      // then more important, not less, so keep offering it.
    }
    return draft;
  }

  async function recoverStartupDraft() {
    const draft = pendingRecovery();
    if (!draft || recoveryBusy()) return;
    setRecoveryBusy(true);
    try {
      let recoveredProject = draft.project;
      let recoveredSession = recoverySession(draft);
      let recoveredAudioSeconds: number | null = null;
      const interruptedRecording = draft.recording_draft;
      if (interruptedRecording) {
        const result = await recoverRecordingCheckpoints(
          interruptedRecording.segment_paths,
          interruptedRecording.start_beat,
          projectDir(draft.project_path),
        );
        const recordingSongId = interruptedRecording.target_song_id ?? draft.active_song_id;
        const recordingSession = projectSongSession(draft.project, recordingSongId);
        if (!recordingSession) throw new Error("Recording song is missing");
        const attached = attachRecoveredRecording(
          recordingSession,
          interruptedRecording.target_track_id,
          result,
        );
        if (!attached) {
          throw new Error(
            `recording target track ${interruptedRecording.target_track_id} is missing`,
          );
        }
        recoveredProject = commitSongSession(recoveredProject, recordingSongId, attached.session);
        recoveredSession = projectSongSession(recoveredProject, draft.active_song_id)!;
        recoveredAudioSeconds = result.duration_secs;

        // Transfer ownership before deleting recovery-only audio: both rotating
        // slots now contain a Session clip referencing the promoted durable WAV.
        const promoted = recoveryDraft(
          recoveredProject,
          draft.project_path,
          draft.source_draft,
          Date.now(),
          null,
          draft.active_song_id,
        );
        recoveryWriter.schedule(promoted);
        await recoveryWriter.flush();
        await recoveryWriter.flush();
        await deleteRecordingCheckpoints(interruptedRecording.segment_paths).catch(
          (error) => {
            showToast(
              `Audio was recovered, but old checkpoint cleanup failed: ${String(error)}`,
              "warn",
              6000,
            );
          },
        );
      }
      await playback.stopAll();
      restoreLoopFromSession(recoveredSession);
      setSelectedPhraseId(null);
      setEditorTarget(null);
      playback.stopAuditions();
      canvasStoragePath = null;
      workspace.restoreProject(recoveredProject, draft.active_song_id);
      setProjectPath(draft.project_path);
      restoreCanvasView(draft.project_path);
      setEmitted("");
      setSourceDraftState(draft.source_draft);
      setRecordingRecovery(null);
      clearClipSelection();
      clearTrackSelection();
      setPanelSubject(null);
      setMotionTarget(null);
      setMacroPanelTrackId(null);
      setEditorTarget(null);
      setShowBrowser(false);
      setShowMixer(false); setShowPatch(false);
      setShowSource(draft.source_draft != null);
      setPendingRecovery(null);
      showToast(
        recoveredAudioSeconds == null
          ? "Recovered unfinished work"
          : `Recovered unfinished work and ${recoveredAudioSeconds.toFixed(1)} s of recorded audio`,
        "success",
        4500,
      );
    } catch (error) {
      showToast(`Couldn't recover your work.${failureReason(error)}`, "error", 6000);
    } finally {
      setRecoveryBusy(false);
    }
  }

  async function discardStartupRecovery() {
    if (!pendingRecovery() || recoveryBusy()) return;
    setRecoveryBusy(true);
    try {
      await recoveryWriter.clear();
      setPendingRecovery(null);
      setSourceDraftState(null);
      setRecordingRecovery(null);
      await openStartupProject();
    } catch (error) {
      showToast(
        `Couldn't discard recovery safely: ${String(error)}`,
        "error",
        6000,
      );
    } finally {
      setRecoveryBusy(false);
    }
  }

  async function startUp() {
    // Solid's owner is gone after the first await. Effects and cleanups made
    // after the awaits run under the owner kept here, so an unmount removes
    // them. An app that unmounted during an await stops there.
    const owner = getOwner();
    let unmounted = false;
    onCleanup(() => { unmounted = true; });
    const onUnmount = (cleanup: () => void) => runWithOwner(owner, () => onCleanup(cleanup));
    const [fresh, initialRecents, requested] = await Promise.all([
      newProject(),
      getRecents(),
      startupRequest(),
    ]);
    if (unmounted) return;
    startupRecents = initialRecents;
    setRecents(initialRecents);
    setUserPresets(loadUserPresets());
    setUserPatterns(loadUserPatterns());
    setUserEffectChains(loadUserEffectChains());
    setFavorites(loadFavorites());
    // Discover plugin packages (instruments + effects). Fire-and-forget: the
    // catalog is reactive, so the pickers fill in once it arrives.
    void loadPlugins();

    // Recovery owns startup priority. Auto-reopening a recent project behind a
    // recovery prompt would blur which state the user is deciding about.
    const recovery = await loadMeaningfulRecovery();
    if (unmounted) return;
    setSelectedPhraseId(null);
    setEditorTarget(null);
    playback.stopAuditions();
    playback.chooseTarget(null);
    clearPanelSound();
    restoreCanvasView(null);
    canvasStoragePath = null;
    history.resetSession(fresh);
    if (recovery) setPendingRecovery(recovery);
    else if (requested?.kind === "demo") {
      history.resetSession(await demoProject());
      restoreCanvasView(null);
    }
    else await openStartupProject(requested?.kind === "project" ? requested.path : undefined);
    if (unmounted) return;

    // Restore the persisted workspace before subscribing — so the next
    // createEffect's first run writes back identical bytes (no spurious save).
    try {
      const raw = window.localStorage?.getItem(WORKSPACE_KEY);
      if (raw) {
        const ws = JSON.parse(raw) as Partial<{
          showMixer: boolean;
          songOpen: boolean;
          songPresentation: ArrangementPresentation;
          showBrowser: boolean;
          showSource: boolean;
          followPlayhead: boolean;
          pixelsPerBeat: number;
          arrangementScrollLeft: number;
          arrangementScrollTop: number;
          browserWidth: number;
          inputDeviceName: string | null;
          midiInputPort: string | null;
          monitorEnabled: boolean;
        }>;
        if (typeof ws.inputDeviceName === "string" || ws.inputDeviceName === null) {
          setInputDeviceName(ws.inputDeviceName);
        }
        if (typeof ws.monitorEnabled === "boolean") setMonitorEnabled(ws.monitorEnabled);
        if (typeof ws.midiInputPort === "string" || ws.midiInputPort === null) {
          setMidiInputPort(ws.midiInputPort);
        }
        if (typeof ws.showMixer === "boolean") setShowMixer(ws.showMixer);
        // The song comes back with the mixer, so closing the mixer after a
        // reload shows the view that was under it.
        if (ws.songOpen === true) {
          setArrangementPresentation(ws.songPresentation === "split" ? "split" : "focused");
          setShowArrangement(true);
        }
        // The two side workspaces intentionally share one width budget.
        // Source wins if an older persisted state happened to contain both.
        const restoreSource = ws.showSource === true;
        setShowSource(restoreSource);
        setShowBrowser(!restoreSource && ws.showBrowser === true);
        if (typeof ws.followPlayhead === "boolean") setFollowPlayhead(ws.followPlayhead);
        if (typeof ws.browserWidth === "number" && Number.isFinite(ws.browserWidth)) {
          setBrowserWidth(Math.max(200, Math.min(520, ws.browserWidth)));
        }
        // The stored zoom and scroll belong to the last project. A project with
        // no saved view fits its song instead.
        if (!pendingArrangementFit && typeof ws.pixelsPerBeat === "number" && Number.isFinite(ws.pixelsPerBeat)) {
          const v = Math.max(MIN_PIXELS_PER_BEAT, Math.min(MAX_PIXELS_PER_BEAT, ws.pixelsPerBeat));
          setPixelsPerBeat(v);
        }
        if (
          !pendingArrangementFit &&
          typeof ws.arrangementScrollLeft === "number" && Number.isFinite(ws.arrangementScrollLeft) &&
          typeof ws.arrangementScrollTop === "number" && Number.isFinite(ws.arrangementScrollTop)
        ) {
          // Stash for the next time the Arrangement registers its scroll el
          // (its `<Show>`'s gate flips after the project loads).
          pendingArrangementScroll = {
            left: Math.max(0, ws.arrangementScrollLeft),
            top: Math.max(0, ws.arrangementScrollTop),
          };
          setArrangementScrollLeft(pendingArrangementScroll.left);
          setArrangementScrollTop(pendingArrangementScroll.top);
        }
      }
    } catch {
      // Bad JSON / unavailable localStorage / SecurityError — ignore.
    }
    // Subscribe AFTER the restore so the createEffect's initial write isn't
    // a stale-bytes hazard. Each tracked signal access re-runs the effect.
    runWithOwner(owner, () => createEffect(() => {
      try {
        window.localStorage?.setItem(
          WORKSPACE_KEY,
          JSON.stringify({
            showMixer: showMixer(),
            songOpen: showArrangement(),
            songPresentation: arrangementPresentation(),
            showBrowser: showBrowser(),
            showSource: showSource(),
            followPlayhead: followPlayhead(),
            pixelsPerBeat: pixelsPerBeat(),
            arrangementScrollLeft: arrangementScrollLeft(),
            arrangementScrollTop: arrangementScrollTop(),
            browserWidth: browserWidth(),
            inputDeviceName: inputDeviceName(),
            midiInputPort: midiInputPort(),
            monitorEnabled: monitorEnabled(),
          }),
        );
      } catch {
        // Quota exceeded / unavailable storage — ignore.
      }
    }));

    // Recovery snapshots cover untitled work and unapplied source drafts after
    // a short quiet window. Native storage alternates two synced files; the web
    // shell uses localStorage only so the restart UX remains testable.
    setRecoveryTrackingReady(recoveryStorageReady);

    // Autosave the explicit project path every minute. Untitled work never
    // triggers a surprise file dialog; the recovery path above protects it.
    const AUTOSAVE_MS = 60_000; // 1 minute
    async function autosave() {
      if (!history.isDirty()) return;
      const cur = session();
      const path = projectPath();
      if (!cur || !path) return;
      const s = captureProjectForSave();
      try {
        await saveProjectTo(s, path);
        await markSavedAndReconcileRecovery(s, path);
        setBounceStatus("autosaved");
        window.setTimeout(() => setBounceStatus((v) => (v === "autosaved" ? null : v)), 2500);
      } catch {
        // Quiet: failed autosave shouldn't pop a dialog mid-edit.
      }
    }

    const autosaveTimer = window.setInterval(autosave, AUTOSAVE_MS);
    onUnmount(() => window.clearInterval(autosaveTimer));

    const flushHiddenRecovery = () => {
      if (document.visibilityState === "hidden") {
        void recoveryWriter.flush();
      }
    };
    document.addEventListener("visibilitychange", flushHiddenRecovery);
    onUnmount(() =>
      document.removeEventListener("visibilitychange", flushHiddenRecovery),
    );

    const beforeUnload = (e: BeforeUnloadEvent) => {
      // Modern WebKit / Blink show the leave-confirmation purely from
      // preventDefault — we used to also set `returnValue = ""` for older
      // Firefox / Chrome, but both have since deprecated that path.
      void recoveryWriter.flush();
      if (
        history.isDirty() ||
        sourceDraftState() != null ||
        recordingRecovery() != null ||
        recording() ||
        countingIn()
      ) e.preventDefault();
    };
    window.addEventListener("beforeunload", beforeUnload);
    onUnmount(() => window.removeEventListener("beforeunload", beforeUnload));

    async function handleWindowKeyDown(e: KeyboardEvent) {
      if (choiceDialog() || showExport()) return;
      // A modal dialog keeps its keys to itself.
      if (modalDialogOpen()) return;
      const target = e.target as HTMLElement | null;
      if (showVideo()) {
        if (e.defaultPrevented) return;
        if (e.key === "Escape") {
          if (isTextEntry(target)) target?.blur();
          else setShowVideo(false);
          return;
        }
        // Keep selection and note shortcuts away from the hidden song.
        const command = e.metaKey || e.ctrlKey;
        const key = e.key.toLowerCase();
        if (command && key === "z" && target?.closest(".video-code")) {
          e.preventDefault();
          stepHistory(e.shiftKey ? "redo" : "undo");
          return;
        }
        if (command && !["s", "o", "n", "z", "y", "l", "b"].includes(key)) return;
        if (!command && e.code !== "Space" && !(e.shiftKey && ["b", "m", "p"].includes(key))) return;
      }
      if (!workspaceHandlesKey(e.key, keyBelongsToField(e.key, target, { command: e.metaKey || e.ctrlKey }))) return;
      const mod = e.metaKey || e.ctrlKey;

      if (e.code === "Space" && !mod) {
        e.preventDefault();
        // Shift+Space plays the target from its start. Alt+Space plays a song
        // from the start of its loop.
        if (e.shiftKey) void playback.playFromStart();
        else if (e.altKey) void playback.playFromLoopStart();
        else void playback.togglePlay();
        return;
      }
      if (e.key === "Escape") {
        if (e.defaultPrevented) return;
        const action = workspaceEscapeAction({
          fieldFocused: isTextEntry(target),
          motionOpen: motionTarget() != null, editorOpen: editorTarget() != null,
          mixerOpen: showMixer(), songOpen: showArrangement(),
          phraseSelected: selectedPhraseId() != null, clipsSelected: selectedClipIds().size > 0,
          tracksSelected: selectedTrackIds().size > 0,
          curveShown: !!session()?.tracks.some((track) => track.automation_view),
        });
        if (action === "leave-field") {
          e.preventDefault();
          target?.blur();
          return;
        }
        if (action === "hide-curves") {
          e.preventDefault();
          history.setView((s) => ({ ...s, tracks: s.tracks.map((t) => (t.automation_view ? { ...t, automation_view: undefined } : t)) }));
          return;
        }
        if (action === "close-motion") {
          e.stopImmediatePropagation();
          setMotionTarget(null);
          return;
        }
        // Dismiss the innermost surface first, then return from the song
        // to the canvas before clearing canvas selections or stopping playback.
        if (action === "defer-to-editor") return;
        if (action === "close-mixer") {
          setShowMixer(false);
          return;
        }
        if (action === "leave-song") {
          e.preventDefault();
          closeSong();
          return;
        }
        if (action === "leave-phrase") {
          setSelectedPhraseId(null);
          clearClipSelection();
          return;
        }
        if (action === "clear-clips") {
          clearClipSelection();
          return;
        }
        if (action === "clear-tracks") {
          clearTrackSelection();
          return;
        }
        void playback.stop();
        return;
      }
      if ((e.key === "Backspace" || e.key === "Delete") && mod && e.shiftKey) {
        // ⌘⇧⌫ — delete the loop region's bars from the timeline (close the gap).
        if (editorTarget() == null && loopRegionBars()) {
          e.preventDefault();
          handleDeleteTime();
          return;
        }
      }
      if ((e.key === "Backspace" || e.key === "Delete") && !mod) {
        // Delete selected clip(s), else selected track(s). The piano roll
        // handles its own delete.
        if (editorTarget() == null && selectedClipIds().size > 0) {
          e.preventDefault();
          handleRemoveSelectedClips();
          return;
        }
        if (editorTarget() == null && selectedTrackIds().size > 0) {
          e.preventDefault();
          handleRemoveSelectedTracks();
          return;
        }
      }
      if (mod && (e.key === "p" || e.key === "P")) {
        // ⌘P opens the project-info modal — title / author / notes.
        e.preventDefault();
        setShowProjectInfo((v) => !v);
        return;
      }
      if (!mod && e.key === "/") {
        // / — fast clip-finder alias for keyboard-first users (mirrors Slack /
        // GitHub command-palette gestures). Suppressed in the piano roll.
        if (editorTarget() == null) {
          e.preventDefault();
          setShowClipFinder(true);
          return;
        }
      }
      if (mod && (e.key === "f" || e.key === "F")) {
        // ⌘F opens the clip-finder overlay — fuzzy-jump to any clip in
        // the session. Closed by Esc / Enter from inside the overlay.
        // Suppressed while the piano roll is open so its own search-style
        // gestures aren't intercepted.
        if (editorTarget() == null) {
          e.preventDefault();
          setShowClipFinder((v) => !v);
        }
        return;
      }
      if (mod && e.shiftKey && (e.key === "l" || e.key === "L")) {
        e.preventDefault();
        toggleSourceWorkspace();
        return;
      }
      if (mod && (e.key === "s" || e.key === "S")) {
        e.preventDefault();
        // These shortcuts start work the key press cannot wait for. A rejection
        // surfaces as an unhandled rejection (see asHandler).
        if (e.shiftKey) void handleSaveAs();
        else void handleSave();
      } else if (mod && (e.key === "o" || e.key === "O")) {
        e.preventDefault();
        void handleOpen();
      } else if (mod && (e.key === "n" || e.key === "N")) {
        e.preventDefault();
        void handleNew();
      } else if (mod && e.shiftKey && (e.key === "T" || e.key === "t")) {
        e.preventDefault();
        if ((session()?.tracks.length ?? 0) === 0) handleStartInstrument();
        else handleAddTrack();
      } else if (mod && e.shiftKey && (e.key === "b" || e.key === "B")) {
        // ⌘⇧B — toggle fx_bypass on the selected track(s). Falls back to
        // every non-folder track if no track is selected (whole-mix A/B).
        e.preventDefault();
        const s = session();
        if (s) {
          const sel = selectedTrackIds();
          const targets = sel.size > 0 ? sel : new Set<number>(
            s.tracks.filter((t) => !t.is_group).map((t) => t.id),
          );
          const anyOn = s.tracks.some((t) => targets.has(t.id) && !!t.fx_bypass);
          patchTracks(targets, () => ({ fx_bypass: !anyOn }));
        }
      } else if (mod && (e.key === "b" || e.key === "B")) {
        e.preventDefault();
        handleBounce();
      } else if (mod && (e.key === "a" || e.key === "A")) {
        // Piano roll owns ⌘A while it's open (select all notes). ⌘⇧A inverts
        // the current clip selection — every clip that *wasn't* selected
        // becomes the new selection. Useful for "everything except this".
        if (editorTarget() == null) {
          e.preventDefault();
          if (e.shiftKey) {
            const all = new Set<number>(allClipIds());
            const cur = selectedClipIds();
            const inv: number[] = [];
            for (const id of all) if (!cur.has(id)) inv.push(id);
            selectClips(inv);
          } else {
            selectClips(allClipIds());
          }
        }
      } else if (mod && (e.key === "d" || e.key === "D")) {
        // The piano roll owns ⌘D while it's open (duplicate notes).
        if (editorTarget() == null) {
          e.preventDefault();
          if (e.shiftKey) handleDuplicateTime(); // ⌘⇧D — duplicate the loop region
          else if (selectedClipIds().size > 0) handleDuplicateSelectedClips();
        }
      } else if (mod && (e.key === "i" || e.key === "I")) {
        // ⌘I — insert the loop region's length as blank time at its start.
        e.preventDefault();
        if (editorTarget() == null) handleInsertTime();
      } else if (mod && (e.key === "e" || e.key === "E")) {
        e.preventDefault();
        if (editorTarget() == null && soleSelectedClipId() != null) {
          handleSplitClip(soleSelectedClipId()!);
        }
      } else if (mod && (e.key === "j" || e.key === "J")) {
        e.preventDefault();
        if (editorTarget() == null && selectedClipIds().size > 1) {
          handleConsolidateSelectedClips();
        }
      } else if (mod && (e.key === "g" || e.key === "G")) {
        // ⌘G — group the selected tracks; ⌘⇧G — ungroup the selected group(s).
        if (editorTarget() == null) {
          e.preventDefault();
          if (e.shiftKey) {
            const s = session();
            for (const id of selectedTrackIds()) {
              if (s?.tracks.find((t) => t.id === id)?.is_group) handleUngroupGroup(id);
            }
          } else if (selectedTrackIds().size > 0) {
            handleGroupSelectedTracks();
          }
        }
      } else if (mod && (e.key === "c" || e.key === "C")) {
        // Piano roll owns C/X/V while it's open (note clipboard).
        if (editorTarget() == null && selectedClipIds().size > 0) {
          e.preventDefault();
          handleCopySelectedClips();
        }
      } else if (mod && (e.key === "x" || e.key === "X")) {
        if (editorTarget() == null && selectedClipIds().size > 0) {
          e.preventDefault();
          handleCutSelectedClips();
        }
      } else if (mod && (e.key === "v" || e.key === "V")) {
        if (editorTarget() == null) {
          e.preventDefault();
          handlePasteClips();
        }
      } else if (mod && !e.shiftKey && (e.key === "z" || e.key === "Z")) {
        e.preventDefault();
        stepHistory("undo");
      } else if (
        mod &&
        ((e.shiftKey && (e.key === "z" || e.key === "Z")) ||
          e.key === "y" ||
          e.key === "Y")
      ) {
        e.preventDefault();
        stepHistory("redo");
      } else if (mod && (e.key === "=" || e.key === "+")) {
        e.preventDefault();
        zoomIn();
      } else if (mod && e.key === "-") {
        e.preventDefault();
        zoomOut();
      } else if (mod && e.key === "0") {
        e.preventDefault();
        zoomReset();
      } else if (
        mod && !e.altKey && !e.shiftKey &&
        (e.key === "ArrowLeft" || e.key === "ArrowRight") &&
        editorTarget() == null
      ) {
        // ⌘←/⌘→ select the previous / next phrase on the same track, in time
        // order (wraps). With no phrase but one track selected, they select
        // its first or last phrase.
        if (stepSelectedClip(e.key === "ArrowLeft" ? -1 : 1)) e.preventDefault();
      } else if (
        e.altKey &&
        !mod &&
        (e.key === "ArrowLeft" || e.key === "ArrowRight")
      ) {
        // Alt+←/→ — jump to the previous / next marker (or bar 0).
        if (editorTarget() == null) {
          e.preventDefault();
          handleJumpToAdjacentMarker(e.key === "ArrowLeft" ? -1 : 1);
        }
      } else if (
        !mod &&
        (e.key === "ArrowLeft" ||
          e.key === "ArrowRight" ||
          e.key === "ArrowUp" ||
          e.key === "ArrowDown")
      ) {
        // Arrows nudge the arrangement selection (the piano roll owns them
        // while it's open).
        if (editorTarget() == null && selectedClipIds().size > 0) {
          e.preventDefault();
          const step = clipSnapBars() > 0 ? clipSnapBars() : 1;
          if (e.key === "ArrowLeft") handleNudgeClips(-step, 0);
          else if (e.key === "ArrowRight") handleNudgeClips(step, 0);
          else if (e.key === "ArrowUp") handleNudgeClips(0, -1);
          else handleNudgeClips(0, 1);
        }
      } else if (!mod && /^[0-9]$/.test(e.key)) {
        // 1..9 jump to the Nth marker (in bar order); 0 jumps to the 10th.
        // The piano roll owns the screen when it's open; skip there.
        if (editorTarget() == null) {
          e.preventDefault();
          handleJumpToMarker(e.key === "0" ? 10 : Number(e.key));
        }
      } else if (!mod && e.key === "F2") {
        // Rename the sole selected clip — or, if no clip is selected, the
        // sole selected track. (Piano roll owns clip name editing inline.)
        if (editorTarget() == null && soleSelectedClipId() != null) {
          e.preventDefault();
          void handleRenameClip(soleSelectedClipId()!);
        } else if (editorTarget() == null && selectedTrackIds().size === 1) {
          e.preventDefault();
          const [id] = selectedTrackIds();
          const t = session()?.tracks.find((t) => t.id === id);
          if (t) {
            const songId = workspace.activeSongId();
            const next = await enterText({ title: "Rename track", label: "Track name", value: t.name, submitLabel: "Rename",
              validate: (value) => value.trim() ? null : "Enter a track name." });
            if (workspace.activeSongId() !== songId) return;
            if (next != null && next.trim() !== "") handleRenameTrack(t.id, next.trim());
          }
        }
      } else if (!mod && e.shiftKey && (e.key === "i" || e.key === "I")) {
        // Shift-I — set the loop region's IN point to the playhead. With no
        // region yet, drop a fresh 1-bar region starting at the playhead.
        if (editorTarget() == null) {
          e.preventDefault();
          const cur = transport.positionBeats(songTiming());
          const r = transport.loopRegion();
          const bpb = beatsPerBar();
          if (r) {
            const newStart = Math.max(0, cur);
            const newEnd = newStart >= r[1] ? newStart + bpb : r[1];
            void setSongLoop(newStart, newEnd);
          } else {
            void setSongLoop(Math.max(0, cur), Math.max(0, cur) + bpb);
          }
          if (!transport.loopEnabled()) void toggleSongLoop();
        }
      } else if (!mod && e.shiftKey && (e.key === "o" || e.key === "O")) {
        // Shift-O — set the loop region's OUT point to the playhead. With no
        // region yet, drop a fresh region ending at the playhead, starting
        // one bar earlier (clamped at 0).
        if (editorTarget() == null) {
          e.preventDefault();
          const cur = transport.positionBeats(songTiming());
          const r = transport.loopRegion();
          const bpb = beatsPerBar();
          if (r) {
            const newEnd = Math.max(0, cur);
            const newStart = newEnd <= r[0] ? Math.max(0, newEnd - bpb) : r[0];
            if (newEnd > newStart) void setSongLoop(newStart, newEnd);
          } else {
            const end = Math.max(bpb, cur);
            void setSongLoop(Math.max(0, end - bpb), end);
          }
          if (!transport.loopEnabled()) void toggleSongLoop();
        }
      } else if (!mod && e.shiftKey && (e.key === "l" || e.key === "L")) {
        // Shift-L — set the loop region to span the currently selected clips
        // (and enable looping). Falls back to the plain "L toggle" when there's
        // no clip selection, so the gesture is never a no-op.
        if (editorTarget() == null) {
          e.preventDefault();
          if (selectedClipIds().size > 0) handleLoopSelection();
          else toggleSongLoop();
        }
      } else if (!mod && (e.key === "l" || e.key === "L")) {
        e.preventDefault();
        toggleSongLoop();
      } else if (!mod && (e.key === "f" || e.key === "F")) {
        // F — zoom horizontally to fit the whole arrangement (last clip + 1 bar).
        // With the note editor open, F fits the pane last pressed in.
        if (editorTarget() == null || songHasFocus()) {
          e.preventDefault();
          zoomToFit();
        }
      } else if (!mod && (e.key === "c" || e.key === "C")) {
        // C — recentre the arrangement viewport on the playhead. Useful when
        // follow-playhead is off and the playhead has scrolled off-screen.
        // ⌘C is the copy shortcut and is handled above.
        if (editorTarget() == null && arrangementScrollEl) {
          e.preventDefault();
          const playheadPx = transport.positionBeats(songTiming()) * pixelsPerBeat();
          const TRACK_HEADER_WIDTH = 200;
          const visW = arrangementScrollEl.clientWidth - TRACK_HEADER_WIDTH;
          arrangementScrollEl.scrollLeft = Math.max(0, playheadPx - visW / 2);
        }
      } else if (!mod && !e.shiftKey && (e.key === "z" || e.key === "Z")) {
        // Z — zoom horizontally to fit the current selection (clips or, if
        // none, tracks' clips). Falls back to "fit all" when nothing useful
        // is selected, so the gesture is never a no-op. ⌘Z (undo) is handled
        // separately above.
        if (editorTarget() == null) {
          e.preventDefault();
          zoomToSelection();
        }
      } else if (mod && e.shiftKey && (e.key === "m" || e.key === "M")) {
        // Cmd/Ctrl-Shift-M — toggle the master mute (sprint 367). Plain M is
        // context-sensitive (clip/track mute), Shift-M toggles the mixer
        // overlay; Cmd-Shift-M is the "all-the-way silence" master mute
        // chord, reachable from any view.
        if (editorTarget() == null) {
          e.preventDefault();
          setSession((cur) =>
            cur ? { ...cur, master_muted: !cur.master_muted } : cur,
          );
        }
      } else if (!mod && e.shiftKey && (e.key === "m" || e.key === "M")) {
        // Shift-M — unconditionally toggle the mixer overlay. Plain M is
        // context-sensitive (mutes clips / tracks when there's a selection),
        // so Shift-M is the "always toggle mixer" escape hatch.
        if (editorTarget() == null) {
          e.preventDefault();
          setShowMixer((v) => !v);
        }
      } else if (!mod && !e.shiftKey && (e.key === "m" || e.key === "M")) {
        // M precedence (piano roll closed):
        //   clips selected  → toggle their muted flag (intent fan-out)
        //   tracks selected → toggle their muted flag
        //   neither         → toggle the mixer overlay
        if (editorTarget() == null) {
          e.preventDefault();
          if (selectedClipIds().size > 0) {
            const s = session();
            if (!s) return;
            const sel = selectedClipIds();
            const anyMuted = s.tracks
              .flatMap((t) => t.clips)
              .some((c) => sel.has(c.id) && !!c.muted);
            patchSelectedClips(() => ({ muted: !anyMuted }));
          } else if (selectedTrackIds().size > 0) {
            const s = session();
            if (!s) return;
            const sel = selectedTrackIds();
            const anyMuted = s.tracks.some((t) => sel.has(t.id) && !!t.muted);
            patchTracks(sel, () => ({ muted: !anyMuted }));
          } else {
            setShowMixer((v) => !v);
          }
        }
      } else if (!mod && (e.key === "," || e.key === ".")) {
        // , / . — nudge the playhead one bar earlier / later. Negative ends
        // clamp to bar 0; the engine handles past-end on its own.
        if (editorTarget() == null) {
          e.preventDefault();
          const cur = transport.positionBeats(songTiming());
          const dir = e.key === "," ? -1 : 1;
          const next = Math.max(0, cur + dir * beatsPerBar());
          void transport.seek(next, songTiming());
        }
      } else if (!mod && e.shiftKey && (e.key === "b" || e.key === "B")) {
        // Shift-B — toggle the browser sidebar. Lets the keyboardist open the
        // instrument/effect library without reaching for the header button.
        // Plain B is reserved for "add marker" below, so the shift modifier
        // disambiguates "browser" from "bar marker".
        if (editorTarget() == null) {
          e.preventDefault();
          toggleBrowserSidebar();
        }
      } else if (!mod && !e.shiftKey && (e.key === "b" || e.key === "B")) {
        // B — add a marker at the playhead's current bar (closest preceding
        // bar boundary). Standard arrangement-navigation gesture.
        if (editorTarget() == null) {
          e.preventDefault();
          const bar = Math.floor(transport.positionBeats(songTiming()) / beatsPerBar());
          handleAddMarker(bar);
        }
      } else if (!mod && e.shiftKey && (e.key === "p" || e.key === "P")) {
        // Shift-P — show or hide the patch canvas. Plain P pauses.
        if (editorTarget() == null) {
          e.preventDefault();
          setShowPatch((v) => !v);
        }
      } else if (!mod && (e.key === "p" || e.key === "P")) {
        // P — pause / resume the target without rewinding, as the pause
        // button does. Space toggles play↔stop (with a rewind on stop). ⌘P
        // opens project info and is handled separately above. In an editor, P
        // plays a note.
        if (editorTarget() == null) {
          e.preventDefault();
          void playback.pauseOrResume();
        }
      } else if (!mod && !e.shiftKey && (e.key === "a" || e.key === "A")) {
        // A — "audition" the selected clip: stop, seek to its start, play.
        // With a multi-clip selection, audition the earliest one. With no
        // selection it's a no-op (don't surprise the user by playing). ⌘A is
        // handled above (select-all). The piano roll owns A while open.
        if (editorTarget() == null && selectedClipIds().size > 0) {
          e.preventDefault();
          const s = session();
          if (!s) return;
          const ids = selectedClipIds();
          const sel = s.tracks.flatMap((t) => t.clips).filter((c) => ids.has(c.id));
          if (sel.length === 0) return;
          const earliest = sel.reduce((m, c) => (c.start_bars < m.start_bars ? c : m));
          void playActiveSong(earliest.start_bars * beatsPerBar());
        }
      } else if (!mod && (e.key === "[" || e.key === "]")) {
        // [ / ] — seek the playhead to the selected clip's start / end. With
        // a multi-clip selection, [ uses the earliest start and ] uses the
        // latest end, so the gesture frames the whole selection's span.
        // Mirrors FL Studio's clip-edge navigation; complements ←/→ (nudge)
        // and , / . (bar-step playhead).
        if (editorTarget() == null && selectedClipIds().size > 0) {
          e.preventDefault();
          const s = session();
          if (!s) return;
          const ids = selectedClipIds();
          const sel = s.tracks.flatMap((t) => t.clips).filter((c) => ids.has(c.id));
          if (sel.length === 0) return;
          const bpb = beatsPerBar();
          const targetBeats = e.key === "["
            ? Math.min(...sel.map((c) => c.start_bars)) * bpb
            : Math.max(...sel.map((c) => c.start_bars + c.length_bars)) * bpb;
          void transport.seek(Math.max(0, targetBeats), songTiming());
        }
      } else if (!mod && (e.key === "Home" || e.key === "r" || e.key === "R")) {
        // Home / R — rewind to bar 0. The "R" alias is a nod to FL's
        // rewind-the-tape gesture; useful when the Home key isn't on the
        // primary cluster of a small / TKL keyboard.
        if (editorTarget() == null) {
          e.preventDefault();
          void transport.seek(0, songTiming());
        }
      } else if (!mod && e.key === "End") {
        // End — seek to the last clip's right edge (or bar 0 if empty).
        if (editorTarget() == null) {
          e.preventDefault();
          const s = session();
          const lastBars = s
            ? s.tracks.flatMap((t) => t.clips).reduce((m, c) => Math.max(m, c.start_bars + c.length_bars), 0)
            : 0;
          void transport.seek(lastBars * beatsPerBar(), songTiming());
        }
      } else if (!mod && (e.key === "s" || e.key === "S")) {
        // S — solo selected tracks (intent fan-out). No clip-level solo, so
        // a clip selection just falls through. ⌘S (save) is handled above.
        if (editorTarget() == null && selectedTrackIds().size > 0) {
          e.preventDefault();
          const s = session();
          if (!s) return;
          const sel = selectedTrackIds();
          const anySoloed = s.tracks.some((t) => sel.has(t.id) && !!t.solo);
          patchTracks(sel, () => ({ solo: !anySoloed }));
        }
      } else if (!mod && (e.key === "t" || e.key === "T") && editorTarget() == null) {
        // T — tap tempo. Multiple taps set the BPM (same algorithm as the
        // transport bar's TAP button). Lets a keyboardist nail tempo without
        // reaching for the mouse. Taps older than 2s are dropped (a fresh
        // count-off restarts the rolling average).
        e.preventDefault();
        tapTempo();
        return;
      } else if (!mod && (e.key === "k" || e.key === "K") && editorTarget() == null) {
        // K — toggle metronome (matches Logic Pro's "Click" shortcut).
        e.preventDefault();
        const s = session();
        if (s) void playback.toggleMetronome();
      } else if (!mod && (e.key === "n" || e.key === "N") && editorTarget() == null) {
        // N — toggle follow-playhead (auto-scroll the arrangement during
        // playback). 'N' for 'follow' is a stretch; using N to leave M / F /
        // L for things already bound. Documented in the shortcuts overlay.
        e.preventDefault();
        setFollowPlayhead((v) => !v);
      } else if (!mod && (e.key === "g" || e.key === "G") && editorTarget() == null) {
        // G — goto bar: prompt for a 1-based bar (or bar.beat) and seek.
        // Mirrors the click-position-to-edit gesture in the transport bar
        // for keyboard navigators.
        e.preventDefault();
        const s = session();
        if (!s) return;
        const songId = workspace.activeSongId();
        const bpb = s.time_signature[0];
        const raw = await enterText({ title: "Go to bar", label: "Bar or bar.beat", placeholder: "5 or 5.2", submitLabel: "Go",
          validate: (value) => parseBarPosition(value, bpb) == null ? "Enter a bar like 5, or a bar and beat like 5.2." : null });
        if (workspace.activeSongId() !== songId) return;
        if (raw == null) return;
        const beats = parseBarPosition(raw, bpb);
        if (beats == null) return;
        void transport.seek(beats, songTiming());
      } else if (!mod && e.key === "Enter" && editorTarget() == null && selectedClipIds().size === 1) {
        // Enter on a single-selected clip → open it in the piano roll.
        // Mirrors the double-click gesture for keyboard navigators (and
        // pairs with ⌘←/⌘→, which step through a track's clips).
        e.preventDefault();
        const id = selectedClipIds().values().next().value as number;
        setEditorTarget(clipEditorTarget(id));
      } else if (!mod && e.key === "Enter" && editorTarget() == null && selectedClipIds().size === 0 && selectedTrackIds().size === 1) {
        // Enter with just a track selected → open the earliest clip on it.
        // Lets the keyboard navigator drill in without first picking a clip.
        // No-op when the track has no clips, so the gesture is never a
        // surprise (instead of silently picking an arbitrary one).
        const s = session();
        if (!s) return;
        const tid = selectedTrackIds().values().next().value as number;
        const track = s.tracks.find((t) => t.id === tid);
        if (!track || track.clips.length === 0) return;
        e.preventDefault();
        const [earliest] = [...track.clips].sort(
          (a, b) => a.start_bars - b.start_bars || a.id - b.id,
        );
        if (!earliest) return;
        selectClips([earliest.id]);
        setEditorTarget(clipEditorTarget(earliest.id));
      } else if (!mod && (e.key === "q" || e.key === "Q" || (e.altKey && e.code === "KeyQ")) && editorTarget() == null && selectedClipIds().size > 0) {
        // With Alt held, macOS types a symbol for Q ("•" on a Norwegian layout,
        // "œ" on a US one), so Alt-Q is matched by its key position.
        // Q — quantize selected clip(s) to 1/8 (the most common groove
        // granularity in pop / electronic / hip-hop). Shift-Q = 1/16, Alt-Q
        // = 1/4. We keep this single-key (no modifier) because clips are
        // the most touched object in the arrangement and a quick re-grid
        // is the canonical Ableton/FL gesture.
        e.preventDefault();
        const div = e.shiftKey ? 4 : e.altKey ? 1 : 2;
        handleQuantizeSelectedClips(div);
      } else if (!mod && e.key === "?") {
        e.preventDefault();
        setShowShortcuts((v) => !v);
      }
    }

    const handler = asHandler(handleWindowKeyDown);
    window.addEventListener("keydown", handler);
    onUnmount(() => window.removeEventListener("keydown", handler));
  }

  onMount(() => { void startUp(); });

  /** Select the next (1) or previous (-1) phrase on the selected phrase's
   *  track, or the first / last phrase of the one selected track. Returns
   *  whether it selected one. */
  function stepSelectedClip(direction: 1 | -1): boolean {
    const s = session();
    if (!s) return false;
    const clipSel = selectedClipIds();
    let trackId: number | null = null;
    let currentClipId: number | null = null;
    if (clipSel.size === 1) {
      currentClipId = clipSel.values().next().value as number;
      const owning = s.tracks.find((t) => t.clips.some((c) => c.id === currentClipId));
      trackId = owning?.id ?? null;
    } else if (clipSel.size === 0 && selectedTrackIds().size === 1) {
      trackId = selectedTrackIds().values().next().value as number;
    }
    if (trackId == null) return false;
    const track = s.tracks.find((t) => t.id === trackId);
    if (!track || track.clips.length === 0) return false;
    const sorted = [...track.clips].sort(
      (a, b) => a.start_bars - b.start_bars || a.id - b.id,
    );
    const i = currentClipId == null ? -1 : sorted.findIndex((c) => c.id === currentClipId);
    const nextIdx = i < 0
      ? (direction === 1 ? 0 : sorted.length - 1)
      : (i + direction + sorted.length) % sorted.length;
    const next = sorted[nextIdx];
    if (!next) return false;
    selectClips([next.id]);
    return true;
  }

  const beatsPerBar = createMemo(() => session()?.time_signature[0] ?? 4);
  const bpm = createMemo(() => session()?.bpm ?? 120);
  /** Where the beats of the active song fall in time: its tempo, tempo
   *  changes and meter. The transport reads and moves the playhead with it. */
  const songTiming = createMemo<SongTiming>(() => {
    const current = session();
    return { bpm: bpm(), time_signature: current?.time_signature ?? [4, 4], tempo_changes: current?.tempo_changes };
  }, { bpm: 120, time_signature: [4, 4] }, { equals: sameTiming });

  // --- Automation recording (sprint 577) -----------------------------------
  // "Automation write" arms live-gesture capture. When armed AND the transport
  // is playing, dragging an automatable control (track vol/pan, master vol/pan)
  // records timestamped (beat, value) samples; on gesture end they're thinned
  // and spliced into that param's automation curve (touch-write only — no
  // latch/read modes). OFF by default: dragging then behaves exactly as before.
  const [autoWrite, setAutoWrite] = createSignal(false);
  // True while a gesture would actually be captured — drives the red UI accent.
  const autoWriteActive = createMemo(() => autoWrite() && transport.state() === "playing");

  type AutoRecTarget =
    | { kind: "track-vol"; trackId: number }
    | { kind: "track-pan"; trackId: number }
    | { kind: "master-vol" }
    | { kind: "master-pan" };
  const autoTargetKey = (t: AutoRecTarget): string =>
    t.kind === "track-vol" || t.kind === "track-pan" ? `${t.kind}:${t.trackId}` : t.kind;
  // Tolerance (in value units) for post-gesture thinning, per parameter family.
  const autoTolerance = (t: AutoRecTarget): number =>
    t.kind === "track-pan" || t.kind === "master-pan" ? 0.02 : 0.015;

  let autoRecGesture: { key: string; target: AutoRecTarget; samples: RecSample[] } | null = null;
  let autoRecIdleTimer: ReturnType<typeof setTimeout> | undefined;

  /** Read the current curve for a recording target (empty if none yet). */
  function autoExistingPoints(t: AutoRecTarget): AutoPoint[] {
    const s = session();
    if (!s) return [];
    if (t.kind === "master-vol") return s.master_automation?.volume ?? [];
    if (t.kind === "master-pan") return s.master_automation?.pan ?? [];
    const track = s.tracks.find((tr) => tr.id === t.trackId);
    return track?.automation?.[t.kind === "track-vol" ? "volume" : "pan"] ?? [];
  }

  /** Thin the gesture and write it into the target's curve, then clear it. */
  function finalizeAutoGesture() {
    if (autoRecIdleTimer !== undefined) {
      clearTimeout(autoRecIdleTimer);
      autoRecIdleTimer = undefined;
    }
    const g = autoRecGesture;
    autoRecGesture = null;
    if (!g || g.samples.length === 0) return;
    const next = recordIntoCurve(autoExistingPoints(g.target), g.samples, autoTolerance(g.target));
    switch (g.target.kind) {
      case "track-vol":
        handleChangeAutomation(g.target.trackId, "volume", next);
        break;
      case "track-pan":
        handleChangeAutomation(g.target.trackId, "pan", next);
        break;
      case "master-vol":
        history.beginTransaction();
        handleSetMasterVolumeCurve(next);
        break;
      case "master-pan":
        history.beginTransaction();
        handleSetMasterPanCurve(next);
        break;
    }
  }

  /** Capture one control reading during an armed, playing gesture. A no-op when
   *  disarmed or stopped, so callers can invoke it unconditionally. */
  function recordAutoSample(target: AutoRecTarget, value: number) {
    if (!autoWriteActive()) return;
    const key = autoTargetKey(target);
    if (!autoRecGesture || autoRecGesture.key !== key) {
      finalizeAutoGesture();
      autoRecGesture = { key, target, samples: [] };
    }
    autoRecGesture.samples.push({ beat: transport.positionBeats(songTiming()), value });
    // Pointer-up is the real gesture end; this idle timer is a safety net for
    // native <input> sliders whose pointer-up we don't observe directly.
    if (autoRecIdleTimer !== undefined) clearTimeout(autoRecIdleTimer);
    autoRecIdleTimer = setTimeout(finalizeAutoGesture, 350);
  }

  /** Toggle the transport's automation-write arm; finalize any live gesture. */
  function toggleAutoWrite() {
    finalizeAutoGesture();
    setAutoWrite((v) => !v);
  }

  onMount(() => {
    // A pointer-up anywhere ends the current write gesture.
    window.addEventListener("pointerup", finalizeAutoGesture);
    onCleanup(() => window.removeEventListener("pointerup", finalizeAutoGesture));
  });
  // Stopping / pausing the transport ends any in-flight gesture too.
  createEffect(() => {
    if (transport.state() !== "playing") finalizeAutoGesture();
  });
  const masterVolume = createMemo(() => session()?.master_volume ?? 1.0);
  const swing = createMemo(() => session()?.swing ?? 0);
  const markers = createMemo(() => session()?.markers ?? []);
  const totalBeats = createMemo(() => {
    const s = session();
    return s ? sessionLengthBeats(s) : 0;
  });
  /** The length the transport shows: the phrase or clip the phrase player
   *  plays, the phrase targeted by Space, else the song. */
  const transportTotalBeats = createMemo(() => {
    if (phrasePlayback.active() != null) return phrasePlayback.lengthBeats();
    const target = playbackTarget(), current = session();
    const clip = target?.kind === "phrase" && current ? phraseEditorClip(current, target.id) : undefined;
    return clip && current ? clip.length_bars * current.time_signature[0] : totalBeats();
  });

  /** Resolve a track's display colour: the track's own override, else the
   *  positional auto-colour. Shared by the piano roll, mixer, library, and
   *  effect-rack overlays. (Arrangement has its own local copy that reads
   *  `props.session.tracks` for the same reason.) */
  function resolveTrackColor(trackIdx: number): string {
    const t = session()?.tracks[trackIdx];
    return t?.color ?? TRACK_COLORS[Math.max(0, trackIdx) % TRACK_COLORS.length] ?? TRACK_COLORS[0];
  }

  function canReplaceProject(): boolean {
    if (songNavigation.isTransitioning()) return false;
    if (sourceApplyBusy) { showToast("Source changes are being applied", "warn"); return false; }
    if (recording() || countingIn()) {
      showToast("Stop or cancel the active recording first", "warn", 4500);
      return false;
    }
    return true;
  }

  /** Ask before `action` replaces the project and loses unsaved work. The
   *  dialog does not block the app, so the checks run again after it closes. */
  async function confirmDiscard(action: string): Promise<boolean> {
    if (!canReplaceProject()) return false;
    const projectDirty = history.isDirty();
    const sourceDirty = sourceDraftState() != null;
    const recoveredAudio = recordingRecovery() != null;
    const work = [
      projectDirty ? "unsaved project changes" : null,
      sourceDirty ? "an unapplied source draft" : null,
      recoveredAudio ? "a recoverable microphone take" : null,
    ].filter((item): item is string => item != null);
    if (work.length === 0) return true;
    const summary =
      work.length === 1
        ? work[0]
        : `${work.slice(0, -1).join(", ")} and ${work[work.length - 1]}`;
    const discard = await confirmAction({
      title: `${action} without saving?`,
      message: `You'll lose ${summary}.`,
      confirmLabel: "Discard",
    });
    return discard && canReplaceProject();
  }

  async function discardWorkingRecovery() {
    setSourceDraftState(null);
    setRecordingRecovery(null);
    try {
      await recoveryWriter.clear();
    } catch (error) {
      showToast(
        `Couldn't clear the old recovery copy: ${String(error)}`,
        "error",
        6000,
      );
    }
  }

  async function markSavedAndReconcileRecovery(
    savedProject: ProjectDocument,
    path: string,
  ) {
    workspace.markSaved(savedProject);
    const sourceDraft = sourceDraftState();
    const recordingDraft = recordingRecovery();
    try {
      if (!history.isDirty() && sourceDraft == null && recordingDraft == null) {
        await recoveryWriter.clear();
        return;
      }
      recoveryWriter.schedule(
        recoveryDraft(projectSnapshot(), path, sourceDraft, Date.now(), recordingDraft, workspace.activeSongId()!),
      );
      await recoveryWriter.flush();
    } catch (error) {
      showToast(
        `Project saved, but unfinished-work recovery failed: ${String(error)}`,
        "error",
        6000,
      );
    }
  }

  async function handleSourceApplyAndPlay(draft: string): Promise<string> {
    if (recording() || countingIn()) {
      throw new Error("Stop or cancel recording before applying source changes");
    }
    const current = session();
    if (!current) throw new Error("No project is loaded");

    // A synced source pane doubles as the fastest way to hear the current
    // program. Do not manufacture a history entry when nothing changed.
    if (draft === emitted() && !sourceLoading() && !sourceLoadError()) {
      await playActiveSong();
      return draft;
    }

    // Evaluation returns only after parse, import, canonical emit, and native
    // graph construction all succeed. Until then the last valid Session and
    // playback remain untouched.
    sourceApplyBusy = true;
    const targetSongId = workspace.activeSongId()!;
    try {
    const next = await evaluateLaceSource(draft, projectDir(projectPath()));
    const canonical = await emitLaceSource(next);
    history.beginTransaction();
    setSelectedPhraseId(null);
    workspace.editProject((project) => importSongSession(project, targetSongId, next));
    setEmitted(canonical);
    clearClipSelection();
    clearTrackSelection();
    setPanelSubject(null);
    setMotionTarget(null);
    setMacroPanelTrackId(null);
    setEditorTarget(null);
    restoreLoopFromSession(session()!);
    await playActiveSong();
    return canonical;
    } finally { sourceApplyBusy = false; }
  }

  async function handleNew() {
    if (!(await confirmDiscard("Start a new project"))) return;
    const fresh = await newProject();
    await discardWorkingRecovery();
    setSelectedPhraseId(null);
    setEditorTarget(null);
    playback.stopAuditions();
    playback.chooseTarget(null);
    canvasStoragePath = null;
    history.resetSession(fresh);
    restoreCanvasView(null);
    setProjectPath(null);
    setEmitted("");
    clearClipSelection();
    clearTrackSelection();
    setPanelSubject(null);
    setMotionTarget(null);
    setEditorTarget(null);
    setShowBrowser(false);
    setShowMixer(false); setShowPatch(false);
    setShowSource(false);
    await playback.stopAll();
    restoreLoopFromSession(fresh);
  }

  async function handleOpenDemo() {
    if (!(await confirmDiscard("Open the Copper Sunrise demo"))) return;
    const demo = await demoProject();
    await discardWorkingRecovery();
    setSelectedPhraseId(null);
    setEditorTarget(null);
    playback.stopAuditions();
    playback.chooseTarget(null);
    canvasStoragePath = null;
    history.resetSession(demo);
    restoreCanvasView(null);
    setProjectPath(null);
    setEmitted("");
    clearClipSelection();
    clearTrackSelection();
    setPanelSubject(null);
    setMotionTarget(null);
    setEditorTarget(null);
    setShowBrowser(false);
    setShowMixer(false); setShowPatch(false);
    setShowSource(false);
    await playback.stopAll();
    restoreLoopFromSession(demo);
  }

  async function handleOpen() {
    const result = await openProject().catch((e) => {
      showToast(`Couldn't open the file.${failureReason(e)}`, "error", 6000);
      return null;
    });
    if (!result) return;
    if (!(await confirmDiscard("Open another project"))) return;
    await discardWorkingRecovery();
    setSelectedPhraseId(null);
    setEditorTarget(null);
    playback.stopAuditions();
    playback.chooseTarget(null);
    clearPanelSound();
    canvasStoragePath = null;
    workspace.resetProject(result.project);
    setProjectPath(result.path);
    restoreCanvasView(result.path);
    void checkMissingFiles();
    setEmitted("");
    clearClipSelection();
    clearTrackSelection();
    setPanelSubject(null);
    setMotionTarget(null);
    setShowSource(false);
    await playback.stopAll();
    restoreLoopFromSession(session()!);
    if (result.path) {
      const next = await pushRecent(result.path);
      if (next) setRecents(next);
    }
  }

  /** Open a project from the recents list (no file dialog). The path is
   *  re-pushed to the front on success so the recents list stays MRU-ordered. */
  async function handleOpenRecent(path: string) {
    if (!(await confirmDiscard("Open another project"))) return;
    try {
      const result = await openProjectAt(path);
      await recoveryWriter.clear();
      setSelectedPhraseId(null);
      setEditorTarget(null);
      playback.stopAuditions();
      playback.chooseTarget(null);
      clearPanelSound();
      canvasStoragePath = null;
      workspace.resetProject(result.project);
      setProjectPath(result.path);
      restoreCanvasView(result.path);
      void checkMissingFiles();
      setEmitted("");
      setSourceDraftState(null);
      setRecordingRecovery(null);
      clearClipSelection();
      clearTrackSelection();
      setPanelSubject(null);
      setMotionTarget(null);
      setShowSource(false);
      await playback.stopAll();
      restoreLoopFromSession(session()!);
      const next = await pushRecent(result.path);
      if (next) setRecents(next);
    } catch (e) {
      showToast(`Couldn't open ${path}.${failureReason(e)}`, "error", 6000);
    }
  }

  async function handleSave() {
    const cur = session();
    if (!cur) return;
    // Fold the transport's current loop bracket into the snapshot we write
    // to disk (sprint 319 — was previously a transport-only signal that
    // got dropped on save).
    const s = captureProjectForSave();
    const known = projectPath();
    const path = await saveOrReport(known, async () => {
      if (!known) return (await saveProjectAs(s, projectName()))?.path ?? null;
      await saveProjectTo(s, known);
      return known;
    });
    if (path) await finishSave(s, path);
  }

  async function handleSaveAs() {
    const cur = session();
    if (!cur) return;
    const s = captureProjectForSave();
    const path = await saveOrReport(null, async () => (await saveProjectAs(s, projectName()))?.path ?? null);
    if (path) await finishSave(s, path);
  }

  async function finishSave(saved: ProjectDocument, path: string) {
    if (path !== projectPath()) {
      canvasStoragePath = path;
      saveCanvasView(path, canvasView());
    }
    setProjectPath(path);
    status.flash(`saved ${fileName(path)}`);
    await markSavedAndReconcileRecovery(saved, path);
    const next = await pushRecent(path);
    if (next) setRecents(next);
  }

  /** Opens the export dialog. It picks the range, format and loudness. */
  function handleBounce() {
    if (session()) setShowExport(true);
  }

  async function handleExportMidi() {
    const s = session();
    if (!s) return;
    try {
      const result = await exportMidi(s, projectName());
      if (result) status.flash(`exported ${fileName(result.path)}`);
    } catch (e) {
      reportExportFailure("the MIDI file", e);
    }
  }

  /** Bounce a single track's stem to a user-chosen WAV. Same isolation logic
   *  as `export_stems` (mute/solo cleared, group_id stripped), but only for
   *  this one track and via a save-dialog so the user names the file. */
  /** Export a single clip's notes to a Standard MIDI File. Builds a clip-only
   *  session (track + bpm + time-sig kept; clip re-anchored to bar 0 so the
   *  exported file starts cleanly) and routes through the existing
   *  `export_midi` Tauri command. Matches Ableton's "Export Clip as MIDI". */
  async function handleExportClipMidi(clipId: number) {
    const s = session();
    if (!s) return;
    const info = findClipAndTrackIndex(s, clipId);
    if (!info) return;
    const trackSrc = info.track;
    const isolated: Session = {
      ...s,
      tracks: [
        {
          ...trackSrc,
          muted: false,
          solo: false,
          group_id: undefined,
          clips: [{ ...info.clip, start_bars: 0 }],
        },
      ],
      master_effects: [],
      loop_region: undefined,
    };
    const ticket = status.begin("exporting…");
    try {
      const result = await exportMidi(isolated, info.clip.name?.trim() || projectName());
      if (result) ticket.finish(`exported ${fileName(result.path)}`);
      else ticket.clear();
    } catch (e) {
      ticket.clear();
      reportExportFailure("the MIDI file", e);
    }
  }

  async function handleBounceTrack(trackId: number) {
    const s = session();
    if (!s) return;
    const t = s.tracks.find((tt) => tt.id === trackId);
    if (!t || t.is_group) return;
    const isolated: Session = {
      ...s,
      tracks: [{ ...t, muted: false, solo: false, group_id: undefined }],
    };
    const ticket = status.begin("rendering…");
    try {
      const result = await bounceToWav(isolated, null, `${projectName()} - ${t.name}`);
      if (result) ticket.finish(`bounced ${fileName(result.path)}`);
      else ticket.clear();
    } catch (e) {
      ticket.clear();
      reportExportFailure(`the stem for ${t.name}`, e);
    }
  }

  async function handleExportStems() {
    const s = session();
    if (!s) return;
    const ticket = status.begin("rendering stems…");
    try {
      const result = await exportStems(s);
      if (result) ticket.finish(`exported ${result.files.length} stem${result.files.length === 1 ? "" : "s"}`);
      else ticket.clear();
    } catch (e) {
      ticket.clear();
      reportExportFailure("the stems", e);
    }
  }

  /** The song panels (motion, source, the A key) play the song they belong
   *  to. They choose it first, so the chip and Play agree. */
  async function playActiveSong(fromBeat?: number) {
    const song = songTarget();
    if (!song || !playback.chooseTarget(song)) return;
    await playback.play(song, fromBeat);
  }

  async function handleSeek(beat: number) {
    await transport.seek(beat, songTiming());
  }

  /** A click on the ruler of an open editor. */
  async function playFromEditorRuler(beat: number) {
    const subject = editorSubject();
    if (subject) await playback.playFromRuler(subject, beat);
  }

  /** Clip click. `additive` (shift-click) toggles the clip in/out of the
   *  selection; a plain click selects only that clip — unless it's already
   *  part of the selection, in which case the selection is kept so the whole
   *  group can be dragged. Also clears the drag-origin cache. */
  function handleSelectClip(clipId: number, additive: boolean) {
    clipDragOrigins = null;
    if (additive) {
      const next = new Set<number>(selectedClipIds());
      if (!next.delete(clipId)) next.add(clipId);
      selectClips(next);
    } else if (!selectedClipIds().has(clipId)) {
      selectClips([clipId]);
    }
  }

  /** Prompt for a new name and apply it to the given clip (or clear the name
   *  back to its "N notes" fallback when the input is empty). Used by both the
   *  arrangement clip context menu and the F2 shortcut. */
  async function handleRenameClip(clipId: number) {
    const s = session();
    if (!s) return;
    const info = findClipAndTrackIndex(s, clipId);
    if (!info) return;
    const current = info.clip.name ?? "";
    const songId = workspace.activeSongId();
    const next = await enterText({ title: "Rename clip", label: "Clip name", value: current, submitLabel: "Rename" });
    if (next == null) return; // cancelled
    if (workspace.activeSongId() !== songId || !session()?.tracks.some((track) => track.clips.some((clip) => clip.id === clipId))) return;
    const trimmed = next.trim();
    history.beginTransaction();
    setSession((cur) =>
      cur
        ? updateClipInSession(cur, clipId, {
            ...info.clip,
            name: trimmed === "" ? undefined : trimmed,
          })
        : cur,
    );
  }

  /** Apply `patch(clip)` (a partial override) to every selected clip in one
   *  undo step. Backs the clip context menu's bulk edits. */
  function patchSelectedClips(patch: (c: Clip) => Partial<Clip>) {
    const ids = selectedClipIds();
    if (ids.size === 0) return;
    history.beginTransaction();
    setSession((s) =>
      s
        ? {
            ...s,
            tracks: s.tracks.map((t) => ({
              ...t,
              clips: t.clips.map((c) => (ids.has(c.id) ? { ...c, ...patch(c) } : c)),
            })),
          }
        : s,
    );
  }

  /** Apply `color` (or clear it back to the track colour) to every selected
   *  clip in one undo step. Called from the clip context menu's swatch row. */
  function handleColorSelectedClips(color: string | undefined) {
    patchSelectedClips(() => ({ color }));
  }

  /** Mute every clip that shares a track with one of the selected clips, but
   *  isn't itself selected — so on each affected track the selection becomes
   *  the only audible clip. Tracks without a selected clip are left alone.
   *  Recovery is `⌘Z` or the per-clip Mute toggles. Mirrors the standard DAW
   *  "isolate" / "solo this region" gesture (no real per-clip solo state). */
  function handleIsolateSelectedClipsOnTrack() {
    const ids = selectedClipIds();
    if (ids.size === 0) return;
    const s = session();
    if (!s) return;
    const affectedTrackIds = new Set<number>();
    for (const t of s.tracks) {
      if (t.clips.some((c) => ids.has(c.id))) affectedTrackIds.add(t.id);
    }
    if (affectedTrackIds.size === 0) return;
    history.beginTransaction();
    setSession((cur) =>
      cur
        ? {
            ...cur,
            tracks: cur.tracks.map((t) =>
              affectedTrackIds.has(t.id)
                ? {
                    ...t,
                    clips: t.clips.map((c) =>
                      ids.has(c.id) ? { ...c, muted: false } : { ...c, muted: true },
                    ),
                  }
                : t,
            ),
          }
        : cur,
    );
  }

  /** Strip every non-note attribute from each selected clip — gain, transpose,
   *  fades, colour, mute, loop, name — back to defaults. Notes survive. The
   *  "fresh start" gesture after experimenting with a clip's settings. */
  function handleResetSelectedClips() {
    const ids = selectedClipIds();
    if (ids.size === 0) return;
    history.beginTransaction();
    setSession((cur) => {
      if (!cur) return cur;
      return {
        ...cur,
        tracks: cur.tracks.map((t) => ({
          ...t,
          clips: t.clips.map((c) => {
            if (!ids.has(c.id)) return c;
            return {
              id: c.id,
              start_bars: c.start_bars,
              length_bars: c.length_bars,
              notes: c.notes,
              // name / muted / transpose / loop / gain / fade_*  / color all dropped.
            };
          }),
        })),
      };
    });
  }

  /** Save the *first* selected clip's notes as a named user pattern. The
   *  pattern's length defaults to the source clip's `length_bars`, rounded up
   *  to a whole bar. Multi-selection: only the earliest-by-track clip is used
   *  — the user picks a name once and gets a single pattern back. */
  async function handleSaveSelectedClipAsPattern() {
    const ids = selectedClipIds();
    if (ids.size === 0) return;
    const s = session();
    if (!s) return;
    const sel = s.tracks.flatMap((t) => t.clips).filter((c) => ids.has(c.id));
    if (sel.length === 0) return;
    const c = sel.reduce((m, cc) => (cc.start_bars < m.start_bars ? cc : m));
    if (c.notes.length === 0) {
      showToast("This clip has no notes to save.", "warn");
      return;
    }
    const suggested = c.name && c.name.length > 0 ? c.name : "Untitled phrase";
    const songId = workspace.activeSongId();
    const name = await enterText({ title: "Save as phrase", label: "Name", value: suggested,
      validate: (value) => value.trim() ? patternNameTaken(userPatterns(), value) : "Enter a name.", submitLabel: "Save" });
    if (workspace.activeSongId() !== songId) return;
    if (name == null || name.trim() === "") return;
    const result = addUserPattern(name, c.notes, c.length_bars);
    if ("error" in result) { showToast(result.error, "warn"); return; }
    setUserPatterns(result.patterns);
  }

  /** Replace every selected clip's notes with the given pattern's notes (the
   *  pattern is stored normalised so this anchors at beat 0 in each clip).
   *  Optionally resize each clip to the pattern's suggested length, so the
   *  pattern doesn't get visually clipped. */
  function handleApplyPatternToSelectedClips(pattern: UserPattern, resize: boolean, targetIds: ReadonlySet<number> = selectedClipIds(), songId = workspace.activeSongId()) {
    if (targetIds.size === 0 || workspace.activeSongId() !== songId) return;
    const ids = new Set(targetIds);
    history.beginTransaction();
    setSession((cur) =>
      cur
        ? {
            ...cur,
            tracks: cur.tracks.map((t) => ({
              ...t,
              clips: t.clips.map((c) => {
                if (!ids.has(c.id)) return c;
                return {
                  ...c,
                  notes: pattern.notes.map((n) => ({ ...n })),
                  length_bars: resize ? pattern.length_bars : c.length_bars,
                };
              }),
            })),
          }
        : cur,
    );
  }

  /** Hard-quantize every note in the selected clips to the nearest 1/divisor
   *  beat boundary (e.g. divisor=4 = sixteenth notes, divisor=1 = quarter
   *  notes, divisor=2 = eighth notes). Note lengths are quantized to the same
   *  grid (min 1/64 beat). Mirrors the piano-roll "Quantize" with strength 1.
   *  Bound to the clip context menu's Quantize submenu. */
  function handleQuantizeSelectedClips(divisor: number) {
    const ids = selectedClipIds();
    if (ids.size === 0) return;
    if (!Number.isFinite(divisor) || divisor <= 0) return;
    const step = 1 / divisor;
    history.beginTransaction();
    setSession((cur) => {
      if (!cur) return cur;
      return {
        ...cur,
        tracks: cur.tracks.map((t) => ({
          ...t,
          clips: t.clips.map((c) => {
            if (!ids.has(c.id)) return c;
            return {
              ...c,
              notes: c.notes.map((n) => ({
                ...n,
                start_beats: Math.max(0, Math.round(n.start_beats / step) * step),
                length_beats: Math.max(1 / 64, Math.round(n.length_beats / step) * step),
              })),
            };
          }),
        })),
      };
    });
  }

  /** For each selected clip, drop notes that start at or past the clip's
   *  end (`length_bars * beats_per_bar`), and shorten any note that extends
   *  past the end down to fit. Useful after dragging a clip shorter — the
   *  hidden tail of notes is destroyed once you commit. (Notes that start
   *  before 0, which can't happen via the UI, are also clamped to 0 so the
   *  invariant holds.) */
  function handleCropSelectedClipsToSpan() {
    const ids = selectedClipIds();
    if (ids.size === 0) return;
    const bpb = beatsPerBar();
    history.beginTransaction();
    setSession((cur) => {
      if (!cur) return cur;
      return {
        ...cur,
        tracks: cur.tracks.map((t) => ({
          ...t,
          clips: t.clips.map((c) => ids.has(c.id) ? cropClipNotesToSpan(c, bpb) : c),
        })),
      };
    });
  }

  /** For each selected clip, set `length_bars` to the smallest whole-bar count
   *  that holds every note's end. A clip with no notes is left alone (a
   *  zero-bar clip would be unusable). Useful inverse of "Crop notes to span"
   *  — the clip shrink-wraps its content. */
  function handleFitSelectedClipsToNotes() {
    const ids = selectedClipIds();
    if (ids.size === 0) return;
    const bpb = beatsPerBar();
    history.beginTransaction();
    setSession((cur) => {
      if (!cur) return cur;
      return {
        ...cur,
        tracks: cur.tracks.map((t) => ({
          ...t,
          clips: t.clips.map((c) => ids.has(c.id) ? fitClipLengthToNotes(c, bpb) : c),
        })),
      };
    });
  }

  /** Move the selected clip(s) onto a brand-new track inserted immediately
   *  after the rightmost source track. The new track inherits the source
   *  track's instrument expression (and channel-strip basics — volume / pan
   *  / fx — copied from the *anchor* clip's track) so the moved clips sound
   *  identical. Source tracks lose the clips. Useful for splitting a part
   *  out for independent processing without losing the channel-strip setup. */
  function handleSendClipsToNewTrack() {
    const ids = selectedClipIds();
    if (ids.size === 0) return;
    const s = session();
    if (!s) return;
    // Anchor = the source track of the first selected clip (in track-order).
    let anchorTrack: Track | null = null;
    let lastSourceIdx = -1;
    s.tracks.forEach((t, i) => {
      const has = t.clips.some((c) => ids.has(c.id));
      if (has) {
        if (!anchorTrack) anchorTrack = t;
        lastSourceIdx = i;
      }
    });
    if (!anchorTrack) return;
    history.beginTransaction();
    setSession((cur) => {
      if (!cur) return cur;
      const trackId = nextId(cur.tracks.map((t) => t.id));
      // Collect clips, strip them from the source tracks.
      const collected: Clip[] = [];
      const trackedSource: Track = anchorTrack!;
      const updatedTracks = cur.tracks.map((t) => {
        if (t.clips.some((c) => ids.has(c.id))) {
          const moved = t.clips.filter((c) => ids.has(c.id));
          collected.push(...moved);
          return { ...t, clips: t.clips.filter((c) => !ids.has(c.id)) };
        }
        return t;
      });
      // Guarantee the anchor source still has at least one clip (the create-
      // clip-via-empty-lane flow expects ≥1 per non-folder track).
      if (!trackedSource.is_group) {
        const idx = updatedTracks.findIndex((t) => t.id === trackedSource.id);
        const anchorTrack = updatedTracks[idx];
        if (anchorTrack && anchorTrack.clips.length === 0) {
          const clipId = nextId(
            updatedTracks.flatMap((t) => t.clips.map((c) => c.id)).concat(collected.map((c) => c.id)),
          );
          updatedTracks[idx] = {
            ...anchorTrack,
            clips: [{ id: clipId, start_bars: 0, length_bars: NEW_PHRASE_BARS, notes: [] }],
          };
        }
      }
      const newTrack: Track = {
        id: trackId,
        name: `${trackedSource.name} (split)`,
        instrument: trackedSource.instrument,
        clips: collected,
        volume: trackedSource.volume,
        pan: trackedSource.pan,
        transpose: trackedSource.transpose,
        effects: trackedSource.effects ? trackedSource.effects.map((fx) => ({ ...fx })) : undefined,
        color: trackedSource.color,
        group_id: trackedSource.group_id,
      };
      const tracks = [...updatedTracks];
      tracks.splice(lastSourceIdx + 1, 0, newTrack);
      return { ...cur, tracks };
    });
    // Keep the selection — the clips are still the same instances, just on a
    // different track now.
  }

  /** Bake each selected clip's per-clip transforms (transpose / gain / loop /
   *  fade_in / fade_out) directly into its notes, then clear the transforms.
   *  After baking the clip plays the same but the note edits are first-class
   *  — useful before applying further edits in the piano roll where the
   *  transforms aren't visible. Muted notes are dropped. */
  function handleBakeSelectedClips() {
    const ids = selectedClipIds();
    if (ids.size === 0) return;
    const bpb = beatsPerBar();
    history.beginTransaction();
    setSession((cur) => {
      if (!cur) return cur;
      return {
        ...cur,
        tracks: cur.tracks.map((t) => ({
          ...t,
          clips: t.clips.map((c) => {
            if (!ids.has(c.id)) return c;
            const baked = effectiveClipNotes(c, bpb);
            return {
              ...c,
              notes: baked,
              transpose: 0,
              gain: 1,
              loop: false,
              fade_in_beats: undefined,
              fade_out_beats: undefined,
            };
          }),
        })),
      };
    });
  }

  /** Match every selected clip's length to the first selected clip's length
   *  (in track-order). Useful when copy-pasting takes that ended up with
   *  jagged lengths — pick one as the reference and the rest snap to it.
   *  Notes are kept as-is (cropping or extending the length doesn't touch
   *  notes; use 'Crop notes to span' separately if you want trimming). */
  function handleMatchSelectedClipLengths() {
    const ids = selectedClipIds();
    if (ids.size < 2) return;
    const s = session();
    if (!s) return;
    let refLen: number | null = null;
    for (const t of s.tracks) {
      for (const c of t.clips) {
        if (ids.has(c.id)) {
          refLen = c.length_bars;
          break;
        }
      }
      if (refLen != null) break;
    }
    if (refLen == null) return;
    const target = refLen;
    history.beginTransaction();
    setSession((cur) => {
      if (!cur) return cur;
      return {
        ...cur,
        tracks: cur.tracks.map((t) => ({
          ...t,
          clips: t.clips.map((c) => (ids.has(c.id) ? { ...c, length_bars: target } : c)),
        })),
      };
    });
  }

  /** Clear every note from the selected clips without deleting the clips
   *  themselves — useful for re-starting a part with the same channel-strip
   *  setup and timing slot. The clip's `transpose` / `gain` / `loop` /
   *  fades / colour / name are kept (only the note array empties). */
  function handleClearSelectedClipNotes() {
    const ids = selectedClipIds();
    if (ids.size === 0) return;
    history.beginTransaction();
    setSession((cur) => {
      if (!cur) return cur;
      return {
        ...cur,
        tracks: cur.tracks.map((t) => ({
          ...t,
          clips: t.clips.map((c) => (ids.has(c.id) ? { ...c, notes: [] } : c)),
        })),
      };
    });
  }

  /** Time-stretch the selected clips' notes so the last note's end aligns
   *  with the clip's span. Pitches and velocities are kept; only the timing
   *  scales. Useful inverse of 'Fit length to notes' — instead of resizing
   *  the clip to its content, this resizes the content to the clip. A clip
   *  with no notes or with notes already filling the span is left alone. */
  function handleStretchSelectedClipNotes() {
    const ids = selectedClipIds();
    if (ids.size === 0) return;
    const bpb = beatsPerBar();
    history.beginTransaction();
    setSession((cur) => {
      if (!cur) return cur;
      return {
        ...cur,
        tracks: cur.tracks.map((t) => ({
          ...t,
          clips: t.clips.map((c) => {
            if (!ids.has(c.id) || c.notes.length === 0) return c;
            const spanBeats = c.length_bars * bpb;
            const contentEnd = c.notes.reduce(
              (m, n) => Math.max(m, n.start_beats + n.length_beats),
              0,
            );
            if (contentEnd <= 1e-9) return c;
            const factor = spanBeats / contentEnd;
            if (Math.abs(factor - 1) < 1e-9) return c;
            return {
              ...c,
              notes: c.notes.map((n) => ({
                ...n,
                start_beats: n.start_beats * factor,
                length_beats: Math.max(1 / 64, n.length_beats * factor),
              })),
            };
          }),
        })),
      };
    });
  }

  /** Apply timing + velocity jitter (≈ piano-roll Humanize) to every note in
   *  the selected clips. Timing jitter is half a 1/16-of-a-beat, velocity is
   *  ±10% — same defaults as the piano-roll Notes popover. Lets the user
   *  humanize several clips in one shot without opening each. */
  function handleHumanizeSelectedClips() {
    const ids = selectedClipIds();
    if (ids.size === 0) return;
    const jitterBeats = (1 / 16) * 0.5; // half a 1/16 beat
    const rand = () => (Math.random() - 0.5) * 2;
    history.beginTransaction();
    setSession((cur) => {
      if (!cur) return cur;
      return {
        ...cur,
        tracks: cur.tracks.map((t) => ({
          ...t,
          clips: t.clips.map((c) => {
            if (!ids.has(c.id)) return c;
            return {
              ...c,
              notes: c.notes.map((n) => ({
                ...n,
                start_beats: Math.max(0, n.start_beats + rand() * jitterBeats),
                velocity: Math.max(0, Math.min(1, n.velocity + rand() * 0.1)),
              })),
            };
          }),
        })),
      };
    });
  }

  /** Snap every note in the selected clips to the nearest in-scale pitch,
   *  using the active piano-roll scale (rootPc + scaleName). A no-op when the
   *  scale is "Chromatic" (every pitch is in scale). Mirrors the piano-roll's
   *  "To scale" tool but acts on whole clips from the arrangement. */
  function handleSnapSelectedClipsToScale() {
    const ids = selectedClipIds();
    if (ids.size === 0) return;
    const scale = scaleByName(scaleName());
    if (!scaleIsActive(scale)) return;
    const root = scaleRootPc();
    history.beginTransaction();
    setSession((cur) => {
      if (!cur) return cur;
      return {
        ...cur,
        tracks: cur.tracks.map((t) => ({
          ...t,
          clips: t.clips.map((c) => {
            if (!ids.has(c.id)) return c;
            return {
              ...c,
              notes: c.notes.map((n) => ({
                ...n,
                pitch: snapPitchToScale(n.pitch, root, scale),
              })),
            };
          }),
        })),
      };
    });
  }

  /** Retrograde each selected clip's notes — mirror their start times within
   *  the clip's beat span. Note lengths / pitches / velocities stay. Mirrors
   *  the piano-roll Reverse but acts per-clip from the arrangement. */
  function handleReverseSelectedClipNotes() {
    const ids = selectedClipIds();
    if (ids.size === 0) return;
    const bpb = beatsPerBar();
    history.beginTransaction();
    setSession((cur) => {
      if (!cur) return cur;
      return {
        ...cur,
        tracks: cur.tracks.map((t) => ({
          ...t,
          clips: t.clips.map((c) => {
            if (!ids.has(c.id)) return c;
            const span = c.length_bars * bpb;
            return {
              ...c,
              notes: c.notes.map((n) => ({
                ...n,
                start_beats: Math.max(0, span - (n.start_beats + n.length_beats)),
              })),
            };
          }),
        })),
      };
    });
  }

  /** Scale every note's length in the selected clips by `factor`. Clamps to
   *  [1/256, the clip's beat span] so a note never vanishes or runs past the
   *  clip. Mirrors the piano-roll Notes popover's Length ×2 / ÷2 but acts on
   *  whole clips from the arrangement, so a quick rhythmic compression
   *  doesn't need a round-trip into the piano roll. */
  function handleScaleSelectedClipNoteLengths(factor: number) {
    const ids = selectedClipIds();
    if (ids.size === 0 || factor <= 0) return;
    const bpb = beatsPerBar();
    history.beginTransaction();
    setSession((cur) => {
      if (!cur) return cur;
      return {
        ...cur,
        tracks: cur.tracks.map((t) => ({
          ...t,
          clips: t.clips.map((c) => {
            if (!ids.has(c.id)) return c;
            const span = c.length_bars * bpb;
            return {
              ...c,
              notes: c.notes.map((n) => ({
                ...n,
                length_beats: Math.max(
                  1 / 256,
                  Math.min(n.length_beats * factor, Math.max(1 / 256, span - n.start_beats)),
                ),
              })),
            };
          }),
        })),
      };
    });
  }

  /** Stagger the selected clips on each track to constant N-bar intervals
   *  from the earliest one's start: clip[i].start = first.start + i * step.
   *  Different from Pack (which uses each clip's own length to compute
   *  intervals) — Stagger uses a fixed step. Useful for laying out an echo
   *  or off-beat pattern. Per-track so the vertical layout is preserved. */
  function handleStaggerSelectedClips(stepBars: number) {
    const ids = selectedClipIds();
    if (ids.size === 0 || stepBars <= 0) return;
    history.beginTransaction();
    setSession((cur) => {
      if (!cur) return cur;
      return {
        ...cur,
        tracks: cur.tracks.map((t) => {
          const targets = t.clips.filter((c) => ids.has(c.id));
          if (targets.length < 2) return t;
          const sorted = [...targets].sort(
            (a, b) => a.start_bars - b.start_bars || a.id - b.id,
          );
          const [firstClip] = sorted;
          if (!firstClip) return t;
          const anchor = firstClip.start_bars;
          const newStart = new Map<number, number>();
          sorted.forEach((c, k) => newStart.set(c.id, anchor + k * stepBars));
          return {
            ...t,
            clips: t.clips.map((c) =>
              newStart.has(c.id) ? { ...c, start_bars: newStart.get(c.id)! } : c,
            ),
          };
        }),
      };
    });
  }

  /** Trim leading silence: shift each selected clip so it starts at its
   *  earliest note. The clip's `start_bars` moves later by the silence
   *  duration; `length_bars` shrinks by the same amount; every note's
   *  `start_beats` is decremented so the played content is identical. No-op
   *  when the clip's first note is already at 0 (or it's a looping clip). */
  function handleTrimLeadingSilence() {
    const ids = selectedClipIds();
    if (ids.size === 0) return;
    const bpb = beatsPerBar();
    history.beginTransaction();
    setSession((cur) => {
      if (!cur) return cur;
      return {
        ...cur,
        tracks: cur.tracks.map((t) => ({
          ...t,
          clips: t.clips.map((c) => ids.has(c.id) ? trimClipLeadingSilence(c, bpb) : c),
        })),
      };
    });
  }

  /** Snap each selected clip's start and length to whole bars (rounded to
   *  the nearest, length clamped to ≥ 1 bar). One-click cleanup after a
   *  free-drag (Alt-drag bypasses snap) has left clips on fractional bar
   *  positions. Notes are untouched — they keep their beat-relative
   *  positions inside the (possibly larger) clip. */
  function handleSnapSelectedClipsToBars() {
    const ids = selectedClipIds();
    if (ids.size === 0) return;
    history.beginTransaction();
    setSession((cur) => {
      if (!cur) return cur;
      return {
        ...cur,
        tracks: cur.tracks.map((t) => ({
          ...t,
          clips: t.clips.map((c) => {
            if (!ids.has(c.id)) return c;
            const start = Math.max(0, Math.round(c.start_bars));
            const length = Math.max(1, Math.round(c.length_bars));
            if (Math.abs(start - c.start_bars) < 1e-9 && Math.abs(length - c.length_bars) < 1e-9)
              return c;
            return { ...c, start_bars: start, length_bars: length };
          }),
        })),
      };
    });
  }

  /** Distribute the selected clips evenly within their span on each track:
   *  the earliest and latest selected clips stay put; every clip in between
   *  is repositioned so the gap to the previous one is uniform. Falls back
   *  to back-to-back packing if the clips wouldn't fit (total clip width
   *  exceeds the span). Operated per-track so a multi-track selection keeps
   *  its vertical layout. */
  function handleDistributeSelectedClipsEvenly() {
    const ids = selectedClipIds();
    if (ids.size === 0) return;
    history.beginTransaction();
    setSession((cur) => {
      if (!cur) return cur;
      return {
        ...cur,
        tracks: cur.tracks.map((t) => {
          const targets = t.clips.filter((c) => ids.has(c.id));
          if (targets.length < 3) return t;
          const sorted = [...targets].sort(
            (a, b) => a.start_bars - b.start_bars || a.id - b.id,
          );
          const first = sorted[0];
          const last = sorted[sorted.length - 1];
          if (!first || !last) return t;
          const span = last.start_bars + last.length_bars - first.start_bars;
          const totalLen = sorted.reduce((m, c) => m + c.length_bars, 0);
          const gapTotal = span - totalLen;
          const gap = Math.max(0, gapTotal / (sorted.length - 1));
          const newStart = new Map<number, number>();
          let cursor = first.start_bars;
          for (const c of sorted) {
            newStart.set(c.id, cursor);
            cursor += c.length_bars + gap;
          }
          return {
            ...t,
            clips: t.clips.map((c) =>
              newStart.has(c.id) ? { ...c, start_bars: newStart.get(c.id)! } : c,
            ),
          };
        }),
      };
    });
  }

  /** Solo every track that contains a selected clip, clear solo on every
   *  other track. Tracks marked `solo_defeat` are skipped (they're already
   *  exempt from the solo system). Lets you go from "I've grabbed these
   *  clips" to "play just these tracks" in one click, without walking up to
   *  the track headers. Recovery is the master strip's "Solo off". */
  function handleSoloSelectionTracks() {
    const ids = selectedClipIds();
    if (ids.size === 0) return;
    const s = session();
    if (!s) return;
    const targetTracks = new Set<number>();
    for (const t of s.tracks) {
      if (t.clips.some((c) => ids.has(c.id))) targetTracks.add(t.id);
    }
    if (targetTracks.size === 0) return;
    history.beginTransaction();
    setSession((cur) =>
      cur
        ? {
            ...cur,
            tracks: cur.tracks.map((t) =>
              t.solo_defeat ? t : { ...t, solo: targetTracks.has(t.id) },
            ),
          }
        : cur,
    );
  }

  /** Pack the selected clips back-to-back on each track they live on. The
   *  earliest selected clip on a track stays put; every later selected clip
   *  on that track is moved to start exactly where the previous one ended
   *  (i.e. zero gap, no overlap). Tracks are processed independently so a
   *  multi-track selection keeps its vertical layout. Length / notes / colour
   *  are untouched — this is purely a horizontal layout fix for "I scattered
   *  these clips and want them tight again". */
  function handlePackSelectedClips() {
    const ids = selectedClipIds();
    if (ids.size === 0) return;
    history.beginTransaction();
    setSession((cur) => {
      if (!cur) return cur;
      return {
        ...cur,
        tracks: cur.tracks.map((t) => {
          const targets = t.clips.filter((c) => ids.has(c.id));
          if (targets.length < 2) return t;
          const sorted = [...targets].sort(
            (a, b) => a.start_bars - b.start_bars || a.id - b.id,
          );
          const newStart = new Map<number, number>();
          const [firstClip] = sorted;
          if (!firstClip) return t;
          let cursor = firstClip.start_bars;
          for (const c of sorted) {
            newStart.set(c.id, cursor);
            cursor = cursor + c.length_bars;
          }
          return {
            ...t,
            clips: t.clips.map((c) =>
              newStart.has(c.id) ? { ...c, start_bars: newStart.get(c.id)! } : c,
            ),
          };
        }),
      };
    });
  }

  /** Move the selected clips to bar 0, preserving inter-clip offsets so the
   *  whole group keeps its relative layout. The earliest clip lands at bar 0;
   *  every other selected clip shifts by the same delta. */
  function handleMoveSelectedClipsToStart() {
    const ids = selectedClipIds();
    if (ids.size === 0) return;
    const s = session();
    if (!s) return;
    const selectedClips = s.tracks.flatMap((t) => t.clips).filter((c) => ids.has(c.id));
    if (selectedClips.length === 0) return;
    const minStart = Math.min(...selectedClips.map((c) => c.start_bars));
    if (Math.abs(minStart) < 1e-9) return;
    history.beginTransaction();
    setSession((cur) =>
      cur
        ? {
            ...cur,
            tracks: cur.tracks.map((t) => ({
              ...t,
              clips: t.clips.map((c) =>
                ids.has(c.id) ? { ...c, start_bars: Math.max(0, c.start_bars - minStart) } : c,
              ),
            })),
          }
        : cur,
    );
  }

  /** Set the loop region to span every selected clip (earliest start →
   *  latest end), and enable looping if it wasn't on. No-op without a clip
   *  selection. Bound to Shift-L and the clip context menu's "Loop selection". */
  function handleLoopSelection() {
    const ids = selectedClipIds();
    if (ids.size === 0) return;
    const s = session();
    if (!s) return;
    const sel = s.tracks.flatMap((t) => t.clips).filter((c) => ids.has(c.id));
    if (sel.length === 0) return;
    const bpb = beatsPerBar();
    const startBeat = Math.min(...sel.map((c) => c.start_bars)) * bpb;
    const endBeat = Math.max(...sel.map((c) => c.start_bars + c.length_bars)) * bpb;
    if (endBeat <= startBeat) return;
    void setSongLoop(startBeat, endBeat);
    if (!transport.loopEnabled()) void toggleSongLoop();
  }

  /** Give an audio clip new audio and size it to what that audio plays. */
  function setClipAudioSized(clipId: number, audio: string) {
    const s = session();
    if (!s) return;
    const take = clipDurationFor(clipId);
    const bars = take != null ? clipLengthBars(audio, take, s.bpm, s.time_signature[0]) : null;
    history.beginTransaction();
    setSession((cur) =>
      cur
        ? {
            ...cur,
            tracks: cur.tracks.map((t) => ({
              ...t,
              clips: t.clips.map((c) => (c.id === clipId ? { ...c, audio, ...(bars != null && bars > 0 ? { length_bars: Math.max(MIN_CLIP_BARS, bars) } : {}) } : c)),
            })),
          }
        : cur,
    );
  }

  /** The audio clip `clipId` and its parsed edit. */
  function audioClipById(clipId: number) {
    const clip = session()?.tracks.flatMap((t) => t.clips).find((c) => c.id === clipId);
    const edit = clip?.audio ? parseSampleEdit(clip.audio) : null;
    return clip?.audio && edit ? { clip, audio: clip.audio, edit } : null;
  }

  /** Turn "Follow tempo" on or off. On, the clip takes the tempo the
   *  detector found in its file, or asks for one. */
  async function handleFollowTempo(clipId: number, on: boolean) {
    const found = audioClipById(clipId);
    if (!found) return;
    if (!on) {
      setClipAudioSized(clipId, setSampleFollow(found.audio, null));
      return;
    }
    const songId = workspace.activeSongId();
    const path = samplePath(found.audio);
    const beats = path ? await analyzeBeats(path) : null;
    let tempo = beats?.tempo?.bpm != null ? Math.round(beats.tempo.bpm * 100) / 100 : null;
    if (tempo == null) {
      tempo = await enterNumber({ title: "Clip tempo", label: "The tempo the audio was played at, in BPM", value: Math.round(bpm()), min: 20, step: 0.01, submitLabel: "Follow tempo" });
    }
    if (tempo == null || workspace.activeSongId() !== songId) return;
    const now = audioClipById(clipId);
    if (!now) return;
    setClipAudioSized(clipId, setSampleFollow(now.audio, { tempo, markers: [] }));
  }

  /** Change the clip tempo of a clip that follows the tempo. */
  function changeClipFollow(clipId: number, change: (follow: FollowEdit) => FollowEdit) {
    const found = audioClipById(clipId);
    if (!found?.edit.follow) return;
    setClipAudioSized(clipId, setSampleFollow(found.audio, change(found.edit.follow)));
  }

  async function handleTypeClipTempo(clipId: number) {
    const follow = audioClipById(clipId)?.edit.follow;
    if (!follow) return;
    const songId = workspace.activeSongId();
    const tempo = await enterNumber({ title: "Clip tempo", label: "The tempo the audio was played at, in BPM", value: follow.tempo, min: 20, step: 0.01, submitLabel: "Set tempo" });
    if (tempo == null || workspace.activeSongId() !== songId) return;
    changeClipFollow(clipId, (f) => scaleFollowTempo(f, tempo / f.tempo));
  }

  /** Extend `clipId`'s length to butt up against the next clip on the same
   *  track (sorted by `start_bars`). With no next clip, extend to the longest
   *  track's right edge. No-op if the clip is already at that boundary. */
  function handleStretchToNextClip(clipId: number) {
    const s = session();
    if (!s) return;
    const trackIdx = s.tracks.findIndex((t) => t.clips.some((c) => c.id === clipId));
    const track = s.tracks[trackIdx];
    if (!track) return;
    const me = track.clips.find((c) => c.id === clipId);
    if (!me) return;
    const sorted = [...track.clips]
      .filter((c) => c.start_bars > me.start_bars + 1e-9)
      .sort((a, b) => a.start_bars - b.start_bars);
    const [nextClip] = sorted;
    const targetEndBar = nextClip
      ? nextClip.start_bars
      : Math.max(
          me.start_bars + me.length_bars,
          ...s.tracks.flatMap((t) => t.clips).map((c) => c.start_bars + c.length_bars),
        );
    const newLength = Math.max(0.25, targetEndBar - me.start_bars);
    if (Math.abs(newLength - me.length_bars) < 1e-9) return;
    history.beginTransaction();
    setSession((cur) =>
      cur
        ? {
            ...cur,
            tracks: cur.tracks.map((t, ti) =>
              ti === trackIdx
                ? { ...t, clips: t.clips.map((c) => (c.id === clipId ? { ...c, length_bars: newLength } : c)) }
                : t,
            ),
          }
        : cur,
    );
  }

  /** Crossfade `clipId` with the next clip on the same track. If they already
   *  overlap, the existing overlap is the fade length. Otherwise the left
   *  clip is extended (and / or the right clip pulled back) just enough to
   *  produce a 1-bar overlap (capped to the smaller clip's length). Sets
   *  `fade_out_beats` on the left clip and `fade_in_beats` on the right. */
  function handleCrossfadeWithNext(clipId: number) {
    const s = session();
    if (!s) return;
    const trackIdx = s.tracks.findIndex((t) => t.clips.some((c) => c.id === clipId));
    const track = s.tracks[trackIdx];
    if (!track) return;
    const left = track.clips.find((c) => c.id === clipId);
    if (!left) return;
    const sorted = [...track.clips].sort((a, b) => a.start_bars - b.start_bars);
    const idx = sorted.findIndex((c) => c.id === clipId);
    const right = sorted[idx + 1];
    if (!right) return;
    const bpb = beatsPerBar();
    const leftEnd = left.start_bars + left.length_bars;
    const existingOverlapBars = leftEnd - right.start_bars;
    const wantOverlapBars = Math.min(
      1,
      Math.max(0.0001, left.length_bars),
      Math.max(0.0001, right.length_bars),
    );
    const overlapBars = existingOverlapBars > 0.0001 ? existingOverlapBars : wantOverlapBars;
    const fadeBeats = overlapBars * bpb;
    history.beginTransaction();
    setSession((cur) => {
      if (!cur) return cur;
      const tracks = cur.tracks.map((t, ti) => {
        if (ti !== trackIdx) return t;
        return {
          ...t,
          clips: t.clips.map((c) => {
            if (c.id === left.id) {
              const newLength = existingOverlapBars > 0.0001
                ? c.length_bars
                : right.start_bars + overlapBars - c.start_bars;
              return {
                ...c,
                length_bars: newLength,
                fade_out_beats: fadeBeats,
              };
            }
            if (c.id === right.id) {
              return { ...c, fade_in_beats: fadeBeats };
            }
            return c;
          }),
        };
      });
      return { ...cur, tracks };
    });
  }

  /** Right-click on a clip in the arrangement. Selects the clip first (unless
   *  it's already part of the selection — then the whole group is the target),
   *  then opens a context menu of clip operations. */
  /** The rows of the clip menu that cut an audio clip. Each says how many
   *  clips it gives before the cut. */
  function audioSliceRows(clip: Clip) {
    const place = audioPlaceOf(clip);
    const path = clip.audio ? samplePath(clip.audio) : null;
    const beats = path ? fileBeats()[path] : undefined;
    if (!place) return [menuItem("Slice at hits", () => {}, { disabled: true, hint: "reading the file…" })];
    const pieces = (cuts: number[]) => `${cuts.length + 1} clips`;
    const grid = (label: string, step: number) => {
      const cuts = gridCuts(place, step);
      return menuItem(`Slice at ${label}`, () => handleSliceAudioClip(clip.id, cuts), { disabled: cuts.length === 0, hint: pieces(cuts) });
    };
    const hitRows = beats
      ? [menuButtons("Slice at hits", SLICE_SENSITIVITIES.map(({ label, value }) => {
          const cuts = hitCuts(beats.hits, value, place);
          return { label: `${label} · ${cuts.length + 1}`, title: `${label} sensitivity: ${pieces(cuts)}`, onSelect: () => handleSliceAudioClip(clip.id, cuts) };
        }), { hint: "sensitivity · clips" })]
      : [menuItem("Slice at hits", () => {}, { disabled: true, hint: "finding hits…" })];
    const kitRow = beats
      ? [menuButtons("Slices to a drum kit", SLICE_SENSITIVITIES.map(({ label, value }) => {
          const cuts = hitCuts(beats.hits, value, place);
          return { label: `${label} · ${cuts.length + 1}`, title: `${label} sensitivity: a kit of ${cuts.length + 1} pads`, onSelect: () => handleSlicesToKit(clip.id, cuts) };
        }), { hint: "sensitivity · pads" })]
      : [];
    return [...hitRows, grid("bars", beatsPerBar()), grid("1/8", 0.5), grid("1/16", 0.25), ...kitRow];
  }

  const formatClipTempo = (tempo: number) => String(Math.round(tempo * 100) / 100);

  function handleClipContextMenu(clipId: number, e: MouseEvent) {
    if (!selectedClipIds().has(clipId)) selectClips([clipId]);
    const s = session();
    if (!s) return;
    const info = findClipAndTrackIndex(s, clipId);
    if (!info) return;
    const clip = info.clip;
    const sel = selectedClipIds();
    const n = sel.size;
    const multi = n > 1;
    const bpb = beatsPerBar();
    // An audio clip carries a sample-valued `audio` expression; its parsed edit
    // chain drives the audio-specific menu rows (and suppresses the note-only
    // Transpose / Fade rows, which do nothing on a clip with no notes).
    const audioEdit = clip.audio ? parseSampleEdit(clip.audio) : null;
    const isAudioClip = !multi && audioEdit !== null;
    // Apply a warp helper to the (single) audio clip's `audio` expression.
    const editAudio = (fn: (expr: string) => string) =>
      patchSelectedClips((c) => (c.audio ? { audio: fn(c.audio) } : {}));
    const oneBarFade = (c: Clip) => Math.min(bpb, c.length_bars * bpb); // 1 bar, capped at the clip length
    const anyFades = s.tracks
      .flatMap((t) => t.clips)
      .some((c) => sel.has(c.id) && ((c.fade_in_beats ?? 0) > 0 || (c.fade_out_beats ?? 0) > 0));
    // "Crossfade with next" shows only on a single clip that has a clip after
    // it on the same track (overlapping or not).
    const track = info.track;
    const hasNextClip = !multi && track.clips.some(
      (c) => c.id !== clipId && c.start_bars + 1e-6 >= clip.start_bars,
    ) && (() => {
      const sorted = [...track.clips].sort((a, b) => a.start_bars - b.start_bars);
      const i = sorted.findIndex((c) => c.id === clipId);
      return i >= 0 && i + 1 < sorted.length;
    })();
    async function commentOnClip() {
      const songId = workspace.activeSongId(), ids = new Set(selectedClipIds());
      const next = await enterText({ title: "Clip comment", label: "Comment", value: clip.comment ?? "", multiline: true, submitLabel: "Save" });
      if (next == null) return;
      const liveIds = selectedClipIds();
      if (workspace.activeSongId() !== songId || liveIds.size !== ids.size || ![...ids].every((id) => liveIds.has(id))) return;
      const trimmed = next.trim();
      patchSelectedClips(() => ({ comment: trimmed.length === 0 ? undefined : trimmed }));
    }

    async function staggerClips() {
      const songId = workspace.activeSongId(), ids = new Set(selectedClipIds());
      const step = await enterNumber({ title: `Stagger ${n} clips`, label: "Interval in bars", value: 2, min: 0.01, step: 0.01, submitLabel: "Stagger" });
      const liveIds = selectedClipIds();
      if (workspace.activeSongId() !== songId || !step || liveIds.size !== ids.size || ![...ids].every((id) => liveIds.has(id))) return;
      handleStaggerSelectedClips(step);
    }

    async function setCustomClipColour() {
      const songId = workspace.activeSongId();
      const next = await enterText({ title: "Custom clip colour", label: "Hex colour", value: clip.color ?? "", placeholder: "#2a6fdc", submitLabel: "Set colour",
        validate: (value) => !value.trim() || /^#[0-9a-fA-F]{3,8}$/.test(value.trim()) ? null : "Use a hex colour such as #2a6fdc." });
      if (next == null) return;
      if (workspace.activeSongId() !== songId) return;
      const trimmed = next.trim();
      if (!trimmed) {
        handleColorSelectedClips(undefined);
        return;
      }
      if (!/^#[0-9a-fA-F]{3,8}$/.test(trimmed)) {
        showToast(`Not a valid hex colour: "${trimmed}". Expected #rrggbb`, "error");
        return;
      }
      handleColorSelectedClips(trimmed);
    }

    openContextMenu(e, [
      menuItem(clip.audio ? "Edit vocal" : "Edit notes", () => handleOpenClip(clipId, "vocal")),
      !!audioEdit?.follow && menuItem("Warp markers", () => handleOpenClip(clipId, "warp")),
      !multi && menuItem("Rename clip…", asHandler(() => handleRenameClip(clipId)), { hint: "F2" }),
      menuSeparator,
      // Tier 1.1 — shared patterns (edit-once-update-all). A linked clip shows
      // its instance count + a detach ("make unique"); an unlinked selection can
      // be minted into one shared pattern.
      ...(clip.pattern_id != null
        ? [
            menuItem(
              `Shared notes · ${patternInstanceCount(clip.pattern_id)} clip${patternInstanceCount(clip.pattern_id) === 1 ? "" : "s"}`,
              () => {},
              { disabled: true },
            ),
            menuItem(multi ? `Make ${n} variations` : "Make variation", () => handleMakeClipUnique(clipId), { hint: "own notes" }),
          ]
        : [
            menuItem(
              multi ? `Share notes across ${n} clips` : "Share notes",
              () => handleLinkClipsAsPattern(clipId),
              { hint: "edit one, change all" },
            ),
          ]),
      menuSeparator,
      menuItem(multi ? `Duplicate ${n} clips` : "Duplicate", () => handleDuplicateSelectedClips(), {
        hint: "⌘D",
      }),
      menuItem("Split at playhead", () => handleSplitClip(clipId), { disabled: multi, hint: "⌘E" }),
      ...(anySelectedClipContainsPlayhead()
        ? [
            menuItem(
              multi ? `Trim end to playhead (${n})` : "Trim end to playhead",
              () => handleTrimSelectedClipsToPlayhead("end"),
              { hint: "drop right" },
            ),
            menuItem(
              multi ? `Trim start to playhead (${n})` : "Trim start to playhead",
              () => handleTrimSelectedClipsToPlayhead("start"),
              { hint: "drop left" },
            ),
          ]
        : []),
      !multi && !clip.audio && clip.length_bars > 1.000001 &&
        menuItem(`Slice into ${Math.ceil(clip.length_bars - 1e-9)} bar clips`, () => handleSliceClipToBars(clipId)),
      isAudioClip && menuSubmenu("Slice", audioSliceRows(clip)),
      multi &&
        menuItem(`Consolidate ${n} clips`, () => handleConsolidateSelectedClips(), { hint: "⌘J" }),
      menuSeparator,
      menuItem(multi ? `Copy ${n} clips` : "Copy", () => handleCopySelectedClips(), { hint: "⌘C" }),
      menuItem(multi ? `Cut ${n} clips` : "Cut", () => handleCutSelectedClips(), { hint: "⌘X" }),
      menuSeparator,
      menuSwatches(multi ? `Colour (${n} clips)` : "Colour", CLIP_COLORS, clip.color, handleColorSelectedClips, {
        clearLabel: "Track colour",
      }),
      menuSubmenu("More colours", [
        menuItem("🎲 Random colour", () => handleColorSelectedClips(CLIP_COLORS[Math.floor(Math.random() * CLIP_COLORS.length)] ?? CLIP_COLORS[0])),
        menuItem("Custom colour…", asHandler(setCustomClipColour)),
      ]),
      menuSeparator,
      !multi && menuItem(clip.muted ? "Unmute clip" : "Mute clip", () => handleToggleClipMute(clipId)),
      !multi &&
        menuItem(clip.loop ? "Stop looping content" : "Loop content to fill", () =>
          handleToggleClipLoop(clipId),
        ),
      menuSeparator,
      menuSubmenu("Transpose", [
        // Note-only transpose: hidden for a single audio clip (no notes to shift;
        // use "Pitch" below to repitch the audio instead).
        (multi || !isAudioClip) && menuButtons(
          multi ? `Transpose (${n})` : "Transpose",
          [
            { label: "−12", title: "octave down", onSelect: () => patchSelectedClips((c) => ({ transpose: (c.transpose ?? 0) - 12 })) },
            { label: "−7", title: "down a fifth", onSelect: () => patchSelectedClips((c) => ({ transpose: (c.transpose ?? 0) - 7 })) },
            { label: "−5", title: "down a fourth", onSelect: () => patchSelectedClips((c) => ({ transpose: (c.transpose ?? 0) - 5 })) },
            { label: "−2", title: "down a tone", onSelect: () => patchSelectedClips((c) => ({ transpose: (c.transpose ?? 0) - 2 })) },
            { label: "−1", title: "down a semitone", onSelect: () => patchSelectedClips((c) => ({ transpose: (c.transpose ?? 0) - 1 })) },
            { label: "0", title: "reset", onSelect: () => patchSelectedClips(() => ({ transpose: 0 })) },
            { label: "+1", title: "up a semitone", onSelect: () => patchSelectedClips((c) => ({ transpose: (c.transpose ?? 0) + 1 })) },
            { label: "+2", title: "up a tone", onSelect: () => patchSelectedClips((c) => ({ transpose: (c.transpose ?? 0) + 2 })) },
            { label: "+5", title: "up a fourth", onSelect: () => patchSelectedClips((c) => ({ transpose: (c.transpose ?? 0) + 5 })) },
            { label: "+7", title: "up a fifth", onSelect: () => patchSelectedClips((c) => ({ transpose: (c.transpose ?? 0) + 7 })) },
            { label: "+12", title: "octave up", onSelect: () => patchSelectedClips((c) => ({ transpose: (c.transpose ?? 0) + 12 })) },
          ],
          { hint: !multi && (clip.transpose ?? 0) !== 0 ? formatSemitones(clip.transpose ?? 0) : undefined },
        ),
        // ── Audio-clip editing (single audio clip): the sprint-536 toolkit on
        // this clip's own `audio` expression, round-tripping via warp.ts. ──────
        isAudioClip && menuSeparator,
        isAudioClip && menuButtons(
          "Pitch",
          [
            { label: "−12", title: "octave down", onSelect: () => editAudio((x) => nudgeSampleTranspose(x, -12)) },
            { label: "−7", title: "down a fifth", onSelect: () => editAudio((x) => nudgeSampleTranspose(x, -7)) },
            { label: "−5", title: "down a fourth", onSelect: () => editAudio((x) => nudgeSampleTranspose(x, -5)) },
            { label: "−2", title: "down a tone", onSelect: () => editAudio((x) => nudgeSampleTranspose(x, -2)) },
            { label: "−1", title: "down a semitone", onSelect: () => editAudio((x) => nudgeSampleTranspose(x, -1)) },
            { label: "0", title: "recorded pitch", onSelect: () => editAudio((x) => nudgeSampleTranspose(x, -(audioEdit?.semitones ?? 0))) },
            { label: "+1", title: "up a semitone", onSelect: () => editAudio((x) => nudgeSampleTranspose(x, 1)) },
            { label: "+2", title: "up a tone", onSelect: () => editAudio((x) => nudgeSampleTranspose(x, 2)) },
            { label: "+5", title: "up a fourth", onSelect: () => editAudio((x) => nudgeSampleTranspose(x, 5)) },
            { label: "+7", title: "up a fifth", onSelect: () => editAudio((x) => nudgeSampleTranspose(x, 7)) },
            { label: "+12", title: "octave up", onSelect: () => editAudio((x) => nudgeSampleTranspose(x, 12)) },
          ],
          { hint: (audioEdit?.semitones ?? 0) !== 0 ? formatSemitones(audioEdit?.semitones ?? 0) : "recorded pitch" },
        ),
        isAudioClip && !audioEdit?.follow && menuButtons(
          "Time-stretch",
          [
            { label: "0.5×", title: "half length, pitch held", onSelect: () => editAudio((x) => setSampleStretch(x, 0.5)) },
            { label: "0.75×", title: "shorter, pitch held", onSelect: () => editAudio((x) => setSampleStretch(x, 0.75)) },
            { label: "1×", title: "original length", onSelect: () => editAudio((x) => setSampleStretch(x, 1)) },
            { label: "1.5×", title: "longer, pitch held", onSelect: () => editAudio((x) => setSampleStretch(x, 1.5)) },
            { label: "2×", title: "double length, pitch held", onSelect: () => editAudio((x) => setSampleStretch(x, 2)) },
          ],
          { hint: (audioEdit?.factor ?? 1) !== 1 ? `${audioEdit?.factor ?? 1}×` : "original" },
        ),
        isAudioClip && menuButtons(
          "Gain",
          [
            { label: "−6", title: "−6 dB", onSelect: () => editAudio((x) => nudgeSampleGain(x, -6)) },
            { label: "−3", title: "−3 dB", onSelect: () => editAudio((x) => nudgeSampleGain(x, -3)) },
            { label: "0", title: "recorded level", onSelect: () => editAudio(resetSampleGain) },
            { label: "+3", title: "+3 dB", onSelect: () => editAudio((x) => nudgeSampleGain(x, 3)) },
            { label: "+6", title: "+6 dB", onSelect: () => editAudio((x) => nudgeSampleGain(x, 6)) },
          ],
          { hint: (audioEdit?.gainDb ?? 0) !== 0 ? formatDb(audioEdit?.gainDb ?? 0) : "0 dB" },
        ),
        isAudioClip && menuButtons(
          "Edge fade",
          [
            { label: "off", title: "no edge fades", onSelect: () => editAudio((x) => setSampleFade(x, 0, 0)) },
            { label: "5 ms", title: "5 ms in and out, removes clicks", onSelect: () => editAudio((x) => setSampleFade(x, 0.005, 0.005)) },
            { label: "20 ms", title: "20 ms in and out", onSelect: () => editAudio((x) => setSampleFade(x, 0.02, 0.02)) },
            { label: "50 ms", title: "50 ms in and out", onSelect: () => editAudio((x) => setSampleFade(x, 0.05, 0.05)) },
            { label: "100 ms", title: "100 ms in and out", onSelect: () => editAudio((x) => setSampleFade(x, 0.1, 0.1)) },
          ],
          { hint: Math.max(audioEdit?.fadeIn ?? 0, audioEdit?.fadeOut ?? 0) > 0 ? `${Math.round(Math.max(audioEdit?.fadeIn ?? 0, audioEdit?.fadeOut ?? 0) * 1000)} ms` : "none" },
        ),
        isAudioClip && menuItem(
          audioEdit?.normalize ? "Normalize ✓" : "Normalize",
          () => editAudio(toggleSampleNormalize),
          { hint: audioEdit?.normalize ? "peak → 0 dBFS" : "off" },
        ),
        isAudioClip && menuItem(
          audioEdit?.reverse ? "Reverse ✓" : "Reverse",
          () => editAudio(toggleSampleReverse),
          { hint: audioEdit?.reverse ? "backwards" : "off" },
        ),
      ]),
      isAudioClip && menuSubmenu("Tempo", [
        menuItem(
          audioEdit?.follow ? "Follow tempo ✓" : "Follow tempo",
          () => void handleFollowTempo(clipId, !audioEdit?.follow),
          { hint: audioEdit?.follow ? `${formatClipTempo(audioEdit.follow.tempo)} BPM` : "plays as recorded" },
        ),
        !!audioEdit?.follow && menuItem("Clip tempo…", () => void handleTypeClipTempo(clipId), { hint: `${formatClipTempo(audioEdit.follow.tempo)} BPM` }),
        !!audioEdit?.follow && menuButtons("Clip tempo", [
          { label: "÷2", title: "half the clip tempo: the loop was heard at double time", onSelect: () => changeClipFollow(clipId, (f) => scaleFollowTempo(f, 0.5)) },
          { label: "×2", title: "double the clip tempo: the loop was heard at half time", onSelect: () => changeClipFollow(clipId, (f) => scaleFollowTempo(f, 2)) },
        ]),
        !!audioEdit?.follow && menuButtons("Stretch", [
          { label: "Auto", title: "keep the hits when the audio has clear hits", onSelect: () => changeClipFollow(clipId, (f) => omit(f, "mode")) },
          { label: "Hits", title: "keep each hit's attack, stretch between hits", onSelect: () => changeClipFollow(clipId, (f) => ({ ...f, mode: "hits" })) },
          { label: "Smooth", title: "stretch everywhere alike, for pads and voices", onSelect: () => changeClipFollow(clipId, (f) => ({ ...f, mode: "smooth" })) },
        ], { hint: audioEdit?.follow?.mode ?? "auto" }),
      ]),
      menuSubmenu("Fades", [
        (multi || !isAudioClip) && menuButtons(
          multi ? `Fade in (${n})` : "Fade in",
          [
            { label: "1/4", title: "fade in over a quarter-bar", onSelect: () => patchSelectedClips((c) => ({ fade_in_beats: Math.min(bpb / 4, c.length_bars * bpb) })) },
            { label: "1/2", title: "fade in over a half-bar", onSelect: () => patchSelectedClips((c) => ({ fade_in_beats: Math.min(bpb / 2, c.length_bars * bpb) })) },
            { label: "1", title: "fade in over a bar", onSelect: () => patchSelectedClips((c) => ({ fade_in_beats: oneBarFade(c) })) },
            { label: "2", title: "fade in over two bars", onSelect: () => patchSelectedClips((c) => ({ fade_in_beats: Math.min(bpb * 2, c.length_bars * bpb) })) },
          ],
          { hint: !multi && (clip.fade_in_beats ?? 0) > 0 ? `${((clip.fade_in_beats ?? 0) / bpb).toFixed(2)} bar` : undefined },
        ),
        (multi || !isAudioClip) && menuButtons(
          multi ? `Fade out (${n})` : "Fade out",
          [
            { label: "1/4", title: "fade out over a quarter-bar", onSelect: () => patchSelectedClips((c) => ({ fade_out_beats: Math.min(bpb / 4, c.length_bars * bpb) })) },
            { label: "1/2", title: "fade out over a half-bar", onSelect: () => patchSelectedClips((c) => ({ fade_out_beats: Math.min(bpb / 2, c.length_bars * bpb) })) },
            { label: "1", title: "fade out over a bar", onSelect: () => patchSelectedClips((c) => ({ fade_out_beats: oneBarFade(c) })) },
            { label: "2", title: "fade out over two bars", onSelect: () => patchSelectedClips((c) => ({ fade_out_beats: Math.min(bpb * 2, c.length_bars * bpb) })) },
          ],
          { hint: !multi && (clip.fade_out_beats ?? 0) > 0 ? `${((clip.fade_out_beats ?? 0) / bpb).toFixed(2)} bar` : undefined },
        ),
        hasNextClip && menuItem("Crossfade with next", () => handleCrossfadeWithNext(clipId)),
        !multi && menuItem("Stretch to next clip", () => handleStretchToNextClip(clipId), {
          hint: hasNextClip ? "fill the gap" : "fill to song end",
        }),
        anyFades && menuItem("Clear fades", () => patchSelectedClips(() => ({ fade_in_beats: undefined, fade_out_beats: undefined }))),
      ]),
      menuSubmenu("Length and position", [
        menuItem(multi ? `Move ${n} clips to start` : "Move to start", () => handleMoveSelectedClipsToStart()),
        multi && menuItem(`Pack ${n} clips back-to-back`, () => handlePackSelectedClips(), {
          hint: "close gaps, no overlap",
        }),
        multi && menuItem(`Distribute ${n} clips evenly`, () => handleDistributeSelectedClipsEvenly(), {
          hint: "uniform gaps",
        }),
        multi && menuItem(`Stagger ${n} clips…`, asHandler(staggerClips), { hint: "fixed step" }),
        menuItem(multi ? `Snap ${n} clips to whole bars` : "Snap to whole bars", () => handleSnapSelectedClipsToBars(), {
          hint: "round start + length",
        }),
        menuItem(multi ? `Fit length to notes (${n} clips)` : "Fit length to notes", () => handleFitSelectedClipsToNotes()),
        menuItem(multi ? `Trim leading silence (${n} clips)` : "Trim leading silence", () => handleTrimLeadingSilence(), {
          hint: "tighten the start",
        }),
        menuItem(multi ? `Stretch notes to span (${n} clips)` : "Stretch notes to span", () => handleStretchSelectedClipNotes(), {
          hint: "inverse of fit",
        }),
        multi && menuItem(`Match lengths to first (${n} clips)`, () => handleMatchSelectedClipLengths(), {
          hint: "uniform length",
        }),
        menuButtons(
          multi ? `Length (${n})` : "Length",
          [
            { label: "÷2", title: "halve the clip's length (truncates if not looped)", onSelect: () => patchSelectedClips((c) => ({ length_bars: Math.max(0.25, c.length_bars / 2) })) },
            { label: "×2", title: "double the clip's length (silent tail if not looped)", onSelect: () => patchSelectedClips((c) => ({ length_bars: c.length_bars * 2 })) },
          ],
          { hint: !multi ? formatBars(clip.length_bars) : undefined },
        ),
        menuItem(multi ? `Set length… (${n} clips)` : "Set length…", () => { void typeSelectedClipLength(clip.length_bars, multi ? n : 1); }),
      ]),
      menuSubmenu("Notes", [
        menuButtons(
          multi ? `Quantize (${n})` : "Quantize",
          [
            { label: "1/1", title: "snap note starts + lengths to whole-note grid", onSelect: () => handleQuantizeSelectedClips(1 / 4) },
            { label: "1/2", title: "snap to half notes (2 beats)", onSelect: () => handleQuantizeSelectedClips(1 / 2) },
            { label: "1/4", title: "snap to quarter notes (every beat)", onSelect: () => handleQuantizeSelectedClips(1) },
            { label: "1/8", title: "snap to eighth notes", onSelect: () => handleQuantizeSelectedClips(2) },
            { label: "1/16", title: "snap to sixteenth notes", onSelect: () => handleQuantizeSelectedClips(4) },
            { label: "1/32", title: "snap to thirty-second notes", onSelect: () => handleQuantizeSelectedClips(8) },
          ],
        ),
        menuButtons(
          multi ? `Note length (${n})` : "Note length",
          [
            { label: "÷2", title: "halve every note's duration (faster phrasing)", onSelect: () => handleScaleSelectedClipNoteLengths(0.5) },
            { label: "×2", title: "double every note's duration (slower phrasing)", onSelect: () => handleScaleSelectedClipNoteLengths(2) },
          ],
        ),
        menuItem(multi ? `Reverse notes (${n} clips)` : "Reverse notes", () => handleReverseSelectedClipNotes()),
        menuItem(multi ? `Humanize (${n} clips)` : "Humanize notes", () => handleHumanizeSelectedClips(), {
          hint: "jitter timing & velocity",
        }),
        ...(scaleIsActive(scaleByName(scaleName()))
          ? [
              menuItem(
                multi ? `Snap to scale (${n} clips)` : "Snap notes to scale",
                () => handleSnapSelectedClipsToScale(),
                { hint: `${PITCH_CLASS_NAMES[scaleRootPc()]} ${scaleName()}` },
              ),
            ]
          : []),
        menuItem(multi ? `Crop notes to span (${n} clips)` : "Crop notes to span", () => handleCropSelectedClipsToSpan()),
        menuItem(multi ? `Bake ${n} clips` : "Bake clip", () => handleBakeSelectedClips(), {
          hint: "flatten transpose/gain/loop/fades into notes",
        }),
        menuItem(multi ? `Clear ${n} clips' notes` : "Clear notes", () => handleClearSelectedClipNotes(), {
          hint: "empty the note list, keep the clip",
        }),
      ]),
      menuSubmenu("Saved phrases", [
        menuItem(
          multi ? `Save first clip as phrase…` : "Save as phrase…",
          asHandler(() => handleSaveSelectedClipAsPattern()),
          { hint: "to the library" },
        ),
        // List up to 8 most-recent user patterns inline; the full library is
        // available via "Manage patterns…" below.
        ...(userPatterns().length > 0
          ? userPatterns().slice(0, 8).map((p) => {
              async function applySavedPhrase() {
                const targetIds = new Set(selectedClipIds());
                const targetSongId = workspace.activeSongId();
                const sizing = await choose({ title: `Apply ${p.name}`, message: "Choose how the saved phrase fits the selected clips.", options: [
                  { value: "resize", label: "Resize clips to phrase", primary: true },
                  { value: "keep", label: "Keep clip lengths", description: "Notes past each clip's end won't sound." },
                ] });
                if (sizing != null) handleApplyPatternToSelectedClips(p, sizing === "resize", targetIds, targetSongId);
              }
              return menuItem(
                `Use saved phrase: ${p.name}`,
                asHandler(applySavedPhrase),
                { hint: `${formatBars(p.length_bars)} · ${p.notes.length} notes` },
              );
            })
          : []),
        userPatterns().length > 0 && menuItem(
          userPatterns().length > 8
            ? `Manage saved phrases… (${userPatterns().length - 8} more)`
            : "Manage saved phrases…",
          () => setShowPatternManager(true),
        ),
      ]),
      menuSubmenu("Select", [
        ...((): ReturnType<typeof menuItem>[] => {
          // Select all clips whose effective colour matches this one. Useful
          // when colour is used semantically (chorus / verse / bridge) and you
          // want to grab the whole role across the arrangement.
          const targetColor = clip.color ?? resolveTrackColor(info.trackIdx);
          const matches: number[] = [];
          s.tracks.forEach((t, ti) => {
            const trackEff = resolveTrackColor(ti);
            for (const c of t.clips) {
              const eff = c.color ?? trackEff;
              if (eff === targetColor) matches.push(c.id);
            }
          });
          if (matches.length <= 1) return [];
          return [menuItem(`Select all of this colour (${matches.length})`, () => selectClips(matches))];
        })(),
        ...((): ReturnType<typeof menuItem>[] => {
          // Select all clips whose explicit name matches. Skipped when the
          // clip is nameless — auto-generated labels would match every other
          // nameless clip in the session, which is rarely what the user wants.
          const target = clip.name?.trim();
          if (!target) return [];
          const matches: number[] = [];
          for (const t of s.tracks) {
            for (const c of t.clips) {
              if ((c.name?.trim() ?? "") === target) matches.push(c.id);
            }
          }
          if (matches.length <= 1) return [];
          return [menuItem(`Select all named "${target}" (${matches.length})`, () => selectClips(matches))];
        })(),
      ]),
      menuSubmenu("Playback", [
        menuItem(
          multi
            ? (s.tracks.flatMap((t) => t.clips).filter((c) => sel.has(c.id)).every((c) => !!c.locked) ? `Unlock ${n} clips` : `Lock ${n} clips`)
            : (clip.locked ? "Unlock clip" : "Lock clip"),
          () => {
            const anyLocked = s.tracks.flatMap((t) => t.clips).some((c) => sel.has(c.id) && !!c.locked);
            patchSelectedClips(() => ({ locked: !anyLocked }));
          },
          { hint: "no move / resize" },
        ),
        menuItem(multi ? `Isolate ${n} clips on track(s)` : "Isolate clip on track",
          () => handleIsolateSelectedClipsOnTrack(),
        ),
        menuItem(
          multi ? `Solo ${n} clips' tracks` : "Solo this clip's track",
          () => handleSoloSelectionTracks(),
          { hint: "across the mix" },
        ),
        menuItem(multi ? `Loop selection (${n} clips)` : "Loop this clip", () => {
          if (multi) {
            handleLoopSelection();
          } else {
            const bpb = beatsPerBar();
            const start = clip.start_bars * bpb;
            const end = (clip.start_bars + clip.length_bars) * bpb;
            void setSongLoop(start, end);
            if (!transport.loopEnabled()) void toggleSongLoop();
          }
        }, { hint: "⇧L" }),
      ]),
      menuSubmenu("More clip options", [
        !multi && menuItem(
          clip.comment && clip.comment.length > 0 ? "Comment… (edit)" : "Comment…",
          asHandler(commentOnClip),
          { hint: clip.comment && clip.comment.length > 0 ? `📝 ${clip.comment.slice(0, 24)}${clip.comment.length > 24 ? "…" : ""}` : undefined },
        ),
        menuItem(
          multi ? `Send ${n} clips to a new track` : "Send to a new track",
          () => handleSendClipsToNewTrack(),
          { hint: "copies channel strip" },
        ),
        !multi && menuItem(
          "Export clip to MIDI…",
          asHandler(() => handleExportClipMidi(clipId)),
          { hint: "→ .mid" },
        ),
        menuItem(multi ? `Reset ${n} clips` : "Reset clip", () => handleResetSelectedClips(), {
          hint: "clears gain/transpose/fades/color/name",
        }),
      ]),
      menuSeparator,
      menuItem(multi ? `Delete ${n} clips` : "Delete clip", () => handleRemoveSelectedClips(), {
        danger: true,
        hint: "⌫",
      }),
    ]);
  }

  function handleChangeBpm(next: number) {
    history.beginTransaction();
    setSession((s) => (s ? { ...s, bpm: next } : s));
  }

  /** Change the time signature. The loop keeps its bars. */
  function handleChangeTimeSignature(ts: [number, number]) {
    const before = session();
    if (!before) return;
    const loop = before.loop_region;
    const kept = loop ? loopAfterMeterChange([loop.start_beats, loop.end_beats], before.time_signature[0], ts[0]) : null;
    history.beginTransaction();
    setSession((s) => (s ? { ...s, time_signature: ts, ...(loop && kept ? { loop_region: { ...loop, start_beats: kept[0], end_beats: kept[1] } } : {}) } : s));
    const after = session();
    if (kept && after) restoreLoopFromSession(after);
  }

  function creationStartBar(current: Session): number {
    const raw = transport.positionBeats(current) /
      Math.max(1, current.time_signature[0]);
    return snapToGrid(raw, clipSnapBars() || DEFAULT_SNAP_BARS);
  }

  function addInstrumentTrack() {
    const current = session();
    if (!current) return null;
    const instrument = defaultInstrument(current.tracks.length);
    const added = appendInstrumentTrack(current, instrument, {
      startBars: creationStartBar(current),
    });
    history.beginTransaction();
    setSession(added.session);
    handleSelectTrack(added.trackId, false, false);
    selectClips([added.clipId]);
    return added;
  }

  /** Ask which sound, then add a track that plays it. The track starts with
   *  no phrase. */
  function handleAddTrack() {
    setAddingTrackSound(true);
  }
  function addTrackWithSound(expression: string, name?: string) {
    // A kit gets the drum view and a first bar to click a beat into.
    if (isKit(expression)) { handleAddDrumTrack({ expression, name }); return; }
    const current = session();
    if (!current) return;
    const added = appendSoundTrack(current, expression, name);
    history.beginTransaction();
    setSession(added.session);
    handleSelectTrack(added.trackId, false, false);
  }

  function handleAddDrumTrack(kit?: { expression: string; name?: string }) {
    const current = session();
    if (!current) return;
    const wasBlank = current.tracks.length === 0;
    const added = appendDrumTrack(current, creationStartBar(current), kit);
    history.beginTransaction();
    setSession(added.session);
    handleSelectTrack(added.trackId, false, false);
    selectClips([added.clipId]);
    setShowMixer(false); setShowPatch(false);
    setShowSource(false);
    setShowBrowser(false);
    setEditorTarget(clipEditorTarget(added.clipId));
    if (wasBlank) {
      const beatsPerBar = Math.max(1, current.time_signature[0]);
      const clip = added.session.tracks
        .find((track) => track.id === added.trackId)!
        .clips.find((candidate) => candidate.id === added.clipId)!;
      void setSongLoop(
        clip.start_bars * beatsPerBar,
        (clip.start_bars + clip.length_bars) * beatsPerBar,
      );
    }
  }

  function handleAddAudioTrack() {
    const current = session();
    if (!current) return;
    const added = appendAudioTrack(current);
    history.beginTransaction();
    setSession(added.session);
    handleSelectTrack(added.trackId, false, false);
    clearClipSelection();
    setEditorTarget(null);
    setShowMixer(false); setShowPatch(false);
    setShowSource(false);
    setShowBrowser(false);
    setArmedTrackId(added.trackId);
    showToast("Audio track armed — check Input, then press Record", "success");
  }

  function handleOpenDslTrack() {
    const current = session();
    if (!current) return;
    const wasBlank = current.tracks.length === 0;
    const added = addInstrumentTrack();
    if (!added) return;
    setEditorTarget(null);
    setShowBrowser(false);
    setShowMixer(false); setShowPatch(false);
    setShowSource(true);
    if (wasBlank) {
      const beatsPerBar = Math.max(1, current.time_signature[0]);
      const clip = added.session.tracks
        .find((track) => track.id === added.trackId)!
        .clips.find((candidate) => candidate.id === added.clipId)!;
      void setSongLoop(
        clip.start_bars * beatsPerBar,
        (clip.start_bars + clip.length_bars) * beatsPerBar,
      );
    }
  }

  function handleStartInstrument(expression?: string) {
    const current = session();
    if (!current) return;
    const started = startInstrumentSketch(current, expression ?? defaultInstrument(0));
    history.beginTransaction();
    setSession(started.session);
    handleSelectTrack(started.trackId, false, false);
    selectClips([started.clipId]);
    setShowMixer(false); setShowPatch(false);
    openBrowserSidebar();
    setEditorTarget(clipEditorTarget(started.clipId));
    void setSongLoop(
      started.loopRegion[0],
      started.loopRegion[1],
    );
  }

  /** Guard asynchronous file pickers against applying to a newly-opened song. */
  function captureSongScope() {
    const song = workspace.project()?.songs.find((song) => song.id === workspace.activeSongId());
    return () => {
      const current = workspace.project()?.songs.find((song) => song.id === workspace.activeSongId());
      if (song && current === song) return true;
      showToast("The song changed while the file was opening. Please drop it again.", "warn");
      return false;
    };
  }

  /** Append a new sample-instrument track preloaded with `path`. The track is
   *  named after the file (see `newTrackName`), and the first clip is pre-sized +
   *  pre-filled with a single C4 trigger note that spans the sample's
   *  natural duration (so playback covers the whole take without the user
   *  touching the piano roll). Falls back to a 1-bar empty clip if the WAV's
   *  duration can't be read. Used by both the "Add sample track…" picker and
   *  the OS file-drop handler. */
  async function addSampleTrackFromPath(path: string, startBars = 0) {
    const scopeIsCurrent = captureSongScope();
    const escaped = path.replace(/\\/g, "\\\\").replace(/"/g, '\\"');
    const expr = `file("${escaped}") -> adsr(0.0, 0.0, 1.0, 0.1)`;
    const slash = Math.max(path.lastIndexOf("/"), path.lastIndexOf("\\"));
    const base = (slash >= 0 ? path.slice(slash + 1) : path).replace(/\.[^.]+$/, "");
    const durSeconds = await readAudioDuration(path);
    if (!scopeIsCurrent()) return;
    history.beginTransaction();
    let newTrackId: number | null = null;
    let newClipId: number | null = null;
    setSession((s) => {
      if (!s) return s;
      const beatsPerBar = s.time_signature[0];
      let lengthBars = 1;
      let notes: import("./types").Note[] = [];
      if (durSeconds != null && durSeconds > 0) {
        const durBeats = durSeconds * (s.bpm / 60);
        lengthBars = Math.max(1, Math.ceil(durBeats / beatsPerBar));
        notes = [{ pitch: 60, start_beats: 0, length_beats: durBeats, velocity: 0.8 }];
      }
      const trackId = nextId(s.tracks.map((t) => t.id));
      newTrackId = trackId;
      const clipId = nextId(s.tracks.flatMap((t) => t.clips.map((c) => c.id)));
      newClipId = clipId;
      const track: Track = {
        id: trackId,
        name: newTrackName(s.tracks, base || soundName(expr)),
        instrument: expr,
        clips: [
          {
            id: clipId,
            start_bars: Math.max(0, startBars),
            length_bars: lengthBars,
            notes,
          },
        ],
      };
      return { ...s, tracks: [...s.tracks, track] };
    });
    if (newTrackId != null) {
      handleSelectTrack(newTrackId, false, false);
      if (newClipId != null) selectClips([newClipId]);
      void maybeFetchPeaks(newTrackId, expr);
    }
  }

  /** Pick a WAV file via the OS dialog and add it as a sample track. */
  async function handleAddSampleTrack() {
    const scopeIsCurrent = captureSongScope();
    const current = session();
    const startBars = current ? creationStartBar(current) : 0;
    const path = await pickSampleFile();
    if (!path || !scopeIsCurrent()) return;
    await addSampleTrackFromPath(path, startBars);
  }

  /** Insert a fresh default track immediately above or below an existing one,
   *  inheriting the neighbour's `group_id` so the new track joins the same
   *  folder. The instrument is picked from DEFAULT_INSTRUMENTS modulo the
   *  current track count, like handleAddTrack. */
  function handleInsertTrack(targetId: number, position: "above" | "below") {
    history.beginTransaction();
    setSession((s) => {
      if (!s) return s;
      const idx = s.tracks.findIndex((t) => t.id === targetId);
      const target = s.tracks[idx];
      if (!target) return s;
      // Folders can hold other tracks but not be a sibling slot themselves;
      // for above/below on a folder header we fall through to the same insert
      // index (caller mostly uses this on non-folder rows).
      const insertAt = position === "above" ? idx : idx + 1;
      const trackId = nextId(s.tracks.map((t) => t.id));
      const clipId = nextId(s.tracks.flatMap((t) => t.clips.map((c) => c.id)));
      const instrument = defaultInstrument(s.tracks.length);
      const track: Track = {
        id: trackId,
        name: newTrackName(s.tracks, soundName(instrument)),
        instrument,
        clips: [{ id: clipId, start_bars: 0, length_bars: NEW_PHRASE_BARS, notes: [] }],
        group_id: target.group_id,
      };
      const tracks = [...s.tracks];
      tracks.splice(insertAt, 0, track);
      return { ...s, tracks };
    });
  }

  /** Add a fresh track as a member of `groupId`, inserted right after the
   *  group's existing members so the folder block stays contiguous. */
  function handleAddTrackToGroup(groupId: number) {
    history.beginTransaction();
    setSession((s) => {
      if (!s) return s;
      const groupIdx = s.tracks.findIndex((t) => t.id === groupId && t.is_group);
      if (groupIdx < 0) return s;
      const trackId = nextId(s.tracks.map((t) => t.id));
      const clipId = nextId(s.tracks.flatMap((t) => t.clips.map((c) => c.id)));
      const instrument = defaultInstrument(s.tracks.length);
      const track: Track = {
        id: trackId,
        name: newTrackName(s.tracks, soundName(instrument)),
        instrument,
        clips: [{ id: clipId, start_bars: 0, length_bars: NEW_PHRASE_BARS, notes: [] }],
        group_id: groupId,
      };
      // Insert after the last contiguous member of this group (or right after
      // the group header if it has none yet).
      let insertAt = groupIdx + 1;
      while (s.tracks[insertAt]?.group_id === groupId) insertAt++;
      const tracks = [...s.tracks];
      tracks.splice(insertAt, 0, track);
      return { ...s, tracks };
    });
  }

  function handleMoveTrack(trackId: number, delta: -1 | 1) {
    history.beginTransaction();
    setSession((s) => {
      if (!s) return s;
      const i = s.tracks.findIndex((t) => t.id === trackId);
      const j = i + delta;
      const moving = s.tracks[i], neighbour = s.tracks[j];
      if (!moving || !neighbour) return s;
      const tracks = [...s.tracks];
      tracks[i] = neighbour;
      tracks[j] = moving;
      return { ...s, tracks };
    });
  }

  /** Move `trackId` to `toIndex` in the track list. `toIndex` is the slot the
   *  track should occupy *after* removal — i.e. drop-before-position
   *  semantics. A drag-and-drop reorder feeds this from the mixer; the
   *  arrangement still uses `handleMoveTrack(delta)` for arrow nudges. */
  function handleMoveTrackTo(trackId: number, toIndex: number) {
    history.beginTransaction();
    setSession((s) => {
      if (!s) return s;
      const i = s.tracks.findIndex((t) => t.id === trackId);
      if (i < 0) return s;
      const arr = [...s.tracks];
      const [moved] = arr.splice(i, 1);
      if (!moved) return s;
      // toIndex is interpreted on the pre-splice array; after the splice,
      // if we removed from before the target, the target slot shifts left.
      const adjusted = Math.max(0, Math.min(arr.length, i < toIndex ? toIndex - 1 : toIndex));
      arr.splice(adjusted, 0, moved);
      return { ...s, tracks: arr };
    });
  }

  /** Duplicate one or more tracks. The copies are inserted as a block right
   *  after the last source track, in source order, and become the selection.
   *  `includeClips` defaults to true; pass false for "as template" (the
   *  channel-strip setup is copied but each track lands with an empty 1-bar
   *  starter clip so it's immediately usable). */
  function handleDuplicateTracks(ids: Iterable<number>, opts?: { includeClips?: boolean }) {
    const includeClips = opts?.includeClips ?? true;
    const idSet = new Set<number>(ids);
    if (idSet.size === 0) return;
    const s = session();
    if (!s) return;
    // Source rows in array order; the block goes after the last one.
    const srcRows = s.tracks.map((t, i) => ({ t, i })).filter((r) => idSet.has(r.t.id));
    const lastRow = srcRows[srcRows.length - 1];
    if (!lastRow) return;
    const insertAfter = lastRow.i;
    let nextTrackId = nextId(s.tracks.map((t) => t.id));
    let nextClipId = nextId(s.tracks.flatMap((t) => t.clips.map((c) => c.id)));
    const copies: Track[] = srcRows.map(({ t: src }) => ({
      ...src,
      id: nextTrackId++,
      name: includeClips ? `${src.name} copy` : `${src.name} template`,
      effects: src.effects?.map((fx) => ({ ...fx, params: [...fx.params] })),
      clips: includeClips
        ? src.clips.map((c) => ({ ...c, id: nextClipId++, notes: c.notes.map((n) => ({ ...n })) }))
        : src.is_group
          ? []
          : [{ id: nextClipId++, start_bars: 0, length_bars: NEW_PHRASE_BARS, notes: [] }],
    }));
    history.beginTransaction();
    setSession((cur) => {
      if (!cur) return cur;
      const tracks = [...cur.tracks];
      tracks.splice(insertAfter + 1, 0, ...copies);
      return { ...cur, tracks };
    });
    clearClipSelection();
    setSelectedTrackIds(new Set<number>(copies.map((c) => c.id)));
    trackSelectAnchor = copies[0]?.id ?? null;
    setBrowserTargetTrackId(copies[0]?.id ?? null);
  }

  function handleDuplicateTrack(trackId: number) {
    handleDuplicateTracks([trackId]);
  }

  /** Duplicate a track as a "template" — channel strip (instrument, FX,
   *  volume, pan, colour, automation) is copied; clips are not. The new track
   *  starts with one empty 1-bar starter clip so it's ready to draw into.
   *  Standard "New track from this one" workflow. */
  function handleDuplicateTrackAsTemplate(trackId: number) {
    handleDuplicateTracks([trackId], { includeClips: false });
  }

  /** Duplicate the current track selection (used by the bulk context-menu
   *  item when this track is part of a multi-selection). */
  function handleDuplicateSelectedTracks() {
    handleDuplicateTracks(selectedTrackIds());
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

  /** A sound change that drops a kit's pad also drops the ducks on that
   *  pad, the way removing a track drops the ducks on the track. */
  function handleChangeInstrument(trackId: number, instrument: string) {
    history.beginTransaction();
    setSession((s) =>
      s
        ? withoutDucksOnMissingPads({
            ...s,
            tracks: s.tracks.map((t) =>
              t.id === trackId ? { ...t, instrument } : t,
            ),
          })
        : s,
    );
  }

  /** Live sound edit, such as a knob drag. It starts no undo step, so a
   *  continuous drag joins one step. */
  function handleTweakInstrument(trackId: number, instrument: string) {
    setSession((s) =>
      s
        ? withoutDucksOnMissingPads({
            ...s,
            tracks: s.tracks.map((t) =>
              t.id === trackId ? { ...t, instrument } : t,
            ),
          })
        : s,
    );
  }

  /** Prompt for a WAV file and set this track's instrument to a one-shot
   *  sample player. Lovelace's `file(path)` builtin re-pitches the sample
   *  per note pitch, so the piano roll plays the sample like a synth. The
   *  trailing `adsr` gives note-off a graceful release tail.
   *
   *  If the track still has its generic name (`track <N>`), rename it to
   *  the sample's basename so the arrangement reads naturally. A custom
   *  name is left alone. */
  /** Replace `trackId`'s instrument with a sample-instrument pointing at
   *  `path`. The track name updates only if it still looks generic
   *  (`track N`), preserving user-chosen names. */
  function replaceTrackSample(trackId: number, path: string) {
    const escaped = path.replace(/\\/g, "\\\\").replace(/"/g, '\\"');
    const expr = `file("${escaped}") -> adsr(0.0, 0.0, 1.0, 0.1)`;
    const slash = Math.max(path.lastIndexOf("/"), path.lastIndexOf("\\"));
    const base = (slash >= 0 ? path.slice(slash + 1) : path).replace(/\.[^.]+$/, "");
    history.beginTransaction();
    setSession((s) =>
      s
        ? {
            ...s,
            tracks: s.tracks.map((t) =>
              t.id === trackId
                ? {
                    ...t,
                    instrument: expr,
                    name: /^track\s+\d+$/i.test(t.name) ? base : t.name,
                  }
                : t,
            ),
          }
        : s,
    );
    void maybeFetchPeaks(trackId, expr);
  }

  async function handleLoadSampleAsInstrument(trackId: number) {
    const scopeIsCurrent = captureSongScope();
    const path = await pickSampleFile();
    if (!path || !scopeIsCurrent()) return;
    replaceTrackSample(trackId, path);
  }
  function setTrackEffects(trackId: number, effects: EffectSpec[]) {
    setSession((s) => (s ? applyTrackEffects(s, trackId, effects) : s));
  }
  /** Add / remove / reorder is its own undo step. Also drops an fx-param
   *  automation view on that track (its `fx:<i>:<j>` index may now be stale)
   *  and prunes / reindexes any macro mappings pointing at removed effects
   *  (sprint 571 guard rail). */
  function handleEffectsChainChange(trackId: number, effects: EffectSpec[]) {
    history.beginTransaction();
    setSession((s) => (s ? replaceTrackEffectChain(s, trackId, effects) : s));
  }

  /** Replace a track's macro list (add / remove / rename / remap) — its own
   *  undo step. */
  function handleChangeMacros(trackId: number, macros: Macro[]) {
    history.beginTransaction();
    setSession((s) =>
      s
        ? { ...s, tracks: s.tracks.map((t) => (t.id === trackId ? { ...t, macros } : t)) }
        : s,
    );
  }

  /** Turn a macro knob: resolve every mapping into the track's effect params +
   *  instrument. No `beginTransaction`, so a continuous drag coalesces into one
   *  undo step (mirrors the effect-rack / instrument param-tweak paths) — and
   *  the underlying sliders move + the preview re-voices for free. */
  function handleTurnMacro(trackId: number, macroIndex: number, position: number) {
    setSession((s) =>
      s
        ? {
            ...s,
            tracks: s.tracks.map((t) => (t.id === trackId ? applyMacro(t, macroIndex, position) : t)),
          }
        : s,
    );
  }

  /** Link `trackId` and `otherIds` to one shared effect chain made from
   *  `trackId`'s effects. A change on any linked track then changes them all. */
  function handleLinkTracksToChain(trackId: number, otherIds: number[]) {
    const s = session();
    if (!s) return;
    const ids = new Set<number>([trackId, ...otherIds]);
    const seed = s.tracks.find((t) => t.id === trackId);
    if (!seed) return;
    const cid = nextId((s.effect_chains ?? []).map((c) => c.id));
    const effects = seed.effects ?? [];
    const chain: EffectChain = { id: cid, source_name: seed.name, effects };
    history.beginTransaction();
    setSession((cur) =>
      cur
        ? {
            ...cur,
            effect_chains: [...(cur.effect_chains ?? []), chain],
            tracks: cur.tracks.map((t) => (ids.has(t.id) ? { ...t, effect_chain_id: cid, effects } : t)),
          }
        : cur,
    );
    showToast(linkedNotice(s.tracks.filter((t) => ids.has(t.id)).map((t) => t.name)), "success");
  }

  /** Detach a track from its shared chain (Tier 1.3 "make unique"): clears
   *  `effect_chain_id`, keeping the chain's effects copied on the track so
   *  subsequent edits stay local. Fans out to the selection. */
  function handleUnlinkTrackChain(trackId: number) {
    const ids = new Set<number>(targetTrackIds(trackId));
    history.beginTransaction();
    setSession((cur) =>
      cur
        ? {
            ...cur,
            tracks: cur.tracks.map((t) =>
              ids.has(t.id) && t.effect_chain_id != null ? { ...t, effect_chain_id: undefined } : t,
            ),
          }
        : cur,
    );
  }

  function handleToggleMute(trackId: number) {
    const next = !session()?.tracks.find((t) => t.id === trackId)?.muted;
    patchTracks(targetTrackIds(trackId), () => ({ muted: next }));
  }

  /** Mute every (non-folder) track except this one. The mute-others sibling
   *  of Solo — doesn't touch solo flags, so it can be combined with a real
   *  solo for layered A/Bs. A second call (when the track is the only
   *  unmuted one) un-mutes everything, restoring the previous state. */
  function handleIsolateTrack(trackId: number) {
    const s = session();
    if (!s) return;
    const isAlreadyIsolated = s.tracks
      .filter((t) => !t.is_group)
      .every((t) => (t.id === trackId ? !t.muted : !!t.muted));
    history.beginTransaction();
    setSession((cur) =>
      cur
        ? {
            ...cur,
            tracks: cur.tracks.map((t) =>
              t.is_group ? t : { ...t, muted: isAlreadyIsolated ? false : t.id !== trackId },
            ),
          }
        : cur,
    );
  }

  function handleChangeVolume(trackId: number, volume: number) {
    recordAutoSample({ kind: "track-vol", trackId }, volume);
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

  function handleChangeSelectedTrackVolume(trackId: number, volume: number) {
    const targets = new Set(targetTrackIds(trackId));
    if (targets.size === 1) {
      handleChangeVolume(trackId, volume);
      return;
    }
    const clamped = Math.max(0, Math.min(1.5, volume));
    patchTrackValuesLive(targets, () => ({ volume: clamped }));
  }

  function handleChangeMasterVolume(volume: number) {
    recordAutoSample({ kind: "master-vol" }, volume);
    setSession((s) => (s ? { ...s, master_volume: volume } : s));
  }

  function handleChangeMasterPan(pan: number) {
    recordAutoSample({ kind: "master-pan" }, pan);
    setSession((cur) => (cur ? { ...cur, master_pan: pan } : cur));
  }

  // --- Timeline markers (locators) -----------------------------------------
  function setMarkers(next: Marker[]) {
    setSession((s) => (s ? { ...s, markers: next.length > 0 ? next : undefined } : s));
  }

  function handleAddMarker(bar: number) {
    const cur = markers();
    const id = nextId(cur.map((m) => m.id));
    history.beginTransaction();
    setMarkers([...cur, { id, bar, name: `Marker ${id}` }]);
  }

  function handleRenameMarker(id: number, name: string) {
    history.beginTransaction();
    setMarkers(markers().map((m) => (m.id === id ? { ...m, name } : m)));
  }

  function handleDeleteMarker(id: number) {
    history.beginTransaction();
    setMarkers(markers().filter((m) => m.id !== id));
  }

  function handleMoveMarker(id: number, bar: number) {
    history.beginTransaction();
    setMarkers(markers().map((m) => (m.id === id ? { ...m, bar: Math.max(0, bar) } : m)));
  }

  function handleChangeMarkerColor(id: number, color: string | undefined) {
    history.beginTransaction();
    setMarkers(markers().map((m) => (m.id === id ? { ...m, color } : m)));
  }

  /** Seek to the Nth marker (1-based, sorted by bar). Bound to digit keys
   *  1..9 and 0 (= 10) — common workflow gesture in linear DAWs. */
  function handleJumpToMarker(index1Based: number) {
    const sorted = [...markers()].sort((a, b) => a.bar - b.bar);
    const m = sorted[index1Based - 1];
    if (!m) return;
    void transport.seek(m.bar * beatsPerBar(), songTiming());
  }

  /** Seek to the marker just before / after the playhead (sorted by bar). If
   *  there's no marker in that direction, snap to bar 0 (prev) or stay (next).
   *  Bound to Alt+←/→ — every linear DAW has a "next/prev marker" gesture. */
  function handleJumpToAdjacentMarker(direction: -1 | 1) {
    const ms = markers();
    if (ms.length === 0) {
      if (direction === -1) void transport.seek(0, songTiming());
      return;
    }
    const sorted = [...ms].sort((a, b) => a.bar - b.bar);
    const bpb = beatsPerBar();
    const here = transport.positionBeats(songTiming()) / bpb;
    const EPS = 1e-4;
    if (direction === -1) {
      const prev = [...sorted].reverse().find((m) => m.bar < here - EPS);
      void transport.seek((prev ? prev.bar : 0) * bpb, songTiming());
    } else {
      const next = sorted.find((m) => m.bar > here + EPS);
      if (next) void transport.seek(next.bar * bpb, songTiming());
    }
  }

  function handleChangeSwing(next: number) {
    history.beginTransaction();
    const v = Math.max(0, Math.min(1, next));
    setSession((s) => (s ? { ...s, swing: v < 1e-6 ? undefined : v } : s));
  }

  function handleChangePan(trackId: number, pan: number) {
    recordAutoSample({ kind: "track-pan", trackId }, pan);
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

  function handleChangeSelectedTrackPan(trackId: number, pan: number) {
    const targets = new Set(targetTrackIds(trackId));
    if (targets.size === 1) {
      handleChangePan(trackId, pan);
      return;
    }
    const clamped = Math.max(-1, Math.min(1, pan));
    patchTrackValuesLive(targets, () => ({ pan: clamped }));
  }

  /** Save a track's current instrument expression as a User preset. Prompts
   *  for a name (defaults to the track's name); the description defaults to
   *  the expression itself. Stored in localStorage via `addUserPreset`. */
  async function handleSaveTrackInstrumentAsPreset(trackId: number) {
    const t = session()?.tracks.find((t) => t.id === trackId);
    if (!t) return;
    const defaultName = t.name?.trim() || "My preset";
    const songId = workspace.activeSongId();
    const name = await enterText({ title: "Save sound as preset", label: "Preset name", value: defaultName,
      validate: (value) => value.trim() ? null : "Enter a preset name.", submitLabel: "Save" });
    if (workspace.activeSongId() !== songId || session()?.tracks.find((track) => track.id === trackId)?.instrument !== t.instrument) return;
    if (name == null || name.trim() === "") return;
    showToast(saveSoundAsPreset(name, t.instrument), "success");
    setUserPresets(userPresetList());
  }

  function handleRemoveUserPreset(name: string) {
    setUserPresets(removeUserPreset(name));
  }

  /** Save a track's full FX chain as a user-effect-chain preset. */
  async function handleSaveTrackChainAsPreset(trackId: number) {
    const t = session()?.tracks.find((t) => t.id === trackId);
    if (!t || (t.effects ?? []).length === 0) return;
    const defaultName = `${t.name?.trim() || "Chain"} fx`;
    const songId = workspace.activeSongId(), effects = structuredClone(t.effects ?? []);
    const name = await enterText({ title: "Save effect chain", label: "Chain name", value: defaultName,
      validate: (value) => value.trim() ? null : "Enter a chain name.", submitLabel: "Save" });
    if (workspace.activeSongId() !== songId) return;
    if (name == null || name.trim() === "") return;
    setUserEffectChains(addUserEffectChain(name, effects, ""));
  }

  function handleRemoveUserEffectChain(name: string) {
    setUserEffectChains(removeUserEffectChain(name));
  }

  /** Reset every level / processing parameter on `trackId` (and the whole
   *  selection when it's part of one). Clears volume / pan / transpose /
   *  delay / effects / automation back to defaults; the instrument body and
   *  clips are untouched. One undo step restores it. */
  function handleResetTrack(trackId: number) {
    const ids = targetTrackIds(trackId);
    history.beginTransaction();
    const idSet = new Set<number>(ids);
    setSession((cur) =>
      cur
        ? {
            ...cur,
            tracks: cur.tracks.map((t) =>
              idSet.has(t.id)
                ? {
                    ...t,
                    volume: 1,
                    pan: 0,
                    transpose: 0,
                    delay_beats: undefined,
                    effects: [],
                    automation: undefined,
                    automation_view: undefined,
                  }
                : t,
            ),
          }
        : cur,
    );
  }

  /** Set / clear per-track timing delay (beats; -ve = earlier, +ve = later).
   *  Pass `0` to clear. Applied to every selected track when the right-clicked
   *  track is part of the selection (so groove tweaks fan out). */
  function handleChangeTrackDelay(trackId: number, delayBeats: number) {
    const v = Math.abs(delayBeats) < 1e-6 ? undefined : delayBeats;
    history.beginTransaction();
    patchTracks(targetTrackIds(trackId), () => ({ delay_beats: v }));
  }

  /** Set / clear a track's per-track swing override (Tier 1.4). `undefined`
   *  clears it so the track inherits the session-global swing. Fans out to the
   *  whole selection when the clicked track is part of one. */
  function handleChangeTrackSwing(trackId: number, swing: number | undefined) {
    history.beginTransaction();
    patchTracks(targetTrackIds(trackId), () => ({ swing }));
  }

  function handleChangeTranspose(trackId: number, transpose: number) {
    history.beginTransaction();
    const clamped = Math.max(-48, Math.min(48, Math.round(transpose)));
    patchTracks(targetTrackIds(trackId), () => ({ transpose: clamped }));
  }

  function handleResetSelectedTrackProperties(trackId: number) {
    patchTracks(targetTrackIds(trackId), () => ({
      volume: 1,
      pan: 0,
      transpose: 0,
    }));
  }

  /** Set a track's expanded row height (clamped). Called live during the
   *  bottom-edge drag; history coalesces the run into one undo step. */
  function handleResizeTrack(trackId: number, newHeight: number) {
    const clamped = Math.max(60, Math.min(400, Math.round(newHeight)));
    setSession((s) =>
      s
        ? {
            ...s,
            tracks: s.tracks.map((t) =>
              t.id === trackId ? { ...t, height: clamped } : t,
            ),
          }
        : s,
    );
  }

  // --- Track selection -----------------------------------------------------
  /** Click on a track header. Plain = replace selection (and set the range
   *  anchor); ⌘/Ctrl = toggle; Shift = select the contiguous run from the
   *  anchor to the clicked track. Also makes the clicked track the browser
   *  sidebar's "apply to" target. */
  function handleSelectTrack(trackId: number, additive: boolean, toggle: boolean) {
    clearClipSelection();
    setBrowserTargetTrackId(trackId);
    if (!additive && !toggle) followTrackSelection(trackId);
    const s = session();
    if (toggle) {
      setSelectedTrackIds((sel) => {
        const n = new Set<number>(sel);
        if (!n.delete(trackId)) n.add(trackId);
        return n;
      });
      trackSelectAnchor = trackId;
      return;
    }
    if (additive && s && trackSelectAnchor != null) {
      const ids = s.tracks.map((t) => t.id);
      const a = ids.indexOf(trackSelectAnchor);
      const b = ids.indexOf(trackId);
      if (a >= 0 && b >= 0) {
        const [lo, hi] = a <= b ? [a, b] : [b, a];
        setSelectedTrackIds(new Set<number>(ids.slice(lo, hi + 1)));
        return;
      }
    }
    setSelectedTrackIds(new Set<number>([trackId]));
    trackSelectAnchor = trackId;
  }

  /** The tracks a header op should affect: the whole selection when `trackId`
   *  is part of a multi-selection, else just `trackId`. (Lets a single click
   *  on one selected track's M / S / lock / colour etc. fan out to all.) */
  function targetTrackIds(trackId: number): number[] {
    const sel = selectedTrackIds();
    return sel.has(trackId) && sel.size > 1 ? [...sel] : [trackId];
  }

  /** Apply continuous fader values without starting a new transaction for
   * every input event. The caller starts one transaction on pointer-down. */
  function patchTrackValuesLive(
    targets: Iterable<number>,
    patch: (track: Track) => Partial<Track>,
  ) {
    const ids = new Set(targets);
    if (ids.size === 0) return;
    setSession((current) =>
      current
        ? {
            ...current,
            tracks: current.tracks.map((track) =>
              ids.has(track.id) ? { ...track, ...patch(track) } : track,
            ),
          }
        : current,
    );
  }

  /** Merge `patch(t)` into every track in `targets` in one undo step. */
  function patchTracks(targets: Iterable<number>, patch: (t: Track) => Partial<Track>) {
    const set = new Set<number>(targets);
    if (set.size === 0) return;
    history.beginTransaction();
    setSession((s) =>
      s
        ? {
            ...s,
            tracks: s.tracks.map((t) => (set.has(t.id) ? { ...t, ...patch(t) } : t)),
          }
        : s,
    );
  }

  /** Toggle a track's mini-view (cosmetic — playback is unaffected). When the
   *  track is part of a multi-selection, all of them follow the clicked one. */
  /** Fold or unfold tracks. It only changes the view, so it is no undo step. */
  function handleToggleTrackCollapse(trackId: number) {
    const next = !session()?.tracks.find((t) => t.id === trackId)?.collapsed;
    const ids = new Set(targetTrackIds(trackId));
    history.setView((s) => ({ ...s, tracks: s.tracks.map((t) => (ids.has(t.id) ? { ...t, collapsed: next } : t)) }));
  }

  /** Toggle a track's edit lock — locked tracks pin clips against move /
   *  resize / new-clip from the lane. Context-menu actions still work. */
  /** Fold or unfold every track. It only changes the view. */
  function handleSetAllCollapsed(collapsed: boolean) {
    history.setView((s) => ({ ...s, tracks: s.tracks.map((t) => ({ ...t, collapsed })) }));
  }

  function handleToggleTrackLock(trackId: number) {
    const next = !session()?.tracks.find((t) => t.id === trackId)?.locked;
    patchTracks(targetTrackIds(trackId), () => ({ locked: next }));
  }

  /** Set a track's colour override (or clear it back to the positional
   *  auto-colour when `color === undefined`). */
  function handleChangeTrackColor(trackId: number, color: string | undefined) {
    patchTracks(targetTrackIds(trackId), () => ({ color }));
  }

  /** Map an instrument-preset category name → CSS hex colour. Distinct hues
   *  picked to read well on the dark panel; tweak as needed without breaking
   *  anything (the colour is only ever rendered, not interpreted). */
  const CATEGORY_COLORS: Record<string, string> = {
    Bass: "#c46e7a",
    Lead: "#dcc06b",
    Pluck: "#d99a5e",
    Keys: "#c89b5a",
    Organ: "#8fc06b",
    Brass: "#d9a14a",
    Pad: "#a87fdc",
    FX: "#5fb8b8",
    Bells: "#5f9fe0",
    "Synth Drums": "#8a8f99",
  };

  /** Delete every clip in the session whose `notes` array is empty. Returns
   *  the count of removed clips so the caller can surface a toast. Skips
   *  tracks that would end up with zero clips (we never want a track to
   *  reach a clipless state — the app expects ≥1 clip per non-folder track
   *  for the create-clip-via-empty-lane flow). */
  /** Rename every non-folder track whose name still looks generic ("track 3",
   *  "Untitled", whitespace-only) to the matching instrument preset's name.
   *  Tracks whose instrument doesn't match a preset, or whose name has been
   *  user-curated, are left alone. Returns the rename count for the toast. */
  function handleAutoNameTracks(): number {
    const s = session();
    if (!s) return 0;
    const isGeneric = (name: string) =>
      !name.trim() ||
      /^track\s*\d*$/i.test(name.trim()) ||
      /^untitled$/i.test(name.trim());
    let renamed = 0;
    for (const t of s.tracks) {
      if (t.is_group || !isGeneric(t.name)) continue;
      if (INSTRUMENT_PRESETS.some((p) => p.expression === t.instrument)) renamed++;
    }
    if (renamed === 0) return 0;
    history.beginTransaction();
    setSession((cur) => {
      if (!cur) return cur;
      return {
        ...cur,
        tracks: cur.tracks.map((t) => {
          if (t.is_group || !isGeneric(t.name)) return t;
          const preset = INSTRUMENT_PRESETS.find((p) => p.expression === t.instrument);
          return preset ? { ...t, name: preset.name } : t;
        }),
      };
    });
    return renamed;
  }

  /** Sort tracks alphabetically by name, with folders bundled with their
   *  members. Each top-level group (folder + its members) is treated as a
   *  unit: the folder's name decides the unit's position, members keep their
   *  internal alphabetical order. Top-level non-folder tracks slot in by
   *  their own names. Stable for ties — the original order acts as
   *  tie-breaker. */
  function handleSortTracksAlphabetically() {
    const s = session();
    if (!s) return;
    history.beginTransaction();
    setSession((cur) => {
      if (!cur) return cur;
      // Build units: each is either a top-level track or [group, …members].
      type Unit = { name: string; tracks: Track[]; originalIdx: number };
      const units: Unit[] = [];
      cur.tracks.forEach((t, idx) => {
        if (t.group_id != null) return; // folded into its group below
        if (t.is_group) {
          const members = cur.tracks.filter((x) => x.group_id === t.id);
          // Sort members alphabetically within the group.
          members.sort((a, b) => a.name.localeCompare(b.name));
          units.push({ name: t.name, tracks: [t, ...members], originalIdx: idx });
        } else {
          units.push({ name: t.name, tracks: [t], originalIdx: idx });
        }
      });
      units.sort((a, b) => {
        const c = a.name.localeCompare(b.name);
        return c !== 0 ? c : a.originalIdx - b.originalIdx;
      });
      return { ...cur, tracks: units.flatMap((u) => u.tracks) };
    });
  }

  /** Reset every non-folder track's row height to the default, and uncollapse
   *  anything currently collapsed. Cheap cleanup after an exploratory session
   *  where heights have drifted out of uniformity. */
  function handleResetTrackHeights() {
    history.beginTransaction();
    setSession((cur) =>
      cur
        ? {
            ...cur,
            tracks: cur.tracks.map((t) =>
              t.is_group ? t : { ...t, height: undefined, collapsed: false },
            ),
          }
        : cur,
    );
  }

  function handleRemoveEmptyClips(): number {
    const s = session();
    if (!s) return 0;
    let removed = 0;
    for (const t of s.tracks) {
      if (t.is_group) continue;
      const empties = t.clips.filter((c) => c.notes.length === 0).length;
      if (empties === t.clips.length) continue; // would leave the track clipless
      removed += empties;
    }
    if (removed === 0) return 0;
    history.beginTransaction();
    setSession((cur) => {
      if (!cur) return cur;
      return {
        ...cur,
        tracks: cur.tracks.map((t) => {
          if (t.is_group) return t;
          const kept = t.clips.filter((c) => c.notes.length > 0);
          if (kept.length === 0 || kept.length === t.clips.length) return t;
          return { ...t, clips: kept };
        }),
      };
    });
    return removed;
  }

  /** Walk every non-folder track and set its colour to the hue tied to the
   *  instrument's preset category. Tracks whose instrument expression doesn't
   *  match any preset are left alone (their existing colour stays). */
  function handleAutoColorTracksByCategory() {
    history.beginTransaction();
    setSession((cur) => {
      if (!cur) return cur;
      return {
        ...cur,
        tracks: cur.tracks.map((t) => {
          if (t.is_group) return t;
          const preset = INSTRUMENT_PRESETS.find((p) => p.expression === t.instrument);
          const color = preset ? CATEGORY_COLORS[preset.category] : undefined;
          return color ? { ...t, color } : t;
        }),
      };
    });
  }

  function handleToggleSolo(trackId: number, exclusive?: boolean) {
    if (exclusive) {
      // Alt-click — clear every other solo, force this track on. Toggles off
      // when the track is already the sole soloed one.
      const s = session();
      if (!s) return;
      const t = s.tracks.find((t) => t.id === trackId);
      if (!t) return;
      const isOnlySoloed = !!t.solo && s.tracks.every((x) => !x.solo || x.id === trackId);
      const target = !isOnlySoloed;
      history.beginTransaction();
      setSession((cur) =>
        cur
          ? {
              ...cur,
              tracks: cur.tracks.map((tt) => ({
                ...tt,
                solo: tt.id === trackId ? target : false,
              })),
            }
          : cur,
      );
      return;
    }
    const next = !session()?.tracks.find((t) => t.id === trackId)?.solo;
    patchTracks(targetTrackIds(trackId), () => ({ solo: next }));
  }

  /** Remove every track in `ids` in one undo step, cleaning up the clip /
   *  track selections, the piano roll, and the library / effect-rack overlays
   *  if any of their tracks went. */
  function handleRemoveTracks(ids: Iterable<number>) {
    const idSet = new Set<number>(ids);
    if (idSet.size === 0) return;
    const recordingTarget = recordingJournal.target();
    if (recordingTarget != null && idSet.has(recordingTarget)) {
      showToast("Stop or cancel recording before removing its armed track", "warn", 5000);
      return;
    }
    const removedNames = (session()?.tracks ?? []).filter((t) => idSet.has(t.id)).map((t) => t.name);
    history.beginTransaction();
    // eslint-disable-next-line solid/reactivity -- setSession runs this updater at once, inside the handler that removes the tracks
    setSession((s) => {
      if (!s) return s;
      const removedClipIds = new Set<number>();
      for (const t of s.tracks) {
        if (idSet.has(t.id)) for (const c of t.clips) removedClipIds.add(c.id);
      }
      // Removing a folder track ungroups its members rather than deleting them.
      const next = {
        ...s,
        tracks: s.tracks
          .filter((t) => !idSet.has(t.id))
          .map((t) => (t.group_id != null && idSet.has(t.group_id) ? { ...t, group_id: undefined } : t)),
        ...(s.ducks ? { ducks: ducksWithoutTracks(s.ducks, s.tracks, idSet, s.buses ?? []) } : {}),
      };
      const editedClipId = clipIdForEditor(editorTarget());
      if (editedClipId != null && removedClipIds.has(editedClipId)) setEditorTarget(null);
      setSelectedClipIds((sel) => new Set<number>([...sel].filter((id) => !removedClipIds.has(id))));
      setSelectedTrackIds((sel) => new Set<number>([...sel].filter((id) => !idSet.has(id))));
      if (trackSelectAnchor != null && idSet.has(trackSelectAnchor)) trackSelectAnchor = null;
      const subject = panelSubject();
      if (subject?.kind === "track" && idSet.has(subject.trackId)) setPanelSubject(null);
      if (motionTarget() && idSet.has(motionTarget()!.trackId)) setMotionTarget(null);
      if (macroPanelTrackId() != null && idSet.has(macroPanelTrackId()!)) setMacroPanelTrackId(null);
      return next;
    });
    if (browserTargetTrackId() != null && idSet.has(browserTargetTrackId()!)) {
      setBrowserTargetTrackId(null);
    }
    history.beginTransaction();
    if (removedNames.length > 0) {
      const notice = removedNames.length === 1 ? `Deleted track ${removedNames[0]}.` : `Deleted ${removedNames.length} tracks.`;
      showToast(notice, "info", 8000, { label: "Undo", run: () => stepHistory("undo") });
    }
  }

  function handleRemoveTrack(trackId: number) {
    handleRemoveTracks([trackId]);
  }

  /** Remove the current track selection (keyboard / context menu) in one
   *  undo step. No-op if nothing's selected. */
  function handleRemoveSelectedTracks() {
    handleRemoveTracks(selectedTrackIds());
  }

  /** Wrap `ids` (the current track selection, normally) in a new group/folder
   *  track. Group tracks among `ids` are skipped (no nested folders). The new
   *  folder is inserted at the position of the first member; the members follow
   *  it as a contiguous block. The folder becomes the selection. */
  function handleGroupTracks(ids: Iterable<number>) {
    const s = session();
    if (!s) return;
    // Members: the requested tracks that are real (not folders), in array order.
    const wanted = new Set<number>(ids);
    const memberRows = s.tracks
      .map((t, i) => ({ t, i }))
      .filter((r) => wanted.has(r.t.id) && !r.t.is_group);
    const [firstRow] = memberRows;
    if (!firstRow) return;
    const groupId = nextId(s.tracks.map((t) => t.id));
    const groupCount = s.tracks.filter((t) => t.is_group).length;
    const groupTrack: Track = {
      id: groupId,
      name: `Group ${groupCount + 1}`,
      instrument: "",
      clips: [],
      is_group: true,
      color: CLIP_COLORS[groupCount % CLIP_COLORS.length],
    };
    const memberIds = new Set<number>(memberRows.map((r) => r.t.id));
    const firstIdx = firstRow.i;
    history.beginTransaction();
    setSession((cur) => {
      if (!cur) return cur;
      // Re-parent members; everything else keeps its group_id.
      const reparented = cur.tracks.map((t) =>
        memberIds.has(t.id) ? { ...t, group_id: groupId } : t,
      );
      const members = reparented.filter((t) => memberIds.has(t.id));
      const rest = reparented.filter((t) => !memberIds.has(t.id));
      // Insert [group, ...members] where the first member used to be — i.e.
      // after however many *non-member* rows preceded it in the original array.
      const insertAt = cur.tracks.slice(0, firstIdx).filter((t) => !memberIds.has(t.id)).length;
      const tracks = [...rest.slice(0, insertAt), groupTrack, ...members, ...rest.slice(insertAt)];
      return { ...cur, tracks };
    });
    clearClipSelection();
    setSelectedTrackIds(new Set<number>([groupId]));
    trackSelectAnchor = groupId;
    setBrowserTargetTrackId(null);
  }

  function handleGroupSelectedTracks() {
    handleGroupTracks(selectedTrackIds());
  }

  /** Drop a dragged track (or the whole selection, if it's part of one) at
   *  a place in the track list. The place decides its group. */
  function handleDropTracks(trackId: number, drop: TrackDrop) {
    const ids = new Set(targetTrackIds(trackId));
    history.beginTransaction();
    setSession((cur) => (cur ? { ...cur, tracks: dropTracks(cur.tracks, ids, drop) } : cur));
  }

  /** Move a track (or the whole selection, if it's part of one) into a group,
   *  after the group's members. */
  function handleMoveTracksToGroup(trackId: number, groupId: number) {
    const ids = new Set(targetTrackIds(trackId));
    history.beginTransaction();
    setSession((cur) => (cur ? { ...cur, tracks: moveTracksToGroup(cur.tracks, ids, groupId) } : cur));
  }

  /** Pull a track (or the whole selection, if it's part of one) out of its
   *  group/folder — `group_id` is cleared, the track stays where it is. */
  function handleRemoveFromGroup(trackId: number) {
    patchTracks(targetTrackIds(trackId), () => ({ group_id: undefined }));
  }

  /** Replace an automation curve. `param` is either a track transform
   *  (`"volume"` / `"pan"` → `track.automation`) or `"fx:<i>:<j>"` → effect
   *  `i`'s param `j` (`effect.param_automation`). An empty list clears it,
   *  dropping the enclosing map when no curves remain. */
  function handleChangeAutomation(trackId: number, param: string, points: AutoPoint[]) {
    const sorted = points.slice().sort((a, b) => a.beat - b.beat);
    const soundMatch = /^sfx:(\d+):(\d+)$/.exec(param);
    if (soundMatch) { changeSoundCurve(trackId, Number(soundMatch[1]), Number(soundMatch[2]), sorted); return; }
    const macroMatch = /^macro:(\d+)$/.exec(param);
    if (macroMatch) {
      history.beginTransaction();
      setSession((s) => s ? { ...s, tracks: s.tracks.map((t) => (t.id === trackId ? withMacroCurve(t, Number(macroMatch[1]), sorted) : t)) } : s);
      return;
    }
    history.beginTransaction();
    const fxMatch = /^fx:(\d+):(\d+)$/.exec(param);
    setSession((s) => {
      if (!s) return s;
      const target = s.tracks.find((t) => t.id === trackId);
      if (!target) return s;
      if (fxMatch) {
        const ei = Number(fxMatch[1]);
        const pj = Number(fxMatch[2]);
        const effects = (target.effects ?? []).map((fx, i) => {
          if (i !== ei) return fx;
          const pa: Record<number, AutoPoint[]> = { ...(fx.param_automation ?? {}) };
          if (points.length === 0) delete pa[pj];
          else pa[pj] = sorted;
          return { ...fx, param_automation: Object.keys(pa).length ? pa : undefined };
        });
        // Effect chains are shared state: automation must update the canonical
        // chain and every denormalised track cache, just like a static FX edit.
        return applyTrackEffects(s, trackId, effects);
      }
      const tracks = s.tracks.map((t) => {
        if (t.id !== trackId) return t;
        const auto: Record<string, AutoPoint[]> = { ...(t.automation ?? {}) };
        if (points.length === 0) delete auto[param];
        else auto[param] = sorted;
        return { ...t, automation: Object.keys(auto).length ? auto : undefined };
      });
      return { ...s, tracks };
    });
  }

  /** Write the curve of value `paramIdx` of effect `effectIdx` inside the
   *  one sound track `trackId` plays. The curve lives in the sound's text, so
   *  it plays wherever the sound plays. One undo step. */
  function changeSoundCurve(trackId: number, effectIdx: number, paramIdx: number, points: AutoPoint[]) {
    const current = session();
    const track = current?.tracks.find((t) => t.id === trackId);
    const sounds = current && track ? trackSounds(current, track) : [];
    const sound = sounds.length === 1 ? sounds[0] : undefined;
    if (!sound?.expression) return;
    const effects = readSoundExpressionEffects(sound.expression).effects.map((fx, i) => {
      if (i !== effectIdx) return fx;
      const pa: Record<number, AutoPoint[]> = { ...(fx.param_automation ?? {}) };
      if (points.length === 0) delete pa[paramIdx];
      else pa[paramIdx] = points;
      return { ...fx, param_automation: Object.keys(pa).length ? pa : undefined };
    });
    const expression = writeSoundExpressionEffects(sound.expression, effects);
    if (sound.instrumentId != null) {
      const id = sound.instrumentId;
      mutateWorkspace((s) => updateInstrumentDefinition(s, id, { expression }));
    } else handleChangeInstrument(trackId, expression);
  }

  /** Show the curve of a value of an effect inside track `trackId`'s sound
   *  on the track's lane. */
  function handleAutomateSoundParam(trackId: number, effectIdx: number, paramIdx: number) {
    history.setView((cur) => ({
      ...cur,
      tracks: cur.tracks.map((t) => (t.id === trackId ? { ...t, automation_view: `sfx:${effectIdx}:${paramIdx}` } : t)),
    }));
  }

  /** Show an effect value's curve on its track's lane. Opening adds no
   *  points: the curve starts with the first point drawn, so a look leaves
   *  the value's slider free. */
  function handleAutomateParam(trackId: number, effectIdx: number, paramIdx: number) {
    history.setView((cur) => ({
      ...cur,
      tracks: cur.tracks.map((t) => (t.id === trackId ? { ...t, automation_view: `fx:${effectIdx}:${paramIdx}` } : t)),
    }));
  }

  /** Show a master effect value's curve in the floating master-automation
   *  panel. Opening adds no points, as for a track effect. */
  function handleAutomateMasterParam(effectIdx: number, paramIdx: number) {
    history.beginTransaction();
    setSession((cur) => (cur ? { ...cur, master_automation_view: `fx:${effectIdx}:${paramIdx}` } : cur));
  }

  /** Replace the master FX curve at the current `master_automation_view`. */
  function handleSetMasterCurve(points: AutoPoint[]) {
    const s = session();
    if (!s?.master_automation_view) return;
    const m = /^fx:(\d+):(\d+)$/.exec(s.master_automation_view);
    if (!m) return;
    const effectIdx = Number(m[1]);
    const paramIdx = Number(m[2]);
    setSession((cur) => {
      if (!cur) return cur;
      const next = (cur.master_effects ?? []).map((e, i) => {
        if (i !== effectIdx) return e;
        const pa: Record<number, AutoPoint[]> = { ...(e.param_automation ?? {}) };
        pa[paramIdx] = points;
        return { ...e, param_automation: pa };
      });
      return { ...cur, master_effects: next };
    });
  }

  /** Open the master volume curve in the floating master-automation panel.
   *  Opening adds no points: the curve starts with the first point drawn,
   *  so a look leaves the master fader as it was. */
  function handleAutomateMasterVolume() {
    history.beginTransaction();
    setSession((s) => (s ? { ...s, master_automation_view: "volume" } : s));
  }

  /** Replace the master volume curve at the current `master_automation_view`. */
  function handleSetMasterVolumeCurve(points: AutoPoint[]) {
    setSession((s) =>
      s
        ? {
            ...s,
            master_automation: { ...(s.master_automation ?? {}), volume: points },
          }
        : s,
    );
  }

  /** Open the master pan curve in the floating master-automation panel.
   *  Opening adds no points, as for the volume. */
  function handleAutomateMasterPan() {
    history.beginTransaction();
    setSession((s) => (s ? { ...s, master_automation_view: "pan" } : s));
  }

  function handleSetMasterPanCurve(points: AutoPoint[]) {
    setSession((s) =>
      s
        ? {
            ...s,
            master_automation: { ...(s.master_automation ?? {}), pan: points },
          }
        : s,
    );
  }

  /** Close the master-automation panel (clears `master_automation_view`; the
   *  curve data stays so re-opening continues editing). */
  function handleCloseMasterAutomation() {
    history.beginTransaction();
    setSession((s) => (s ? { ...s, master_automation_view: undefined } : s));
  }

  /** Show a track's volume or pan curve on its lane in the arrangement. The
   *  Mixer closes and the arrangement opens, so the curve is in view. Showing
   *  a curve adds no points: a curve starts with the first point drawn. */
  function handleOpenTrackCurve(trackId: number, param: "volume" | "pan") {
    setShowMixer(false);
    if (!showArrangement()) void openSong();
    if (session()?.tracks.find((t) => t.id === trackId)?.automation_view !== param) handleSetAutomationView(trackId, param);
    requestAnimationFrame(() => {
      document.querySelector(`[data-track-row="${trackId}"]`)?.scrollIntoView({ block: "nearest" });
    });
  }

  /** Show / hide an automation overlay on a track's lane (cosmetic). */
  function handleSetAutomationView(trackId: number, param: string | undefined) {
    history.setView((s) => ({ ...s, tracks: s.tracks.map((t) => (t.id === trackId ? { ...t, automation_view: param } : t)) }));
  }

  /** Dissolve a group/folder track: its members become top-level tracks (kept
   *  in place), and the folder row itself is removed. */
  function handleUngroupGroup(groupId: number) {
    history.beginTransaction();
    setSession((s) => {
      if (!s) return s;
      const tracks = s.tracks
        .filter((t) => t.id !== groupId)
        .map((t) => (t.group_id === groupId ? { ...t, group_id: undefined } : t));
      return { ...s, tracks };
    });
    setSelectedTrackIds((sel) => new Set<number>([...sel].filter((id) => id !== groupId)));
    if (trackSelectAnchor === groupId) trackSelectAnchor = null;
    if (browserTargetTrackId() === groupId) setBrowserTargetTrackId(null);
  }

  function mutateWorkspace(update: (current: Session) => Session, discrete = true) {
    if (discrete) history.beginTransaction();
    setCanonicalSession((current) => current ? update(current) : current);
  }

  function phraseCardBounds(phraseId: number) {
    return phraseWorkspaceEl?.querySelector<HTMLElement>(`[data-phrase-id="${phraseId}"]`)?.getBoundingClientRect();
  }

  function phraseZoomTransform() {
    const target = phraseEditorEl?.getBoundingClientRect();
    if (!target || !phraseOrigin) return "scale(.92)";
    return `translate(${phraseOrigin.left - target.left}px, ${phraseOrigin.top - target.top}px) scale(${phraseOrigin.width / target.width}, ${phraseOrigin.height / target.height})`;
  }

  createEffect(on(editorTarget, (target) => {
    if (target == null) return;
    setSongHasFocus(false);
    if (!rollZoomChosen) { setRollPixelsPerBeat(untrack(pixelsPerBeat)); rollZoomChosen = true; }
  }, { defer: true }));
  /** Follows the pane a press lands in, for keys that act on one pane. */
  function followPressedPane(event: PointerEvent) {
    const hit = event.target instanceof Node ? event.target : null;
    if (!hit) return;
    if (phraseEditorEl?.contains(hit)) setSongHasFocus(false);
    else if (arrangementScrollEl?.contains(hit)) setSongHasFocus(true);
  }
  window.addEventListener("pointerdown", followPressedPane, true);
  onCleanup(() => window.removeEventListener("pointerdown", followPressedPane, true));

  function openPhrase(phraseId: number, origin?: { left: number; top: number; width: number; height: number }) {
    phraseTransition?.cancel();
    phraseClosing = false;
    phraseOrigin = origin ?? phraseCardBounds(phraseId);
    const phrase = session()?.patterns?.find((item) => item.id === phraseId);
    const width = phraseWorkspaceEl?.clientWidth ?? 1000;
    phraseEntryZoom = Math.max(MIN_PIXELS_PER_BEAT, Math.min(96, (width - 90) / Math.max(4, phrase?.length_beats ?? 16)));
    phraseExitProgress = 1;
    setRollPixelsPerBeat(phraseEntryZoom);
    rollZoomChosen = true;
    setSelectedPhraseId(phraseId);
    playback.chooseTarget({ kind: "phrase", id: phraseId });
    noteEditorOpened();
    setEditorTarget(phraseEditorTarget(phraseId));
    requestAnimationFrame(() => {
      if (!phraseEditorEl || phraseIdForEditor(editorTarget()) !== phraseId) return;
      if (!window.matchMedia("(prefers-reduced-motion: reduce)").matches) {
        phraseTransition = phraseEditorEl.animate([
          { transform: phraseZoomTransform(), opacity: .2, borderRadius: "16px" },
          { transform: "none", opacity: 1, borderRadius: "0px" },
        ], { duration: 340, easing: "cubic-bezier(.2,.8,.2,1)" });
      }
      phraseEditorEl.focus({ preventScroll: true });
    });
  }

  function createCanvasPhrase(instrumentId: number, position: { x: number; y: number }) {
    let createdId: number | undefined;
    workspace.editProject((project) => {
      const result = createPhrase(projectSongSession(project, workspace.activeSongId()!)!, { instrumentId, canvasPosition: position });
      createdId = result.phraseId;
      const updated = commitSongSession(project, workspace.activeSongId()!, result.session);
      return addLoosePhrase(updated, result.phraseId, position);
    });
    if (createdId != null) openPhrase(createdId);
  }

  /** The phrase a candidate preset is heard with while replacing a shared sound. */
  function sharedPresetSource() {
    const target = soundTarget(), current = session();
    return target?.kind === "shared" && current
      ? sharedPresetContext(current, target.instrumentId, target.phraseId ?? selectedPhraseId())?.materialLabel
      : undefined;
  }

  /** Hear `expression` in place of the sound the Track panel edits. A
   *  failure names the sound heard, not the track it borrows to play. */
  function auditionPresetForSoundTarget(expression: string, name?: string) {
    const target = soundTarget(), current = session();
    if (target?.kind !== "shared" || !current) {
      void playBrowserAudition(prepareStandalonePresetAudition(expression, name), 1);
      return;
    }
    const audition = prepareSharedPresetAudition(current, target.instrumentId, expression, target.phraseId ?? selectedPhraseId());
    if (!audition) return;
    const named = name ? { ...audition, session: { ...audition.session, tracks: audition.session.tracks.map((t) => (t.id === audition.trackId ? { ...t, name } : t)) } } : audition;
    void playBrowserAudition(named, audition.trackId);
  }

  function addSharedInstrument(expression: string, name?: string) {
    mutateWorkspace((current) => addSoundToWorkspace(current, expression, name));
  }

  function dropCanvasInstrument(expression: string, position: { x: number; y: number }, name?: string) {
    let createdId: number | undefined;
    workspace.editProject((project) => {
      const songId = workspace.activeSongId()!;
      const current = projectSongSession(project, songId)!;
      const sound = createOrReuseInstrument(current, instrumentInput(expression, name));
      const phrase = createPhrase(sound.session, { instrumentId: sound.instrumentId, canvasPosition: position });
      createdId = phrase.phraseId;
      return addLoosePhrase(commitSongSession(project, songId, phrase.session), phrase.phraseId, position);
    });
    if (createdId != null) openPhrase(createdId);
    setAddingSharedSound(false);
  }

  /** Undo or redo one edit. The views stay as they are, and a notice says
   *  what changed, such as "Undid: Saw Bass volume". */
  function stepHistory(direction: "undo" | "redo", skipped = 0) {
    if (recording() || countingIn()) {
      showToast(`Stop or cancel recording before you ${direction}.`, "warn", 4000);
      return;
    }
    if (direction === "undo" ? !history.canUndo() : !history.canRedo()) {
      showToast(direction === "undo" ? "Nothing to undo" : "Nothing to redo", "info", 2000);
      return;
    }
    const before = workspace.project();
    void songNavigation.historyStep(direction === "undo" ? history.undo : history.redo).then((done) => {
      const after = workspace.project();
      if (!done || !before || !after) return;
      // Name the edit as the person made it: from the older state to the newer.
      const edit = before === after ? null : direction === "undo" ? describeEdit(after, before) : describeEdit(before, after);
      // A step that changed nothing a person can see is passed over.
      if (edit == null) { if (skipped < 20) stepHistory(direction, skipped + 1); return; }
      showToast(`${direction === "undo" ? "Undid" : "Redid"}: ${edit}`, "info", 2500);
    });
  }

  let sourceApplyBusy = false;
  function clearSongScopedUi() {
    clearPanelSound(); setPanelSubject(null);
    setRevealedPlacementTrackId(null);
    setUsagePhraseId(null);
    clearClipSelection(); clearTrackSelection(); setEditorTarget(null);
    setSoundAssignmentPhraseIds([]);
    setArmedTrackId(null);
    setMotionTarget(null); setMacroPanelTrackId(null);
    setShowMixer(false); setShowPatch(false); setShowSource(false); setEmitted("");
    setSamplePeaks({}); setClipPeaks({}); setClipDurations({});
    if (arrangementScrollEl) arrangementScrollEl.scrollLeft = 0;
  }
  const songNavigation = createSongNavigation({
    activeSongId: workspace.activeSongId, session, selectSong: workspace.selectSong,
    canLeave: () => {
      const blocked = songSwitchBlockedMessage({ recording: recording() || countingIn(), sourceDraft: sourceDraftState() != null || sourceApplyBusy });
      if (blocked) showToast(blocked, "warn");
      return blocked == null;
    },
    stopPreview: finalizeAutoGesture,
    stopTransport: playback.stopForSongChange, invalidateRender: transport.invalidateRender,
    clearScopedUi: clearSongScopedUi, restoreLoop: restoreLoopFromSession,
    transitionEnded: playback.resumeAfterSongChange,
  });
  // The agent link: an agent reads and changes the song in this window
  // through `lovelace-daw mcp`. Its change is an ordinary edit, one undo step.
  let pointerHeld = false;
  const agentLink = createAgentLink({
    session,
    project: workspace.project,
    songId: workspace.activeSongId,
    video: activeVideo,
    applyVideoEdit: changeVideo,
    songName: () => workspace.project()?.songs.find((song) => song.id === workspace.activeSongId())?.name ?? "Song",
    projectPath,
    unsaved: hasUnsavedWork,
    gestureActive: () => pointerHeld || history.stepOpen(),
    busy: () => (recording() || countingIn() ? "recording" : sourceDraftState() != null || sourceApplyBusy ? "source" : null),
    applyEdit: (next) => {
      history.beginTransaction();
      setSession(next);
      history.beginTransaction();
    },
    undo: () => { void songNavigation.historyStep(history.undo); },
    selectedTrackIds,
    panelSubject: () => (dockOpen() && dockTab() === "track" ? panelSubject() : null),
    playing: () => transport.state() === "playing",
    playheadBeats: () => transport.positionBeats(songTiming()),
    loopRegion: transport.loopRegion,
    loopOn: transport.loopEnabled,
  });
  onMount(() => {
    const press = () => { pointerHeld = true; };
    const release = () => { pointerHeld = false; };
    window.addEventListener("pointerdown", press, true);
    window.addEventListener("pointerup", release, true);
    window.addEventListener("pointercancel", release, true);
    window.addEventListener("blur", release);
    onCleanup(() => {
      window.removeEventListener("pointerdown", press, true);
      window.removeEventListener("pointerup", release, true);
      window.removeEventListener("pointercancel", release, true);
      window.removeEventListener("blur", release);
    });
    removeOnCleanup(listen<AgentRequest>(AGENT_REQUEST_EVENT, (event) => {
      const request = event.payload;
      void agentLink.handle(request)
        .catch((error: unknown): AgentReply => ({ error: `The window could not take the call: ${String(error)}` }))
        .then((reply) => invoke("agent_reply", { id: request.id, reply }))
        .catch((error: unknown) => console.error("agent reply failed", error));
    }));
  });
  async function openSong(songId = workspace.activeSongId()!, options: CanvasOpenSongOptions | "default" | "zoom" | "drag" = "default"): Promise<boolean> {
    if (typeof options !== "string") setCanvasView(options.canvasView);
    songTransition?.cancel();
    songTransition = undefined;
    songClosing = false;
    if (!await songNavigation.openSong(songId)) return false;
    playback.chooseTarget({ kind: "song", id: songId });
    setEditorTarget(null);
    const intent = typeof options === "string" ? options : options.intent;
    songOrigin = typeof options === "string" ? undefined : options.origin;
    setArrangementPresentation(presentationForSongOpen(intent));
    songExitProgress = 1;
    setShowArrangement(true);
    if (intent !== "drag" && songOrigin) requestAnimationFrame(() => {
      if (!songWorkspaceEl || !songOrigin || window.matchMedia("(prefers-reduced-motion: reduce)").matches) return;
      const target = songWorkspaceEl.getBoundingClientRect();
      songTransition?.cancel();
      songTransition = songWorkspaceEl.animate([
        { transform: `translate(${songOrigin.left - target.left}px, ${songOrigin.top - target.top}px) scale(${songOrigin.width / target.width}, ${songOrigin.height / target.height})`, opacity: .2, borderRadius: "16px" },
        { transform: "none", opacity: 1, borderRadius: "0px" },
      ], { duration: 300, easing: "cubic-bezier(.2,.8,.2,1)" });
    });
    return true;
  }

  function closeSong() {
    if (songClosing) return;
    if (!songWorkspaceEl || !songOrigin || arrangementPresentation() === "split" || window.matchMedia("(prefers-reduced-motion: reduce)").matches) {
      songTransition?.cancel(); songTransition = undefined; songClosing = false; setShowArrangement(false); return;
    }
    songClosing = true;
    songTransition?.cancel();
    const target = songWorkspaceEl.getBoundingClientRect();
    const closing = songWorkspaceEl.animate([
      { transform: "none", opacity: 1, borderRadius: "0px" },
      { transform: `translate(${songOrigin.left - target.left}px, ${songOrigin.top - target.top}px) scale(${songOrigin.width / target.width}, ${songOrigin.height / target.height})`, opacity: 0, borderRadius: "16px" },
    ], { duration: 240, easing: "cubic-bezier(.4,0,.2,1)", fill: "forwards" });
    songTransition = closing;
    closing.onfinish = () => {
      if (songTransition !== closing) return;
      songTransition = undefined; songClosing = false; setShowArrangement(false);
    };
  }

  async function revealPhrasePlacement(songId: number, trackId: number, clipId: number) {
    if (!await openSong(songId)) return;
    const track = session()?.tracks.find((item) => item.id === trackId);
    if (!track?.clips.some((clip) => clip.id === clipId)) return;
    handleSelectTrack(trackId, false, false);
    selectClips([clipId]);
    setRevealedPlacementTrackId(trackId);
    requestAnimationFrame(() => {
      const element = arrangementScrollEl?.querySelector<HTMLElement>(`[data-clip-id="${clipId}"]`);
      element?.scrollIntoView({ block: "nearest", inline: "center", behavior: "smooth" });
      element?.focus({ preventScroll: true });
    });
  }

  function createCanvasSong(position: { x: number; y: number }) {
    workspace.editProject((project) => createSong(project, { canvasPosition: position }).project);
  }

  async function focusCanvasSong(songId: number) {
    if (!await songNavigation.openSong(songId)) return false;
    playback.chooseTarget({ kind: "song", id: songId });
    setEditorTarget(null);
    setShowArrangement(false);
    return true;
  }

  function transferCanvasOccurrence(source: PlacementSource, target: PlacementTarget, mode: "move" | "copy" | "repeat") {
    const current = workspace.project();
    if (!current) return;
    const preview = transferPlacement(current, { source, target, mode });
    if (preview.error) { showToast(preview.error, "warn"); return; }
    let error: string | undefined;
    let selectedPhrase: number | undefined;
    workspace.editProject((project) => {
      const result = transferPlacement(project, { source, target, mode });
      error = result.error;
      const selection = result.selection;
      if (selection?.kind === "loose") selectedPhrase = result.project.loose_placements?.find((item) => item.id === selection.id)?.clip.pattern_id;
      else if (selection?.kind === "song") selectedPhrase = result.project.songs.find((song) => song.id === selection.songId)?.tracks.find((track) => track.id === selection.trackId)?.clips.find((clip) => clip.id === selection.clipId)?.pattern_id;
      return result.project;
    });
    if (error) showToast(error, "warn");
    else if (selectedPhrase != null) setSelectedPhraseId(selectedPhrase);
  }

  function placePhraseInSong(phraseId: number, songId: number, trackId?: number, startBars = 0, y?: number) {
    workspace.editProject((project) => {
      const target = projectSongSession(project, songId);
      if (!target) return project;
      const placed = placePhrase(target, phraseId, { trackId, startBars });
      if (placed.clipId == null) return project;
      const committed = commitSongSession(project, songId, placed.session);
      return y == null ? committed : { ...committed, songs: committed.songs.map((song) => song.id !== songId ? song : ({ ...song,
        tracks: song.tracks.map((track) => ({ ...track, clips: track.clips.map((clip) => clip.id === placed.clipId ? { ...clip, canvas_y: y } : clip) })) })) };
    });
  }

  function dropSoundInSong(instrument: { id?: number; expression?: string; name?: string }, songId: number, trackId?: number, startBars = 0, y?: number) {
    let placement: { trackId: number; clipId: number } | undefined;
    workspace.editProject((project) => {
      const target = projectSongSession(project, songId);
      if (!target) return project;
      const sound = instrument.id != null ? { session: target, instrumentId: instrument.id }
        : instrument.expression ? createOrReuseInstrument(target, instrumentInput(instrument.expression, instrument.name)) : null;
      if (!sound || !sound.session.instruments?.some((item) => item.id === sound.instrumentId)) return project;
      const phrase = createPhrase(sound.session, { instrumentId: sound.instrumentId, canvasPosition: { x: 52, y: Math.max(20, ...(sound.session.patterns ?? []).map((phrase) => (phrase.canvas_position?.y ?? 0) + 150)) } });
      const placed = placePhrase(phrase.session, phrase.phraseId, { trackId, startBars });
      if (placed.clipId == null || placed.trackId == null) return project;
      placement = { trackId: placed.trackId, clipId: placed.clipId };
      const committed = commitSongSession(project, songId, placed.session);
      return y == null ? committed : { ...committed, songs: committed.songs.map((song) => song.id === songId
        ? { ...song, tracks: song.tracks.map((track) => ({ ...track, clips: track.clips.map((clip) => clip.id === placed.clipId ? { ...clip, canvas_y: y } : clip) })) }
        : song) };
    });
    return placement;
  }

  /** A sound's plus button on the canvas: a new phrase goes on the track
   *  that already plays the sound, after its last clip. A new track is made
   *  only when no track plays it. */
  function addPhraseForSound(instrumentId: number, songId: number) {
    const project = workspace.project();
    const song = project ? projectSongSession(project, songId) : undefined;
    const place = song ? placeForNewPhrase(song, instrumentId) : undefined;
    return dropSoundInSong({ id: instrumentId }, songId, place?.trackId, place?.startBars ?? 0);
  }

  function assignExpressionToPhrase(phraseId: number, expression: string, name?: string) {
    mutateWorkspace((current) => {
      const sound = createOrReuseInstrument(current, instrumentInput(expression, name));
      return assignPhraseInstrument(sound.session, phraseId, sound.instrumentId).session;
    });
  }

  async function assignInstrumentToPlacement(instrument: number | string, clipId: number, name?: string) {
    const current = session();
    const track = current?.tracks.find((track) => track.clips.some((clip) => clip.id === clipId));
    const clip = track?.clips.find((clip) => clip.id === clipId);
    if (!track || track.locked || clip?.locked || clip?.pattern_id == null) return;
    const phraseId = clip.pattern_id;
    const songId = workspace.activeSongId();
    const useCount = patternInstanceCount(phraseId);
    let scope: "placement" | "shared" = "shared";
    if (useCount > 1) {
      const chosen = await choose({ title: "Change phrase sound", message: `This phrase is used in ${useCount} clips.`, options: [
        { value: "placement", label: "Only this clip", description: "Make a variation here with the new sound.", primary: true },
        { value: "shared", label: `All ${useCount} clips`, description: "Change the sound of the shared phrase." },
      ] });
      if (chosen == null || workspace.activeSongId() !== songId) return;
      scope = chosen;
    }
    let effectivePhraseId: number | undefined;
    mutateWorkspace((current) => {
      const sound = typeof instrument === "string" ? createOrReuseInstrument(current, instrumentInput(instrument, name))
        : { session: current, instrumentId: instrument };
      const result = assignPlacementSound(sound.session, clipId, sound.instrumentId, scope);
      effectivePhraseId = result?.phraseId;
      return result?.session ?? current;
    });
    if (effectivePhraseId == null) return;
    selectClips([clipId]);
    setSelectedPhraseId(effectivePhraseId);
  }

  function placeInstrumentInSong(instrument: number | string, trackId?: number, startBars = 0, name?: string) {
    if (trackId != null) {
      const track = session()?.tracks.find((track) => track.id === trackId);
      if (!track || track.locked || track.is_group) return;
    }
    let clipId: number | undefined;
    mutateWorkspace((current) => {
      const sound = typeof instrument === "string" ? createOrReuseInstrument(current, instrumentInput(instrument, name))
        : { session: current, instrumentId: instrument };
      if (!sound.session.instruments?.some((item) => item.id === sound.instrumentId)) return current;
      const phrase = createPhrase(sound.session, { instrumentId: sound.instrumentId, canvasPosition: { x: 52, y: Math.max(20, ...(sound.session.patterns ?? []).map((phrase) => (phrase.canvas_position?.y ?? 0) + 150)) } });
      const placement = placePhrase(phrase.session, phrase.phraseId, { trackId, startBars });
      clipId = placement.clipId;
      setSelectedPhraseId(phrase.phraseId);
      return placement.session;
    });
    if (clipId != null) { selectClips([clipId]); void openSong(); }
  }

  /** Drop a shared sound (by id) or a library preset (by expression, with its
   *  `name`) at a point on screen. */
  function dropInstrumentAt(instrument: number | string, x: number, y: number, name?: string): boolean {
    const hit = document.elementFromPoint(x, y);
    const song = hit?.closest<HTMLElement>("[data-song-drop]");
    if (song) {
      const targetSong = workspace.project()?.songs.find((item) => item.id === Number(song.dataset.songDrop));
      if (!targetSong) return false;
      const content = song.querySelector<HTMLElement>("[data-song-miniature]");
      const placement = content && songRegionDropAtPoint(content.getBoundingClientRect(), targetSong, x, y);
      dropSoundInSong(typeof instrument === "number" ? { id: instrument } : { expression: instrument, name }, targetSong.id, undefined, placement ? placement.startBars : 0, placement?.y);
      return true;
    }
    const clip = hit?.closest<HTMLElement>("[data-clip-id]");
    if (clip) { void assignInstrumentToPlacement(instrument, Number(clip.dataset.clipId), name); return true; }
    const lane = hit?.closest<HTMLElement>("[data-track-lane]");
    const empty = hit?.closest<HTMLElement>("[data-arrangement-empty]");
    const target = lane ?? empty;
    if (target) {
      const rect = target.getBoundingClientRect();
      placeInstrumentInSong(instrument, lane ? Number(lane.dataset.trackLane) : undefined,
        Math.max(0, snapToGrid((x - rect.left) / pixelsPerBeat() / beatsPerBar(), clipSnapBars())), name);
      return true;
    }
    return typeof instrument === "string" ? dropInstrumentOnCanvas?.(instrument, x, y, name) ?? false : false;
  }

  function duplicateCanvasPhrase(phraseId: number, open = true) {
    let createdId: number | undefined;
    workspace.editProject((project) => {
      const songId = workspace.activeSongId()!;
      const current = projectSongSession(project, songId)!;
      const result = createPhraseVariation(current, phraseId, {
        occupiedCards: (workspace.project()?.songs ?? []).map((song) => ({
          ...song.canvas_position, ...songRegionSize(song),
        })),
      });
      createdId = result.phraseId;
      const position = result.session.patterns?.find((phrase) => phrase.id === result.phraseId)?.canvas_position ?? { x: 52, y: 48 };
      return result.phraseId == null ? project : addLoosePhrase(commitSongSession(project, songId, result.session), result.phraseId, position);
    });
    if (createdId == null) return;
    if (open) openPhrase(createdId);
    else setSelectedPhraseId(createdId);
  }

  /** The play button of a phrase card or of the phrase editor. */
  function auditionCanvasPhrase(phraseId: number) {
    setSelectedPhraseId(phraseId);
    return playback.playOrStop({ kind: "phrase", id: phraseId });
  }

  /** The card or clip whose play button started what plays now. */
  const auditioningPlacement = () => playback.playingRegion();

  /** A phrase card's play button, a clip's play button in a song card, and
   *  Space on a focused phrase card. */
  async function auditionCanvasPlacement(source: PlacementSource) {
    const build = () => {
      const project = workspace.project();
      return project ? occurrencePreview(project, source, workspace.activeSongId()) : null;
    };
    const preview = build();
    if (!preview) { showToast("This phrase has no sound to play", "warn"); return; }
    if (preview.phraseId != null && !recording() && !countingIn()) setSelectedPhraseId(preview.phraseId);
    await playback.playRegion(source, build);
  }

  async function deleteCanvasSong(songId: number) {
    const fallback = workspace.project()?.songs.find((song) => song.id !== songId);
    if (!fallback) return;
    if (workspace.activeSongId() === songId && !await focusCanvasSong(fallback.id)) return;
    workspace.editProject((project) => deleteSong(project, songId));
  }

  function editingSharedSound() {
    const info = editingClipInfo();
    const current = session();
    return info && current && info.clip.pattern_id != null ? getPhraseInstrument(current, info.clip.pattern_id) : undefined;
  }

  /** Open the Track panel on the sound of the phrase in the piano roll,
   *  scrolled to `part`. */
  function openEditingSound(part: PanelPart) {
    const info = editingClipInfo();
    const current = session();
    if (!info || !current) return;
    const phraseId = info.clip.pattern_id;
    const sound = phraseId == null ? undefined : getPhraseInstrument(current, phraseId);
    const track = info.trackIdx < 0 ? undefined : current.tracks[info.trackIdx];
    const songId = workspace.activeSongId() ?? undefined;
    if (sound) openPanelOnSound({ kind: "shared", instrumentId: sound.id, phraseId, songId, trackId: track?.id }, part);
    else if (track) openTrackPanel(track.id, part);
    else if (phraseId != null) setSoundAssignmentPhraseIds([phraseId]);
  }

  function soundTargetInfo() {
    const target = soundTarget();
    const project = workspace.project();
    if (!target || !project) return undefined;
    if (target.kind === "shared") {
      const sound = project.instruments.find(({ id }) => id === target.instrumentId);
      return sound ? { name: sound.name, expression: sound.expression,
        usageCount: project.patterns.filter((phrase) => phrase.instrument_id === sound.id).length } : undefined;
    }
    if (target.songId !== workspace.activeSongId()) return undefined;
    const track = session()?.tracks.find(({ id }) => id === target.trackId);
    return track ? { name: track.name, expression: track.instrument ?? "sine(@pitch)", usageCount: undefined } : undefined;
  }

  createEffect(() => {
    if (soundTarget() && !soundTargetInfo()) clearPanelSound();
  });


  /** Change the panel's sound. A sound picked from the library brings its
   *  `name`. */
  function changePanelSound(expression: string, discrete: boolean, name?: string) {
    const target = soundTarget();
    if (!target || !soundTargetInfo()) return;
    if (target.kind === "shared") mutateWorkspace((current) => withoutDucksOnMissingPads(updateInstrumentDefinition(current, target.instrumentId, name ? { expression, name } : { expression })), discrete);
    else if (target.songId === workspace.activeSongId()) {
      if (discrete) handleChangeInstrument(target.trackId, expression);
      else handleTweakInstrument(target.trackId, expression);
    }
  }

  /** Trying sounds on the Track panel's sound while the song plays: the
   *  sound picker in try mode. `source` is the sound without its effects,
   *  `full` with them, as it was when the try began. */
  const [tryingSound, setTryingSound] = createSignal<{ target: SoundTarget; full: string; source: string; name: string; shared: boolean; usageCount?: number } | null>(null);
  const soundTry = createSoundTry({
    history,
    apply: (sound) => changePanelSound(sound.expression, false, sound.name),
    onEnd: () => { setTryingSound(null); stopSoundListening(); },
  });
  function openSoundTry() {
    const target = soundTarget(), sound = soundTargetInfo();
    if (!target || !sound) return;
    const shared = target.kind === "shared";
    setTryingSound({ target, full: sound.expression, source: readSoundExpressionEffects(sound.expression).sourceExpression,
      name: sound.name, shared, usageCount: sound.usageCount });
    soundTry.begin(shared ? { expression: sound.expression, name: sound.name } : { expression: sound.expression });
  }
  /** Puts `sound` on the panel's sound with the effects it had. While the
   *  song is stopped it also plays the track's phrase in it. While the song
   *  plays, the song plays it, and nothing else does. */
  function trySound(sound: PickedSound, hear = true) {
    const trying = tryingSound();
    if (!trying) return;
    const back = sound.expression.trim() === trying.source.trim();
    soundTry.step({
      expression: back ? trying.full : replaceSoundExpressionSource(trying.full, sound.expression),
      name: trying.shared ? (back ? trying.name : sound.name) : undefined,
    });
    if (hear && !playback.isPlaying() && !soundAudition.playing() && !soundAudition.busy()) void toggleSoundListening();
  }
  // A try belongs to the sound it began on. Another sound in the panel, or
  // none, keeps it.
  createEffect(() => {
    const trying = tryingSound();
    if (trying && (soundTarget() !== trying.target || !soundTargetInfo())) untrack(() => soundTry.keep());
  });
  onCleanup(() => soundTry.keep());

  /** The sound the Track panel edits, with its usage when it is shared. */
  function panelSound() {
    const sound = soundTargetInfo();
    return sound ? { name: sound.name, expression: sound.expression, usageCount: sound.usageCount } : undefined;
  }

  /** "Make a private copy" of the Track panel's sound. A copy is for one
   *  phrase when the panel was opened on a phrase, else for every phrase of
   *  the track. */
  function panelMakePrivateCopy(): (() => void) | undefined {
    const target = soundTarget();
    if (target?.kind !== "shared") return undefined;
    if (target.phraseId != null) {
      const phraseId = target.phraseId;
      // eslint-disable-next-line solid/reactivity -- the returned function is the panel's click handler; it runs on the click
      return () => {
        mutateWorkspace((current) => createPrivateInstrumentVariation(current, phraseId).session);
        const instrument = session() && getPhraseInstrument(session()!, phraseId);
        if (instrument) setSoundTarget({ ...target, instrumentId: instrument.id });
      };
    }
    const trackId = target.trackId;
    if (trackId == null || target.songId !== workspace.activeSongId()) return undefined;
    // eslint-disable-next-line solid/reactivity -- the returned function is the panel's click handler; it runs on the click
    return () => {
      mutateWorkspace((current) => makeTrackSoundPrivate(current, trackId));
      const current = session(), track = current?.tracks.find((t) => t.id === trackId);
      const id = current && track ? trackSounds(current, track)[0]?.instrumentId : undefined;
      if (id != null) setSoundTarget({ ...target, instrumentId: id });
    };
  }

  async function saveSoundPreset(expression: string, defaultName: string) {
    const songId = workspace.activeSongId();
    const name = await enterText({ title: "Save sound as preset", label: "Preset name", value: defaultName.trim() || "My preset",
      validate: (value) => value.trim() ? null : "Enter a preset name.", submitLabel: "Save" });
    if (workspace.activeSongId() !== songId || name == null || name.trim() === "") return;
    showToast(saveSoundAsPreset(name, expression), "success");
    setUserPresets(userPresetList());
  }

  async function saveEffectChain(effects: EffectSpec[], defaultName: string) {
    if (effects.length === 0) return;
    const songId = workspace.activeSongId();
    const name = await enterText({ title: "Save as chain", label: "Chain name", value: defaultName,
      validate: (value) => value.trim() ? null : "Enter a chain name.", submitLabel: "Save" });
    if (workspace.activeSongId() !== songId || name == null || name.trim() === "") return;
    setUserEffectChains(addUserEffectChain(name, effects, ""));
  }

  function changeEditingSound(expression: string, discrete = false) {
    const info = editingClipInfo();
    if (!info) return;
    if (info.clip.pattern_id == null) {
      const track = session()?.tracks[info.trackIdx];
      if (track) {
        if (discrete) handleChangeInstrument(track.id, expression);
        else handleTweakInstrument(track.id, expression);
      }
      return;
    }
    mutateWorkspace((current) => {
      const phraseId = info.clip.pattern_id;
      if (phraseId == null) return current;
      const sound = getPhraseInstrument(current, phraseId);
      if (sound) return updateInstrumentDefinition(current, sound.id, { expression });
      const result = createOrReuseInstrument(current, instrumentInput(expression));
      return assignPhraseInstrument(result.session, phraseId, result.instrumentId).session;
    }, discrete);
  }

  /** Write the vocal editor's audio text into the open clip or phrase. The
   *  text belongs to the phrase, so every placement of it plays the same edit,
   *  and repeated edits do not split the phrase into variations. */
  /** Which editor an audio clip opens in. */
  const [audioEditor, setAudioEditor] = createSignal<"warp" | "vocal">("vocal");

  /** Like `changeEditingAudio`, and the clip's length follows what the new
   *  audio plays, as warp markers change it. */
  function changeEditingAudioSized(audio: string) {
    const info = editingClipInfo();
    if (!info) return;
    const take = clipDurationFor(info.clip.id);
    const bars = take != null ? clipLengthBars(audio, take, bpm(), beatsPerBar()) : null;
    if (info.clip.pattern_id != null) {
      // eslint-disable-next-line solid/reactivity -- mutateWorkspace runs this updater at once, inside this handler
      mutateWorkspace((current) => updatePhraseContent(current, info.clip.pattern_id!, { audio, ...(bars ? { lengthBeats: bars * beatsPerBar() } : {}) }), false);
      return;
    }
    handleClipChange((clip) => ({ ...clip, audio, ...(bars ? { length_bars: Math.max(MIN_CLIP_BARS, bars) } : {}) }), info.clip.id);
  }

  function changeEditingAudio(audio: string) {
    const info = editingClipInfo();
    if (!info) return;
    const phraseId = info.clip.pattern_id;
    if (phraseId == null) handleClipChange((clip) => ({ ...clip, audio }), info.clip.id);
    else mutateWorkspace((current) => updatePhraseContent(current, phraseId, { audio }), false);
  }

  /** Open the editor of a clip. An audio clip that follows the tempo opens
   *  its warp markers, other audio clips the vocal editor, unless `editor`
   *  says which. */
  function handleOpenClip(clipId: number, editor?: "warp" | "vocal") {
    const opened = session()?.tracks.flatMap((track) => track.clips).find((clip) => clip.id === clipId);
    setAudioEditor(editor ?? (opened?.audio && parseSampleEdit(opened.audio)?.follow ? "warp" : "vocal"));
    const song = songTarget();
    if (song) playback.chooseTarget(song);
    noteEditorOpened();
    selectClips([clipId]);
    setSelectedPhraseId(session()?.tracks.flatMap((track) => track.clips).find((clip) => clip.id === clipId)?.pattern_id ?? null);
    setEditorTarget(clipEditorTarget(clipId));
  }

  function handleClipChange(next: Clip | ((prev: Clip) => Clip), clipId?: number) {
    const editingPhraseId = phraseIdForEditor(editorTarget());
    const updateSession = editingPhraseId == null ? setSession : setCanonicalSession;
    updateSession((s) => {
      if (!s) return s;
      const phraseId = editingPhraseId;
      if (phraseId != null) {
        const previous = phraseEditorClip(s, phraseId);
        if (!previous) return s;
        const edited = typeof next === "function" ? next(previous) : next;
        const hasTransforms = !!edited.transpose || (edited.gain ?? 1) !== 1
          || !!edited.fade_in_beats || !!edited.fade_out_beats || !!edited.loop;
        const notes = hasTransforms ? effectiveClipNotes(edited, s.time_signature[0]) : edited.notes;
        return updatePhraseContent(s, phraseId, {
          notes, name: edited.name,
          lengthBeats: edited.length_bars * s.time_signature[0], audio: edited.audio,
        });
      }
      // Resolve the updater form against the freshest clip in the session — this
      // is what lets the roll's burst writers (paint-drag, chord step-entry)
      // commit synchronously without a shadow array (sprint 590). A plain Clip
      // value is used as-is.
      let resolved: Clip;
      if (typeof next === "function") {
        const prevClip = clipId != null ? findClipAndTrackIndex(s, clipId)?.clip : undefined;
        if (!prevClip) return s;
        resolved = next(prevClip);
      } else {
        resolved = next;
      }
      const prior = findClipAndTrackIndex(s, resolved.id)?.clip;
      const priorPhrase = s.patterns?.find(({ id }) => id === (resolved.pattern_id ?? prior?.pattern_id));
      if (refusesNoteEdit(resolved, prior, priorPhrase)) return s;
      // Tier 1.1: editing the notes of a clip that's an instance of a shared
      // pattern is an edit of the *pattern* — it propagates to every sibling
      // instance (edit-once-update-all). Overlay-only edits (transpose / gain /
      // resize, where notes are unchanged) just update this clip.
      if (resolved.pattern_id != null) {
        const prev = findClipAndTrackIndex(s, resolved.id)?.clip;
        if (prev && notesDiffer(prev.notes, resolved.notes)) {
          return propagatePatternNotes(updateClipInSession(s, resolved.id, resolved), resolved.pattern_id, resolved.notes);
        }
      }
      return updateClipInSession(s, resolved.id, resolved);
    });
  }

  /** Link the current clip selection into ONE shared pattern (Tier 1.1): mints a
   *  new {@link Pattern} from the focused clip's notes and points every selected
   *  clip at it, so editing any one updates them all. The clips' own overlays
   *  (transpose / gain / …) are preserved. */
  function handleLinkClipsAsPattern(clipId: number) {
    const s = session();
    if (!s) return;
    const ids = new Set<number>(selectedClipIds().has(clipId) && selectedClipIds().size > 1 ? [...selectedClipIds()] : [clipId]);
    const seed = findClipAndTrackIndex(s, clipId)?.clip;
    if (!seed) return;
    const beatsPerBar = s.time_signature[0];
    const existingPatternIds = (s.patterns ?? []).map((p) => p.id);
    const pid = nextId(existingPatternIds);
    const notes = seed.notes;
    const pattern: Pattern = {
      id: pid,
      source_name: seed.name ?? undefined,
      notes,
      length_beats: Math.max(beatsPerBar, seed.length_bars * beatsPerBar),
    };
    history.beginTransaction();
    setSession((cur) =>
      cur
        ? {
            ...cur,
            patterns: [...(cur.patterns ?? []), pattern],
            tracks: cur.tracks.map((t) => ({
              ...t,
              clips: t.clips.map((c) => (ids.has(c.id) ? { ...c, pattern_id: pid, notes } : c)),
            })),
          }
        : cur,
    );
    showToast(ids.size === 1 ? "This clip is now a shared phrase. Copies of it share its notes." : `${ids.size} clips now share their notes. Editing one changes all of them.`, "success");
  }

  /** Detach a clip from its shared pattern (Tier 1.1 "make unique"): clears
   *  `pattern_id` so subsequent edits stay local. The clip keeps its current
   *  notes. Fans out to the whole clip selection. */
  function handleMakeClipUnique(clipId: number) {
    const ids = new Set([clipId]);
    mutateWorkspace((current) => [...ids].reduce(makeClipVariation, current));
  }

  /** Every occurrence of one shared phrase, including free canvas regions. */
  function patternInstanceCount(patternId: number): number {
    const project = workspace.project();
    return (project?.songs.reduce((songTotal, song) => songTotal + song.tracks.reduce(
      (trackTotal, track) => trackTotal + track.clips.filter((clip) => clip.pattern_id === patternId).length, 0,
    ), 0) ?? 0) + (project?.loose_placements?.filter((placement) => placement.clip.pattern_id === patternId).length ?? 0);
  }

  // --- Tier 2.1: mid-song tempo / time-signature changes -----------------
  /** Write a tempo-change list back, kept sorted by bar and free of any bar-0
   *  entry (bar 0 is the static base tempo). One undo step. */
  function commitTempoChanges(next: TempoChange[]) {
    history.beginTransaction();
    const cleaned = next
      .filter((t) => t.bar > 0)
      .sort((a, b) => a.bar - b.bar);
    setSession((s) => (s ? { ...s, tempo_changes: cleaned } : s));
  }

  function handleAddTempoChange(bar: number, bpm: number, timeSig: [number, number] | undefined) {
    if (bar <= 0) return;
    const cur = session()?.tempo_changes ?? [];
    // Replace any existing change at the same bar (one tempo per bar).
    const next: TempoChange[] = [
      ...cur.filter((t) => t.bar !== bar),
      { bar, bpm, time_signature: timeSig },
    ];
    commitTempoChanges(next);
  }

  function handleEditTempoChange(bar: number, bpm: number, timeSig: [number, number] | undefined) {
    const cur = session()?.tempo_changes ?? [];
    commitTempoChanges(cur.map((t) => (t.bar === bar ? { ...t, bpm, time_signature: timeSig } : t)));
  }

  function handleDeleteTempoChange(bar: number) {
    const cur = session()?.tempo_changes ?? [];
    commitTempoChanges(cur.filter((t) => t.bar !== bar));
  }

  function handleMoveTempoChange(oldBar: number, newBar: number) {
    if (newBar <= 0) return;
    const cur = session()?.tempo_changes ?? [];
    const moving = cur.find((t) => t.bar === oldBar);
    if (!moving) return;
    // Drop any change already sitting on the destination bar, then move.
    const next = cur.filter((t) => t.bar !== oldBar && t.bar !== newBar).concat({ ...moving, bar: newBar });
    commitTempoChanges(next);
  }

  // --- Tier 2.2: sections (per-section mix overrides) --------------------
  /** Persist the section list (the panel owns all mutation), kept sorted by
   *  start bar. One undo step. */
  function handleChangeSections(next: Section[]) {
    history.beginTransaction();
    const sorted = [...next].sort((a, b) => a.start_bar - b.start_bar);
    setSession((s) => (s ? { ...s, sections: sorted } : s));
  }

  // --- Tier 3.1: buses + master mix-matrix -------------------------------
  function handleChangeBuses(next: Bus[]) {
    history.beginTransaction();
    setSession((s) => (s ? { ...s, buses: next } : s));
  }

  function handleChangeMasterMix(next: MasterMixEntry[]) {
    history.beginTransaction();
    setSession((s) => (s ? { ...s, master_mix: next } : s));
  }

  /** Set one bus's level in the master mix, adding its entry when it has none.
   *  No new undo step is started, so a fader drag stays one step, like a
   *  track fader. */
  function handleChangeBusLevel(busName: string, gainDb: number) {
    setSession((s) => (s ? { ...s, master_mix: withBusLevel(s.master_mix ?? [], busName, gainDb) } : s));
  }

  /** Rename a bus. The sends, ducks and master mix follow the new name. */
  function handleRenameBus(busId: number, name: string) {
    history.beginTransaction();
    setSession((cur) => (cur ? renameBus(cur, busId, name) : cur));
  }

  /** Remove a bus as one undo step. A notice says which tracks went back to
   *  the master and which sends went, and offers Undo. */
  function handleRemoveBus(busId: number) {
    const cur = session();
    const result = cur && removeBus(cur, busId);
    if (!result) return;
    history.beginTransaction();
    setSession(result.session);
    history.beginTransaction();
    showToast(result.notice, "info", 8000, { label: "Undo", run: () => stepHistory("undo") });
  }

  // --- Tier 3.2 / 3.3: sends + ducks -------------------------------------
  function handleChangeTrackSends(trackId: number, sends: Send[]) {
    history.beginTransaction();
    setSession((s) =>
      s ? { ...s, tracks: s.tracks.map((t) => (t.id === trackId ? { ...t, sends } : t)) } : s,
    );
  }

  function handleChangeDucks(ducks: Duck[]) {
    history.beginTransaction();
    setSession((s) => (s ? { ...s, ducks } : s));
  }

  /** Make track `targetId` quieter while track `triggerId` plays, or while
   *  the pad `pad` of its kit plays. The duck names both tracks directly, so
   *  it needs no bus. One undo step. */
  function handleAddTrackDuck(targetId: number, triggerId: number, pad?: number) {
    const s = session();
    const target = s?.tracks.find((track) => track.id === targetId);
    const trigger = s?.tracks.find((track) => track.id === triggerId);
    if (!s || !target || !trigger) return;
    handleChangeDucks(withTrackDuck(s.ducks ?? [], target, trigger, pad));
  }

  function handleChangeDuck(index: number, patch: Partial<Pick<Duck, "amount_db" | "attack_ms" | "release_ms">>) {
    const ducks = session()?.ducks ?? [];
    if (index < 0 || index >= ducks.length) return;
    handleChangeDucks(withDuckChanged(ducks, index, patch));
  }

  function handleRemoveDuck(index: number) {
    const ducks = session()?.ducks ?? [];
    if (index < 0 || index >= ducks.length) return;
    handleChangeDucks(ducks.filter((_, at) => at !== index));
  }

  /** Add a bus and send track `trackId` to it, in one undo step. */
  /** Add a bus and a send to it from `trackId`, in one undo step. A reverb
   *  or delay bus starts with that effect, fully wet. */
  function handleSendToNewBus(trackId: number, kind: SendBusKind = "empty") {
    history.beginTransaction();
    setSession((s) => (s ? sendToNewBus(s, trackId, kind) : s));
  }

  const sendBusActions: SendBusActionsValue = {
    sendToNewBus: handleSendToNewBus,
    beginGesture: () => history.openStep(),
    endGesture: () => history.closeStep(),
  };

  // --- Tier 4.1: graph synths --------------------------------------------
  function handleChangeGraphSynths(graphSynths: GraphSynth[]) {
    history.beginTransaction();
    setSession((s) => (s ? { ...s, graph_synths: graphSynths } : s));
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

  function handleToggleClipLoop(clipId: number) {
    history.beginTransaction();
    setSession((s) =>
      s
        ? {
            ...s,
            tracks: s.tracks.map((t) => ({
              ...t,
              clips: t.clips.map((c) =>
                c.id === clipId ? { ...c, loop: c.loop ? undefined : true } : c,
              ),
            })),
          }
        : s,
    );
  }

  function handleCreateClipAt(trackId: number, startBars: number) {
    const cur = session();
    const added = cur && addEmptyClip(cur, trackId, startBars);
    if (!added) return;
    history.beginTransaction();
    setSession(added.session);
    selectClips([added.clipId]);
    return added.clipId;
  }

  /** A clip made by a double-click opens in the editor, as a double-click
   *  on a clip does, so the next click can write a note. */
  function handleCreateClipFromLane(trackId: number, startBars: number) {
    const clipId = handleCreateClipAt(trackId, startBars);
    if (clipId != null) handleOpenClip(clipId);
  }

  /** Import a WAV as a TRUE audio clip on `trackId` at the playhead: a clip
   *  carrying `audio: file("path")` that plays linearly. Its length is sized to
   *  the WAV's real duration so the waveform fills the clip. */
  async function handleAddAudioClip(trackId: number) {
    const blocked = () => clipAddBlockedReason(session()?.tracks.find((t) => t.id === trackId)) != null;
    if (blocked()) return;
    const scopeIsCurrent = captureSongScope();
    const path = await pickSampleFile();
    if (!path || !scopeIsCurrent() || blocked()) return;
    const cur = session();
    if (!cur) return;
    const bpb = cur.time_signature[0];
    const escaped = path.replace(/\\/g, "\\\\").replace(/"/g, '\\"');
    const [secs, beats] = await Promise.all([readAudioDuration(path).then((d) => d ?? 0), analyzeBeats(path)]);
    if (!scopeIsCurrent() || blocked()) return;
    const follow = beats && secs > 0 ? followForDrop(beats, bpb) : null;
    const audio = follow ? `warp(file("${escaped}"), ${formatFollowArgs(follow)})` : `file("${escaped}")`;
    const secPerBeat = 60 / bpm();
    const lengthBars = follow ? Math.max(0.25, followLengthBeats(follow, secs) / bpb) : secs > 0 ? Math.max(0.25, secs / (secPerBeat * bpb)) : 1;
    const startBars = Math.max(0, transport.positionBeats(songTiming()) / bpb);
    const slash = Math.max(path.lastIndexOf("/"), path.lastIndexOf("\\"));
    const base = (slash >= 0 ? path.slice(slash + 1) : path).replace(/\.[^.]+$/, "");
    const newId = nextId(cur.tracks.flatMap((t) => t.clips.map((c) => c.id)));
    history.beginTransaction();
    setSession((s) =>
      s
        ? {
            ...s,
            tracks: s.tracks.map((t) =>
              t.id === trackId
                ? {
                    ...t,
                    clips: [
                      ...t.clips,
                      { id: newId, start_bars: startBars, length_bars: lengthBars, notes: [], audio, name: base },
                    ],
                  }
                : t,
            ),
          }
        : s,
    );
    selectClips([newId]);
    void maybeFetchClipPeaks(newId, audio);
  }

  // --- Arrangement clip move-drag (deferred commit) -------------------------
  // While a clip is dragged we don't touch the session — that would replace
  // the track array and tear down the clip elements via `<For>` reconciliation
  // mid-drag. Instead `clipDragDelta` carries a live offset (bars) that the
  // selected clips render with; on pointer-up we commit it in one setSession.

  function handleClipMoveStart(anchorClipId: number, copy = false) {
    clipDragCopy = copy;
    const s = session();
    if (!s) {
      clipDragOrigins = null;
      clipDragMagnets = [];
      return;
    }
    const sel = selectedClipIds();
    const ids = sel.has(anchorClipId) && sel.size > 1 ? sel : new Set<number>([anchorClipId]);
    clipDragOrigins = new Map();
    clipDragSourceTracks = new Set();
    s.tracks.forEach((t) => {
      for (const c of t.clips) {
        if (!ids.has(c.id)) continue;
        clipDragOrigins!.set(c.id, c.start_bars);
        clipDragSourceTracks.add(t.id);
        if (c.id === anchorClipId) {
          clipDragAnchorLen = c.length_bars;
          clipDragAnchorTrackId = t.id;
        }
      }
    });
    clipDragMagnets = clipMoveMagnets(s, ids);
    setClipDragDelta(0);
    setClipDragLaneMoves(null);
  }

  function handleClipMoveMove(anchorClipId: number, dxBars: number, freeMove: boolean, clientY: number) {
    const origins = clipDragOrigins;
    if (!origins) return;
    const anchorOrigin = origins.get(anchorClipId);
    if (anchorOrigin === undefined) return;
    // Cross-track move: the lane under the pointer, among the lanes as drawn
    // (row heights, folders, hidden tracks). The ghost and the commit both
    // read these moves.
    const s = session();
    const lanes = readLaneBoxes(arrangementScrollEl ?? document);
    const target = laneAtY(lanes, clientY);
    if (s && target) {
      const canReceive = (trackId: number) => {
        const track = s.tracks.find((t) => t.id === trackId);
        return !!track && !track.is_group && clipAddBlockedReason(track) == null;
      };
      setClipDragLaneMoves(clipLaneMoves(lanes, clipDragAnchorTrackId, target.trackId, clipDragSourceTracks, canReceive));
    }
    const rawStart = anchorOrigin + dxBars;
    // Hold Alt: skip both magnetic and grid snap — fully free placement.
    if (freeMove) {
      const minOrigin = Math.min(...origins.values());
      setClipDragDelta(Math.max(rawStart - anchorOrigin, -minOrigin));
      return;
    }
    // Magnetic snap: if the dragged clip's leading or trailing edge lands
    // within ~8px (or 0.25 bars, whichever is smaller) of a magnet target,
    // pull it there; otherwise fall back to the grid.
    const threshBars = Math.min(0.25, 8 / Math.max(1, pixelsPerBeat() * beatsPerBar()));
    let best: { start: number; dist: number } | null = null;
    for (const m of clipDragMagnets) {
      const dStart = Math.abs(rawStart - m);
      if (dStart <= threshBars && (!best || dStart < best.dist)) best = { start: m, dist: dStart };
      const dEnd = Math.abs(rawStart + clipDragAnchorLen - m);
      if (dEnd <= threshBars && (!best || dEnd < best.dist)) best = { start: m - clipDragAnchorLen, dist: dEnd };
    }
    const newStart = best ? best.start : snapToGrid(rawStart, clipSnapBars());
    // Don't let any clip in the group slide past bar 0.
    const minOrigin = Math.min(...origins.values());
    setClipDragDelta(Math.max(newStart - anchorOrigin, -minOrigin));
  }

  function handleClipMoveEnd() {
    const copy = clipDragCopy;
    clipDragCopy = false;
    const origins = clipDragOrigins;
    const delta = clipDragDelta();
    const laneMoves = clipDragLaneMoves();
    clipDragOrigins = null;
    clipDragMagnets = [];
    setClipDragDelta(null);
    setClipDragLaneMoves(null);
    if (!origins) return;
    const trackMoved = !!laneMoves && [...laneMoves].some(([from, move]) => move.trackId !== from);
    const timeDelta = delta ?? 0;
    if (!clipMoveCommits(timeDelta, trackMoved)) return;
    history.beginTransaction();
    setSession((cur) => {
      if (!cur) return cur;
      // Peel the dragged clips off each track, then push the ones that change
      // lanes onto the destination the drag preview showed.
      const tracks = cur.tracks.map((t) => ({ ...t, clips: t.clips.slice() }));
      const moves: Array<{ destId: number; clip: Clip }> = [];
      let copyId = nextId(cur.tracks.flatMap((track) => track.clips.map((clip) => clip.id)));
      const copiedIds: number[] = [];
      tracks.forEach((t) => {
        const keep: Clip[] = [];
        const destId = laneMoves?.get(t.id)?.trackId ?? t.id;
        for (const c of t.clips) {
          const o = origins.get(c.id);
          if (o === undefined) {
            keep.push(c);
            continue;
          }
          const shifted: Clip = { ...c, id: copy ? copyId++ : c.id, start_bars: Math.max(0, o + timeDelta) };
          if (copy) { keep.push(c); copiedIds.push(shifted.id); }
          if (destId === t.id) keep.push(shifted);
          else moves.push({ destId, clip: shifted });
        }
        t.clips = keep;
      });
      // The moved clip keeps its id. It only changes tracks.
      for (const { destId, clip } of moves) tracks.find((t) => t.id === destId)?.clips.push(clip);
      if (copy) selectClips(copiedIds);
      return { ...cur, tracks };
    });
  }

  /** Nudge the selected clip(s) by `dBars` along the timeline and/or `dLanes`
   *  lanes (±1) in the order the lanes are drawn. The whole group moves
   *  together, clamped so no clip slides past bar 0 or off the lanes on
   *  screen. Consecutive nudges coalesce in undo history (one
   *  `beginTransaction` per keypress, same dirty-batch). */
  function handleNudgeClips(dBars: number, dLanes: number) {
    const s = session();
    if (!s) return;
    const ids = selectedClipIds();
    if (ids.size === 0) return;
    const items = s.tracks.flatMap((t) => t.clips.filter((c) => ids.has(c.id)).map((clip) => ({ trackId: t.id, clip })));
    if (items.length === 0) return;
    const minStart = Math.min(...items.map((it) => it.clip.start_bars));
    const appliedDBars = Math.max(dBars, -minStart);
    const canReceive = (trackId: number) => {
      const track = s.tracks.find((t) => t.id === trackId);
      return !!track && !track.is_group && clipAddBlockedReason(track) == null;
    };
    const laneMoves = dLanes === 0
      ? new Map<number, LaneMove>()
      : nudgeLaneMoves(readLaneBoxes(arrangementScrollEl ?? document), new Set(items.map((it) => it.trackId)), dLanes, canReceive);
    const trackMoved = [...laneMoves].some(([from, move]) => move.trackId !== from);
    if (Math.abs(appliedDBars) < 1e-9 && !trackMoved) return;
    history.beginTransaction();
    setSession((cur) => {
      if (!cur) return cur;
      const moved: Array<{ trackId: number; fromTrackId: number; clip: Clip }> = [];
      const tracks = cur.tracks.map((t) => ({
        ...t,
        clips: t.clips.filter((c) => {
          if (!ids.has(c.id)) return true;
          moved.push({
            trackId: laneMoves.get(t.id)?.trackId ?? t.id,
            fromTrackId: t.id,
            clip: { ...c, start_bars: Math.max(0, c.start_bars + appliedDBars) },
          });
          return false;
        }),
      }));
      for (const m of moved) {
        const dest = tracks.find((t) => t.id === m.trackId) ?? tracks.find((t) => t.id === m.fromTrackId);
        dest?.clips.push(m.clip);
      }
      return { ...cur, tracks };
    });
  }

  function handleResizeClip(clipId: number, newLengthBars: number) {
    const s = session();
    if (!s) return;
    const info = findClipAndTrackIndex(s, clipId);
    if (!info) return;
    // TRUE audio clips trim non-destructively: the right edge moves the source
    // trim window's END rather than tiling/clipping notes. Handled on its own
    // (no multi-select fan-out — audio sources differ per clip).
    if (info.clip.audio) {
      trimAudioClipRight(info.clip, info.track.id, newLengthBars);
      return;
    }
    // A multi-selection that includes the dragged clip resizes together,
    // keeping relative clip lengths (Ableton / Bitwig group-resize).
    const ids = selectedClipIds();
    setSession((s2) => (s2 ? resizeNoteClipsRight(s2, clipId, newLengthBars, ids) : s2));
  }

  /** Left-edge resize: move the clip's start to `newStartBars` while holding its
   *  right edge, shifting the notes so they keep their absolute timeline
   *  position — notes that fall before the new start are clipped to it (or
   *  dropped if they end before it). Extending leftward just reveals/space. */
  function handleResizeClipLeft(clipId: number, newStartBars: number) {
    const s = session();
    if (!s) return;
    const track = s.tracks.find((t) => t.clips.some((c) => c.id === clipId));
    if (!track) return;
    const clip = track.clips.find((c) => c.id === clipId)!;
    // TRUE audio clips: left-edge trim keeps the audio anchored in time by
    // advancing the source offset in lockstep with the clip start.
    if (clip.audio) {
      trimAudioClipLeft(clip, track.id, newStartBars);
      return;
    }
    const bpb = s.time_signature[0];
    const right = clip.start_bars + clip.length_bars;
    const start = Math.max(0, Math.min(right - 0.0625, newStartBars)); // keep ≥ a 1/16-bar sliver
    const deltaBeats = (start - clip.start_bars) * bpb; // >0 = trimmed from the left
    const notes = clip.notes
      .map((n) => {
        const ns = n.start_beats - deltaBeats;
        if (ns + n.length_beats <= 1e-9) return null; // ends before the new start
        return ns < 0 ? { ...n, start_beats: 0, length_beats: n.length_beats + ns } : { ...n, start_beats: ns };
      })
      .filter((n): n is NonNullable<typeof n> => n !== null);
    history.beginTransaction();
    setSession((cur) =>
      cur
        ? {
            ...cur,
            tracks: cur.tracks.map((t) =>
              t.id === track.id
                ? {
                    ...t,
                    clips: t.clips.map((c) =>
                      c.id === clipId ? { ...c, start_bars: start, length_bars: right - start, notes } : c,
                    ),
                  }
                : t,
            ),
          }
        : cur,
    );
  }

  /** Seconds a bar spans at the session tempo (audio plays 1 source-second per
   *  real-second, so this converts a clip's bar length to a trim duration). */
  function secondsPerBar(s: Session): number {
    return (60 / Math.max(1, s.bpm)) * s.time_signature[0];
  }

  /** Right-edge trim of an audio clip: shrink/grow the length and move the
   *  source `trim(...)` window's END to match, keeping the clip start (and the
   *  source offset) fixed. Non-destructive — only the trim window and
   *  `length_bars` change. Clamped so the retained span stays ≥ MIN_CLIP_BARS
   *  and never runs past the source's end (when the duration is known). */
  function trimAudioClipRight(clip: Clip, trackId: number, newLengthBars: number) {
    const s = session();
    if (!s || !clip.audio) return;
    const r = trimAudioRight({
      audio: clip.audio,
      startBars: clip.start_bars,
      newLengthBars,
      secondsPerBar: secondsPerBar(s),
      minBars: MIN_CLIP_BARS,
      sourceSecs: clipDurationFor(clip.id),
      songBpm: s.bpm,
    });
    if (!r) return;
    if (Math.abs(r.lengthBars - clip.length_bars) < 1e-9 && r.audio === clip.audio) return;
    history.beginTransaction();
    setSession((cur) =>
      cur
        ? {
            ...cur,
            tracks: cur.tracks.map((t) =>
              t.id === trackId
                ? {
                    ...t,
                    clips: t.clips.map((c) =>
                      c.id === clip.id ? { ...c, audio: r.audio, length_bars: r.lengthBars } : c,
                    ),
                  }
                : t,
            ),
          }
        : cur,
    );
  }

  /** Left-edge trim of an audio clip: move the clip start while holding the
   *  right edge, advancing the source `trim(...)` window's START by the same
   *  amount so the audio stays anchored in time (the material after the new
   *  start plays at the same moment it did before). Clamped so the offset never
   *  goes below the source start, the clip start never goes below bar 0, and the
   *  retained span stays ≥ MIN_CLIP_BARS. */
  function trimAudioClipLeft(clip: Clip, trackId: number, newStartBars: number) {
    const s = session();
    if (!s || !clip.audio) return;
    const r = trimAudioLeft({
      audio: clip.audio,
      startBars: clip.start_bars,
      lengthBars: clip.length_bars,
      newStartBars,
      secondsPerBar: secondsPerBar(s),
      minBars: MIN_CLIP_BARS,
      sourceSecs: clipDurationFor(clip.id),
      songBpm: s.bpm,
    });
    if (!r) return;
    if (Math.abs(r.startBars - clip.start_bars) < 1e-9 && r.audio === clip.audio) return;
    history.beginTransaction();
    setSession((cur) =>
      cur
        ? {
            ...cur,
            tracks: cur.tracks.map((t) =>
              t.id === trackId
                ? {
                    ...t,
                    clips: t.clips.map((c) =>
                      c.id === clip.id
                        ? { ...c, audio: r.audio, start_bars: r.startBars, length_bars: r.lengthBars }
                        : c,
                    ),
                  }
                : t,
            ),
          }
        : cur,
    );
  }

  /** Remove every clip in `ids`, closing the piano roll if its clip went and
   *  dropping the gone clips from the selection. */
  function handleRemoveClips(ids: ReadonlySet<number>) {
    if (ids.size === 0) return;
    history.beginTransaction();
    setSession((s) =>
      s
        ? {
            ...s,
            tracks: s.tracks.map((t) => ({
              ...t,
              clips: t.clips.filter((c) => !ids.has(c.id)),
            })),
          }
        : s,
    );
    const eid = clipIdForEditor(editorTarget());
    if (eid != null && ids.has(eid)) setEditorTarget(null);
    setSelectedClipIds((sel) => new Set<number>([...sel].filter((id) => !ids.has(id))));
    const target = motionTarget();
    if (target && [...target.clipIds].some((id) => ids.has(id))) setMotionTarget(null);
  }

  function handleRemoveSelectedClips() {
    handleRemoveClips(selectedClipIds());
  }

  /** Position for a duplicate of `src` on `track`: right after it, sliding past
   *  any existing clip it would land on (overlap is allowed in general, but a
   *  copy stacked exactly on a neighbour is rarely wanted). `extra` are clips
   *  already queued for the same track this pass, so a multi-duplicate of
   *  back-to-back clips fans them out instead of stacking. */
  function clipCopyStart(track: Track, src: Clip, extra: Clip[]): number {
    let start = src.start_bars + src.length_bars;
    const others = [...track.clips, ...extra];
    let moved = true;
    while (moved) {
      moved = false;
      for (const c of others) {
        const cEnd = c.start_bars + c.length_bars;
        if (start < cEnd - 1e-9 && start + src.length_bars > c.start_bars + 1e-9) {
          start = cEnd;
          moved = true;
        }
      }
    }
    return start;
  }

  function handleDuplicateSelectedClips() {
    const s = session();
    if (!s) return;
    const ids = selectedClipIds();
    if (ids.size === 0) return;
    let nextClipId = nextId(s.tracks.flatMap((t) => t.clips.map((c) => c.id)));
    const additions = new Map<number, Clip[]>(); // track index -> new clips
    const newIds: number[] = [];
    s.tracks.forEach((track, ti) => {
      for (const src of track.clips) {
        if (!ids.has(src.id)) continue;
        const queued = additions.get(ti) ?? [];
        const copy: Clip = {
          ...src,
          id: nextClipId++,
          start_bars: clipCopyStart(track, src, queued),
          notes: src.notes.map((n) => ({ ...n })),
        };
        newIds.push(copy.id);
        additions.set(ti, [...queued, copy]);
      }
    });
    if (newIds.length === 0) return;
    history.beginTransaction();
    setSession((cur) =>
      cur
        ? {
            ...cur,
            tracks: cur.tracks.map((t, i) =>
              additions.has(i) ? { ...t, clips: [...t.clips, ...additions.get(i)!] } : t,
            ),
          }
        : cur,
    );
    selectClips(newIds);
  }

  /** Merge all selected clips on a single track into one clip spanning their
   *  combined range, baking each clip's transpose / gain / loop / mute into
   *  the merged notes. No-op if the selection spans multiple tracks. */
  function handleConsolidateSelectedClips() {
    const s = session();
    if (!s) return;
    const sel = selectedClipIds();
    if (sel.size < 2) return;
    let trackIdx = -1;
    const picked: Clip[] = [];
    for (const [ti, track] of s.tracks.entries()) {
      for (const c of track.clips) {
        if (!sel.has(c.id)) continue;
        if (trackIdx === -1) trackIdx = ti;
        else if (trackIdx !== ti) return; // spans multiple tracks
        picked.push(c);
      }
    }
    if (picked.length < 2) return;
    const bpb = s.time_signature[0];
    const newStart = Math.min(...picked.map((c) => c.start_bars));
    const newEnd = Math.max(...picked.map((c) => c.start_bars + c.length_bars));
    const notes: Note[] = [];
    for (const c of picked) {
      if (c.muted) continue; // muted clips contribute silence
      const shiftBeats = (c.start_bars - newStart) * bpb;
      for (const n of effectiveClipNotes(c, bpb)) {
        notes.push({ ...n, start_beats: n.start_beats + shiftBeats });
      }
    }
    const [earliest] = [...picked].sort((a, b) => a.start_bars - b.start_bars);
    if (!earliest) return;
    const merged: Clip = {
      id: Math.min(...picked.map((c) => c.id)),
      start_bars: newStart,
      length_bars: newEnd - newStart,
      notes,
      ...(earliest.name ? { name: earliest.name } : {}),
    };
    history.beginTransaction();
    setSession((cur) =>
      cur
        ? {
            ...cur,
            tracks: cur.tracks.map((t, i) =>
              i === trackIdx
                ? {
                    ...t,
                    clips: [...t.clips.filter((c) => !sel.has(c.id)), merged].sort(
                      (a, b) => a.start_bars - b.start_bars,
                    ),
                  }
                : t,
            ),
          }
        : cur,
    );
    selectClips([merged.id]);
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
    const rel = transport.positionBeats(s) - clipStartBeats;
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
    selectClips([right.id]);
  }

  /** Where the audio of an audio clip plays, once its file's length is known. */
  function audioPlaceOf(clip: Clip) {
    const take = clipDurationFor(clip.id);
    return clip.audio && take ? clipAudioPlace(clip.audio, take, bpm()) : null;
  }

  /** Replace an audio clip with pieces cut at `cuts`, seconds of its file. */
  function handleSliceAudioClip(clipId: number, cuts: number[]) {
    const s = session();
    const track = s?.tracks.find((t) => t.clips.some((c) => c.id === clipId));
    const clip = track?.clips.find((c) => c.id === clipId);
    const place = clip && audioPlaceOf(clip);
    if (!s || !track || !clip || !place || cuts.length === 0) return;
    let nextClipId = nextId(s.tracks.flatMap((t) => t.clips.map((c) => c.id)));
    const path = samplePath(clip.audio!);
    const hits = path ? fileBeats()[path]?.hits : undefined;
    const pieces: Clip[] = sliceAudioClip(clip, cuts, place, s.time_signature[0], hits ? modeForHits(hits) : undefined).map((piece) => ({ ...piece, id: nextClipId++ }));
    history.beginTransaction();
    setSession((cur) =>
      cur ? { ...cur, tracks: cur.tracks.map((t) => (t.id === track.id ? { ...t, clips: t.clips.flatMap((c) => (c.id === clipId ? pieces : [c])) } : t)) } : cur,
    );
    selectClips(pieces.map((c) => c.id));
  }

  /** Make a kit track whose pads play the pieces of an audio clip cut at
   *  `cuts`, with a phrase that plays them where they played. The clip is
   *  muted, so the song sounds as before, and the hits can now be moved in
   *  the drum grid. */
  function handleSlicesToKit(clipId: number, cuts: number[]) {
    const s = session();
    const track = s?.tracks.find((t) => t.clips.some((c) => c.id === clipId));
    const clip = track?.clips.find((c) => c.id === clipId);
    const place = clip && audioPlaceOf(clip);
    if (!s || !track || !clip || !place || cuts.length === 0) return;
    const path = samplePath(clip.audio!);
    const hits = path ? fileBeats()[path]?.hits : undefined;
    const pieces = sliceAudioClip(clip, cuts, place, s.time_signature[0], hits ? modeForHits(hits) : undefined);
    const kit = slicesToKit(pieces, clip.start_bars, s.bpm, s.time_signature[0]);
    const trackId = nextId(s.tracks.map((t) => t.id));
    const kitClipId = nextId(s.tracks.flatMap((t) => t.clips.map((c) => c.id)));
    const base = `${clip.name ?? track.name} kit`;
    const name = s.tracks.some((t) => t.name.trim().toLowerCase() === base.toLowerCase()) ? newTrackName(s.tracks, base) : base;
    const kitTrack: Track = {
      id: trackId,
      name,
      instrument: kit.instrument,
      clips: [{ id: kitClipId, start_bars: clip.start_bars, length_bars: clip.length_bars, notes: kit.notes, name }],
    };
    history.beginTransaction();
    setSession((cur) => {
      if (!cur) return cur;
      const at = cur.tracks.findIndex((t) => t.id === track.id);
      const tracks = cur.tracks.map((t) => (t.id === track.id ? { ...t, clips: t.clips.map((c) => (c.id === clipId ? { ...c, muted: true } : c)) } : t));
      tracks.splice(at + 1, 0, kitTrack);
      return { ...cur, tracks };
    });
    selectClips([kitClipId]);
    showToast(`Made "${name}" with ${kit.notes.length} slices. The audio clip is muted.`, "info");
  }

  /** Replace a clip with one clip per bar of its span — each holds the notes
   *  that fall in that bar (looping / transpose / gain / fades baked in first,
   *  positioned relative to the new clip's start). Only sensible for clips
   *  longer than a bar; the slices keep the clip colour. */
  function handleSliceClipToBars(clipId: number) {
    const s = session();
    if (!s) return;
    const track = s.tracks.find((t) => t.clips.some((c) => c.id === clipId));
    if (!track) return;
    const clip = track.clips.find((c) => c.id === clipId)!;
    const bpb = s.time_signature[0];
    const slices = Math.ceil(clip.length_bars - 1e-9);
    if (slices <= 1) return;
    const baked = effectiveClipNotes(clip, bpb); // notes rel. to clip start, everything baked
    let nextClipId = nextId(s.tracks.flatMap((t) => t.clips.map((c) => c.id)));
    const newClips: Clip[] = [];
    for (let k = 0; k < slices; k++) {
      const lo = k * bpb;
      const hi = (k + 1) * bpb;
      const lenBars = Math.min(1, clip.length_bars - k);
      const lenBeats = lenBars * bpb;
      const notes = baked
        .filter((n) => n.start_beats >= lo - 1e-9 && n.start_beats < hi - 1e-9)
        .map((n) => {
          const start = n.start_beats - lo;
          return { ...n, start_beats: start, length_beats: Math.min(n.length_beats, lenBeats - start) };
        })
        .filter((n) => n.length_beats > 1e-9);
      newClips.push({ id: nextClipId++, start_bars: clip.start_bars + k, length_bars: lenBars, notes, color: clip.color });
    }
    history.beginTransaction();
    setSession((cur) =>
      cur
        ? {
            ...cur,
            tracks: cur.tracks.map((t) =>
              t.id === track.id ? { ...t, clips: t.clips.flatMap((c) => (c.id === clipId ? newClips : [c])) } : t,
            ),
          }
        : cur,
    );
    selectClips(newClips.map((c) => c.id));
  }

  /** Snap the absolute playhead position to the split grid (quarter-bar in
   *  beats — same convention as handleSplitClip). Shared by the trim-to-
   *  playhead handlers and the menu-visibility check that decides whether
   *  the trim items make sense for the current selection. */
  function snappedPlayheadBeats(): number {
    const s = session();
    if (!s) return 0;
    const bpb = s.time_signature[0];
    const snapBeats = 0.25 * bpb;
    return Math.round(transport.positionBeats(s) / snapBeats) * snapBeats;
  }

  /** True when at least one selected clip strictly contains the snapped
   *  playhead — i.e. the trim-to-playhead gestures would actually change
   *  something. Used to gate the menu items so they don't appear inert. */
  function anySelectedClipContainsPlayhead(): boolean {
    const s = session();
    if (!s) return false;
    const ids = selectedClipIds();
    if (ids.size === 0) return false;
    const bpb = s.time_signature[0];
    const ph = snappedPlayheadBeats();
    for (const t of s.tracks) {
      for (const c of t.clips) {
        if (!ids.has(c.id)) continue;
        const start = c.start_bars * bpb;
        const end = start + c.length_bars * bpb;
        if (ph > start + 1e-6 && ph < end - 1e-6) return true;
      }
    }
    return false;
  }

  /** Trim each selected clip at the playhead, keeping the side indicated by
   *  `side`: "end" keeps the left half (drops material *after* the playhead),
   *  "start" keeps the right half (drops material *before* the playhead).
   *  Clips that don't contain the snapped playhead are left untouched, so the
   *  gesture is safe to run over a heterogeneous selection. */
  function handleTrimSelectedClipsToPlayhead(side: "start" | "end") {
    const ids = selectedClipIds();
    if (ids.size === 0) return;
    const s = session();
    if (!s) return;
    const bpb = beatsPerBar();
    const ph = snappedPlayheadBeats();
    history.beginTransaction();
    setSession((cur) => {
      if (!cur) return cur;
      return {
        ...cur,
        tracks: cur.tracks.map((t) => ({
          ...t,
          clips: t.clips.map((c) => {
            if (!ids.has(c.id)) return c;
            const start = c.start_bars * bpb;
            const end = start + c.length_bars * bpb;
            if (ph <= start + 1e-6 || ph >= end - 1e-6) return c;
            if (side === "end") {
              const newLenBeats = ph - start;
              return {
                ...c,
                length_bars: newLenBeats / bpb,
                notes: c.notes
                  .filter((n) => n.start_beats < newLenBeats - 1e-6)
                  .map((n) => ({
                    ...n,
                    length_beats: Math.min(n.length_beats, newLenBeats - n.start_beats),
                  })),
              };
            }
            const dropBeats = ph - start;
            const newLenBeats = end - ph;
            return {
              ...c,
              start_bars: ph / bpb,
              length_bars: newLenBeats / bpb,
              notes: c.notes
                .filter((n) => n.start_beats >= dropBeats - 1e-6)
                .map((n) => ({ ...n, start_beats: n.start_beats - dropBeats })),
            };
          }),
        })),
      };
    });
  }

  /** Collect the selected clips with the index of the track each lives on. */
  function selectedClipItems(): Array<{ clip: Clip; trackIndex: number }> {
    const s = session();
    if (!s) return [];
    const ids = selectedClipIds();
    const items: Array<{ clip: Clip; trackIndex: number }> = [];
    s.tracks.forEach((t, ti) => {
      for (const c of t.clips) if (ids.has(c.id)) items.push({ clip: c, trackIndex: ti });
    });
    return items;
  }

  function handleCopySelectedClips() {
    copyClips(selectedClipItems());
  }

  function handleCutSelectedClips() {
    handleCopySelectedClips();
    handleRemoveSelectedClips();
  }

  /** Paste the buffered clips back onto their original tracks (clamped to the
   *  track count), with the group anchored at the playhead (snapped to a
   *  quarter-bar) and relative bar offsets preserved; select the new clips. */
  function handlePasteClips() {
    const buf = pasteClips();
    const s = session();
    if (!buf || buf.length === 0 || !s || s.tracks.length === 0) return;
    const minBar = Math.min(...buf.map((it) => it.clip.start_bars));
    const bpb = s.time_signature[0];
    const playheadBars = transport.positionBeats(s) / bpb;
    const anchor = snapToGrid(playheadBars, clipSnapBars() || DEFAULT_SNAP_BARS);
    let nextClipId = nextId(s.tracks.flatMap((t) => t.clips.map((c) => c.id)));
    const additions = new Map<number, Clip[]>();
    const newIds: number[] = [];
    for (const it of buf) {
      const ti = Math.min(it.trackIndex, s.tracks.length - 1);
      const dest = s.tracks[ti];
      // Skip destinations the user can't drop clips on (group headers
      // emit no audio, locked tracks pin their lane content).
      if (!dest || dest.is_group || dest.locked) continue;
      const copy: Clip = {
        ...it.clip,
        id: nextClipId++,
        start_bars: Math.max(0, anchor + (it.clip.start_bars - minBar)),
      };
      newIds.push(copy.id);
      additions.set(ti, [...(additions.get(ti) ?? []), copy]);
    }
    if (additions.size === 0) return;
    history.beginTransaction();
    setSession((cur) =>
      cur
        ? {
            ...cur,
            tracks: cur.tracks.map((t, i) =>
              additions.has(i) ? { ...t, clips: [...t.clips, ...additions.get(i)!] } : t,
            ),
          }
        : cur,
    );
    selectClips(newIds);
  }

  /** Paste the buffered clips anchored at `anchorBars` on `targetTrackId`
   *  (relative bar/track offsets preserved, clamped to bar 0 and the track
   *  count). Used by the empty-lane context menu's "Paste here". */
  function handlePasteClipsAt(targetTrackId: number, anchorBars: number) {
    const buf = pasteClips();
    const s = session();
    if (!buf || buf.length === 0 || !s || s.tracks.length === 0) return;
    const baseTrackIdx = s.tracks.findIndex((t) => t.id === targetTrackId);
    const baseTrack = s.tracks[baseTrackIdx];
    // Refuse the paste outright when the user clicked a track that can't
    // receive clips — silently shifting to a sibling would be surprising.
    if (!baseTrack || baseTrack.is_group || baseTrack.locked) return;
    const minBar = Math.min(...buf.map((it) => it.clip.start_bars));
    const minTi = Math.min(...buf.map((it) => it.trackIndex));
    let nextClipId = nextId(s.tracks.flatMap((t) => t.clips.map((c) => c.id)));
    const additions = new Map<number, Clip[]>();
    const newIds: number[] = [];
    for (const it of buf) {
      const ti = Math.max(0, Math.min(s.tracks.length - 1, baseTrackIdx + (it.trackIndex - minTi)));
      // Skip per-clip offsets that fall on a group / locked track —
      // dropping the rest still gets the user most of the paste they
      // expected (vs. failing the whole batch on one ineligible row).
      const dest = s.tracks[ti];
      if (!dest || dest.is_group || dest.locked) continue;
      const copy: Clip = {
        ...it.clip,
        id: nextClipId++,
        start_bars: Math.max(0, anchorBars + (it.clip.start_bars - minBar)),
      };
      newIds.push(copy.id);
      additions.set(ti, [...(additions.get(ti) ?? []), copy]);
    }
    if (additions.size === 0) return;
    history.beginTransaction();
    setSession((cur) =>
      cur
        ? {
            ...cur,
            tracks: cur.tracks.map((t, i) =>
              additions.has(i) ? { ...t, clips: [...t.clips, ...additions.get(i)!] } : t,
            ),
          }
        : cur,
    );
    selectClips(newIds);
  }

  // --- Time-range (ripple) edits -------------------------------------------
  // The loop region doubles as the arrangement "time selection": it's
  // bar-snapped, drawn across the lanes, and these ops work on whole bars.

  /** The loop region as `{ from, to }` whole-bar bounds, or null when there's
   *  no (positive-width) region. */
  function loopRegionBars(): { from: number; to: number } | null {
    const r = transport.loopRegion();
    if (!r) return null;
    const bpb = beatsPerBar();
    const from = Math.max(0, Math.round(r[0] / bpb));
    const to = Math.round(r[1] / bpb);
    return to > from ? { from, to } : null;
  }

  /** Insert blank bars equal to the loop region's length at its start; later
   *  material slides right (clips straddling the start are split there). */
  function handleInsertTime() {
    const lr = loopRegionBars();
    const s = session();
    if (!lr || !s) return;
    history.beginTransaction();
    setSession(insertSilence(s, lr.from, lr.to - lr.from));
  }

  /** Delete the loop region's bars and close the gap; clips losing all their
   *  span vanish, ones overlapping an edge are trimmed/split. */
  function handleDeleteTime() {
    const lr = loopRegionBars();
    const s = session();
    if (!lr || !s) return;
    history.beginTransaction();
    const { session: next, survivingClipIds } = deleteTime(s, lr.from, lr.to);
    setSession(next);
    setSelectedClipIds((sel) => new Set<number>([...sel].filter((id) => survivingClipIds.has(id))));
    const eid = clipIdForEditor(editorTarget());
    if (eid != null && !survivingClipIds.has(eid)) setEditorTarget(null);
    void clearSongLoop(); // the region's later edge no longer exists
  }

  /** Duplicate the loop region's content and slot the copy in right after it,
   *  pushing later material right. Selects the new clips. */
  function handleDuplicateTime() {
    const lr = loopRegionBars();
    const s = session();
    if (!lr || !s) return;
    history.beginTransaction();
    const { session: next, newClipIds } = duplicateTime(s, lr.from, lr.to);
    setSession(next);
    if (newClipIds.length > 0) selectClips(newClipIds);
  }

  /** Prompt for a positive bar count and ripple every clip whose start lies at
   *  or past `bar` to the right by that many bars (clips straddling `bar` are
   *  split there). Decouples blank-time insertion from the loop region —
   *  useful when you want to drop, say, "8 empty bars right here" without
   *  setting up a region first. */
  async function handleInsertEmptyBarsAt(bar: number) {
    const s = session();
    if (!s) return;
    const songId = workspace.activeSongId();
    const n = await enterNumber({ title: `Insert empty bars at bar ${bar + 1}`, label: "Number of bars", value: 4, min: 1, step: 1, submitLabel: "Insert",
      validate: (value) => Number.isInteger(value) ? null : "Enter a whole number of bars." });
    if (n == null || workspace.activeSongId() !== songId || session() !== s) return;
    history.beginTransaction();
    setSession(insertSilence(s, bar, n));
  }

  /** Replace the clip selection with every clip whose span overlaps the
   *  current loop region. Wired into the ruler's right-click menu when a
   *  region is set; complements the existing Insert/Duplicate/Delete time
   *  edits that already treat the region as the arrangement's time selection. */
  function handleSelectClipsInLoopRegion() {
    const s = session();
    const lr = loopRegionBars();
    if (!s || !lr) return;
    const ids: number[] = [];
    for (const t of s.tracks) {
      for (const c of t.clips) {
        const startBar = c.start_bars;
        const endBar = c.start_bars + c.length_bars;
        // Half-open overlap: a clip touching the region's right edge from
        // outside doesn't count, matching how labels.insert/delete treat the
        // edges as exclusive on the high end.
        if (endBar > lr.from + 1e-9 && startBar < lr.to - 1e-9) ids.push(c.id);
      }
    }
    selectClips(ids);
  }

  /** Right-click on empty lane space — create a clip, paste, drop a marker, or
   *  (when a loop region is set) run a ripple edit over that span. */
  function handleLaneContextMenu(trackId: number, barsRaw: number, e: MouseEvent) {
    const snapped = snapToGrid(barsRaw, clipSnapBars());
    const bar = barAt(barsRaw);
    const lr = loopRegionBars();
    const labels = lr ? timeRangeLabels(lr.from, lr.to) : null;
    const blocked = clipAddBlockedReason(session()?.tracks.find((t) => t.id === trackId));
    openContextMenu(e, [
      menuItem("Create clip here", () => handleCreateClipAt(trackId, snapped),
        blocked ? { disabled: true, hint: blocked } : undefined),
      hasClips() &&
        menuItem("Paste clip(s) here", () => handlePasteClipsAt(trackId, snapped),
          blocked ? { disabled: true, hint: blocked } : { hint: "⌘V" }),
      menuSeparator,
      menuItem(`Insert N empty bars at bar ${bar + 1}…`, asHandler(() => handleInsertEmptyBarsAt(bar)), {
        hint: "ripples right",
      }),
      labels && menuSeparator,
      labels && menuItem(labels.insert, handleInsertTime, { hint: "⌘I" }),
      labels && menuItem(labels.duplicate, handleDuplicateTime, { hint: "⌘⇧D" }),
      labels && menuItem(labels.delete, handleDeleteTime, { danger: true, hint: "⌘⇧⌫" }),
      menuSeparator,
      menuItem(`Add marker at bar ${bar + 1}`, () => handleAddMarker(bar)),
    ]);
  }

  function handlePianoRollClose() {
    const phraseId = phraseIdForEditor(editorTarget());
    if (phraseId == null || !phraseEditorEl) { setEditorTarget(null); return; }
    if (phraseClosing) return;
    phraseClosing = true;
    phraseTransition?.cancel();
    phraseOrigin = phraseCardBounds(phraseId) ?? phraseOrigin;
    const finish = () => {
      if (phraseIdForEditor(editorTarget()) === phraseId) setEditorTarget(null);
      phraseClosing = false;
      phraseWorkspaceEl?.querySelector<HTMLElement>(`[data-phrase-id="${phraseId}"]`)?.focus({ preventScroll: true });
    };
    if (window.matchMedia("(prefers-reduced-motion: reduce)").matches) { finish(); return; }
    phraseTransition = phraseEditorEl.animate([
      { transform: "none", opacity: 1, borderRadius: "0px" },
      { transform: phraseZoomTransform(), opacity: 0, borderRadius: "16px" },
    ], { duration: 260, easing: "cubic-bezier(.4,0,.2,1)", fill: "forwards" });
    phraseTransition.onfinish = finish;
  }

  const editingClipInfo = createMemo(() => {
    const target = editorTarget();
    const s = session();
    if (target == null || !s) return null;
    if (target.kind === "phrase") {
      const clip = phraseEditorClip(s, target.phraseId);
      return clip ? { clip, trackIdx: -1, target } : null;
    }
    const info = findClipAndTrackIndex(s, target.clipId);
    if (!info) return null;
    const phrase = s.patterns?.find((item) => item.id === info.clip.pattern_id);
    return phrase
      ? { ...info, target, clip: { ...info.clip, notes: phrase.notes, audio: phrase.audio ?? info.clip.audio } }
      : { ...info, target };
  });

  /** The session the piano roll previews notes with. An audio clip opens the
   *  vocal editor, which needs none. */
  const editingPreview = createMemo(() => {
    const current = session();
    const info = editingClipInfo();
    return current && info && !info.clip.audio ? phrasePreviewSession(current, info.clip, info.trackIdx) : undefined;
  });

  /** Notes from every *other* clip (any track), mapped into the editing clip's
   *  beat-space and clipped to its span — drawn faintly behind the real notes
   *  in the piano roll so you can write parts that fit the surrounding music. */
  const ghostNotes = createMemo<Note[]>(() => {
    const info = editingClipInfo();
    const s = session();
    if (!info || !s || info.target.kind === "phrase") return [];
    const bpb = s.time_signature[0];
    const editStartBeats = info.clip.start_bars * bpb;
    const editLenBeats = info.clip.length_bars * bpb;
    const out: Note[] = [];
    for (const t of s.tracks) {
      if (t.muted) continue;
      for (const c of t.clips) {
        if (c.id === info.clip.id || c.muted) continue;
        const shift = c.start_bars * bpb - editStartBeats;
        for (const n of effectiveClipNotes(c, bpb)) {
          const start = n.start_beats + shift;
          const end = start + n.length_beats;
          if (end <= 1e-6 || start >= editLenBeats - 1e-6) continue;
          const clampedStart = Math.max(0, start);
          out.push({
            ...n,
            start_beats: clampedStart,
            length_beats: Math.min(end, editLenBeats) - clampedStart,
          });
        }
      }
    }
    return out;
  });

  const projectName = () => {
    // Prefer the user-set Session.title, then the saved-file basename, else "untitled".
    const t = session()?.title?.trim();
    if (t) return t;
    const path = projectPath();
    if (!path) return "untitled";
    const slash = path.lastIndexOf("/");
    return slash >= 0 ? path.slice(slash + 1) : path;
  };

  // The native menu bar and the window title.
  if (isTauri()) {
    createEffect(() => {
      void getCurrentWindow().setTitle(windowTitle(projectName(), hasUnsavedWork())).catch(() => {});
    });
    onMount(() => {
      const connected = connectMenuBar({
        openDemo: () => void handleOpenDemo(),
        exportStems: () => void handleExportStems(),
        exportMidi: () => void handleExportMidi(),
        toggleMixer: () => setShowMixer((open) => !open),
        togglePatch: () => setShowPatch((open) => !open),
        toggleMixCheck,
        toggleSounds: toggleBrowserSidebar,
        showShortcuts: () => setShowShortcuts(true),
        openAudioSettings: () => setShowAudioSettings(true),
        openRecent: (path) => void handleOpenRecent(path),
      });
      // A menu that the backend refused has removed its own listeners.
      onCleanup(() => void connected.then((disconnect) => disconnect(), () => {}));
    });
  }

  /** Patch a free-form session-info field (`title` / `author` / `notes`) in
   *  one undo step. Empty trimmed string clears the field back to undefined. */
  function setSessionInfoField(key: "title" | "author" | "notes", value: string) {
    const trimmed = value.trim();
    history.beginTransaction();
    setSession((s) => (s ? { ...s, [key]: trimmed === "" ? undefined : value } : s));
  }

  function dropEffectOnTrack(trackId: number, kind: string) {
    const track = session()?.tracks.find((item) => item.id === trackId);
    const def = effectDef(kind);
    if (!track || !def) return;
    handleEffectsChainChange(trackId, [...(track.effects ?? []), { kind: def.kind, params: def.params.map((param) => param.default) }]);
  }

  function dropChainOnTrack(trackId: number, json: string) {
    const track = session()?.tracks.find((item) => item.id === trackId);
    if (!track) return;
    try {
      const chain = JSON.parse(json) as EffectSpec[];
      if (!Array.isArray(chain) || !chain.every((fx) => fx && typeof fx.kind === "string" && Array.isArray(fx.params) && fx.params.every(Number.isFinite))) return;
      handleEffectsChainChange(trackId, [...(track.effects ?? []), ...chain]);
    } catch { /* Ignore malformed drag payloads. */ }
  }

  function dropPatternOnClip(clipId: number, json: string) {
    try {
      const pattern = JSON.parse(json) as UserPattern;
      if (!pattern || !Array.isArray(pattern.notes) || !pattern.notes.every((note) => note && [note.pitch, note.start_beats, note.length_beats, note.velocity].every(Number.isFinite))) return;
      selectClips([clipId]);
      handleApplyPatternToSelectedClips(pattern, false);
    } catch { /* Ignore malformed drag payloads. */ }
  }

  /** Ask for a length in bars and give it to every selected clip. */
  async function typeSelectedClipLength(current: number, count: number) {
    const songId = workspace.activeSongId();
    const bars = await enterNumber({
      title: count > 1 ? `Set the length of ${count} clips` : "Set the clip's length",
      label: "Length in bars", value: Number(current.toFixed(3)), min: 0.25, step: 0.25, submitLabel: "Set length",
      validate: (value) => (value > 0 ? null : "Enter a length above 0 bars."),
    });
    if (bars == null || bars <= 0 || workspace.activeSongId() !== songId) return;
    patchSelectedClips(() => ({ length_bars: bars }));
  }

  function workspaceCommands(): Command[] {
    const s = session();
    const edited = editingClipInfo();
    const selected = s?.tracks.filter((track) => selectedTrackIds().has(track.id) && !track.is_group) ?? [];
    const clipTracks = s?.tracks.filter((track) => track.clips.some((clip) => selectedClipIds().has(clip.id))) ?? [];
    const track = edited ? s?.tracks[edited.trackIdx]
      : clipTracks.length === 1 ? clipTracks[0]
      : selected.length === 1 ? selected[0] : undefined;
    const clipSelected = selectedClipIds().size > 0;
    const structuralEdit = recording() || countingIn();
    const items: Command[] = [
      ...noteCommands(),
      { id: "sound", label: "Choose a sound", group: "Selection", keywords: "instrument preset synth", disabled: !track, run: () => { if (track) { setBrowserTargetTrackId(track.id); openBrowserSidebar(); } } },
      { id: "motion", label: "Shape motion", group: "Selection", keywords: "automate automation vibrato tremolo filter sweep delay drive expression", disabled: !track, run: () => { if (track) openMotion(track.id, edited?.clip.id); } },
      { id: "effects", label: "Open effects", group: "Selection", keywords: "fx rack reverb compressor track panel", disabled: !track, run: () => { if (track) openTrackPanel(track.id, "effects", { effectRow: "first" }); } },
      { id: "track-sound", label: "Open sound", group: "Selection", keywords: "instrument synth envelope filter track panel", disabled: !track, run: () => { if (track) openTrackPanel(track.id, "sound"); } },
      { id: "open-demo", label: "Open demo song", group: "Project", run: () => void handleOpenDemo() },
      { id: "edit-notes", label: "Edit notes", group: "Selection", disabled: editorTarget() != null || soleSelectedClipId() == null, run: () => { const id = soleSelectedClipId(); if (id != null) handleOpenClip(id); } },
      { id: "loop-selection", label: "Loop selection", group: "Selection", shortcut: "⇧L", disabled: !clipSelected, run: handleLoopSelection },
      { id: "duplicate-clips", label: "Duplicate clips", group: "Selection", shortcut: "⌘D", disabled: !clipSelected || editorTarget() != null || structuralEdit, run: handleDuplicateSelectedClips },
      { id: "quantize-clips", label: "Quantize clips to 1/16 notes", group: "Selection", keywords: "timing snap notes", disabled: !clipSelected || editorTarget() != null, run: () => handleQuantizeSelectedClips(4) },
      { id: "duplicate-tracks", label: "Duplicate tracks", group: "Selection", disabled: selected.length === 0 || structuralEdit, run: handleDuplicateSelectedTracks },
      { id: "group", label: "Group tracks", group: "Selection", shortcut: "⌘G", disabled: selected.length === 0 || structuralEdit, run: handleGroupSelectedTracks },
      { id: "instrument", label: "Add sound", group: "Create", keywords: "synth keys melody track", disabled: structuralEdit,
        run: () => { if (showArrangement()) handleAddTrack(); else setAddingSharedSound(true); } },
      { id: "sample", label: "Add sample", group: "Create", keywords: "wav audio file", disabled: structuralEdit, run: () => void handleAddSampleTrack() },
      { id: "drums", label: "Program drums", group: "Create", keywords: "beat kit rhythm", disabled: structuralEdit, run: handleAddDrumTrack },
      { id: "audio", label: "Record audio", group: "Create", keywords: "microphone vocal", disabled: structuralEdit, run: handleAddAudioTrack },
      { id: "play", label: playback.isPlaying() ? "Stop playback" : "Play", group: "Transport", shortcut: "Space", run: () => void playback.togglePlay() },
      { id: "undo", label: "Undo", group: "Edit", shortcut: "⌘Z", disabled: !history.canUndo() || structuralEdit, run: () => stepHistory("undo") },
      { id: "redo", label: "Redo", group: "Edit", shortcut: "⌘⇧Z", disabled: !history.canRedo() || structuralEdit, run: () => stepHistory("redo") },
      { id: "find-clip", label: "Find a clip", group: "Navigate", shortcut: "⌘F", run: () => setShowClipFinder(true) },
      { id: "browser", label: "Sounds", group: "View", shortcut: "⇧B", keywords: "browser presets samples effects", run: toggleBrowserSidebar },
      { id: "video", label: showVideo() ? "Return to music" : "Open video", group: "View", keywords: "strøk strok picture motion preview drawing film", run: toggleVideo },
      { id: "mixer", label: "Mixer", group: "View", shortcut: "⇧M", run: () => setShowMixer((open) => !open) },
      { id: "patch", label: "Patch canvas", group: "View", shortcut: "⇧P", keywords: "signal path routing cables effects buses sidechain duck", run: () => setShowPatch((open) => !open) },
      { id: "mix-check", label: "Mix check", group: "View", keywords: "loudness lufs true peak tone stereo analyze master reference", run: toggleMixCheck },
      { id: "source", label: "Source editor", group: "View", shortcut: "⌘⇧L", keywords: "code lovelace dsl", run: toggleSourceWorkspace },
      { id: "buses", label: "Routing & buses", group: "View", keywords: "send sidechain mixing", run: () => setShowBuses(true) },
      { id: "sections", label: "Sections", group: "View", keywords: "song verse chorus", run: () => setShowSections(true) },
      { id: "save", label: "Save project", group: "Project", shortcut: "⌘S", run: () => void handleSave() },
      { id: "open", label: "Open project", group: "Project", shortcut: "⌘O", run: () => void handleOpen() },
      { id: "bounce", label: "Export audio", group: "Export", shortcut: "⌘B", keywords: "bounce render wav flac loudness", run: handleBounce },
      { id: "stems", label: "Export stems", group: "Export", run: () => void handleExportStems() },
      { id: "audio-settings", label: "Audio settings", group: "Settings", keywords: "output device sample rate buffer latency interface cpu record offset", run: () => setShowAudioSettings(true) },
      { id: "shortcuts", label: "Keyboard shortcuts", group: "Help", shortcut: "?", run: () => setShowShortcuts(true) },
    ];
    for (const command of addEffectCommands()) {
      items.push({
        id: `add-effect-${command.id}`, label: command.label, group: "Effects", keywords: command.keywords,
        disabled: !track || structuralEdit,
        run: () => {
          if (!track) return;
          handleEffectsChainChange(track.id, [...(track.effects ?? []), command.effect()]);
          openTrackPanel(track.id, "effects", { effectRow: "last", control: command.focus });
        },
      });
    }
    const chainPlace = chainDestination(dockOpen() && dockTab() === "track" ? panelSubject() : null, track?.id ?? null);
    for (const entry of chainCommands(userEffectChains())) {
      items.push({
        id: entry.id, label: entry.label, group: "Effects", keywords: "saved effect chain fx",
        disabled: !chainPlace || structuralEdit,
        run: () => {
          if (!chainPlace) return;
          history.beginTransaction();
          setSession((cur) => (cur ? pasteEffects(cur, chainPlace, entry.chain.chain) : cur));
          if (chainPlace.kind !== "sound") showPanel(chainPlace, "effects");
        },
      });
    }
    return items;
  }

  /** What the master volume / pan curve panel draws while one of those two
   *  curves is open, or `null`. Worked out here, not in the JSX, so that "no
   *  panel" is a value the `<Show>` reads rather than an early return. */
  const masterCurvePanel = createMemo(() => {
    const s = session();
    const view = s?.master_automation_view;
    if (!s || (view !== "volume" && view !== "pan")) return null;
    const isPan = view === "pan";
    const points = isPan
      ? (s.master_automation?.pan ?? [])
      : (s.master_automation?.volume ?? []);
    const songLen = Math.max(beatsPerBar(), sessionLengthBeats(s));
    const pp = pixelsPerBeat();
    const w = Math.min(800, Math.max(360, songLen * pp + 24));
    const fmt = (v: number) => v.toFixed(2);
    return { isPan, points, staticValue: isPan ? (s.master_pan ?? 0) : (s.master_volume ?? 1.0), songLen, w, fmt };
  });

  /** The same for a master FX parameter's curve (`fx:<effect>:<param>`), or
   *  `null` when none is open or the effect or parameter no longer exists. */
  const masterEffectCurvePanel = createMemo(() => {
    const s = session();
    if (!s?.master_automation_view) return null;
    const m = /^fx:(\d+):(\d+)$/.exec(s.master_automation_view);
    if (!m) return null;
    const effectIdx = Number(m[1]);
    const paramIdx = Number(m[2]);
    const fx = s.master_effects?.[effectIdx];
    if (!fx) return null;
    const def = effectDef(fx.kind);
    const pdef = def?.params[paramIdx];
    if (!pdef) return null;
    const fmt = (v: number) =>
      `${pdef.step >= 1 ? v.toFixed(0) : v.toFixed(2)}${pdef.unit ? ` ${pdef.unit}` : ""}`;
    const points = fx.param_automation?.[paramIdx] ?? [];
    const songLen = Math.max(beatsPerBar(), sessionLengthBeats(s));
    const pp = pixelsPerBeat();
    // Panel width hugs the song span up to 800px; height fixed at 96px
    // for the curve area plus a slim header.
    const w = Math.min(800, Math.max(360, songLen * pp + 24));
    return { def, fx, pdef, paramIdx, points, songLen, w, fmt };
  });

  return (
    <SendBusActions.Provider value={sendBusActions}>
    <main class="h-screen w-screen flex flex-col bg-(--color-bg) text-(--color-text) overflow-hidden">
      <Header
        onShowCommands={() => setShowCommands(true)}
        onUndo={() => stepHistory("undo")} onRedo={() => stepHistory("redo")}
        canUndo={history.canUndo()} canRedo={history.canRedo()}
        projectName={projectName()}
        isDirty={hasUnsavedWork()}
        bounceStatus={bounceStatus()}
        onNew={asHandler(handleNew)}
        onOpen={asHandler(handleOpen)}
        onOpenDemo={() => void handleOpenDemo()}
        onSave={asHandler(handleSave)}
        onSaveAs={asHandler(handleSaveAs)}
        onBounce={handleBounce}
        onExportStems={asHandler(handleExportStems)}
        onExportMidi={asHandler(handleExportMidi)}
        onShowShortcuts={() => setShowShortcuts(true)}
        onShowProjectInfo={() => setShowProjectInfo(true)}
        onShowSections={() => setShowSections(true)}
        onShowBuses={() => setShowBuses(true)}
        hasGraphSynths={(session()?.graph_synths?.length ?? 0) > 0}
        onShowGraphSynths={() => setShowGraphSynths(true)}
        hasPreserved={(session()?.preserved?.regions?.length ?? 0) > 0}
        onShowPreserved={() => setShowPreserved(true)}
        recents={recents()}
        onOpenRecent={asHandler(handleOpenRecent)}
        videoOpen={showVideo()} onToggleVideo={toggleVideo}
        mixerOpen={showMixer()}
        onToggleMixer={() => setShowMixer((v) => !v)}
        patchOpen={showPatch()}
        onTogglePatch={() => setShowPatch((v) => !v)}
        browserOpen={showBrowser()}
        onToggleBrowser={toggleBrowserSidebar}
        sourceOpen={showSource()}
        onToggleSource={toggleSourceWorkspace}
      />
      <Show when={showCommands()}>
        <CommandPalette commands={workspaceCommands()} onClose={() => setShowCommands(false)} />
      </Show>
      <TransportBar
        playbackTargetKind={playback.chip()?.kind ?? "song"} playbackTargetName={playback.chip()?.name ?? "Song"}
        phraseTargetAvailable={(workspace.project()?.patterns.length ?? 0) > 0}
        phraseTargetName={(() => {
          const current = playbackTarget();
          const id = selectedPhraseId() ?? (current?.kind === "phrase" ? current.id : workspace.project()?.patterns[0]?.id);
          return workspace.project()?.patterns.find((phrase) => phrase.id === id)?.name;
        })()}
        onChoosePlaybackTarget={(kind) => {
          const current = playbackTarget();
          const id = kind === "phrase"
            ? selectedPhraseId() ?? (current?.kind === "phrase" ? current.id : workspace.project()?.patterns[0]?.id)
            : workspace.activeSongId();
          if (id != null) playback.chooseTarget({ kind, id });
        }}
        state={playback.playState()}
        positionBeats={phrasePlayback.active() != null ? phrasePositionBeats()
          : playbackTarget()?.kind === "phrase" ? playback.phrasePlayheadBeats(playbackTarget()!.id) : transport.positionBeats(songTiming())}
        totalBeats={transportTotalBeats()}
        beatsPerBar={beatsPerBar()}
        bpm={bpm()}
        timeSignature={session()?.time_signature ?? [4, 4]}
        loopEnabled={transport.loopEnabled()}
        loopRegion={transport.loopRegion()}
        metronomeEnabled={transport.metronomeEnabled()}
        metronomeVolume={session()?.metronome_volume ?? 0.5}
        onChangeMetronomeVolume={(v) => {
          history.beginTransaction();
          setSession((s) => (s ? { ...s, metronome_volume: Math.max(0, Math.min(1.5, v)) } : s));
        }}
        masterVolume={masterVolume()}
        swing={swing()}
        level={transport.level()}
        cpu={audioSettings.cpu()}
        onOpenAudioSettings={() => setShowAudioSettings(true)}
        mixCheckOpen={showMixCheck()}
        onToggleMixCheck={toggleMixCheck}
        recording={recording()}
        recordArmed={armedTrackId() != null}
        recordElapsedMs={recordElapsedMs()}
        countingIn={countingIn()}
        countInText={countInText()}
        countInBars={countInBars()}
        onChangeCountInBars={setCountInBars}
        inputLevel={inputLevel()}
        inputDevices={inputDevices()}
        activeInputDevice={activeInputDevice(inputDeviceName(), inputDevices())}
        onSelectInputDevice={(name) => setInputDeviceName(name)}
        onRefreshInputDevices={() => void refreshInputDevices()}
        monitorEnabled={monitorEnabled()}
        monitorActive={monitoringEffective(monitorEnabled(), armedTrackId() != null, recording())}
        onToggleMonitor={() => setMonitorEnabled((v) => !v)}
        midiInputs={midiInputs()}
        activeMidiInput={activeMidiPort(midiInputPort(), midiInputs())}
        onSelectMidiInput={(name) => setMidiInputPort(name)}
        onRefreshMidiInputs={() => void refreshMidiInputs()}
        midiActive={midiActive()}
        onToggleRecord={() => void handleToggleRecord()}
        onPlayStop={() => void playback.togglePlay()}
        onPauseResume={() => void playback.pauseOrResume()}
        reRendering={transport.rendering()}
        onToggleLoop={() => toggleSongLoop()}
        onClearLoop={() => clearSongLoop()}
        onSetLoop={(a, b) => setSongLoop(a, b)}
        onToggleMetronome={() => {
          const s = session();
          if (s) void playback.toggleMetronome();
        }}
        onChangeMasterVolume={handleChangeMasterVolume}
        masterVolumeAutomated={(session()?.master_automation?.volume?.length ?? 0) >= 2}
        masterPan={session()?.master_pan ?? 0}
        onChangeMasterPan={handleChangeMasterPan}
        masterPanAutomated={(session()?.master_automation?.pan?.length ?? 0) >= 2}
        onAutomateMasterVolume={handleAutomateMasterVolume}
        onAutomateMasterPan={handleAutomateMasterPan}
        masterMuted={session()?.master_muted ?? false}
        onToggleMasterMute={() => {
          setSession((cur) =>
            cur ? { ...cur, master_muted: !cur.master_muted } : cur,
          );
        }}
        masterFxCount={(session()?.master_effects ?? []).filter((fx) => fx.enabled !== false).length}
        onOpenMasterEffects={() => showPanel({ kind: "master" }, "effects")}
        onChangeSwing={handleChangeSwing}
        onChangeBpm={handleChangeBpm}
        onChangeTimeSignature={handleChangeTimeSignature}
        onSeekBeat={asHandler(handleSeek)}
        markers={markers()}
        onSelectMarkerBar={(bar) => void transport.seek(bar * beatsPerBar(), songTiming())}
        onClearAllMarkers={() => {
          history.beginTransaction();
          setMarkers([]);
        }}
        followPlayhead={followPlayhead()}
        onToggleFollowPlayhead={() => setFollowPlayhead((v) => !v)}
        automationWrite={autoWrite()}
        onToggleAutomationWrite={toggleAutoWrite}
      />
      <Show when={
        !showVideo() && editorTarget() == null
          && (selectedTrackIds().size > 1 || selectedClipIds().size > 1)
          && session()?.tracks.length
          ? session()
          : null
      }>
        {(current) => (
          <SelectionBar
            tracks={current().tracks}
            selectedTrackIds={selectedTrackIds()}
            selectedClipIds={selectedClipIds()}
            onAddInstrument={handleAddTrack}
            onAddSample={() => void handleAddSampleTrack()}
            onAddDrums={handleAddDrumTrack}
            onAddAudio={handleAddAudioTrack}
            onOpenDsl={handleOpenDslTrack}
            onBrowseSound={(trackId) => {
              setBrowserTargetTrackId(trackId);
              openBrowserSidebar();
            }}
            onOpenMotion={openMotion}
            onSetTracksMuted={(muted) => patchTracks(selectedTrackIds(), () => ({ muted }))}
            onSetTracksSoloed={(solo) => patchTracks(selectedTrackIds(), () => ({ solo }))}
            onDuplicateTracks={handleDuplicateSelectedTracks}
            onGroupTracks={handleGroupSelectedTracks}
            onDuplicateClips={handleDuplicateSelectedClips}
            onBeginTrackPropertyEdit={() => history.beginTransaction()}
            onChangeTrackVolume={handleChangeSelectedTrackVolume}
            onChangeTrackPan={handleChangeSelectedTrackPan}
            onChangeTrackTranspose={handleChangeTranspose}
            onResetTrackProperties={handleResetSelectedTrackProperties}
          />
        )}
      </Show>

      <Show when={!showVideo() && motionTarget()} keyed>
        {(target) => {
          const track = () => session()?.tracks.find((t) => t.id === target.trackId);
          const clips = () => track()?.clips.filter((c) => target.clipIds.has(c.id)) ?? [];
          const start = () => clips().length ? Math.min(...clips().map((c) => c.start_bars * beatsPerBar())) : 0;
          const end = () => Math.max(start() + beatsPerBar(), ...clips().map((c) => (c.start_bars + c.length_bars) * beatsPerBar()));
          return (
            <Show when={track()}>
              <MotionPanel
                track={track()!}
                notes={clips().filter((c) => !c.audio).flatMap((c) => c.notes)}
                scopeLabel={`${target.selected ? "Selected clips" : "All clips on this track"}${clips().some((c) => c.pattern_id != null) ? " · linked patterns update together" : ""}`}
                phraseStart={start()} phraseEnd={end()}
                songBeats={Math.max(end(), session() ? sessionLengthBeats(session()!) : beatsPerBar())}
                beatsPerBar={beatsPerBar()} bpm={bpm()}
                trackColor={resolveTrackColor(session()?.tracks.findIndex((t) => t.id === target.trackId) ?? 0)}
                onChangeEffects={(effects) => setTrackEffects(target.trackId, effects)}
                onTransformNotes={(edit) => setSession((s) => s ? transformTrackNotes(s, target.trackId, target.clipIds, edit) : s)}
                onBeginEdit={() => history.beginTransaction()}
                onClose={() => setMotionTarget(null)}
                onShowAutomation={(ei, pi) => { handleAutomateParam(target.trackId, ei, pi); setMotionTarget(null); }}
                onPlay={asHandler(async () => {
                  if (playback.isPlaying()) {
                    await playback.stop();
                    return;
                  }
                  setSongLoop(start(), end());
                  await playActiveSong(start());
                })}
                isPlaying={playback.sounding()?.kind === "song"}
              />
            </Show>
          );
        }}
      </Show>

      {/* The playback message lies over the top of the work area, so the
          layout does not move when it appears. Close hides it until the
          engine reports a different problem. */}
      <div class="relative z-40 h-0 shrink-0">
        <div class="absolute inset-x-0 top-0 flex flex-col">
        <Show when={transport.error() !== dismissedError() ? transport.error() : null}>
          {(error) => (
            <div role="alert" title={error()} class="flex items-center gap-3 px-5 py-2 bg-(--color-danger-tint) border-b border-(--color-danger-border) text-(--color-danger) text-xs shadow-lg backdrop-blur">
              <span data-message class="min-w-0 flex-1">{transportErrorSentence(error())}</span>
              <button class="grid h-6 w-6 shrink-0 place-items-center rounded hover:bg-(--color-danger)/15" aria-label="Close the message" title="Close"
                onClick={() => setDismissedError(error())}><UiIcon name="close" size={12} /></button>
            </div>
          )}
        </Show>
        <Show when={missingFiles().length > 0}>
          <MissingFiles files={missingFiles()} onLocate={(path) => void locateMissingFile(path)} onClose={() => setMissingFiles([])} />
        </Show>
        </div>
      </div>

      <Show
        when={session()}
        fallback={
          <div class="flex-1 flex items-center justify-center text-(--color-text-muted)">
            Loading…
          </div>
        }
      >
        {(s) => (
          <Show when={!showVideo()} fallback={
            <Show when={workspace.activeSongId()} keyed>{(id) => (
              <VideoWorkspace
                video={activeVideo()}
                session={s()} timing={songTiming()} projectPath={projectPath()}
                beat={transport.positionBeats(songTiming())} playing={transport.state() === "playing"}
                seek={(beat) => void handleSeek(beat)} stop={() => void playback.stop()}
                change={(video, discrete) => {
                  if (workspace.activeSongId() === id) changeVideo(video, discrete);
                }}
                notify={(message) => status.flash(message)}
                close={() => setShowVideo(false)} />
            )}</Show>
          }>
            <div class="flex-1 min-h-0 flex">
            <Show when={showBrowser()}>
              <BrowserSidebar
                tracks={s().tracks}
                targetTrackId={browserTargetTrackId()}
                onChangeTarget={(trackId) => {
                  if (trackId == null) {
                    setBrowserTargetTrackId(null);
                    return;
                  }
                  handleSelectTrack(trackId, false, false);
                }}
                onAuditionPreset={auditionPreset}
                onAuditionStandalonePreset={(expression, name) => {
                  void playBrowserAudition(prepareStandalonePresetAudition(expression, name), 1);
                }}
                onCreatePhraseFromPreset={(expression, name) => {
                  dropCanvasInstrument(expression, canvasCreationPosition?.() ?? { x: 52, y: 48 }, name);
                }}
                onApplyPreset={(trackId, expression) =>
                  handleChangeInstrument(trackId, expression)
                }
                onAuditionEffects={auditionEffects}
                onAuditionPattern={auditionPattern}
                onApplyEffects={(trackId, effects) => {
                  const t = session()?.tracks.find((t) => t.id === trackId);
                  if (!t) return;
                  handleEffectsChainChange(trackId, [
                    ...(t.effects ?? []),
                    ...structuredClone(effects),
                  ]);
                }}
                onStopBrowserAudition={() => playback.stopAuditions()}
                files={fileBrowser}
                onAuditionFile={(path, seconds, levelDb) => { void playBrowserAudition(prepareFileAudition(path, seconds, levelDb), 1); }}
                onPlaceFile={placeFileAtPlayhead}
                userPresets={userPresets()}
                onRemoveUserPreset={handleRemoveUserPreset}
                favorites={favorites()}
                onToggleFavorite={(name) => setFavorites((cur) => toggleFavorite(cur, name))}
                userPatterns={userPatterns()}
                onApplyPattern={asHandler(async (p) => {
                  if (selectedClipIds().size === 0) {
                    showToast("Select one or more clips first, then apply", "warn");
                    return;
                  }
                  const targetIds = new Set(selectedClipIds());
                  const targetSongId = workspace.activeSongId();
                  const sizing = await choose({ title: `Apply ${p.name}`, message: "Choose how the saved phrase fits the selected clips.", options: [
                    { value: "resize", label: "Resize clips to phrase", primary: true },
                    { value: "keep", label: "Keep clip lengths", description: "Notes past each clip's end won't sound." },
                  ] });
                  if (sizing != null) handleApplyPatternToSelectedClips(p, sizing === "resize", targetIds, targetSongId);
                })}
                onRemoveUserPattern={(name) => setUserPatterns(removeUserPattern(name))}
                onOpenPatternManager={() => setShowPatternManager(true)}
                userEffectChains={userEffectChains()}
                onRemoveUserEffectChain={handleRemoveUserEffectChain}
                onClose={() => setShowBrowser(false)}
                width={browserWidth()}
                onResize={setBrowserWidth}
              />
            </Show>
            {/* min-w-0 is load-bearing: as a flex item this wrapper's
                min-width defaults to its content's width, so a wide
                arrangement silently stretched it past the viewport — and the
                modal overlays (the sounds library, the piano roll)
                anchor `absolute inset-0` to it, centring them in the
                *content* width and pushing them partly or fully off-screen.
                Opening one could also focus-scroll the clipped ancestor,
                leaving the whole UI shifted after close. */}
            <div class="flex-1 min-w-0 min-h-0 flex" classList={{ "flex-row": dockLayout().side, "flex-col": !dockLayout().side }}>
            <div ref={phraseWorkspaceEl} class="flex-1 min-w-0 min-h-0 relative flex flex-col">
              <Show when={!showArrangement()}>
              <div class="absolute right-3 top-3 z-20">
                <button class="flex h-8 w-8 items-center justify-center rounded-lg border border-(--color-border-strong) bg-(--color-scrim) text-(--color-text-muted) hover:text-(--color-text)"
                  title="Show arrangement" aria-label="Show arrangement"
                  onClick={() => setShowArrangement(true)}><UiIcon name="song" size={16} /></button>
              </div>
              </Show>
              <div class="min-h-[180px] flex-1 relative overflow-hidden" classList={{ hidden: showArrangement() && arrangementPresentation() === "focused" }}>
                <PhraseCanvas project={workspace.project()!} activeSongId={workspace.activeSongId()}
                  onRegisterCanvasPointResolver={(resolver) => { resolveCanvasPoint = resolver; }}
                  audioPeaks={cardAudioPeaks}
                  active={editorTarget() == null && (!showArrangement() || arrangementPresentation() === "split")} initialView={canvasView()} onViewChange={updateCanvasView}
                  viewResetKey={canvasViewResetKey()}
                  boundInitialView={boundInitialCanvasView()}
                  fitInitialView={fitInitialCanvasView()}
                  onAuditionSong={(id) => { void playback.playOrStop({ kind: "song", id }); }}
                  auditioningSongId={((sound) => sound?.kind === "song" ? sound.id : null)(playback.sounding())}
                  songPositionBars={workspace.activeSongId() != null ? { [workspace.activeSongId()!]: transport.positionBeats(songTiming()) / beatsPerBar() } : {}}
                  onCreateSong={createCanvasSong} onOpenSong={(id, options) => { void openSong(id, options); }}
                  onFocusSong={(id) => { void focusCanvasSong(id); }}
                  onSeekSong={(id, bars) => { void (async () => { await focusCanvasSong(id); const song = workspace.project()?.songs.find((item) => item.id === id); if (song) await transport.seek(bars * song.time_signature[0], song); })(); }}
                  onSetSongLoop={(id, startBar, endBar) => { void (async () => { if (!await focusCanvasSong(id)) return; const beatsPerBar = session()?.time_signature[0] ?? 4; setSongLoop(startBar * beatsPerBar, endBar * beatsPerBar); })(); }}
                  onTransferPlacement={transferCanvasOccurrence}
                  onMuteSongPlacement={(ref, muted) => workspace.editProject((project) => setPlacementMuted(project, ref, muted))}
                  onDeleteSongPlacement={(ref) => workspace.editProject((project) => removePlacement(project, ref))}
                  onEditSongPlacement={(songId, _trackId, clipId) => { void (async () => { if (await focusCanvasSong(songId)) handleOpenClip(clipId); })(); }}
                  onAuditionPlacement={(source) => { void auditionCanvasPlacement(source); }}
                  onRenameSong={(id, name) => workspace.editProject((project) => renameSong(project, id, name))}
                  onMoveSong={(id, position) => workspace.editProject((project) => moveSong(project, id, position))}
                  onPlacePhraseInSong={placePhraseInSong} onDropInstrumentInSong={dropSoundInSong} onAddPhraseForSound={addPhraseForSound}
                  session={s()} selectedPhraseId={selectedPhraseId()} auditioningPlacement={auditioningPlacement()}
                  onChoosePhraseSound={(id) => setSoundAssignmentPhraseIds([id])}
                  onCreatePhrase={createCanvasPhrase}
                  onRenamePhrase={(id, name) => mutateWorkspace((current) => updatePhraseContent(current, id, { name }))}
                  onSelectPhrase={selectCanvasPhrase} onEditPhrase={openPhrase} onZoomIntoPhrase={openPhrase}
                  onAssignInstrument={(phraseId, instrumentId) => mutateWorkspace((current) => assignPhraseInstrument(current, phraseId, instrumentId).session)}
                  onDuplicatePhrase={(id) => duplicateCanvasPhrase(id, false)}
                  onDeletePhrase={(id) => { if (usagePhraseId() === id) setUsagePhraseId(null); workspace.editProject((project) => deletePhrase(project, id)); }}
                  onRemovePhraseCard={(id) => workspace.editProject((project) => removeLooseCard(project, id))}
                  onDuplicateSong={(id) => workspace.editProject((project) => duplicateSong(project, id).project)}
                  onDeleteSong={(id) => { void deleteCanvasSong(id); }}
                  onShowPhraseUsage={(id) => {
                    setSoundAssignmentPhraseIds([]);
                    setUsagePhraseId(id);
                  }}
                  onMakeInstrumentPrivate={(id) => mutateWorkspace((current) => createPrivateInstrumentVariation(current, id).session)}
                  onAddInstrument={() => setAddingSharedSound(true)} onEditInstrument={(instrumentId) => openPanelOnSound({ kind: "shared", instrumentId })}
                  onRenameInstrument={(id, name) => mutateWorkspace((current) => updateInstrumentDefinition(current, id, { name }))}
                  onDuplicateInstrument={(id) => workspace.editProject((project) => duplicateInstrument(project, id).project)}
                  onDeleteInstrument={(id) => workspace.editProject((project) => deleteInstrument(project, id))}
                  onDropInstrumentExpression={dropCanvasInstrument}
                  onRegisterInstrumentDrop={(handler) => { dropInstrumentOnCanvas = handler; }}
                  onRegisterCreationPosition={(resolver) => { canvasCreationPosition = resolver; }}
                  onAssignInstrumentExpression={assignExpressionToPhrase}
                  onDropInstrumentAt={(id, x, y) => dropInstrumentAt(id, x, y)} />
              </div>
              <Show when={showArrangement()}>
                <div ref={songWorkspaceEl} class="min-h-[180px] flex flex-col border-t border-(--color-border-strong)"
                  classList={{ "flex-1": arrangementPresentation() === "focused", "shrink-0": arrangementPresentation() === "split" }}
                  style={{ height: arrangementPresentation() === "split" ? `${arrangementSplitHeight()}px` : undefined }}>
                <Show when={arrangementPresentation() === "split"}>
                  <div role="separator" aria-label="Resize canvas and song" aria-orientation="horizontal" aria-valuemin={180}
                    aria-valuemax={Math.max(180, (phraseWorkspaceEl?.clientHeight ?? window.innerHeight) - 180)} aria-valuenow={arrangementSplitHeight()} tabIndex={0}
                    class="h-1.5 shrink-0 cursor-row-resize bg-(--color-hover) hover:bg-(--color-accent)/40" onPointerDown={splitResize.begin} onKeyDown={splitResize.keydown} />
                </Show>
                <div class="flex h-8 shrink-0 items-center gap-2 px-3 border-b border-(--color-border) text-xs text-(--color-text-muted)">
                  <button aria-label="Back to canvas" title="Back to canvas" onClick={closeSong}><UiIcon name="chevronLeft" size={16} /></button>
                  <span class="min-w-0 flex-1 truncate"><span class="text-(--color-text-dim)">Song · </span>{workspace.project()?.songs.find((song) => song.id === workspace.activeSongId())?.name}</span>
                  <button class="toggle rounded-md border border-(--color-border) px-2 py-1 text-[13px] font-medium" aria-pressed={arrangementPresentation() === "split"}
                    onClick={() => setArrangementPresentation((current) => current === "split" ? "focused" : "split")}>
                    Browse phrases
                  </button>
                </div>
                <Arrangement
                revealedTrackId={selectedClipIds().size > 0 ? revealedPlacementTrackId() : null}
                onEraseClips={handleRemoveClips}
                onOpenUndoStep={() => history.openStep()}
                onCloseUndoStep={() => history.closeStep()}
                onMakeClipUnique={(id) => { selectClips([id]); handleMakeClipUnique(id); handleOpenClip(id); }}
                phraseUseCount={patternInstanceCount}
                onOpenPhraseSounds={(trackId) => openTrackPanel(trackId, "sound")}
                selectedPhraseId={selectedPhraseId()}
                focusedClipId={clipIdForEditor(editorTarget())}
                onBeginMixEdit={() => history.beginTransaction()}
                session={s()}
                samplePeaks={samplePeaksFor}
                clipPeaks={clipPeaksFor}
                clipWindow={clipWindowFor}
                clipMaxLengthBars={clipMaxLengthBarsFor}
                clipMinStartBars={clipMinStartBarsFor}
                registerScrollEl={(el) => {
                  arrangementScrollEl = el ?? undefined;
                  if (!el) return;
                  // Restore the persisted scroll once the element is mounted —
                  // before the first paint so the user doesn't see a flash at
                  // bar 0. Saved values are set during workspace restore below.
                  if (pendingArrangementScroll != null) {
                    el.scrollLeft = pendingArrangementScroll.left;
                    el.scrollTop = pendingArrangementScroll.top;
                    pendingArrangementScroll = null;
                  }
                  requestAnimationFrame(applyPendingArrangementFit);
                  if (typeof ResizeObserver !== "undefined") {
                    const observer = new ResizeObserver(() => applyPendingArrangementFit());
                    observer.observe(el);
                    onCleanup(() => observer.disconnect());
                  }
                  // Mirror scroll to signals on idle ticks (rAF-coalesced so
                  // a fast scroll doesn't fire dozens of writes per frame).
                  let pending = false;
                  el.addEventListener("scroll", () => {
                    if (pending) return;
                    pending = true;
                    requestAnimationFrame(() => {
                      pending = false;
                      if (!arrangementScrollEl) return;
                      setArrangementScrollLeft(arrangementScrollEl.scrollLeft);
                      setArrangementScrollTop(arrangementScrollEl.scrollTop);
                    });
                  });
                }}
                pixelsPerBeat={pixelsPerBeat()}
                onZoomBy={(factor) => setPixelsPerBeat((p) => Math.max(MIN_PIXELS_PER_BEAT, Math.min(MAX_PIXELS_PER_BEAT, p * factor)))}
                onZoomOut={(factor) => {
                  songExitProgress *= factor;
                  if (songExitProgress < .72) { songExitProgress = 1; closeSong(); }
                }}
                positionBeats={transport.positionBeats(songTiming())}
                isPlaying={transport.state() === "playing"}
                trackLevel={trackMeters.level}
                selectedClipIds={selectedClipIds()}
                selectedTrackIds={selectedTrackIds()}
                loopRegion={transport.loopRegion()}
                loopEnabled={transport.loopEnabled()}
                onSelectClip={handleSelectClip}
                onOpenClip={handleOpenClip}
                onToggleClipMute={handleToggleClipMute}
                onToggleClipLoop={handleToggleClipLoop}
                onClipContextMenu={handleClipContextMenu}
                onLaneContextMenu={handleLaneContextMenu}
                onSeekBeat={asHandler(handleSeek)}
                onSetLoop={(a, b) => setSongLoop(a, b)}
                onClearLoop={() => clearSongLoop()}
                onInsertTime={handleInsertTime}
                onDuplicateTime={handleDuplicateTime}
                onDeleteTime={handleDeleteTime}
                onSelectClipsInRegion={handleSelectClipsInLoopRegion}
                markers={markers()}
                onAddMarker={handleAddMarker}
                onRenameMarker={handleRenameMarker}
                onDeleteMarker={handleDeleteMarker}
                onMoveMarker={handleMoveMarker}
                onChangeMarkerColor={handleChangeMarkerColor}
                tempoChanges={session()?.tempo_changes ?? []}
                baseBpm={bpm()}
                onAddTempoChange={handleAddTempoChange}
                onEditTempoChange={handleEditTempoChange}
                onDeleteTempoChange={handleDeleteTempoChange}
                onMoveTempoChange={handleMoveTempoChange}
                sections={session()?.sections ?? []}
                onOpenSections={() => setShowSections(true)}
                onAddTrack={handleAddTrack}
                onAddSampleTrack={asHandler(handleAddSampleTrack)}
                onRenameTrack={handleRenameTrack}
                onChangeInstrument={handleChangeInstrument}
                onToggleMute={handleToggleMute}
                onToggleSolo={handleToggleSolo}
                onOpenLibrary={(trackId) => openTrackPanel(trackId, "sound")}
                onLoadSample={asHandler(handleLoadSampleAsInstrument)}
                onAddAudioClip={asHandler(handleAddAudioClip)}
                armedTrackId={armedTrackId()}
                onToggleRecordArm={handleToggleRecordArm}
                onOpenEffectRack={(trackId) => openTrackPanel(trackId, "effects")}
                onOpenBusEffects={(busId) => showPanel({ kind: "bus", busId }, "effects")}
                onAddDuck={handleAddTrackDuck}
                onChangeDuck={handleChangeDuck}
                onRemoveDuck={handleRemoveDuck}
                onChangeVolume={handleChangeVolume}
                onChangePan={handleChangePan}
                onChangeTranspose={handleChangeTranspose}
                onChangeTrackColor={handleChangeTrackColor}
                onSelectTrack={handleSelectTrack}
                onRemoveSelectedTracks={handleRemoveSelectedTracks}
                onDuplicateSelectedTracks={handleDuplicateSelectedTracks}
                onToggleTrackCollapse={handleToggleTrackCollapse}
                onResizeTrack={handleResizeTrack}
                onToggleTrackLock={handleToggleTrackLock}
                onMoveTrack={handleMoveTrack}
                onDuplicateTrack={handleDuplicateTrack}
                onInsertTrack={handleInsertTrack}
                onIsolateTrack={handleIsolateTrack}
                onBounceTrack={asHandler(handleBounceTrack)}
                onDuplicateTrackAsTemplate={handleDuplicateTrackAsTemplate}
                onDropPattern={dropPatternOnClip}
                onChangeTrackNotes={(trackId, notes) => {
                  history.beginTransaction();
                  setSession((cur) =>
                    cur
                      ? {
                          ...cur,
                          tracks: cur.tracks.map((t) =>
                            t.id === trackId ? { ...t, notes } : t,
                          ),
                        }
                      : cur,
                  );
                }}
                onChangeTrackIcon={(trackId, icon) => {
                  history.beginTransaction();
                  setSession((cur) =>
                    cur
                      ? {
                          ...cur,
                          tracks: cur.tracks.map((t) =>
                            t.id === trackId ? { ...t, icon } : t,
                          ),
                        }
                      : cur,
                  );
                }}
                onRemoveTrack={handleRemoveTrack}
                onGroupTrack={(id) => handleGroupTracks(targetTrackIds(id))}
                onRemoveFromGroup={handleRemoveFromGroup}
                onMoveTracksToGroup={handleMoveTracksToGroup}
                onDropTracks={handleDropTracks}
                onUngroup={handleUngroupGroup}
                onAddTrackToGroup={handleAddTrackToGroup}
                onSetAllCollapsed={handleSetAllCollapsed}
                hideMutedTracks={hideMutedTracks()}
                onToggleHideMutedTracks={() => setHideMutedTracks((v) => !v)}
                onChangeAutomation={handleChangeAutomation}
                onSetAutomationView={handleSetAutomationView}
                onChangeTrackDelay={handleChangeTrackDelay}
                onChangeTrackSwing={handleChangeTrackSwing}
                sessionSwing={session()?.swing ?? 0}
                bpm={bpm()}
                followPlayhead={followPlayhead()}
                onDropInstrument={handleChangeInstrument}
                onDropInstrumentAt={(sound, trackId, startBars) => placeInstrumentInSong(sound.expression, trackId, startBars, sound.name)}
                onDropInstrumentOnClip={(sound, clipId) => void assignInstrumentToPlacement(sound.expression, clipId, sound.name)}
                onSaveTrackInstrumentAsPreset={asHandler(handleSaveTrackInstrumentAsPreset)}
                onSaveTrackChainAsPreset={asHandler(handleSaveTrackChainAsPreset)}
                userEffectChains={userEffectChains()}
                onAppendEffectChain={(trackId, chain) => {
                  const t = session()?.tracks.find((tt) => tt.id === trackId);
                  if (!t) return;
                  handleEffectsChainChange(trackId, [
                    ...(t.effects ?? []),
                    ...structuredClone(chain),
                  ]);
                }}
                onResetTrack={handleResetTrack}
                onToggleSoloDefeat={(trackId) => {
                  const next = !session()?.tracks.find((t) => t.id === trackId)?.solo_defeat;
                  patchTracks(targetTrackIds(trackId), () => ({ solo_defeat: next }));
                }}
                onToggleFxBypass={(trackId) => {
                  const next = !session()?.tracks.find((t) => t.id === trackId)?.fx_bypass;
                  patchTracks(targetTrackIds(trackId), () => ({ fx_bypass: next }));
                }}
                onToggleDrumView={(trackId) => {
                  const next = !session()?.tracks.find((t) => t.id === trackId)?.drum_view;
                  patchTracks(targetTrackIds(trackId), () => ({ drum_view: next }));
                }}
                onSelectAllClipsOnTrack={(trackId) => {
                  const t = session()?.tracks.find((tt) => tt.id === trackId);
                  if (!t) return;
                  selectClips(t.clips.map((c) => c.id));
                }}
                onUnmuteAllClipsOnTrack={(trackId) => {
                  history.beginTransaction();
                  setSession((cur) =>
                    cur
                      ? {
                          ...cur,
                          tracks: cur.tracks.map((t) =>
                            t.id === trackId
                              ? { ...t, clips: t.clips.map((c) => (c.muted ? { ...c, muted: false } : c)) }
                              : t,
                          ),
                        }
                      : cur,
                  );
                }}
                onClearAllClipsOnTrack={(trackId) => {
                  history.beginTransaction();
                  setSession((cur) =>
                    cur
                      ? {
                          ...cur,
                          tracks: cur.tracks.map((t) =>
                            t.id === trackId ? { ...t, clips: [] } : t,
                          ),
                        }
                      : cur,
                  );
                  // Drop any selected clip ids that pointed at this track's now-removed clips.
                  setSelectedClipIds((sel) => {
                    const next = new Set(sel);
                    const removed = session()?.tracks.find((t) => t.id === trackId)?.clips ?? [];
                    for (const c of removed) next.delete(c.id);
                    return next;
                  });
                }}
                onDropEffect={dropEffectOnTrack}
                onDropEffectChain={dropChainOnTrack}
                onCreateClipAt={handleCreateClipFromLane}
                clipSnapBars={clipSnapBars()}
                onChangeSnap={setClipSnapBars}
                clipDragDeltaBars={clipDragDelta()}
                clipDragLaneMoves={clipDragLaneMoves()}
                onClipMoveStart={handleClipMoveStart}
                onClipMoveMove={handleClipMoveMove}
                onClipMoveEnd={handleClipMoveEnd}
                onResizeClip={handleResizeClip}
                onResizeClipLeft={handleResizeClipLeft}
                />
                </div>
              </Show>
              <Show when={editingClipInfo()}>
                {(shown) => {
                  // The editor's parts read the clip through `info`. Closing
                  // the editor can rerun one of them before Solid removes it,
                  // and the Show's own accessor throws "Stale read" then. The
                  // last clip shown answers that read instead.
                  let last = shown();
                  const info = () => {
                    const now = editingClipInfo();
                    if (now) last = now;
                    return last;
                  };
                  return (
                  <div
                    ref={(element) => { phraseEditorEl = element; swallowOpeningClicks(element); }}
                    tabIndex={-1}
                    aria-label={info().target.kind === "phrase" ? "Phrase detail" : "Clip editor"}
                    class={info().target.kind === "phrase" ? "absolute inset-0 z-30 overflow-hidden bg-(--color-bg) outline-none" : "relative shrink-0 min-h-[220px] max-h-[70dvh]"}
                    // The mixer needs the whole height for its faders. The
                    // editor gives way while it is open and keeps its state.
                    classList={{ hidden: showMixer() }}
                    style={info().target.kind === "phrase" ? { "transform-origin": "top left" } : { height: "clamp(220px, 52dvh, 62%)" }}
                  >
                  <Show when={!info().clip.audio} fallback={
                    <Show when={audioEditor() === "warp" && !!parseSampleEdit(info().clip.audio!)?.follow} fallback={
                    <VocalEditor
                      audio={info().clip.audio!}
                      title={info().clip.name ?? "Vocal"}
                      onChange={changeEditingAudio}
                      onBeginEdit={() => history.beginTransaction()}
                      onOpenUndoStep={() => history.openStep()}
                      onCloseUndoStep={() => history.closeStep()}
                      onClose={handlePianoRollClose}
                      playheadSeconds={info().target.kind === "phrase"
                        ? editorBeatsToSeconds(playback.phrasePlayheadBeats(info().clip.id), 0, false)
                        : editorBeatsToSeconds(transport.positionBeats(songTiming()), info().clip.start_bars * beatsPerBar(), true)}
                      onSeekSeconds={(seconds) => void playFromEditorRuler(info().target.kind === "phrase"
                        ? editorSecondsToBeats(seconds, 0, false)
                        : editorSecondsToBeats(seconds, info().clip.start_bars * beatsPerBar(), true))}
                    />
                    }>
                      <WarpEditor
                        audio={info().clip.audio!}
                        title={info().clip.name ?? "Audio"}
                        songBpm={bpm()}
                        beatsPerBar={beatsPerBar()}
                        onChange={changeEditingAudioSized}
                        onBeginEdit={() => history.beginTransaction()}
                        onOpenUndoStep={() => history.openStep()}
                        onCloseUndoStep={() => history.closeStep()}
                        onClose={handlePianoRollClose}
                        onEditVocal={() => setAudioEditor("vocal")}
                      />
                    </Show>
                  }>
                  <PianoRoll
                    inactive={showMixer()}
                    soundName={editingSharedSound()?.name ?? (info().trackIdx >= 0 ? session()?.tracks[info().trackIdx]?.name : undefined)}
                    onOpenSound={() => openEditingSound("sound")}
                    onOpenEffects={() => openEditingSound("effects")}
                    soundUsageCount={editingSharedSound() ? workspace.project()?.patterns.filter((phrase) => phrase.instrument_id === editingSharedSound()!.id).length : 0}
                    phraseMode={info().target.kind === "phrase"}
                    onChangePhraseLength={info().target.kind === "phrase" || info().clip.pattern_id == null ? undefined
                      // eslint-disable-next-line solid/reactivity -- mutateWorkspace runs this updater at once, inside the length handler
                      : (bars) => mutateWorkspace((current) => updatePhraseContent(current, info().clip.pattern_id!, {
                        lengthBeats: bars * Math.max(1, current.time_signature[0]),
                      }), false)}
                    onAudition={info().target.kind === "phrase"
                      ? asHandler(() => auditionCanvasPhrase(phraseIdForEditor(info().target)!))
                      : undefined}
                    onRegisterCommands={(commands) => setNoteCommands(commands ?? [])}
                    onDropInstrument={(expression) => changeEditingSound(expression, true)}
                    onDropFileOnPad={(pitch, path) => {
                      const expression = editingPreview()?.session.tracks.find((track) => track.id === editingPreview()?.trackId)?.instrument;
                      const next = expression == null ? null : kitWithFileOnPad(expression, pitch, path);
                      if (next == null) { showToast("This row has no pad to put the file on.", "warn"); return; }
                      changeEditingSound(next, true);
                    }}
                    onDropEffect={(kind) => {
                      // An effect goes onto the track, as every other drop does.
                      // A phrase opened without a track has only its sound.
                      const track = session()?.tracks[info().trackIdx];
                      if (track) { dropEffectOnTrack(track.id, kind); return; }
                      const expression = editingSharedSound()?.expression;
                      if (expression) changeEditingSound(appendSoundExpressionEffect(expression, kind), true);
                    }}
                    onDropEffectChain={(json) => {
                      const track = session()?.tracks[info().trackIdx];
                      if (track) { dropChainOnTrack(track.id, json); return; }
                      const expression = editingSharedSound()?.expression;
                      if (!expression) return;
                      try {
                        const effects: unknown = JSON.parse(json);
                        if (Array.isArray(effects)) changeEditingSound(appendSoundExpressionEffects(expression, effects as EffectSpec[]), true);
                      } catch { /* Malformed asset payload has no effect. */ }
                    }}
                    onDropPattern={(json) => {
                      const targetClipId = clipIdForEditor(info().target);
                      if (targetClipId != null) { dropPatternOnClip(targetClipId, json); return; }
                      try {
                        const pattern = JSON.parse(json) as UserPattern;
                        if (Array.isArray(pattern.notes)) handleClipChange({ ...info().clip, notes: pattern.notes }, info().clip.id);
                      } catch { /* Ignore malformed payloads. */ }
                    }}
                    clip={info().clip}
                    beatsPerBar={beatsPerBar()}
                    pixelsPerBeat={rollPixelsPerBeat()}
                    songHasFocus={songHasFocus()}
                    trackColor={resolveTrackColor(info().trackIdx)}
                    instrument={editingPreview()?.session.tracks.find((track) => track.id === editingPreview()?.trackId)?.instrument}
                    session={editingPreview()?.session}
                    trackId={editingPreview()?.trackId}
                    onBeginNoteEdit={() => history.beginTransaction()}
                    onOpenUndoStep={() => history.openStep()}
                    onCloseUndoStep={() => history.closeStep()}
                    onOpenMotion={info().trackIdx < 0 ? undefined : () => {
                      const id = session()?.tracks[info().trackIdx]?.id;
                      if (id != null) openMotion(id, info().clip.id);
                    }}
                    ghostNotes={ghostNotes()}
                    gridSubdivisions={gridSubdivisions()}
                    scaleRootPc={scaleRootPc()}
                    scaleName={scaleName()}
                    chordName={chordName()}
                    playheadBeats={
                      info().target.kind === "phrase" ? phrasePositionBeats() : transport.positionBeats(songTiming()) - info().clip.start_bars * beatsPerBar()
                    }
                    isPlaying={playback.sounding() != null && sameSounding(playback.sounding(), editorSubject())}
                    onChangeGrid={setGridSubdivisions}
                    onChangeScale={(rootPc, name) => {
                      setScaleRootPc(rootPc);
                      setScaleName(name);
                    }}
                    onChangeChord={setChordName}
                    onChange={(next) => handleClipChange(next, info().clip.id)}
                    onSetZoom={(wanted) => {
                      const zoom = Math.max(MIN_PIXELS_PER_BEAT, Math.min(MAX_PIXELS_PER_BEAT, wanted));
                      if (info().target.kind === "phrase") { phraseEntryZoom = zoom; phraseExitProgress = 1; }
                      setRollPixelsPerBeat(zoom);
                    }}
                    onZoomBy={(factor) => {
                      if (info().target.kind === "phrase" && factor < 1 && rollPixelsPerBeat() <= phraseEntryZoom) {
                        phraseExitProgress *= factor;
                        if (phraseExitProgress < .72) { handlePianoRollClose(); return; }
                      } else phraseExitProgress = 1;
                      setRollPixelsPerBeat((p) => Math.max(MIN_PIXELS_PER_BEAT, Math.min(MAX_PIXELS_PER_BEAT, p * factor)));
                    }}
                    patternInstances={info().clip.pattern_id != null ? patternInstanceCount(info().clip.pattern_id!) : 0}
                    onMakeUnique={info().target.kind === "clip" && info().clip.pattern_id != null
                      ? () => handleMakeClipUnique(clipIdForEditor(info().target)!)
                      : undefined}
                    onSeekBeat={asHandler(playFromEditorRuler)}
                    onRegisterMidi={(fn) => (rollMidiHandler = fn)}
                    onClose={handlePianoRollClose}
                    onStepClip={(dir) => {
                      const s2 = session();
                      if (!s2) return;
                      const cur = info().clip;
                      const track = s2.tracks[info().trackIdx];
                      if (!track) return;
                      const sorted = [...track.clips].sort(
                        (a, b) => a.start_bars - b.start_bars || a.id - b.id,
                      );
                      const i = sorted.findIndex((c) => c.id === cur.id);
                      if (i < 0) return;
                      const target = sorted[i + dir];
                      if (!target) return;
                      setEditorTarget(clipEditorTarget(target.id));
                      selectClips([target.id]);
                    }}
                    hasPrevClip={(() => {
                      const s2 = session();
                      if (!s2) return false;
                      const track = s2.tracks[info().trackIdx];
                      if (!track) return false;
                      const sorted = [...track.clips].sort(
                        (a, b) => a.start_bars - b.start_bars || a.id - b.id,
                      );
                      const i = sorted.findIndex((c) => c.id === info().clip.id);
                      return i > 0;
                    })()}
                    hasNextClip={(() => {
                      const s2 = session();
                      if (!s2) return false;
                      const track = s2.tracks[info().trackIdx];
                      if (!track) return false;
                      const sorted = [...track.clips].sort(
                        (a, b) => a.start_bars - b.start_bars || a.id - b.id,
                      );
                      const i = sorted.findIndex((c) => c.id === info().clip.id);
                      return i >= 0 && i + 1 < sorted.length;
                    })()}
                    drumView={editingPreview()?.session.tracks.find((track) => track.id === editingPreview()?.trackId)?.drum_view ?? false}
                    onChangeDrumView={(next) => {
                      const phraseId = info().clip.pattern_id;
                      if (phraseId == null) return;
                      mutateWorkspace((current) => {
                        const sound = getPhraseInstrument(current, phraseId);
                        return sound ? updateInstrumentDefinition(current, sound.id, { kind: next ? "drums" : "melodic" }) : current;
                      });
                    }}
                  />
                  </Show>
                  </div>
                  );
                }}
              </Show>
              <Show when={showMixer()}>
                <Mixer
                  tracks={s().tracks}
                  effectCount={(track) => trackEffectCount(s(), track)}
                  playing={playback.playState() === "playing"}
                  autoWriteActive={autoWriteActive()}
                  trackColor={resolveTrackColor}
                  masterVolume={masterVolume()}
                  masterFxCount={(s().master_effects ?? []).filter((fx) => fx.enabled !== false).length}
                  masterFxAutomationCount={(s().master_effects ?? []).reduce(
                    (m, fx) =>
                      m + Object.values(fx.param_automation ?? {}).filter((pts) => pts.length >= 2).length,
                    0,
                  )}
                  masterEffects={s().master_effects ?? []}
                  masterAutomationView={s().master_automation_view}
                  onSetMasterAutomationView={(key) =>
                    setSession((cur) =>
                      cur ? { ...cur, master_automation_view: key } : cur,
                    )
                  }
                  onSetTrackAutomationView={handleSetAutomationView}
                  onOpenTrackCurve={handleOpenTrackCurve}
                  userEffectChains={userEffectChains()}
                  onSaveMasterChainAsPreset={asHandler(async () => {
                    const fx = session()?.master_effects ?? [];
                    if (fx.length === 0) return;
                    const songId = workspace.activeSongId(), snapshot = structuredClone(fx);
                    const name = await enterText({ title: "Save master FX chain", label: "Chain name", value: "Master chain",
                      validate: (value) => value.trim() ? null : "Enter a chain name.", submitLabel: "Save" });
                    if (workspace.activeSongId() !== songId) return;
                    if (name == null || name.trim() === "") return;
                    setUserEffectChains(addUserEffectChain(name, snapshot, ""));
                  })}
                  onAppendMasterEffectChain={(chain) => {
                    setSession((cur) =>
                      cur
                        ? {
                            ...cur,
                            master_effects: [
                              ...(cur.master_effects ?? []),
                              ...structuredClone(chain),
                            ],
                          }
                        : cur,
                    );
                  }}
                  masterFxBypass={s().master_fx_bypass ?? false}
                  onSetMasterFxBypass={(bypass) => {
                    setSession((cur) =>
                      cur ? { ...cur, master_fx_bypass: bypass } : cur,
                    );
                  }}
                  masterMuted={s().master_muted ?? false}
                  onToggleMasterMute={() => {
                    setSession((cur) =>
                      cur ? { ...cur, master_muted: !cur.master_muted } : cur,
                    );
                  }}
                  masterPan={s().master_pan ?? 0}
                  onChangeMasterPan={handleChangeMasterPan}
                  masterVolumeAutomated={(s().master_automation?.volume?.length ?? 0) >= 2}
                  onAutomateMasterVolume={handleAutomateMasterVolume}
                  masterPanAutomated={(s().master_automation?.pan?.length ?? 0) >= 2}
                  onAutomateMasterPan={handleAutomateMasterPan}
                  onSaveTrackChainAsPreset={asHandler(handleSaveTrackChainAsPreset)}
                  onAppendEffectChainToTrack={(trackId, chain) => {
                    const t = session()?.tracks.find((tt) => tt.id === trackId);
                    if (!t) return;
                    handleEffectsChainChange(trackId, [
                      ...(t.effects ?? []),
                      ...structuredClone(chain),
                    ]);
                  }}
                  onToggleTrackFxBypass={(trackId) => {
                    const next = !session()?.tracks.find((t) => t.id === trackId)?.fx_bypass;
                    setSession((cur) =>
                      cur
                        ? {
                            ...cur,
                            tracks: cur.tracks.map((t) =>
                              t.id === trackId ? { ...t, fx_bypass: next } : t,
                            ),
                          }
                        : cur,
                    );
                  }}
                  onOpenMasterEffectRack={() => showPanel({ kind: "master" }, "effects")}
                  level={transport.level()}
                  trackLevel={trackMeters.level}
                  busLevel={busMeters.level}
                  anySolo={s().tracks.some((t) => t.solo)}
                  selectedTrackIds={selectedTrackIds()}
                  onSelectTrack={handleSelectTrack}
                  onChangeVolume={handleChangeVolume}
                  onChangePan={handleChangePan}
                  onToggleMute={handleToggleMute}
                  onToggleSolo={handleToggleSolo}
                  onChangeMasterVolume={handleChangeMasterVolume}
                  onAddTrack={handleAddTrack}
                  onRenameTrack={handleRenameTrack}
                  onBulkMuteAll={(muted) => {
                    history.beginTransaction();
                    setSession((cur) =>
                      cur
                        ? {
                            ...cur,
                            tracks: cur.tracks.map((t) => (t.is_group ? t : { ...t, muted })),
                          }
                        : cur,
                    );
                  }}
                  onClearAllSolos={() => {
                    history.beginTransaction();
                    setSession((cur) =>
                      cur
                        ? {
                            ...cur,
                            tracks: cur.tracks.map((t) => ({ ...t, solo: false })),
                          }
                        : cur,
                    );
                  }}
                  onResetAllVolumes={() => {
                    history.beginTransaction();
                    setSession((cur) =>
                      cur
                        ? {
                            ...cur,
                            tracks: cur.tracks.map((t) =>
                              t.is_group ? t : { ...t, volume: 1.0 },
                            ),
                          }
                        : cur,
                    );
                  }}
                  onResetAllPans={() => {
                    history.beginTransaction();
                    setSession((cur) =>
                      cur
                        ? {
                            ...cur,
                            tracks: cur.tracks.map((t) =>
                              t.is_group ? t : { ...t, pan: 0 },
                            ),
                          }
                        : cur,
                    );
                  }}
                  onResetAllTransposes={() => {
                    history.beginTransaction();
                    setSession((cur) =>
                      cur
                        ? {
                            ...cur,
                            tracks: cur.tracks.map((t) =>
                              t.is_group ? t : { ...t, transpose: 0 },
                            ),
                          }
                        : cur,
                    );
                  }}
                  allFxBypassed={
                    s().tracks.filter((t) => !t.is_group).length > 0 &&
                    s().tracks.filter((t) => !t.is_group).every((t) => !!t.fx_bypass)
                  }
                  onBulkFxBypass={(bypass) => {
                    history.beginTransaction();
                    setSession((cur) =>
                      cur
                        ? {
                            ...cur,
                            tracks: cur.tracks.map((t) =>
                              t.is_group ? t : { ...t, fx_bypass: bypass },
                            ),
                          }
                        : cur,
                    );
                  }}
                  onAutoColorByCategory={handleAutoColorTracksByCategory}
                  onClearAllColors={() => {
                    history.beginTransaction();
                    setSession((cur) =>
                      cur
                        ? {
                            ...cur,
                            tracks: cur.tracks.map((t) => ({
                              ...t,
                              color: undefined,
                              clips: t.clips.map((c) => ({ ...c, color: undefined })),
                            })),
                          }
                        : cur,
                    );
                  }}
                  onRemoveEmptyClips={handleRemoveEmptyClips}
                  onResetTrackHeights={handleResetTrackHeights}
                  allCollapsed={
                    s().tracks.filter((t) => !t.is_group).length > 0 &&
                    s().tracks.filter((t) => !t.is_group).every((t) => !!t.collapsed)
                  }
                  onBulkCollapse={(collapse) => {
                    history.beginTransaction();
                    setSession((cur) =>
                      cur
                        ? {
                            ...cur,
                            tracks: cur.tracks.map((t) =>
                              t.is_group ? t : { ...t, collapsed: collapse },
                            ),
                          }
                        : cur,
                    );
                  }}
                  allLocked={
                    s().tracks.filter((t) => !t.is_group).length > 0 &&
                    s().tracks.filter((t) => !t.is_group).every((t) => !!t.locked)
                  }
                  onBulkLock={(lock) => {
                    history.beginTransaction();
                    setSession((cur) =>
                      cur
                        ? {
                            ...cur,
                            tracks: cur.tracks.map((t) =>
                              t.is_group ? t : { ...t, locked: lock },
                            ),
                          }
                        : cur,
                    );
                  }}
                  onAutoNameTracks={handleAutoNameTracks}
                  onSortTracksAlpha={handleSortTracksAlphabetically}
                  onOpenEffectRack={(trackId) => openTrackPanel(trackId, "effects")}
                  onOpenMacros={(trackId) => {
                    setShowMixer(false);
                    setMacroPanelTrackId(trackId);
                  }}
                  onOpenLibrary={(trackId) => openTrackPanel(trackId, "sound")}
                  onChangeColor={handleChangeTrackColor}
                  onUngroup={handleUngroupGroup}
                  onMoveTrack={handleMoveTrack}
                  onMoveTrackTo={handleMoveTrackTo}
                  buses={s().buses}
                  ducks={s().ducks}
                  padsOf={padsOfSession(s())}
                  masterMix={s().master_mix}
                  onOpenBusEffects={(busId) => showPanel({ kind: "bus", busId }, "effects")}
                  onChangeBusLevel={handleChangeBusLevel}
                  onRenameBus={handleRenameBus}
                  onRemoveBus={handleRemoveBus}
                  onAddDuck={handleAddTrackDuck}
                  onChangeDuck={handleChangeDuck}
                  onRemoveDuck={handleRemoveDuck}
                  onChangeTrackSends={handleChangeTrackSends}
                  onSendToNewBus={handleSendToNewBus}
                  onClose={() => setShowMixer(false)}
                />
              </Show>
              <Show when={showPatch()}>
                <PatchCanvas
                  session={s()}
                  gainReduction={gainReduction}
                  modulation={modulationValues}
                  trackColor={resolveTrackColor}
                  trackLevel={trackMeters.level}
                  busLevel={busMeters.level}
                  onEdit={(update, options) => {
                    if (!options?.live) history.beginTransaction();
                    setSession((cur) => (cur ? update(cur) : cur));
                  }}
                  onGestureStart={() => history.openStep()}
                  onGestureEnd={() => history.closeStep()}
                  onChangeVolume={handleChangeVolume}
                  onChangePan={handleChangePan}
                  onToggleMute={handleToggleMute}
                  onToggleSolo={handleToggleSolo}
                  onChangeMasterVolume={handleChangeMasterVolume}
                  onToggleMasterMute={() => setSession((cur) => (cur ? { ...cur, master_muted: !cur.master_muted } : cur))}
                  onOpenSound={(trackId) => openTrackPanel(trackId, "sound")}
                  onRemoveBus={handleRemoveBus}
                  onOpenBusEffects={(busId) => { setShowPatch(false); showPanel({ kind: "bus", busId }, "effects"); }}
                  onAuditionSound={isTauri() ? auditionPreset : undefined}
                  onClose={() => setShowPatch(false)}
                />
              </Show>
              <Show when={usagePhraseId() != null && workspace.project()}>
                <PhraseUsagePanel project={workspace.project()!} phraseId={usagePhraseId()!}
                  onClose={() => setUsagePhraseId(null)}
                  onOpenPlacement={(songId, trackId, clipId) => { void revealPhrasePlacement(songId, trackId, clipId); }}
                  onCreateVariation={(phraseId) => { setUsagePhraseId(null); duplicateCanvasPhrase(phraseId); }}
                  onMakeSoundPrivate={(phraseId) => { mutateWorkspace((current) => createPrivateInstrumentVariation(current, phraseId).session); setUsagePhraseId(null); }} />
              </Show>
              <Show when={soundAssignmentPhraseIds().length > 0}>
                <SoundAssignmentPanel project={workspace.project()!} phraseIds={soundAssignmentPhraseIds()}
                  onAudition={(id) => { void auditionCanvasPhrase(id); }} auditioningPhraseId={auditioningPhraseId()}
                  onAssign={(phraseId, instrumentId) => mutateWorkspace((current) => assignPhraseInstrument(current, phraseId, instrumentId).session)}
                  onEditShared={(id, phraseId) => openPanelOnSound({ kind: "shared", instrumentId: id, phraseId })}
                  onMakePrivate={(id) => mutateWorkspace((current) => createPrivateInstrumentVariation(current, id).session)}
                  onClose={() => setSoundAssignmentPhraseIds([])} />
              </Show>
              <Show when={addingTrackSound()}>
                <SoundPicker title="New track" chooseLabel="Add track" {...pickerPlayback}
                  favourites={favorites()} onToggleFavourite={(name) => setFavorites((cur) => toggleFavorite(cur, name))}
                  onAddAudioTrack={handleAddAudioTrack} onImportAudio={() => void handleAddSampleTrack()}
                  onChoose={(sound) => { setAddingTrackSound(false); addTrackWithSound(sound.expression, sound.name); }}
                  onClose={() => setAddingTrackSound(false)} />
              </Show>
              <Show when={tryingSound()}>
                {(trying) => (
                  <SoundPicker title="Change sound" chooseLabel="Keep" onPlayKeys={pickerPlayback.onPlayKeys} onStopAudition={pickerPlayback.onStopAudition}
                    current={{ expression: trying().source, name: trying().name }}
                    scope={trying().shared && (trying().usageCount ?? 0) > 1 ? `Changes ${trying().usageCount} phrases` : undefined}
                    favourites={favorites()} onToggleFavourite={(name) => setFavorites((cur) => toggleFavorite(cur, name))}
                    onTry={trySound} onTogglePlay={() => void playback.togglePlay()}
                    onChoose={(sound) => { trySound(sound, false); soundTry.keep(); }}
                    onClose={() => soundTry.revert()} />
                )}
              </Show>
              <Show when={addingSharedSound()}>
                <SoundPicker title="Add a sound to the shelf" chooseLabel="Add to shelf" {...pickerPlayback}
                  favourites={favorites()} onToggleFavourite={(name) => setFavorites((cur) => toggleFavorite(cur, name))}
                  onDropAt={(sound, x, y) => dropInstrumentAt(sound.expression, x, y, sound.name)}
                  onChoose={(sound) => { setAddingSharedSound(false); addSharedInstrument(sound.expression, sound.name); }}
                  onClose={() => setAddingSharedSound(false)} />
              </Show>
              {/* Macro-knob panel (sprint 571) — one knob sweeps a set of
                  effect / synth params. */}
              <Show when={(() => {
                const id = macroPanelTrackId();
                if (id == null) return null;
                const t = s().tracks.find((t) => t.id === id);
                return t ? { track: t, idx: s().tracks.indexOf(t) } : null;
              })()}>
                {(info) => (
                  <MacroPanel
                    track={info().track}
                    trackColor={resolveTrackColor(info().idx)}
                    onChangeMacros={(macros) => handleChangeMacros(info().track.id, macros)}
                    onTurnMacro={(mi, pos) => handleTurnMacro(info().track.id, mi, pos)}
                    onAutomateMacro={(mi) => {
                      const trackId = info().track.id;
                      setMacroPanelTrackId(null);
                      setShowArrangement(true);
                      history.setView((cur) => ({ ...cur, tracks: cur.tracks.map((t) => (t.id === trackId ? { ...t, automation_view: macroCurveKey(mi) } : t)) }));
                    }}
                    armed={armedTrackId() === info().track.id}
                    learningIndex={macroLearnIndex()}
                    onLearnCc={(mi) => setMacroLearnIndex((cur) => (cur === mi ? null : mi))}
                    onUnbindCc={(mi) =>
                      handleChangeMacros(info().track.id, unbindMacroCc(macrosOf(info().track.id), mi))
                    }
                    onClose={() => {
                      setMacroLearnIndex(null);
                      setMacroPanelTrackId(null);
                    }}
                  />
                )}
              </Show>
            </div>
            <Show when={dockOpen()}>
              <RightDock tab={dockTab()} onTab={setDockTab} onClose={closeDock} layout={dockLayout()}
                track={<Show when={panelSubject()} fallback={
                  <p class="p-4 text-xs text-(--color-text-muted)">Select a track to see its sound, its effects and where it goes.</p>
                }>
                  {(subject) => (
                    <TrackPanel session={s()} subject={subject()} focus={panelFocus()} gainReduction={gainReduction} modulation={modulationValues}
                      playedBy={subject().kind === "sound" ? tracksPlayingSound(s(), (() => { const t = soundTarget(); return t?.kind === "shared" ? t.instrumentId : undefined; })()) : undefined}
                      onOpenTrack={(trackId) => openTrackPanel(trackId, "sound")}
                      color={subject().kind === "track" ? resolveTrackColor(s().tracks.findIndex((t) => t.id === (subject() as { trackId: number }).trackId)) : undefined}
                      sound={panelSound()}
                      sounds={(() => { const current = subject(); if (current.kind !== "track") return undefined; const t = s().tracks.find((x) => x.id === current.trackId); return t ? trackSounds(s(), t) : undefined; })()}
                      onPickSound={(sound) => {
                        const current = subject(), songId = workspace.activeSongId();
                        if (current.kind !== "track" || songId == null) return;
                        stopSoundListening();
                        setSoundTarget(sound.instrumentId != null
                          ? { kind: "shared", instrumentId: sound.instrumentId, songId, trackId: current.trackId }
                          : { kind: "lane", songId, trackId: current.trackId });
                      }}
                      onSoundChange={changePanelSound}
                      onMakePrivateCopy={panelMakePrivateCopy()}
                      onTrySounds={openSoundTry}
                      onChooseSound={soundTarget()?.kind === "shared" && (soundTarget() as { phraseId?: number }).phraseId != null ? () => {
                        const target = soundTarget(); clearPanelSound();
                        if (target?.kind === "shared" && target.phraseId != null) setSoundAssignmentPhraseIds([target.phraseId]);
                      } : undefined}
                      onSaveSoundPreset={(expression, name) => {
                        // A track's own sound is known by the track's name. The
                        // dialog proposes the sound's name, without the number.
                        const target = soundTarget();
                        void saveSoundPreset(expression, target?.kind === "shared" ? name : name.replace(/ \d+$/, "") || soundName(expression));
                      }}
                      onAuditionPreset={isTauri() ? auditionPresetForSoundTarget : undefined}
                      presetAuditionSource={sharedPresetSource()}
                      audition={soundTarget() ? {
                        playing: soundAudition.playing(), busy: soundAudition.busy(),
                        disabled: !isTauri() || !soundAuditionContext() || recording() || countingIn(),
                        label: isTauri() ? soundAuditionContext()?.label ?? "No sound to listen to" : "Listen in the desktop app",
                        onToggle: () => { void toggleSoundListening(); },
                      } : undefined}
                      onEdit={(update, options) => {
                        if (!options?.live) history.beginTransaction();
                        setSession((cur) => (cur ? update(cur) : cur));
                      }}
                      onGestureStart={() => history.openStep()}
                      onGestureEnd={() => history.closeStep()}
                      onAutomate={(effect, param) => {
                        const current = subject();
                        if (current.kind === "track") handleAutomateParam(current.trackId, effect, param);
                        else if (current.kind === "master") handleAutomateMasterParam(effect, param);
                      }}
                      onAutomateSound={(effect, param) => {
                        const current = subject();
                        if (current.kind === "track") handleAutomateSoundParam(current.trackId, effect, param);
                      }}
                      onShareChain={subject().kind === "track" ? (otherId) => handleLinkTracksToChain((subject() as { trackId: number }).trackId, [otherId]) : undefined}
                      savedChains={userEffectChains()}
                      onMakeChainUnique={subject().kind === "track" ? () => handleUnlinkTrackChain((subject() as { trackId: number }).trackId) : undefined}
                      onSaveChain={(effects, name) => { void saveEffectChain(effects, name); }}
                      onOpenBus={(busId) => showPanel({ kind: "bus", busId }, "effects")}
                      onBeginEdit={() => history.beginTransaction()}
                      onChangeVolume={handleChangeVolume}
                      onChangePan={handleChangePan}
                      onChangeTrackSends={handleChangeTrackSends}
                      onSendToNewBus={handleSendToNewBus}
                      onAddDuck={handleAddTrackDuck}
                      onChangeDuck={handleChangeDuck}
                      onRemoveDuck={handleRemoveDuck}
                      onChangeBusLevel={handleChangeBusLevel}
                      onChangeMasterVolume={handleChangeMasterVolume}
                      onOpenTrackCurve={handleOpenTrackCurve}
                      onAutomateMasterVolume={handleAutomateMasterVolume}
                      onUndo={() => stepHistory("undo")}
                      onRedo={() => stepHistory("redo")}
                      onClose={closeDock} />
                  )}
                </Show>}
                mix={<Show when={mixCheckMounted()}>
                  <MixCheckPanel session={s()} onSelectTrack={(trackId) => { handleSelectTrack(trackId, false, false); openTrackPanel(trackId, "sound"); }} />
                </Show>} />
            </Show>
            </div>
            <Show when={showSource()}>
              <SourceWorkspace
                source={emitted()}
                loading={sourceLoading()}
                loadError={sourceLoadError()}
                initialDraft={sourceDraftState()}
                onDraftChange={setSourceDraftState}
                onApplyAndPlay={handleSourceApplyAndPlay}
                onClose={() => setShowSource(false)}
              />
            </Show>
            </div>
            <Show when={showSource()}><SessionDetails
              session={s()}
              emitted={emitted()}
              onEmit={setEmitted}
            /></Show>
          </Show>
        )}
      </Show>
      <Show when={showExport() && session()}>
        <ExportDialog
          session={session()!}
          loopRegion={transport.loopRegion()}
          projectName={projectName()}
          onExported={(label) => status.flash(label)}
          onClose={() => setShowExport(false)}
        />
      </Show>
      <Show when={showAudioSettings()}>
        <AudioSettingsDialog
          audio={audioSettings}
          inputDevices={inputDevices()}
          inputDevice={inputDeviceName()}
          onSelectInputDevice={setInputDeviceName}
          onClose={() => setShowAudioSettings(false)}
        />
      </Show>
      <Show when={showProjectInfo() && session()}>
        <ProjectInfoOverlay
          title={session()!.title ?? ""}
          author={session()!.author ?? ""}
          notes={session()!.notes ?? ""}
          trackCount={session()!.tracks.filter((t) => !t.is_group).length}
          clipCount={session()!.tracks.flatMap((t) => t.clips).length}
          bpm={bpm()}
          onChangeTitle={(v) => setSessionInfoField("title", v)}
          onChangeAuthor={(v) => setSessionInfoField("author", v)}
          onChangeNotes={(v) => setSessionInfoField("notes", v)}
          onClose={() => setShowProjectInfo(false)}
        />
      </Show>
      <Show when={showShortcuts()}>
        <ShortcutsOverlay onClose={() => setShowShortcuts(false)} />
      </Show>
      <Show when={showPatternManager()}>
        <PatternManager
          patterns={userPatterns()}
          onClose={() => setShowPatternManager(false)}
          onRename={(oldName, newName) => {
            const result = renameUserPattern(oldName, newName);
            if ("error" in result) showToast(result.error, "warn");
            else setUserPatterns(result.patterns);
          }}
          onRemove={(name) => setUserPatterns(removeUserPattern(name))}
          onApply={asHandler(async (p) => {
            if (selectedClipIds().size === 0) {
              showToast("Select one or more clips first, then apply", "warn");
              return;
            }
            const targetIds = new Set(selectedClipIds());
            const targetSongId = workspace.activeSongId();
            const sizing = await choose({ title: `Apply ${p.name}`, message: "Choose how the saved phrase fits the selected clips.", options: [
              { value: "resize", label: "Resize clips to phrase", primary: true },
              { value: "keep", label: "Keep clip lengths", description: "Notes past each clip's end won't sound." },
            ] });
            if (sizing == null) return;
            handleApplyPatternToSelectedClips(p, sizing === "resize", targetIds, targetSongId);
            setShowPatternManager(false);
          })}
        />
      </Show>
      <Show when={showClipFinder() && session()}>
        <ClipFinder
          session={session()!}
          onClose={() => setShowClipFinder(false)}
          onPick={(clipId) => {
            selectClips([clipId]);
            setShowClipFinder(false);
            // Scroll the arrangement so the clip lands near the viewport's
            // visible left edge. Same maths as zoomToSelection but without
            // touching the zoom level.
            const s = session();
            if (!s) return;
            const bpb = s.time_signature[0];
            const c = s.tracks.flatMap((t) => t.clips).find((cc) => cc.id === clipId);
            if (!c) return;
            const targetBeat = Math.max(0, c.start_bars * bpb - 0.5 * bpb);
            queueMicrotask(() => {
              if (!arrangementScrollEl) return;
              arrangementScrollEl.scrollLeft = Math.max(0, targetBeat * pixelsPerBeat());
            });
          }}
        />
      </Show>
      {/* Sections panel (Tier 2.2) — per-section mix overrides. */}
      <Show when={showSections() && session()}>
        <SectionsPanel
          session={session()!}
          onChange={handleChangeSections}
          onSeekBar={asHandler((bar) => handleSeek(bar * beatsPerBar()))}
          onClose={() => setShowSections(false)}
        />
      </Show>
      {/* Buses & master mix panel (Tier 3.1). */}
      <Show when={showBuses() && session()}>
        <BusesPanel
          session={session()!}
          onChangeBuses={handleChangeBuses}
          onRenameBus={handleRenameBus}
          onRemoveBus={handleRemoveBus}
          onChangeMasterMix={handleChangeMasterMix}
          onEditBusFx={(busId) => showPanel({ kind: "bus", busId }, "effects")}
          onChangeTrackSends={handleChangeTrackSends}
          onChangeDucks={handleChangeDucks}
          onClose={() => setShowBuses(false)}
        />
      </Show>
      {/* Preserved-regions viewer (Phase 0) — read-only verbatim .lace. */}
      <Show when={showPreserved() && session()}>
        <PreservedPanel session={session()!} onClose={() => setShowPreserved(false)} />
      </Show>
      {/* Graph-synth node editor (Tier 4.1). */}
      <Show when={showGraphSynths() && session()}>
        <GraphSynthPanel
          session={session()!}
          onChange={handleChangeGraphSynths}
          onClose={() => setShowGraphSynths(false)}
        />
      </Show>
      {/* Master automation panel — a floating curve editor scoped to a master
          FX param. Opened from the master EffectRack's Automate button; the engine
          already runs master FX `param_automation` (sprint 315 / β.0) so the
          curve is audible the moment it has two points. The panel sits above
          the status footer; the close X clears `master_automation_view`. */}
      <Show when={masterCurvePanel()} keyed>
        {(panel) => {
          const { isPan, points, staticValue, songLen, w, fmt } = panel;
          return (
            <div class="fixed left-1/2 -translate-x-1/2 bottom-8 z-40 bg-(--color-surface) border border-(--color-border-strong) rounded shadow-2xl p-2 flex flex-col gap-1" style={{ width: `${w}px` }}>
              <div class="flex items-center gap-2 px-1">
                <span class="text-[10px] uppercase tracking-wider text-(--color-accent-bright) font-mono">
                  Master automation
                </span>
                <span class="text-[10px] text-(--color-text-dim) font-mono">
                  {isPan ? "pan" : "volume"}
                </span>
                <button
                  class="ml-auto chip-button hover:chip-button-hover text-[10px]"
                  onClick={handleCloseMasterAutomation}
                  title="close the master automation panel (curve data stays)"
                >
                  ✕
                </button>
              </div>
              <div class="relative" style={{ height: "96px", width: `${Math.max(0, w - 16)}px` }}>
                <AutomationOverlay
                  range={isPan ? { lo: -1, hi: 1, label: "pan", fmt } : { lo: 0, hi: 1.5, label: "volume", fmt }}
                  points={points}
                  staticValue={staticValue}
                  songBeats={songLen}
                  pixelsPerBeat={Math.max(8, (w - 16) / Math.max(1, songLen))}
                  height={96}
                  trackColor="var(--color-accent)"
                  onChange={isPan ? handleSetMasterPanCurve : handleSetMasterVolumeCurve}
                  onClose={handleCloseMasterAutomation}
                />
              </div>
            </div>
          );
        }}
      </Show>
      <Show when={masterEffectCurvePanel()} keyed>
        {(panel) => {
          const { def, fx, pdef, paramIdx, points, songLen, w, fmt } = panel;
          return (
            <div class="fixed left-1/2 -translate-x-1/2 bottom-8 z-40 bg-(--color-surface) border border-(--color-border-strong) rounded shadow-2xl p-2 flex flex-col gap-1" style={{ width: `${w}px` }}>
              <div class="flex items-center gap-2 px-1">
                <span class="text-[10px] uppercase tracking-wider text-(--color-accent-bright) font-mono">
                  Master automation
                </span>
                <span class="text-[10px] text-(--color-text-dim) font-mono">
                  {def?.label ?? fx.kind} · {pdef.name}
                </span>
                <button
                  class="ml-auto chip-button hover:chip-button-hover text-[10px]"
                  onClick={handleCloseMasterAutomation}
                  title="close the master automation panel (curve data stays)"
                >
                  ✕
                </button>
              </div>
              <div class="relative" style={{ height: "96px", width: `${Math.max(0, w - 16)}px` }}>
                <AutomationOverlay
                  range={{ lo: pdef.min, hi: pdef.max, label: pdef.name, fmt }}
                  points={points}
                  staticValue={fx.params[paramIdx] ?? pdef.default}
                  songBeats={songLen}
                  pixelsPerBeat={Math.max(8, (w - 16) / Math.max(1, songLen))}
                  height={96}
                  trackColor="var(--color-accent)"
                  onChange={handleSetMasterCurve}
                  onClose={handleCloseMasterAutomation}
                />
              </div>
            </div>
          );
        }}
      </Show>
      <Show when={pendingRecovery()}>
        {(draft) => (
          <RecoveryPrompt
            draft={draft()}
            busy={recoveryBusy()}
            onRecover={() => void recoverStartupDraft()}
            onDiscard={() => void discardStartupRecovery()}
          />
        )}
      </Show>
      <ContextMenuHost />
      <ChoiceDialogHost />
      <ToastHost placement={showMixer() || showPatch() ? "top" : "bottom"} />
    </main>
    </SendBusActions.Provider>
  );
}

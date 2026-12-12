import { showToast } from "./toasts";
import { formatBBT } from "./transport";
import type { PanelSubject } from "./trackPanel";
import type { Session, VideoDocument } from "./types";

/** The event each agent call arrives as. The backend sends it when
 *  `lovelace-daw mcp` asks for the song open in this window. */
export const AGENT_REQUEST_EVENT = "agent://request";

/** One call of the agent link, as the backend hands it on. */
export type AgentRequest =
  | { id: number; call: "read" }
  | { id: number; call: "state" }
  | { id: number; call: "apply"; base: string; song: Session; changes: number }
  | { id: number; call: "read_video" }
  | { id: number; call: "write_video"; base: string; source: string };

/** The page's answer. `stale` says the song changed since the read. */
export type AgentReply = { ok: unknown } | { error: string; stale?: boolean };

/** How long a call waits for the person to let go of a drag. */
export const GESTURE_WAIT_MS = 10_000;
/** How long the notice of an agent's change stays. */
const NOTICE_MS = 8000;

export interface AgentLinkDeps {
  /** The song showing in the window. */
  session: () => Session | null;
  /** The project document. Every edit makes a new one. */
  project: () => object | null;
  songId: () => number | null;
  songName: () => string;
  projectPath: () => string | null;
  unsaved: () => boolean;
  /** True from a press to its release, and while an undo step is held open. */
  gestureActive: () => boolean;
  /** Why the window cannot take a change now, or null. */
  busy: () => "recording" | "source" | null;
  /** Applies `next` as one ordinary edit: one undo step. */
  applyEdit: (next: Session) => void;
  /** The active song's picture, when it has one. */
  video: () => VideoDocument | undefined;
  /** Applies the active song's picture as one undo step. */
  applyVideoEdit: (next: VideoDocument) => void;
  /** The app's Undo. */
  undo: () => void;
  selectedTrackIds: () => ReadonlySet<number>;
  panelSubject: () => PanelSubject | null;
  playing: () => boolean;
  playheadBeats: () => number;
  loopRegion: () => [number, number] | null;
  loopOn: () => boolean;
  /** Waits `ms` milliseconds. Tests pass a fake clock. */
  sleep?: (ms: number) => Promise<void>;
}

const revisions = new WeakMap<object, number>();
let nextRevision = 1;
/** A number for one project document, the same each time it is asked. */
function revisionOf(project: object): number {
  let revision = revisions.get(project);
  if (revision == null) {
    revision = nextRevision++;
    revisions.set(project, revision);
  }
  return revision;
}

const BUSY: Record<"recording" | "source", string> = {
  recording: "The person is recording in the window. Try again after the recording stops. Nothing changed.",
  source: "The person has unsaved song text open in the window. Ask them to apply or discard it first. Nothing changed.",
};

/** Answers the agent link's calls for this window. */
export function createAgentLink(deps: AgentLinkDeps) {
  const sleep = deps.sleep ?? ((ms: number) => new Promise<void>((resolve) => setTimeout(resolve, ms)));
  // A video snapshot can outlive this page. Give each window its own token
  // namespace so a closed or restarted app cannot accept another window's base.
  const videoLinkId = Array.from(crypto.getRandomValues(new Uint8Array(16)), (byte) => byte.toString(16).padStart(2, "0")).join("");

  /** Waits for the person to let go. Resolves false when they still hold on
   *  after {@link GESTURE_WAIT_MS}. */
  async function gestureEnded(): Promise<boolean> {
    const step = 50;
    for (let waited = 0; deps.gestureActive(); waited += step) {
      if (waited >= GESTURE_WAIT_MS) return false;
      await sleep(step);
    }
    return true;
  }

  const base = () => {
    const project = deps.project();
    return project ? `${revisionOf(project)}:${deps.songId()}` : "";
  };
  const videoBase = () => `${videoLinkId}:${base()}`;
  const about = () => ({ song_name: deps.songName(), project_path: deps.projectPath(), unsaved: deps.unsaved() });
  const dragging = (): AgentReply => ({ error: "The person is dragging in the window. Try again in a moment. Nothing changed." });
  const noSong = (): AgentReply => ({ error: "The window has no song open. Ask the person to open one." });
  function writeRefusal(snapshot: string, expected: () => string, readAgain: string): AgentReply | undefined {
    const busy = deps.busy();
    if (busy) return { error: BUSY[busy] };
    if (!deps.session() || snapshot !== expected()) {
      return { error: `The song changed in the window since the agent read it. ${readAgain} and retry. Nothing changed.`, stale: true };
    }
    return undefined;
  }

  function state() {
    const session = deps.session();
    const beatsPerBar = Math.max(1, session?.time_signature[0] ?? 4);
    const tracks = session?.tracks ?? [];
    const buses = session?.buses ?? [];
    const trackAt = (id: number) => tracks.findIndex((track) => track.id === id);
    const selected = [...deps.selectedTrackIds()].flatMap((id) => {
      const i = trackAt(id);
      const track = tracks[i];
      return track ? [{ id, name: track.name, path: `/tracks/${i}` }] : [];
    });
    const subject = deps.panelSubject();
    let panel: Record<string, unknown> | null = null;
    if (subject?.kind === "track") {
      const i = trackAt(subject.trackId);
      const track = tracks[i];
      if (track) panel = { kind: "track", id: subject.trackId, name: track.name, path: `/tracks/${i}` };
    } else if (subject?.kind === "bus") {
      const i = buses.findIndex((bus) => bus.id === subject.busId);
      const bus = buses[i];
      if (bus) panel = { kind: "bus", id: subject.busId, name: bus.name, path: `/buses/${i}` };
    } else if (subject?.kind === "master") {
      panel = { kind: "master", path: "/master_effects" };
    }
    const playhead = deps.playheadBeats();
    const region = deps.loopRegion();
    return {
      ...about(),
      selected_tracks: selected,
      track_panel: panel,
      playing: deps.playing(),
      playhead_bars: playhead / beatsPerBar,
      playhead_shown: formatBBT(playhead, beatsPerBar),
      loop: region ? { start_bars: region[0] / beatsPerBar, end_bars: region[1] / beatsPerBar, on: deps.loopOn() } : null,
    };
  }

  function notify(notice: string, applied: object | null): string {
    showToast(notice, "info", NOTICE_MS, {
      label: "Undo",
      run: () => {
        if (deps.project() === applied) deps.undo();
        else showToast("The agent's change is not the last step any more. Use Undo to step back to it.", "info");
      },
    });
    return notice;
  }

  async function handle(request: AgentRequest): Promise<AgentReply> {
    switch (request.call) {
      case "state":
        return { ok: state() };
      case "read": {
        if (!await gestureEnded()) return dragging();
        const session = deps.session();
        if (!session) return noSong();
        return { ok: { ...about(), song: session, base: base() } };
      }
      case "apply": {
        if (!await gestureEnded()) return dragging();
        const refused = writeRefusal(request.base, base, "Read it again");
        if (refused) return refused;
        deps.applyEdit(request.song);
        const changes = request.changes;
        return { ok: { notice: notify(`Agent: ${changes} change${changes === 1 ? "" : "s"}`, deps.project()) } };
      }
      case "read_video": {
        if (!await gestureEnded()) return dragging();
        if (!deps.session()) return noSong();
        const video = deps.video();
        return { ok: { ...about(), source: video?.source ?? null, path: video?.path ?? null, song_base: base(), base: videoBase() } };
      }
      case "write_video": {
        if (!await gestureEnded()) return dragging();
        const refused = writeRefusal(request.base, videoBase, "Run read_open_video again");
        if (refused) return refused;
        const previous = deps.video();
        if (previous?.source === request.source) return { ok: { changed: false, base: videoBase() } };
        deps.applyVideoEdit({ ...previous, source: request.source });
        return { ok: { changed: true, base: videoBase(), notice: notify("Agent: Updated video source", deps.project()) } };
      }
    }
    return { error: "The window does not take this call." };
  }

  return { handle, state };
}

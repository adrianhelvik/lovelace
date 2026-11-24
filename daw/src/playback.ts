import { createEffect, createMemo, createSignal, on, untrack } from "solid-js";
import { samePlacement, type PlacementSource } from "./canvasPlacements";
import { phraseEditorClip } from "./editorTarget";
import { mixViewOf } from "./mixView";
import type { OccurrencePreview } from "./occurrencePreview";
import type { PhrasePlayback, PhrasePlaybackRequest, PhraseSound } from "./phrasePlayback";
import { phrasePreviewSession } from "./phrasePreview";
import { nothingToPlayMessage } from "./playableContent";
import { emptySongMessage, resolvePlaybackTarget, sameTarget, targetGoneMessage, type PlaybackTarget } from "./playbackTarget";
import { sameLoop, type EngineLoop, type TransportApi } from "./transport";
import type { PlayState, ProjectDocument, Session } from "./types";

// How this module plays:
//
// - Only this module starts or stops the transport and the phrase player.
//   `playbackOwnership.test.ts` scans the source tree for any other call.
// - A page starts by stopping the engine, and that Stop is the first command
//   the engine receives from it. After a reload the engine may still play, or
//   start, what the page before asked for, and nothing here asked for it.
//   Every command after the Stop runs after it, so nothing the page asks for
//   is erased by it.
// - The owner keeps two things: the wish, which is what the last press asked
//   for, and the commands the engine is working on. A command is done when the
//   engine has run it, not when it is queued: the engine numbers every
//   command it receives, and its state events say which number they reflect.
//   When a command is done, `pump` compares the engine with the wish and sends
//   the next command. Nothing else is sent while a command is in flight, so a
//   reply from an older wish cannot undo a newer one. `pump` also runs when
//   the engine's state changes outside a command of the owner.
// - The loop is part of the wish, like the mix. The engine turns a loop's
//   beats into samples with the tempo map it receives (tempo, tempo changes
//   and meter), so the owner sends the loop the UI shows with the session's
//   timing whenever the engine was told another one, or nothing yet, as when a
//   page starts. While the engine plays a render with another timing, the loop
//   waits for the re-render, which carries it.
// - A Stop moves the playhead to the start. Any Stop the owner sends while the
//   song is wished from a beat sends that seek again.
// - When the engine does not answer a command in time, the transport says so.
//   The wish stays, and the owner sends nothing more until the engine's next
//   state event or the next press.
// - A press always reaches the engine at once. A press that asks for silence
//   sends its own Stop or Pause, whatever is in flight and whatever the
//   frontend believes. The engine then drops a start that this Stop or Pause
//   overtook. A press that continues the playing song sends a Resume, so a
//   song that ended a moment before the press plays again. The Resume waits
//   only for a start in flight, which it must not overtake.
// - A song that ends by itself ends its wish, whatever is in flight. A press
//   whose Resume has not reached the engine yet came after the end, and wins.
// - The two players never sound together. The phrase player starts only when
//   the engine says the song is stopped. Until the engine's first state event,
//   the transport's state is only a default, and a page before a reload may
//   have left a start in the engine, so the phrase player also waits until the
//   engine ran a Stop of this page. If the events of the page's first moments
//   were missed, or the engine refused that Stop, one more Stop is sent, once
//   for each wish. The song's Play is sent only after
//   the phrase player was stopped.
// - The mix is part of the wish. While the song is loaded, the owner sends the
//   mix of the newest session whenever the engine has another one.
// - A take waits for its count-in from Record. During the count-in, a press of
//   Play or Stop cancels the take and does nothing else. When the count-in
//   ends, the take's song becomes the wish, and the take starts only when that
//   song plays. A press while the song is on its way replaces the wish like
//   any press: the take is cancelled, and the press does what it asks. A Stop
//   while the take records ends the take and keeps it.

/** A timing that makes `loopFor` read only the loop region the UI shows. */
const LOOP_REGION_ONLY = { bpm: 0, time_signature: [4, 4] as [number, number] };

/** What sounds now: the song, a phrase, or one clip heard by itself. */
export type Sounding = PlaybackTarget | Extract<PhraseSound, { kind: "region" }>;

export function sameSounding(a: Sounding | null, b: Sounding | null): boolean {
  if (a === b) return true;
  if (!a || !b || a.kind !== b.kind) return false;
  return a.kind === "region" ? samePlacement(a.source, (b as typeof a).source) : a.id === (b as PlaybackTarget).id;
}

/** What the play-target chip shows: what Space acts on. */
export interface PlaybackChip { kind: "song" | "phrase" | "clip"; name: string }

export interface PlaybackDependencies {
  project: () => ProjectDocument | null;
  activeSongId: () => number | null;
  /** The active song as one session. */
  session: () => Session | null;
  transport: Pick<TransportApi, "state" | "reports" | "known" | "unanswered" | "ended" | "loopEnabled" | "loopFor" | "engineLoop" | "sendLoop" | "play" | "resume" | "pause" | "stop" | "seek" | "loopRegion" | "retime" | "needsRetime" | "toggleMetronome" | "setMix" | "liveSwap">;
  phrasePlayback: PhrasePlayback;
  /** Makes a song the active one without showing it. Resolves false when the
   *  app cannot leave the current song now. */
  enterSong: (songId: number) => Promise<boolean>;
  /** True while the app changes the active song. Nothing starts then. */
  changingSong: () => boolean;
  /** Stops the sound editor's and the browser's previews. They are not the
   *  target, so a start or a stop ends them first. */
  stopPreviews: () => void;
  /** True while one of those previews sounds. */
  previewing: () => boolean;
  /** True while a take records or counts in. The target stays the song then. */
  recording: () => boolean;
  /** True while a take records, after its count-in. */
  capturing: () => boolean;
  /** Ends the take that records and keeps it, as Record does. */
  endTake: () => void;
  tell: (sentence: string) => void;
}

/** A take that waits for its song. `start` asks for the song when the
 *  count-in ends, and resolves true once the song plays. It resolves false
 *  when the take was cancelled, and then the cancel callback has run.
 *  `discard` forgets the take when the app ends it itself. */
export interface WaitingTake {
  start: (session: Session) => Promise<boolean>;
  discard: () => void;
}

interface TakeEntry {
  cancelled: (byPress: boolean) => void;
  resolve: (started: boolean) => void;
  started: boolean;
}

type Wish =
  | { kind: "stopped" }
  | { kind: "paused" }
  /** `restart` is true when the press came after a stop, a pause or another
   *  sound. The song then starts afresh even when the engine still plays an
   *  earlier wish. `from` is the beat the press asked to play from, and
   *  `seekTo` is that beat until the seek is sent. */
  | { kind: "song"; songId: number; from: number | null; seekTo: number | null; take: TakeEntry | null; restart: boolean; nudge?: boolean }
  | { kind: "phrase"; sound: PhraseSound; build: () => PhrasePlaybackRequest | null };

type Command = "play" | "resume" | "stop" | "pause" | "seek" | "mix" | "loop" | "retime" | "swap" | "metronome";

const STOPPED: Wish = { kind: "stopped" };

/** The one owner of what the app plays. The play target is the only input to
 *  Play. `chooseTarget` is the only writer of the target. */
export function createPlayback(deps: PlaybackDependencies) {
  const { transport, phrasePlayback } = deps;
  const [chosen, setChosen] = createSignal<PlaybackTarget | null>(null);
  const target = createMemo(() => resolvePlaybackTarget(deps.project(), deps.activeSongId(), chosen()), null, { equals: sameTarget });
  /** Where the next Play of a phrase starts, in beats. A click on the ruler of
   *  its editor or a pause sets it. */
  const [phraseCursor, setPhraseCursor] = createSignal<{ phraseId: number; beat: number } | null>(null);
  const [pausedPhraseId, setPausedPhraseId] = createSignal<number | null>(null);
  const [wish, setWishSignal] = createSignal<Wish>(STOPPED);
  /** The transport commands the engine works on. Normally one. A Stop or a
   *  Pause that a press asked for is sent at once, next to it. */
  const inFlight: Command[] = [];
  /** The session whose mix the engine has. */
  let mixSent: Session | null = null;
  /** The wish whose Stop or Pause the engine refused. It is not sent again
   *  until the wish changes, so a broken engine is not asked forever. */
  let refusedFor: Wish | null = null;
  /** The song wish that the last Play was sent for. */
  let playedFor: Wish | null = null;
  /** The phrase wish whose sound the phrase player was asked to play. */
  let phraseStarted: Wish | null = null;
  /** The song wish that waits for its song to open. */
  let opening: Wish | null = null;
  let retimeWanted = false;
  let swapWanted = false;
  let metronomeToggles = 0;
  /** Calls waiting until the engine matches the wish. */
  let settledWaiters: Array<() => void> = [];
  /** A take that waits for its count-in to end. */
  let countingTake: { cancelled: (byPress: boolean) => void } | null = null;
  /** The name of the chosen target while it exists, for the sentence shown
   *  when it leaves the project. */
  let chosenName = "";
  /** True after the engine did not answer a command, until it speaks again or
   *  a press comes. */
  let waitingForEngine = false;
  /** The wish for which the owner sent a Stop only to hear the engine's
   *  state. It asks once per wish, so an engine that refuses is not asked
   *  forever, and a new press asks again. */
  let askedForStateFor: Wish | null = null;
  /** True once the engine ran a Stop of this page. Until then a start that
   *  a page before a reload left in the engine may still play, so the phrase
   *  player waits. */
  let fenced = false;
  /** `asks` when the owner last sent a Stop because none of this page ran.
   *  An engine that refused it is asked again with the next ask, once. */
  let fenceAskedAt = 0;
  /** Counts the calls that ask for a wish, the same one included: a press, a
   *  choice of target, a take. */
  let asks = 0;
  /** The loop the engine refused, and `asks` then. It is not sent again until
   *  the loop the UI shows changes or something asks for a wish. */
  let loopRefused: { loop: EngineLoop; asks: number } | null = null;

  const targetName = (candidate: PlaybackTarget) => {
    const project = deps.project();
    return candidate.kind === "phrase"
      ? project?.patterns.find((phrase) => phrase.id === candidate.id)?.name ?? "This phrase"
      : project?.songs.find((song) => song.id === candidate.id)?.name ?? "This song";
  };

  /** What sounds now, or is on its way to sound, by the last press. */
  const sounding = (): Sounding | null => {
    const current = wish();
    if (current.kind === "song") return { kind: "song", id: current.songId };
    if (current.kind === "phrase") return current.sound;
    return null;
  };
  const isPlaying = () => sounding() != null || deps.previewing();
  /** The clip of a card that sounds by itself, for its play button. */
  const playingRegion = () => {
    const sound = sounding();
    return sound?.kind === "region" ? sound.source : null;
  };
  /** The phrase that the phrase player plays by itself, not as a clip. */
  const playingPhraseId = () => {
    const sound = phrasePlayback.active();
    return sound?.kind === "phrase" ? sound.id : null;
  };
  /** The state the transport bar shows. */
  const playState = (): PlayState => {
    if (isPlaying()) return "playing";
    const current = target();
    if (current?.kind === "phrase") return pausedPhraseId() === current.id ? "paused" : "stopped";
    return wish().kind === "paused" ? "paused" : "stopped";
  };
  /** The chip shows what Space acts on: a clip that sounds by itself and is
   *  not the target, else the target. */
  const chip = (): PlaybackChip | null => {
    const sound = sounding();
    const current = target();
    if (sound?.kind === "region" && !(current?.kind === "phrase" && current.id === sound.phraseId)) {
      return { kind: "clip", name: sound.name };
    }
    return current ? { kind: current.kind, name: targetName(current) } : null;
  };

  const cursorFor = (candidate: PlaybackTarget) => {
    const cursor = phraseCursor();
    return candidate.kind === "phrase" && cursor?.phraseId === candidate.id ? cursor.beat : undefined;
  };

  /** Replaces the wish. A take whose song was not playing yet is cancelled. A
   *  take that records ends and is kept when its song is no longer wished. */
  function setWish(next: Wish, byPress = false) {
    const previous = untrack(wish);
    asks++;
    if (byPress) waitingForEngine = false;
    if (previous === next) return;
    if (previous.kind === "song" && previous.take && !previous.take.started) {
      previous.take.resolve(false);
      previous.take.cancelled(byPress);
    }
    if (previous.kind === "song" && next.kind !== "song" && untrack(deps.capturing)) deps.endTake();
    if (next.kind !== "phrase") setPausedPhraseId(null);
    refusedFor = null;

    setWishSignal(next);
    // Leaving the song silences it at once, whatever is in flight.
    if (previous.kind === "song" && next.kind !== "song") silenceAtOnce(next);
    if (next.kind === "song" && next.nudge) nudgeAtOnce(next);
    pump();
  }

  // ----- Talking to the engine ----------------------------------------------

  function send(command: Command, run: () => Promise<unknown>, after?: (result: unknown) => void) {
    inFlight.push(command);
    const done = () => { inFlight.splice(inFlight.indexOf(command), 1); };
    void run().then(
      (result) => {
        done();
        // The engine did not answer, so the result says nothing about it.
        if (untrack(transport.unanswered)) waitingForEngine = true;
        else after?.(result);
        pump();
      },
      () => { done(); pump(); },
    );
  }

  /** A press that asks the song to fall silent reaches the engine at once,
   *  whatever is in flight and whatever the frontend believes. The command in
   *  flight replies later, and `pump` then stops again if it started
   *  something. */
  /** A press that continues the playing song reaches the engine at once as a
   *  Resume. A start in flight must not be overtaken, so then the Resume waits
   *  for it, and `pump` sends it next. */
  function nudgeAtOnce(current: Extract<Wish, { kind: "song" }>) {
    if (["play", "retime", "metronome", "resume"].some((command) => inFlight.includes(command as Command))) return;
    current.nudge = false;
    send("resume", () => transport.resume());
  }

  function silenceAtOnce(current: Wish) {
    // A Stop already in flight is not enough: a start queued after it would
    // play again. Each press sends its own.
    if (current.kind === "paused") send("pause", () => transport.pause(), () => refusedIf(current, "paused"));
    else sendStop(() => refusedIf(current, "stopped"));
  }

  function sendStop(after?: (ran: boolean) => void) {
    const current = untrack(wish);
    if (current.kind === "song") current.seekTo = current.from;
    send("stop", () => transport.stop(), (ran) => {
      if (ran === true) fenced = true;
      after?.(ran === true);
    });
  }

  function stopPhrasePlayer() {
    phraseStarted = null;
    if (untrack(phrasePlayback.active)) phrasePlayback.stop();
  }

  function startPhrasePlayer(current: Extract<Wish, { kind: "phrase" }>) {
    const request = current.build();
    if (!request) { setWish(STOPPED); return; }
    const started = phrasePlayback.play(request);
    phraseStarted = current;
    const failed = () => { if (phraseStarted === current && untrack(wish) === current) setWish(STOPPED); };
    void started.then((ok) => { if (!ok) failed(); }, failed);
  }

  /** Sends the next command that brings the engine closer to the wish, or
   *  does nothing while a command is in flight. */
  function pump() {
    if (inFlight.length > 0) return;
    // Whoever waits for the engine to match the wish goes on: the owner can
    // do no more until the engine answers.
    if (waitingForEngine) return settled();
    const current = untrack(wish);
    const state = untrack(transport.state);
    const session = untrack(deps.session);
    if (current.kind !== "phrase" && phraseStarted) stopPhrasePlayer();
    // While a song opens, nothing sounds.
    const silence = current.kind === "stopped" || current.kind === "phrase" || opening != null;
    if (refusedFor !== current) {
      if (silence && state !== "stopped") { sendStop(() => refusedIf(current, "stopped")); return; }
      if (current.kind === "paused" && state === "playing") { send("pause", () => transport.pause(), () => refusedIf(current, "paused")); return; }
    }
    // The engine refused the page's first Stop. A start that a page before a
    // reload left in the engine may still play, so the next ask sends one.
    if (!fenced && fenceAskedAt !== asks) {
      fenceAskedAt = asks;
      sendStop();
      return;
    }
    if (current.kind === "phrase" && !(fenced && untrack(transport.known)) && askedForStateFor !== current) {
      askedForStateFor = current;
      // A Stop sent before the page listened may run and still bring no
      // event. Then the page listens now, and the next one brings it.
      sendStop((ran) => { if (ran && !untrack(transport.known)) askedForStateFor = null; });
      return;
    }
    // The loop goes before a start, so the song never plays a moment without it.
    if (session && !untrack(() => transport.needsRetime(session))) {
      const loop = untrack(() => transport.loopFor(session));
      const refused = loopRefused != null && loopRefused.asks === asks && sameLoop(loop, loopRefused.loop);
      if (!sameLoop(loop, untrack(transport.engineLoop)) && !refused) {
        send("loop", () => transport.sendLoop(loop), (sent) => { loopRefused = sent ? null : { loop, asks }; });
        return;
      }
    }
    if (current.kind === "phrase") {
      // The phrase player waits for the song to stop, even when the engine
      // refused the Stop. Two players never sound together.
      const engineSaidStopped = state === "stopped" && fenced && untrack(transport.known);
      if (engineSaidStopped && phraseStarted !== current && !deps.changingSong()) startPhrasePlayer(current);
      return settled();
    }
    if (current.kind === "song" && opening == null) {
      if (current.songId !== deps.activeSongId()) {
        opening = current;
        const opened = (done: boolean) => {
          if (opening === current) opening = null;
          if (!done && untrack(wish) === current) setWish(STOPPED);
          else pump();
        };
        void deps.enterSong(current.songId).then(opened, () => opened(false));
        return;
      }
      if (deps.changingSong() || !session) return settled();
      if (current.seekTo != null) {
        const beat = current.seekTo;
        current.seekTo = null;
        send("seek", () => transport.seek(Math.max(0, beat), session));
        return;
      }
      if (current.restart && playedFor !== current && state !== "stopped") {
        sendStop();
        return;
      }
      if (state !== "playing") {
        // The Play reaches the engine itself, so it needs no Resume.
        current.nudge = false;
        playedFor = current;
        send("play", () => transport.play(session), (ok) => {
          mixSent = session;
          if (!ok && untrack(wish) === current) setWish(STOPPED);
        });
        return;
      }
      // A press reaches the engine even while the song is believed to play.
      // The song may have ended a moment ago, and the Resume starts it again.
      if (current.nudge) {
        current.nudge = false;
        send("resume", () => transport.resume());
        return;
      }
      if (current.take && !current.take.started) {
        current.take.started = true;
        current.take.resolve(true);
      }
      if (retimeWanted) {
        retimeWanted = false;
        if (transport.needsRetime(session)) {
          send("retime", () => transport.retime(session), (target) => {
            mixSent = session;
            if (untrack(wish) !== current) return;
            // The song stops rather than play at the old tempo.
            if (target == null) setWish(STOPPED);
            // The re-render keeps the sample position, so the bar and beat
            // need a seek, which `pump` sends next.
            else current.seekTo = target as number;
          });
          return;
        }
      }
      if (swapWanted) {
        swapWanted = false;
        const loop = untrack(transport.loopRegion);
        send("swap", () => transport.liveSwap(session, loop ? loop[1] : 0), () => { mixSent = session; });
        return;
      }
    }
    if (metronomeToggles % 2 === 1) {
      metronomeToggles = 0;
      const latest = session;
      if (latest) {
        send("metronome", () => transport.toggleMetronome(latest), () => { if (untrack(transport.state) === "playing") mixSent = latest; });
        return;
      }
    }
    metronomeToggles = 0;
    if (session && state !== "stopped" && (current.kind === "song" || current.kind === "paused")
      && (!mixSent || JSON.stringify(mixViewOf(mixSent)) !== JSON.stringify(mixViewOf(session)))) {
      send("mix", () => transport.setMix(session), () => { mixSent = session; });
      return;
    }
    settled();
  }

  /** After a Stop or a Pause for `wished`: the engine refused when the
   *  transport is not in `expected`. */
  function refusedIf(wished: Wish, expected: PlayState) {
    if (untrack(transport.state) !== expected) refusedFor = wished;
  }

  /** The engine matches the wish. Everything waiting for that goes on. */
  function settled() {
    if (inFlight.length > 0) return;
    const waiters = settledWaiters;
    settledWaiters = [];
    for (const resolve of waiters) resolve();
  }

  /** Resolves when the engine matches the wish. */
  function whenSettled() {
    return new Promise<void>((resolve) => {
      settledWaiters.push(resolve);
      pump();
    });
  }

  // An edit changes the session, and with it maybe the mix or the tempo the
  // loop needs. The loop the UI shows changes without an edit too.
  createEffect(on(deps.session, () => pump(), { defer: true }));
  createEffect(on(() => transport.loopFor(LOOP_REGION_ONLY), () => pump(), { defer: true }));
  // The song that reached its end by itself is no longer wished, whatever is
  // in flight. A take that recorded with it ends and is kept. A press whose
  // Resume has not reached the engine yet came after the end, and it wins.
  createEffect(on(transport.ended, () => {
    const current = untrack(wish);
    if (current.kind === "song" && !current.nudge) setWish(STOPPED);
  }, { defer: true }));
  // The engine's state changed outside a command of the owner: with the Stop
  // a page sends when it starts, or with the event that follows a command the
  // engine did not answer in time.
  createEffect(on(transport.reports, () => {
    waitingForEngine = false;
    pump();
  }, { defer: true }));
  // The phrase player that stopped by itself (its end, or a failed
  // preparation) is no longer wished.
  createEffect(on(phrasePlayback.active, (active) => {
    if (active || !phraseStarted || phraseStarted !== untrack(wish)) return;
    phraseStarted = null;
    setWish(STOPPED);
  }, { defer: true }));

  // ----- Presses --------------------------------------------------------------

  /** Cancels a take that waits for its count-in. Returns true when there was one. */
  function cancelCountingTake(byPress: boolean) {
    const take = countingTake;
    if (!take) return false;
    countingTake = null;
    take.cancelled(byPress);
    return true;
  }

  /** Stops every preview and the phrase or clip that plays. The song plays on,
   *  and a take is not touched. */
  function stopAuditions() {
    deps.stopPreviews();
    if (untrack(wish).kind === "phrase") setWish(STOPPED);
  }

  /** Stops everything that sounds. A take that records ends and is kept. A
   *  take that waits for its song is cancelled. Resolves when the engine is
   *  stopped. */
  function stopAll(byPress = false) {
    cancelCountingTake(false);
    deps.stopPreviews();
    // A new press of Stop asks again, even when the engine refused the last one.
    refusedFor = null;
    const wasSong = untrack(wish).kind === "song";
    setWish(STOPPED, byPress);
    // A Stop press reaches the engine whatever the frontend believes.
    if (byPress && !wasSong) silenceAtOnce(STOPPED);
    const settled = whenSettled();
    if (!byPress || !wasSong) return settled;
    // The engine's Stop goes back to the song's start. With bars selected,
    // a Stop press goes back to the first selected bar instead.
    return settled.then(async () => {
      const region = untrack(transport.loopRegion);
      const session = untrack(deps.session);
      if (region && session && untrack(wish) === STOPPED) await transport.seek(region[0], session);
    });
  }

  /** A press of Stop. While a take waits for its count-in, it cancels the
   *  take and does nothing else. */
  async function stop() {
    if (cancelCountingTake(true)) return;
    await stopAll(true);
  }

  /** The stop that song navigation sends before it changes the active song.
   *  It keeps the wish that asked for the change, and only that one. */
  function stopForSongChange() {
    if (opening == null || opening !== untrack(wish)) {
      cancelCountingTake(false);
      deps.stopPreviews();
      setWish(STOPPED);
    }
    return whenSettled();
  }

  /** Makes `next` the play target, and stops what plays when it changes. While
   *  a take records or waits for its song, the target stays the song and the
   *  result is false. A caller that plays after choosing plays only on true. */
  function chooseTarget(next: PlaybackTarget | null): boolean {
    if (next && (deps.recording() || countingTake)) return false;
    const current = target();
    if (next && current && sameTarget(next, current)) {
      setChosen(next);
      return true;
    }
    void stopAll();
    chosenName = "";
    setChosen(next);
    return true;
  }

  /** A new song wish restarts unless it continues the same song, playing or
   *  paused. */
  const restarts = (songId: number) => {
    const current = untrack(wish);
    return !(current.kind === "paused" || (current.kind === "song" && current.songId === songId));
  };

  /** Cancels a take whose song is still on its way. The press that does this
   *  replaces the wish anyway. */
  function cancelTakeWaitingForSong() {
    if (takeWaitsForSong()) setWish(STOPPED, true);
  }

  const takeWaitsForSong = () => {
    const current = untrack(wish);
    return current.kind === "song" && current.take != null && !current.take.started;
  };

  // When the chosen phrase or song leaves the project (an undo, a delete), the
  // target falls back to the active song. Playback stops and a sentence says so.
  createEffect(() => {
    const wanted = chosen();
    const resolved = target();
    if (!wanted) return;
    if (resolved && sameTarget(wanted, resolved)) {
      chosenName = untrack(() => targetName(wanted));
      return;
    }
    untrack(() => {
      const goneName = chosenName;
      chooseTarget(null);
      const fallback = target();
      if (fallback && goneName) deps.tell(targetGoneMessage(goneName, targetName(fallback)));
    });
  });

  /** Says why `candidate` has nothing to play, on an explicit press, and
   *  returns true then. */
  function nothingToPlay(candidate: PlaybackTarget, current: Session, explicit: boolean) {
    if (candidate.kind === "phrase") {
      const clip = phraseEditorClip(current, candidate.id);
      if (!clip) return true;
      const message = nothingToPlayMessage(clip.name ?? targetName(candidate), clip, clip.length_bars * current.time_signature[0]);
      if (message && explicit) deps.tell(message);
      return message != null;
    }
    const empty = emptySongMessage(current, targetName(candidate));
    if (empty && explicit) deps.tell(empty);
    return empty != null;
  }

  /** The request that plays phrase `phraseId` from `fromBeat`, built from the
   *  session as it is when the phrase player starts. */
  function phraseRequest(phraseId: number, fromBeat: number | undefined) {
    return (): PhrasePlaybackRequest | null => {
      const current = deps.session();
      const clip = current ? phraseEditorClip(current, phraseId) : undefined;
      if (!current || !clip) return null;
      const lengthBeats = clip.length_bars * current.time_signature[0];
      // An edit can make the phrase shorter than the spot it played from.
      const startBeat = fromBeat != null && fromBeat > 0 && fromBeat < lengthBeats ? fromBeat : 0;
      const preview = phrasePreviewSession(current, clip, -1);
      return { sound: { kind: "phrase", id: phraseId }, session: preview.session, trackId: preview.trackId, lengthBeats, startBeat };
    };
  }

  /** Asks for `candidate` from `fromBeat`, or from where it stands. An
   *  explicit press says why nothing plays. A restart after an edit is quiet. */
  function start(candidate: PlaybackTarget, fromBeat: number | undefined, explicit: boolean): boolean {
    if (deps.changingSong()) return false;
    deps.stopPreviews();
    const current = deps.session();
    if (!current) return false;
    if (candidate.kind === "phrase") {
      if (nothingToPlay(candidate, current, explicit)) return false;
      setWish({ kind: "phrase", sound: { kind: "phrase", id: candidate.id }, build: phraseRequest(candidate.id, fromBeat) }, explicit);
      return true;
    }
    if (candidate.id === deps.activeSongId() && nothingToPlay(candidate, current, explicit)) return false;
    const restart = restarts(candidate.id);
    setWish({ kind: "song", songId: candidate.id, from: fromBeat ?? null, seekTo: fromBeat ?? null, take: null, restart, nudge: !restart && fromBeat == null }, explicit);
    return true;
  }

  /** Plays `candidate` for a press of Play, a key or a ruler click. While a
   *  take waits for its count-in, the press cancels the take instead. */
  function play(candidate: PlaybackTarget, fromBeat?: number): Promise<boolean> {
    // A promise executor, so a throw rejects the promise as it did when this was `async`.
    return new Promise((resolve) => {
      resolve(cancelCountingTake(true) ? false : start(candidate, fromBeat, true));
    });
  }

  async function togglePlay() {
    if (cancelCountingTake(true)) return false;
    if (isPlaying()) {
      await stopAll(true);
      return false;
    }
    const current = target();
    return current ? play(current, cursorFor(current)) : false;
  }

  /** A card's own play button: it chooses its phrase or song, then plays or
   *  stops it. While a take records, it does nothing. */
  async function playOrStop(candidate: PlaybackTarget) {
    if (cancelCountingTake(true)) return false;
    cancelTakeWaitingForSong();
    const playingIt = sameSounding(sounding(), candidate);
    if (!chooseTarget(candidate)) return false;
    if (playingIt) {
      await stopAll(true);
      return false;
    }
    return play(candidate, cursorFor(candidate));
  }

  /** Plays the clip `source` of a card by itself, with the sound and effects
   *  of its lane. A target cannot hold a lane, so the clip builds its own
   *  preview. A clip of a phrase chooses that phrase first, so the chip, Space
   *  and Stop agree with what sounds. A second press on the same clip stops
   *  it. `build` runs again when the phrase player starts, so the preview
   *  matches the project as it is then. */
  async function playRegion(source: PlacementSource, build: () => OccurrencePreview | null): Promise<boolean> {
    if (cancelCountingTake(true)) return false;
    if (deps.recording() || deps.changingSong()) return false;
    cancelTakeWaitingForSong();
    const first = build();
    if (!first) return false;
    const region: Sounding = { kind: "region", source, phraseId: first.phraseId, name: first.name };
    if (sameSounding(sounding(), region)) {
      await stopAll(true);
      return false;
    }
    // A silent clip explains itself before anything stops.
    const content = first.session.tracks.find(({ id }) => id === first.trackId)?.clips[0];
    const silent = content ? nothingToPlayMessage(first.name, content, first.lengthBeats) : null;
    if (!content || silent) {
      if (silent) deps.tell(silent);
      return false;
    }
    if (first.phraseId != null && !chooseTarget({ kind: "phrase", id: first.phraseId })) return false;
    deps.stopPreviews();
    setWish({ kind: "phrase", sound: region, build: () => {
      const preview = build();
      return preview ? { sound: region, session: preview.session, trackId: preview.trackId, lengthBeats: preview.lengthBeats } : null;
    } }, true);
    return true;
  }

  /** The start of a take, called when Record is pressed. `cancelled` runs when
   *  a press of Play or Stop, or a stop of everything, cancels the take before
   *  its song plays. The take may record into a song with no clip yet, which
   *  Play refuses. */
  function prepareTake(cancelled: (byPress: boolean) => void): WaitingTake {
    cancelCountingTake(false);
    const counting = { cancelled };
    countingTake = counting;
    return {
      start(_session) {
        if (countingTake !== counting) return Promise.resolve(false);
        countingTake = null;
        const songId = deps.activeSongId();
        if (songId == null) return Promise.resolve(false);
        return new Promise<boolean>((resolve) => {
          const entry: TakeEntry = { cancelled, resolve, started: false };
          const restart = restarts(songId);
          setWish({ kind: "song", songId, from: null, seekTo: null, take: entry, restart, nudge: !restart });
        });
      },
      discard() {
        if (countingTake === counting) countingTake = null;
      },
    };
  }

  /** Renders the playing song again after a tempo, time-signature or swing
   *  change, and keeps its bar and beat. A song that is not playing is left
   *  alone, because the next Play renders it. */
  function retimeSong(_session?: Session) {
    retimeWanted = true;
    pump();
  }

  /** Sends what the engine still lacks. A song change holds every command
   *  back, and this goes on when it ends. */
  function resumeAfterSongChange() {
    pump();
  }

  /** Brings an edit into the playing song without stopping it. */
  function swapSong() {
    swapWanted = true;
    pump();
  }

  /** Turns the metronome on or off. A playing song is rendered again with it. */
  function toggleMetronome(_session?: Session) {
    metronomeToggles++;
    pump();
  }

  const playFromStart = () => {
    const current = target();
    return current ? play(current, 0) : Promise.resolve(false);
  };

  /** A song plays from the start of its loop. A phrase has no loop and plays
   *  from its start. */
  const playFromLoopStart = () => {
    const current = target();
    if (!current) return Promise.resolve(false);
    return play(current, current.kind === "song" ? transport.loopRegion()?.[0] ?? 0 : 0);
  };

  /** P and the pause button. A paused phrase keeps its spot, as the song does. */
  async function pauseOrResume() {
    if (cancelCountingTake(true)) return;
    const current = target();
    if (!current) return;
    if (current.kind === "song") {
      if (wish().kind === "song") {
        setWish({ kind: "paused" }, true);
      } else await play(current);
      return;
    }
    const wished = wish();
    if (wished.kind === "phrase" && wished.sound.kind === "phrase" && wished.sound.id === current.id) {
      // A phrase still on its way pauses at its start point.
      const beat = playingPhraseId() === current.id ? phrasePlayback.positionBeats() : cursorFor(current) ?? 0;
      setWish(STOPPED, true);
      setPhraseCursor({ phraseId: current.id, beat });
      setPausedPhraseId(current.id);
      return;
    }
    await play(current, cursorFor(current));
  }

  /** A click on the ruler of the editor that shows `subject`. A ruler measures
   *  what its editor shows, so the click chooses `subject` as the play target
   *  and plays it from there. While a take records, the target stays the
   *  song, and a click on a phrase's ruler only moves the phrase's start point. */
  async function playFromRuler(subject: PlaybackTarget, beat: number) {
    if (cancelCountingTake(true)) return;
    if (subject.kind === "phrase") setPhraseCursor({ phraseId: subject.id, beat: Math.max(0, beat) });
    cancelTakeWaitingForSong();
    if (!chooseTarget(subject)) return;
    await play(subject, beat);
  }

  /** After an edit to the phrase that plays, it plays again from where it is. */
  function replayEditedIdea() {
    const current = target();
    if (current?.kind !== "phrase" || playingPhraseId() !== current.id) return;
    start(current, phrasePlayback.positionBeats(), false);
  }

  /** Where the playhead of a phrase's editor stands, in beats. */
  const phrasePlayheadBeats = (phraseId: number) =>
    playingPhraseId() === phraseId ? phrasePlayback.positionBeats() : cursorFor({ kind: "phrase", id: phraseId }) ?? 0;

  // The page's first command. It counts as the Stop for the first ask.
  sendStop();
  fenceAskedAt = asks;

  return {
    target, targetName, sounding, isPlaying, playState, playingRegion, playingPhraseId, chip,
    chooseTarget, play, stop, stopAll: () => stopAll(), stopAuditions, stopForSongChange, togglePlay, playOrStop, playRegion, prepareTake,
    playFromStart, playFromLoopStart, pauseOrResume, playFromRuler, replayEditedIdea, phrasePlayheadBeats,
    retimeSong, swapSong, toggleMetronome, resumeAfterSongChange,
  };
}

export type Playback = ReturnType<typeof createPlayback>;

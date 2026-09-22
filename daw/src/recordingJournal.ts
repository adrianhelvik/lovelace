import type { RecordCheckpoint } from "./project";
import type { RecoverableRecordingDraft } from "./recovery";

interface Options {
  checkpoint: () => Promise<RecordCheckpoint | null>;
  persist: (draft: RecoverableRecordingDraft) => Promise<void>;
  reportError: (error: unknown) => void;
  intervalMs?: number;
}

export interface RecordingJournal {
  /** Begin checkpointing one immutable armed-track destination. */
  start(targetTrackId: number): void;
  /** Stop scheduling and wait for a checkpoint already in flight. */
  stop(): Promise<void>;
  /** Release the target after native Stop/Cancel has completed. */
  finish(): void;
  target(): number | null;
  dispose(): void;
}

/**
 * Serialize periodic microphone checkpoints without owning any Session policy.
 * A slow disk write can never overlap the next one. Missed intervals collapse
 * into one pending checkpoint because the backend returns cumulative WAV
 * segments. A failed write is reported once per take and the next interval
 * retries. The backend owns the real-time boundary.
 */
export function createRecordingJournal(options: Options): RecordingJournal {
  const intervalMs = options.intervalMs ?? 2_000;
  let targetTrackId: number | null = null;
  let timer: ReturnType<typeof setInterval> | undefined;
  let tail: Promise<void> = Promise.resolve();
  let checkpointInFlight = false;
  let pendingTarget: number | null = null;
  let warningReported = false;

  function clearTimer() {
    if (timer !== undefined) clearInterval(timer);
    timer = undefined;
  }

  function queueCheckpoint() {
    const queuedTarget = targetTrackId;
    if (queuedTarget == null) return;
    if (checkpointInFlight) {
      // Checkpoints contain every segment recorded so far. One pending read
      // captures all progress made while a slow read or write is in flight.
      pendingTarget = queuedTarget;
      return;
    }

    checkpointInFlight = true;
    tail = (async () => {
      try {
        let target: number | null = queuedTarget;
        while (target != null) {
          try {
            const checkpoint = await options.checkpoint();
            if (checkpoint) await options.persist({ ...checkpoint, target_track_id: target });
          } catch (error) {
            if (!warningReported) {
              warningReported = true;
              options.reportError(error);
            }
          }
          target = pendingTarget;
          pendingTarget = null;
        }
      } finally {
        checkpointInFlight = false;
      }
    })();
  }

  return {
    start(nextTarget) {
      clearTimer();
      targetTrackId = nextTarget;
      warningReported = false;
      timer = setInterval(queueCheckpoint, intervalMs);
    },
    async stop() {
      clearTimer();
      await tail;
    },
    finish() {
      clearTimer();
      targetTrackId = null;
    },
    target: () => targetTrackId,
    dispose() {
      clearTimer();
    },
  };
}

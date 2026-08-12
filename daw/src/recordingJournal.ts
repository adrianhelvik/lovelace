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
 * A slow disk write can never overlap the next one; a failed write is reported
 * once per take and the next interval retries. The backend owns the real-time
 * boundary and returns a cumulative list of valid WAV segments.
 */
export function createRecordingJournal(options: Options): RecordingJournal {
  const intervalMs = options.intervalMs ?? 2_000;
  let targetTrackId: number | null = null;
  let timer: ReturnType<typeof setInterval> | undefined;
  let tail: Promise<void> = Promise.resolve();
  let warningReported = false;

  function clearTimer() {
    if (timer !== undefined) clearInterval(timer);
    timer = undefined;
  }

  function queueCheckpoint() {
    const queuedTarget = targetTrackId;
    if (queuedTarget == null) return;
    tail = tail
      .then(async () => {
        const checkpoint = await options.checkpoint();
        if (!checkpoint) return;
        await options.persist({
          ...checkpoint,
          target_track_id: queuedTarget,
        });
      })
      .catch((error) => {
        if (warningReported) return;
        warningReported = true;
        options.reportError(error);
      });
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

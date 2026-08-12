# Sprint 611 — The take survives the process

## The pain

Session and Source recovery became durable in sprint 610, but the most irreplaceable input still lived only in RAM: a microphone performance did not become a file until **Stop**. A crash late in a good take could preserve every edit around it while erasing the performance itself. Rewriting a growing full WAV every few seconds would reduce that risk at the cost of unbounded memory copying and quadratic disk traffic during long recordings.

## Decision

Treat an in-flight take as a bounded append-only journal:

1. The audio callback appends only to the current small memory buffer. Every two seconds, a command swaps that buffer out in O(1); encoding and disk sync happen after the callback lock is released.
2. Each drained buffer becomes an independently valid 16-bit PCM WAV segment in Lovelace's private recovery directory. Segment filenames share one collision-resistant take id and a monotonic sequence.
3. Count-in samples are discarded once through a decreasing sample counter. Published samples leave memory, so a long take does not keep a second full-length float buffer alive.
4. The frontend serializes checkpoint commands. A slow write cannot overlap the next one; a transient failure requeues its samples for Stop or the next checkpoint and reports one visible warning per take.
5. Each successful checkpoint immediately publishes the cumulative segment list, immutable armed-track id, musical start beat, device format, and duration with the Session in the existing alternating recovery slots.
6. **Stop** joins capture and stitches checkpoint segments plus the uncheckpointed tail into one normal WAV. Untitled-project takes now use the stable application-local recordings directory instead of the OS temporary directory.
7. Startup validates the WAV files as well as the JSON. A missing, truncated, wrong-format, or foreign-path newest prefix falls back to the previous usable slot.
8. **Recover work + take** promotes the segment prefix to a normal recording, attaches one audio clip to the exact armed track, and leaves the Session dirty. It never guesses another lane if the journal and Session disagree.
9. Segment ownership changes only after the Session referencing the normal WAV has been synced into both rotating slots. Normal Stop, recovery, and count-in cancellation then delete recovery-only segments. Startup prunes segments that were written but never published before a crash.
10. Removing the armed track, undo/redo, applying Source, or replacing the project is blocked while capture/count-in is active. Ordinary non-structural edits remain available.

No filesystem work was added to the real-time callback. Recovery costs one bounded swap every two seconds and one short WAV write off-thread.

## Composer paths

Normal path: arm → Record → perform → Stop → the final WAV and selected clip are already placed. Checkpoint files disappear only after both recovery slots own that clip.

Crash path: arm → Record → perform → process stops → reopen → inspect the explicit interrupted-take duration → **Recover work + take** → hear/edit the promoted clip on the originally armed track.

Cancel path: press Record during count-in → capture stops → cancellation is durably published → any early segments are removed → no empty clip or orphan take appears.

## Evidence

- Native artifact tests create multiple valid segment WAVs, load a segment independently, stitch segments plus a tail, and verify ordered samples, channel count, sample rate, and frame count through the same loader used by imported audio.
- Buffer tests prove count-in frames are removed once and a checkpoint drains the live buffer instead of retaining the growing take.
- Recovery fault tests corrupt the newest audio segment and load the prior usable JSON/audio prefix. A separate orphan test retains paths referenced by either rotating slot and removes only an unpublished tail.
- Frontend journal tests hold a fake disk write open across multiple timer ticks and prove checkpoint calls remain serialized, retain the start-time track id, retry later, and report repeated failure once per take.
- Clip tests attach a promoted result only to its journaled destination and refuse a missing target rather than silently choosing another track.
- Recovery-store and prompt tests round-trip segment metadata and make the interrupted duration plus **Recover work + take** decision explicit.
- The complete native suite passes 295 tests; the complete frontend suite passes 381 tests. Typecheck and production build pass.
- [`recording-checkpoint-journal.strok`](use-case-mapping/recording-checkpoint-journal.strok) records the real-time, durability, fallback, and ownership boundaries.

## Honest remainder

- A hard kill can lose the newest uncheckpointed interval—less than roughly two seconds under normal scheduling. The previous published prefix remains usable; this is bounded recovery, not sample-by-sample synchronous durability.
- CI proves the artifact and failure contracts without claiming to be a microphone. A packaged-app forced-kill exercise with real input hardware is still required on each supported OS, including device loss and full-disk behavior.
- The final PCM WAV path has the classic 4 GiB RIFF limit. Checkpoint prefixes remain usable if an exceptionally long take cannot finalize, but RF64/W64 is future work.
- Recovered untitled takes live in Lovelace's application-local recordings area. Project asset consolidation, reveal-in-file-manager, and user-facing orphan management remain separate media-management work.
- Loop recording, take lanes, comping, punch ranges, latency calibration, and input channel selection remain recording-depth gaps after basic capture durability.

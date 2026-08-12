# Crash-recovery contract

## Recovery is not Save

An explicit `.lvld` project is durable user-owned state. A recovery draft is temporary application-owned state that can be newer than the project or can belong to an untitled sketch. Restoring a draft never writes the explicit project; it opens the recovered Session as dirty.

The recovery payload contains:

- schema version and monotonic native sequence;
- canonical `Session`, including the current loop bracket;
- optional project path, used only for identity and same-as-save suppression;
- optional unapplied Source text and the emitted baseline it began from;
- wall-clock update time for the startup summary.

## Native publication

`recovery-a.json` and `recovery-b.json` alternate in the application config directory:

1. Decode both valid slots and find the highest sequence.
2. Stamp the next sequence and serialize the complete payload.
3. Write `recovery-write.tmp` and `sync_all` its file contents.
4. Remove only the older target slot; the current valid slot is still intact.
5. Rename the temporary file to the target slot.
6. Sync the containing directory on Unix.

Reading ignores the temporary file, future schema versions, malformed JSON, and missing slots. It chooses the greatest `(sequence, updated_at_ms)` among valid payloads. Corruption therefore degrades to the previous checkpoint rather than to no recovery.

Discard first writes and syncs `recovery-cleared`, then removes both slots, syncs the directory, removes the marker, and syncs again. Startup treats a surviving marker as an authoritative tombstone. A later real snapshot is published before it removes that marker, so neither an interrupted discard nor an interrupted reactivation can resurrect stale work.

## Frontend ordering

The `RecoveryWriter` coalesces editing bursts for 750 ms and serializes every write/clear behind one promise tail. This prevents an older slow `put` from completing after a newer `clear`. Visibility loss and `beforeunload` request an immediate flush, though process shutdown cannot await arbitrary frontend work; the last published native slot is the hard guarantee.

Session recovery starts tracking only after startup recovery lookup and workspace restoration. The app does not write its initial blank Session over an undiscovered recovery slot.

## Source ownership

The Source workspace reports `{text, baseline}` while its draft differs from the baseline. App owns that draft across component unmount, panel switching, save, and recovery serialization. Apply success normalizes the text and clears the draft. Reset is the explicit discard operation; closing Source is not.

## Startup rules

- A recovery with no project path is always meaningful.
- A recovery with an unapplied Source draft is always meaningful.
- For a path-backed recovery without Source text, startup loads the explicit project read-only and suppresses the prompt only when its Session is structurally identical.
- Unreadable/moved explicit projects make recovery more important and do not suppress it.
- Recovery lookup happens before normal recent-project reopen.
- The recovery prompt has no implicit dismissal. Recover restores dirty state; Discard clears both slots before normal startup continues.

## Not covered

Live microphone samples remain in the recorder process until Stop. A separate recording journal must periodically publish a valid WAV plus target/start metadata and attach an orphan take during startup recovery. That work should not be implied by Session recovery.

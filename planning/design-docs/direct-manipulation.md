# Direct musical manipulation

The working object is a phrase with shared sound identity. A song places phrases in time; a lane does not own their sound. A note carries its expression. Controls should stay close to the object and expose the result before a gesture commits.

## Decisions from the interaction audit

- Tapping a phrase selects and focuses it; its actions remain visible. The visible grip and card body share pointer dragging. Selected, focused, and moving cards rise above overlaps.
- Creating from the sound shelf uses the visible canvas area, accounting for pan, zoom, and occupied cards.
- Phrase names are edited in place with F2 or the naming action. Inherited placement labels follow a rename; custom occurrence labels remain independent.
- Selecting a phrase prepares it for song placement. Empty-lane hover shows its duration; clicking places it at the snapped time without moving the camera. Escape clears this intent.
- Dropping a sound on a placement assigns its phrase's sound. Dropping on empty lane space creates and places a phrase there. Locked or group lanes reject placement before allocating data.
- A linked placement exposes a direct variation action. Shared editing remains the default.
- Expression copying commits only to the visible release target or its selected group. Crossing notes does not accumulate targets; dropping on empty or obscured space changes nothing.
- Expression amount is a control: drag to adjust, click to type, arrows to nudge. Cancellation restores the selected notes individually. Scaling through zero retains the authored envelope shape.
- Shape changes preserve depth. Constant motion is a first-class shape. Changing rate units preserves frequency.
- Tremolo uses amplitude pulses visually, distinct from pitch motion. The native regression checks stable pitch and varying amplitude through the complete session-to-render path.
- Project replacement clears phrase intent and the active editor; old IDs must never reinterpret actions in a new project.

## Verification and limits

Focused tests cover gesture cancellation, exact drop targets, phrase placement and variation, naming, locks, envelope amount and shape, and rate conversion. Browser checks cover selection, naming, numeric expression editing, constant motion, song stamping, and shared sound assignment. Browser playback cannot exercise the native Tauri audio bridge; native audio regressions cover the engine boundary.

The audit covers the core create–edit–arrange loop. Search over very large sound collections is a scale-dependent follow-up; adding more permanent controls without exercising such projects would be speculative.

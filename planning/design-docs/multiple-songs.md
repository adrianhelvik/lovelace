# Multiple songs in one project

## Checkpoint and problem

The tree was clean at `0201115` before this refactor. `Session` currently conflates shared creative material, one arrangement, mixer state, and project metadata. Copying Sessions into canvas cards would duplicate shared sounds and make saving or undoing inactive songs unsafe.

## Ownership

`ProjectDocument` is the sole persisted/history authority: optional title/author/notes, shared `patterns`, `instruments`, `imports`, and `graph_synths`, plus `songs: SongDocument[]`. A song has a numeric id, display name, canvas position, and explicit timeline/mixer fields. Effect-chain catalogs and opaque preserved source stay song-local; their existing references and import semantics must remain intact. Song track, clip, bus, and chain IDs are local; phrase/instrument IDs are project-global. Song identity is always explicit at projection and mutation boundaries.

`Session` remains the existing editor/render DTO. `projectSongSession(project, songId)` supplies shared assets and resolves phrase caches. `commitSongSession(project, songId, session)` splits an edited projection back into its song and project assets atomically, preserving all inactive songs. Shared content changes must resolve in every song without relying on stale placement caches. No active-song Session is stored alongside songs.

Navigation selects an active song separately from history: switching stops playback and clears song-local editor, selection, routing panels, and recording/source context. Switching during recording or an unapplied source draft must not silently retarget that work. Add, rename, move, and arrangement edits are undoable project operations. Song IDs are allocated monotonically; existing asset/local IDs survive migration.

## Ordered implementation

1. Add the canonical model, legacy migration, pure projection/commit operations, validation, and generic document history. Have an agent perform this decoupling before canvas work depends on it.
2. Migrate native project persistence to v2 `{version:2,project}`. Read v1 `{version:1,session}` losslessly as a one-song project. Save/open carry ProjectDocument; rendering/export still receive one explicit Session projection.
3. Migrate browser and native recovery with the same canonical document plus active song identity. Preserve inactive songs and attach interrupted recording/source work to its song. Keep legacy recovery readable.
4. Integrate App through one project store adapter. Existing Session consumers receive projections; full-document save, recovery, history, and dirty-state checks use the canonical document. Avoid scattered song array swaps.
5. Add song cards to the existing canvas, create/name/move/open songs and drop phrases into a specific song. Display the active song in its arrangement. Shared phrases remain reusable across cards.
6. Verify and commit each coherent boundary before completing the next pass.

## Required evidence

- Legacy migration preserves arrangement/timing/master/routing/preserved data and shared phrases.
- Two songs can reuse a phrase and instrument while retaining independent placement, tempo, and mixer changes.
- Editing or undoing one song never erases another; navigation alone does not dirty the project.
- Save/reopen and crash recovery preserve both songs and shared references.
- Rendering/export contains only the chosen song; switching invalidates pending playback and stale local selections.
- Canvas creation, song switching, and phrase drops work through the real UI.
- No ambiguous dangling references are silently repaired by inventing content. Reject unsupported future schemas explicitly.

## Boundaries

This refactor enables multiple independently arranged songs in one project. It does not add concurrent multi-song playback, a second audio engine, cross-song bus routing, or a new synthesis identity system. Existing legacy import remains one-song import; a multi-song project must never be reduced to one song by an ordinary save or source edit.

## Implemented and verified

The canonical boundary is implemented in `projectDocument.ts`, `createProjectWorkspace.ts`, and native `project_document.rs`. History stores normalized project objects, so asynchronous saves mark precisely the captured document. Source application uses `importSongSession`: imported identities are remapped, shared dependencies merged, and incompatible named dependencies rejected before mutation.

`createSongNavigation` serializes stopping, selection, local UI cleanup, and loop restoration. Rapid history steps remain distinct; explicit navigation resolves to the latest requested song. Loop authoring now updates the document first, rather than copying transport state into snapshots. File-picker mutations check their original song scope before committing.

Song cards share the phrase canvas, including movement, inline naming, fit bounds, explicit phrase/instrument drops, and visible creation. Shared-phrase placement counts span every song. Existing v2 positions remain user-authored; legacy migration places songs below phrase cards.

Verification includes native v1/v2 persistence and recovery tests, project/store/navigation/import regressions, canvas interaction tests, and browser creation, naming, phrase and instrument drops, independent tempo/arrangement switching, and multi-song recovery. Render and export continue to take the selected song projection; playback is one song at a time.

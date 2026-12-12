# A picture track for Lovelace

A composer should be able to play a song, stop on a beat, move something in
the picture and see the corresponding Strøk line change. Someone working
from source should be able to make the next edit without reconstructing the
drawing from a GUI file.

## Integration plan

1. Bring Strøk into `strok/` with its history. Keep the engine, renderer,
   CLI, examples and tests independently buildable. Use the local Lovelace
   engine. Share Strøk’s motion planner between the CLI and desktop app.
2. Add an optional picture document to each song in the existing `.lvld`
   project. The document contains Strøk source and an optional file location
   for resolving relative imports and shots. Music-only projects still open.
   Project save, recovery and undo must all preserve the source. Writing a
   standalone `.strok` is an explicit action.
3. Connect the DAW playhead to a prepared native preview. Resolve a sequence
   on its original timeline, including shot-local time, transitions and the
   score clock. Reuse prepared work, discard stale frames, and keep the last
   valid picture during an invalid edit. Use the same engine for movie export.
4. Add a Video view next to the existing editing tools. Keep the transport
   visible. Arrange the work around a large stage, a layer or shot list, an
   inspector, and a scrub timeline. Allow a user to start a drawing, bring
   in existing work, edit it visually, and switch to the exact source.
   Preserve comments, names, expressions and unsupported commands. Where
   a graphical change is ambiguous, take the author to the source.
5. Exercise the full path on a single animated drawing and the multi-file
   Paper Sun sequence. Check saved and reopened projects, transport seeks,
   undo, invalid drafts, relative files, audio sync, and rendered output.
   Run native and interface regression tests before publishing.

## Boundaries

The editor and CLI share the two original languages. Raster previews are
disposable. The project owns the root drawing text, while referenced artwork,
shots, media and scores retain their own files. A project save must never
silently replace those dependencies. Preview work runs off the audio thread.

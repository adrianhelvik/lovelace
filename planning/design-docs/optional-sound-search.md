# Optional sound search experiment

The strongest initial use is translating a listener's description into a small
ranked set of existing presets. The current catalog has names, categories,
descriptions, and synthesis expressions; ordinary filtering remains the default.
Try queries like “soft pluck, less metallic, short tail”.

An explicitly requested semantic search may send the query and preset metadata
to a small model. It returns only valid catalog IDs, never executable Lovelace or
arbitrary edits. Show candidates in the existing browser. Audition and assignment
use existing deterministic operations; do not automatically alter shared sounds.
Do not send recordings, project source, or song contents for this feature.

No key, disabled capability, timeout, or failed validation: retain local search
and the entire DAW. No startup request, hover request, or inference in audio,
pointer, playback, routing, timing, or selection paths. Cancel stale queries;
cache repeated results and bound time, input, output, and candidate count.

Before integrating, compare a small set of musical queries against improved
local synonyms and catalog tags. Keep the model only if it materially improves
the shortlist and time to a useful audition. A language model's metadata ranking
is not evidence that it heard the sound. Subjective audition decides usefulness.

## Scope decision

| Opportunity | Decision |
| --- | --- |
| Describe a sound using everyday language and exclusions | Implement a six-result preset shortlist; existing audition/drag/apply actions remain authoritative |
| “Make it less muddy / more intimate” | Defer: subjective processing and shared-sound scope require a reversible audible comparison first |
| Translate prose into note edits | Defer: current direct gestures are faster for the common small edits |
| Guess destinations, timing, selection or playback | Reject: deterministic, visible scope is essential |
| Suggest phrase names | Defer: easy to build but lower musical value than finding a useful sound |

The default provider model is `gpt-5.6-luna`, verified in the official model
catalog. Its structured output is a ranked list of catalog IDs; no model prose,
code, parameter edits, or generated audio enters the project.
Source: https://developers.openai.com/api/docs/models/gpt-5.6-luna

## Development setup

`fed start` runs the frontend; `fed run dev` runs the native DAW without an API
key. `fed run dev-ai` enables the optional native sound search with OPENAI_API_KEY
from the team vault. Run these from the repository root. Do not run both native
launch scripts at once. The search button is available only when native
capability is present, and requests happen only on explicit activation.
`fed run eval-ai` runs the ignored live provider check against public built-in
preset metadata. It makes three bounded requests, prints rankings and latency,
and removes the temporary catalog fixture. Default tests remain offline.

This checkout is linked to lovelace/lovelace with `secret_cache: memory` in
`.fed/cloud.yaml`. Add OPENAI_API_KEY to its vault; do not paste the key into
chat or commit it. Never put it in VITE_*
variables. Native code owns the provider adapter. OPENAI_SOUND_MODEL can override
the default; LOVELACE_AI_DISABLED=1 disables capability even with a key present.

For a distributed application, development vault injection is not a shipping
credential strategy. Support an optional user credential in OS secure storage
or an authenticated service; never embed a developer key in the application.

## Evaluation, 2026-09-11

First live run was too permissive: a short-tail request included Crystal Pluck
(wide hall). Tightened the instruction to prioritize exclusions and return 1–3
strong matches instead of filling slots. Second run used the real native adapter:

| Description | Ranked results | Latency |
| --- | --- | --- |
| soft pluck, less metallic, short tail | Karplus Pluck; Synth Pluck | 1.52 s |
| a deep bass without a buzzy top | Sub Sine; FM Bass | 1.94 s |
| something airy that slowly blooms behind a melody | Soft Pad; Tilt Pad; LFO Sweep Pad | 1.43 s |

Conservative local matching returned no results for these sentences. A loose
keyword baseline found some useful options but mixed categories for the pluck,
included buzzy basses, and missed several pads. This is a small metadata smoke
evaluation, not proof of subjective audio quality or broad model superiority.
Keep the optional action; do not automatically trigger it while typing.

Verified: 632 frontend tests; 326 native tests (one live test ignored by default);
the ignored native live test explicitly passed twice; typecheck, frontend build,
Fed validation, and diff checks. Browser screenshot confirmed no-AI local search
with no extra affordance. Native AI UI behavior is covered by mocked component
tests; native end-to-end visual audition remains to be tried by the user.

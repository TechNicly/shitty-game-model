# shitty game model

**roadmap: where we are against the plan**

december 2026 · measured against the engineering plan (docs/shitty-game-model-plan.pdf)

this is an honest status check. every claim below was checked against the code in the repo, not against what was planned or said in chat. where something has only been checked by automated tests and never seen working in the running game, it says so.

## 0. update, 19 december (evening): the model of models

since the roadmap below was written, the game model, the map model and their checkers were built. the plan's single "game model" is now treated as **one big model made of sub-models**, each small and trained on this pc, all sharing one tag space and one set of laws, each checked by bots before you see its output. the quality slider sets how hard each one iterates.

| layer | what it does | status | checked by |
|---|---|---|---|
| orchestrator ("model model") | reads the prompt, runs the sub-models in order (game, then map, then behaviour), checks each and retries | **partly**: hand-written glue in `gm_gamemodel::make_with`, with retries per sub-model set by the quality slider (`Effort`). it doesn't learn its routing yet | tests |
| game model | writes a game in the game language: things, rules, quests, dialogue | **mostly**: small transformer (`gm_gamemodel`), grammar-masked, trained on 36 library games + 46 translated arcade games (GVGAI) | grammar, story checker, bot, benchmark |
| map model | draws the level a game is played on | **mostly**: small transformer (`gm_mapmodel`) with 2d positions, trained on ~30k real level layouts (platformers, dungeons, doom, sokoban, roguelike vaults, arcade), repaired until playable | jump-aware reach check, bot |
| story checker ("god") | proves quests start and finish, npcs answer, the win is reachable, without playing | **done** (`gm_game::check`), all library games pass | tests |
| walker | plays the game to prove you can physically get everywhere | **partly**: the bot plays games headless; it doesn't yet walk to every npc on purpose | library playthrough test |
| behaviour model (robots, mobs, animals as tags) | learns how things move and react | **missing**: today things use fixed motions (wander, chase, flee, patrol) | - |
| engine model | learns tuning (jump, drag, speeds) from real engines, inside the hand-written laws | **missing** | - |
| ui model | builds the game's interface | **missing** | - |
| shared tag space | every tag gets one direction, made orthonormal (modified gram-schmidt), used by every model's condition tokens | **done** (`gm_mapmodel::tagspace`) | tests |
| one set of laws | jumping, gravity and energy from one place for the physics, the game engine, the bot, the map check, multiplayer and the ui | **done for jumping** (`gm_laws::jump`: same take-off speed everywhere, height = v²/2g) | tests (energy conserved through the arc) |

training data is only ever training data: public level collections and translated games teach structure; nothing from them is offered as a preset (`tools/mapcorpus`, `tools/gamecorpus`).

**still to prove**: the benchmark pass rate with both models trained, and the game, its map and the jump fix seen in the running app. next after that: chunked story games (each chunk story-checked before the next is written), the behaviour model, a walker that visits every npc, and the advanced panel showing each sub-model's iterations.

## 1. the short version (written before the update above)

what exists is a playable prototype of the plan's low tier path (section 4.1: "small language model on cpu, procedural fallback for terrain and objects with model-chosen parameters"). you type a sentence, a local 1.5b language model or a keyword reader picks a generator, a seed and a set of physics laws, and the engine builds an endless world you can fly or walk around in, alone or with other hosts. it runs fully offline.

what does not exist yet is the actual game model from section 1: there is no map model, no code model, no shared scene description and no sandbox for generated code. so today the game model can choose and tune worlds from five hand-written generators, and drop in named things that wander, but it cannot invent new geometry or write game rules. the engine's safety pillars (sandbox, host overlay, voice, roles) and the real renderer, audio and steam are also not built. nothing is locked yet: LOCK.toml protects zero files, because no review gate has been held.

rough measure: of the plan's 14 phases (0 to 13), 1 is done, 8 are mostly done, partly done or stand-ins, and 5 have not started. by effort that is somewhere around a fifth of the plan. the critical path the plan names (governor, sandbox, scene description) is about one third started: the governor exists in part, the other two do not.

### status key

| status | meaning |
|---|---|
| done | matches the plan's prompt for that part, with tests |
| mostly | the core works; named pieces from the prompt are missing |
| partly | a real start, but large parts of the prompt are missing |
| stand-in | something works today, but it's a temporary library the plan replaces |
| missing | not started |
| beyond plan | built during development because playing it showed the need; not in the plan |

## 2. phase by phase

phases and prompt numbers are the plan's (section 9). "seen" means watched working in the running app; "tests" means covered by automated tests only.

| phase (prompts) | status | what exists | what's missing |
|---|---|---|---|
| 0 foundations (00–04) | done | GEMINI.md rules, cargo workspace, lockcheck + pre-commit hook, scripts/check.ps1, ci on windows and ubuntu, REFERENCES.md, docs/HANDOFF.md | LOCK.toml protects nothing yet. no review gate has been held, so no crate is locked |
| 1 math, space, time (05–07) | mostly | WorldPos (i32 cell + i64 local in 1/1024 m), camera-relative conversion, integer TickClock at 60 hz. collision tested 12 km out (tests) | LocalFrame (06), proptest fuzzing across the full cell range, the 10-year zero-drift test, review + lock |
| 2 governor and compression (08–13) | partly | BudgetTree: child worlds carve quota from their parent and refusals are typed errors. worlds are stored as recipes (traits + generator + seed), so the compression idea is real for generated worlds | hardware probe (the root budget is a fixed guess), active/background/dormant/recipe world states, pressure controller, gm_store (hash store, zstd, snapshots, deltas), atomics, the 100k-world stress test |
| 3 runtime core (14–18) | missing | only the tick clock. world streaming uses plain background threads | ecs, job system, allocators, gm_simd, tracy profiling. bodies are plain vectors, not ecs columns |
| 4 platform, rendering, audio (19–23) | stand-in | eframe/egui window with a cpu renderer (painter's algorithm, lighting, fog, near-plane clipping), keyboard, controllers through gilrs (mapping by tests only, not tried with a real pad) | sdl3, wgpu renderer, gpu culling, host overlay layer, reserved F1/F2 keys, and all audio: the game is silent |
| 5 laws and physics (24–27) | partly | gm_laws: soft-law dials with parent ranges, traits and recipes, hard laws for nan, range, speed and energy. gm_physics: 3d bodies with orientation, 2d plane lock, gravity, ground, bounce, collision with generated worlds, jumping (tests) | rapier, physics islands and re-centring, body-to-body collision, n-body gravity, kepler rails, black holes, the tick-forward and ownership hard laws, a hostile-guest test (needs the sandbox) |
| 6 sandbox and guest api (28–32) | missing | nothing | wasmtime with fuel and memory caps, the guest api, docs/API.md, the gm_guest sdk, hot reload, the rhai script runner. this is the plan's most important safety part and the code model depends on it |
| 7 networking, voice, safeguards (33–38) | partly | hosts-only multiplayer over udp: visitors send inputs only, the host simulates under its own laws and sends snapshots at 30 hz; versioned protocol, rate limits, kick. jump and run go over the wire (tests, including a real localhost socket) | never tried between two real pcs; no nat traversal, so hosts on different networks may not connect. no quic, delta compression, prediction or interpolation, steam relay, voice, F1 overlay, mute, block, report or roles. spawned things are not sent to visitors |
| 8 local inference (39–42) | mostly | gm_infer: qwen2.5 1.5b (4-bit gguf) on cpu through candle, grammar-constrained decoding, confidence score, prefix caching, background worker, answer cache, learning from corrections, a no-network dependency test. a real-model test got 7 of 8 held-out requests right at about 1.5 s each; seen refining a world in the app | gpu offload, models/manifest.toml with hash checks, an onnx backend for 3d models, vram scheduling charged to budgets, lora adapters, a "wipe history" setting. learning from corrections has not been seen live |
| 9 the game model (43–50) | partly | the WorldModel seam, keyword reader, intent reader (actions, named things, design), five endless generators (empty, blocks, hills, asteroids, city) with levels of detail, streaming that refines as you play up to a quality cap, named things that wander under the world's laws, undo | gm_scene_ir, the layout, terrain and asset models, the code model and its grammar, the orchestrator with check-and-retry passes, gm_import (gltf, .map), kenney assets (the folder is empty), an asset cache by hash, edits as diffs. named things are coloured boxes with a name, not models |
| 10 edit mode, universe map, prompt panel (51–55) | partly | in gm_app rather than gm_edit: prompt panel with a conversation log, live preview and undo; removable chips; fine-tune dials inside parent ranges; a world tree list with child worlds | F2 edit mode, shared edits in multiplayer, the 3d "inception" universe map, trash and restore, roles, the local generation log |
| 11 games (56–59) | missing | none. the plan's games (space port, cards, arena, arcade) are not started, and legacy/space is not in the repo | all four games, the 50-level nesting test |
| 12 training (60–68) | missing | learning from corrections keeps up to 24 local examples. that's memory, not training | osm and elevation import, kenney catalog, datagen, filter, training scripts, the 500-request eval, packaging per hardware tier |
| 13 ship (69) | missing | a desktop shortcut on one pc | settings menu, crash handler, first-run benchmark, steam depots, a steamworks account |

### built beyond the plan

these came from playing the prototype. they fit the plan's architecture and should stay.

| feature | status | where | checked by |
|---|---|---|---|
| progressive streaming: worlds appear instantly, then sharpen and reach further while you play, all computed locally | beyond plan | gm_worldgen/stream.rs | seen (captures at 1 s and 12 s) |
| quality slider as a ceiling (shitty, low, good, best) with a face budget | beyond plan | gm_worldgen, gm_app | seen |
| control model: each world picks fitting controls (flight, ground with jump, platformer) | beyond plan | gm_physics | tests; you've seen the app but not the new jump |
| controller support through the same control model | beyond plan | gm_app/pad.rs | tests only, no real controller tried |
| intent reader: actions (teleport, clear, stop, undo) and named things, not just world designs | beyond plan | gm_model/intent.rs | tests only, built today |
| the local model learns from your corrections | beyond plan | gm_infer | tests only |
| hosts-only multiplayer: every player can host, no servers | beyond plan | gm_net | tests and a two-window run on one pc |

### deliberate changes from the plan

| plan said | we used | why | keep? |
|---|---|---|---|
| llama.cpp | candle (pure rust) | no c++ toolchain needed; easy to vendor and constrain | keep for the language model; revisit for gpu speed |
| sdl3 + wgpu | eframe + egui painter | fastest way to a playable window | replace in milestone 5 |
| sdl3 gamepads | gilrs | works with the current window layer | replace with sdl3 in milestone 5 |
| quic + server-authoritative replication | udp, hosts only | you asked for no servers; the host is still authoritative | keep the model, move the transport to quic or steam relay |

## 3. the gaps that matter most

ranked by how much they hold back the thing the plan promises: describe a game, get a game.

- no code model and no sandbox. worlds have physics presets but no rules: no goals, enemies, scoring or behaviour beyond wandering. this is the plan's main promise and the biggest gap.
- no scene description (gm_scene_ir). the plan calls it the most important model decision; everything after it (map model, code model, training data, compression) depends on it. it should come next.
- no map model. the five generators are hand-written. a sentence can only pick and tune them.
- the renderer is a stand-in. the cpu painter caps out around 16,000 faces, has no textures and no real models, and there is no sound at all.
- the safety pillars aren't built. the risk is low today only because nothing generated runs code yet. they must exist before the code model does.
- multiplayer hasn't been tried between two real pcs, and without nat traversal or steam relay most players on different networks won't be able to connect.
- nothing is locked. every crate can still be changed by any ai session without a review gate.
- a lot is verified by tests only: jump, controllers, correction learning and the new prompt actions have not been seen working in the running game.

## 4. the road ahead

milestones in order, each with an exit test that proves it's done. weeks assume one person full-time with ai help, like the plan; double them for part-time. this keeps the plan's critical path and phase order, but puts the scene description and sandbox first because everything the game model needs depends on them.

| # | milestone | weeks | covers plan | done when |
|---|---|---|---|---|
| 1 | prove and lock what exists | 1–2 | 05–08, 24 | you've seen jump, a controller, prompt actions and correction learning working; proptest + LocalFrame added; gm_math, gm_laws and gm_governor reviewed and locked |
| 2 | scene description first | 3–4 | 43 | gm_scene_ir with regions, placements, tags, spawn points and laws; every current world and named thing round-trips through it; a validator checks reachability and budgets |
| 3 | sandbox and guest api | 5–6 | 28–32 | wasmtime with fuel and memory caps; docs/API.md; rhai scripts run inside it; infinite-loop, memory-bomb and spawn-bomb guests are stopped without crashing; named things can run behaviour scripts |
| 4 | code model v0 | 4–6 | 46, 47, 49 | a grammar built from docs/API.md (reusing today's constrained decoding); "robots that chase me" produces a script that passes the sandbox check; at least 80% of a 100-request test set run |
| 5 | real renderer, input and audio | 6–8 | 19–23 | sdl3 + wgpu with the same camera maths; host overlay layer and reserved F1/F2 keys; game, voice and host audio buses; 100,000 faces at 60 fps on a mid gpu |
| 6 | map model v0 | 6–8 | 44, 48, 50, 62 | gltf import and a kenney catalog; the language model writes scene description tokens under a grammar and procedural systems fill detail; "a village by a lake" gives placed buildings and terrain |
| 7 | multiplayer you can ship | 6 | 33–38 | quic or steam relay so hosts behind routers connect; delta snapshots, prediction and interpolation; named things and scripts sent by hash; voice, mute, block and roles; 8 players at 150 ms and 2% loss |
| 8 | edit mode and universe map | 4 | 51–55 | F2 shared editing with an undo log, the 3d universe map, trash and restore that refunds budgets |
| 9 | games that become training data | 8 | 56–59 | space port, cards, arena and arcade built on the guest sdk; the 50-level nesting test passes |
| 10 | training pipeline | 8–12 | 60–68 | datagen, filter, a 500-request eval with a pass rate, trained code and layout adapters that beat v0 |
| 11 | ship | 6–8 | 69 | settings, crash handler, first-run benchmark, steam depots per hardware tier, steam ai disclosure |

total: roughly 57 to 72 weeks, about 13 to 17 months full-time. that matches the plan's original 16 months, because most of the work done so far was early versions of later phases rather than the critical path. it isn't lost: streaming, the laws, the handoff and multiplayer all slot into milestones 2, 6 and 7.

## 5. the next two weeks

- you: try today's build. type "a city with robots", "teleport me into the sky" and "undo"; jump with space; plug in a controller if you have one; change a chip right after the model builds a world. say what feels wrong.
- fix what that turns up, then hold the first review gate on gm_math, gm_laws and gm_governor and lock them.
- write the scene description design (docs/SCENE_IR.md) before any code: what a region, a placement, a tag and a script reference are. this is the decision the plan says matters most.
- decide on steam: a steamworks partner account takes time to set up, and steam relay is the simplest fix for players who can't connect to each other.


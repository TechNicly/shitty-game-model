# GEMINI.md: rules for every prompt

This repo is **shitty game model**: a custom Rust engine where a local game model builds games and the engine protects the players. The full plan is in `docs/shitty-game-model-plan.pdf`; the prompts in order are in `docs/gemini-prompts.txt`; `docs/NEXT.md` says which ones the starter already covered.

## Layout
- Engine crates in `crates/` (all named `gm_*`), the guest SDK in `sdk/`, games in `games/`, tools in `tools/`.
- One Cargo workspace. Shared dependency versions live in `[workspace.dependencies]` in the root `Cargo.toml`.

## Rules
1. Rust 2021, stable toolchain only.
2. Data-oriented design: components in struct-of-arrays storage, no trait objects in hot loops.
3. No `unsafe` outside `crates/gm_simd` and `crates/gm_core/src/alloc`; every `unsafe` block needs a `// SAFETY:` comment.
4. No `unwrap` or `expect` in library code (tests are fine). Return typed errors.
5. Every public item has a doc comment. Every crate has unit tests.
6. All world positions use `gm_math::WorldPos`, never raw f32. All time uses `gm_core::Tick`, never accumulated f32 seconds.
7. Every physics constant comes from `gm_laws::Laws`; hard laws from `gm_laws` are enforced after every physics step.
8. All guest memory, CPU and child worlds go through `gm_governor` budgets.
9. All AI inference runs locally through `gm_infer`. Model code may never use the network. Python is allowed only in `tools/train`.
10. Never edit a path listed under `protected` in `LOCK.toml`.
11. Never copy code from GPL-licensed sources (see `docs/REFERENCES.md`); only learn from them.
12. Never add another engine, framework or competing architecture. Prefer crates already in the workspace.
13. After every change, `scripts/check.ps1` must pass: format, clippy with warnings as errors, tests, lockcheck.

## Current state (starter)
- `gm_math`: `WorldPos` (integer cell + 1/1024 m fixed point), tested to 100,000 light years.
- `gm_core`: `Tick`, `TickClock` (exact fixed timestep, no drift).
- `gm_governor`: `BudgetTree` (carve child quotas, charge, refund, remove subtree). Plain `&mut` for now.
- `gm_laws`: `Laws`, presets, `LawRanges` with parent inheritance, hard-law enforcement.
- `gm_physics`: every body is fully 3D (position, velocity, orientation quaternion). `pilot` turns controls into rotation and thrust; `step` moves bodies under the laws. In 2D worlds the host holds bodies on the z = 0 plane and only allows rotation around z. Axes: x forward, y left, z up.
- `gm_app`: eframe/egui shell: universe tree and multiplayer (left), world panel with the describe box, examples and chips (right), and the view. The world's dimensions law picks `view3d` (chase camera, CPU renderer with clipping, culling, lighting, fog) or `view2d` (side-on slice). Temporary: phase 4 moves the window to SDL3 and rendering to wgpu, keeping egui for UI and the same camera maths.

- `gm_net`: dispersed multiplayer, no servers. Every player can host; visitors connect straight to a host. The host is authoritative: it simulates visitor ships under its own laws from their controls only (never positions, forces or law changes) and sends snapshots at 30 Hz. Versioned UDP protocol (`SGM2`), malformed packets dropped, per-visitor rate limit, timeouts, kick.
- `gm_app/multiplayer.rs`: hosting, visiting (both at once allowed), world switching, kick, launch options `--host`, `--host-local`, `--visit`, `--name`, `--port`. Visitors are charged to their world's budget.
- `gm_worldgen`: `Recipe { kind, seed }` -> `Content`, an endless deterministic function: exact collision (`gm_physics::Collider`) and heights on demand, `chunk_faces(cx, cy, lod)` meshes in 64 m chunks at two detail levels, `slice(x0, x1)` for 2D. Generators: Empty, Blocks, Hills, Asteroids, City. `stream::Streamer` builds chunks on background threads nearest first, coarse then fine, growing view and detail up to a `Quality` ceiling and face budget.
- `gm_model`: the game-model seam. `WorldModel::interpret(text) -> Design`; `apply(spec, design) -> WorldSpec`. `KeywordModel` today (typos, negation, phrases, seeds, rerolls). `EXAMPLES` are prompts plus seeds. A local LLM must implement the same trait and only ever produce a `Design`.
- `gm_infer`: local LLM (Candle, Qwen2 GGUF, CPU). `AnswerGrammar` constrains every generated token to engine words; `Answer` carries a confidence; the system prompt's attention cache is computed once (prefix caching, vendored `qwen2.rs` with `Clone`); `Worker` runs it on a thread; `LlmWorldModel` implements `WorldModel`. No networking dependencies.
- `gm_laws::traits`: stackable traits, one per group, composed into `Laws`.
- `tools/lockcheck`: protected-file tripwire used by the pre-commit hook.

## Dimensions rule
The dimensions law is the single source of truth. Never build a feature that assumes 2D or 3D: read `laws.dimensions` and support both, with 3D as the core and 2D as a constraint on it.

## Controls rule
Controls come from the control model (`gm_physics::ControlScheme::for_laws`), never hard-coded per screen: free flight in 3D, ground (space = jump) in 3D with gravity, flight on a 2D plane, platformer (A/D run, space or W jump) in 2D with gravity. A new law that changes how a world feels must pick or add a scheme there, and the HUD shows `scheme.help()`. Jumps only act when `grounded`, and the host applies them for visitors. Controllers (gilrs, `gm_app/src/pad.rs`) map through the same schemes and merge with the keyboard; A jumps where there is ground and brakes in space.

## Handoff rule
Read `docs/HANDOFF.md` before touching `gm_model` or `gm_infer`. Model output must stay constrained to the engine vocabulary and pass through the same parser as typed words; explicit typed words override the model; keep the round-trip and held-out tests passing and update the measurements table when results change.

## Streaming rule
Never make the player wait: show something immediately, refine in the background, nearest and most important first, up to the quality ceiling. All local; nothing is downloaded at runtime.

## World rule
A world is a `WorldSpec` (traits + recipe). Never store or send generated content; store and send the recipe and regenerate.

## Multiplayer rule
Keep the dispersed model: hosts only, no central server. Anything a visitor sends is input, never state. Phase 7 replaces the UDP transport with QUIC and Steam relay behind the same `Host`/`Visitor` API.

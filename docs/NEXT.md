# Next steps after the starter

> For the honest, current status against the whole plan and the milestones ahead, see [ROADMAP.md](ROADMAP.md) (also as `shitty-game-model-roadmap.pdf`). This page is the older prompt-by-prompt list.

The starter already covers part of the plan. Prompt numbers match `docs/gemini-prompts.txt`.

| Prompt | Status |
|---|---|
| 00 GEMINI.md | Done (starter version; extend it as the engine grows) |
| 01 workspace | Partly done: run the replacement below instead |
| 02 lockcheck + hook | Done |
| 03 check script + CI | Done |
| 04 REFERENCES.md | Run it |
| 05 WorldPos | Mostly done: run it to add proptest coverage, it will extend the existing file |
| 06 LocalFrame | Run it |
| 07 TickClock | Done |
| 08 budget tree | Started: run it to add atomics and the full quota set; the existing tests must keep passing |
| 09–13 | Run them |
| 24 gm_laws | Started: run it to extend the existing crate |
| 43 gm_scene_ir, 47–50 game model | Started: `gm_worldgen` (recipes, generators, collision, meshes) and `gm_model` (the `WorldModel` seam with a keyword model and examples) exist. The local LLM is in: `gm_infer` implements `gm_model::WorldModel` with constrained decoding and prefix caching (prompts 39–42 are largely covered; see `docs/HANDOFF.md`); map generators should be added as new `gm_worldgen::Kind`s |
| 33–34 gm_net transport and replication | Started: `gm_net` already has the dispersed host/visitor model over UDP. Run these to add QUIC, delta compression and client prediction behind the same `Host`/`Visitor` API, keeping hosts-only (no central server) |
| 52–54 laws panel, universe map, deletion | The starter has simple versions in `gm_app`; these prompts build the real ones in `gm_edit` |

## Replacement for prompt 01

The starter workspace exists, so ask Gemini to add the missing crates instead of creating everything:

```powershell
gemini -y -p 'Read GEMINI.md first. Add the missing workspace members crates/gm_simd crates/gm_store crates/gm_platform crates/gm_render crates/gm_audio crates/gm_sandbox crates/gm_net crates/gm_voice crates/gm_safeguard crates/gm_edit sdk/gm_guest to the existing root Cargo.toml, each with a minimal documented lib.rs that compiles; do not change the existing crates; then run scripts/check.ps1 and fix every error until it passes.'
```

## The loop
1. Run one prompt.
2. `.\scripts\check.ps1`. If it fails, rerun the prompt with "fix the failures reported by scripts/check.ps1" added, or fix by hand.
3. Read the diff, commit.
4. At the end of a phase with protected prompts, get it reviewed (open the repo in Claude Code and ask for a review against the matching plan section), then add the crate to `protected` in `LOCK.toml` and lock it as a human commit:

```powershell
$env:GM_HUMAN_COMMIT=1; cargo run -p lockcheck -- --update; git commit -am "lock"; Remove-Item Env:GM_HUMAN_COMMIT
```

## Good first locks
`crates/gm_math`, `crates/gm_laws` and `crates/gm_governor` once prompts 05, 08 and 24 have passed review.

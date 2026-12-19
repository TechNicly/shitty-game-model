# shitty game model

A custom Rust engine where a local game model builds games and the engine protects the players.
Describe a world and it gets built: a working slice of the full plan (`docs/shitty-game-model-plan.pdf`) that you can build on prompt by prompt.

## Start (Windows, PowerShell)

```powershell
winget install --id Git.Git -e
```
Open a new PowerShell window, then:
```powershell
git clone https://github.com/TechNicly/shitty-game-model C:\dev\shitty-game-model
```
```powershell
cd C:\dev\shitty-game-model; powershell -ExecutionPolicy Bypass -File scripts\setup.ps1
```
```powershell
cargo run -p gm_app
```

`setup.ps1` installs the C++ build tools and Rust if they're missing, builds everything, runs the tests and turns on the lock hook. Add `-WithGemini` to also install Node.js and the Gemini CLI. Keep the repo at a short path such as `C:\dev\...`: Windows linkers fail on very long paths.

## What you can do

**Describe a world.** Type into the box on the right, for example `blocky hills with low gravity`, `bouncy 2d blocks with heavy gravity`, `asteroid field, no drag, slow-mo` or `city seed 42`, and press enter. While you type, it previews what the world will become, shows how it read your words (`no gravity = zero-g`, typos like `gravty = gravity`) and lists anything it didn't understand. Words adjust the current world; `another one` rolls a new seed.

**Or click an example.** Each example is just a prompt plus a seed, so it's the same world every time, and the box shows the prompt so you can change it:

| Example | Prompt | What you get |
|---|---|---|
| block world | `block world with gravity` | stacked blocks you land on and bump into |
| rolling hills | `rolling hills on the moon, drifty` | smooth noise terrain, moon gravity |
| asteroid field | `asteroid field in deep space` | big rocks to weave between, zero-g |
| city | `city with earth gravity, arcade, fast` | towers around a plaza, asphalt streets |
| pinball | `bouncy 2d blocks with heavy gravity` | 2D slice, everything bounces |
| platformer | `2d platformer on blocks` | 2D side-on block steps |
| underwater | `underwater hills` | thick water slows everything down |
| deep space | `empty deep space` | nothing but you and some rocks |

From the command line: `cargo run -p gm_app -- --example city --seed 9` or `--prompt "blocky moon hills"`.

**Edit by chips.** Under "this world", every part is a chip: the content (`block world ×`, `new seed`, `+ content`) and the traits (`3d ×`, `gravity ×`, `+ trait`). Remove or add them and the world rebuilds. Sliders live under "fine-tune"; the hard laws the engine always enforces are under "safety net".

**Fly.** 3D worlds: W/S thrust, A/D turn, up/down pitch, Q/E roll, space brake, with a chase camera. 2D worlds are a side-on slice of the same world: W/S thrust, A/D turn. Ships and rocks really collide with blocks, terrain, buildings and asteroids.

**Nest worlds.** On the left, `+` makes a world inside a world (same traits, new seed), paid for out of its parent's budget; `x` deletes it and everything inside.

## It gets less shitty as you play

Like a game that streams textures in while you play, but everything is computed on your PC from the world's recipe; nothing is downloaded.

- **Worlds stream in.** Every world is endless. You can fly in the moment a world is made: the chunk you're in shows first, coarse, then sharpens; the view reaches further and detail spreads outwards while you play. The HUD shows it: `detail 38% · view 288 m · sharp within 96 m · refining`.
- **Collision is exact from the first frame**, because it's computed straight from the recipe, not from the streamed visuals.
- **The quality slider sets the ceiling** (`shitty`, `low`, `good`, `best`). Refinement works up to it and stops. `shitty` and `low` keep everything chunky and close and use the instant keyword reader (the language model isn't even loaded, which saves about 1 GB of memory); `good` and `best` refine further and let the local model read your descriptions. Each tier also has a face budget, so dense worlds like the block world stay smooth. From the command line: `--quality 0` to `--quality 3`.
- **The model learns your way of describing things.** If the local model builds a world and you change a chip within two minutes, it saves that correction to `models\learned.tsv` on your PC and uses it as a worked example from then on. Descriptions it has already read come back instantly.

## The local model

The describe box can be read by a small language model running on your own PC: no account, no API, nothing leaves the machine. Get it once:

```powershell
.\scripts\get-model.ps1
```

That downloads Qwen2.5 1.5B Instruct (about 1.07 GB, Apache-2.0) into `models\`. Add `-Small` for the 0.5B version (469 MB, faster, misreads more). Restart the game and the world panel says **read by: local model**. Now you can write things like `a lonely trek across dunes` or `downtown at night`. The model answers only in engine words, shows how sure it was, and anything you type explicitly (`2d`, `low-g`, `seed 9`) always wins. About 1.5 s per description on a CPU. Without the model, the instant keyword reader is used. Details, research and measurements: `docs/HANDOFF.md`.

To build without the model at all: `cargo run -p gm_app --no-default-features`.

## How it fits together

- `gm_model` is the game-model seam: anything implementing `WorldModel` turns a description into a `Design`. The keyword model is instant and always there; `gm_infer` adds the local language model behind the same trait.
- `gm_worldgen` turns a `Recipe` (generator + seed) into content: collision, a 3D mesh and a 2D slice. Content is never stored or sent: multiplayer visitors get the 8-byte recipe and rebuild the world themselves.
- `gm_laws` builds laws from traits; `gm_physics` moves bodies under those laws and collides them with the content.
## Multiplayer: no servers, only hosts

Every player can host their own universe, and others visit it directly. You can host and visit at the same time: your universe keeps running for its visitors while you're away.

- **Host:** tick "host my universe" in the multiplayer panel (or launch with `--host`). It shows the address others join at. The first time, Windows asks whether to allow `gm_app` through the firewall.
- **Visit:** type the host's IP (or `ip:port`) and press visit (or launch with `--visit <address>`). Their worlds appear in the panel; click one to move there.
- **The host is in charge of its worlds:** it runs every ship under its own laws, visitors only send their controls, and the host can kick anyone. Each visitor is charged to the world's budget, so a world can't be flooded.
- **Over the internet:** the host forwards UDP port 47800 on their router. Steam relay (no port forwarding) comes in phase 7 of the plan.

Try it on one PC with two copies:
```powershell
Start-Process cargo -ArgumentList 'run','-p','gm_app','--','--host-local','--name','host'
```
```powershell
cargo run -p gm_app -- --visit 127.0.0.1 --name guest
```

## Layout

| Path | What it is |
|---|---|
| `crates/gm_math` | `WorldPos`: precise positions across huge distances |
| `crates/gm_core` | `TickClock`: exact fixed-timestep clock |
| `crates/gm_governor` | `BudgetTree`: every world paid for by its parent |
| `crates/gm_laws` | Laws of physics: soft dials, inheritance, hard laws |
| `crates/gm_physics` | Physics step that obeys the laws |
| `crates/gm_net` | Hosts-only multiplayer: UDP protocol, host and visitor |
| `crates/gm_worldgen` | Procedural worlds from recipes: blocks, hills, asteroids, city |
| `crates/gm_model` | The game-model seam: descriptions to world designs |
| `crates/gm_infer` | Local language model: constrained decoding, prefix caching, background worker |
| `crates/gm_app` | The app (eframe/egui for now) |
| `tools/lockcheck` | Blocks AI edits to protected files |
| `scripts/` | `setup.ps1`, `check.ps1`, `get-references.ps1`, git hooks |
| `docs/` | The plan, all Gemini prompts, `NEXT.md`, `REFERENCES.md` |

## Continuing with the plan

Read `docs/NEXT.md`: it lists which plan prompts the starter already covers and gives the first ones to run. After every prompt run `.\scripts\check.ps1`. `.\scripts\get-references.ps1` fetches the reference code (Bevy ECS, Godot servers, Quake III netcode, rapier, egui examples) as sparse clones for reading.

# shitty game model

A custom Rust engine where a local game model builds games and the engine protects the players.
This is the starter: a small, working slice of the full plan (`docs/shitty-game-model-plan.pdf`) that you can build on prompt by prompt.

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

## What you can do in the starter

- **Fly:** each world is 2D or 3D, set by its laws, and that decides everything: view, camera, controls and physics.
  - **3D** (the default): chase camera, full 3D flight. W/S thrust, A/D yaw, up/down pitch, Q/E roll, space brake.
  - **2D**: top-down view, ships held on the plane. W/S thrust, A/D turn, space brake.
  - Positions are integer cells plus millimetre fixed point, so you can fly arbitrarily far without jitter.
- **Laws panel (right):** presets (realistic space, arcade 2D, platformer, zero gravity) and dials for physics model, gravity, speed limit, time scale, drag and momentum. The hard laws (no NaN, speed limit, energy cap, world range) are always enforced, and the panel counts every correction.
- **Universe (left):** `+` adds a child world carved out of its parent's budget, `x` deletes a world and everything inside it and returns the budget. Children inherit their parent's laws and can't exceed its speed limit. Keep nesting and the budget runs out gracefully.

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
| `crates/gm_app` | The app (eframe/egui for now) |
| `tools/lockcheck` | Blocks AI edits to protected files |
| `scripts/` | `setup.ps1`, `check.ps1`, `get-references.ps1`, git hooks |
| `docs/` | The plan, all Gemini prompts, `NEXT.md`, `REFERENCES.md` |

## Continuing with the plan

Read `docs/NEXT.md`: it lists which plan prompts the starter already covers and gives the first ones to run. After every prompt run `.\scripts\check.ps1`. `.\scripts\get-references.ps1` fetches the reference code (Bevy ECS, Godot servers, Quake III netcode, rapier, egui examples) as sparse clones for reading.

# References

Fetch the code ones with `.\scripts\get-references.ps1` (sparse clones into `references/`, git-ignored).
These are for learning. Libraries the engine actually uses are listed in the root `Cargo.toml`.
**Never copy GPL code into this repo.**

| Reference | Read it for | License |
|---|---|---|
| Bevy `crates/bevy_ecs` | Parallel system scheduling, keeping simulation separate from rendering (phase 3) | MIT / Apache 2.0 |
| Godot `servers/`, `core/templates` | Decoupled render, physics and audio services; containers and allocators | MIT |
| Quake III Arena `code/qcommon`, `code/server`, `code/client` | Client/server split, snapshot delta compression, game loop (phase 7) | GPL: read only |
| rapier `src/geometry`, `src/dynamics` | Broadphase and solver structure before phase 5 | Apache 2.0 |
| egui `examples` | Panels and widgets for the editor | MIT / Apache 2.0 |
| Glenn Fiedler, "Fix Your Timestep" and "Networked Physics" | Fixed tick, interpolation, snapshot compression | Articles |
| EnTT, raylib, Jolt Physics, Box2D, Dear ImGui | Background reading | MIT / zlib |

## Data and assets
| Source | Use | License |
|---|---|---|
| Kenney kits (kenney.nl) | Starter assets into `assets/third_party/kenney` | CC0 |
| OpenStreetMap extracts | Layout training data, real-world maps | ODbL, attribution |
| USGS 3DEP, SRTM, Copernicus DEM | Terrain training data | Public domain / attribution |
| TrenchBroom | Level editor for hand-made maps (external tool) | GPL, not linked |

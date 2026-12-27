# Topplestone

A voxel world in which everything can be broken, falls, and can be built with again.
Written in Rust with Bevy (window and drawing) and rapier (falling pieces).

**State: the game can be played.** Tests and automatic players walk around the smallest planet, raise all six Hearts on the small and the large one, make tools
and get through a night, but without a window. Nobody has yet said how much fun it is.

- **A small round planet** (407 m across, 204 m in the browser) that you can walk around, dig through and see from space. It has six lands
  with a different Topplestone each. The flat island of the first version is the other kind of world.
- **Two ways to play.** Free building: everything is there and nothing hurts. Adventure: collect, make tools, eat, build a
  shelter for the night, tame creatures. One can change between them at any time, and neither locks building.
- **Six Hearts.** Topple a stone, carry its Heart home, raise it on a tower, ring the bell. Each Heart gives a power.
- **Machines** from hinges, axles, winches, ropes, wheels and wires; whole mills, cranes, gates and carts; and a copier for
  what you built.
- **Mods** as folders with text files, and with scripts that run in a closed box. How to make one: [MODDING.md](MODDING.md). The page "Mods" switches scripts on and off.
- Everything one sees can be broken: ground, houses, creatures of stone, machines.

## Play

In the browser: https://lukascs.github.io/topplestone/ (needs WebGPU, a keyboard and a mouse; tested in Chrome only; cannot save).

On Windows, from the source:

```powershell
$env:CARGO_TARGET_DIR = "$PWD/target/bevy"; cargo run --release --locked -p tp_game
```

At the title: *Adventure* or *Free building*, *Another planet*, *Flat island* or *Round planet*, *Mods*, *Options*, *Keys*.

`F1` shows all keys. The most important ones: `1` to `8` choose, left and right mouse button use, `E` opens, `Tab` shows materials,
machines or the bag, `G` uses the power of a Heart, `F5` saves, `F9` loads. Saves of the first version still open. Saves go to `saves/` and the options to `settings.toml`, next to the program or, when started like
above, in this folder. Changes in `packs/` are taken over while the game runs.

## Crates

| Crate | Does | May use |
|---|---|---|
| `tp_core` | voxels, materials, rays, edits, random numbers, shapes, doors | no engine |
| `tp_break` | what comes loose, blasts, impact damage | `tp_core` |
| `tp_cells` | sand, water, sea, fire | `tp_core` |
| `tp_physics` | falling bodies, landing, walking | `tp_core`, rapier3d |
| `tp_data` | reads data packs | `tp_core`, toml |
| `tp_worldgen` | makes the planet and the island | `tp_core`, `tp_data` |
| `tp_adventure` | bag, tools, recipes, health, night, taming | `tp_core`, `tp_data` |
| `tp_contraption` | hinges, ropes, carts, stamps | `tp_core`, `tp_physics` |
| `tp_script` | runs the scripts of mods, and the tool `tp_mod` | `tp_core`, wasmi |
| `tp_beasts` | creatures | `tp_core`, `tp_data` |
| `tp_save` | save files | `tp_core`, postcard, lz4_flex |
| `tp_sound` | makes sounds from numbers | nothing |
| `tp_sim` | the whole game without a window | all above except `tp_sound` |
| `tp_render` | raymarched drawing, crumbs, pictures without a window | `tp_core`, Bevy |
| `tp_game` | the program | everything |

## Rules that hold everywhere

- `Vec3` is metres, `IVec3` is whole voxels (or leaves, bricks, chunks). A voxel is 0.25 m. On the planet the middle of the planet is
  `Vec3::ZERO`, and voxels are addresses: only `WorldInfo` (`grid.info()`) turns one into the other and knows the neighbours.
- The pose of a moving grid is the place of its corner plus the turn around that corner.
- Down is never assumed. Ask `VoxelGrid::down_at` or `down_at`.
- The world changes only through `Edits`. Random numbers come only from `hash01`.
- Material numbers can differ between runs. Files store names.
- Tests take materials and small worlds from `tp_core::testkit`.

## Commands

Each crate without Bevy has its own build folder, so nobody waits for others.
In PowerShell, from this folder, with the name of the crate:

```powershell
$env:CARGO_TARGET_DIR = "$PWD/target/tp_break"; cargo test --locked -p tp_break
$env:CARGO_TARGET_DIR = "$PWD/target/tp_break"; cargo check --locked -p tp_break --all-targets
```

The whole game without a window: plays a round, and measures the speed.

```powershell
$env:CARGO_TARGET_DIR = "$PWD/target/tp_sim"
cargo run --release --locked -p tp_sim --example play -- 1 small
cargo run --release --locked -p tp_sim --example bench
cargo run --release --locked -p tp_sim --example hearts -- 1 big 3   # all six Hearts, and the slowest steps of three equal runs
```

`tp_render` and `tp_game` share one folder:

```powershell
$env:CARGO_TARGET_DIR = "$PWD/target/bevy"; cargo build --locked -p tp_render
```

Pictures without a window: one scene, all eight scenes, or all screens of the game. The program checks the colours of the
scenes against the world and ends with an error if they do not fit. It also prints the time of the graphics card.

```powershell
$env:CARGO_TARGET_DIR = "$PWD/target/bevy"
cargo run --locked -p tp_game -- --shot start target/pictures/start.png
cargo run --locked -p tp_game -- --shot all target/pictures
cargo run --locked -p tp_game -- --shot ui_all target/pictures
cargo run --locked -p tp_game -- --shot planet_all target/pictures                     # planet, adventure, machines, mods
cargo run --release --locked -p tp_game -- --shot all target/pictures full 2560x1440   # the large island, larger pictures
```

Tests of the program. `screens` needs a graphics card, none of them opens a window:

```powershell
$env:CARGO_TARGET_DIR = "$PWD/target/bevy"; cargo test --locked -p tp_game
```

All tests without Bevy:

```powershell
$env:CARGO_TARGET_DIR = "$PWD/target/all"; cargo test --locked --workspace --exclude tp_game --exclude tp_render
```

Browser build (needs the target `wasm32-unknown-unknown` and `wasm-bindgen` 0.2.130):

```powershell
pwsh tools/build_web.ps1        # writes web/pkg and prints the packed size
pwsh tools/build_web.ps1 -Zip   # also packs web/ into target/topplestone-web.zip
```

The folder `web/` then works on any server that sends `.wasm` as `application/wasm`; all links are relative.

Check of the browser version: plays for some seconds in Chrome without a window and without sound, saves pictures to
`target/pictures/web`, prints how long the pictures took, and ends with an error if the page reports one. Needs Node.

```powershell
node tools/check_web.mjs
```

Windows build in one folder with the packs, the guide for mods and its tool `tp_mod`, and as a zip:

```powershell
pwsh tools/build_desktop.ps1    # writes target/topplestone-desktop and target/topplestone-desktop.zip
```

## Measured speed

Measured on 2026-12-27 on one laptop (RTX 5090 Laptop, Core Ultra 9 275HX) while other programs were running. No other
computer was tested. Steps are the fastest of three equal runs. The browser column of the simulation is the same code as
WebAssembly in Node 26, with the smaller limits of the browser version; pictures were measured in Chrome 159 without a window.

| Part | Windows | Limit | Browser | Limit |
|---|---|---|---|---|
| Graphics card, one picture of the large planet | 3.3 to 6.2 ms at 2560 x 1440 | 12 ms | not told by the browser | 12 ms |
| The same on the Intel chip of the laptop, small planet, 1280 x 720 | 15 to 19 ms: too slow for 60 pictures per second | - | - | - |
| Time between pictures | not measured in a window | 8.3 ms | 8.3 ms at 1600 x 900 | 16.7 ms |
| Simulation step on the island, average | 0.01 ms | 1.5 ms | 0.01 ms * | 4 ms |
| Simulation step on the planet, average (day or night, free or adventure) | 0.11 ms, worst 0.8 ms | 1.5 ms | not measured | 4 ms |
| Windmill, crane and cart together, average | 0.10 ms, worst 1.0 ms | 1.5 ms | not measured | - |
| Worst step while the tower of the island falls | 4.7 to 5.1 ms | 10 ms | 8.8 to 10.1 ms * | 25 ms |
| Worst step while all six Hearts are raised, small and large planet | 11 to 12 ms (a few steps, while a script digs 60 blocks per second) | 10 ms: a little too slow | not measured | 25 ms |
| 64 bodies of 500 voxels fall (browser 24), average | 0.3 ms | 8 ms | 0.6 ms * | 8 ms |
| Whole step with pick bites, worst | 1.5 ms | 2.5 ms | 2.4 ms * | 7 ms |
| Whole step with one blast jar, worst | 1.6 ms | 7.5 ms | 2.8 ms * | 19 ms |
| Whole step with fire, sand and water at their limits, average | 1.5 ms | 4.5 ms | 0.6 ms * | 8 ms |
| New island | 0.05 s small, 0.16 s large | 2 s | 0.32 s small * | 8 s |
| New planet | 1.2 s small, 4.6 s large, behind the page "Making the planet" | - | part of the last row | - |
| Memory of the program | not measured again | 1 GB | 263 MB, without the browser | 500 MB |
| Size of the browser version, packed | - | - | 9.58 MB | 15 MB |
| First visit in the browser, until the title is there | - | - | 23 to 25 s, most of it for preparing the shaders | - |

`*` = measured on 2026-12-26 with the first version, not measured again.

`--locked` keeps `Cargo.lock` as it is. If a command says that the lock file must change,
a dependency was added: that is a change of the foundation.

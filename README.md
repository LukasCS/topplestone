# Topplestone

A voxel world in which everything can be broken, falls, and can be built with again.
Written in Rust with Bevy (window and drawing) and rapier (falling pieces).

**State: the game can be played.** Title, seven tools, building with preview, fire, water, creatures, the goal, saving
and the browser version are there. Tests play the whole round with keys and mouse, but without a window.

## Play

In the browser: https://lukascs.github.io/topplestone/ (needs WebGPU, a keyboard and a mouse; tested in Chrome only; cannot save).

On Windows, from the source:

```powershell
$env:CARGO_TARGET_DIR = "$PWD/target/bevy"; cargo run --release --locked -p tp_game
```

`F1` shows all keys. Saves go to `saves/` and the options to `settings.toml`, next to the program or, when started like
above, in this folder. Changes in `packs/` are taken over while the game runs.

## Crates

| Crate | Does | May use |
|---|---|---|
| `tp_core` | voxels, materials, rays, edits, random numbers, shapes, doors | no engine |
| `tp_break` | what comes loose, blasts, impact damage | `tp_core` |
| `tp_cells` | sand, water, sea, fire | `tp_core` |
| `tp_physics` | falling bodies, landing, walking | `tp_core`, rapier3d |
| `tp_data` | reads data packs | `tp_core`, toml |
| `tp_worldgen` | makes the island | `tp_core`, `tp_data` |
| `tp_beasts` | creatures | `tp_core`, `tp_data` |
| `tp_save` | save files | `tp_core`, postcard, lz4_flex |
| `tp_sound` | makes sounds from numbers | nothing |
| `tp_sim` | the whole game without a window | all above except `tp_sound` |
| `tp_render` | raymarched drawing, crumbs, pictures without a window | `tp_core`, Bevy |
| `tp_game` | the program | everything |

## Rules that hold everywhere

- `Vec3` is metres, `IVec3` is whole voxels (or leaves, bricks, chunks). A voxel is 0.25 m.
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

Windows build in one folder with the packs, and as a zip:

```powershell
pwsh tools/build_desktop.ps1    # writes target/topplestone-desktop and target/topplestone-desktop.zip
```

## Measured speed

Measured on 2026-12-26 on one laptop (RTX 5090 Laptop, Core Ultra 9 275HX) while other programs were running. No other
computer was tested. Steps are the fastest of three equal runs. The browser column of the simulation is the same code as
WebAssembly in Node 26, with the smaller limits of the browser version; pictures were measured in Chrome 159 without a window.

| Part | Windows | Limit | Browser | Limit |
|---|---|---|---|---|
| Graphics card, one picture | 1.9 to 6.3 ms at 2560 x 1440 | 12 ms | not told by the browser | 12 ms |
| Time between pictures | not measured in a window | 8.3 ms | 8.3 ms at 1600 x 900 | 16.7 ms |
| Simulation step, average | 0.01 ms | 1.5 ms | 0.01 ms | 4 ms |
| Worst step while the tower falls | 7 to 18 ms, depends on the island and on what else is running | 10 ms | 8.8 to 10.1 ms | 25 ms |
| 64 bodies of 500 voxels fall (browser 24), average | 0.4 ms | 8 ms | 0.6 ms | 8 ms |
| Whole step with pick bites, worst | 1.7 ms | 2.5 ms | 2.4 ms | 7 ms |
| Whole step with one blast jar, worst | 1.5 ms | 7.5 ms | 2.8 ms | 19 ms |
| Whole step with fire, sand and water at their limits, average | 1.3 ms | 4.5 ms | 0.6 ms | 8 ms |
| New world | 0.06 s small, 0.22 s large | 2 s | 0.32 s small | 8 s |
| Memory | 0.6 GB while drawing the large island at 2560 x 1440 | 1 GB | 131 MB for the program, without the browser | 500 MB |
| Video memory for voxels | 62 MiB, one buffer of a fixed size | 60 MiB | the same | 60 MiB |
| First visit in the browser, until the title is there | - | - | 8 to 16 s, most of it for preparing the shaders | - |

`--locked` keeps `Cargo.lock` as it is. If a command says that the lock file must change,
a dependency was added: that is a change of the foundation.

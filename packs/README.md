# Packs

A mod is a folder in `packs/`. The base game is `core` and has no special rights: everything
it does, a mod can do. `frostwood` is a complete example to copy.

| File | Contents |
|---|---|
| `pack.toml` | `id`, `name`, `version`, `game`, `needs` |
| `materials.toml` | `[[material]]` entries |
| `items.toml` | `[[item]]` entries: throwable things and their effects |
| `prefabs/*.toml` | one shape per file, made of boxes, balls, cylinders and cones |
| `world.toml` | `[[scatter]]` entries: what is spread over a new island |
| `creatures/*.toml` | one creature per file: body parts and behaviour numbers |
| `machines/*.machine` | parts, ropes and wires of a prefab, so that it moves. Examples: `contraptions/` |
| `*.adv` | tools, food, recipes, stations and creatures of the adventure. See `adventure/README.md` |
| `script.wasm` | a small program that reacts to the game. See below |

## Names

Names are `pack:name`. Inside your own pack the short name is enough; to use something of
another pack write it in full, for example `core:stone`. Only small letters, digits and `_`.

## Load order and patches

A pack loads after the packs in its `needs`, then by name. `[[patch]]` changes an entry of any
pack: give `target` and the fields to change. Works in `materials.toml`, `items.toml` and
`creatures/*.toml`. For bedrock, sea, water, rubble and heart only colours, glow and sound
can change.

## Mistakes

A mistake never stops the game. The broken entry is skipped and the message names file, line
and reason. On desktop the game reloads changed files by itself. Changed materials work at
once; changed shapes and `world.toml` count for the next new world.

## Scripts

A pack can bring a script. It hears what happens in the game and changes the world, but it cannot open files or use
the network, and the game stops it when it takes too much time. A script can be switched off on the page "Mods" of
the game. How to write one: `MODDING.md` beside the game (also in the first folder of the source). `scripted_example` is a
complete example.

## Fields

**Material:** `key`, `color_a`, `density` (kg per cubic metre), `toughness` (0 to 65534 or
`"never"`) and `reach` (metres it can hang out sideways) are needed. Optional: `kind`
(`"solid"` or `"grain"`), `color_b`, `grip` (1 to 16, default 4), `glow` (0 to 1),
`see_through`, `sound` (`stone`, `wood`, `soft`, `glass`, `metal`),
`burn = { seconds, catch, leaves }`.

**Item:** `key`, `name`, `kind = "thrown"`, `fuse` (seconds), and `[item.effect]` with `shape =
"ball"`, `radius` (metres), `power`, `sets_fire`, `puts_out_fire`,
`convert = [{ from, to }]`.

**Prefab:** `anchor` and `[[box]]` (`min`, `size`), `[[ball]]` (`center`, `radius`),
`[[cylinder]]` / `[[cone]]` (`center` of the bottom, `radius`, `height`). Each has `mat` and
optionally `only_empty`. Parts are applied in the order of the file; `mat = "core:air"` cuts a
hole. Numbers are voxels of 25 cm, y is up. At most 128 voxels on each edge.

**Scatter:** `prefab`, `per_hectare`, optionally `ground` (list of materials), `min_height`,
`max_height` (metres above the bottom of the world), `min_gap` (metres).

**Creature:** `key`, `name`, `voxel_m`, `width`, `height`, `mass`, `walk_speed`,
`charge_speed`, `charge_seconds`, `curl_seconds`, `dizzy_seconds`, `alert_radius`,
`ram_radius_voxels`, `ram_power`, and `[[part]]` entries with `name`, `joint` and shapes as in
a prefab. Numbers of parts are creature voxels, +z is the front, the middle of the feet is
`[0, 0, 0]`.

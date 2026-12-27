# The adventure pack

Everything about collecting, crafting, tools, health, food, night and the four new creatures is
in these files. You can change any number with a text editor. The program part is the crate
`crates/tp_adventure`.

Free building does not use any of this: there everything is unlimited and nothing hurts.

| File | What is in it |
|---|---|
| `pack.adv` | Name of the pack and the packs it needs |
| `rules.adv` | Single numbers: health, falling, hunger, day and night, bag, tools, fights |
| `items.adv` | Things in the bag, groups of materials, and what falls out of materials |
| `tools.adv` | Tools and weapons |
| `recipes.adv` | Stations (crafting table, fire, kiln, bed, chest) and recipes |
| `beasts.adv` | Creatures: numbers and behaviour |
| `bodies/*.adv` | Shapes of the creatures and the cart, written like `creatures/*.toml` in `packs/core` |

## Why the files end in .adv

They are ordinary TOML files. The older pack reader (`tp_data`) reads every `.toml` file and
reports entries that it does not know. With another ending both readers can live in one folder.
Any pack may carry `.adv` files. It does not matter which entry is in which file.

## Names and amounts

- `"torch"` is a thing of the same pack, `"core:stone"` a thing or material of another pack.
- `"#wood"` is a group: any member will do.
- Materials are counted in blocks of one metre: `"core:stone" = 0.5` is half a block, 32 voxels.
  Things are counted in pieces.

## Entries

**`[[item]]`**: `key`, `name`, `text`, `stack` (pieces in one place of the bag). It may have
`food = { fills, heals, seconds }`, `light = { radius, seconds }` (a torch),
`guard = { share, lasts }` (a shield), `plant = { prefab, minutes, ground, room }` (a seed),
`places` (what it puts into the world).

**`[[tool]]`**: `key`, `name`, `kind` (`hand`, `pick`, `axe`, `spade`, `hammer`, `spear`, `sling`),
`tier`, `power`, `radius`, `rate`, `reach`, `uses` (0 = never blunt), `good_on`, `hurt`, `push`,
`repair` and `improve` (what it costs), `shot = { ammo, amount, speed, gravity }`.
A voxel breaks when the powers of the last blows on one place add up to more than its toughness.
A blunt tool is weak, not lost. Repairing costs only as much as is worn.

**`[[station]]`**: `key`, `name`, `text`, `boxes` (voxels of 25 cm; the middle of the foot is 0),
`light` (metres), `slots` (a chest), `bed`, `works_at` (share of the voxels that must be there).
Stations stand in the world as voxels. They break like everything else.

**`[[recipe]]`**: `key`, `makes`, `amount`, `needs`, `station` (none = in the hands), `seconds`.
A player sees a recipe when he has had everything that it needs in his bag once.

**`[[group]]`**: `key`, `name`, `any` (list of names).

**`[[loot]]`**: `key`, `from`, `gives`, `per_block` (pieces for one block, on average, exact over time).

**`[[beast]]`**: `key`, `name`, `text`, `behaviour`, `width`, `height`, `speed`, `run_speed`,
`health`, `hurt`, `steady` (share of a push that it does not feel), `blow_power`, `blow_radius`, `drops`.
The behaviours:

| `behaviour` | What it does | Its own numbers |
|---|---|---|
| `nester` | Nests on the highest point that a player built. Leaves a gift each morning. | `min_height`, `nest`, `gift` |
| `hill` | Walks slowly by day, goes around houses and water, lies down at night, grows back. | |
| `night` | Comes at night, keeps away from light, turns to stone in it, breaks weak walls when a player is behind them. It never touches empty houses. | `fears_light`, `stone_seconds` |
| `hauler` | Learns to trust by food, follows, pulls a cart. | `likes`, `trust_per_food`, `strength` |

**`[[harm]]`**: `key`, `hurt`, `push`: damage by things that have no blow of their own.

**`[[patch]]`** changes something of another pack. Only the lines that are there change:

```toml
[[patch]]
target = "adventure:stone_pick"
power = 30
```

A thing and its recipe often have the same name. The thing is meant; write `what = "recipe"` for
the recipe. A patch with a mistake changes nothing.

**Sections** such as `[health]` or `[night]` may stand in any pack. A line there replaces the number.

A mistake never stops the game. The entry is left out, and the game shows file, line and reason.

## Example: a new food

`packs/my_pack/pack.adv`:

```toml
id = "my_pack"
needs = ["adventure"]
```

`packs/my_pack/cake.adv`:

```toml
[[item]]
key = "cake"
name = "Cake"
food = { fills = 80, heals = 30, seconds = 10 }

[[recipe]]
key = "cake"
makes = "cake"
needs = { "adventure:egg" = 2, "adventure:berry" = 5 }
station = "adventure:campfire"
seconds = 10
```

## Names of the sounds

The rules send these names together with a place. A name without a sound is silent.

| Name | When |
|---|---|
| `crownwing_song`, `crownwing_alarm` | The nest is ready or a gift is there; the bird is frightened |
| `ambleknoll_step`, `ambleknoll_rest`, `ambleknoll_wake`, `ambleknoll_sulk` | The walking hill |
| `gloamer_near` | One has come, somewhere in the dark |
| `gloamer_come`, `gloamer_wind`, `gloamer_blow` | It runs at the player; it lifts its arms; it strikes |
| `gloamer_stone`, `gloamer_wake`, `gloamer_dig` | It turns to stone; it wakes up; it digs itself in |
| `shell_hit`, `beast_hurt`, `beast_beaten` | A blow on a shell; on something soft; the last blow |
| `made` | Something is ready |
| `sling`, `throw`, `shot_hit` | Shots |

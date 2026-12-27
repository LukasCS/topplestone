# Making mods for Topplestone

A mod is a folder in `packs/`. There are two kinds of things in it:

1. **Data**: text files that add materials, items, shapes, creatures and what grows where. You need only a text editor.
   `packs/README.md` lists every file and every field. `packs/frostwood` is an example with data only.
2. **A script**: a small program that reacts to the game. It hears what happens and changes the world.
   `packs/scripted_example` is an example with data and a script: beans that grow into beanstalks.

A mod can have both, or only one of them. The base game itself is the pack `core` and has no special rights.

This guide begins with your first script. After that comes everything a script can do, then models from MagicaVoxel, then
help when something does not work. The last part is for people who use another language than Rust.

---

## 1. Your first script, in ten minutes

### What you need

- The game, with its folder `packs`.
- The tool `tp_mod`. If you have the source code of the game, build it with
  `cargo build --release -p tp_script --bin tp_mod`. In the commands below, write the path of `tp_mod` on your computer.
- Rust, a free programming language: https://rustup.rs. After installing it, type this once:

```
rustup target add wasm32-unknown-unknown
```

### Make a pack

Go into the folder of the game and type:

```
tp_mod new packs/my_mod
```

The name of the folder is also the name of the mod. Use small letters, digits and `_`. You get this:

| File | What it is |
|---|---|
| `pack.toml` | name and version of your mod |
| `script/script.rs` | your script. This is the file you change |
| `script/topplestone.rs` | the script kit: the words your script can use. Leave it as it is |
| `script/build.ps1`, `script/build.sh` | turns your script into `script.wasm`, the file that the game reads |

### Build it and try it

On Windows, in PowerShell:

```
packs/my_mod/script/build.ps1
```

If Windows does not allow the script, type `powershell -ExecutionPolicy Bypass -File packs/my_mod/script/build.ps1`.
On Linux or macOS type `sh packs/my_mod/script/build.sh`.

Now try it without the game, in a small practice world:

```
tp_mod try packs/my_mod --picture picture.png
```

It prints everything your script did, how much time it needed, and draws a picture of the practice world at the end.

Then start the game. Your mod is in the list of mods. **You can leave the game open while you work:** when `script.wasm`
changes, the game starts the new version by itself.

### Your own script

Put this into `script/script.rs`. It builds a small tower of lamps wherever a blast jar goes off:

```rust
mod topplestone;
use topplestone::*;

#[derive(Default)]
struct LampTowers {
    towers: u32,
}

start_mod!(LampTowers);

impl Mod for LampTowers {
    fn on_item_used(&mut self, used: &ItemUsed) {
        if used.item != "core:blast_jar" {
            return;
        }
        // Find the ground below, at most 10 metres.
        let Some(ground) = ground_below(used.at, 10.0) else { return };
        // A frame says where up, side and front are at this place.
        let place = frame(ground.at + ground.normal * 0.2);
        fill_box(&place, [2, 12, 2], mat("core:stone"));
        fill_box(&place.moved(0, 12, 0), [2, 2, 2], mat("core:lamp"));
        self.towers += 1;
        show_text(&format!("Tower number {}", self.towers));
    }
}
```

What the parts mean:

- `struct LampTowers` is what your script remembers. Give it any name and any fields.
- `start_mod!(LampTowers);` tells the game which one is your script. It stands in the file once.
- `impl Mod for LampTowers` has one function for every event you want to hear. Write only the ones you need.

---

## 2. Five rules that save you time

1. **Places are metres, voxels are 25 cm.** `VOXEL` is 0.25.
2. **There is no fixed "up".** On the planet, up is a different direction at every place. Never write "y + 1".
   Use `up(place)`, or take a `frame(place)` and count voxels in it. Then your mod works everywhere.
3. **Changes come after the event.** `fill_ball` puts an order on a list. The game does all orders when your function is
   done. If you look at the same place in the same event, you still see the old world. In the next tick you see the new one.
4. **Your script is not saved, its values are.** After loading a world your script starts from nothing. Keep important
   numbers with `set_value("score", 5.0)` and get them back with `value("score")`.
5. **Ask for materials once.** Call `mat("core:stone")` in `on_start` and keep the answer.

### Frames

A frame is a corner with three directions. `frame(place)` gives you one that lies on the voxels at this place.
Voxel `(x, y, z)` of a frame is x voxels to the side, y voxels **up** and z voxels to the front.

```
let f = frame(place);
f.moved(-2, 0, -2)       // the same frame, two voxels back on both sides: good for things with a middle
f.middle(0, 10, 0)       // the place 10 voxels above, in metres
f.turned()               // turned by a quarter
```

On the round planet a box can lie across the voxel grid. The game then fills every voxel whose middle is in the box. So
nothing has holes, but the edges have small steps, and a single voxel of your box can be missing or double when you read
it again. Do not depend on one single voxel. Look at `Stalk::grow` in the example: it counts several voxels.

---

## 3. Events: what your script can hear

| Function | When |
|---|---|
| `on_start(fresh)` | once at the start. `fresh` is false when the world was loaded |
| `on_tick(dt, age)` | 20 times per second. `age` is the age of the world in seconds |
| `on_voxels_changed(change)` | voxels were broken, placed, burnt or converted. `change.lost(mat)` and `change.gained(mat)` count them, `change.who` tells who did it |
| `on_piece_loose(piece)` | a piece came loose and begins to fall |
| `on_piece_landed(piece, energy)` | a piece hit the ground. `piece.count(mat)` counts its voxels |
| `on_item_used(used)` | a thrown item went off. `used.item` is its full name, `used.at` the place |
| `on_creature_near(creature, distance)` | a creature came near the player |
| `on_heart_raised(at, height)` | a Heart was raised |
| `on_voxel_used(at, normal, mat)` | the player pressed "use" on a voxel. So everything can become a switch |

Your own actions also make events. In `on_voxels_changed` look at `change.who`: if it is `Who::Script`, it was you or
another mod. Without this check a script can answer itself for ever.

---

## 4. Questions: what your script can see

| Function | Answer |
|---|---|
| `mat("core:stone")` | the number of a material. For your own pack the short name is enough: `mat("stalk")` |
| `mat_name(mat)` | the full name |
| `mat_at(place)` | the material at a place |
| `read_box(&frame, [x, y, z])` | a whole box at once. Use it for more than about five voxels: it is much faster |
| `ground_below(place, max)` | the ground under a place |
| `ray(from, direction, max)` | the first solid voxel along a line, at most 64 m |
| `up(place)`, `down(place)` | directions with length 1 |
| `frame(place)` | a frame for building |
| `player()` | feet, eyes and view of the player |
| `creatures(place, radius)` | creatures around a place, the nearest first |
| `value("score")`, `value("other_pack:score")` | a saved number, also of another mod |
| `random()`, `random_between(1.0, 6.0)` | a random number. The same world gives the same numbers |

There is no clock, no file and no network. This is on purpose: a player can try any mod without danger.

---

## 5. Actions: what your script can do

| Function | What it does |
|---|---|
| `fill_ball(place, radius, mat)`, `fill_box(&frame, [x, y, z], mat)`, `fill_cylinder(base, up, radius, height, mat)` | fills a shape. `Mat::AIR` digs a hole |
| `convert_ball(place, radius, from, to)`, `convert_box`, `convert_cylinder` | changes only one material. `from = Mat::AIR` fills only empty places |
| `paint(&cells)` | writes a box in which every voxel is different. `Mat::KEEP` leaves a voxel as it is |
| `place_prefab("house", &frame)`, `drop_prefab("house", &frame)` | builds a shape from `prefabs/`, or lets it fall as one piece |
| `spawn_piece(&cells, speed)` | a new loose piece that flies and falls |
| `explode(place, radius, power)`, `explode_with_fire` | breaks everything weaker than `power`. Dirt is 10, wood 30, stone 60, iron 120 |
| `ignite(place, radius)`, `put_out_fire(place, radius)` | fire |
| `push(place, radius, speed)` | throws loose pieces, creatures and the player |
| `spawn_creature("core:tumbleback", place)` | a new creature |
| `play_sound("core:bell", place, loudness)` | a sound. Loudness from 0 to 1 |
| `show_text("Hello")` | a message on the screen |
| `show_sign("Hello", place, seconds)` | a text in the world |
| `set_value("score", 5.0)` | keeps a number in the saved world |
| `log("I am here")` | a line for you, to look for mistakes |

The game follows its own rules when it does this. What you undermine will fall. Bedrock and Hearts do not break.

Some sounds of the game: `core:blast`, `core:splash`, `core:bell`, `core:chord`, `core:heart_ping`, `core:creak`,
`core:bonk`, `core:click`. For the five sound groups of materials (`stone`, `wood`, `soft`, `glass`, `metal`):
`core:hit_stone`, `core:place_wood`, `core:crack_wood`, `core:thud_stone` and so on.

### Boxes with different voxels

```
let mut cells = Cells::new(frame(place), [3, 1, 3]);   // changes nothing yet
cells.set(1, 0, 1, mat("core:lamp"));                  // the middle
paint(&cells);

if let Some(old) = read_box(&f, [8, 8, 8]) {           // copy a box to another place
    paint(&Cells { frame: other_place, ..old });
}
```

---

## 6. Limits

A script can never stop or slow down the game. These are the limits of one mod in one tick (a twentieth of a second):

| What | Limit |
|---|---|
| Work | 1,500,000 work units, in the browser 400,000; about one for each simple step. The first tick after a start has ten times as much |
| Memory | 16 MB, for the whole time |
| Voxels to read | 65,536 |
| Voxels to write | 65,536 |
| Actions of all kinds | 256 |
| Explosions and fires | 4, at most 8 m wide to each side |
| New creatures | 2 |
| New pieces and prefabs | 8 |
| Sounds | 16 |
| Texts | 4, with 200 letters |
| Saved values | 256 for each mod |
| Size of `script.wasm` | 2 MB |

When more than four mods with scripts run, they share the work of four.

**What happens at a limit?** Actions over a limit are ignored, the function gives `false`, and you get one message. If an
event needs more work than one tick has, it goes on in the next tick. Nothing is lost. If that happens three times within
a minute, the mod is paused, and the player reads why. He can switch it on again in the list of mods.

`tp_mod try` works with the limits of the browser and prints how much of its work units your script used. What runs there
runs everywhere. Good ways to need less:

- Do not do everything in every tick: `if self.ticks % 20 == 0 { ... }` is once per second.
- Do large work in slices. The beanstalk grows by one layer at a time.
- One `read_box` instead of many `mat_at`.

---

## 7. When something does not work

Messages appear in the list of mods and in `tp_mod try`.

| Message | What to do |
|---|---|
| `there is no material "my_mod:stone"` | Without a pack name your own pack is meant. Write `core:stone` |
| `it stopped with a mistake: script.rs line 42: ...` | Your script had a panic at this line, for example an index outside of a list. The mod starts again when you build it anew |
| `it needed too much time 3 times and was paused` | See the end of chapter 6. Often it is a loop without an end |
| `more than ... in one tick; the rest is ignored` | Do it in several ticks |
| `an action was not understood` | A number was infinite or not a number, or a size was 0. Often a division by zero |
| `it needs "fd_write" from "wasi_snapshot_preview1"` | It was built for the wrong target. Use `wasm32-unknown-unknown`, as in `build.ps1` |
| `made for script interface 2, this game has 1` | The mod is newer than the game. Update the game |
| nothing happens at all | Is `script.wasm` directly in the pack folder, next to `pack.toml`? Did the build end without an error? Write `log("here")` into your function |

If an event ends with a mistake, none of its actions happen.

---

## 8. Models from MagicaVoxel

[MagicaVoxel](https://ephtracy.github.io/) is a free program for drawing voxel models. The tool turns a `.vox` file into a
prefab and materials of your pack:

```
tp_mod vox castle.vox packs/my_mod --colors 12 --picture castle.png
```

| Option | What it does |
|---|---|
| `--name tower` | name of the prefab. Without it: the name of the file |
| `--colors 12` | makes up to 12 new materials; similar colours are put together. Without it: 16 |
| `--core` | uses the most similar materials of the base game instead. Then wood burns and stone is heavy |
| `--picture castle.png` | draws the model as it was read |

You find the shape in `prefabs/castle.toml` and the new materials at the end of `materials.toml`. Open that file and give
each material its character: how heavy, how tough, how far it can hang out. All start as a middle-hard stone.

- One voxel of the model is one voxel of the world: 25 cm. A model that is 40 high becomes 10 m high.
- Several objects, turned objects and hidden layers work. From an animation you get the first picture.
- Glass and glowing colours are kept.
- Models over 128 voxels become several files. Place all of them at the same point. The largest size is 256.
- The game has 256 materials for all mods together. Be careful with `--colors`.

Then let it stand somewhere, with `world.toml`:

```toml
[[scatter]]
prefab = "castle"
per_hectare = 0.5
```

or with a script: `place_prefab("castle", &frame(place));`

---

## 9. Other languages than Rust

Everything that builds to WASM works, if it needs no files and no system. This chapter has all details. You do not need it
for Rust: there `topplestone.rs` does this work.

### The file

`script.wasm` is a WASM module (up to version 2 of the standard, without 64 bit memory and SIMD). It **exports**:

| Name | What |
|---|---|
| `memory` | its memory |
| `tp_version() -> i32` | the version of the interface it was made for: 1 |
| `tp_event(kind: i32, bytes: i32)` | is called for every event. `bytes` is the length of the event |

It can **import** these five functions from the module `topplestone`, and nothing else:

| Name | What |
|---|---|
| `event_read(to, room) -> i32` | copies the bytes of the event into your memory. Gives their number |
| `act(from, len) -> i32` | asks for an action. 0 = accepted, -1 = not understood, -2 = over a limit, -3 = unknown material or not yours |
| `ask(from, len, to, room) -> i32` | asks a question. Gives the length of the answer, or -1 to -3 as above, or -4 = no room for the answer |
| `log(level, from, len)` | a line of text (UTF-8). Level 0 = info, 1 = warning, 2 = problem, 3 = the reason why you will stop now |
| `random() -> i32` | 32 random bits |

All parameters are `i32`. An address outside of your memory stops the script.

### How the bytes are written

The fields stand one after the other, without gaps, the lowest byte first.

| Word | Bytes |
|---|---|
| u8, u16, u32, u64 | whole numbers with 1, 2, 4, 8 bytes |
| f32, f64 | numbers with 4 and 8 bytes |
| place | three f32: x, y, z |
| text | u16 length, then the letters in UTF-8 |
| mat | u16. 0 = air, 65535 = "leave it" or "any" |
| frame | four places: corner, side, up, front |
| size | three u32: side, up, front. 1 to 256 each |
| cells | frame, size, then one mat for each voxel: side first, then front, then up |
| piece | u32 id, place, speed as place, u32 voxels, u16 number of materials, and for each: mat, u32 voxels |
| creature | u32 id, place, text kind |

### Events

| Kind | Bytes |
|---|---|
| 0 start | u8 fresh, u64 seed of the world |
| 1 tick | f32 dt, f64 age |
| 2 voxels changed | place, f32 radius, u8 who (0 world, 1 player, 2 script), u16 number, and for each: mat old, mat new, u32 voxels |
| 3 piece loose | piece |
| 4 piece landed | piece, f32 energy |
| 5 item used | text item, place, direction as place |
| 6 creature near | creature, f32 distance |
| 7 Heart raised | place, f32 height |
| 8 voxel used | place, normal as place, mat |

Ignore kinds that you do not know: newer games can have more.

### Questions

The first byte is the number of the question.

| Question | Bytes after it | Answer |
|---|---|---|
| 0 material number | text | mat |
| 1 material name | mat | the letters, without a length |
| 2 frame | place | frame |
| 3 down | place | direction as place |
| 4 read box | frame, size | one mat for each voxel, in the order of cells |
| 5 ray | place, direction, f32 max | place, normal, mat; nothing if there is no hit |
| 6 player | - | feet, eyes, view; nothing if there is no player |
| 7 creatures | place, f32 radius | u16 number, then creatures |
| 8 value | text | f64; nothing if it does not exist |

### Actions

The first byte is the number of the action.

| Action | Bytes after it |
|---|---|
| 0 fill | shape, mat new, mat old (65535 = any). Shape: u8 0, place, f32 radius (ball); or u8 1, frame, size (box); or u8 2, place, up, f32 radius, f32 height (cylinder) |
| 1 paint | cells |
| 2 prefab | text name, frame, u8 loose |
| 3 explode | place, f32 radius, f32 power, u8 sets fire, u8 puts out fire |
| 4 ignite | place, f32 radius |
| 5 push | place, f32 radius, speed as place |
| 6 creature | text name, place |
| 7 piece | cells (65535 = empty), speed as place |
| 8 sound | text name, place, f32 loudness |
| 9 text | text, f32 seconds, u8 0 for the screen; or u8 1 and a place |
| 10 value | text name, f64 |

### The smallest script

This one is written in the text form of WASM. It shows "Hello" when the world starts:

```wat
(module
  (import "topplestone" "act" (func $act (param i32 i32) (result i32)))
  (memory (export "memory") 1)
  ;; action 9, a text with 5 letters, 4 seconds, for the screen
  (data (i32.const 0) "\09\05\00Hello\00\00\80\40\00")
  (func (export "tp_version") (result i32) (i32.const 1))
  (func (export "tp_event") (param $kind i32) (param $bytes i32)
    (if (i32.eqz (local.get $kind))
      (then (drop (call $act (i32.const 0) (i32.const 13)))))))
```

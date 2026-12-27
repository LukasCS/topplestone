# tp_contraption

Gates, windmills, cranes, wrecking balls and carts from the voxels that the player built, and
stamps: buildings that are copied, turned, mirrored and saved as files of a pack.

A part (hinge, axle, motor, wheel axle, clamp, winch, rail, bogie, switch) is a few ordinary
voxels and a record. Nothing moves until the part is used. Then the voxels that hang on it are
taken out of the world and become a body of `tp_physics`, held by a joint. A gate that is shut
again, and a machine that is parked, is ground again.

## For modders

A pack folder can hold two more kinds of files. Both are TOML.

- `machines/parts.machine`: the parts. See `pack/contraptions/machines/parts.machine`; each
  number is explained at the top. A mistake is reported with its line, and only that part is
  left out.
- `prefabs/<name>.toml` with `machines/<name>.machine`: a stamp. The first file is a normal
  prefab and works without the second one. The second one says where in it the parts, ropes and
  wires are.

`cargo run --release -p tp_contraption --example write_pack` writes the six example buildings
again from `tests/common/rigs.rs`.

## For the simulation

The order of calls is in `src/lib.rs`, and `tests/common/mod.rs` is a small simulation that does
all of it. Points that are easy to forget:

- `News::parked` holds voxels that became ground again. Everybody who reads edits needs them
  (drawing, physics, cells, network), only the break rules must not see them as an edit: they get
  `ReachMap::settle(world, mats, &news.parked.changes)`.
- `Site::edits` gets the voxels that were taken out. The break rules must see those.
- After a body was split: `Machines::body_split` with the new bodies and their corners.
- After loading: `Machines::set_defs`, then `Machines::renumber`.
- Bodies for which `Machines::keeps` is true are part of a machine and must not be cleaned up.
- Fire and tools reach ropes through `Machines::burn`, `Machines::rope_on_ray`, `Machines::cut`
  and `Machines::blast`.
- `Machines::blocks` gives the boxes to draw for ropes, small wheels and hinge voxels.

## Tests

`cargo test --release -p tp_contraption`. Pictures without a window:
`cargo run --release -p tp_contraption --example machine_pictures -- <folder>`.

# tp_sound

All sounds and all music of Topplestone. Everything is made in code: there is no recording in the
game. The crate needs nothing but the standard library, on the desktop and in the browser.

```
game ── wishes ──> Desk  ~~~~>  Stream ── samples, 44,100 per second, left and right ──> sound card
```

* `Desk` stays with the game. It never waits. "Play this here", "a tower fell", "it is night now".
* `Stream` goes to the sound card. It mixes up to 40 sounds and 24 loops, the air of the place and the
  music, and keeps the limits: no sample is higher than 0.84, and many blasts at once are pressed
  together. Loud effects push the music down for a moment.

## Joining it to the game

`glue/sounds.rs` is a finished replacement for `crates/tp_game/src/sounds.rs`. It keeps the names
that the game uses (`Cues`, `play`, `play_at`, `stuff`, `loop_gains`), so nothing else has to change.
It already tells the music about the title screen, pauses, caves, heights, falls, the silence before
the bell, the bell and the end of the quake. Other parts only fill in `Cues::told`:

| field | who knows it |
|---|---|
| `day` | the day clock: 0 at midnight, 1 at noon |
| `danger` | creatures that hunt the player: 0 to 1 |
| `hearts` | the number of raised Hearts, 0 to 6 |
| `climate` | the planet: `Some(Place::Snow)` and so on |
| `under_water` | the head of the player is in water |

For names, `Cues::play_name(name, loudness, place)` takes everything from the lists below. Use it for
`Event::Sound` of `tp_adventure` and for `play_sound` of mod scripts. `core:bell` and `bell` are the
same. An unknown name is silent and gives `false`.

Without this file the game still works as before: `samples`, `wav` and `Sound` are unchanged.

## What the music does

* Calm songs by day, one or two for each climate, others by night, in caves and high above the ground.
  Between two songs it is quiet for 20 to 45 seconds, and only the air of the place is heard.
* `Cue::Fall { size }`: drums and horns join the song that is playing, and a great chord in its
  harmony sounds at once. If nothing is playing, a large fall brings its own piece. Use
  `music::fall_size(voxels, metres)`.
* `Scene::hush`: the Heart lies high enough and the bell has not been rung. Music fades out in 1.4
  seconds, the birds are nearly silent, and it stays so.
* `Cue::Bell`: 20 seconds that climb, as long as the quake. `Cue::QuakeEnd { held }` starts "The Land
  Wakes", or with six Hearts the whole main tune, or a short sad piece.
* Every raised Heart adds instruments to the songs. Each Heart sings one phrase of the main tune.
* Sunrise and sunset have a short piece each. Fights have a song that starts within a second.
* `Desk::add_song(text)` takes songs from mods. The form is explained in `songs/README.md`.

## Sounds by id

Give the loudness 1 for the natural loudness of a sound: a footstep is already soft, a blast loud.
Loops are marked with °: call `Desk::hold` or `hold_at` in every picture as long as they last.

* For each material (`stone wood soft glass metal`): `hit_stone`, `place_stone`, `crack_stone`,
  `thud_stone`, `step_stone` and so on.
* World: `blast fire° splash creak bonk click stone_groan far_rumble ice_crack drip sand_flow°
  water_flow°`
* Hearts and bell: `bell chord heart_hum° heart_ping heart_set core_wakes quake° heart_song_1` to
  `heart_song_6`
* Bag and tools: `pick_up bag_open bag_close craft_work craft_done tool_better tool_worn tool_breaks
  light_torch torch_out`
* The player: `eat drink hunger hurt fall_hurt low_health° healed faint wake_up`
* Fights: `swing strike guard shield_breaks sling throw shot_hit beast_beaten`
* Tumbleback: `beast_grunt beast_alarm beast_charge beast_run° beast_happy`
* Crownwing: `bird_call bird_alarm bird_wings bird_nest`
* Ambleknoll: `hill_step hill_moan hill_sigh`
* Gloamer: `night_whisper night_hiss night_shriek night_stone night_dig night_gone`
* Contraptions: `cart_roll° wheel_turn° winch rope_snap chain_snap gate_shut stamp_set`
* Screens: `open close refuse`
* Air, played by the desk itself: `air_meadow° air_forest° air_desert° air_snow° air_swamp° air_ember°
  air_coast° air_cave° air_night° air_high° under_water°`

The names that `tp_adventure` sends (`gloamer_come`, `crownwing_song`, `ambleknoll_step`, `made` ...)
lead to these sounds too. The list `ALSO` in `src/list.rs` says which.

## Loudness

Each sound has its loudness in the table in `src/list.rs`, measured as LUFS (ITU-R BS.1770). Sounds of
one kind are equally loud whatever they are made of. The tests measure every sound, every song and
the worst noise the game can ask for.

## Files

| file | what |
|---|---|
| `src/list.rs` | the table of all sounds |
| `src/dsp.rs` | noise, filters, struck things, voices, echoes |
| `src/synth.rs`, `src/synth_world.rs` | the recipe of each sound |
| `src/loudness.rs` | the meter |
| `src/music/score.rs` | reads song files |
| `src/music/voices.rs` | the instruments and the hall |
| `src/music/mod.rs` | decides what is played |
| `src/desk.rs` | the mixing desk |
| `songs/` | the 21 songs |

Nothing here is ever played by a test or an example. To hear it, write files and open them:
`cargo run --release -p tp_sound --example sound_dump -- some_folder`

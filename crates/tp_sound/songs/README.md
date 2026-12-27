# Songs

Each `.song` file is one piece of music, written as plain text. The game reads the notes and makes
every tone itself, so there are no recordings here. A mod can bring its own songs in the same form.
A song with the title of an old song takes its place.

To check a song without the game:

```
cargo run --release -p tp_sound --example song_check -- my.song     (mistakes, and how loud each part is)
cargo run --release -p tp_sound --example sound_dump -- out songs   (the songs of the game as WAV files)
```

A mistake in a song file is told with the number of the line. It never stops the game.

## A complete small song

```
song   Two Bars                      -- the name. Everything after two dashes is a remark
when   day meadow, day coast         -- plays by day in the meadow, or by day at the coast
tempo  72                            -- beats per minute, 20 to 300
beats  4                             -- beats in a bar
end    slow                          -- the last two bars slow down (may be left out)

part tune = flute/ocarina, loud 0.4, side 0.2, layer tune
part harp = harp, loud 0.3, from G3
part drum = drum, loud 1.0, from C2, layer drums

section A
chords    | G            | Cadd9    |
tune      | D4 G4 B4:2   | A4:3 .   |
harp /0.5 | 1 3 4 5 6 5 4 3 |
drum      | x! . x? .    |

play A A
```

## Lines at the top

* `song` the name.
* `when` the words that must be true. A comma separates several lists; one of them is enough. The
  song with the most fitting words wins. Words of the game: `day`, `night`, `title`, `cave`,
  `high`, `danger`, `dawn`, `dusk`, `fall`, `quake`, `raised`, `core`, `failed`, and after `day` or
  `night` a place: `meadow`, `forest`, `desert`, `snow`, `swamp`, `ember`, `coast`. Example: `day snow`.
* `tempo`, `beats`, `end slow` as above. `trim -3` makes the whole song 3 decibels softer.

## Parts

`part NAME = INSTRUMENT, word value, word value ...`

* Instruments: flute, ocarina, horn, strings, choir, cello, bass, harp, lute, piano, kalimba,
  stones, glass, bell, pulse, and the drums drum, frame, shaker, clack. With a `/` between several,
  one of them is chosen each time the song starts. All are about equally loud at the same `loud`.
* `loud` 0 to 2. `side` -1 is left, 1 is right. `room` 0 to 1 is how much of the hall is heard.
* `from` the lowest note for chords and for numbers. `octave 1` plays everything one octave higher.
* `hearts 3` the part joins when three Hearts are raised.
* `layer` when it is heard:
  `base` always, `tune` always but softer in a fall, `glow` decoration that some rounds leave out,
  `drums` only when something falls, `power` only when something very large falls.

## Music

A `section` has one line `chords` and one line for each part that plays. Bars stand between `|`.
A line with fewer bars than `chords` is repeated, when the numbers fit (2 bars fit into 8).
`play A B A` at the end says in which order the sections are heard.

* Chords: `G`, `Em`, `D/F#` (with another bass), and after the letter also `5 6 m6 7 maj7 m7 sus2
  sus4 7sus4 add9 madd9 maj9 m9 dim m7b5 maj7#11`. Two chords in a bar share it. `%` is the same again.
* Notes: `D4`, `F#5`, `Bb3`. `C4` is the middle C. `D4+G4` sounds together.
* `1 2 3 4 ...` tones of the chord of this moment, counted upwards: 1 is its root, 2 its third, 3 its
  fifth, 4 the root one octave higher. The same line fits to every chord.
* `b` the bass of the chord. `*` the whole chord. `x` a hit of a drum.
* `.` a rest. `_` the last note goes on.
* `:2` after a note makes it two beats long. Without it a note has one beat, or what stands behind
  the name of the part: `harp /0.5`.
* `!` louder, `?` softer: `x!`, `D4?:2`.

Every bar must have as many beats as `beats` says.

## Good to know

* All songs of the game are in G major or E minor, because the bell (E), the chord of the Hearth
  (G major) and the humming of the Hearts (A and E) sound at the same time.
* The title song is the main tune. Each of the six Hearts sings one part of it.
* `quake.song` must stay exactly 20 seconds long. A test checks it.
* Tests also check that long notes fit to their chord, and that all songs are about equally loud.

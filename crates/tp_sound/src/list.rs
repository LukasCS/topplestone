//! The list of all sounds: names for mods and other parts of the game, how loud, how far.

/// The `sound` value of a material.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum Stuff {
    Stone,
    Wood,
    Soft,
    Glass,
    Metal,
}

impl Stuff {
    pub const ALL: [Stuff; 5] = [Stuff::Stone, Stuff::Wood, Stuff::Soft, Stuff::Glass, Stuff::Metal];

    /// Unknown names sound like stone.
    pub fn from_name(name: &str) -> Stuff {
        Stuff::ALL.into_iter().find(|s| s.name() == name).unwrap_or(Stuff::Stone)
    }

    pub fn name(self) -> &'static str {
        match self {
            Stuff::Stone => "stone",
            Stuff::Wood => "wood",
            Stuff::Soft => "soft",
            Stuff::Glass => "glass",
            Stuff::Metal => "metal",
        }
    }
}

/// What a sound belongs to. Each kind has its own volume switch in the mixer.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    /// Screens and signs: always in the middle, never far away.
    Sign,
    /// Things in the world.
    World,
    /// The air of a place. Runs all the time.
    Air,
}

/// What is known about a sound without making it.
#[derive(Copy, Clone, Debug)]
pub struct Facts {
    pub kind: Kind,
    /// Metres at which it is half as loud. A good default for `play_at`.
    pub carry: f32,
    /// Loudness in LUFS: the loudest tenth of a second, or the whole length of a loop.
    pub loud: f32,
    pub loops: bool,
    /// It has a note that fits to the music. Never play it faster or slower.
    pub tuned: bool,
}

macro_rules! sounds {
    ($( $(#[$doc:meta])* $name:ident $id:literal $kind:ident $carry:literal $loud:literal $($flag:ident)* ;)*) => {
        #[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
        pub enum Sound {
            /// A blow, or a small piece breaks out.
            Hit(Stuff),
            Place(Stuff),
            /// Something large comes loose.
            Crack(Stuff),
            /// Something large lands.
            Thud(Stuff),
            Step(Stuff),
            /// The song of one of the six Hearts, 0 to 5. Together they are the main tune.
            HeartSong(u8),
            $( $(#[$doc])* $name, )*
        }

        /// All sounds that are not made for each material.
        const SINGLE: &[(Sound, &str, Facts)] = &[
            $( (Sound::$name, $id, Facts {
                kind: Kind::$kind,
                carry: $carry,
                loud: $loud,
                loops: false $(|| flag(Flag::$flag, Flag::Loops))*,
                tuned: false $(|| flag(Flag::$flag, Flag::Tuned))*,
            }), )*
        ];
    };
}

#[derive(Copy, Clone)]
enum Flag {
    Loops,
    Tuned,
}

const fn flag(a: Flag, b: Flag) -> bool {
    a as u8 == b as u8
}

sounds! {
    // name, id, kind, carry in metres, loudness in LUFS
    Blast "blast" World 40.0 -4.5;
    Fire "fire" World 5.0 -24.5 Loops;
    Splash "splash" World 12.0 -13.0;
    Bell "bell" World 60.0 -10.0 Tuned;
    /// The bell chord when a Heart is raised.
    Chord "chord" Sign 60.0 -10.0 Tuned;
    HeartHum "heart_hum" World 6.0 -21.0 Loops Tuned;
    /// A Heart was hit and reacts.
    HeartPing "heart_ping" World 25.0 -13.0;
    Quake "quake" Sign 60.0 -16.5 Loops;
    /// Somebody was knocked over.
    Bonk "bonk" Sign 10.0 -12.0;
    Click "click" Sign 10.0 -27.0;
    /// Doors, levers and chests.
    Creak "creak" World 14.0 -20.0;

    // ---- the Hearts and the bell ----
    /// A Heart was put on top of a tower and stays there.
    HeartSet "heart_set" World 40.0 -13.0 Tuned;
    /// All six Hearts are raised.
    CoreWakes "core_wakes" Sign 100.0 -9.0 Tuned;

    // ---- bag, workbench and tools ----
    /// Something goes into the bag.
    PickUp "pick_up" Sign 6.0 -21.0;
    BagOpen "bag_open" Sign 6.0 -23.0;
    BagClose "bag_close" Sign 6.0 -22.0;
    /// One stroke of work at the crafting table.
    CraftWork "craft_work" World 14.0 -18.0;
    CraftDone "craft_done" Sign 14.0 -17.0 Tuned;
    /// A better tool than the last one.
    ToolBetter "tool_better" Sign 14.0 -16.0 Tuned;
    /// The tool will break soon.
    ToolWorn "tool_worn" Sign 8.0 -19.0;
    ToolBreaks "tool_breaks" Sign 14.0 -13.0;
    LightTorch "light_torch" World 10.0 -18.0;

    // ---- the body of the player ----
    Eat "eat" World 6.0 -20.0;
    Drink "drink" World 6.0 -21.0;
    /// The food runs low.
    Hunger "hunger" Sign 4.0 -22.0;
    Hurt "hurt" Sign 14.0 -13.0;
    /// Landed too hard.
    FallHurt "fall_hurt" Sign 14.0 -11.0;
    /// A heart beat while health is low.
    LowHealth "low_health" Sign 4.0 -25.0 Loops;
    Healed "healed" Sign 10.0 -18.0 Tuned;
    /// Health is zero.
    Faint "faint" Sign 10.0 -13.0;
    /// Back at the bed or at the Hearth.
    WakeUp "wake_up" Sign 10.0 -17.0 Tuned;

    // ---- fights ----
    Swing "swing" World 8.0 -23.0;
    /// A blow meets a creature.
    Strike "strike" World 16.0 -13.0;
    /// A blow is stopped.
    Guard "guard" World 18.0 -13.0;
    ShieldBreaks "shield_breaks" Sign 18.0 -12.0;
    /// A stone leaves a sling.
    Sling "sling" World 12.0 -19.0;
    Throw "throw" World 8.0 -22.0;
    /// A thrown thing lands.
    ShotHit "shot_hit" World 20.0 -16.0;
    /// A creature is beaten and drops something.
    BeastBeaten "beast_beaten" World 20.0 -15.0;
    TorchOut "torch_out" World 10.0 -21.0;

    // ---- the Tumbleback ----
    BeastGrunt "beast_grunt" World 14.0 -20.0;
    /// It curls up.
    BeastAlarm "beast_alarm" World 18.0 -16.0;
    BeastCharge "beast_charge" World 24.0 -13.0;
    BeastRun "beast_run" World 16.0 -19.0 Loops;
    /// It is tame, or it liked the food.
    BeastHappy "beast_happy" World 12.0 -20.0;

    // ---- the birds that nest on the highest point ----
    BirdCall "bird_call" World 40.0 -19.0;
    BirdAlarm "bird_alarm" World 40.0 -17.0;
    BirdWings "bird_wings" World 12.0 -23.0;
    /// A nest is finished.
    BirdNest "bird_nest" World 30.0 -20.0;

    // ---- the slow walking hill ----
    HillStep "hill_step" World 50.0 -10.0;
    HillMoan "hill_moan" World 90.0 -14.0;
    /// It lies down for the night.
    HillSigh "hill_sigh" World 60.0 -17.0;

    // ---- the night creatures that fear light ----
    NightWhisper "night_whisper" World 14.0 -24.0;
    /// It meets light and steps back.
    NightHiss "night_hiss" World 18.0 -17.0;
    NightShriek "night_shriek" World 30.0 -13.0;
    /// It is gone, by light or by a blow.
    NightGone "night_gone" World 20.0 -19.0;
    /// Light turned it to stone.
    NightStone "night_stone" World 25.0 -14.0;
    /// It digs itself into the ground.
    NightDig "night_dig" World 16.0 -18.0;

    // ---- carts, wheels and ropes ----
    CartRoll "cart_roll" World 12.0 -23.0 Loops;
    WheelTurn "wheel_turn" World 18.0 -23.0 Loops;
    /// One tooth of a winch.
    Winch "winch" World 12.0 -20.0;
    RopeSnap "rope_snap" World 24.0 -13.0;
    ChainSnap "chain_snap" World 40.0 -11.0;
    GateShut "gate_shut" World 28.0 -12.0;
    /// A saved building was placed.
    StampSet "stamp_set" World 20.0 -14.0 Tuned;

    // ---- the land ----
    /// A tall thing is about to fall.
    StoneGroan "stone_groan" World 40.0 -14.0;
    /// Something very large fell somewhere else on the planet.
    FarRumble "far_rumble" Sign 200.0 -19.0;
    IceCrack "ice_crack" World 40.0 -14.0;
    Drip "drip" World 14.0 -22.0;
    SandFlow "sand_flow" World 10.0 -25.0 Loops;
    WaterFlow "water_flow" World 12.0 -25.0 Loops;
    UnderWater "under_water" Air 1.0 -25.0 Loops;

    // ---- the air of every place ----
    AirMeadow "air_meadow" Air 1.0 -33.0 Loops;
    AirForest "air_forest" Air 1.0 -32.0 Loops;
    AirDesert "air_desert" Air 1.0 -31.0 Loops;
    AirSnow "air_snow" Air 1.0 -31.0 Loops;
    AirSwamp "air_swamp" Air 1.0 -32.0 Loops;
    /// Hot ground and ash.
    AirEmber "air_ember" Air 1.0 -30.0 Loops;
    AirCoast "air_coast" Air 1.0 -29.0 Loops;
    AirCave "air_cave" Air 1.0 -33.0 Loops;
    AirNight "air_night" Air 1.0 -34.0 Loops;
    /// Far above the ground.
    AirHigh "air_high" Air 1.0 -33.0 Loops;

    // ---- screens ----
    Open "open" Sign 1.0 -24.0 Tuned;
    Close "close" Sign 1.0 -25.0 Tuned;
    /// That does not work here.
    Refuse "refuse" Sign 1.0 -23.0;
}

const PER_STUFF: [(fn(Stuff) -> Sound, &str, f32, f32); 5] = [
    (Sound::Hit, "hit", 12.0, -17.0),
    (Sound::Place, "place", 12.0, -19.0),
    (Sound::Crack, "crack", 22.0, -13.0),
    (Sound::Thud, "thud", 20.0, -9.0),
    (Sound::Step, "step", 8.0, -30.0),
];

const HEART_SONG_IDS: [&str; 6] =
    ["heart_song_1", "heart_song_2", "heart_song_3", "heart_song_4", "heart_song_5", "heart_song_6"];

/// Names that other parts of the game use for one of the sounds above.
const ALSO: &[(&str, Sound)] = &[
    // The creatures of `tp_adventure`.
    ("ambleknoll_step", Sound::HillStep),
    ("ambleknoll_wake", Sound::HillMoan),
    ("ambleknoll_sulk", Sound::HillMoan),
    ("ambleknoll_rest", Sound::HillSigh),
    ("crownwing_alarm", Sound::BirdAlarm),
    ("crownwing_song", Sound::BirdCall),
    ("gloamer_near", Sound::NightWhisper),
    ("gloamer_come", Sound::NightHiss),
    ("gloamer_wind", Sound::NightShriek),
    ("gloamer_blow", Sound::Swing),
    ("gloamer_stone", Sound::NightStone),
    ("gloamer_wake", Sound::Crack(Stuff::Stone)),
    ("gloamer_dig", Sound::NightDig),
    ("beast_hurt", Sound::Strike),
    ("shell_hit", Sound::Guard),
    ("made", Sound::CraftDone),
];

impl Sound {
    /// Every sound of the game.
    pub fn all() -> Vec<Sound> {
        let mut out: Vec<Sound> = PER_STUFF.iter().flat_map(|f| Stuff::ALL.map(|s| (f.0)(s))).collect();
        out.extend(SINGLE.iter().map(|s| s.0));
        out.extend((0..6).map(Sound::HeartSong));
        out
    }

    /// Meant to be played on repeat: its end joins its start without a click.
    pub fn loops(self) -> bool {
        self.facts().loops
    }

    pub fn facts(self) -> Facts {
        let world = |carry, loud| Facts { kind: Kind::World, carry, loud, loops: false, tuned: false };
        match self {
            Sound::Hit(_) => world(PER_STUFF[0].2, PER_STUFF[0].3),
            Sound::Place(_) => world(PER_STUFF[1].2, PER_STUFF[1].3),
            Sound::Crack(_) => world(PER_STUFF[2].2, PER_STUFF[2].3),
            Sound::Thud(_) => world(PER_STUFF[3].2, PER_STUFF[3].3),
            Sound::Step(_) => world(PER_STUFF[4].2, PER_STUFF[4].3),
            Sound::HeartSong(_) => {
                Facts { kind: Kind::Sign, carry: 40.0, loud: -14.0, loops: false, tuned: true }
            }
            _ => SINGLE.iter().find(|s| s.0 == self).map_or(world(12.0, -20.0), |s| s.2),
        }
    }

    /// The name for pack files and mod scripts, for example `hit_stone` or `bird_call`.
    pub fn id(self) -> String {
        for (make, name, ..) in PER_STUFF {
            if let Some(s) = Stuff::ALL.into_iter().find(|s| make(*s) == self) {
                return format!("{name}_{}", s.name());
            }
        }
        if let Sound::HeartSong(n) = self {
            return HEART_SONG_IDS[n as usize % 6].into();
        }
        SINGLE.iter().find(|s| s.0 == self).map_or(String::new(), |s| s.1.into())
    }

    /// The sound with this name. The name of the game's own pack may stand before it, as in
    /// `core:bell`. Unknown names give nothing, so a wrong name in a mod is silent.
    pub fn from_id(id: &str) -> Option<Sound> {
        let id = id.strip_prefix("core:").unwrap_or(id);
        if let Some(s) = ALSO.iter().find(|s| s.0 == id) {
            return Some(s.1);
        }
        if let Some(s) = SINGLE.iter().find(|s| s.1 == id) {
            return Some(s.0);
        }
        if let Some(n) = HEART_SONG_IDS.iter().position(|s| *s == id) {
            return Some(Sound::HeartSong(n as u8));
        }
        let (kind, stuff) = id.split_once('_')?;
        let make = PER_STUFF.iter().find(|f| f.1 == kind)?.0;
        Stuff::ALL.into_iter().find(|s| s.name() == stuff).map(make)
    }

    /// Fixed for ever: the random numbers of a recipe start here.
    pub(crate) fn number(self) -> u32 {
        // The letters of the name, mixed (FNV-1a).
        self.id().bytes().fold(0x811c_9dc5, |h, b| (h ^ b as u32).wrapping_mul(0x0100_0193))
    }
}

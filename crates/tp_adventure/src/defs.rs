//! What the pack files describe. Field names here are the field names in the files.
//! `packs/adventure/README.md` explains them in simple words.

use crate::pack::{Raw, Trouble};
use crate::{BLOCK, pack};
use glam::Vec3;
use serde::Deserialize;
use std::collections::BTreeMap;
use std::ops::RangeInclusive;
use toml::Table;

/// Amounts by name. Materials are counted in blocks (0.5 is half a block), other things in
/// pieces. A name with "#" in front is a group: anything of it will do.
pub type Costs = BTreeMap<String, f32>;

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Kind {
    Item,
    Tool,
    Station,
    Group,
    Recipe,
    Loot,
    Beast,
    Harm,
}

impl Kind {
    pub(crate) fn from_name(name: &str) -> Option<Kind> {
        Some(match name {
            "item" => Kind::Item,
            "tool" => Kind::Tool,
            "station" => Kind::Station,
            "group" => Kind::Group,
            "recipe" => Kind::Recipe,
            "loot" => Kind::Loot,
            "beast" => Kind::Beast,
            "harm" => Kind::Harm,
            _ => return None,
        })
    }

    /// Items, tools and stations lie in the bag together, so they share their names.
    pub(crate) fn same_names(self, other: Kind) -> bool {
        let thing = |k| matches!(k, Kind::Item | Kind::Tool | Kind::Station);
        self == other || (thing(self) && thing(other))
    }
}

/// A thing in the bag that is neither a material nor a tool.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ItemDef {
    #[serde(skip)]
    pub key: String,
    pub name: String,
    #[serde(default)]
    pub text: String,
    #[serde(default = "twenty")]
    pub stack: u32,
    pub food: Option<FoodDef>,
    pub plant: Option<PlantDef>,
    pub light: Option<LightDef>,
    pub guard: Option<GuardDef>,
    /// Name of what stands in the world when it is placed: a prefab, an item of
    /// `items.toml`, a creature part. Only the game knows what to do with it.
    pub places: Option<String>,
}

fn twenty() -> u32 {
    20
}

#[derive(Copy, Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FoodDef {
    /// Fullness it gives, of 100.
    pub fills: f32,
    /// Health it gives, spread over `seconds`.
    #[serde(default)]
    pub heals: f32,
    #[serde(default = "ten")]
    pub seconds: f32,
}

fn ten() -> f32 {
    10.0
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlantDef {
    /// The shape that stands there when it has grown.
    pub prefab: String,
    pub minutes: f32,
    /// Materials or groups it grows on.
    pub ground: Vec<String>,
    /// Free height it needs above the ground, in metres.
    #[serde(default = "ten")]
    pub room: f32,
}

#[derive(Copy, Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LightDef {
    pub radius: f32,
    /// How long one piece burns in the hand. 0 = for ever.
    #[serde(default)]
    pub seconds: f32,
}

/// A shield. It takes a share of every blow from the front and wears.
#[derive(Copy, Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GuardDef {
    /// 0 to 0.9
    pub share: f32,
    /// Damage it can take before it is in pieces.
    pub lasts: f32,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolKind {
    Hand,
    Pick,
    Axe,
    Spade,
    Hammer,
    Spear,
    Sling,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ToolDef {
    #[serde(skip)]
    pub key: String,
    pub name: String,
    #[serde(default)]
    pub text: String,
    pub kind: ToolKind,
    /// 0 = hand, 1 = wood and so on. Only for sorting and for the screen.
    #[serde(default)]
    pub tier: u8,
    /// A voxel breaks when the powers of fresh blows on one place reach its toughness.
    pub power: f32,
    /// Metres of the ball that one blow bites.
    pub radius: f32,
    /// Blows per second.
    pub rate: f32,
    #[serde(default = "reach")]
    pub reach: f32,
    /// Blows until it is blunt. 0 = never.
    pub uses: u32,
    /// Materials or groups it is made for. On others it has 40 % of its power.
    #[serde(default)]
    pub good_on: Vec<String>,
    /// Damage to creatures.
    pub hurt: f32,
    /// Metres per second that a hit creature is pushed.
    #[serde(default)]
    pub push: f32,
    pub shot: Option<ShotDef>,
    /// Costs of making it sharp again when it is fully worn.
    #[serde(default)]
    pub repair: Costs,
    /// Costs of one step better, three times at most.
    #[serde(default)]
    pub improve: Costs,
}

fn reach() -> f32 {
    4.5
}

/// What a sling or a thrown spear lets fly.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ShotDef {
    /// Material (in voxels) or thing (in pieces) that one shot costs.
    pub ammo: String,
    #[serde(default = "one")]
    pub amount: u32,
    /// Metres per second.
    pub speed: f32,
    /// Metres per second squared.
    #[serde(default = "shot_gravity")]
    pub gravity: f32,
}

fn one() -> u32 {
    1
}

fn shot_gravity() -> f32 {
    12.0
}

/// A place to work at. It stands in the world as voxels and can be broken like everything.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StationDef {
    #[serde(skip)]
    pub key: String,
    pub name: String,
    #[serde(default)]
    pub text: String,
    /// Boxes in voxels, y is up, around the middle of the foot.
    pub boxes: Vec<BoxDef>,
    /// Light of a fire place, in metres.
    #[serde(default)]
    pub light: f32,
    /// One can sleep here.
    #[serde(default)]
    pub bed: bool,
    /// Places for things. 0 = it is not a chest.
    #[serde(default)]
    pub slots: usize,
    /// It works while this share of its voxels stands.
    #[serde(default = "works_at")]
    pub works_at: f32,
}

fn works_at() -> f32 {
    0.6
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BoxDef {
    pub min: [i32; 3],
    pub size: [i32; 3],
    pub mat: String,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GroupDef {
    #[serde(skip)]
    pub key: String,
    pub name: String,
    pub any: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RecipeDef {
    #[serde(skip)]
    pub key: String,
    pub makes: String,
    /// Blocks of a material or pieces of a thing.
    #[serde(default = "one_f")]
    pub amount: f32,
    pub needs: Costs,
    /// Nothing = in the hands.
    pub station: Option<String>,
    pub seconds: f32,
}

fn one_f() -> f32 {
    1.0
}

/// What falls out of a material besides the material itself.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LootDef {
    #[serde(skip)]
    pub key: String,
    pub from: String,
    pub gives: String,
    /// Pieces for each block that is broken, on average.
    pub per_block: f32,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Behaviour {
    /// A bird that nests on the highest point that was built.
    Nester,
    /// A very large walker with ground on its back.
    Hill,
    /// Comes at night and fears light.
    Night,
    /// Can be tamed and pulls a cart. The Tumbleback of the base game.
    Hauler,
}

/// A creature. Its body is a file with the same name in `bodies/`.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BeastDef {
    #[serde(skip)]
    pub key: String,
    pub name: String,
    #[serde(default)]
    pub text: String,
    pub behaviour: Behaviour,
    /// Metres of the round body that the physics moves.
    pub width: f32,
    pub height: f32,
    pub speed: f32,
    #[serde(default)]
    pub run_speed: f32,
    #[serde(default = "hundred")]
    pub health: f32,
    /// Damage of its blow.
    #[serde(default)]
    pub hurt: f32,
    /// Share of a push that it does not feel, 0 to 1.
    #[serde(default)]
    pub steady: f32,
    /// What its blow does to voxels: power and radius in metres.
    #[serde(default)]
    pub blow_power: f32,
    #[serde(default)]
    pub blow_radius: f32,
    /// What lies there when it is beaten.
    #[serde(default)]
    pub drops: Costs,
    /// Food that makes it trust.
    #[serde(default)]
    pub likes: Vec<String>,
    /// Trust for one piece of food. 1 = tame.
    #[serde(default)]
    pub trust_per_food: f32,
    /// Nester: the material of the nest, what lies in it each morning, and how high above
    /// the ground around it the place must be.
    pub nest: Option<String>,
    pub gift: Option<String>,
    #[serde(default)]
    pub min_height: f32,
    /// Night creature: more light than this and it does not go on.
    #[serde(default)]
    pub fears_light: f32,
    /// Seconds in the light until it turns to stone.
    #[serde(default)]
    pub stone_seconds: f32,
    /// Hauler: kilograms at which it pulls with half of its speed.
    #[serde(default)]
    pub strength: f32,
}

fn hundred() -> f32 {
    100.0
}

/// Damage by things that are not a blow of a creature with an own number.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HarmDef {
    #[serde(skip)]
    pub key: String,
    pub hurt: f32,
    #[serde(default)]
    pub push: f32,
}

macro_rules! numbers {
    ($(#[$doc:meta] $section:ident : $name:ident { $($(#[$fd:meta])* $field:ident : $ty:ty = $value:expr),* $(,)? })*) => {
        $(
            #[$doc]
            #[derive(Clone, Debug, PartialEq, Deserialize)]
            #[serde(default, deny_unknown_fields)]
            pub struct $name { $($(#[$fd])* pub $field: $ty),* }
            impl Default for $name {
                fn default() -> Self { $name { $($field: $value),* } }
            }
        )*
        /// All single numbers, one struct for each `[section]` of the files.
        #[derive(Clone, Debug, Default, PartialEq)]
        pub struct Numbers { $(#[$doc] pub $section: $name),* }

        impl Rules {
            pub(crate) const SECTIONS: &'static [&'static str] = &[$(stringify!($section)),*];

            fn read_numbers(&mut self, sections: BTreeMap<String, (Table, String, u32)>) {
                for (name, (table, file, line)) in sections {
                    match name.as_str() {
                        $(stringify!($section) => match table.try_into() {
                            Ok(n) => self.numbers.$section = n,
                            Err(e) => self.troubles.push(Trouble {
                                file, line,
                                reason: format!("[{name}] is not used: {}", e.message()),
                            }),
                        },)*
                        _ => {}
                    }
                }
            }
        }
    };
}

numbers! {
    /// Health, falling, breath.
    health: HealthNumbers {
        max: f32 = 100.0,
        /// Metres per second down that do not hurt. 12.7 is a fall of 4 m.
        safe_fall: f32 = 12.7,
        /// Damage for each metre per second above.
        fall_hurt: f32 = 5.0,
        /// From this speed on the ground under the feet breaks.
        fall_breaks: f32 = 20.0,
        /// Share of the fall damage on soft ground.
        soft_share: f32 = 0.35,
        /// Materials or groups that are soft to fall on.
        soft: Vec<String> = vec!["#adventure:soft".into()],
        breath_seconds: f32 = 20.0,
        drown_hurt: f32 = 8.0,
        fire_hurt: f32 = 7.0,
        /// Health per second when well fed and left alone.
        heals: f32 = 0.8,
        /// Seconds after a blow before it heals.
        heal_wait: f32 = 6.0,
        /// Seconds between two blows that count.
        mercy: f32 = 0.45,
        /// Share of the materials that stays at the place where the player fainted.
        faint_drops: f32 = 1.0,
    }
    /// Hunger.
    food: FoodNumbers {
        /// Seconds from full to empty while walking around.
        lasts_seconds: f32 = 2400.0,
        /// Above this one heals.
        well_fed: f32 = 30.0,
        /// Speed when there is nothing left in the stomach. Hunger never kills.
        empty_speed: f32 = 0.8,
        start: f32 = 80.0,
    }
    /// Day and night.
    clock: ClockNumbers {
        day_seconds: f32 = 1440.0,
        /// The line through the world around which the sun turns.
        axis: [f32; 3] = [0.35, 0.4, 0.85],
        /// 0 = midnight on the island, 0.5 = noon.
        start: f32 = 0.31,
        /// Height of the sun (-1 to 1) below which it is night, and above which it is day.
        night_below: f32 = -0.25,
        day_above: f32 = 0.12,
        /// How much faster the night goes while the player sleeps.
        sleep_speed: f32 = 40.0,
        /// A bed under the open sky is no use: it needs something above it.
        bed_needs_roof: bool = true,
    }
    /// The bag and the crafting.
    bag: BagNumbers {
        slots: usize = 32,
        /// Blocks of one material in one slot.
        blocks: u32 = 64,
        /// Share that is saved when something breaks by a blast, a fall or the wrong tool.
        blast_keeps: f32 = 0.35,
        fall_keeps: f32 = 0.6,
        wrong_tool_keeps: f32 = 0.5,
        /// Metres to a station.
        station_reach: f32 = 4.0,
        /// Things that a new player has.
        start: Vec<(String, f32)> = Vec::new(),
    }
    /// Tools in general.
    tools: ToolNumbers {
        /// Share of the power on materials that a tool is not made for.
        wrong_power: f32 = 0.4,
        /// A blow does nothing if its power is below this share of the toughness.
        too_hard: f32 = 0.125,
        /// Share of the power of a blunt tool.
        blunt_power: f32 = 0.35,
        /// What one step of improving adds.
        better_power: f32 = 0.12,
        better_uses: f32 = 0.35,
        best_level: u8 = 3,
        /// Weak blows on one place add up for this long.
        adds_up_seconds: f32 = 5.0,
    }
    /// Fights.
    fight: FightNumbers {
        /// Share of the damage that goes through a hard shell.
        through_shell: f32 = 0.12,
        /// Voxels this tough or tougher are a shell.
        shell_toughness: u16 = 40,
        /// What a blow on a shell or a wall counts, compared to a blow with a pick.
        weapon_power: f32 = 1.0,
    }
    /// When night creatures come.
    night: NightNumbers {
        /// The creature that comes. Empty = none.
        beast: String = "adventure:gloamer".into(),
        first_night: u32 = 2,
        more_each_night: f32 = 0.5,
        at_most: u32 = 6,
        /// Seconds between two of them.
        every: f32 = 35.0,
        nearest: f32 = 18.0,
        farthest: f32 = 34.0,
        /// They only appear where it is darker than this.
        light_below: f32 = 0.15,
        /// Seconds after dusk before the first one.
        wait: f32 = 40.0,
    }
}

/// Everything the packs say, checked. This is not saved: it is read again at every start.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Rules {
    /// Packs in load order.
    pub packs: Vec<String>,
    pub numbers: Numbers,
    pub items: BTreeMap<String, ItemDef>,
    pub tools: BTreeMap<String, ToolDef>,
    pub stations: BTreeMap<String, StationDef>,
    /// Without the "#".
    pub groups: BTreeMap<String, GroupDef>,
    /// In the order of the files.
    pub recipes: Vec<RecipeDef>,
    pub loot: Vec<LootDef>,
    pub beasts: BTreeMap<String, BeastDef>,
    pub harms: BTreeMap<String, HarmDef>,
    /// Mistakes in the files. Shown on the screen; the game goes on.
    pub troubles: Vec<Trouble>,
}

/// The bare hand, which needs no pack.
pub const HAND: &str = "adventure:hand";

fn read<T: serde::de::DeserializeOwned>(raw: &Raw) -> Result<T, String> {
    raw.table.clone().try_into::<T>().map_err(|e| e.message().to_string())
}

/// Checks a number and names the field in the message.
fn within(field: &str, v: f32, r: RangeInclusive<f32>) -> Result<(), String> {
    if r.contains(&v) {
        return Ok(());
    }
    Err(format!("`{field}` must be from {} to {}", r.start(), r.end()))
}

fn costs(field: &str, c: &Costs) -> Result<(), String> {
    match c.iter().find(|(_, n)| !(**n > 0.0 && **n <= 10_000.0)) {
        Some((name, _)) => Err(format!("`{field}`: the amount of {name} must be above 0")),
        None => Ok(()),
    }
}

impl Rules {
    /// The rules of the packs that are compiled in.
    pub fn builtin() -> Rules {
        pack::load(&pack::builtin_files())
    }

    pub(crate) fn build(
        packs: Vec<String>,
        raws: Vec<Raw>,
        numbers: BTreeMap<String, (Table, String, u32)>,
        troubles: Vec<Trouble>,
    ) -> Rules {
        let mut r = Rules { packs, troubles, ..Default::default() };
        r.read_numbers(numbers);
        r.tame_numbers();
        for raw in &raws {
            if let Err(reason) = r.add(raw) {
                let (file, line) = raw.place_of(&reason);
                r.troubles.push(Trouble { file, line, reason });
            }
        }
        r.tools.entry(HAND.into()).or_insert_with(bare_hand);
        r.check_names(&raws);
        r
    }

    /// Whether an entry can be read, without looking at the names in it.
    pub(crate) fn check(raw: &Raw) -> Result<(), String> {
        Rules::default().add(raw)
    }

    fn add(&mut self, raw: &Raw) -> Result<(), String> {
        let key = raw.key.clone();
        match raw.kind {
            Kind::Item => {
                let mut d: ItemDef = read(raw)?;
                within("stack", d.stack as f32, 1.0..=9999.0)?;
                if let Some(f) = &d.food {
                    within("food", f.fills, 0.0..=1000.0)?;
                    within("food", f.heals, 0.0..=1000.0)?;
                    within("food", f.seconds, 0.1..=3600.0)?;
                }
                if let Some(p) = &d.plant {
                    within("plant", p.minutes, 0.0..=10_000.0)?;
                    within("plant", p.room, 0.0..=64.0)?;
                }
                if let Some(l) = &d.light {
                    within("light", l.radius, 0.0..=40.0)?;
                    within("light", l.seconds, 0.0..=100_000.0)?;
                }
                if let Some(g) = &d.guard {
                    within("guard", g.share, 0.0..=0.9)?;
                    within("guard", g.lasts, 1.0..=1e6)?;
                }
                d.key = key.clone();
                self.items.insert(key, d);
            }
            Kind::Tool => {
                let mut d: ToolDef = read(raw)?;
                within("power", d.power, 0.0..=65_000.0)?;
                within("radius", d.radius, 0.0..=4.0)?;
                within("rate", d.rate, 0.1..=20.0)?;
                within("reach", d.reach, 0.5..=20.0)?;
                within("hurt", d.hurt, 0.0..=100_000.0)?;
                within("push", d.push, 0.0..=60.0)?;
                if let Some(s) = &d.shot {
                    within("shot", s.speed, 1.0..=120.0)?;
                    within("shot", s.gravity, 0.0..=60.0)?;
                    within("shot", s.amount as f32, 0.0..=1000.0)?;
                }
                costs("repair", &d.repair)?;
                costs("improve", &d.improve)?;
                d.key = key.clone();
                self.tools.insert(key, d);
            }
            Kind::Station => {
                let mut d: StationDef = read(raw)?;
                within("light", d.light, 0.0..=40.0)?;
                within("works_at", d.works_at, 0.05..=1.0)?;
                within("slots", d.slots as f32, 0.0..=200.0)?;
                let fits = |b: &BoxDef| {
                    b.size.iter().all(|s| (1..=32).contains(s)) && b.min.iter().all(|m| m.abs() <= 32)
                };
                if d.boxes.is_empty() || d.boxes.len() > 64 || !d.boxes.iter().all(fits) {
                    return Err("`boxes` needs 1 to 64 boxes with edges of 1 to 32 voxels".into());
                }
                d.key = key.clone();
                self.stations.insert(key, d);
            }
            Kind::Group => {
                let mut d: GroupDef = read(raw)?;
                d.key = key.clone();
                self.groups.insert(key, d);
            }
            Kind::Recipe => {
                let mut d: RecipeDef = read(raw)?;
                within("amount", d.amount, 0.01..=10_000.0)?;
                within("seconds", d.seconds, 0.0..=3600.0)?;
                costs("needs", &d.needs)?;
                d.key = key;
                self.recipes.push(d);
            }
            Kind::Loot => {
                let mut d: LootDef = read(raw)?;
                within("per_block", d.per_block, 0.0..=1000.0)?;
                d.key = key;
                self.loot.push(d);
            }
            Kind::Beast => {
                let mut d: BeastDef = read(raw)?;
                within("width", d.width, 0.1..=24.0)?;
                within("height", d.height, 0.1..=24.0)?;
                within("speed", d.speed, 0.0..=30.0)?;
                within("run_speed", d.run_speed, 0.0..=30.0)?;
                within("health", d.health, 1.0..=1e6)?;
                within("hurt", d.hurt, 0.0..=1e5)?;
                within("blow_power", d.blow_power, 0.0..=65_000.0)?;
                within("blow_radius", d.blow_radius, 0.0..=4.0)?;
                within("steady", d.steady, 0.0..=1.0)?;
                within("trust_per_food", d.trust_per_food, 0.0..=1.0)?;
                within("strength", d.strength, 0.0..=1e6)?;
                costs("drops", &d.drops)?;
                d.key = key.clone();
                self.beasts.insert(key, d);
            }
            Kind::Harm => {
                let mut d: HarmDef = read(raw)?;
                within("hurt", d.hurt, 0.0..=1e5)?;
                within("push", d.push, 0.0..=60.0)?;
                d.key = key.clone();
                self.harms.insert(key, d);
            }
        }
        Ok(())
    }

    /// Numbers that would stop the game (division by zero, endless night) go back to the
    /// usual ones.
    fn tame_numbers(&mut self) {
        let usual = Numbers::default();
        let n = &mut self.numbers;
        let mut wrong: Vec<&str> = Vec::new();
        macro_rules! keep {
            ($($s:ident . $f:ident : $r:expr),* $(,)?) => {$(
                #[allow(clippy::unnecessary_cast)]
                if !$r.contains(&(n.$s.$f as f32)) {
                    n.$s.$f = usual.$s.$f;
                    wrong.push(concat!("[", stringify!($s), "] ", stringify!($f)));
                }
            )*};
        }
        keep!(
            health.max: (1.0..=1e6), health.safe_fall: (0.0..=1000.0), health.fall_hurt: (0.0..=1000.0),
            health.fall_breaks: (0.0..=1000.0), health.soft_share: (0.0..=1.0),
            health.breath_seconds: (0.1..=1e6), health.drown_hurt: (0.0..=1e5),
            health.fire_hurt: (0.0..=1e5), health.heals: (0.0..=1e5), health.heal_wait: (0.0..=1e5),
            health.mercy: (0.0..=60.0), health.faint_drops: (0.0..=1.0),
            food.lasts_seconds: (1.0..=1e9), food.well_fed: (0.0..=100.0),
            food.empty_speed: (0.1..=1.0), food.start: (0.0..=100.0),
            clock.day_seconds: (10.0..=1e6), clock.start: (0.0..=1.0),
            clock.night_below: (-1.0..=1.0), clock.day_above: (-1.0..=1.0),
            clock.sleep_speed: (1.0..=1000.0),
            bag.slots: (1.0..=1000.0), bag.blocks: (1.0..=100_000.0), bag.blast_keeps: (0.0..=1.0),
            bag.fall_keeps: (0.0..=1.0), bag.wrong_tool_keeps: (0.0..=1.0),
            bag.station_reach: (0.5..=100.0),
            tools.wrong_power: (0.0..=1.0), tools.too_hard: (0.0..=1.0), tools.blunt_power: (0.0..=1.0),
            tools.better_power: (0.0..=10.0), tools.better_uses: (0.0..=10.0),
            tools.best_level: (0.0..=20.0), tools.adds_up_seconds: (0.0..=600.0),
            fight.through_shell: (0.0..=1.0), fight.weapon_power: (0.0..=100.0),
            night.at_most: (0.0..=64.0), night.more_each_night: (0.0..=64.0), night.every: (0.5..=1e5),
            night.nearest: (0.0..=500.0), night.farthest: (0.0..=500.0),
            night.light_below: (0.0..=1.0), night.wait: (0.0..=1e5),
        );
        if !(Vec3::from(n.clock.axis).length() > 0.01) {
            n.clock.axis = usual.clock.axis;
            wrong.push("[clock] axis");
        }
        if n.night.farthest < n.night.nearest + 1.0 {
            n.night.farthest = n.night.nearest + 1.0;
            wrong.push("[night] farthest");
        }
        for w in wrong {
            let reason = format!("{w} is out of range; the usual number is used");
            self.troubles.push(Trouble { file: "rules".into(), line: 0, reason });
        }
    }

    /// Takes out entries that name a thing of an adventure pack that does not exist. Names of
    /// other packs can be materials; [`Rules::check_materials`] looks at those.
    fn check_names(&mut self, raws: &[Raw]) {
        let known_pack = |name: &str| {
            let id = name.trim_start_matches('#').split(':').next().unwrap_or_default();
            raws.iter().any(|r| r.key.split(':').next() == Some(id))
        };
        let missing = |r: &Rules, name: &str| -> bool {
            match name.strip_prefix('#') {
                Some(g) => !r.groups.contains_key(g),
                None => known_pack(name) && !r.is_thing(name) && !name.starts_with("core:"),
            }
        };
        let place = |kind: Kind, key: &str, name: &str| {
            let raw = raws.iter().find(|r| r.kind == kind && r.key == key);
            let (file, line) = raw.map_or((String::new(), 0), |r| r.place_of(""));
            Trouble { file, line, reason: format!("{key}: there is no \"{name}\"") }
        };
        let mut troubles = Vec::new();
        let keep: Vec<bool> = self
            .recipes
            .iter()
            .map(|r| {
                let mut names = r.needs.keys().chain([&r.makes]).chain(&r.station);
                let bad = names.find(|n| missing(self, n));
                let not_a_station = r.station.iter().find(|s| !self.stations.contains_key(*s));
                match bad.or(not_a_station) {
                    Some(n) => {
                        troubles.push(place(Kind::Recipe, &r.key, n));
                        false
                    }
                    None => true,
                }
            })
            .collect();
        let mut keep = keep.into_iter();
        self.recipes.retain(|_| keep.next().unwrap_or(true));
        let bad_loot: Vec<(String, String)> = self
            .loot
            .iter()
            .filter_map(|l| {
                let bad = [&l.from, &l.gives].into_iter().find(|n| missing(self, n))?;
                Some((l.key.clone(), bad.clone()))
            })
            .collect();
        for (key, name) in bad_loot {
            troubles.push(place(Kind::Loot, &key, &name));
            self.loot.retain(|l| l.key != key);
        }
        for (key, t) in &self.tools {
            let names = t.repair.keys().chain(t.improve.keys()).chain(&t.good_on);
            for n in names.chain(t.shot.iter().map(|s| &s.ammo)).filter(|n| missing(self, n)) {
                troubles.push(place(Kind::Tool, key, n));
            }
        }
        for (key, b) in &self.beasts {
            for n in b.likes.iter().chain(&b.gift).chain(b.drops.keys()).filter(|n| missing(self, n)) {
                troubles.push(place(Kind::Beast, key, n));
            }
        }
        self.troubles.append(&mut troubles);
    }

    /// Reports names that are neither a thing nor a material of the game. Call it once when
    /// the materials are loaded.
    pub fn check_materials(&self, exists: impl Fn(&str) -> bool) -> Vec<Trouble> {
        let mut names: BTreeMap<&str, &str> = BTreeMap::new();
        for r in &self.recipes {
            names.extend(r.needs.keys().chain([&r.makes]).map(|n| (n.as_str(), r.key.as_str())));
        }
        for g in self.groups.values() {
            names.extend(g.any.iter().map(|n| (n.as_str(), g.key.as_str())));
        }
        for l in &self.loot {
            names.extend([(l.from.as_str(), l.key.as_str()), (l.gives.as_str(), l.key.as_str())]);
        }
        for s in self.stations.values() {
            names.extend(s.boxes.iter().map(|b| (b.mat.as_str(), s.key.as_str())));
        }
        names
            .into_iter()
            .filter(|(n, _)| !n.starts_with('#') && !self.is_thing(n) && !exists(n))
            .map(|(n, by)| Trouble {
                file: String::new(),
                line: 0,
                reason: format!("{by}: there is no material or thing \"{n}\""),
            })
            .collect()
    }

    /// An item, a tool or a station. Everything else in the bag is a material.
    pub fn is_thing(&self, name: &str) -> bool {
        self.items.contains_key(name) || self.tools.contains_key(name) || self.stations.contains_key(name)
    }

    /// What one block or one piece counts in the bag.
    pub fn unit(&self, name: &str) -> u32 {
        if self.is_thing(name) || name.strip_prefix('#').is_some_and(|g| self.group_of_things(g)) {
            1
        } else {
            BLOCK
        }
    }

    fn group_of_things(&self, group: &str) -> bool {
        self.groups.get(group).is_some_and(|g| g.any.first().is_some_and(|n| self.is_thing(n)))
    }

    /// Voxels or pieces for an amount as it is written in a file. Never less than 1.
    pub fn count(&self, name: &str, amount: f32) -> u32 {
        ((amount * self.unit(name) as f32).round() as u32).max(1)
    }

    /// Does `name` fit to `want`, which can be a group?
    pub fn fits(&self, name: &str, want: &str) -> bool {
        match want.strip_prefix('#') {
            Some(g) => self.groups.get(g).is_some_and(|g| g.any.iter().any(|n| n == name)),
            None => name == want,
        }
    }

    pub fn fits_any(&self, name: &str, wants: &[String]) -> bool {
        wants.iter().any(|w| self.fits(name, w))
    }

    /// The name to show. A material without an entry shows the part behind the ":".
    pub fn name<'a>(&'a self, key: &'a str) -> &'a str {
        if let Some(g) = key.strip_prefix('#') {
            return self.groups.get(g).map_or(g, |g| &g.name);
        }
        let named = self.items.get(key).map(|d| &d.name);
        let named = named.or(self.tools.get(key).map(|d| &d.name));
        let named = named.or(self.stations.get(key).map(|d| &d.name));
        named.map_or(key.split(':').next_back().unwrap_or(key), |n| n)
    }

    /// How many voxels or pieces fit into one slot.
    pub fn stack(&self, name: &str) -> u32 {
        if self.tools.contains_key(name) || self.stations.contains_key(name) {
            1
        } else if let Some(i) = self.items.get(name) {
            i.stack
        } else {
            self.numbers.bag.blocks.saturating_mul(BLOCK)
        }
    }

    pub fn tool(&self, key: &str) -> Option<&ToolDef> {
        self.tools.get(key)
    }

    pub fn recipe(&self, key: &str) -> Option<&RecipeDef> {
        self.recipes.iter().find(|r| r.key == key)
    }
}

/// Weak, but it never gets blunt, so a player without anything can always go on.
fn bare_hand() -> ToolDef {
    ToolDef {
        key: HAND.into(),
        name: "Hand".into(),
        text: String::new(),
        kind: ToolKind::Hand,
        tier: 0,
        power: 5.0,
        radius: 0.3,
        rate: 3.0,
        reach: 4.0,
        uses: 0,
        good_on: vec![],
        hurt: 3.0,
        push: 2.0,
        shot: None,
        repair: Costs::new(),
        improve: Costs::new(),
    }
}

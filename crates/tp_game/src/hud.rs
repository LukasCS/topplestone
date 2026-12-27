//! What lies over the picture while playing: crosshair, tools, goal, words.

use crate::flow::Art;
use crate::hands::{BELT, Hands, Tool};
use crate::juice::Juice;
use crate::play::Game;
use crate::settings::Settings;
use crate::view::{Eye, View, on_screen, stone_middle};
use crate::work::Work;
use crate::{Flow, Page, Part, feed};
use bevy::prelude::*;
use bevy::window::PrimaryWindow;
use tp_core::BlockShape;
use tp_render::VoxelScene;
use tp_sim::tp_adventure::bag::amount_text;
use tp_sim::tp_adventure::{Rules, Slot, gear};
use tp_sim::tp_worldgen::{Climate, Way};
use tp_sim::{HeartState, Mode, RAISE_HEIGHT, Sim};

pub const CREAM: Color = Color::srgb(0.98, 0.95, 0.88);
pub const DIM: Color = Color::srgba(0.98, 0.95, 0.88, 0.72);
pub const WARM: Color = Color::srgb(1.0, 0.62, 0.34);
pub const PANEL: Color = Color::srgba(0.09, 0.085, 0.10, 0.74);
pub const EDGE: Color = Color::srgba(1.0, 0.95, 0.85, 0.16);

/// Every part that changes has one of these names.
#[derive(Component, Copy, Clone, Debug, PartialEq, Eq)]
pub enum Spot {
    Root,
    Cross,
    Prompt,
    Hint,
    Slot(usize),
    SlotIcon(usize),
    SlotCount(usize),
    /// How much of a tool is left.
    SlotWear(usize),
    /// Health, food and air, and what is filled of each.
    Vitals,
    BarBox(usize),
    Bar(usize),
    Clock,
    Power,
    Got(usize),
    /// Red edges after a wound.
    Hurt,
    Sign(usize),
    Card,
    MatIcon,
    MatName,
    ShapeIcon,
    ShapeName,
    GoalBox,
    Goal,
    GoalNumber,
    Said(usize),
    BannerBox,
    BannerTitle,
    BannerText,
    Marker,
    MarkerText,
    Debug,
}

pub fn words(text: impl Into<String>, size: f32, color: Color) -> impl Bundle {
    (
        Text::new(text),
        TextFont::from_font_size(size),
        TextColor(color),
        TextShadow { offset: Vec2::splat(1.5), color: Color::srgba(0.0, 0.0, 0.0, 0.55) },
    )
}

fn row(gap: f32) -> Node {
    Node { flex_direction: FlexDirection::Row, column_gap: px(gap), align_items: AlignItems::Center, ..default() }
}

fn column(gap: f32) -> Node {
    Node { flex_direction: FlexDirection::Column, row_gap: px(gap), ..default() }
}

pub(crate) fn build(app: &mut App) {
    app.add_systems(Startup, make)
        .add_systems(Update, (scale, update, slots, bars, signs, marker).chain().in_set(Part::Screen));
}

/// Signs of mods that are shown at the same time.
const SIGNS: usize = 8;

/// The same share of the screen on every monitor.
fn scale(windows: Query<&Window, With<PrimaryWindow>>, mut ui: ResMut<UiScale>) {
    let Ok(w) = windows.single() else { return };
    let want = (w.height() / 900.0).min(w.width() / 1300.0).clamp(0.5, 4.0);
    if (ui.0 - want).abs() > 0.01 {
        ui.0 = want;
    }
}

fn make(mut commands: Commands) {
    let full = Node { position_type: PositionType::Absolute, width: percent(100), height: percent(100), ..default() };
    commands.spawn((Spot::Root, full.clone(), Visibility::Hidden)).with_children(|root| {
        root.spawn((
            Spot::Hurt,
            Node { border: UiRect::all(px(26)), ..full.clone() },
            BorderColor::all(Color::NONE),
            Visibility::Hidden,
        ));
        for i in 0..SIGNS {
            root.spawn((
                Spot::Sign(i),
                words("", 17.0, CREAM),
                Node { position_type: PositionType::Absolute, padding: UiRect::axes(px(9), px(4)), ..default() },
                BackgroundColor(PANEL),
                Visibility::Hidden,
            ));
        }
        // The crosshair: two bars.
        let middle = Node { justify_content: JustifyContent::Center, align_items: AlignItems::Center, ..full.clone() };
        root.spawn((Spot::Cross, middle.clone())).with_children(|c| {
            for (w, h) in [(18.0, 2.0), (2.0, 18.0)] {
                c.spawn((
                    Node { position_type: PositionType::Absolute, width: px(w), height: px(h), ..default() },
                    BackgroundColor(Color::srgba(1.0, 1.0, 1.0, 0.85)),
                    BoxShadow::new(Color::srgba(0.0, 0.0, 0.0, 0.6), px(0), px(0), px(1), px(1)),
                ));
            }
        });
        root.spawn(middle).with_children(|c| {
            c.spawn((Spot::Prompt, words("", 20.0, CREAM), Node { margin: UiRect::top(px(76)), ..default() }));
        });
        root.spawn((
            Spot::Marker,
            Node { position_type: PositionType::Absolute, ..column(2.0) },
            Visibility::Hidden,
        ))
        .with_children(|c| {
            c.spawn((
                Node { width: px(10), height: px(10), align_self: AlignSelf::Center, ..default() },
                UiTransform::from_rotation(Rot2::degrees(45.0)),
                BackgroundColor(WARM),
            ));
            c.spawn((Spot::MarkerText, words("", 15.0, CREAM)));
        });

        // Bottom: hints, tools, material.
        let bottom = Node {
            position_type: PositionType::Absolute,
            bottom: px(18),
            width: percent(100),
            align_items: AlignItems::Center,
            ..column(10.0)
        };
        root.spawn(bottom).with_children(|b| {
            b.spawn((
                Spot::Hint,
                words("", 15.0, CREAM),
                Node { padding: UiRect::axes(px(10), px(4)), ..default() },
                BackgroundColor(Color::srgba(0.09, 0.085, 0.10, 0.5)),
            ));
            b.spawn((Spot::Vitals, row(16.0))).with_children(|v| {
                for (i, name) in ["Health", "Food", "Air"].into_iter().enumerate() {
                    v.spawn((Spot::BarBox(i), row(6.0))).with_children(|r| {
                        r.spawn(words(name, 14.0, CREAM));
                        r.spawn((
                            Node { width: px(130), height: px(13), border: UiRect::all(px(2)), ..default() },
                            BackgroundColor(PANEL),
                            BorderColor::all(EDGE),
                        ))
                        .with_children(|b| {
                            let color = [
                                Color::srgb(0.86, 0.27, 0.22),
                                Color::srgb(0.87, 0.62, 0.24),
                                Color::srgb(0.42, 0.72, 0.92),
                            ][i];
                            let node = Node { width: percent(100), height: percent(100), ..default() };
                            b.spawn((Spot::Bar(i), node, BackgroundColor(color)));
                        });
                    });
                }
            });
            b.spawn(row(6.0)).with_children(|bar| {
                for i in 0..Tool::ALL.len() {
                    bar.spawn((
                        Spot::Slot(i),
                        Node {
                            width: px(66),
                            height: px(66),
                            border: UiRect::all(px(2)),
                            justify_content: JustifyContent::Center,
                            align_items: AlignItems::Center,
                            border_radius: BorderRadius::all(px(4)),
                            ..default()
                        },
                        BackgroundColor(PANEL),
                        BorderColor::all(EDGE),
                    ))
                    .with_children(|s| {
                        s.spawn((
                            Spot::SlotIcon(i),
                            ImageNode::default(),
                            Node { width: px(48), height: px(48), ..default() },
                        ));
                        s.spawn((
                            words(format!("{}", i + 1), 13.0, DIM),
                            Node { position_type: PositionType::Absolute, left: px(5), top: px(2), ..default() },
                        ));
                        s.spawn((
                            Spot::SlotCount(i),
                            words("", 14.0, CREAM),
                            Node { position_type: PositionType::Absolute, right: px(4), bottom: px(1), ..default() },
                        ));
                        s.spawn((
                            Spot::SlotWear(i),
                            Node {
                                position_type: PositionType::Absolute,
                                left: px(5),
                                bottom: px(3),
                                width: px(0),
                                height: px(4),
                                ..default()
                            },
                            BackgroundColor(Color::srgb(0.45, 0.82, 0.38)),
                        ));
                    });
                }
            });
        });
        root.spawn((
            Spot::Card,
            Node {
                position_type: PositionType::Absolute,
                right: px(22),
                bottom: px(18),
                max_width: px(330),
                padding: UiRect::axes(px(12), px(7)),
                border: UiRect::all(px(2)),
                border_radius: BorderRadius::all(px(4)),
                ..column(4.0)
            },
            BackgroundColor(PANEL),
            BorderColor::all(EDGE),
        ))
        .with_children(|c| {
            for (icon, name) in [(Spot::MatIcon, Spot::MatName), (Spot::ShapeIcon, Spot::ShapeName)] {
                c.spawn(row(10.0)).with_children(|r| {
                    r.spawn((icon, ImageNode::default(), Node { width: px(38), height: px(38), ..default() }));
                    r.spawn((name, words("", 16.0, CREAM)));
                });
            }
        });

        // Top left: the goal.
        root.spawn((
            Spot::GoalBox,
            Node {
                position_type: PositionType::Absolute,
                left: px(22),
                top: px(18),
                max_width: px(430),
                padding: UiRect::axes(px(14), px(10)),
                border: UiRect::left(px(4)),
                ..column(4.0)
            },
            BackgroundColor(PANEL),
            BorderColor::all(WARM),
        ))
        .with_children(|c| {
            c.spawn((Spot::Goal, words("", 17.0, CREAM)));
            c.spawn((Spot::GoalNumber, words("", 15.0, WARM)));
        });

        // Top right: the time and the power of G. Below it what went into the bag.
        root.spawn(Node {
            position_type: PositionType::Absolute,
            right: px(22),
            top: px(18),
            align_items: AlignItems::FlexEnd,
            ..column(6.0)
        })
        .with_children(|c| {
            for (spot, size) in [(Spot::Clock, 16.0), (Spot::Power, 16.0)] {
                c.spawn((
                    spot,
                    words("", size, CREAM),
                    Node { padding: UiRect::axes(px(10), px(5)), ..default() },
                    BackgroundColor(PANEL),
                ));
            }
            for i in 0..5 {
                c.spawn((
                    Spot::Got(i),
                    words("", 15.0, CREAM),
                    Node { padding: UiRect::axes(px(9), px(3)), ..default() },
                    BackgroundColor(PANEL),
                ));
            }
        });

        // Left, above the tools: what the game says.
        root.spawn(Node {
            position_type: PositionType::Absolute,
            left: px(22),
            bottom: px(150),
            max_width: px(560),
            ..column(5.0)
        })
        .with_children(|c| {
            for i in 0..5 {
                c.spawn((
                    Spot::Said(i),
                    words("", 16.0, CREAM),
                    Node { padding: UiRect::axes(px(9), px(4)), ..default() },
                    BackgroundColor(PANEL),
                ));
            }
        });

        root.spawn((
            Spot::BannerBox,
            Node {
                position_type: PositionType::Absolute,
                top: percent(16),
                width: percent(100),
                align_items: AlignItems::Center,
                ..column(8.0)
            },
        ))
        .with_children(|c| {
            c.spawn((Spot::BannerTitle, words("", 46.0, CREAM)));
            c.spawn((
                Spot::BannerText,
                words("", 20.0, CREAM),
                TextLayout::justify(Justify::Center),
                Node { padding: UiRect::axes(px(16), px(8)), ..default() },
                BackgroundColor(PANEL),
            ));
        });
        root.spawn((
            Spot::Debug,
            words("", 14.0, CREAM),
            Node {
                position_type: PositionType::Absolute,
                right: px(16),
                top: px(210),
                padding: UiRect::axes(px(10), px(6)),
                ..default()
            },
            BackgroundColor(PANEL),
        ));
    });
}

/// How this Topplestone can be brought down.
fn way_words(way: Way) -> &'static str {
    match way {
        Way::Plain => "Cut the foot of the Topplestone on the hill. Its Heart wakes when it falls 8 metres.",
        Way::Chained => "The Topplestone of the Meadow hangs on four chains. Break them, then cut its foot.",
        Way::Walks => "The Topplestone of the Dunes walks. Cut two legs on the same side.",
        Way::Roots => "The Topplestone of the Jungle rests on roots. Chop or burn them on one side.",
        Way::Frozen => "Ice holds the Topplestone of the Frost. Melt it with fire or break it.",
        Way::Drowned => "The Topplestone of the Lagoon stands in the sea. Its foot is dry inside: use the door, or dive.",
        Way::Buried => "The Topplestone of the Ashland hides in a mountain, over a shaft. Break its four bridges.",
    }
}

fn land(c: Climate) -> &'static str {
    match c {
        Climate::Meadow => "Meadow",
        Climate::Dunes => "Dunes",
        Climate::Jungle => "Jungle",
        Climate::Frost => "Frost",
        Climate::Lagoon => "Lagoon",
        Climate::Ashland => "Ashland",
    }
}

/// Metres to a place. Around a planet the way is longer than the straight line through it.
fn way_length(info: &tp_core::WorldInfo, eye: Vec3, p: Vec3) -> f32 {
    let straight = p.distance(eye);
    if !info.is_planet() || straight < 90.0 {
        return straight;
    }
    let angle = eye.normalize_or(Vec3::Y).dot(p.normalize_or(Vec3::Y)).clamp(-1.0, 1.0).acos();
    straight.max(angle * eye.length())
}

/// Morning, day, evening or night where the player is. On a planet each place has its own.
fn time_of_day(sim: &Sim, eye: Vec3) -> &'static str {
    let up = sim.world().info().up_at(eye);
    let (rules, now) = (sim.rules(), *sim.clock());
    let mut soon = now;
    soon.seconds += 1.0;
    let high = now.sun_height(rules, up);
    let rises = soon.sun_height(rules, up) > high;
    match high {
        h if h < -0.1 => "night",
        h if h < 0.3 && rises => "morning",
        h if h < 0.3 => "evening",
        _ => "day",
    }
}

/// "Hearts 2 of 6", where there is more than one.
fn hearts_words(sim: &Sim) -> String {
    let all = sim.hearts().len();
    let up = sim.hearts().iter().filter(|h| h.raised).count();
    if all > 1 { format!("Hearts {up} of {all}    ") } else { String::new() }
}

/// The next step of the goal, and the number that matters for it. Only advice: nothing in the
/// game waits for it.
pub fn goal_words(sim: &Sim, eye: Vec3) -> (String, String) {
    let (goal, marks) = (sim.goal(), sim.landmarks());
    if let Some(left) = goal.quake_left {
        return ("The ground shakes. Your tower has to hold.".into(), format!("{:.0} s", left.ceil()));
    }
    let info = sim.world().info();
    // Around a planet the way is longer than the straight line through it.
    let metres = |p: Vec3| {
        way_length(info, eye, p)
    };
    let far = |p: Vec3| format!("{}{:.0} m away", hearts_words(sim), metres(p));
    if sim.core_is_awake() && !matches!(goal.heart, HeartState::Falling { .. }) {
        let words = if info.height(eye) < 0.0 {
            "This is the middle of the world. Down points to every side."
        } else {
            "All Hearts beat. Dig down to the glowing middle of the planet, or build what you like."
        };
        return (words.into(), hearts_words(sim).trim().into());
    }
    let best = if goal.best_height > 0.0 { format!("Best tower: {:.1} m", goal.best_height) } else { String::new() };
    let held = match goal.heart {
        HeartState::Awake { body } => sim.held() == Some(body),
        _ => false,
    };
    match goal.heart {
        HeartState::Asleep { .. } => {
            let way = sim.busy_heart().and_then(|i| marks.stones.get(i)).map_or(Way::Plain, |s| s.way);
            (way_words(way).into(), sim.heart_place().map_or(String::new(), far))
        }
        HeartState::Falling { .. } if sim.stone_walks() => {
            (way_words(Way::Walks).into(), sim.heart_place().map_or(String::new(), far))
        }
        HeartState::Falling { .. } => ("Timber!".into(), String::new()),
        HeartState::Lost { seconds_left } => {
            ("The sea brings the Heart back to the beach.".into(), format!("{:.0} s", seconds_left.ceil()))
        }
        HeartState::Awake { .. } if held => (
            "Bring the Heart to the Hearth, the stone ring with the bell.".into(),
            if marks.hearth.distance(eye) < marks.hearth_radius {
                let high = sim.heart_place().map_or(0.0, |p| info.height(p) - info.height(marks.hearth));
                format!("Put it on something {RAISE_HEIGHT:.0} m high. Now: {:.1} m", high.max(0.0))
            } else {
                far(marks.hearth)
            },
        ),
        HeartState::Awake { .. } if goal.in_ring && goal.heart_height >= RAISE_HEIGHT - 0.12 => (
            if goal.raised { "The Heart is raised. Build higher and ring again." } else { "High enough. Ring the bell." }
                .into(),
            if best.is_empty() { format!("{:.1} m", goal.heart_height) } else { best },
        ),
        HeartState::Awake { .. } if goal.in_ring => (
            format!("Build a tower here, {RAISE_HEIGHT:.0} m high, and put the Heart on top."),
            format!("The Heart is at {:.1} m", goal.heart_height.max(0.0)),
        ),
        HeartState::Awake { .. } => {
            ("The Heart is awake. Pick it up.".into(), sim.heart_place().map_or(String::new(), far))
        }
        HeartState::None => ("Build what you like.".into(), best),
    }
}

fn hint(sim: &Sim, h: &Hands) -> &'static str {
    if sim.held().is_some() || sim.held_beast().is_some() {
        return "Left: throw    Right: put down    Wheel: closer, further    R: turn";
    }
    if let Some(s) = &h.stroke {
        return if s.is_floor(sim.world().down_at(s.lo() * 4)) {
            "Let go: build the floor    R: wall instead    Left: stop"
        } else {
            "Let go: build the wall    R: other direction    Left: stop"
        };
    }
    if sim.mode() == Mode::Adventure && h.tool != Tool::Machines {
        return adventure_hint(sim, h);
    }
    match h.tool {
        Tool::Thing => "",
        Tool::Machines => match Work::find(&h.work) {
            Work::Part(_) => "Right: place    Left: remove    E: use    R: turn    F: next    Tab: all parts and buildings",
            Work::Rope => "Right: first end, then second end    Left: cut a rope    F: next    Tab: all",
            Work::Wire => "Right: a switch, then what it works    F: next    Tab: all",
            Work::Stamp(_) => "Right: build all of it    R: turn    Shift + R: mirror    F: next    Tab: all",
            Work::Copy => "Right: first corner, then second corner    F: next    Tab: all",
        },
        Tool::Hand => "Left: push    Right: pick up    E: use",
        Tool::Pick => "Left: bite    Right: long flat cut",
        Tool::Builder => "Right: place    Shift + drag: wall or floor    Left: remove    R: turn    F: shape    Tab: materials",
        Tool::Chisel => "Right: place one voxel    Left: remove one    Tab: materials",
        Tool::Jar => "Left: throw    Right: put down    F: other jar",
        Tool::Torch => "Left: light it    Right: place a lamp",
        Tool::Bucket => "Left: pour    Right: fill",
    }
}

fn adventure_hint(sim: &Sim, h: &Hands) -> &'static str {
    let rules = sim.rules();
    let Some(s) = sim.adventure().held() else {
        return "Left: hit    Right: pick up    Tab: bag and crafting";
    };
    if let Some(t) = rules.tools.get(&s.key) {
        return if t.shot.is_some() {
            "Left: hit    Right: shoot    Tab: bag and crafting"
        } else {
            "Left: hit    Right: pick up    Tab: bag and crafting"
        };
    }
    if h.tool.builds() {
        return "Left: hit    Right: place    R: turn    F: shape    Shift + drag: wall    Tab: bag and crafting";
    }
    let Some(i) = rules.items.get(&s.key) else { return "Right: put it down    Tab: bag and crafting" };
    if i.food.is_some() {
        "Right: eat, or feed a creature    Tab: bag and crafting"
    } else if i.plant.is_some() {
        "Right: plant it    Tab: bag and crafting"
    } else if i.light.is_some() {
        "Right or T: light it, put it out    Tab: bag and crafting"
    } else if i.guard.is_some() {
        "Right: take it on the arm    Tab: bag and crafting"
    } else if i.places.is_some() {
        "Right: put it down    Tab: bag and crafting"
    } else {
        "Left: hit    Tab: bag and crafting"
    }
}

/// Share of a tool that is left, for the green bar. `None` = it never wears.
pub fn wear_left(sim: &Sim, s: &Slot) -> Option<f32> {
    let rules = sim.rules();
    let most = match rules.tools.get(&s.key) {
        Some(t) => gear::uses(rules, t, s.level)? as f32,
        None => rules.items.get(&s.key)?.guard.as_ref()?.lasts,
    };
    Some((1.0 - s.wear as f32 / most.max(1.0)).clamp(0.0, 1.0))
}

/// The number on a thing of the bag: blocks of a material, or pieces.
pub fn count_text(sim: &Sim, s: &Slot) -> String {
    let rules = sim.rules();
    if rules.tools.contains_key(&s.key) || s.count == 1 && sim.mats().find(&s.key).is_none() {
        return if s.level > 0 { format!("+{}", s.level) } else { String::new() };
    }
    let text = amount_text(rules, &s.key, s.count);
    text.split(' ').next().unwrap_or("").to_string()
}

/// The name of a thing, material or group.
pub fn name_of(rules: &Rules, key: &str) -> String {
    let name = rules.name(key);
    // Without an entry it is the key: "oak_log".
    let known = name.starts_with(|c: char| c.is_uppercase()) || name.contains(' ');
    if known { name.to_string() } else { nice(name) }
}

/// "3 Berries", "2.5 blocks of Stone".
pub fn some_of(rules: &Rules, key: &str, count: u32) -> String {
    let name = name_of(rules, key);
    match (rules.unit(key), count) {
        (1, 1) => name,
        (1, n) => format!("{n} {name}"),
        _ => format!("{} of {name}", amount_text(rules, key, count)),
    }
}

/// "core:oak_log" becomes "Oak log".
pub fn nice(key: &str) -> String {
    let name = key.split_once(':').map_or(key, |k| k.1).replace('_', " ");
    let mut c = name.chars();
    c.next().map_or(String::new(), |f| f.to_uppercase().chain(c).collect())
}

pub fn shape_name(s: BlockShape) -> &'static str {
    match s {
        BlockShape::Cube => "Cube",
        BlockShape::Slab => "Slab",
        BlockShape::Step => "Step",
        BlockShape::Beam => "Beam",
        BlockShape::Post => "Post",
        BlockShape::Wedge => "Wedge",
        BlockShape::Quarter => "Quarter round",
    }
}

#[allow(clippy::type_complexity, clippy::too_many_arguments)]
fn update(
    time: Res<Time>,
    flow: Res<Flow>,
    settings: Res<Settings>,
    game: Option<Res<Game>>,
    hands: Res<Hands>,
    juice: Res<Juice>,
    view: Res<View>,
    scene: Res<VoxelScene>,
    feed: Res<feed::Feed>,
    eyes: Query<&Transform, With<Eye>>,
    mut spots: Query<(&Spot, &mut Visibility, Option<&mut Text>, Option<&mut TextColor>, Option<&mut BackgroundColor>)>,
    mut pace: Local<f32>,
) {
    let on = matches!(flow.page, Page::Play | Page::Pick);
    let adventure = game.as_ref().is_some_and(|g| g.started && g.sim.mode() == Mode::Adventure);
    let eye = eyes.iter().next().map_or(Vec3::ZERO, |t| t.translation);
    *pace += (time.delta_secs() - *pace) * 0.05;
    let playing = game.as_ref().filter(|g| g.started);
    let goal = playing.map(|g| goal_words(&g.sim, eye));
    for (spot, mut seen, text, color, back) in &mut spots {
        // The words are shown behind every page: they tell why something did not work.
        let say = |s: &str| {
            if let Some(mut t) = text
                && t.0 != s
            {
                t.0 = s.to_string();
            }
        };
        let show = match *spot {
            Spot::Root => true,
            Spot::Cross => on && flow.page == Page::Play,
            Spot::Prompt => {
                let falls = view.would_fall;
                let words = match &hands.prompt {
                    Some(p) => p.clone(),
                    None if view.no_room() => "It does not fit here".to_string(),
                    None if hands.first_end.is_some() => "Now the second place".to_string(),
                    None if falls.0 > 0 && falls.1 > 1 => format!("{} of {} blocks would fall", falls.0, falls.1),
                    None if falls.0 > 0 => "It would fall".to_string(),
                    None => String::new(),
                };
                say(&words);
                if let Some(mut c) = color {
                    c.0 = if hands.prompt.is_some() { CREAM } else { Color::srgb(1.0, 0.55, 0.45) };
                }
                flow.page == Page::Play && !words.is_empty()
            }
            Spot::Hint => {
                if let Some(g) = playing {
                    say(hint(&g.sim, &hands));
                }
                flow.page == Page::Play && settings.hints
            }
            Spot::Slot(_) => on,
            Spot::SlotCount(i) => {
                let slot = game.as_ref().filter(|_| adventure && i < BELT).and_then(|g| {
                    g.sim.adventure().bag.get(i).map(|s| count_text(&g.sim, s))
                });
                say(slot.as_deref().unwrap_or(""));
                on
            }
            Spot::Vitals => on && adventure,
            Spot::BarBox(2) => {
                // Air only matters under water.
                game.as_ref().is_some_and(|g| {
                    g.sim.adventure().vitals.breath < g.sim.rules().numbers.health.breath_seconds - 0.1
                })
            }
            Spot::Clock => {
                let time = playing.filter(|g| adventure || g.sim.world().info().is_planet());
                if let Some(g) = time {
                    let (rules, clock) = (g.sim.rules(), g.sim.clock());
                    say(&format!("Day {}    {}", clock.day(rules), time_of_day(&g.sim, eye)));
                }
                on && time.is_some()
            }
            Spot::Power => {
                let power = playing.and_then(|g| Some((g, hands.chosen_power(&g.sim)?)));
                if let Some((g, p)) = power {
                    let (name, _) = crate::juice::power_text(p);
                    let wait = g.sim.power_wait(p);
                    say(&if wait > 0.0 { format!("G  {name}    {:.0} s", wait.ceil()) } else { format!("G  {name}") });
                    if let Some(mut c) = color {
                        c.0 = if wait > 0.0 { DIM } else { CREAM };
                    }
                }
                on && power.is_some()
            }
            Spot::Got(i) => {
                let line = juice.got.get(i).zip(game.as_ref());
                if let Some((g, game)) = line {
                    say(&format!("+ {}", some_of(game.sim.rules(), &g.0, g.1)));
                }
                on && line.is_some()
            }
            Spot::Card => on && (hands.tool.builds() || hands.tool == Tool::Machines),
            Spot::GoalBox => on && settings.hints && goal.is_some(),
            Spot::Goal | Spot::GoalNumber => {
                let words = goal.as_ref().map_or("", |g| if *spot == Spot::Goal { &g.0 } else { &g.1 });
                say(words);
                on && settings.hints && !words.is_empty()
            }
            Spot::Said(i) => {
                let line = juice.said.get(i);
                say(line.map_or("", |l| l.0.as_str()));
                let left = line.map_or(0.0, |l| l.1.min(1.0));
                if let Some(mut c) = color {
                    c.0 = CREAM.with_alpha(left);
                }
                if let Some(mut b) = back {
                    b.0 = PANEL.with_alpha(0.74 * left);
                }
                line.is_some()
            }
            Spot::BannerBox => on && juice.banner.left > 0.0,
            Spot::BannerTitle | Spot::BannerText => {
                let title = *spot == Spot::BannerTitle;
                say(if title { &juice.banner.title } else { &juice.banner.text });
                let left = juice.banner.left.min(1.0);
                if let Some(mut c) = color {
                    c.0 = CREAM.with_alpha(left);
                }
                if let (Some(mut b), false) = (back, title) {
                    b.0 = PANEL.with_alpha(0.74 * left);
                }
                on && left > 0.0
            }
            Spot::Debug => {
                if flow.debug && let Some(g) = &game {
                    let s = g.sim.stats();
                    say(&format!(
                        "{:.0} pictures per second\ncard {} ms    step {:.1} ms\nbodies {} + {}    grids {}\ncells {} + {}    fire {}\nbricks waiting {}    pool {}\n{:.1} {:.1} {:.1}    world {}",
                        1.0 / pace.max(1e-4),
                        // Browsers do not tell.
                        scene.gpu_ms().map_or("?".into(), |ms| format!("{ms:.1}")),
                        g.step_ms,
                        s.bodies,
                        s.waiting_pieces,
                        feed.moving_grids(),
                        s.cells,
                        s.cells_waiting,
                        s.burning,
                        scene.waiting(),
                        scene.pool_used(),
                        eye.x,
                        eye.y,
                        eye.z,
                        g.sim.config().seed,
                    ));
                }
                flow.debug
            }
            _ => continue,
        };
        let want = if show { Visibility::Inherited } else { Visibility::Hidden };
        seen.set_if_neq(want);
    }
}

/// Bars, red edges and the wear of tools: everything whose size or edge changes.
fn bars(
    game: Option<Res<Game>>,
    juice: Res<Juice>,
    mut nodes: Query<(&Spot, &mut Node, &mut BackgroundColor), Without<Text>>,
    mut edges: Query<(&Spot, &mut BorderColor, &mut Visibility)>,
) {
    let Some(game) = game else { return };
    let sim = &game.sim;
    let adventure = game.started && sim.mode() == Mode::Adventure;
    let (v, n) = (&sim.adventure().vitals, &sim.rules().numbers);
    for (spot, mut node, mut color) in &mut nodes {
        let want = match *spot {
            Spot::Bar(i) => {
                let share = [v.health / n.health.max, v.food / 100.0, v.breath / n.health.breath_seconds][i];
                percent((share.clamp(0.0, 1.0) * 200.0).round() * 0.5)
            }
            Spot::SlotWear(i) => {
                let slot = sim.adventure().bag.get(i).filter(|_| adventure && i < BELT);
                let left = slot.and_then(|s| wear_left(sim, s)).filter(|l| *l < 0.995);
                let red = left.is_some_and(|l| l < 0.2);
                color.set_if_neq(BackgroundColor(if red { WARM } else { Color::srgb(0.45, 0.82, 0.38) }));
                left.map_or(px(0), |l| px((l * 52.0).round().max(2.0)))
            }
            _ => continue,
        };
        if node.width != want {
            node.width = want;
        }
    }
    for (spot, mut edge, mut seen) in &mut edges {
        if *spot == Spot::Hurt {
            edge.set_if_neq(BorderColor::all(Color::srgba(0.75, 0.05, 0.02, (juice.hurt * 0.55 * 50.0).round() / 50.0)));
            seen.set_if_neq(if juice.hurt > 0.0 { Visibility::Inherited } else { Visibility::Hidden });
        }
    }
}

/// Texts that mods put into the world.
fn signs(
    flow: Res<Flow>,
    settings: Res<Settings>,
    juice: Res<Juice>,
    eyes: Query<&Transform, With<Eye>>,
    root: Query<(&Spot, &ComputedNode), Without<Text>>,
    mut signs: Query<(&Spot, &mut Node, &mut Visibility, &mut Text)>,
) {
    let Some(eye) = eyes.iter().next() else { return };
    let Some(size) = root.iter().find(|r| *r.0 == Spot::Root).map(|r| r.1.size * r.1.inverse_scale_factor) else {
        return;
    };
    for (spot, mut node, mut seen, mut text) in &mut signs {
        let Spot::Sign(i) = *spot else { continue };
        let mut show = false;
        if let Some((words, at, _)) = juice.signs.get(i).filter(|s| s.1.distance(eye.translation) < 40.0) {
            let (p, front) = on_screen(eye, settings.view_degrees, size.x / size.y.max(1.0), *at);
            show = flow.page.runs() && front && p.cmpge(Vec2::ZERO).all() && p.cmple(Vec2::ONE).all();
            if show {
                (node.left, node.top) = (px(p.x * size.x), px(p.y * size.y));
                if text.0 != *words {
                    text.0 = words.clone();
                }
            }
        }
        seen.set_if_neq(if show { Visibility::Inherited } else { Visibility::Hidden });
    }
}

/// Icons and the frame of the chosen tool.
fn slots(
    game: Option<Res<Game>>,
    hands: Res<Hands>,
    art: Res<Art>,
    mut frames: Query<(&Spot, &mut BorderColor, &mut BackgroundColor)>,
    mut icons: Query<(&Spot, &mut ImageNode)>,
    mut texts: Query<(&Spot, &mut Text)>,
) {
    let Some(game) = game else { return };
    let sim = &game.sim;
    let adventure = game.started && sim.mode() == Mode::Adventure;
    let bag = &sim.adventure().bag;
    for (spot, mut edge, mut back) in &mut frames {
        if let Spot::Slot(i) = spot {
            let mine = if adventure && *i < BELT {
                hands.tool != Tool::Machines && sim.adventure().hand == *i
            } else {
                Tool::ALL[*i] == hands.tool
            };
            edge.set_if_neq(BorderColor::all(if mine { WARM } else { EDGE }));
            back.set_if_neq(BackgroundColor(if mine { Color::srgba(0.30, 0.20, 0.14, 0.86) } else { PANEL }));
        }
    }
    let mat = hands.material(sim);
    let cold = hands.jar_name(sim).is_some_and(|j| feed::is_cold(sim, &j));
    let shape = BlockShape::ALL.iter().position(|s| *s == hands.shape).unwrap_or(0);
    let work = (hands.tool == Tool::Machines).then(|| Work::find(&hands.work));
    let none = Handle::default();
    for (spot, mut image) in &mut icons {
        let want = match *spot {
            Spot::SlotIcon(i) if adventure && i < BELT => {
                Some(bag.get(i).and_then(|s| art.things.get(&s.key)).unwrap_or(&none))
            }
            Spot::MatIcon if work.is_some() => art.works.get(&hands.work),
            Spot::ShapeIcon if work.is_some() => art.tools.get(7),
            Spot::SlotIcon(2) => art.mats.get(&mat),
            Spot::SlotIcon(4) if cold => Some(&art.frost_jar),
            Spot::SlotIcon(i) => art.tools.get(i),
            Spot::MatIcon => art.mats.get(&mat),
            Spot::ShapeIcon => art.shapes.get(if hands.tool == Tool::Chisel { 0 } else { shape }),
            _ => None,
        };
        if let Some(want) = want
            && image.image != *want
        {
            image.image = want.clone();
            // An empty place shows nothing instead of a white square.
            image.color = if *want == none { Color::NONE } else { Color::WHITE };
        }
    }
    for (spot, mut text) in &mut texts {
        let want = match (spot, &work) {
            (Spot::MatName, Some(w)) => w.name(sim),
            (Spot::ShapeName, Some(w)) => w.text(sim),
            (s, _) => match s {
            Spot::MatName => nice(&sim.mats().get(mat).key),
            Spot::ShapeName if hands.tool == Tool::Chisel => "One voxel".into(),
            Spot::ShapeName => shape_name(hands.shape).into(),
            _ => continue,
            },
        };
        if text.0 != want {
            text.0 = want;
        }
    }
}

/// A place on the ground toward `p` that the eye can see: the shortest way around the planet.
fn over_the_edge(eye: Vec3, p: Vec3) -> Vec3 {
    let up = eye.normalize_or(Vec3::Y);
    let angle = up.dot(p.normalize_or(Vec3::Y)).clamp(-1.0, 1.0).acos();
    if angle < 0.12 {
        return p;
    }
    let along = (p - up * p.dot(up)).normalize_or(tp_core::sides_of(up)[0]);
    eye + (along * 40.0) + up * 2.0
}

/// A small sign over the awake Heart, or over the Hearth while the player carries it. On the
/// planet it also shows the way to the next Topplestone.
fn marker(
    flow: Res<Flow>,
    settings: Res<Settings>,
    game: Option<Res<Game>>,
    eyes: Query<&Transform, With<Eye>>,
    root: Query<(&Spot, &ComputedNode), Without<Text>>,
    mut signs: Query<(&Spot, &mut Node, &mut Visibility), Without<Text>>,
    mut texts: Query<(&Spot, &mut Text)>,
) {
    let (Some(game), Some(eye)) = (game, eyes.iter().next()) else { return };
    let Some(size) = root.iter().find(|r| *r.0 == Spot::Root).map(|r| r.1.size * r.1.inverse_scale_factor) else {
        return;
    };
    let sim = &game.sim;
    let place = match sim.goal().heart {
        _ if !settings.hints || !game.started || flow.page != Page::Play => None,
        HeartState::Awake { body } if sim.held() == Some(body) => {
            let marks = sim.landmarks();
            let far = marks.hearth.distance(eye.translation) > marks.hearth_radius;
            far.then_some((marks.hearth + sim.player().up * 3.0, "Hearth"))
        }
        HeartState::Awake { .. } => sim.heart_place().map(|p| (p + sim.player().up * 0.7, "Heart")),
        HeartState::Asleep { .. } if sim.hearts().len() > 1 => {
            let stone = sim.busy_heart().and_then(|i| Some((i, sim.landmarks().stones.get(i)?)));
            stone.map(|(i, s)| {
                let r = sim.landmarks().regions.iter().find(|r| r.stone == i);
                (stone_middle(sim, s), r.map_or("Topplestone", |r| land(r.climate)))
            })
        }
        _ => None,
    };
    // What lies behind the curve of the planet is pulled up to the horizon.
    let info = sim.world().info();
    let place = place.map(|(p, name)| (if info.is_planet() { over_the_edge(eye.translation, p) } else { p }, p, name));
    let place = place.filter(|p| p.1.distance(eye.translation) > 4.0);
    let shown = place.map(|p| (on_screen(eye, settings.view_degrees, size.x / size.y.max(1.0), p.0), p));
    for (spot, mut node, mut seen) in &mut signs {
        if *spot != Spot::Marker {
            continue;
        }
        let ok = shown.filter(|((at, front), _)| *front && at.cmpge(Vec2::ZERO).all() && at.cmple(Vec2::ONE).all());
        seen.set_if_neq(if ok.is_some() { Visibility::Inherited } else { Visibility::Hidden });
        if let Some(((at, _), _)) = ok {
            node.left = px(at.x * size.x - 40.0);
            node.top = px(at.y * size.y - 30.0);
        }
    }
    if let Some((_, (_, p, name))) = shown {
        let want = format!("{name} {:.0} m", way_length(info, eye.translation, p));
        for (spot, mut text) in &mut texts {
            if *spot == Spot::MarkerText && text.0 != want {
                text.0 = want.clone();
            }
        }
    }
}

//! What lies over the picture while playing: crosshair, tools, goal, words.

use crate::flow::Art;
use crate::hands::{Hands, Tool};
use crate::juice::Juice;
use crate::play::Game;
use crate::settings::Settings;
use crate::view::{Eye, View, on_screen};
use crate::{Flow, Page, Part, feed};
use bevy::prelude::*;
use bevy::window::PrimaryWindow;
use tp_core::BlockShape;
use tp_render::VoxelScene;
use tp_sim::{HeartState, RAISE_HEIGHT, Sim};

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
        .add_systems(Update, (scale, update, slots, marker).chain().in_set(Part::Screen));
}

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
                top: px(12),
                padding: UiRect::axes(px(10), px(6)),
                ..default()
            },
            BackgroundColor(PANEL),
        ));
    });
}

/// The next step of the goal, and the number that matters for it. Only advice: nothing in the
/// game waits for it.
pub fn goal_words(sim: &Sim, eye: Vec3) -> (String, String) {
    let (goal, marks) = (sim.goal(), sim.landmarks());
    if let Some(left) = goal.quake_left {
        return ("The ground shakes. Your tower has to hold.".into(), format!("{:.0} s", left.ceil()));
    }
    let far = |p: Vec3| format!("{:.0} m away", p.distance(eye));
    let best = if goal.best_height > 0.0 { format!("Best tower: {:.1} m", goal.best_height) } else { String::new() };
    let held = match goal.heart {
        HeartState::Awake { body } => sim.held() == Some(body),
        _ => false,
    };
    match goal.heart {
        HeartState::Asleep { .. } => (
            "Cut the foot of the Topplestone on the hill. Its Heart wakes when it falls 8 metres.".into(),
            sim.heart_place().map_or(String::new(), far),
        ),
        HeartState::Falling { .. } => ("Timber!".into(), String::new()),
        HeartState::Lost { seconds_left } => {
            ("The sea brings the Heart back to the beach.".into(), format!("{:.0} s", seconds_left.ceil()))
        }
        HeartState::Awake { .. } if held => (
            "Bring the Heart to the Hearth, the stone ring with the bell.".into(),
            if marks.hearth.distance(eye) < marks.hearth_radius {
                format!("Put it on something {RAISE_HEIGHT:.0} m high. Now: {:.1} m", goal.heart_height.max(0.0))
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
        return if s.is_floor(sim.player().down) {
            "Let go: build the floor    R: wall instead    Left: stop"
        } else {
            "Let go: build the wall    R: other direction    Left: stop"
        };
    }
    match h.tool {
        Tool::Hand => "Left: push    Right: pick up    E: use",
        Tool::Pick => "Left: bite    Right: long flat cut",
        Tool::Builder => "Right: place    Shift + drag: wall or floor    Left: remove    R: turn    F: shape    Tab: materials",
        Tool::Chisel => "Right: place one voxel    Left: remove one    Tab: materials",
        Tool::Jar => "Left: throw    Right: put down    F: other jar",
        Tool::Torch => "Left: light it    Right: place a lamp",
        Tool::Bucket => "Left: pour    Right: fill",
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
                let words = match hands.prompt {
                    Some(p) => p.to_string(),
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
                on && settings.hints
            }
            Spot::Slot(_) => on,
            Spot::Card => on && hands.tool.builds(),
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
                        "{:.0} pictures per second\ncard {} ms    step {:.1} ms\nbodies {} + {}    grids {}\ncells {} + {}    fire {}\nbricks waiting {}    pool {}\n{:.1} {:.1} {:.1}    island {}",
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
    for (spot, mut edge, mut back) in &mut frames {
        if let Spot::Slot(i) = spot {
            let mine = Tool::ALL[*i] == hands.tool;
            edge.set_if_neq(BorderColor::all(if mine { WARM } else { EDGE }));
            back.set_if_neq(BackgroundColor(if mine { Color::srgba(0.30, 0.20, 0.14, 0.86) } else { PANEL }));
        }
    }
    let mat = hands.material(sim);
    let cold = hands.jar_name(sim).is_some_and(|j| feed::is_cold(sim, &j));
    let shape = BlockShape::ALL.iter().position(|s| *s == hands.shape).unwrap_or(0);
    for (spot, mut image) in &mut icons {
        let want = match *spot {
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
        }
    }
    for (spot, mut text) in &mut texts {
        let want = match spot {
            Spot::MatName => nice(&sim.mats().get(mat).key),
            Spot::ShapeName if hands.tool == Tool::Chisel => "One voxel".into(),
            Spot::ShapeName => shape_name(hands.shape).into(),
            _ => continue,
        };
        if text.0 != want {
            text.0 = want;
        }
    }
}

/// A small sign over the awake Heart, or over the Hearth while the player carries it.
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
            far.then_some((marks.hearth + sim.player().down.up() * 3.0, "Hearth"))
        }
        HeartState::Awake { .. } => sim.heart_place().map(|p| (p + sim.player().down.up() * 0.7, "Heart")),
        _ => None,
    };
    let place = place.filter(|p| p.0.distance(eye.translation) > 4.0);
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
    if let Some((_, (p, name))) = shown {
        let want = format!("{name} {:.0} m", p.distance(eye.translation));
        for (spot, mut text) in &mut texts {
            if *spot == Spot::MarkerText && text.0 != want {
                text.0 = want.clone();
            }
        }
    }
}

//! The pages: title, saved islands, options, help, pause, and the choice of materials.
//!
//! The mouse is compared with the buttons here and not by Bevy's picking, which is switched off
//! in this build. So the tests can press every button without a window.

use crate::flow::{self, Art, Flow, Job, Page};
use crate::hands::{Hands, Tool};
use crate::hud::{CREAM, DIM, EDGE, PANEL, WARM, nice, words};
use crate::juice::Juice;
use crate::play::Game;
use crate::settings::{Flip, Knob, Settings};
use crate::sounds::Cues;
use crate::{Part, feed::Feed, web};
use bevy::prelude::*;
use std::path::PathBuf;
use tp_core::{BlockShape, Mat};
use tp_render::VoxelScene;
use tp_sound::Sound;

/// Where the mouse is, in pixels of the picture. The window writes it, or a test.
#[derive(Resource, Default)]
pub struct Pointer {
    pub at: Option<Vec2>,
}

/// What a button does.
#[derive(Component, Clone, Debug, PartialEq)]
pub enum Act {
    PlayThis,
    OtherIsland,
    Open(PathBuf),
    Go(Page),
    Back,
    Save,
    Load,
    ToTitle,
    Quit,
    Mat(Mat),
    Shape(BlockShape),
    Flip(Flip),
    /// Pulled with the mouse.
    Slide(Knob),
}

#[derive(Component)]
struct PageRoot;

/// Text that follows a setting.
#[derive(Component, Clone, Copy)]
enum Shows {
    Knob(Knob),
    Flip(Flip),
    /// The name of the material under the mouse.
    Over,
}

/// The filled part of a slider.
#[derive(Component)]
struct Fill(Knob);

pub(crate) fn build(app: &mut App) {
    app.init_resource::<Pointer>()
        .add_systems(Update, (press, refresh, follow).chain().in_set(Part::Screen));
}

const BUTTON: Color = Color::srgba(0.16, 0.145, 0.15, 0.90);
const BUTTON_OVER: Color = Color::srgba(0.36, 0.23, 0.15, 0.95);

fn button(c: &mut ChildSpawnerCommands, text: &str, act: Act) {
    c.spawn((
        act,
        Node {
            width: px(330),
            height: px(46),
            border: UiRect::all(px(2)),
            justify_content: JustifyContent::Center,
            align_items: AlignItems::Center,
            border_radius: BorderRadius::all(px(4)),
            ..default()
        },
        BackgroundColor(BUTTON),
        BorderColor::all(EDGE),
    ))
    .with_children(|b| {
        b.spawn(words(text, 20.0, CREAM));
    });
}

fn panel(gap: f32) -> impl Bundle {
    (
        Node {
            flex_direction: FlexDirection::Column,
            row_gap: px(gap),
            padding: UiRect::all(px(26)),
            border: UiRect::all(px(2)),
            border_radius: BorderRadius::all(px(6)),
            align_items: AlignItems::Center,
            ..default()
        },
        BackgroundColor(PANEL),
        BorderColor::all(EDGE),
    )
}

const HELP: [(&str, &str); 20] = [
    ("W A S D", "walk"),
    ("Shift", "run"),
    ("Space", "jump, twice: fly"),
    ("Space / C", "up and down in the air"),
    ("1 to 7, wheel", "choose a tool"),
    ("Left, right", "use the tool"),
    ("E", "door, lever, chest, bell, pick up"),
    ("Tab", "materials and shapes"),
    ("F", "next shape or jar"),
    ("R, Shift + R", "turn, tip over"),
    ("Shift + right drag", "whole wall or floor"),
    ("Middle, Alt + left", "take the material you see"),
    ("V (hold)", "green stands well, red is at its limit"),
    ("Ctrl + Z / Y", "undo, redo (50 steps)"),
    ("Esc", "pause"),
    ("F1", "this page"),
    ("F2", "goal and hints on or off"),
    ("F3", "numbers for the curious"),
    ("F5, F9", "save, load"),
    ("F11", "full screen"),
];

/// Makes the page again when another one is shown, or when its lists changed.
fn refresh(
    flow: Res<Flow>,
    art: Res<Art>,
    game: Option<Res<Game>>,
    hands: Res<Hands>,
    settings: Res<Settings>,
    old: Query<Entity, With<PageRoot>>,
    mut shown: Local<Option<(Page, u32)>>,
    mut commands: Commands,
) {
    if *shown == Some((flow.page, flow.version)) {
        return;
    }
    *shown = Some((flow.page, flow.version));
    old.iter().for_each(|e| commands.entity(e).despawn());
    if flow.page == Page::Play {
        return;
    }
    let dark = match flow.page {
        Page::Title => 0.0,
        Page::Pick => 0.12,
        Page::Wait => 0.45,
        _ => 0.38,
    };
    let root = Node {
        position_type: PositionType::Absolute,
        width: percent(100),
        height: percent(100),
        flex_direction: FlexDirection::Column,
        justify_content: JustifyContent::Center,
        align_items: AlignItems::Center,
        row_gap: px(20),
        ..default()
    };
    let desktop = flow.places.is_some();
    let web = cfg!(target_arch = "wasm32");
    commands
        .spawn((PageRoot, root, GlobalZIndex(5), BackgroundColor(Color::srgba(0.03, 0.03, 0.05, dark))))
        .with_children(|r| match flow.page {
            Page::Play => {}
            Page::Wait => {
                r.spawn(words("Making the island ...", 30.0, CREAM));
            }
            Page::Title => {
                r.spawn((ImageNode::new(art.title.clone()), Node { width: px(880), height: px(152), ..default() }));
                r.spawn(words("Topple theirs. Raise yours.", 24.0, CREAM));
                r.spawn((Node { height: px(14), ..default() },));
                r.spawn(panel(10.0)).with_children(|p| {
                    let islands = flow.places.as_ref().map(|p| p.islands()).unwrap_or_default();
                    if let Some((seed, dir)) = islands.first() {
                        button(p, &format!("Continue island {seed}"), Act::Open(dir.clone()));
                    }
                    button(p, "Play this island", Act::PlayThis);
                    button(p, "Show me another one", Act::OtherIsland);
                    if islands.len() > 1 {
                        button(p, "Saved islands", Act::Go(Page::Islands));
                    }
                    button(p, "Options", Act::Go(Page::Options));
                    button(p, "Keys", Act::Go(Page::Help));
                    if !web {
                        button(p, "Quit", Act::Quit);
                    }
                });
                let seed = game.as_ref().map_or(0, |g| g.sim.config().seed);
                let line = match (desktop, web) {
                    (true, _) => format!("Island {seed}"),
                    (_, true) => format!("Island {seed}. The browser version cannot save."),
                    _ => format!("Island {seed}. Nothing is saved."),
                };
                r.spawn(words(line, 15.0, DIM));
            }
            Page::Islands => {
                r.spawn(panel(10.0)).with_children(|p| {
                    p.spawn(words("Saved islands", 28.0, CREAM));
                    let islands = flow.places.as_ref().map(|p| p.islands()).unwrap_or_default();
                    for (seed, dir) in islands.iter().take(9) {
                        button(p, &format!("Island {seed}"), Act::Open(dir.clone()));
                    }
                    button(p, "Back", Act::Back);
                });
            }
            Page::Pause => {
                r.spawn(panel(10.0)).with_children(|p| {
                    p.spawn(words("Pause", 30.0, CREAM));
                    button(p, "Go on", Act::Back);
                    button(p, "Options", Act::Go(Page::Options));
                    button(p, "Keys", Act::Go(Page::Help));
                    if desktop {
                        button(p, "Save", Act::Save);
                        button(p, "Load the last save", Act::Load);
                        button(p, "Save and go to the title", Act::ToTitle);
                    } else {
                        button(p, "Leave this island", Act::ToTitle);
                    }
                    if !web {
                        button(p, if desktop { "Save and quit" } else { "Quit" }, Act::Quit);
                    }
                });
            }
            Page::Help => {
                r.spawn(panel(6.0)).with_children(|p| {
                    p.spawn(words("Keys", 28.0, CREAM));
                    p.spawn(Node { height: px(6), ..default() });
                    for (key, what) in HELP.iter().filter(|h| !web || !h.0.starts_with("F5") && !h.0.starts_with("F11")) {
                        p.spawn(Node { column_gap: px(20), ..default() }).with_children(|l| {
                            let right = Node { width: px(230), justify_content: JustifyContent::End, ..default() };
                            l.spawn(right).with_children(|k| {
                                k.spawn(words(*key, 17.0, WARM));
                            });
                            l.spawn(Node { width: px(420), ..default() }).with_children(|k| {
                                k.spawn(words(*what, 17.0, CREAM));
                            });
                        });
                    }
                    p.spawn(Node { height: px(6), ..default() });
                    button(p, "Back", Act::Back);
                });
            }
            Page::Options => {
                r.spawn(panel(14.0)).with_children(|p| {
                    p.spawn(words("Options", 28.0, CREAM));
                    for k in Knob::ALL {
                        slider(p, k, &settings);
                    }
                    for f in Flip::ALL {
                        flip(p, f, &settings);
                    }
                    button(p, "Back", Act::Back);
                });
            }
            Page::Pick => {
                let Some(game) = &game else { return };
                r.spawn(panel(14.0)).with_children(|p| pick(p, game, &hands, &art));
            }
        });
}

fn line() -> Node {
    Node { width: px(620), align_items: AlignItems::Center, column_gap: px(18), ..default() }
}

fn slider(p: &mut ChildSpawnerCommands, k: Knob, s: &Settings) {
    p.spawn(line()).with_children(|l| {
        l.spawn(Node { width: px(210), ..default() }).with_children(|n| {
            n.spawn(words(k.name(), 18.0, CREAM));
        });
        l.spawn((
            Act::Slide(k),
            Node { width: px(250), height: px(26), border: UiRect::all(px(2)), ..default() },
            BackgroundColor(BUTTON),
            BorderColor::all(EDGE),
        ))
        .with_children(|b| {
            let width = percent(s.share(k) * 100.0);
            b.spawn((Fill(k), Node { width, height: percent(100), ..default() }, BackgroundColor(WARM)));
        });
        l.spawn((Shows::Knob(k), words(s.text(k), 17.0, DIM)));
    });
}

fn flip(p: &mut ChildSpawnerCommands, f: Flip, s: &Settings) {
    p.spawn(line()).with_children(|l| {
        l.spawn(Node { width: px(210), ..default() }).with_children(|n| {
            n.spawn(words(f.name(), 18.0, CREAM));
        });
        l.spawn((
            Act::Flip(f),
            Node {
                width: px(80),
                height: px(30),
                border: UiRect::all(px(2)),
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                ..default()
            },
            BackgroundColor(BUTTON),
            BorderColor::all(EDGE),
        ))
        .with_children(|b| {
            b.spawn((Shows::Flip(f), words(if s.is_on(f) { "on" } else { "off" }, 17.0, CREAM)));
        });
    });
}

fn pick(p: &mut ChildSpawnerCommands, game: &Game, hands: &Hands, art: &Art) {
    let sim = &game.sim;
    let now = hands.material(sim);
    p.spawn((Shows::Over, words(nice(&sim.mats().get(now).key), 22.0, CREAM)));
    let wrap = |width: f32| Node {
        width: px(width),
        flex_wrap: FlexWrap::Wrap,
        justify_content: JustifyContent::Center,
        column_gap: px(7),
        row_gap: px(7),
        ..default()
    };
    let cell = |act: Act, image: &Handle<Image>, mine: bool| {
        (
            act,
            Node { width: px(64), height: px(64), border: UiRect::all(px(2)), padding: UiRect::all(px(5)), ..default() },
            BackgroundColor(BUTTON),
            BorderColor::all(if mine { WARM } else { EDGE }),
            children![(ImageNode::new(image.clone()), Node { width: percent(100), height: percent(100), ..default() })],
        )
    };
    p.spawn(wrap(640.0)).with_children(|g| {
        for (m, _) in sim.mats().iter() {
            if let Some(image) = art.mats.get(&m) {
                g.spawn(cell(Act::Mat(m), image, m == now));
            }
        }
    });
    p.spawn(Node { height: px(4), ..default() });
    p.spawn(wrap(640.0)).with_children(|g| {
        for (s, image) in BlockShape::ALL.into_iter().zip(&art.shapes) {
            g.spawn(cell(Act::Shape(s), image, s == hands.shape));
        }
    });
    p.spawn(words("Click to choose. Tab: back to the game.", 15.0, DIM));
}

/// Finds the button under the mouse, colours it, and does what it says.
#[allow(clippy::too_many_arguments)]
fn press(
    pointer: Res<Pointer>,
    mouse: Res<ButtonInput<MouseButton>>,
    mut buttons: Query<(&Act, &ComputedNode, &UiGlobalTransform, &mut BackgroundColor)>,
    mut flow: ResMut<Flow>,
    game: Option<ResMut<Game>>,
    mut hands: ResMut<Hands>,
    mut juice: ResMut<Juice>,
    mut settings: ResMut<Settings>,
    mut cues: ResMut<Cues>,
    (mut feed, mut scene): (ResMut<Feed>, ResMut<VoxelScene>),
    mut texts: Query<(&Shows, &mut Text)>,
    mut exit: MessageWriter<AppExit>,
    mut pulls: Local<Option<Knob>>,
) {
    if !mouse.pressed(MouseButton::Left) {
        *pulls = None;
    }
    let mut hit = None;
    for (act, node, place, mut color) in &mut buttons {
        let over = pointer.at.is_some_and(|p| node.contains_point(*place, p));
        if let Act::Slide(k) = act
            && let Some(p) = pointer.at
        {
            if over && mouse.just_pressed(MouseButton::Left) {
                *pulls = Some(*k);
            }
            if *pulls == Some(*k)
                && let Some(n) = node.normalize_point(*place, p)
            {
                settings.set_share(*k, n.x + 0.5);
            }
        }
        color.set_if_neq(BackgroundColor(if over { BUTTON_OVER } else { BUTTON }));
        if over {
            hit = Some(act.clone());
        }
    }
    let Some(mut game) = game else { return };
    if let Some(Act::Mat(m)) = &hit {
        let name = nice(&game.sim.mats().get(*m).key);
        for (s, mut t) in &mut texts {
            if matches!(s, Shows::Over) && t.0 != name {
                t.0 = name.clone();
            }
        }
    }
    let Some(act) = hit.filter(|_| mouse.just_pressed(MouseButton::Left)) else { return };
    cues.play(Sound::Click, 0.4);
    match act {
        Act::PlayThis => flow::begin(&mut flow, &mut game, &mut hands, &mut juice),
        Act::OtherIsland => flow.start(Job::New { seed: web::fresh_number(), play: false }),
        Act::Open(dir) => flow.start(Job::Load { dir }),
        Act::Go(page) => flow.go(page),
        Act::Back => {
            if flow.page == Page::Options
                && let Some(p) = &flow.places
                && let Err(e) = settings.write(p)
            {
                juice.say(format!("The options were not saved: {e}"));
            }
            flow.go_back();
        }
        Act::Save => {
            let words = flow::save(&mut flow, &mut game, &mut feed, &mut scene);
            juice.say(words);
        }
        Act::Load => {
            if let Some(p) = &flow.places {
                let dir = p.island(game.sim.config().seed);
                flow.start(Job::Load { dir });
            }
        }
        Act::ToTitle => {
            if flow.places.is_some() {
                let words = flow::save(&mut flow, &mut game, &mut feed, &mut scene);
                if words != "Saved." {
                    // Leaving now would lose the island.
                    juice.say(words);
                    return;
                }
            }
            flow.start(Job::New { seed: web::fresh_number(), play: false });
        }
        Act::Quit => {
            exit.write(AppExit::Success);
        }
        Act::Mat(m) => {
            hands.mat = game.sim.mats().get(m).key.clone();
            if !hands.tool.builds() {
                hands.tool = Tool::Builder;
            }
            flow.go(Page::Play);
        }
        Act::Shape(s) => {
            hands.shape = s;
            (hands.quarter, hands.tip) = (0, 0);
            hands.tool = Tool::Builder;
            flow.go(Page::Play);
        }
        Act::Flip(f) => settings.flip(f),
        Act::Slide(_) => {}
    }
}

/// Words and bars follow the settings.
fn follow(
    settings: Res<Settings>,
    mut texts: Query<(&Shows, &mut Text)>,
    mut fills: Query<(&Fill, &mut Node)>,
) {
    if !settings.is_changed() {
        return;
    }
    for (s, mut t) in &mut texts {
        t.0 = match *s {
            Shows::Knob(k) => settings.text(k),
            Shows::Flip(f) => if settings.is_on(f) { "on" } else { "off" }.into(),
            Shows::Over => continue,
        };
    }
    for (f, mut n) in &mut fills {
        n.width = percent(settings.share(f.0) * 100.0);
    }
}

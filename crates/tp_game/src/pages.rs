//! The pages of the adventure and of the mods: bag and crafting, machines, the list of packs.

use crate::flow::{Art, Flow};
use crate::hands::{BELT, Hands};
use crate::hud::{CREAM, DIM, EDGE, WARM, count_text, name_of, some_of, wear_left, words};
use crate::menu::{Act, BUTTON, Shows, Tip, button, half_buttons};
use crate::play::Game;
use crate::work::Work;
use bevy::prelude::*;
use std::hash::{Hash, Hasher};
use tp_sim::tp_adventure::craft::CannotMake;
use tp_sim::tp_adventure::defs::RecipeDef;
use tp_sim::tp_adventure::{Slot, gear};
use tp_sim::tp_script::ScriptState;
use tp_sim::{LifeCommand, Sim};

/// How far a chest may be away.
const CHEST_M: f32 = 4.0;

fn row(gap: f32) -> Node {
    Node { column_gap: px(gap), align_items: AlignItems::Center, ..default() }
}

fn wrap(width: f32) -> Node {
    Node { width: px(width), flex_wrap: FlexWrap::Wrap, column_gap: px(6), row_gap: px(6), ..default() }
}

/// The chest beside the player: its place in the list of stations.
pub fn chest_near(sim: &Sim) -> Option<usize> {
    let feet = sim.player().pos;
    let all = sim.adventure().stations.iter().enumerate();
    all.filter(|(_, s)| !s.inside.slots.is_empty() && s.at.distance(feet) < CHEST_M)
        .min_by(|a, b| a.1.at.distance(feet).total_cmp(&b.1.at.distance(feet)))
        .map(|s| s.0)
}

/// Changes whenever the page of the bag has to be drawn again.
pub fn bag_number(sim: &Sim, flow: &Flow) -> u32 {
    let a = sim.adventure();
    let mut h = std::collections::hash_map::DefaultHasher::new();
    let slot = |s: &Option<Slot>, h: &mut dyn Hasher| {
        if let Some(s) = s {
            h.write(s.key.as_bytes());
            h.write_u32(s.count);
            h.write_u32(s.wear);
            h.write_u8(s.level);
        } else {
            h.write_u8(255);
        }
    };
    a.bag.slots.iter().for_each(|s| slot(s, &mut h));
    slot(&a.shield, &mut h);
    if let Some(i) = chest_near(sim) {
        i.hash(&mut h);
        a.stations[i].inside.slots.iter().for_each(|s| slot(s, &mut h));
    }
    for j in &a.workshop.jobs {
        j.recipe.hash(&mut h);
        (j.seconds_left.ceil() as i32).hash(&mut h);
    }
    a.workshop.seen.len().hash(&mut h);
    sim.near_stations().hash(&mut h);
    (a.hand, flow.picked).hash(&mut h);
    h.finish() as u32
}

fn cell(
    p: &mut ChildSpawnerCommands,
    act: Act,
    image: Option<&Handle<Image>>,
    edge: Color,
    dim: bool,
    tip: String,
    corner: &str,
    wear: Option<f32>,
) {
    p.spawn((
        act,
        Tip(tip),
        Node {
            width: px(58),
            height: px(58),
            border: UiRect::all(px(2)),
            justify_content: JustifyContent::Center,
            align_items: AlignItems::Center,
            border_radius: BorderRadius::all(px(4)),
            ..default()
        },
        BackgroundColor(BUTTON),
        BorderColor::all(edge),
    ))
    .with_children(|c| {
        if let Some(image) = image {
            let color = if dim { Color::srgba(1.0, 1.0, 1.0, 0.35) } else { Color::WHITE };
            c.spawn((ImageNode::new(image.clone()).with_color(color), Node { width: px(44), height: px(44), ..default() }));
        }
        let at = Node { position_type: PositionType::Absolute, right: px(3), bottom: px(1), ..default() };
        c.spawn((words(corner, 14.0, CREAM), at));
        if let Some(left) = wear.filter(|w| *w < 0.995) {
            let at = Node {
                position_type: PositionType::Absolute,
                left: px(4),
                bottom: px(3),
                width: px((left * 46.0).max(2.0)),
                height: px(4),
                ..default()
            };
            c.spawn((at, BackgroundColor(if left < 0.2 { WARM } else { Color::srgb(0.45, 0.82, 0.38) })));
        }
    });
}

/// Name, text and state of a thing.
fn thing_text(sim: &Sim, s: &Slot) -> String {
    let rules = sim.rules();
    let mut text = some_of(rules, &s.key, s.count);
    let more = rules.tools.get(&s.key).map(|t| t.text.as_str());
    let more = more.or(rules.items.get(&s.key).map(|i| i.text.as_str()));
    let more = more.or(rules.stations.get(&s.key).map(|i| i.text.as_str())).unwrap_or("");
    if !more.is_empty() {
        text += &format!("\n{more}");
    }
    if let Some(left) = wear_left(sim, s) {
        text += &format!("\n{:.0} % of it is left.", left * 100.0);
    }
    text
}

/// What a recipe needs, and what is still missing.
fn recipe_text(sim: &Sim, r: &RecipeDef) -> String {
    let rules = sim.rules();
    let needs: Vec<String> = r.needs.iter().map(|(k, n)| some_of(rules, k, rules.count(k, *n))).collect();
    let made = some_of(rules, &r.makes, rules.count(&r.makes, r.amount));
    let place = r.station.as_ref().map_or(String::new(), |s| format!("  at: {}", name_of(rules, s)));
    let text = rules.tools.get(&r.makes).map(|t| t.text.as_str());
    let text = text.or(rules.items.get(&r.makes).map(|i| i.text.as_str()));
    let text = text.or(rules.stations.get(&r.makes).map(|i| i.text.as_str())).unwrap_or("");
    let state = match can_make(sim, r) {
        Ok(()) => "Click to make it.".to_string(),
        Err(CannotMake::Station(s)) => format!("Stand near this first: {}.", name_of(rules, &s)),
        Err(CannotMake::Missing(m)) => {
            let m: Vec<String> = m.iter().map(|(k, n)| some_of(rules, k, *n)).collect();
            format!("Still missing: {}.", m.join(", "))
        }
        Err(CannotMake::Busy) => "Too much work waits already.".to_string(),
        Err(CannotMake::NoSuchRecipe) => String::new(),
    };
    format!("{made}{}{text}\nNeeds: {}  ({:.0} s{place})\n{state}", if text.is_empty() { "" } else { ". " }, needs.join(", "), r.seconds)
}

fn can_make(sim: &Sim, r: &RecipeDef) -> Result<(), CannotMake> {
    let a = sim.adventure();
    a.workshop.can_make(sim.rules(), &a.bag, &sim.near_stations(), &r.key)
}

pub fn bag(p: &mut ChildSpawnerCommands, game: &Game, flow: &Flow, art: &Art) {
    let sim = &game.sim;
    let (a, rules) = (sim.adventure(), sim.rules());
    let picked = flow.picked.filter(|i| a.bag.get(*i).is_some());
    let chest = chest_near(sim);
    p.spawn(Node { column_gap: px(34), align_items: AlignItems::FlexStart, ..default() }).with_children(|sides| {
        let side = || Node { flex_direction: FlexDirection::Column, row_gap: px(9), ..default() };
        // Left: what he has.
        sides.spawn(side()).with_children(|l| {
            l.spawn(row(24.0)).with_children(|r| {
                r.spawn(words("Bag", 24.0, CREAM));
                r.spawn(words("Tab: back to the game", 14.0, DIM));
            });
            l.spawn(wrap(8.0 * 64.0)).with_children(|g| {
                for (i, s) in a.bag.slots.iter().enumerate() {
                    let edge = if picked == Some(i) {
                        CREAM
                    } else if a.hand == i {
                        WARM
                    } else if i < BELT {
                        Color::srgba(1.0, 0.95, 0.85, 0.42)
                    } else {
                        EDGE
                    };
                    let image = s.as_ref().and_then(|s| art.things.get(&s.key));
                    let tip = s.as_ref().map_or(String::new(), |s| thing_text(sim, s));
                    let count = s.as_ref().map_or(String::new(), |s| count_text(sim, s));
                    let wear = s.as_ref().and_then(|s| wear_left(sim, s));
                    cell(g, Act::Slot(i), image, edge, false, tip, &count, wear);
                }
            });
            l.spawn(words("The first seven lie under the keys 1 to 7. Click one, then its new place.", 14.0, DIM));
            l.spawn(row(8.0)).with_children(|r| {
                let Some((i, s)) = picked.and_then(|i| Some((i, a.bag.get(i)?))) else { return };
                let mut list: Vec<(String, Act)> = Vec::new();
                let life = |c: LifeCommand| Act::Life(c);
                let item = rules.items.get(&s.key);
                if item.is_some_and(|i| i.food.is_some()) {
                    list.push(("Eat".into(), life(LifeCommand::Eat { slot: i })));
                }
                if item.is_some_and(|i| i.guard.is_some()) {
                    list.push(("Take on the arm".into(), life(LifeCommand::Shield { slot: Some(i) })));
                }
                if let Some(t) = rules.tools.get(&s.key) {
                    let costs = |c: &tp_sim::tp_adventure::defs::Costs| {
                        let all: Vec<String> = c.iter().map(|(k, n)| some_of(rules, k, rules.count(k, *n))).collect();
                        all.join(", ")
                    };
                    if s.wear > 0 {
                        let words = format!("Mend: {}", costs(&gear::repair_costs(rules, s)));
                        list.push((words, life(LifeCommand::Mend { slot: i, better: false })));
                    }
                    if !t.improve.is_empty() && s.level < 3 {
                        let words = format!("Better: {}", costs(&t.improve));
                        list.push((words, life(LifeCommand::Mend { slot: i, better: true })));
                    }
                }
                if let Some(station) = chest {
                    list.push(("Into the chest".into(), life(LifeCommand::Chest { station, slot: i, out: false })));
                }
                list.push(("Drop".into(), life(LifeCommand::PutAway { slot: i, all: true })));
                for (text, act) in list {
                    small_button(r, &text, act);
                }
            });
            if let Some(s) = &a.shield {
                l.spawn(row(8.0)).with_children(|r| {
                    let image = art.things.get(&s.key);
                    let take = Act::Life(LifeCommand::Shield { slot: None });
                    cell(r, take, image, EDGE, false, thing_text(sim, s), "", wear_left(sim, s));
                    r.spawn(words("On your arm. Click to put it back.", 14.0, DIM));
                });
            }
            if let Some(station) = chest {
                l.spawn(words(name_of(rules, &a.stations[station].key), 20.0, CREAM));
                l.spawn(wrap(8.0 * 64.0)).with_children(|g| {
                    for (i, s) in a.stations[station].inside.slots.iter().enumerate() {
                        let image = s.as_ref().and_then(|s| art.things.get(&s.key));
                        let tip = s.as_ref().map_or(String::new(), |s| thing_text(sim, s));
                        let count = s.as_ref().map_or(String::new(), |s| count_text(sim, s));
                        let take = Act::Life(LifeCommand::Chest { station, slot: i, out: true });
                        cell(g, take, image, EDGE, false, tip, &count, None);
                    }
                });
            }
        });
        // Right: what he can make.
        sides.spawn(side()).with_children(|r| {
            let near: Vec<String> = sim.near_stations().iter().map(|s| name_of(rules, s)).collect();
            let near = if near.is_empty() { "with bare hands".into() } else { near.join(", ") };
            r.spawn(words("Make", 24.0, CREAM));
            r.spawn(words(format!("Here: {near}"), 14.0, DIM));
            r.spawn(wrap(8.0 * 64.0)).with_children(|g| {
                let mut known: Vec<&RecipeDef> =
                    rules.recipes.iter().filter(|r| a.workshop.knows(rules, r)).collect();
                // What can be made now stands first.
                known.sort_by_key(|r| can_make(sim, r).is_err());
                for r in known {
                    let ok = can_make(sim, r).is_ok();
                    let edge = if ok { WARM } else { EDGE };
                    let make = Act::Life(LifeCommand::Make { recipe: r.key.clone() });
                    let count = rules.count(&r.makes, r.amount);
                    let n = count_text(sim, &Slot::new(&r.makes, count));
                    cell(g, make, art.things.get(&r.makes), edge, !ok, recipe_text(sim, r), &n, None);
                }
            });
            if a.workshop.jobs.is_empty() {
                return;
            }
            r.spawn(words("In work (click to stop)", 14.0, DIM));
            r.spawn(wrap(8.0 * 64.0)).with_children(|g| {
                for (i, j) in a.workshop.jobs.iter().enumerate() {
                    let makes = rules.recipe(&j.recipe).map_or("", |r| r.makes.as_str());
                    let stop = Act::Life(LifeCommand::Cancel { job: i });
                    let left = format!("{:.0} s", j.seconds_left.ceil());
                    cell(g, stop, art.things.get(makes), WARM, i > 0, name_of(rules, makes), &left, None);
                }
            });
        });
    });
    tip_box(p, 1130.0, 92.0);
}

/// The words for what lies under the mouse.
fn tip_box(p: &mut ChildSpawnerCommands, width: f32, height: f32) {
    p.spawn(Node { width: px(width), height: px(height), ..default() }).with_children(|b| {
        b.spawn((Shows::Over, words("", 17.0, CREAM)));
    });
}

fn small_button(p: &mut ChildSpawnerCommands, text: &str, act: Act) {
    p.spawn((
        act,
        Node {
            padding: UiRect::axes(px(10), px(5)),
            border: UiRect::all(px(2)),
            border_radius: BorderRadius::all(px(4)),
            ..default()
        },
        BackgroundColor(BUTTON),
        BorderColor::all(EDGE),
    ))
    .with_children(|b| {
        b.spawn(words(text, 15.0, CREAM));
    });
}

pub fn machines(p: &mut ChildSpawnerCommands, game: &Game, hands: &Hands, art: &Art) {
    let sim = &game.sim;
    p.spawn(words("Machines", 26.0, CREAM));
    let all = Work::all(sim);
    let mut group = |title: &str, want: &dyn Fn(&Work) -> bool| {
        p.spawn(words(title, 16.0, DIM));
        p.spawn(wrap(11.0 * 64.0)).with_children(|g| {
            for w in all.iter().filter(|w| want(w)) {
                let word = w.word();
                let edge = if word == hands.work { WARM } else { EDGE };
                let tip = format!("{}\n{}", w.name(sim), w.text(sim));
                cell(g, Act::Work(word.clone()), art.works.get(&word), edge, false, tip, "", None);
            }
        });
    };
    group("Parts, and what joins them", &|w| !matches!(w, Work::Stamp(_) | Work::Copy));
    group("Whole buildings, and the copier", &|w| matches!(w, Work::Stamp(_) | Work::Copy));
    tip_box(p, 720.0, 70.0);
    p.spawn(words("Click to choose. Tab: back to the game.", 15.0, DIM));
}

pub fn mods(p: &mut ChildSpawnerCommands, game: Option<&Game>, desktop: bool) {
    p.spawn(words("Mods", 28.0, CREAM));
    let Some(game) = game else { return };
    let sim = &game.sim;
    let scripts = sim.scripts();
    for pack in &sim.packs().packs {
        p.spawn(Node { width: px(760), ..row(16.0) }).with_children(|r| {
            r.spawn(Node { width: px(300), ..default() }).with_children(|n| {
                n.spawn(words(format!("{}  {}", pack.name, pack.version), 18.0, CREAM));
            });
            let script = scripts.iter().find(|s| s.pack == pack.id);
            let (state, on) = match script.map(|s| &s.state) {
                None => ("things, rules and pictures".to_string(), None),
                Some(ScriptState::On) => {
                    let load = script.map_or(0.0, |s| s.load * 100.0);
                    (format!("script runs, {load:.0} % of its time"), Some(true))
                }
                Some(ScriptState::Off) => ("script is switched off".into(), Some(false)),
                Some(ScriptState::Paused(why)) => (format!("paused: {why}"), Some(false)),
                Some(ScriptState::Broken(why)) => (format!("broken: {why}"), Some(false)),
            };
            r.spawn(Node { width: px(340), ..default() }).with_children(|n| {
                n.spawn(words(state, 15.0, DIM));
            });
            if let Some(on) = on {
                small_button(r, if on { "on" } else { "off" }, Act::Script(pack.id.clone(), !on));
            }
        });
    }
    p.spawn(Node { width: px(760), ..row(16.0) }).with_children(|r| {
        r.spawn(Node { width: px(300), ..default() }).with_children(|n| {
            n.spawn(words("Adventure", 18.0, CREAM));
        });
        let rules = sim.rules();
        let n = (rules.tools.len(), rules.recipes.len(), rules.beasts.len());
        r.spawn(words(format!("{} tools, {} recipes, {} creatures", n.0, n.1, n.2), 15.0, DIM));
    });
    let problems: Vec<String> = sim.packs().problems.iter().map(|p| p.to_string()).collect();
    for text in problems.iter().chain(&sim.addons().problems.iter().map(|p| p.to_string()).collect::<Vec<_>>()).take(6) {
        p.spawn(words(text.clone(), 14.0, WARM));
    }
    let text = if desktop {
        "Mods are folders in the folder \"packs\" beside the game. Changed files are read at once.\nA script can be switched here. To take another mod away, move its folder out."
    } else {
        "This version of the game has only the mods that are built in."
    };
    p.spawn(words(text, 15.0, DIM));
    button(p, "Back", Act::Back);
}

/// The buttons of the title page.
pub fn title_buttons(p: &mut ChildSpawnerCommands, flow: &Flow, web: bool) {
    let saved = flow.places.as_ref().map(|p| p.saved()).unwrap_or_default();
    if let Some((name, dir)) = saved.first() {
        button(p, &format!("Continue {}", name.to_lowercase()), Act::Open(dir.clone()));
    }
    button(p, "Adventure", Act::Adventure);
    button(p, "Free building", Act::PlayThis);
    let round = matches!(flow.world, tp_sim::WorldKind::Planet(_));
    let (other, turn) = if round { ("Another planet", "Flat island") } else { ("Another island", "Round planet") };
    half_buttons(p, [Some((other, Act::OtherIsland)), Some((turn, Act::OtherWorld))]);
    let list = (saved.len() > 1).then_some(("Saved worlds", Act::Go(crate::Page::Worlds)));
    half_buttons(p, [Some(("Mods", Act::Go(crate::Page::Mods))), list]);
    half_buttons(p, [Some(("Options", Act::Go(crate::Page::Options))), Some(("Keys", Act::Go(crate::Page::Help)))]);
    if !web {
        button(p, "Quit", Act::Quit);
    }
}

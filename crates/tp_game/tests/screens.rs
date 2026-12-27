//! Clicks through the menus and looks at pictures. Needs a graphics card, opens no window.

use bevy::prelude::*;
use std::path::Path;
use tp_core::voxel_center;
use tp_game::hands::{Hands, Tool};
use tp_game::menu::{Act, Pointer};
use tp_game::settings::{Knob, Settings};
use tp_game::shots::{game_studio, tools_without_window};
use tp_game::{Flow, Game, Page, fingers};
use tp_render::shot::{Picture, Shot, Studio};
use tp_sim::{Command, LifeCommand, Mode};

struct Clicker(Studio);

impl Clicker {
    fn turns(&mut self, n: u32) {
        (0..n).for_each(|_| self.0.update());
    }

    fn page(&mut self) -> Page {
        self.0.world().resource::<Flow>().page
    }

    fn click(&mut self, act: Act) {
        self.turns(3);
        assert!(fingers::point_at(self.0.world(), &act), "there is no button {act:?}");
        fingers::button(self.0.world(), MouseButton::Left, true);
        self.turns(1);
        fingers::button(self.0.world(), MouseButton::Left, false);
        self.turns(3);
    }

    fn tap(&mut self, k: KeyCode) {
        fingers::key(self.0.world(), k, true);
        self.turns(1);
        fingers::key(self.0.world(), k, false);
        self.turns(1);
    }

    fn picture(&mut self) -> Picture {
        let shot = Shot { width: 640, height: 360, warm_up: 8, ..Shot::default() };
        self.0.draw(&shot, |_| {}).expect("a picture")
    }
}

/// One test, because every one of them needs a graphics card of its own.
#[test]
fn game_screens_work_with_the_mouse() {
    let mut c = Clicker(game_studio(1, tp_sim::WorldKind::Island(tp_sim::WorldSize::Small)));
    c.turns(5);
    let title = c.picture();
    assert!(!title.report.flat);
    assert_eq!(c.page(), Page::Title);
    c.click(Act::Go(Page::Options));
    assert_eq!(c.page(), Page::Options);
    // Pull the volume to the right end, further than the bar goes.
    c.turns(2);
    assert!(fingers::point_at(c.0.world(), &Act::Slide(Knob::Volume)));
    fingers::button(c.0.world(), MouseButton::Left, true);
    c.turns(1);
    let at = c.0.world().resource::<Pointer>().at.unwrap();
    c.0.world().resource_mut::<Pointer>().at = Some(at + Vec2::new(4000.0, 60.0));
    c.turns(1);
    fingers::button(c.0.world(), MouseButton::Left, false);
    c.turns(2);
    assert_eq!(c.0.world().resource::<Settings>().get(Knob::Volume), 1.0);
    c.click(Act::Back);
    assert_eq!(c.page(), Page::Title);
    c.click(Act::PlayThis);
    assert_eq!(c.page(), Page::Play);
    // The click on the button must not hit anything in the world.
    c.turns(20);
    assert!(c.0.world().resource::<Game>().started);

    c.tap(KeyCode::Tab);
    let brick = {
        let g = c.0.world().resource::<Game>();
        g.sim.mats().find("core:brick").unwrap()
    };
    c.click(Act::Mat(brick));
    assert_eq!(c.page(), Page::Play);
    assert_eq!(c.0.world().resource::<Hands>().mat, "core:brick");
    assert_eq!(c.0.world().resource::<Hands>().tool, Tool::Builder);

    // A placed block is seen: the middle of the picture turns from green to brick red.
    let floor = c.0.world().resource::<Game>().sim.landmarks().hearth;
    c.0.world().resource_mut::<Hands>().flying = true;
    c.0.world().resource_mut::<Game>().send(Command::Teleport { feet: floor + Vec3::new(-4.0, 1.0, 0.0) });
    c.turns(5);
    fingers::look_at(c.0.world(), floor + Vec3::new(-1.0, 0.0, 4.5));
    c.turns(2);
    let v = c.0.world().resource::<Hands>().free.expect("the ground").0;
    fingers::look_at(c.0.world(), voxel_center((v >> 2) * 4 + 2));
    c.turns(1);
    let before = c.picture().pixel(331, 190);
    fingers::button(c.0.world(), MouseButton::Right, true);
    c.turns(1);
    fingers::button(c.0.world(), MouseButton::Right, false);
    c.turns(1);
    // Look at another place in the end, so that no preview covers the block.
    c.tap(KeyCode::Digit1);
    let after = c.picture().pixel(331, 190);
    assert!(before[1] > before[0], "grass: {before:?}");
    assert!(after[0] as i32 > after[1] as i32 + 40, "brick: {after:?}");

    // Pause, another island, title.
    c.tap(KeyCode::Escape);
    assert_eq!(c.page(), Page::Pause);
    c.click(Act::Go(Page::Help));
    assert_eq!(c.page(), Page::Help);
    c.click(Act::Back);
    c.click(Act::ToTitle);
    c.turns(5);
    assert_eq!(c.page(), Page::Title);
    assert!(!c.0.world().resource::<Game>().started);
    c.click(Act::OtherIsland);
    c.turns(5);
    assert_eq!(c.page(), Page::Title);

    // From the island to the round planet, and an adventure there.
    c.click(Act::OtherWorld);
    c.turns(6);
    assert_eq!(c.page(), Page::Title);
    let sim = |c: &mut Clicker, f: &mut dyn FnMut(&mut tp_sim::Sim)| {
        f(&mut c.0.world().resource_mut::<Game>().sim);
    };
    sim(&mut c, &mut |s| assert!(s.world().info().is_planet()));
    assert!(!c.picture().report.flat);
    c.click(Act::Adventure);
    c.turns(10);
    assert_eq!(c.page(), Page::Play);
    sim(&mut c, &mut |s| {
        assert_eq!(s.mode(), Mode::Adventure);
        s.put_into_bag("core:oak_log", 640);
        s.put_into_bag("core:stone", 640);
        s.put_into_bag("adventure:berry", 3);
    });
    // The bag: move something to an empty place, make a table.
    let first = c.0.world().resource::<Game>().sim.adventure().bag.get(0).unwrap().key.clone();
    c.tap(KeyCode::Tab);
    assert_eq!(c.page(), Page::Bag);
    c.click(Act::Slot(0));
    c.click(Act::Slot(9));
    sim(&mut c, &mut |s| {
        assert!(s.adventure().bag.get(0).is_none());
        assert_eq!(s.adventure().bag.get(9).unwrap().key, first);
    });
    let recipe = {
        let g = c.0.world().resource::<Game>();
        let r = g.sim.rules().recipes.iter().find(|r| r.makes.ends_with(":workbench")).unwrap();
        r.key.clone()
    };
    c.click(Act::Life(LifeCommand::Make { recipe: recipe.clone() }));
    sim(&mut c, &mut |s| {
        let jobs: Vec<_> = s.adventure().workshop.jobs.iter().map(|j| j.recipe.clone()).collect();
        assert!(jobs == [recipe.clone()], "{jobs:?}");
    });
    c.tap(KeyCode::Tab);
    assert_eq!(c.page(), Page::Play);
    // Machines: choose the cart in the list.
    c.tap(KeyCode::Digit8);
    assert_eq!(c.0.world().resource::<Hands>().tool, Tool::Machines);
    c.tap(KeyCode::Tab);
    assert_eq!(c.page(), Page::Machines);
    c.click(Act::Work("stamp contraptions:cart".into()));
    assert_eq!(c.page(), Page::Play);
    assert_eq!(c.0.world().resource::<Hands>().work, "stamp contraptions:cart");
    // Pause: switch the script of a mod off, then back to free building.
    c.tap(KeyCode::Escape);
    c.click(Act::Go(Page::Mods));
    c.click(Act::Script("scripted_example".into(), false));
    sim(&mut c, &mut |s| {
        assert!(s.scripts().iter().all(|s| s.state == tp_sim::tp_script::ScriptState::Off));
    });
    c.click(Act::Script("scripted_example".into(), true));
    c.click(Act::Back);
    c.click(Act::Mode(Mode::Free));
    c.turns(5);
    sim(&mut c, &mut |s| assert_eq!(s.mode(), Mode::Free));
    drop(c);

    // The picture tool: right pictures, and errors for what it does not know.
    let file = std::env::temp_dir().join(format!("topplestone_shot_{}.png", std::process::id()));
    let args = |name: &str, file: &Path| vec!["--shot".into(), name.into(), file.display().to_string()];
    assert_eq!(tools_without_window(&args("start", &file)), Some(0));
    assert!(std::fs::metadata(&file).unwrap().len() > 50_000);
    assert_eq!(tools_without_window(&args("nothing", &file)), Some(1));
    assert_eq!(tools_without_window(&["--shot".into()]), Some(2));
    assert_eq!(tools_without_window(&[]), None);
    std::fs::remove_file(file).unwrap();
}

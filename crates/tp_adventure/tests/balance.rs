//! Balance: automatic players of three kinds play three days on several islands. The limits
//! say what the numbers in `packs/adventure` are meant to do. Whether it is fun, only a person
//! can say. `cargo run --example balance` prints the same as a table.

mod bot;

use bot::{Bot, CAREFUL, CARELESS, Skill, USUAL};
use glam::Vec3;
use tp_adventure::{Clock, Phase, Rules};

const ISLANDS: u64 = 3;
const DAYS: f32 = 3.0;

fn play(rules: &Rules, skill: Skill) -> Vec<Bot> {
    (1..=ISLANDS)
        .map(|seed| {
            let mut b = Bot::new(rules, seed, skill);
            b.play(DAYS * rules.numbers.clock.day_seconds);
            println!("{seed} {}", b.line());
            b
        })
        .collect()
}

/// Minutes until a thing was there; endless if never.
fn minutes(b: &Bot, key: &str) -> f32 {
    let first = b.first.get(key).or_else(|| b.first.get(&format!("adventure:{key}")));
    first.map_or(f32::INFINITY, |s| s / 60.0)
}

fn middle_of(bots: &[Bot], f: impl Fn(&Bot) -> f32) -> f32 {
    let mut all: Vec<f32> = bots.iter().map(f).collect();
    all.sort_by(f32::total_cmp);
    all[all.len() / 2]
}

#[test]
fn automatic_players_get_on() {
    let rules = Rules::builtin();
    assert_eq!(rules.troubles, []);
    let (careful, usual, careless) = std::thread::scope(|s| {
        let a = s.spawn(|| play(&rules, CAREFUL));
        let b = s.spawn(|| play(&rules, USUAL));
        let c = s.spawn(|| play(&rules, CARELESS));
        (a.join().unwrap(), b.join().unwrap(), c.join().unwrap())
    });
    let all = || careful.iter().chain(&usual).chain(&careless);

    // The start is quick, and everybody has light before the first night.
    for b in all() {
        assert!((0.3..4.0).contains(&minutes(b, "wood_pick")), "{}", b.line());
        assert!(minutes(b, "workbench") < 9.0 && minutes(b, "stone_pick") < 15.0, "{}", b.line());
    }
    // The first creature comes when the night has begun and the first wait is over.
    let mut clock = Clock::default();
    while clock.phase(&rules, Vec3::Y) != Phase::Night {
        clock.step(1.0);
    }
    let start = Clock::default().seconds;
    let danger = ((clock.seconds - start) as f32 + rules.numbers.night.wait) / 60.0;
    for b in careful.iter().chain(&usual) {
        assert!(minutes(b, "campfire") < danger, "{danger} {}", b.line());
    }
    // Each step takes longer than the one before, and none is a wall.
    for group in [&careful, &usual, &careless] {
        let times: Vec<f32> =
            ["wood_pick", "stone_pick", "kiln", "copper_pick"].map(|k| middle_of(group, |b| minutes(b, k))).into();
        assert!(times.is_sorted(), "{times:?}");
        assert!((15.0..60.0).contains(&times[3]), "copper: {times:?}");
    }
    let iron = all().map(|b| minutes(b, "iron_pick")).fold(f32::INFINITY, f32::min);
    assert!((25.0..72.0).contains(&iron), "iron: {iron}");
    // Careful people are safe, careless ones are not, and nobody is stuck in fainting.
    let hurt = |g: &[Bot]| g.iter().map(|b| b.hurt_by.get("Beast").copied().unwrap_or(0.0)).sum::<f32>();
    let fainted = |g: &[Bot]| g.iter().map(|b| b.a.tally.fainted).sum::<u32>();
    println!("hurt: {} {} {}", hurt(&careful), hurt(&usual), hurt(&careless));
    assert_eq!(fainted(&careful), 0);
    assert!(fainted(&usual) <= 2);
    assert!(hurt(&careless) > 2.0 * hurt(&careful) && hurt(&careless) > 2.0 * hurt(&usual));
    let worst = careless.iter().flat_map(|b| &b.nights).fold(100.0f32, |a, b| a.min(*b));
    assert!(worst < 45.0, "the dark is dangerous: {worst}");
    assert!(careless.iter().all(|b| b.a.tally.fainted <= 5));
    // Food is there for everybody who looks for it.
    for b in all() {
        assert!(b.least_food > 5.0, "{}", b.line());
        assert!(!b.hurt_by.contains_key("Water"), "{}", b.line());
    }
    // The hut of the careful one stands in the second day.
    assert!(careful.iter().all(|b| b.hut_done && minutes(b, "hut") < 48.0));
}

#[test]
fn the_same_game_goes_the_same_way() {
    let rules = Rules::builtin();
    let play = || {
        let mut b = Bot::new(&rules, 5, USUAL);
        b.play(700.0);
        (b.line(), b.log())
    };
    assert_eq!(play(), play());
}

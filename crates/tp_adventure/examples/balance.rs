//! Prints how automatic players get on, in minutes, for looking at the numbers in the packs.
//!
//! `cargo run --release -p tp_adventure --example balance -- [islands] [days] [log]`
//! With a third word it prints every ten seconds what the players do.

#[path = "../tests/bot/mod.rs"]
mod bot;

use bot::{Bot, CAREFUL, CARELESS, USUAL};
use tp_adventure::Rules;

fn main() {
    let arg = |i: usize, or: u64| std::env::args().nth(i).and_then(|a| a.parse().ok()).unwrap_or(or);
    let (islands, days, log) = (arg(1, 3), arg(2, 3), std::env::args().nth(3));
    let rules = Rules::builtin();
    for seed in 1..=islands {
        println!("island {seed}");
        for skill in [CAREFUL, USUAL, CARELESS] {
            let mut b = Bot::new(&rules, seed, skill);
            let end = days as f32 * rules.numbers.clock.day_seconds;
            while b.time < end {
                b.play((b.time + 10.0).min(end));
                if log.is_some() {
                    println!("{}", b.log());
                }
            }
            println!("  {}", b.line());
        }
    }
}

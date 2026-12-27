//! Files that the first published version of the game really wrote. They must open for ever.

use std::collections::BTreeMap;
use tp_sim::{Caps, Event, HeartState, Mode, PackSet, Sim, StepOut, WorldKind};

fn open(bytes: &[u8]) -> Sim {
    let save = tp_sim::tp_save::decode(bytes).expect("the file is whole");
    Sim::from_save(save, PackSet::builtin(), Caps::here()).expect("the world opens")
}

/// Changed voxels against the untouched island of the same seed: how many of each material.
fn changes(sim: &Sim) -> BTreeMap<String, usize> {
    let new = Sim::new(*sim.config(), PackSet::builtin());
    let (a, b) = (sim.world(), new.world());
    let mut all = BTreeMap::new();
    for (_, m) in a.filled().filter(|c| b.get(c.0) != c.1) {
        *all.entry(sim.mats().get(m).key.to_string()).or_default() += 1;
    }
    all
}

#[test]
fn files_of_the_first_version_open() {
    for (file, blocks) in [
        (&include_bytes!("first_version/block.tps")[..], 1),
        (&include_bytes!("first_version/closed.tps")[..], 2),
    ] {
        let mut sim = open(file);
        println!("{:?}, {} creatures, player {:?}", sim.config(), sim.beasts().len(), sim.player().pos);
        assert!(matches!(sim.config().world, WorldKind::Island(_)));
        assert_eq!(sim.mode(), Mode::Free);
        assert!(matches!(sim.goal().heart, HeartState::Asleep { .. }));
        assert!(sim.player().pos.is_finite() && sim.player().pos.y > 0.0);
        // The first file holds one block that the player had placed, the second one more.
        let now = changes(&sim);
        // Each block fills the empty half of its place on the slope.
        assert_eq!(now, BTreeMap::from([("core:planks".to_string(), 32 * blocks)]));
        // It goes on, stands still, and can be saved in the new way.
        let mut out = StepOut::default();
        let mut bad = Vec::new();
        for _ in 0..180 {
            sim.step(&[], &mut out);
            bad.extend(out.events.iter().filter(|e| matches!(e, Event::Loose { .. } | Event::Message(_))).cloned());
        }
        assert!(bad.is_empty(), "{bad:?}");
        assert_eq!(changes(&sim), now);
        let again = open(&tp_sim::tp_save::encode(&sim.to_save()));
        assert_eq!(again.world().hash(), sim.world().hash());
    }
}

//! The Topplestone of the Dunes that walks. It is one body that `tp_beasts::Strider` leads.
//! When it loses a leg it is an ordinary piece and falls, with its Heart.

use crate::pieces::heart_in;
use crate::{HeartState, Sim, StepOut};
use glam::{IVec3, Vec3};
use tp_beasts::Strider;
use tp_core::{BodyId, Cause, Edits, WorldInfo};
use tp_worldgen::Way;

/// It wakes up when the player comes this near.
const WAKES_M: f32 = 90.0;
/// Steps until it is looked at again, when it could not stand up.
const AGAIN: u64 = 600;

impl Sim {
    /// Is the stone that falls next still walking on its legs?
    pub fn stone_walks(&self) -> bool {
        let walks = self.strider.as_ref().map(|s| s.1);
        matches!(self.goal().heart, crate::HeartState::Falling { body, .. } if Some(body) == walks)
    }

    pub(crate) fn walk_stone(&mut self, out: &mut StepOut) {
        let Some((s, id)) = &mut self.strider else {
            if self.steps.is_multiple_of(20) && self.steps >= self.powers.stone_again {
                self.wake_stone(out);
            }
            return;
        };
        let id = *id;
        let legs = self.bodies.piece(id).is_some_and(|p| s.has_legs(&p.grid));
        if !legs {
            self.strider = None;
            self.bodies.release(id, Vec3::ZERO);
            return out.say("The walking stone has lost a leg!");
        }
        let (vel, spin) = s.step(&self.world, &self.packs.mats, self.bodies.pose(id), self.bodies.center(id));
        self.bodies.lead(id, vel, spin);
    }

    /// The walking stone and its body.
    pub fn walking_stone(&self) -> Option<BodyId> {
        self.strider.as_ref().map(|s| s.1)
    }

    fn wake_stone(&mut self, out: &mut StepOut) {
        let near = |i: &usize| self.heart_at(*i).is_some_and(|p| p.distance(self.player.pos) < WAKES_M);
        let walks = (0..self.hearts.len()).filter(|&i| {
            let way = self.marks.stones.get(i).map(|s| s.way);
            way == Some(Way::Walks) && matches!(self.hearts[i].state, HeartState::Asleep { .. })
        });
        let Some(i) = walks.into_iter().find(near) else { return };
        let HeartState::Asleep { at } = self.hearts[i].state else { return };
        self.powers.stone_again = self.steps + AGAIN;
        let foot = self.marks.stones[i].min.y;
        let Some((mut s, leaves)) = Strider::wake(&self.world, &self.packs.mats, at, foot) else { return };
        self.make_room(out);
        if !self.bodies.has_room() {
            return;
        }
        let part = tp_break::Loose { leaves, cause: Cause::Cut };
        let mut e = Edits::new();
        let piece = tp_break::take_out(&mut self.world, &part, &mut e);
        self.log.all(&e);
        let (home, inside) = (piece.home_point(), heart_in(&piece, at));
        let Some(id) = self.bodies.add(&self.packs.mats, piece, Vec3::ZERO, Vec3::ZERO) else { return };
        out.added.push(id);
        s.born(home);
        self.strider = Some((s, id));
        if let Some(at) = inside {
            self.hearts[i].state = HeartState::Falling { body: id, at };
        }
        out.say("The stone of the Dunes gets up and walks!");
    }

    /// A body fell apart. If it was the walking stone, the part that still has all legs goes on.
    pub(crate) fn strider_split(
        &mut self,
        s: Strider,
        body: BodyId,
        old: BodyId,
        info: &WorldInfo,
        children: &[(BodyId, IVec3)],
        out: &mut StepOut,
    ) {
        if body != old {
            self.strider = Some((s, body));
            return;
        }
        for &(new, origin) in children {
            let mut c = s.clone();
            c.cut(info.corner(origin));
            if self.bodies.piece(new).is_some_and(|p| c.has_legs(&p.grid)) {
                self.strider = Some((c, new));
                return;
            }
        }
        out.say("The walking stone has lost a leg!");
    }
}

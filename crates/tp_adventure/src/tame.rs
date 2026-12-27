//! Tamed haulers: a Tumbleback that was fed until it trusts the player. It follows, stays,
//! pulls a cart, and rams a wall when it is asked to. The creature itself still lives in
//! `tp_beasts`; this is what the simulation asks before it lets the wild mind decide.

use crate::bag::{Bag, Slot};
use crate::beasts::Body;
use crate::defs::{BeastDef, Rules};
use crate::{World, ground, level, sides, up_at};
use glam::{Mat3, Quat, Vec3};
use serde::{Deserialize, Serialize};

#[derive(Copy, Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum Order {
    /// Does what it likes, near its home.
    #[default]
    Free,
    Follow,
    Stay,
    /// Follows and pulls this cart.
    Pull { cart: u32 },
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub enum Fed {
    /// It turns its head away.
    DoesNotLike,
    /// Not while it runs, is dizzy or was hit just now.
    NotNow,
    /// Trust so far, 0 to 1.
    Trusts(f32),
    /// From now on it is tame.
    Tame,
}

/// Trust of one creature.
#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Tame {
    /// Number of the creature in the simulation.
    pub beast: u32,
    pub trust: f32,
    pub order: Order,
    /// Seconds until it eats again.
    full: f32,
}

/// It walks up to this distance.
const NEAR_M: f32 = 2.8;
/// It starts to follow again at this distance.
const FAR_M: f32 = 4.5;
const EATS_EVERY: f32 = 4.0;

impl Tame {
    pub fn new(beast: u32) -> Tame {
        Tame { beast, trust: 0.0, order: Order::Free, full: 0.0 }
    }

    pub fn is_tame(&self) -> bool {
        self.trust >= 1.0
    }

    /// One piece of food. Take it out of the bag only for `Trusts` and `Tame`.
    pub fn feed(&mut self, rules: &Rules, def: &BeastDef, food: &str, calm: bool) -> Fed {
        if !rules.fits_any(food, &def.likes) {
            return Fed::DoesNotLike;
        }
        if !calm || self.full > 0.0 {
            return Fed::NotNow;
        }
        self.full = EATS_EVERY;
        let was = self.is_tame();
        self.trust = (self.trust + def.trust_per_food).min(1.0);
        if self.is_tame() && !was {
            self.order = Order::Follow;
            return Fed::Tame;
        }
        Fed::Trusts(self.trust)
    }

    /// The owner hit it. Two blows and it is wild again.
    pub fn hit_by_owner(&mut self) {
        self.trust = (self.trust - 0.4).max(0.0);
        if self.trust < 0.5 {
            self.order = Order::Free;
        }
    }

    pub fn step(&mut self, dt: f32) {
        self.full = (self.full - dt).max(0.0);
    }

    /// The speed it should walk with, or `None` if its own mind decides. `cart` is the one
    /// it pulls.
    pub fn wish(
        &self,
        def: &BeastDef,
        w: &dyn World,
        at: Vec3,
        walking: bool,
        owner: Vec3,
        cart: Option<&Cart>,
    ) -> Option<Vec3> {
        if !self.is_tame() {
            return None;
        }
        let up = up_at(w, at);
        let way = level(owner - at, up);
        match self.order {
            Order::Free => None,
            Order::Stay => Some(Vec3::ZERO),
            Order::Follow | Order::Pull { .. } => {
                // Two distances, so that it does not start and stop all the time.
                if way.length() < if walking { NEAR_M } else { FAR_M } {
                    return Some(Vec3::ZERO);
                }
                let hurry = if way.length() > 9.0 { def.run_speed } else { def.run_speed * 0.6 };
                let mut speed = hurry.max(def.speed);
                if let (Order::Pull { cart: id }, Some(c)) = (self.order, cart)
                    && c.id == id
                {
                    speed *= pull_share(def, c.load_kg);
                    if c.stuck {
                        // It pulls, but nothing moves.
                        speed = 0.0;
                    }
                }
                Some(way.normalize_or_zero() * speed)
            }
        }
    }
}

/// Share of its speed with a load: half at `strength` kilograms.
pub fn pull_share(def: &BeastDef, load_kg: f32) -> f32 {
    if def.strength <= 0.0 { 1.0 } else { def.strength / (def.strength + load_kg.max(0.0)) }
}

/// A cart. Its voxels belong to the simulation; this is where it is and what lies in it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Cart {
    pub id: u32,
    /// The ground below its middle.
    pub at: Vec3,
    /// Level direction to the shaft.
    pub front: Vec3,
    pub inside: Bag,
    /// Filled by [`Cart::weigh`].
    pub load_kg: f32,
    pub stuck: bool,
    /// Metres rolled, for the wheels.
    pub rolled: f32,
}

/// From the shoulders of the animal to the middle of the cart.
pub const SHAFT_M: f32 = 2.6;
/// Weight of the empty cart.
const CART_KG: f32 = 60.0;
/// Highest step the wheels take, in metres.
const WHEEL_STEP_M: f32 = 0.55;

impl Cart {
    pub fn new(id: u32, at: Vec3, front: Vec3, slots: usize) -> Cart {
        Cart { id, at, front, inside: Bag::new(slots), load_kg: CART_KG, stuck: false, rolled: 0.0 }
    }

    /// `kg` gives the weight of one place in the bag.
    pub fn weigh(&mut self, kg: impl Fn(&Slot) -> f32) {
        self.load_kg = CART_KG + self.inside.slots.iter().flatten().map(kg).sum::<f32>();
    }

    /// Rolls after the animal. `hitch` is the point where the shaft is tied, on the ground.
    pub fn step(&mut self, w: &dyn World, hitch: Vec3) {
        let up = up_at(w, self.at);
        let way = level(hitch - self.at, up);
        let far = way.length();
        if far < 0.05 {
            return;
        }
        self.front = way / far;
        let roll = far - SHAFT_M;
        if roll <= 0.0 {
            self.stuck = false;
            return;
        }
        // The shaft is stiff, so it follows exactly, but not more than half a metre a step.
        let next = self.at + self.front * roll.min(0.5);
        match ground(w, next, WHEEL_STEP_M + 0.05, 1.5) {
            Some(g) if (w.height(g) - w.height(self.at)).abs() <= WHEEL_STEP_M => {
                self.at = g;
                self.rolled = (self.rolled + roll) % 1000.0;
                self.stuck = false;
            }
            Some(g) if w.height(g) < w.height(self.at) => {
                // Down a drop it goes in any case.
                self.at = g;
                self.stuck = false;
            }
            _ => self.stuck = roll > 0.4,
        }
    }

    /// World place of the lowest corner and turn of each part of `bodies/cart.adv`.
    pub fn poses(&self, w: &dyn World, body: &Body) -> Vec<(Vec3, Quat)> {
        let up = up_at(w, self.at);
        let front = level(self.front, up).normalize_or(sides(up).0);
        let base = Quat::from_mat3(&Mat3::from_cols(up.cross(front), up, front)).normalize();
        body.parts
            .iter()
            .map(|p| {
                let wheel = p.name.starts_with("wheel");
                // The joint of a wheel is its axle, so its height is its radius.
                let angle = if wheel { self.rolled / p.joint.y.max(0.05) } else { 0.0 };
                let turn = Quat::from_rotation_x(angle);
                (self.at + base * (p.joint - turn * p.pivot), (base * turn).normalize())
            })
            .collect()
    }
}

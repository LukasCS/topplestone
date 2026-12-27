//! Presses keys and moves the mouse by code, through the same messages that a window sends.
//! For tests and for the pictures of the screens. The game itself never uses it.

use crate::flow::{self, Flow};
use crate::hands::Hands;
use crate::juice::Juice;
use crate::menu::{Act, Pointer};
use crate::play::Game;
use bevy::ecs::message::Message;
use bevy::input::ButtonState;
use bevy::input::keyboard::{Key, KeyboardInput};
use bevy::input::mouse::{MouseButtonInput, MouseMotion, MouseScrollUnit, MouseWheel};
use bevy::input::touch::TouchPhase;
use bevy::prelude::*;

fn tell<M: Message>(w: &mut World, m: M) {
    w.write_message(m);
}

fn state(down: bool) -> ButtonState {
    if down { ButtonState::Pressed } else { ButtonState::Released }
}

pub fn key(w: &mut World, key_code: KeyCode, down: bool) {
    let logical_key = match key_code {
        KeyCode::KeyZ => Key::Character("z".into()),
        KeyCode::KeyY => Key::Character("y".into()),
        _ => Key::Unidentified(bevy::input::keyboard::NativeKey::Unidentified),
    };
    let window = Entity::PLACEHOLDER;
    tell(w, KeyboardInput { key_code, logical_key, state: state(down), text: None, repeat: false, window });
}

pub fn button(w: &mut World, button: MouseButton, down: bool) {
    tell(w, MouseButtonInput { button, state: state(down), window: Entity::PLACEHOLDER });
}

pub fn mouse(w: &mut World, delta: Vec2) {
    tell(w, MouseMotion { delta });
}

pub fn wheel(w: &mut World, y: f32) {
    let (unit, phase) = (MouseScrollUnit::Line, TouchPhase::Moved);
    tell(w, MouseWheel { unit, x: 0.0, y, window: Entity::PLACEHOLDER, phase });
}

/// Free building in the world that is shown behind the title.
pub fn start(w: &mut World) {
    let _ = w.run_system_cached(
        |mut flow: ResMut<Flow>, mut game: ResMut<Game>, mut hands: ResMut<Hands>, mut juice: ResMut<Juice>| {
            flow::begin(&mut flow, &mut game, &mut hands, &mut juice, Some(tp_sim::Mode::Free));
        },
    );
}

/// Turns the head of the player at once.
pub fn look_at(w: &mut World, p: Vec3) {
    w.resource_scope(|w, mut hands: Mut<Hands>| {
        if let Some(g) = w.get_resource::<Game>() {
            hands.face(&g.sim, (p - g.sim.player().eye()).normalize_or(Vec3::X));
        }
    });
}

/// Puts the mouse on a button of the page. False if there is no such button.
pub fn point_at(w: &mut World, want: &Act) -> bool {
    let mut all = w.query::<(&Act, &UiGlobalTransform)>();
    let at = all.iter(w).find(|a| a.0 == want).map(|a| a.1.translation);
    w.resource_mut::<Pointer>().at = at;
    at.is_some()
}

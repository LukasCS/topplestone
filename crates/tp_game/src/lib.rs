//! The game program (design chapters 9, 16 and 19.1): window, input, tools, menus and sound.
//!
//! The rules live in `tp_sim`, the drawing in `tp_render`. This crate sits between them. In
//! every picture this happens, in this order:
//! 1. [`flow`]: menus, making and loading worlds, hot reload, autosave,
//! 2. [`hands`]: keys and mouse become `Command`s,
//! 3. [`play`]: the simulation takes 0 to 4 steps, and [`feed`] shows the changed voxels at once,
//! 4. [`juice`]: events become crumbs, shaking and sound wishes,
//! 5. [`view`]: camera, held tool, preview, lights,
//! 6. [`hud`] and [`menu`].
//!
//! [`GamePlugin`] needs no window: the tests press keys through Bevy's own input messages, and
//! the picture tool draws the same screens into files.

pub mod feed;
pub mod fingers;
pub mod flow;
pub mod hands;
pub mod hud;
pub mod icons;
pub mod juice;
pub mod menu;
pub mod models;
pub mod pages;
pub mod places;
pub mod plan;
pub mod play;
pub mod settings;
#[cfg(not(target_arch = "wasm32"))]
pub mod shots;
pub mod sounds;
pub mod things;
pub mod view;
pub mod web;
pub mod work;

use bevy::prelude::*;
use bevy::ui_widgets::TextInputPlugin;
use bevy::window::{CursorGrabMode, CursorOptions, PrimaryWindow, WindowMode, WindowResolution};
use tp_render::{VoxelCamera, VoxelRenderPlugin};

pub use flow::{Flow, Page};
pub use play::Game;
#[cfg(not(target_arch = "wasm32"))]
pub use shots::tools_without_window;

/// All parts of the game that need no window. Needs `VoxelRenderPlugin`, images and input.
#[derive(Clone, Debug, Default)]
pub struct GamePlugin {
    /// Fixed seed for the first world. `None` = a new one every time.
    pub seed: Option<u64>,
    /// `None` = the round planet, as large as this machine can take it.
    pub world: Option<tp_sim::WorldKind>,
    /// Keep the waiting page until the graphics card has all its programs. Only for a window:
    /// at the very first start that takes a while, and the world cannot be seen before.
    pub veil: bool,
    /// Folder with `packs`, `saves` and the settings. `None` = nothing is read or written.
    pub places: Option<places::Places>,
}

/// The order of work inside `Update`.
#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Part {
    Flow,
    Hands,
    Play,
    Show,
    Screen,
}

impl Plugin for GamePlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (Part::Flow, Part::Hands, Part::Play, Part::Show, Part::Screen).chain(),
        );
        flow::build(app, self);
        hands::build(app);
        play::build(app);
        juice::build(app);
        view::build(app);
        hud::build(app);
        menu::build(app);
        sounds::build(app);
    }
}

/// Opens the window and plays until it is closed.
pub fn run() {
    let places = places::Places::find();
    #[cfg(not(target_arch = "wasm32"))]
    places::note_crashes(places.as_ref());
    let window = Window {
        title: "Topplestone".into(),
        resolution: WindowResolution::new(1600, 900),
        canvas: Some("#game".into()),
        fit_canvas_to_parent: true,
        prevent_default_event_handling: true,
        ..default()
    };
    let mut app = App::new();
    app.add_plugins(
        DefaultPlugins
            .set(WindowPlugin { primary_window: Some(window), ..default() })
            // It needs the picking plugins of Bevy, which are not switched on in Cargo.toml.
            .disable::<TextInputPlugin>(),
    )
    .add_plugins(VoxelRenderPlugin)
    .add_plugins(GamePlugin { places, veil: true, ..default() })
    .add_systems(Startup, |mut commands: Commands| {
        commands.spawn((VoxelCamera, IsDefaultUiCamera, view::Eye));
    })
    .add_systems(Update, (watch_mouse, full_screen).in_set(Part::Flow))
    .add_systems(Last, hold_mouse);
    app.run();
}

/// The menus read the pointer from here. Leaving the window or the browser lock means a pause.
fn watch_mouse(
    windows: Query<&Window, With<PrimaryWindow>>,
    mut pointer: ResMut<menu::Pointer>,
    mut flow: ResMut<Flow>,
    time: Res<Time>,
    // Seconds without the mouse and whether the browser gave it since the page was left.
    (mut free, mut had, mut asked): (Local<f32>, Local<bool>, Local<f32>),
) {
    let Ok(w) = windows.single() else { return };
    pointer.at = w.physical_cursor_position();
    let mut away = !w.focused;
    if cfg!(target_arch = "wasm32") {
        // The browser takes the mouse back on Esc and does not tell the game about the key.
        // Right after a pause it refuses the mouse for a moment, so the game asks again.
        let locked = web::mouse_is_locked();
        if flow.page != Page::Play {
            (*free, *had, *asked) = (0.0, false, 0.0);
        } else if locked {
            (*free, *had) = (0.0, true);
        } else {
            *free += time.delta_secs();
            if !*had && *free > *asked + 0.4 {
                *asked = *free;
                web::ask_for_mouse();
            }
            away |= *had || *free > 3.0;
        }
    }
    if away && flow.page == Page::Play {
        flow.go(Page::Pause);
    }
}

/// While playing, the mouse belongs to the game.
fn hold_mouse(flow: Res<Flow>, mut cursor: Query<&mut CursorOptions, With<PrimaryWindow>>) {
    let Ok(mut c) = cursor.single_mut() else { return };
    let play = flow.page == Page::Play;
    let grab = if play { CursorGrabMode::Locked } else { CursorGrabMode::None };
    if c.grab_mode != grab || c.visible == play {
        c.grab_mode = grab;
        c.visible = !play;
    }
}

fn full_screen(keys: Res<ButtonInput<KeyCode>>, mut windows: Query<&mut Window, With<PrimaryWindow>>) {
    if cfg!(target_arch = "wasm32") || !keys.just_pressed(KeyCode::F11) {
        return;
    }
    if let Ok(mut w) = windows.single_mut() {
        w.mode = match w.mode {
            WindowMode::Windowed => WindowMode::BorderlessFullscreen(MonitorSelection::Current),
            _ => WindowMode::Windowed,
        };
    }
}

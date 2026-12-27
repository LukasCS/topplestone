//! What a script may use. The game can change every number.

/// Limits of one script. "Per tick" means one call of [`crate::ScriptHost::tick`], 20 per second.
#[derive(Clone, Debug, PartialEq)]
pub struct Limits {
    /// Work units per tick, about one for each simple instruction. The design allows 2 ms; see
    /// `examples/speed.rs` for what this number means in time.
    pub fuel: u64,
    /// Work units for the first tick after a start, where scripts prepare things.
    pub start_fuel: u64,
    /// Work units for each question to the world.
    pub ask_cost: u64,
    /// More for each voxel that is read, and for each metre of a ray.
    pub voxel_cost: u64,
    pub ray_metre_cost: u64,
    /// Up to this many running scripts get the full fuel. More scripts share the same total.
    pub full_speed_scripts: u64,
    pub memory_bytes: usize,
    pub file_bytes: usize,
    /// So many unfinished ticks inside of `strike_window` ticks pause the script.
    pub strikes: usize,
    pub strike_window: u64,
    /// Events that can wait for a script. More are dropped.
    pub waiting_events: usize,

    // Actions and questions, per tick.
    pub actions: u32,
    pub read_voxels: u32,
    pub write_voxels: u32,
    pub explosions: u32,
    pub creatures: u32,
    pub pieces: u32,
    pub sounds: u32,
    pub texts: u32,
    pub log_lines: u32,

    /// Metres, for explosions, fire and pushes.
    pub max_radius: f32,
    pub max_power: f32,
    /// Metres per second, for pushes and new pieces.
    pub max_speed: f32,
    /// Metres, for rays and the search for creatures.
    pub max_look: f32,
    /// Bytes of one text.
    pub text_len: usize,
    /// Values that one script can keep in a saved world.
    pub values: usize,
}

impl Default for Limits {
    /// The right limits for the place where the game runs.
    fn default() -> Limits {
        if cfg!(target_arch = "wasm32") { Limits::browser() } else { Limits::desktop() }
    }
}

impl Limits {
    /// In the browser the script engine needs about four times as long for the same work, but
    /// questions to the world are as fast as on the desktop. So they cost less there.
    pub fn browser() -> Limits {
        Limits {
            fuel: 400_000,
            start_fuel: 4_000_000,
            ask_cost: 300,
            voxel_cost: 5,
            ray_metre_cost: 50,
            ..Limits::desktop()
        }
    }

    pub fn desktop() -> Limits {
        Limits {
            fuel: 1_500_000,
            start_fuel: 15_000_000,
            ask_cost: 1200,
            voxel_cost: 20,
            ray_metre_cost: 200,
            full_speed_scripts: 4,
            memory_bytes: 16 << 20,
            file_bytes: 2 << 20,
            strikes: 3,
            strike_window: 20 * 60,
            waiting_events: 256,
            actions: 256,
            read_voxels: 1 << 16,
            write_voxels: 1 << 16,
            explosions: 4,
            creatures: 2,
            pieces: 8,
            sounds: 16,
            texts: 4,
            log_lines: 8,
            max_radius: 8.0,
            max_power: 200.0,
            max_speed: 40.0,
            max_look: 64.0,
            text_len: 200,
            values: 256,
        }
    }
}

/// Work units for each call of a function of the game.
pub(crate) const CALL_COST: u64 = 60;

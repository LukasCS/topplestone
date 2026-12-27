//! What the player can set. Kept in `settings.toml` next to the program.

use crate::places::Places;
use bevy::prelude::Resource;
use serde::{Deserialize, Serialize};

#[derive(Resource, Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub mouse_speed: f32,
    /// View from top to bottom.
    pub view_degrees: f32,
    pub volume: f32,
    pub music: f32,
    pub effects: f32,
    /// Wind, birds, waves.
    pub air: f32,
    /// Share of the full drawing resolution.
    pub resolution: f32,
    /// How far away the world is drawn from single voxels. Less is faster on weak machines.
    pub detail: f32,
    /// Lamps and fire throw shadows at night and in caves.
    pub lamp_shadows: bool,
    /// Free building on the planet: the sun stands still, high in the sky.
    pub always_day: bool,
    /// Two quick taps on the jump key start and end flying.
    pub tap_to_fly: bool,
    pub mouse_upside_down: bool,
    /// The line with the next step of the goal, and the key hints.
    pub hints: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            mouse_speed: 1.0,
            view_degrees: 70.0,
            volume: 0.6,
            music: 0.7,
            effects: 1.0,
            air: 0.8,
            // Nobody knows the graphics card of a visitor of the web page.
            resolution: if cfg!(target_arch = "wasm32") { 0.75 } else { 1.0 },
            detail: 0.9,
            lamp_shadows: !cfg!(target_arch = "wasm32"),
            always_day: false,
            tap_to_fly: true,
            mouse_upside_down: false,
            hints: true,
        }
    }
}

/// A setting with a slider.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Knob {
    Mouse,
    View,
    Volume,
    Music,
    Effects,
    Air,
    Resolution,
    Detail,
}

impl Knob {
    pub const ALL: [Knob; 8] = [
        Knob::Mouse,
        Knob::View,
        Knob::Volume,
        Knob::Music,
        Knob::Effects,
        Knob::Air,
        Knob::Resolution,
        Knob::Detail,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Knob::Mouse => "Mouse speed",
            Knob::View => "View angle",
            Knob::Volume => "Volume",
            Knob::Music => "Music",
            Knob::Effects => "Sounds",
            Knob::Air => "Wind and birds",
            Knob::Resolution => "Drawing resolution",
            Knob::Detail => "Detail far away",
        }
    }

    /// Lowest value, highest value and step.
    fn range(self) -> (f32, f32, f32) {
        match self {
            Knob::Mouse => (0.2, 3.0, 0.05),
            Knob::View => (45.0, 100.0, 1.0),
            Knob::Volume | Knob::Music | Knob::Effects | Knob::Air => (0.0, 1.0, 0.05),
            Knob::Resolution => (0.5, 1.0, 0.05),
            Knob::Detail => (0.1, 0.9, 0.1),
        }
    }
}

/// A setting that is on or off.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Flip {
    TapToFly,
    UpsideDown,
    Hints,
    LampShadows,
    AlwaysDay,
}

impl Flip {
    pub const ALL: [Flip; 5] =
        [Flip::TapToFly, Flip::UpsideDown, Flip::Hints, Flip::LampShadows, Flip::AlwaysDay];

    pub fn name(self) -> &'static str {
        match self {
            Flip::TapToFly => "Space twice: fly",
            Flip::UpsideDown => "Mouse up looks down",
            Flip::Hints => "Goal and key hints",
            Flip::LampShadows => "Lamps throw shadows",
            Flip::AlwaysDay => "Free building: no night",
        }
    }
}

impl Settings {
    fn knob_mut(&mut self, k: Knob) -> &mut f32 {
        match k {
            Knob::Mouse => &mut self.mouse_speed,
            Knob::View => &mut self.view_degrees,
            Knob::Volume => &mut self.volume,
            Knob::Music => &mut self.music,
            Knob::Effects => &mut self.effects,
            Knob::Air => &mut self.air,
            Knob::Resolution => &mut self.resolution,
            Knob::Detail => &mut self.detail,
        }
    }

    pub fn get(&self, k: Knob) -> f32 {
        match k {
            Knob::Mouse => self.mouse_speed,
            Knob::View => self.view_degrees,
            Knob::Volume => self.volume,
            Knob::Music => self.music,
            Knob::Effects => self.effects,
            Knob::Air => self.air,
            Knob::Resolution => self.resolution,
            Knob::Detail => self.detail,
        }
    }

    /// Place of the slider, 0 to 1.
    pub fn share(&self, k: Knob) -> f32 {
        let (lo, hi, _) = k.range();
        ((self.get(k) - lo) / (hi - lo)).clamp(0.0, 1.0)
    }

    pub fn set_share(&mut self, k: Knob, share: f32) {
        let (lo, hi, step) = k.range();
        let v = lo + (hi - lo) * share.clamp(0.0, 1.0);
        *self.knob_mut(k) = (lo + ((v - lo) / step).round() * step).clamp(lo, hi);
    }

    pub fn text(&self, k: Knob) -> String {
        let v = self.get(k);
        match k {
            Knob::Mouse => format!("{v:.2}"),
            Knob::View => format!("{v:.0} degrees"),
            // 0.9 is the most that the drawing takes.
            Knob::Detail => format!("{:.0} of 9", v * 10.0),
            _ => format!("{:.0} %", v * 100.0),
        }
    }

    pub fn is_on(&self, f: Flip) -> bool {
        match f {
            Flip::TapToFly => self.tap_to_fly,
            Flip::UpsideDown => self.mouse_upside_down,
            Flip::Hints => self.hints,
            Flip::LampShadows => self.lamp_shadows,
            Flip::AlwaysDay => self.always_day,
        }
    }

    pub fn flip(&mut self, f: Flip) {
        match f {
            Flip::TapToFly => self.tap_to_fly ^= true,
            Flip::UpsideDown => self.mouse_upside_down ^= true,
            Flip::Hints => self.hints ^= true,
            Flip::LampShadows => self.lamp_shadows ^= true,
            Flip::AlwaysDay => self.always_day ^= true,
        }
    }

    /// A missing or broken file gives the normal values.
    pub fn read(places: Option<&Places>) -> Settings {
        let text = places.and_then(|p| std::fs::read_to_string(p.settings()).ok());
        let mut s: Settings = text.and_then(|t| toml::from_str(&t).ok()).unwrap_or_default();
        for k in Knob::ALL {
            let (lo, hi, _) = k.range();
            let v = s.knob_mut(k);
            *v = if v.is_finite() { v.clamp(lo, hi) } else { Settings::default().get(k) };
        }
        s
    }

    pub fn write(&self, places: &Places) -> Result<(), String> {
        let text = toml::to_string(self).map_err(|e| e.to_string())?;
        std::fs::write(places.settings(), text).map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn game_settings_file() {
        let root = std::env::temp_dir().join(format!("tp_settings_{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let p = Places::at(&root);
        assert_eq!(Settings::read(Some(&p)), Settings::default());
        let mut s = Settings::default();
        s.set_share(Knob::View, 1.0);
        s.flip(Flip::Hints);
        s.write(&p).unwrap();
        assert_eq!(Settings::read(Some(&p)), s);
        std::fs::write(p.settings(), "volume = 90\nmouse_speed = nan\n").unwrap();
        let s = Settings::read(Some(&p));
        assert_eq!((s.volume, s.mouse_speed), (1.0, 1.0), "wrong numbers are repaired");
        std::fs::write(p.settings(), "not toml [").unwrap();
        assert_eq!(Settings::read(Some(&p)), Settings::default());
        std::fs::remove_dir_all(&root).unwrap();
    }
}

//! The few things that only the browser knows. On the desktop these are plain answers.

#[cfg(target_arch = "wasm32")]
mod js {
    use wasm_bindgen::prelude::*;
    #[wasm_bindgen(inline_js = "
        export function tp_locked() { return document.pointerLockElement !== null; }
        export function tp_lock() {
            // A refusal is normal: browsers wait for more than a second after Esc.
            try { document.getElementById('game')?.requestPointerLock()?.catch?.(() => {}); } catch (e) {}
        }
        export function tp_now() { return Date.now(); }
        export function tp_ready() { window.dispatchEvent(new Event('topplestone-ready')); }
    ")]
    extern "C" {
        pub fn tp_locked() -> bool;
        pub fn tp_lock();
        pub fn tp_now() -> f64;
        pub fn tp_ready();
    }
}

/// Does the browser still give the mouse to the game?
pub fn mouse_is_locked() -> bool {
    #[cfg(target_arch = "wasm32")]
    return js::tp_locked();
    #[cfg(not(target_arch = "wasm32"))]
    true
}

/// Asks the browser for the mouse once more.
pub fn ask_for_mouse() {
    #[cfg(target_arch = "wasm32")]
    js::tp_lock();
}

/// A number that is different at every start, for the seed of a new island.
pub fn fresh_number() -> u64 {
    #[cfg(target_arch = "wasm32")]
    let n = js::tp_now() as u64;
    #[cfg(not(target_arch = "wasm32"))]
    let n = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(1, |d| d.as_micros() as u64);
    // Short enough to be read out and typed.
    tp_core::hash_u64(n, 0, tp_core::glam::IVec3::ZERO, 90) % 1_000_000
}

/// Tells the page that the first island is there, so that it takes its waiting text away.
pub fn say_ready() {
    #[cfg(target_arch = "wasm32")]
    js::tp_ready();
}


        export function tp_locked() { return document.pointerLockElement !== null; }
        export function tp_lock() {
            // A refusal is normal: browsers wait for more than a second after Esc.
            try { document.getElementById('game')?.requestPointerLock()?.catch?.(() => {}); } catch (e) {}
        }
        export function tp_now() { return Date.now(); }
        export function tp_ready() { window.dispatchEvent(new Event('topplestone-ready')); }
    
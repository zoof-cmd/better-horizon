// SPDX-License-Identifier: MIT
//! Port of **Easy-freecam 2.0+26.3** to the native Horizon `better_horizon` module.
//!
//! This file is licensed under MIT (port of Easy-freecam by Elpu7).
//! Source: https://github.com/Elpu7/easy-freecam
//! Original author: **Elpu7**; license **MIT**; environment `client`.
//! Version ported: `2.0+26.3` (`Easy-freecam-2.0+26.3.jar`).
//!
//! Ported behavior: a toggle key (default F6) enables a free-moving camera detached
//! from the player. While active:
//! - The camera position and rotation are controlled by WASD/Space/Shift + mouse.
//! - The player entity stays in place and receives no movement input.
//! - The camera moves at ~0.5 blocks per tick in the yaw direction.
//!
//! Not ported:
//! - The original config screen and its options (speed multiplier, smoothing, etc.);
//! - The "freecam" entity that the original spawns for third-person view;
//! - Saving/loading the freecam position across sessions;
//! - Integration with other mods (spectator HUD, etc.).
//! TODO(api): dedicated freecam entity or camera-entity API would allow true third-person view without rotating the player.

use std::sync::Mutex;

use mod_api::*;

const MOD_ID: &str = "better_horizon";
const KEY_ID: &str = "toggle_freecam";
const DEFAULT_KEY: &str = "key.keyboard.f6";
const SPEED: f64 = 0.5;

/// Freecam state, guarded by a mutex because we need multiple f64 fields atomically.
struct FreecamState {
    enabled: bool,
    /// Camera position in world coordinates.
    pos: [f64; 3],
    /// Camera yaw/pitch in degrees (same space as CameraPoseEvent).
    yaw: f32,
    pitch: f32,
    /// Movement input accumulated from movement_input hook.
    forward: f32,
    strafe: f32,
    up: bool,
    down: bool,
    /// Whether we have initialised pos from the first camera_pose.
    initialised: bool,
}

static STATE: Mutex<FreecamState> = Mutex::new(FreecamState {
    enabled: false,
    pos: [0.0, 0.0, 0.0],
    yaw: 0.0,
    pitch: 0.0,
    forward: 0.0,
    strafe: 0.0,
    up: false,
    down: false,
    initialised: false,
});

/// Called from `lib.rs` during registration: the toggle key, F6 by default, in Controls.
pub fn register(r: &mut dyn Registrar, _cx: &RegistrationContext) {
    r.register_key_mapping(KeyRegistration::new(KEY_ID, DEFAULT_KEY).label("better_horizon.key.freecam"));
}

/// The module was switched off: leave freecam.
pub fn disable() {
    if let Ok(mut state) = STATE.lock() {
        state.enabled = false;
    }
}

/// `Hooks::camera_pose`: when freecam is enabled, override the camera position and rotation.
/// The event provides mutable `position`, `yaw`, `pitch`. We write our freecam values there.
/// On the first call while enabled, capture the player's current eye position and rotation.
pub fn camera_pose(_client: &dyn ClientHost, event: &mut CameraPoseEvent<'_>) {
    let mut state = match STATE.lock() {
        Ok(s) => s,
        Err(_) => return,
    };

    if !state.enabled {
        // Freecam off: reset initialisation flag so we recapture on next enable.
        state.initialised = false;
        return;
    }

    if !state.initialised {
        // First frame of freecam: start from the current camera (the player's eyes).
        state.pos = *event.position;
        state.initialised = true;
    }

    // The mouse still turns the player, and the camera looks where the player looks; only the
    // position is the free camera's. The tick moves along this direction.
    state.yaw = event.yaw;
    state.pitch = event.pitch;
    *event.position = state.pos;
}

/// `Hooks::movement_input`: when freecam is enabled, consume the player's movement keys
/// for our own camera movement and zero out the event so the player doesn't move.
pub fn movement_input(_client: &dyn ClientHost, event: &mut MovementInputEvent) {
    let mut state = match STATE.lock() {
        Ok(s) => s,
        Err(_) => return,
    };

    if !state.enabled {
        return;
    }

    // Accumulate movement input for client_tick_post to consume.
    state.forward = event.forward;
    state.strafe = event.strafe;
    state.up = event.jump;
    state.down = event.sneak;

    // Cancel player movement.
    event.forward = 0.0;
    event.strafe = 0.0;
    event.jump = false;
    event.sneak = false;
    // Also clear the raw key flags so the player doesn't start sneaking/sprinting.
    event.forward_key = false;
    event.backward_key = false;
    event.left_key = false;
    event.right_key = false;
    event.sprint = false;
}

/// `Hooks::client_tick_post`: update freecam position from accumulated input,
/// and handle the toggle key edge detection.
pub fn client_tick_post(client: &mut dyn ClientHost, _event: &mut ClientTickPostEvent) {
    let mut state = match STATE.lock() {
        Ok(s) => s,
        Err(_) => return,
    };

    // One toggle per press of the key (`KeyMapping.consumeClick`).
    while client.consume_click(MOD_ID, KEY_ID) {
        state.enabled = !state.enabled;
        if state.enabled {
            // Enabling: initialisation will happen in the next camera_pose.
            state.initialised = false;
            state.forward = 0.0;
            state.strafe = 0.0;
            state.up = false;
            state.down = false;
        }
    }
    if !state.enabled {
        return;
    }

    // Update camera position from movement input.
    // Yaw 0 = south (+Z), 90 = west (-X), 180 = north (-Z), 270 = east (+X).
    // Convert yaw to radians for sin/cos.
    let yaw_rad = f64::from(state.yaw).to_radians();
    let (forward, strafe) = (f64::from(state.forward), f64::from(state.strafe));

    // Vanilla's input vector: forward along the yaw, strafe (+ = left) 90 degrees from it.
    let (sin, cos) = yaw_rad.sin_cos();
    let dx = -sin * forward + cos * strafe;
    let dz = cos * forward + sin * strafe;

    // Vertical movement: Space (up) / Shift (down).
    let mut dy = 0.0;
    if state.up {
        dy += SPEED;
    }
    if state.down {
        dy -= SPEED;
    }

    state.pos[0] += dx * SPEED;
    state.pos[1] += dy;
    state.pos[2] += dz * SPEED;
}
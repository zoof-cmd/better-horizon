// SPDX-License-Identifier: MIT
//! Port of **Smooth Steps 1.2.1** to the native Horizon `better_horizon` module.
//!
//! This file is licensed under MIT (port of Smooth Steps by Countered!).
//! Source: jar `smooth_steps-fabric-1.2.1.jar`; its `fabric.mod.json` names only the
//! Meta-example repository (`https://github.com/FabricMC/fabric-example-mod`) as sources and
//! `https://fabricmc.net/` as homepage — the real upstream project is Modrinth-only
//! (`https://modrinth.com/mod/smooth-steps` is not in the jar's own metadata).
//! Original author: **Countered!**; license **MIT**; environment `*` (client entrypoint
//! `net.countered.smoothsteps.fabric.client.ExampleModFabricClient`). Version ported: `1.2.1`.
//!
//! Ported behavior: when the player steps up onto a slab or a stair, the camera's height is
//! not snapped to the new eye height: it chases it over the next frames (exponential chase,
//! ~15 units per second), so walking up stairs no longer jolts the view. When the rise is not
//! a step (a jump or a fall — which vanilla already interpolates) or the player teleported,
//! the smoothed height resets to the real one and nothing moves.
//!
//! Not ported:
//! - the original's trigger — a mixin into `Entity.move` that records the Y before and after
//!   the move and only accumulates an offset when the rise outpaces the movement's own Y
//!   (`delta > movVec.y + 0.01`), clamped to `-0.5` blocks. With the Horizon API a step is
//!   recognised from the camera's own Y while the player stands on the ground (a jump leaves
//!   the ground, so it is not smoothed). The offset is
//!   the original's `EntityMixin.smooth_steps$smoothStepOffset`, blended over the tick with
//!   `Mth.lerp(partialTick, offsetO, offset)` — the port instead interpolates the camera Y
//!   itself, per frame, which needs no per-tick state.
//! - the original's config (MidnightConfig: `smoothingAmount` 0.7, `useExponentialSmoothing`,
//!   `smoothThirdPerson`) — the port has fixed constants and applies in every perspective.
//! - `getPlayerPartialTick` blending of the offset: the port derives its frame time from the
//!   wall clock (`Instant`), not from `CameraPoseEvent::partial`, so the chase rate is stated
//!   in blocks per second.

use core::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::Instant;

use mod_api::*;

/// How fast the smoothed height chases the real one, per second (a larger value snaps sooner).
const CHASE: f64 = 15.0;
/// The largest rise still treated as a step. Above it a jump or a teleport happened: the
/// smoothed height resets to the real one (the original clamps its offset to -0.5).
const MAX_STEP: f64 = 1.0;

/// The smoothed camera height, as `f64` bits; `NaN` before the first frame or after a world
/// change, so the first frame of a new world takes the real height as it is.
static SMOOTHED_Y: AtomicU64 = AtomicU64::new(f64::NAN.to_bits());
/// When the previous frame ran, to measure the frame's `dt`; `None` before the first frame.
static LAST_FRAME: Mutex<Option<Instant>> = Mutex::new(None);

/// Seconds since the previous frame, 0 when there was none (the first frame).
fn frame_dt() -> f64 {
    let now = Instant::now();
    // A panicked holder must not poison the whole module: take the guard anyway.
    let mut guard = match LAST_FRAME.lock() {
        Ok(g) => g,
        Err(poisoned) => poisoned.into_inner(),
    };
    let dt = guard
        .map(|last| now.saturating_duration_since(last).as_secs_f64())
        .unwrap_or(0.0);
    *guard = Some(now);
    // A frozen frame (a reload, a very long load) chases instantly rather than accumulate.
    dt.clamp(0.0, 1.0)
}

/// `Hooks::camera_pose`: after vanilla placed the camera, smooth a step up by lowering it
/// toward the previous (real) height, which then chases upward over the next frames.
/// Client-side, no return value.
pub fn camera_pose(client: &dyn ClientHost, event: &mut CameraPoseEvent<'_>) {
    // The camera stands over the local player's head. Without one there is nothing to smooth
    // (the title screen's panorama, a world already closed), and a new world must start fresh.
    let Some(player) = client.local_player() else {
        SMOOTHED_Y.store(f64::NAN.to_bits(), Ordering::Relaxed);
        return;
    };
    // Every frame, so a step's `dt` is this frame's, not the time since the previous step.
    let dt = frame_dt();
    // A step happens on the ground; a jump leaves it. Only a grounded rise is smoothed.
    let grounded = player.entity().on_ground(client) == Some(true);

    let real_y = event.position[1];
    if !real_y.is_finite() {
        return;
    }

    let previous = f64::from_bits(SMOOTHED_Y.load(Ordering::Relaxed));
    let smoothed = if previous.is_nan() {
        real_y
    } else {
        let rise = real_y - previous;
        if grounded && (0.0..=MAX_STEP).contains(&rise) {
            // A step up: chase the real height instead of snapping to it.
            previous + rise * (1.0 - (-CHASE * dt).exp())
        } else {
            // A jump, a fall or a teleport: vanilla's own step, nothing smoothed.
            real_y
        }
    };
    SMOOTHED_Y.store(smoothed.to_bits(), Ordering::Relaxed);

    let shift = smoothed - real_y;
    if shift != 0.0 && shift.is_finite() {
        event.position[1] = smoothed;
    }
}
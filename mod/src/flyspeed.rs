// SPDX-License-Identifier: MIT
//! Port of **Flyspeed 2.0.1** to the native Horizon `better_horizon` module.
//!
//! This file is licensed under MIT (port of Flyspeed by 1Hue, Limited and Polished).
//! Source: <https://modrinth.com/mod/flightspeed> (as the jar's `contact.sources` says).
//! Original authors: **1Hue**, **Limited**, **Polished**; license **MIT**; environment `*`
//! (client entrypoint `net.polished.client.FlyspeedClient`).
//! Version ported: `2.0.1` (`flyspeed-2.0.1.jar`).
//!
//! Ported behavior: while the local player is flying (creative or spectator), the mouse wheel
//! changes a flight-speed multiplier in steps of x1.1 per notch, clamped to `MIN_MULTIPLIER`..
//! `MAX_MULTIPLIER`; the scroll is consumed while flying so it does not switch hotbar slots.
//! The multiplier is applied where the game reads `LivingEntity.getFlyingSpeed`, through the
//! `living_flying_speed` hook, so client prediction and (in single player) the server tick agree.
//!
//! Not ported:
//! - the `/flyspeed` command (`Flyspeed.class`, a brigadier command with `get`/`set`/`reset`),
//!   the scroll + left-Ctrl binding of `flyspeedControlMixin` and the client config;
//! - the multiplier is not persisted between game sessions and has no "reset" key: it only returns
//!   to 1.0 by scrolling back or by clamping at the bounds;
//! - no HUD/notification of the current multiplier (upstream shows the new speed in the action bar).

use core::sync::atomic::{AtomicU32, Ordering};

use mod_api::*;

/// Multiplier limits, roughly upstream's range (0.25x .. 8x).
const MIN_MULTIPLIER: f32 = 0.25;
const MAX_MULTIPLIER: f32 = 8.0;
/// One wheel notch multiplies the speed by this factor.
const STEP: f32 = 1.1;

/// The current flight-speed multiplier, stored as `f32` bits because atomics need an integer.
static MULTIPLIER: AtomicU32 = AtomicU32::new(1.0f32.to_bits());
/// The local player's entity id while it flies, else `NONE`: refreshed every client tick, so the
/// multiplier never reaches other entities, nor the player's air control when it only jumps.
static FLYING_ENTITY: AtomicU32 = AtomicU32::new(NONE);
const NONE: u32 = u32::MAX;

fn local_flyer(client: &dyn ClientHost) -> Option<u32> {
    let player = client.local_player()?;
    let abilities = player.abilities(client)?;
    abilities.flying.then(|| player.entity().id())
}

/// The module is off: apply to nobody.
pub fn forget() {
    FLYING_ENTITY.store(NONE, Ordering::Relaxed);
}

/// `Hooks::client_tick_post`: remember whether the local player is flying.
pub fn client_tick_post(client: &mut dyn ClientHost, _event: &mut ClientTickPostEvent) {
    FLYING_ENTITY.store(local_flyer(&*client).unwrap_or(NONE), Ordering::Relaxed);
}

fn multiplier() -> f32 {
    f32::from_bits(MULTIPLIER.load(Ordering::Relaxed))
}

fn set_multiplier(value: f32) {
    MULTIPLIER.store(value.clamp(MIN_MULTIPLIER, MAX_MULTIPLIER).to_bits(), Ordering::Relaxed);
}

/// `Hooks::mouse_scrolling`: while flying, a wheel notch adjusts the multiplier and the scroll is
/// consumed (otherwise it would switch the hotbar slot mid-flight). Client-side.
pub fn mouse_scrolling(client: &mut dyn ClientHost, event: &mut MouseScrollingEvent) -> Flow {
    let notches = event.scroll[1];
    if notches == 0.0 {
        return Flow::Continue;
    }

    if local_flyer(&*client).is_none() {
        return Flow::Continue;
    }

    set_multiplier(multiplier() * STEP.powf(notches as f32));
    Flow::Cancel
}

/// `Hooks::living_flying_speed`: scales `LivingEntity.getFlyingSpeed` of the flying local player
/// only (its id, as the client tick saw it; a dedicated server never runs the client hooks).
pub fn living_flying_speed(_context: &dyn LoopContext, event: &mut LivingFlyingSpeedEvent<'_>) {
    if event.kind != "minecraft:player" || event.entity != FLYING_ENTITY.load(Ordering::Relaxed) {
        return;
    }
    let factor = multiplier();
    if factor != 1.0 {
        event.speed *= factor;
    }
}

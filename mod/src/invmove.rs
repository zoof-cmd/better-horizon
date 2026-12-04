// SPDX-License-Identifier: LGPL-3.0-only
//! Port of **InvMove 0.9.6** to the native Horizon `better_horizon` module.
//!
//! This file is licensed under LGPL-3.0-only (port of InvMove by PieKing1215).
//! Source: https://github.com/PieKing1215/InvMove
//! Original author: **PieKing1215**; license **LGPL-3.0-only**; environment `client`.
//! Version ported: `0.9.6` (`InvMove-0.9.6+26.3-Fabric.jar`).
//!
//! Ported behavior: allows player movement while an inventory or container screen
//! is open (not the anvil, which has a text field, nor the creative inventory, which has
//! a search field). The keys are read as physical WASD/arrows, Space and Left Shift: a
//! rebound movement key is not followed while a screen is open.
//!
//! Not ported:
//! - The Cloth Config integration and its options (toggle, allowed screens list);
//! - The fabric-key-mapping-api-v1 integration for custom keybinds;
//! - The access widener and mixins for internal Minecraft fields.

use mod_api::*;

const MOD_ID: &str = "better_horizon";

/// Container menus that hold a text field: typing there must not walk.
const TEXT_MENUS: &[&str] = &["minecraft:anvil"];

/// Whether the open screen lets the player walk: Horizon's `inventory` screen (the player's
/// inventory and every container menu), except a menu with a text field. Chat, sign and book
/// editors (`block_editor`), command blocks, the creative inventory (its search field) and
/// every other screen keep vanilla's behaviour. A whitelist: an unknown screen never walks.
fn screen_allows_movement(client: &dyn ClientHost) -> bool {
    if client.playing() {
        return false; // no screen: vanilla reads the keys itself
    }
    let Some(screen) = client.current_screen() else { return false };
    screen.id == "inventory"
        && !screen.menu.as_deref().is_some_and(|menu| TEXT_MENUS.contains(&menu))
}

/// `Hooks::movement_input`: when a movement-allowed screen is open, read the physical
/// movement keys and populate the event so the player can move.
pub fn movement_input(client: &dyn ClientHost, event: &mut MovementInputEvent) {
    if !screen_allows_movement(client) {
        return;
    }

    // Read physical keys. These are the default key names in Minecraft.
    let forward = client.is_key_down("key.keyboard.w") || client.is_key_down("key.keyboard.up");
    let backward = client.is_key_down("key.keyboard.s") || client.is_key_down("key.keyboard.down");
    let left = client.is_key_down("key.keyboard.a") || client.is_key_down("key.keyboard.left");
    let right = client.is_key_down("key.keyboard.d") || client.is_key_down("key.keyboard.right");
    let jump = client.is_key_down("key.keyboard.space");
    let sneak = client.is_key_down("key.keyboard.left.shift");

    // Set axis values: forward/backward on Z, left/right on X.
    // Opposing keys cancel (handled by game, but we do it here too).
    let mut forward_val = 0.0;
    if forward { forward_val += 1.0; }
    if backward { forward_val -= 1.0; }

    // Vanilla's strafe impulse: left is positive.
    let mut strafe_val = 0.0;
    if left { strafe_val += 1.0; }
    if right { strafe_val -= 1.0; }

    event.forward = forward_val;
    event.strafe = strafe_val;
    event.jump = jump;
    event.sneak = sneak;
    // Also set the raw key flags so sprint detection etc. works.
    event.forward_key = forward;
    event.backward_key = backward;
    event.left_key = left;
    event.right_key = right;
    // Sprint is not auto-set here; vanilla handles double-tap.
    event.sprint = false;
}
// SPDX-License-Identifier: MPL-2.0
//! Port of **Overflowing Bars** to the native Horizon `better_horizon` module.
//!
//! This file is licensed under MPL-2.0 (port of Overflowing Bars by Fuzs).
//! Source: <https://github.com/Fuzs/Overflowing-Bars>
//! Original author: **Fuzs**.
//! License: **MPL-2.0**.
//! Version ported: `26.3` (matching Horizon's Minecraft version).
//!
//! Ported behavior:
//! - When max health (including absorption) exceeds 20, draw "×N" next to the health bar
//!   where N = ceil(max_health / 20).
//! - When armor exceeds 20, draw "×N" next to the armor bar
//!   where N = ceil(armor / 20).
//! - The text is drawn in the same color as the respective bar (red for health, blue for armor)
//!   with a shadow for readability.
//!
//! Not ported:
//! - Configuration options (always enabled, no config screen).
//! - Custom textures or rendering styles beyond text multiplier.
//! - Integration with other HUD mods or custom heart textures.

use core::cell::RefCell;
use core::sync::atomic::{AtomicU32, Ordering};
use mod_api::*;

thread_local! {
    /// Cached health inputs from the current frame's `health_hud` hook.
    static CACHED_INPUTS: RefCell<Option<HealthInputs>> = RefCell::new(None);
}

/// Pack f32 into u32 for atomic storage (health values).
fn pack_f32(v: f32) -> u32 {
    v.to_bits()
}

/// Unpack u32 back to f32.
fn unpack_f32(v: u32) -> f32 {
    f32::from_bits(v)
}

/// `Hooks::health_hud`: fired every frame before the health HUD is drawn.
/// We cache the inputs and return `None` to let vanilla draw the base HUD.
pub fn health_hud(_client: &mut dyn ClientHost, event: &mut HealthHudEvent<'_>) -> Option<Vec<GuiDraw>> {
    CACHED_INPUTS.with(|cell| {
        *cell.borrow_mut() = Some(*event.inputs);
    });
    None
}

/// `Hooks::gui_layer_post`: fired after each GUI layer is drawn.
/// We draw the overflow multipliers on top of the "hotbar" layer.
pub fn gui_layer_post(_client: &dyn ClientHost, event: &mut GuiLayerPostEvent<'_>) {
    // Only draw on the hotbar layer (which contains health/armor).
    if event.layer != "hotbar" {
        return;
    }

    let Some(inputs) = CACHED_INPUTS.with(|cell| cell.borrow().copied()) else {
        return;
    };

    let draw = event.draw;

    // Get the hotbar origin (top-left of the hotbar panel in GUI pixels).
    // This is only available while the hotbar is being drawn / in gui_layer_post for "hotbar".
    let Some(hotbar_origin) = draw.hotbar_origin() else {
        return;
    };

    // Vanilla HUD layout constants (matching GuiIngameForge / GuiGraphics layout).
    // Health bar starts at (hotbar_origin.x - 91, hotbar_origin.y - 39) for 10 hearts.
    // Armor bar starts at (hotbar_origin.x - 91, hotbar_origin.y - 55) when armor > 0.
    // Each heart is 9x9 pixels, spaced by 1 pixel (so 10 per row).
    const HEART_SIZE: f32 = 9.0;
    const HEART_SPACING: f32 = 1.0;
    const HEARTS_PER_ROW: f32 = 10.0;
    const ROW_HEIGHT: f32 = HEART_SIZE + HEART_SPACING;

    let hx = hotbar_origin[0];
    let hy = hotbar_origin[1];

    // Base Y for health row (above hotbar).
    let health_row_y = hy - 39.0;
    // Base X for first heart (left-aligned to the 10-heart row).
    let health_row_x = hx - 91.0;

    // Calculate effective max health (health + absorption).
    let effective_max_health = inputs.max_health + inputs.absorption;
    let health_rows = (effective_max_health / 20.0).ceil() as i32;
    if health_rows > 1 {
        // Draw "×N" to the right of the health bar.
        // The health bar spans 10 hearts: 10 * 9 + 9 * 1 = 99 pixels wide.
        let text = alloc::format!("×{}", health_rows);
        let text_x = health_row_x + 99.0 + 2.0; // 2px gap after the bar
        let text_y = health_row_y + 1.0; // Slightly down to center on heart
        let color = 0xFFFF5555; // Red (health color)
        draw.text(&text, [text_x, text_y], color, true);
    }

    // Armor bar is drawn above health when armor > 0.
    let armor = inputs.armor;
    if armor > 0 {
        let armor_rows = ((armor as f32) / 20.0).ceil() as i32;
        if armor_rows > 1 {
            // Armor row Y is one row above health row.
            let armor_row_y = health_row_y - ROW_HEIGHT;
            // Same X as health row.
            let text = alloc::format!("×{}", armor_rows);
            let text_x = health_row_x + 99.0 + 2.0;
            let text_y = armor_row_y + 1.0;
            let color = 0xFF5555FF; // Blue (armor color)
            draw.text(&text, [text_x, text_y], color, true);
        }
    }
}

/// Register the module's hooks and settings.
pub fn register(r: &mut dyn Registrar, _cx: &RegistrationContext) {
    // No settings for now; always enabled.
    // If a setting is added later, use:
    // let spec = SettingSpec::toggle("overflowingbars", "better_horizon.module.overflowingbars", true);
    // r.setting(spec);
    // And check `enabled(HostSide::Client, "overflowingbars")` in hooks.
}

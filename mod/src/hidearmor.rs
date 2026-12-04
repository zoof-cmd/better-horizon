// SPDX-License-Identifier: MIT
//! Port of **Hide Your Armor 1.7.1** to the native Horizon `better_horizon` module.
//!
//! This file is licensed under MIT (port of Hide Your Armor by G10W5; the jar ships the
//! licence as `LICENSE`).
//!
//! Ported behaviour: your worn armour is not drawn. Settings choose the pieces (helmet,
//! chestplate, leggings, boots, elytra, the off-hand item such as a shield) and whether
//! other players' armour is hidden too; a key (unbound by default, set it in Controls)
//! shows and hides it again in game.
//!
//! Not ported: the opacity sliders (Horizon can only hide a piece or tint it, not make it
//! translucent), hiding the cape, presets.

use std::sync::atomic::{AtomicBool, Ordering};

use mod_api::*;

const KEY_ID: &str = "hidearmor_toggle";

/// The pieces, each a setting `hidearmor_<name>` (on by default) and the slot it hides.
const PIECES: &[(&str, EquipmentRenderSlot)] = &[
    ("helmet", EquipmentRenderSlot::Head),
    ("chestplate", EquipmentRenderSlot::Chest),
    ("leggings", EquipmentRenderSlot::Legs),
    ("boots", EquipmentRenderSlot::Feet),
    ("elytra", EquipmentRenderSlot::Elytra),
];

/// The key's state: armour hidden (true) or shown for now.
static HIDDEN: AtomicBool = AtomicBool::new(true);

pub fn register(r: &mut dyn Registrar, _cx: &RegistrationContext) {
    let mut toggle = |key: &str, default: bool| {
        let spec = SettingSpec::toggle(
            format!("hidearmor_{key}"),
            format!("{}.hidearmor.{key}", crate::MOD_ID),
            default,
        )
        .tooltip(format!("{}.hidearmor.{key}.tooltip", crate::MOD_ID));
        let _ = r.register_setting(spec);
    };
    for (name, _) in PIECES {
        toggle(name, true);
    }
    toggle("offhand", false);
    toggle("others", false);
    r.register_key_mapping(
        KeyRegistration::new(KEY_ID, "key.keyboard.unknown").label("better_horizon.key.hidearmor"),
    );
}

fn setting_on(host: &dyn ClientHost, key: &str, default: bool) -> bool {
    match host.setting(crate::MOD_ID, &format!("hidearmor_{key}")).as_deref() {
        Some("true") => true,
        Some("false") => false,
        _ => default,
    }
}

/// The toggle key, once a tick.
pub fn client_tick_post(client: &mut dyn ClientHost) {
    while client.consume_click(crate::MOD_ID, KEY_ID) {
        HIDDEN.fetch_xor(true, Ordering::Relaxed);
    }
}

pub fn render_worn_equipment(host: &dyn ClientHost, event: &mut RenderWornEquipmentEvent<'_>) {
    if !HIDDEN.load(Ordering::Relaxed) {
        return;
    }
    let own = host.local_player().map(|p| p.entity().id()) == Some(event.entity.id);
    if !own && !(event.entity.kind.trim_start_matches("minecraft:") == "player" && setting_on(host, "others", false)) {
        return;
    }
    for &(name, slot) in PIECES {
        if setting_on(host, name, true) {
            event.equipment.hide(slot, EquipmentRenderPart::Base);
        }
    }
    if setting_on(host, "offhand", false) {
        event.equipment.hide(EquipmentRenderSlot::OffHand, EquipmentRenderPart::Base);
    }
}

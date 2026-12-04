// SPDX-License-Identifier: MPL-2.0
//! This file is licensed under MPL-2.0 (port of Overflowing Bars by Fuzs).
//! Port of **Overflowing Bars 26.3.0**, <https://github.com/Fuzss/overflowing-bars>.
//!
//! Ported: health, absorption and armor never grow extra rows. Every further 20 points are
//! drawn over the same ten icons in the next layer's tint, and a `×N` count to the left of
//! the row says how many layers it holds. Absorption keeps one row of its own above health.
//! The food and air rows, low-health shaking, damage blinking, the regeneration wave, hunger,
//! hardcore and the heart kinds follow vanilla `Hud.extractPlayerHealth`.
//! Not ported: armor toughness, the original's settings, its tiny-number font and its own
//! layer textures (a tint of the vanilla sprite stands in). The air bubble pop sound does not
//! play while this module draws the rows.

use std::borrow::Cow;
use std::sync::Mutex;

use mod_api::client::hud_layout::{Blend, HeartKind};
use mod_api::*;


/// Layer 1 upwards; layer 0 is the untinted sprite. The `×N` count carries the same
/// information, so the tint is never the only signal.
const LAYER_TINTS: [u32; 5] = [0xFFFF_FF60, 0xFFA0_A0FF, 0xFF60_FF60, 0xFFFF_60FF, 0xFF80_8080];
const WHITE: u32 = 0xFFFF_FFFF;

/// `Hud` health history: the state vanilla keeps between frames.
struct History {
    last_health: i32,
    display_health: i32,
    last_health_time: i64,
    blink_until: i64,
}

static HISTORY: Mutex<History> = Mutex::new(History {
    last_health: 0,
    display_health: 0,
    last_health_time: 0,
    blink_until: 0,
});

fn ceil(x: f32) -> i32 {
    let i = x as i32;
    if x > i as f32 { i + 1 } else { i }
}

fn tint(layer: i32) -> u32 {
    if layer <= 0 {
        WHITE
    } else {
        LAYER_TINTS[((layer - 1) as usize) % LAYER_TINTS.len()]
    }
}

fn icon(out: &mut Vec<GuiDraw>, name: impl Into<Cow<'static, str>>, x: i32, y: i32, color: u32) {
    out.push(GuiDraw::Sprite {
        sprite: name.into(),
        x,
        y,
        w: 9,
        h: 9,
        region: None,
        color,
        blend: Blend::Textured,
    });
}

/// Small deterministic noise for the shaking hearts and food: `0..bound`.
fn noise(seed: i32, n: i32, bound: i32) -> i32 {
    let mut v = (seed as u32) ^ (n as u32).wrapping_mul(0x9E37_79B9);
    v ^= v >> 16;
    v = v.wrapping_mul(0x7FEB_352D);
    v ^= v >> 15;
    (v % bound.max(1) as u32) as i32
}

fn container(hardcore: bool, blink: bool) -> &'static str {
    match (hardcore, blink) {
        (false, false) => "hud/heart/container",
        (false, true) => "hud/heart/container_blinking",
        (true, false) => "hud/heart/container_hardcore",
        (true, true) => "hud/heart/container_hardcore_blinking",
    }
}

/// `Hud.HeartType` sprite names: `hud/heart/[kind_][hardcore_](full|half)[_blinking]`.
fn heart(kind: HeartKind, absorbing: bool, hardcore: bool, half: bool, blink: bool) -> String {
    let kind = if absorbing {
        "absorbing_"
    } else {
        match kind {
            HeartKind::Normal => "",
            HeartKind::Poisoned => "poisoned_",
            HeartKind::Withered => "withered_",
            HeartKind::Frozen => "frozen_",
        }
    };
    format!(
        "hud/heart/{kind}{}{}{}",
        if hardcore { "hardcore_" } else { "" },
        if half { "half" } else { "full" },
        if blink { "_blinking" } else { "" },
    )
}

/// How many 20-point layers `value` half-icons fill.
fn layers(value: i32) -> i32 {
    if value <= 0 { 0 } else { (value - 1) / 20 + 1 }
}

/// The `×N` count left of a row holding more than one layer.
fn count(out: &mut Vec<GuiDraw>, left: i32, y: i32, n: i32) {
    if n <= 1 {
        return;
    }
    let label = format!("×{n}");
    let width = label.chars().count() as i32 * 6;
    out.push(GuiDraw::Text {
        text: Text::literal(label),
        x: left - width - 1,
        y: y + 1,
        color: WHITE,
        shadow: true,
    });
}

/// Draws every status row; `lib.rs` checks the toggle first.
pub fn health_hud(host: &mut dyn ClientHost, event: &mut HealthHudEvent<'_>) -> Option<Vec<GuiDraw>> {
    let _ = host;
    let i = event.inputs;
    let (w, h) = (event.wi, event.hi);
    let tick = i64::from(i.tick);
    let current = ceil(i.health).max(0);

    // Hud.extractPlayerHealth: the blink after a change and the lagging "old" health.
    let (blink, old) = {
        let mut s = HISTORY.lock().ok()?;
        if current < s.last_health && i.damage_cooldown {
            s.last_health_time = i.millis;
            s.blink_until = tick + 20;
        } else if current > s.last_health && i.damage_cooldown {
            s.last_health_time = i.millis;
            s.blink_until = tick + 10;
        }
        if i.millis - s.last_health_time > 1000 {
            s.display_health = current;
            s.last_health_time = i.millis;
        }
        s.last_health = current;
        let blink = s.blink_until > tick && (s.blink_until - tick) / 3 % 2 == 1;
        (blink, s.display_health)
    };

    let (left, right, base) = (w / 2 - 91, w / 2 + 91, h - 39);
    let max_health = i.max_health.max(old.max(current) as f32);
    let absorption = ceil(i.absorption).max(0);
    let seed = i.tick.wrapping_mul(312_871);
    let shaking = current + absorption <= 4;
    let wave = if i.regeneration { i.tick % ceil(max_health + 5.0).max(1) } else { -1 };
    let mut out = Vec::new();

    // Health: one row of at most ten containers, the layers drawn over each other.
    let containers = ceil(max_health / 2.0).clamp(0, 10);
    let health_layers = layers(current.max(old));
    for c in (0..containers).rev() {
        let x = left + c * 8;
        let mut y = base;
        if shaking {
            y += noise(seed, c, 2);
        }
        if c == wave {
            y -= 2;
        }
        icon(&mut out, container(i.hardcore, blink), x, y, WHITE);
        for layer in 0..health_layers {
            let halves = c * 2 + layer * 20;
            if blink && halves < old {
                let name = heart(i.kind, false, i.hardcore, halves + 1 == old, true);
                icon(&mut out, name, x, y, tint(layer));
            }
            if halves < current {
                let name = heart(i.kind, false, i.hardcore, halves + 1 == current, false);
                icon(&mut out, name, x, y, tint(layer));
            }
        }
    }
    count(&mut out, left, base, health_layers);

    // Absorption: its own row above health, layered the same way.
    let mut top = base - 10;
    if absorption > 0 {
        let absorbing = i.kind != HeartKind::Withered;
        let n = ceil(absorption as f32 / 2.0).min(10);
        let abs_layers = layers(absorption);
        for c in (0..n).rev() {
            let x = left + c * 8;
            let mut y = top;
            if shaking {
                y += noise(seed, c + 10, 2);
            }
            icon(&mut out, container(i.hardcore, blink), x, y, WHITE);
            for layer in 0..abs_layers {
                let halves = c * 2 + layer * 20;
                if halves < absorption {
                    let name = heart(i.kind, absorbing, i.hardcore, halves + 1 == absorption, false);
                    icon(&mut out, name, x, y, tint(layer));
                }
            }
        }
        count(&mut out, left, top, abs_layers);
        top -= 10;
    }

    // Armor: ten slots, every further 20 points over the same slots.
    if i.armor > 0 {
        for n in 0..10 {
            icon(&mut out, "hud/armor_empty", left + n * 8, top, WHITE);
        }
        let armor_layers = layers(i.armor);
        for layer in 0..armor_layers {
            for n in 0..10 {
                let halves = n * 2 + layer * 20;
                let name = if halves + 1 < i.armor {
                    "hud/armor_full"
                } else if halves + 1 == i.armor {
                    "hud/armor_half"
                } else {
                    continue;
                };
                icon(&mut out, name, left + n * 8, top, tint(layer));
            }
        }
        count(&mut out, left, top, armor_layers);
    }

    // Food, as vanilla; the game draws the mount's hearts there itself.
    let mut y_air = base - 10;
    if i.vehicle_hearts == 0 {
        let (empty, half, full) = if i.hunger {
            ("hud/food_empty_hunger", "hud/food_half_hunger", "hud/food_full_hunger")
        } else {
            ("hud/food_empty", "hud/food_half", "hud/food_full")
        };
        for n in 0..10 {
            let mut y = base;
            if i.saturation <= 0.0 && i.tick % (i.food * 3 + 1).max(1) == 0 {
                y += noise(seed, n + 20, 3) - 1;
            }
            let x = right - n * 8 - 9;
            icon(&mut out, empty, x, y, WHITE);
            if n * 2 + 1 < i.food {
                icon(&mut out, full, x, y, WHITE);
            }
            if n * 2 + 1 == i.food {
                icon(&mut out, half, x, y, WHITE);
            }
        }
        y_air -= 10;
    }

    // Air bubbles, as vanilla (Hud.extractAirBubbles).
    let max_air = i.max_air.max(1);
    let air = i.air.clamp(0, max_air);
    if i.under_water || air < max_air {
        let rows = (i.vehicle_hearts.max(0) + 9) / 10;
        let y = y_air - (rows - 1) * 10;
        let bubble = |offset: i32| ceil(((air + offset) * 10) as f32 / max_air as f32);
        let full = bubble(-2);
        let popping = bubble(0);
        let empty = 10 - bubble(i32::from(air != 0 && i.under_water));
        for b in 1..=10 {
            let x = right - (b - 1) * 8 - 9;
            if b <= full {
                icon(&mut out, "hud/air", x, y, WHITE);
            } else if full != popping && b == popping && i.under_water {
                icon(&mut out, "hud/air_bursting", x, y, WHITE);
            } else if b > 10 - empty {
                let wobble = if empty == 10 && i.tick % 2 == 0 { noise(seed, b + 30, 2) } else { 0 };
                icon(&mut out, "hud/air_empty", x, y + wobble, WHITE);
            }
        }
    }
    Some(out)
}

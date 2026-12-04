// SPDX-License-Identifier: MPL-2.0
//! Port of **Universal Bone Meal 26.3.1** to the native Horizon `better_horizon` module.
//!
//! This file is licensed under MPL-2.0 (port of Universal Bone Meal by Fuzs).
//! Source: <https://github.com/Fuzss/universal-bone-meal>
//! Original author: **Fuzs** (from the jar's `fabric.mod.json`); license **MPL-2.0**, which is
//! file-level copyleft, so this file stays MPL-2.0 and keeps the attribution above.
//! Version ported: `26.3.1` (`universalbonemeal-v26.3.1-mc26.3.x+fabric.jar`).
//!
//! Ported behavior (first version: exactly four plants, server side only):
//! - `minecraft:sugar_cane` and `minecraft:cactus`: if the column is shorter than 3 blocks and
//!   the block above its top is air, place one more block of the same kind on top;
//! - `minecraft:vine`: if the block below is air, place a vine there with the same
//!   `north`/`east`/`south`/`west` values and `up=false`;
//! - `minecraft:nether_wart`: `age` + 1, up to `3`.
//! On success one bone meal is consumed (not in creative), level event `1505` (plant growth
//! particles and sound) fires, the interaction is `Success` and vanilla growth is suppressed.
//! Every other plant returns `Flow::Continue`, so vanilla bone meal still handles it.
//!
//! Not ported (upstream is a data-driven `BoneMealBehavior` registry with ~12 behaviors):
//! - corals, kelp/seagrass, sea pickles, bamboo, chorus, twisting/weeping vines, cave vines,
//!   glow lichen, cocoa, sweet berries, mushrooms, saplings, `cactus_flower`, modded plants and
//!   the `fertilizer_resistant_plants` tag — left to vanilla;
//! - the `puzzleslib` config screen (`universalbonemeal.json`) and the `is_bonemeal_success`
//!   random roll: this port always grows when its own conditions hold (a guaranteed roll);
//! - dispenser/villager specifics beyond "no player, nothing consumed".

use mod_api::*;

const BONE_MEAL: &str = "minecraft:bone_meal";
const SUGAR_CANE: &str = "minecraft:sugar_cane";
const CACTUS: &str = "minecraft:cactus";
const VINE: &str = "minecraft:vine";
const NETHER_WART: &str = "minecraft:nether_wart";

const MAX_COLUMN_HEIGHT: i32 = 3;
const NETHER_WART_MAX_AGE: i32 = 3;
/// Vanilla `LevelEvent.PARTICLES_AND_SOUND_PLANT_GROWTH`; data `15` as `BoneMealItem.growCrop` sends it.
const LEVEL_EVENT_PLANT_GROWTH: i32 = 1505;
const PLANT_GROWTH_DATA: i32 = 15;

fn is_air_id(id: Option<&str>) -> bool {
    matches!(id, Some("minecraft:air") | Some("minecraft:cave_air") | Some("minecraft:void_air"))
}

/// `Hooks::bonemeal` (NeoForge's `BonemealEvent`): hears every `BoneMealItem.growCrop`, before
/// vanilla asks the block anything, on both sides.
pub fn bonemeal(host: HostSide, event: &mut BonemealEvent<'_>) -> Flow {
    let HostSide::Server(server) = host else { return Flow::Continue };

    let pos = [event.pos.x, event.pos.y, event.pos.z];
    let dimension = event.dimension.key().to_string();
    let Some(level) = server.level(&dimension) else { return Flow::Continue };
    let Some(id) = level.block(&*server, pos).map(|key| key.id(&*server)) else {
        return Flow::Continue;
    };

    // Only bone meal grows anything here; another fertilizer is left entirely to the game.
    if let Some(stack) = event.stack.as_ref() {
        let bone_meal = Identifier::parse(BONE_MEAL).ok().and_then(|key| server.item_key(&key));
        if bone_meal != Some(stack.item()) {
            return Flow::Continue;
        }
    }

    let mut grown: Option<[i32; 3]> = None;
    match id.as_str() {
        SUGAR_CANE | CACTUS => {
            // The click may land anywhere in the column: walk down to its bottom first.
            let mut bottom = pos;
            let mut down = 0;
            while down < MAX_COLUMN_HEIGHT {
                let below = [bottom[0], bottom[1] - 1, bottom[2]];
                if level.block(&*server, below).map(|key| key.id(&*server)).as_deref() != Some(id.as_str()) {
                    break;
                }
                bottom = below;
                down += 1;
            }

            let mut top = bottom;
            let mut height = 1;
            while height < MAX_COLUMN_HEIGHT {
                let above = [top[0], top[1] + 1, top[2]];
                if level.block(&*server, above).map(|key| key.id(&*server)).as_deref() != Some(id.as_str()) {
                    break;
                }
                top = above;
                height += 1;
            }

            if height < MAX_COLUMN_HEIGHT {
                let target = [top[0], top[1] + 1, top[2]];
                let free = is_air_id(level.block(&*server, target).map(|key| key.id(&*server)).as_deref());
                if free {
                    if let Some(state) = server.block_state_id(&id) {
                        let flags = BlockUpdateFlags::CLIENTS | BlockUpdateFlags::NEIGHBORS;
                        if matches!(level.set_block(&mut *server, target, state, flags), Ok(true)) {
                            grown = Some(target);
                        }
                    }
                }
            }
        }
        VINE => {
            let target = [pos[0], pos[1] - 1, pos[2]];
            let free = is_air_id(level.block(&*server, target).map(|key| key.id(&*server)).as_deref());
            if free {
                let mut spec = String::from("minecraft:vine[up=false");
                let mut complete = true;
                let mut sides = 0;
                for side in ["north", "east", "south", "west"] {
                    match level.block_property(&*server, pos, side) {
                        Some(value) => {
                            sides += usize::from(value == "true");
                            spec.push_str(&format!(",{side}={value}"));
                        }
                        None => {
                            complete = false;
                            break;
                        }
                    }
                }
                // A vine hanging only from the ceiling (`up` alone) has no side to grow down on.
                if complete && sides > 0 {
                    spec.push(']');
                    if let Some(state) = server.block_state_id(&spec) {
                        let flags = BlockUpdateFlags::CLIENTS | BlockUpdateFlags::NEIGHBORS;
                        if matches!(level.set_block(&mut *server, target, state, flags), Ok(true)) {
                            grown = Some(target);
                        }
                    }
                }
            }
        }
        NETHER_WART => {
            if let Some(age) = level.block_property(&*server, pos, "age").and_then(|age| age.parse::<i32>().ok()) {
                if age < NETHER_WART_MAX_AGE {
                    let spec = format!("{NETHER_WART}[age={}]", age + 1);
                    if let Some(state) = server.block_state_id(&spec) {
                        let flags = BlockUpdateFlags::CLIENTS | BlockUpdateFlags::NEIGHBORS;
                        if matches!(level.set_block(&mut *server, pos, state, flags), Ok(true)) {
                            grown = Some(pos);
                        }
                    }
                }
            }
        }
        _ => {}
    }

    let Some(grown_pos) = grown else { return Flow::Continue };

    // Creative keeps the meal; anything unknowable consumes it (see PORT-REPORT.md).
    let creative = event
        .player
        .and_then(|uuid| server.player(uuid))
        .and_then(|player| player.is_creative(&*server))
        .unwrap_or(false);
    if !creative {
        if let Some(held) = event.stack.take() {
            *event.stack = held.shrink(1);
        }
    }

    // TODO(api): the `15` data value for level event 1505 is vanilla's particle count; not verified
    // against this build, it only affects the particle spread, never the growth.
    let _ = level.level_event(&mut *server, LEVEL_EVENT_PLANT_GROWTH, grown_pos, PLANT_GROWTH_DATA);

    event.successful = true;
    Flow::Cancel
}

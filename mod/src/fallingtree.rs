// SPDX-License-Identifier: LGPL-3.0-only
//! Port of **FallingTree 25** to the native Horizon `better_horizon` module.
//!
//! This file is licensed under LGPL-3.0 (port of FallingTree by Rakambda).
//! Source: <https://github.com/Rakambda/FallingTree>
//! Original author: **Rakambda** (from the jar's `fabric.mod.json`; the `fr.rakambda.fallingtree`
//! package). The jar declares the license as `LGPL-3.0` without an only/or-later suffix, so this
//! file is marked `LGPL-3.0-only`.
//! Version ported: `25` (`FallingTree-26.3-25.jar`).
//!
//! Ported behavior (upstream's `INSTANTANEOUS` mode, the default):
//! - a player breaks a log with an axe (`minecraft:*_axe`) on the server; the whole tree is felled
//!   at once instead of block by block;
//! - the tree is the BFS component of the same log block id over the 26 neighbours, at most
//!   `MAX_LOGS` blocks; it only counts as a tree when a leaf block (`*_leaves`) sits within two
//!   blocks of one of those logs, otherwise it is a build and only the clicked block breaks;
//! - every log except the broken one is destroyed with drops (`Level::destroy_block`, the axe as
//!   tool), the axe loses one durability per log through `Living::hurt_and_break`, and felling
//!   stops as soon as the axe breaks;
//! - sneaking fells a single block, as upstream's `sneak_bypass` config does when enabled;
//! - leaves are never touched: they decay on their own, as in vanilla.
//!
//! Not ported:
//! - `SHIFT_DOWN` / `INSTANTANEOUS` delivery modes (`delivery_mode`), the `fall` animation and the
//!   `ENTITIES`/`BLOCKS` sound and particle settings;
//! - `tree.leaves` / `tree.logs` / `tree.trees` detection settings, `max_scan_size`,
//!   `break_mode` (`WHOLE_TREE`/`ABOVE_CUT`/`ABOVE_Y`/`MANGROVE`), `tree_felling` per-item limits,
//!   `damage_multiplicator`, `require_sneak`, `notification`, `persist_required`, `deny_list` and
//!   the `fallingtree:axe` tag — this port accepts any `_axe` and always damages by one;
//! - mushroom, crimson/warped "trees" beyond the `_stem`/`_hyphae` suffix match, nether "vines"
//!   and the special mangrove BFS;
//! - the config screen and the `PlayerBlockBreakEvents.BEFORE` per-block "is this a tree" cache.

use mod_api::*;

const LOG_TAG: &str = "minecraft:logs";
/// Upper bound on felled logs, as upstream's `max_scan_size` default (256).
const MAX_LOGS: usize = 256;
/// Leaves this far (Chebyshev distance) from a found log mark the component as a real tree.
/// Upstream's leaf detection is configurable; 2 lets big oak canopies count as a tree.
const LEAF_REACH: i32 = 2;

fn block_id(level: LevelRef, server: &dyn Host, pos: [i32; 3]) -> Option<String> {
    level.block(server, pos).map(|key| key.id(server))
}

fn is_log(server: &dyn Host, key: BlockKey) -> bool {
    if server.block_in_tag(key, LOG_TAG) == Some(true) {
        return true;
    }
    // Fallback for builds without the merged block tags: the vanilla log/wood/stem/hyphae suffixes.
    let id = key.id(server);
    ["_log", "_wood", "_stem", "_hyphae"].iter().any(|suffix| id.ends_with(suffix))
}

fn is_leaves(id: &str) -> bool {
    id.ends_with("_leaves")
}

/// The 26 neighbours of `pos`.
fn neighbours(pos: [i32; 3], reach: i32) -> Vec<[i32; 3]> {
    let mut out = Vec::with_capacity(((2 * reach + 1) * (2 * reach + 1) * (2 * reach + 1) - 1) as usize);
    for dx in -reach..=reach {
        for dy in -reach..=reach {
            for dz in -reach..=reach {
                if dx == 0 && dy == 0 && dz == 0 {
                    continue;
                }
                out.push([pos[0] + dx, pos[1] + dy, pos[2] + dz]);
            }
        }
    }
    out
}

/// `Hooks::break_block` (NeoForge's `BreakBlockEvent`): where `ServerPlayerGameMode.destroyBlock`
/// starts, server side. The clicked block still breaks as vanilla does; this only adds the rest
/// of the tree, so the hook always returns `Flow::Continue`.
pub fn break_block(server: &mut dyn ServerHost, event: &mut BreakBlockEvent<'_>) -> Flow {
    // The event carries no player: the acting one is swapped in for its duration.
    let Some(player) = server.players().acting_player() else { return Flow::Continue };

    // Sneaking fells one block. `None` (unknowable) is treated as sneaking: doing less is safe.
    if player.is_secondary_use_active(&*server) != Some(false) {
        return Flow::Continue;
    }

    let Some(living) = server.living(player.entity()) else { return Flow::Continue };
    if axe_in_hand(&*server, living).is_none() {
        return Flow::Continue;
    }

    let Some(level) = player.level(&*server) else { return Flow::Continue };
    let pos = event.pos;
    let Some(origin_key) = level.block(&*server, pos) else { return Flow::Continue };
    if !is_log(&*server, origin_key) {
        return Flow::Continue;
    }
    let origin_id = origin_key.id(&*server);

    // BFS over the same log block id, 26 neighbours, capped at MAX_LOGS.
    let mut found: Vec<[i32; 3]> = Vec::new();
    found.push(pos);
    let mut index = 0;
    while index < found.len() && found.len() < MAX_LOGS {
        let current = found[index];
        index += 1;
        for next in neighbours(current, 1) {
            if found.len() >= MAX_LOGS {
                break;
            }
            if found.contains(&next) {
                continue;
            }
            if block_id(level, &*server, next).as_deref() == Some(origin_id.as_str()) {
                found.push(next);
            }
        }
    }

    if found.len() <= 1 {
        return Flow::Continue;
    }

    // A build of logs without leaves is not a tree: leave it to vanilla.
    let mut has_leaves = false;
    'scan: for log_pos in &found {
        for probe in neighbours(*log_pos, LEAF_REACH) {
            if let Some(id) = block_id(level, &*server, probe) {
                if is_leaves(&id) {
                    has_leaves = true;
                    break 'scan;
                }
            }
        }
    }
    if !has_leaves {
        return Flow::Continue;
    }

    // Every log but the clicked one: destroy with drops, one durability per log; stop as soon as
    // the hand no longer holds an axe (it broke).
    for log_pos in found.iter().skip(1) {
        let Some(tool) = axe_in_hand(&*server, living) else { break };
        let _ = level.destroy_block(&mut *server, *log_pos, true, Some(&tool), false);
        let _ = living.hurt_and_break(&mut *server, EquipmentSlot::MainHand, 1);
    }

    Flow::Continue
}

/// The main-hand stack when it is a vanilla axe.
fn axe_in_hand(server: &dyn Host, living: LivingRef) -> Option<ItemStack> {
    let stack = living.hand_item(server, Hand::Main)?;
    let id = stack.item().id(server);
    (id.starts_with("minecraft:") && id.ends_with("_axe")).then_some(stack)
}

// SPDX-License-Identifier: MIT
//! Port of **ClickThrough Plus 3.6.5+26.3-pre-3** to the native Horizon `better_horizon` module.
//!
//! Source: <https://github.com/cassiancc/ClickThrough-Plus>
//! Original author: **cassiancc**; contributor **Giselbaer**.
//! License: **MIT**, declared by the jar's `fabric.mod.json`. The jar ships no `LICENSE` file,
//! so that manifest is the only record of the license.
//!
//! Ported behavior (upstream swaps the crosshair target in a client mixin, `ItemUseMixin` and
//! `helpers/ModHelpers.switchCrosshairTarget`; this port answers in the interaction hooks instead):
//! - right click on a wall sign (`minecraft:*_wall_sign`, not a hanging sign), in the block's own use
//!   phase (`UsePhase::Block`), opens the menu of the container block behind the sign instead of
//!   editing the sign;
//! - right click on `minecraft:item_frame` or `minecraft:glow_item_frame` opens the menu of the
//!   container block the frame hangs on instead of rotating the item inside the frame;
//! - the block behind a hanging block or entity is `pos - facing`, where `facing` is the wall sign's
//!   `facing` property or the hanging entity's `hanging_direction`;
//! - the block behind counts as a container when it has a block entity (`block_entity`) and is not
//!   itself a sign;
//! - a held shift key (`is_shift_key_down`) leaves the vanilla interaction alone: the sign is
//!   edited and the framed item is rotated;
//! - the menu opens with `PlayerRef::open_menu` and answers `InteractionResult::Success` with
//!   `Flow::Cancel` / `Some(InteractionResult::Success)`; a refused open keeps vanilla running;
//! - the client repeats the same check and answers the same way while opening nothing, so its
//!   prediction agrees with the server.
//!
//! Not ported:
//! - **the configurable container list** of the original (`config/ModLists`, `config/ModConfig`,
//!   whose defaults are `minecraft:ender_chest`, `minecraft:vault`, `minecraft:composter`,
//!   `minecraft:respawn_anchor`, `minecraft:jukebox`, `minecraft:decorated_pot`,
//!   `minecraft:chiseled_bookshelf`, `minecraft:beacon`, `minecraft:stonecutter`,
//!   `minecraft:grindstone` and `minecraft:crafting_table`): this port opens a menu for every block
//!   with a block entity, which is a superset of any such list;
//! - **Fast Item Frames compatibility** (`compat/FastItemFramesCompat`);
//! - **the key bind and the toggle overlay message** (`ClickThrough`, `helpers/ModHelpers`);
//! - `SneakingCancelsInteractionMixin`'s inversion of the sneak answer: this port only reads the
//!   plain shift key state.

use mod_api::*;

const SETTING_MOD: &str = "better_horizon";
const SETTING_KEY: &str = "clickthrough";

/// A wall sign of any wood (`minecraft:oak_wall_sign`...): its `facing` points away from the
/// block it hangs on. Hanging signs are left out: their `facing` runs along the wall.
fn is_wall_sign(id: &str) -> bool {
    id.ends_with("_wall_sign")
}

/// Item frames, glow variant included.
const FRAMES: [&str; 2] = ["minecraft:item_frame", "minecraft:glow_item_frame"];

/// `better_horizon`'s `clickthrough` setting turned off.
fn module_off(host: &dyn Host) -> bool {
    host.setting(SETTING_MOD, SETTING_KEY).as_deref() == Some("false")
}

/// The unit offset a `facing` value names.
fn facing_offset(facing: &str) -> Option<[i32; 3]> {
    match facing {
        "north" => Some([0, 0, -1]),
        "south" => Some([0, 0, 1]),
        "west" => Some([-1, 0, 0]),
        "east" => Some([1, 0, 0]),
        "down" => Some([0, -1, 0]),
        "up" => Some([0, 1, 0]),
        _ => None,
    }
}

/// Every sign block id: the standing one keeps a `rotation`, the rest end with `_sign`.
fn is_sign(block_id: &str) -> bool {
    block_id == "minecraft:sign" || block_id.ends_with("_sign")
}

/// The block the wall sign at `pos` hangs on: `pos - facing`.
fn behind_wall_sign(host: &dyn Host, level: LevelRef, pos: [i32; 3]) -> Option<[i32; 3]> {
    let block_id = level.block(host, pos)?.id(host);
    if !is_wall_sign(&block_id) {
        return None;
    }
    let offset = facing_offset(&level.block_property(host, pos, "facing")?)?;
    Some([pos[0] - offset[0], pos[1] - offset[1], pos[2] - offset[2]])
}

/// The block entity of the container behind a sign or frame, unless that block is a sign itself.
fn container_behind(host: &dyn Host, level: LevelRef, pos: [i32; 3]) -> Option<BlockEntityRef> {
    let block_id = level.block(host, pos)?.id(host);
    if is_sign(&block_id) {
        return None;
    }
    host.block_entity(level, pos)
}

/// The block the item frame occupies, read from its position: the middle of a frame's box stays
/// inside the block it hangs in, so flooring it gives that block.
fn frame_block(host: &dyn Host, entity: EntityRef) -> Option<[i32; 3]> {
    let position = entity.position(host)?;
    Some([position[0].floor() as i32, position[1].floor() as i32, position[2].floor() as i32])
}

/// Whether the player holds shift, which in upstream hands the interaction back to vanilla.
fn shift_down(host: &dyn Host, player: PlayerRef) -> bool {
    player.entity().is_shift_key_down(host) == Some(true)
}

/// The acting player and the container behind the frame they right-clicked, when that click goes
/// through to the container. `None` whenever the vanilla interaction must keep running.
fn behind_frame(host: &dyn Host, player: PlayerRef, event: &EntityInteractEvent<'_>) -> Option<(PlayerRef, BlockEntityRef)> {
    if !FRAMES.contains(&event.kind) {
        return None;
    }
    if shift_down(host, player) {
        return None;
    }
    let entity = host.entity(event.entity as u32)?;
    let frame = frame_block(host, entity)?;
    // The frame faces away from the block it hangs on.
    let offset = entity.hanging_direction(host)?.normal();
    let behind = [frame[0] - offset[0], frame[1] - offset[1], frame[2] - offset[2]];
    let level = entity.level(host)?;
    let container = container_behind(host, level, behind)?;
    Some((player, container))
}

/// Called from the common `impl Hooks` in `lib.rs`.
pub fn use_item_on_block(host: HostSide, event: &mut UseItemOnBlockEvent<'_>) -> Flow {
    let click = event.click;
    // Only the block's own use phase: an item's use on the sign stays with the item, so a sign is
    // not placed, a bucket is not emptied and a bucket's contents are not spilled through it.
    if !matches!(&event.phase, UsePhase::Block) {
        return Flow::Continue;
    }

    match host {
        HostSide::Server(server) => {
            if module_off(&*server) {
                return Flow::Continue;
            }
            let dimension = click.dimension.key().to_string();
            let Some(level) = server.level(&dimension) else { return Flow::Continue };
            let Some(behind) = behind_wall_sign(&*server, level, click.pos) else { return Flow::Continue };
            let Some(player) = server.player(click.player) else { return Flow::Continue };
            if shift_down(&*server, player) {
                return Flow::Continue;
            }
            let Some(container) = container_behind(&*server, level, behind) else { return Flow::Continue };
            // A refused or failed open (wrong level, no menu, unconnected player) keeps vanilla.
            if !matches!(player.open_menu(&mut *server, container), Ok(true)) {
                return Flow::Continue;
            }
            *event.cancellation_result = InteractionResult::Success;
            Flow::Cancel
        }
        HostSide::Client(client) => {
            // The same answer as the server, predicted without opening anything.
            if module_off(&*client) {
                return Flow::Continue;
            }
            let dimension = click.dimension.key().to_string();
            let Some(level) = client.level(&dimension) else { return Flow::Continue };
            let Some(behind) = behind_wall_sign(&*client, level, click.pos) else { return Flow::Continue };
            let Some(player) = client.local_player() else { return Flow::Continue };
            if shift_down(&*client, player) {
                return Flow::Continue;
            }
            if container_behind(&*client, level, behind).is_none() {
                return Flow::Continue;
            }
            *event.cancellation_result = InteractionResult::Success;
            Flow::Cancel
        }
    }
}

/// Called from the common `impl Hooks` in `lib.rs`.
// TODO(api): `EntityInteractEvent` names no player, so the acting player comes from
// `players().acting_player()`; when the API cannot supply one the frame click passes through.
pub fn entity_interact(host: HostSide, event: &mut EntityInteractEvent<'_>) -> Option<InteractionResult> {
    match host {
        HostSide::Server(server) => {
            if module_off(&*server) {
                return None;
            }
            // The acting player: the one whose action this hook hears; the event names none.
            let player = server.players().acting_player()?;
            let Some((player, container)) = behind_frame(&*server, player, event) else { return None };
            // A refused open keeps vanilla: the framed item is rotated as usual.
            if !matches!(player.open_menu(&mut *server, container), Ok(true)) {
                return None;
            }
            Some(InteractionResult::Success)
        }
        HostSide::Client(client) => {
            // The same answer as the server, predicted without opening anything.
            if module_off(&*client) {
                return None;
            }
            // TODO(api): `hanging_direction` is documented as a server-side read; if it answers
            // `None` on a client the check falls through and the client predicts the vanilla frame
            // rotation while the server opens the container.
            let player = client.local_player()?;
            if behind_frame(&*client, player, event).is_none() {
                return None;
            }
            Some(InteractionResult::Success)
        }
    }
}
//! Port of **Shearable Vines 2.0.0+26.3** to the native Horizon `better_horizon` module.
//!
//! Source: <https://github.com/Roundaround/mc-fabric-shearable-vines>
//! Original author: **Roundaround**.
//! License: **MIT**, retaining upstream attribution. Turning the module off stops new
//! shearing; vines sheared earlier stay sheared.
//!
//! Ported behavior:
//! - `minecraft:shears` on `minecraft:vine`, on `UsePhase::ItemBeforeBlock`, shears an unsheared vine;
//! - plays `minecraft:block.growing_plant.crop` (`SoundSource::Blocks`, volume/pitch `1.0`) at block center;
//! - consumes one shears durability in the used hand via `living_hurt_and_break`;
//! - emits `minecraft:block_change` with `GameEventContext`;
//! - records `[x, y, z]` in a persistent per-chunk attachment (`Holder::Chunk`, codec `pos: Tag::IntArray`);
//! - cancels random growth for sheared vines;
//! - lazily removes marks when the marked position is accessed and is no longer `minecraft:vine`.
//!
//! Not ported: upstream advancement **`ITEM_USED_ON_BLOCK`**; there is no advancement API.

use mod_api::*;

const VINE_BLOCK: &str = "minecraft:vine";
const SHEARS_ITEM: &str = "minecraft:shears";
const SOUND_CROP: &str = "minecraft:block.growing_plant.crop";
const GAME_EVENT_BLOCK_CHANGE: &str = "minecraft:block_change";

/// Persistent sheared-vine positions, split between chunks with `x >> 4` / `z >> 4`.
pub static SHEARED: AttachmentType<Vec<[i32; 3]>> = AttachmentType {
    namespace: "better_horizon",
    name: "sheared_vines",
    default: Vec::new,
    codec: Some(AttachmentCodec { encode: encode_sheared, decode: decode_sheared }),
    copy_on_death: false,
    sync: false,
};

fn encode_sheared(positions: &Vec<[i32; 3]>) -> Result<Compound, AttachmentError> {
    let mut flat = Vec::with_capacity(positions.len().saturating_mul(3));
    for &[x, y, z] in positions {
        flat.push(x);
        flat.push(y);
        flat.push(z);
    }
    let mut compound = Compound::new();
    compound.insert("pos".into(), Tag::IntArray(flat));
    Ok(compound)
}

fn decode_sheared(compound: &Compound) -> Result<Vec<[i32; 3]>, AttachmentError> {
    // Missing/malformed `pos` currently yields an empty mark list rather than panicking.
    let flat = match compound.iter().find(|(key, _)| key.0.iter().copied().eq("pos".encode_utf16())).map(|(_, tag)| tag) {
        Some(Tag::IntArray(flat)) => flat,
        _ => return Ok(Vec::new()),
    };
    let mut positions = Vec::with_capacity(flat.len() / 3);
    for xyz in flat.chunks_exact(3) {
        positions.push([xyz[0], xyz[1], xyz[2]]);
    }
    Ok(positions)
}

fn chunk_holder(pos: [i32; 3]) -> Holder {
    Holder::Chunk([pos[0] >> 4, pos[2] >> 4])
}

fn is_sheared(store: &mut dyn AttachmentStore, pos: [i32; 3]) -> bool {
    SHEARED.get(store, chunk_holder(pos)).map(|v| v.contains(&pos)).unwrap_or(false)
}

fn mark_sheared(store: &mut dyn AttachmentStore, pos: [i32; 3]) {
    let Ok(mut positions) = SHEARED.get(store, chunk_holder(pos)) else { return };
    if positions.iter().any(|&p| p == pos) {
        return;
    }
    positions.push(pos);
    let _ = SHEARED.set(store, chunk_holder(pos), positions);
}

fn clear_sheared(store: &mut dyn AttachmentStore, pos: [i32; 3]) {
    let Ok(mut positions) = SHEARED.get(store, chunk_holder(pos)) else { return };
    let old_len = positions.len();
    positions.retain(|&p| p != pos);
    if positions.len() == old_len {
        return;
    }
    if positions.is_empty() {
        let _ = SHEARED.remove(store, chunk_holder(pos));
    } else {
        let _ = SHEARED.set(store, chunk_holder(pos), positions);
    }
}

fn block_center(pos: [i32; 3]) -> [f64; 3] {
    [pos[0] as f64 + 0.5, pos[1] as f64 + 0.5, pos[2] as f64 + 0.5]
}

/// Called from the common `impl Hooks` in `lib.rs`.
pub fn use_item_on_block(host: HostSide, event: &mut UseItemOnBlockEvent<'_>) -> Flow {
    let click = event.click;
    let HostSide::Server(server) = host else {
        // TODO(api): `sync: false` leaves sheared state unreadable on `HostSide::Client`.
        // Spec requires Success-without-actions on client, but Pass when sheared state is unknowable;
        // verify harness behavior. No cancellation or client-side mutation is performed here.
        return Flow::Continue;
    };

    let dimension = click.dimension.key().to_string();
    let Some(level) = server.level(&dimension) else { return Flow::Continue };
    let Some(block_key) = level.block(&*server, click.pos) else {
        clear_sheared(server.attachments(), click.pos); // lazy cleanup when the marked block is gone
        return Flow::Continue;
    };

    let is_vine = server.block_key(VINE_BLOCK) == Some(block_key);
    if !is_vine {
        clear_sheared(server.attachments(), click.pos); // lazy cleanup when no longer `minecraft:vine`
        return Flow::Continue;
    }

    // Perform lazy cleanup before phase/item filtering whenever this server hook accesses the position.
    if !matches!(&event.phase, UsePhase::ItemBeforeBlock) { return Flow::Continue; }
    let Some(stack) = click.stack else { return Flow::Continue };
    if Identifier::parse(SHEARS_ITEM).ok().and_then(|id| server.item_key(&id)) != Some(stack.item()) { return Flow::Continue; }
    if is_sheared(server.attachments(), click.pos) { return Flow::Continue; }

    let at = block_center(click.pos);

    let _ = level.play_sound(&mut *server, SOUND_CROP, at, SoundSource::Blocks, 1.0, 1.0);

    let slot = match &click.hand {
        Hand::Main => EquipmentSlot::MainHand,
        Hand::Off => EquipmentSlot::OffHand,
    };
    if let Some(player) = server.player(click.player) {
        if let Some(living) = server.living(player.entity()) {
            let _ = living.hurt_and_break(&mut *server, slot, 1);
        }
    }

    let source_entity = server.player(click.player).map(|player| player.entity());
    let context = GameEventContext { source_entity, affected_state: None };
    let _ = level.game_event(&mut *server, GAME_EVENT_BLOCK_CHANGE, at, context);

    mark_sheared(server.attachments(), click.pos);
    // No advancement call: upstream `ITEM_USED_ON_BLOCK` is skipped because this API has no advancement support.
    *event.cancellation_result = InteractionResult::Success;
    Flow::Cancel
}

pub struct VinePart;

#[mod_api::horizon_part]
impl BlockPart for VinePart {
    fn random_tick(&self, level: &mut dyn LevelWriteHost, event: &mut RandomTickEvent) -> Flow {
        let pos = block_pos_xyz(&event.pos);
        if is_sheared(level.attachments(), pos) { Flow::Cancel } else { Flow::Continue }
    }
}

fn block_pos_xyz(pos: &BlockPos) -> [i32; 3] {
    [pos.x, pos.y, pos.z]
}

pub fn register(r: &mut dyn Registrar, _cx: &RegistrationContext) {
    let key = r.block_key(VINE_BLOCK);
    r.block_part(key, VinePart);
    // No attachment registration call is emitted: `SHEARED` is a static `AttachmentType`.
}

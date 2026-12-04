//! Port of **Right Click Harvest 4.6.2+26.3.x** to the native Horizon `better_horizon` module.
//!
//! Source: <https://github.com/JamCoreModding/right-click-harvest>
//! Original author: **Jamalam** (as declared in the jar's `fabric.mod.json`).
//! License: **MIT**, retaining upstream attribution.
//! Version ported: `4.6.2+26.3.x` (fabric jar `rightclickharvest-fabric-4.6.2+26.3.x.jar`).
//!
//! Ported behavior (right click with an empty hand or any item but bone meal, on the server):
//! - mature `minecraft:wheat`, `minecraft:carrots`, `minecraft:potatoes`, `minecraft:beetroots`
//!   (`age` at its maximum), `minecraft:nether_wart` (`age=3`) and `minecraft:cocoa` (`age=2`);
//! - the drops are rolled from the crop's own loot table (`Level::block_drops`, i.e.
//!   `Block.getDrops` with the clicked stack as tool), one seed/produce item is eaten from
//!   them (replant cost) and the rest is spawned as item entities at the crop position;
//! - the block is set back to `age=0` with `Level::set_block` (`CLIENTS | NEIGHBORS`);
//! - a crop break sound plays at the block center, the interaction result is `Success`;
//! - the vanilla use is suppressed (`Flow::Cancel`); an immature crop keeps `Flow::Continue`.
//!
//! Not ported / skipped:
//! - **hunger cost** (`rightclickharvest:config` `hungerCost`) and **experience** drops:
//!   no food/exhaustion or XP hook is used here;
//! - **sugar cane and cactus** harvesting (upstream supports them through a different path);
//! - inserting the harvest into the player's inventory (`ItemHandler`-like step): the drops
//!   always become item entities at the crop position;
//! - client-side prediction/particles and the in-game config screen.

use mod_api::*;

const BONE_MEAL: &str = "minecraft:bone_meal";

/// One harvestable crop: block id, highest `age` value, the item eaten to replant, sound.
struct Crop {
    block: &'static str,
    max_age: &'static str,
    seed: &'static str,
    sound: &'static str,
}

const CROPS: &[Crop] = &[
    Crop {
        block: "minecraft:wheat",
        max_age: "7",
        seed: "minecraft:wheat_seeds",
        sound: "minecraft:block.crop.break",
    },
    Crop {
        block: "minecraft:carrots",
        max_age: "7",
        seed: "minecraft:carrot",
        sound: "minecraft:block.crop.break",
    },
    Crop {
        block: "minecraft:potatoes",
        max_age: "7",
        seed: "minecraft:potato",
        sound: "minecraft:block.crop.break",
    },
    Crop {
        block: "minecraft:beetroots",
        max_age: "3",
        seed: "minecraft:beetroot_seeds",
        sound: "minecraft:block.crop.break",
    },
    Crop {
        block: "minecraft:nether_wart",
        max_age: "3",
        seed: "minecraft:nether_wart",
        sound: "minecraft:block.nether_wart.break",
    },
    Crop {
        block: "minecraft:cocoa",
        max_age: "2",
        seed: "minecraft:cocoa_beans",
        // Cocoa sounds like wood (`SoundType.WOOD`).
        sound: "minecraft:block.wood.break",
    },
];

fn crop_for(block_id: &str) -> Option<&'static Crop> {
    CROPS.iter().find(|crop| crop.block == block_id)
}

fn block_center(pos: [i32; 3]) -> [f64; 3] {
    [pos[0] as f64 + 0.5, pos[1] as f64 + 0.5, pos[2] as f64 + 0.5]
}

fn item_key_of(server: &dyn ServerHost, id: &str) -> Option<ItemKey> {
    Identifier::parse(id).ok().and_then(|identifier| server.item_key(&identifier))
}

/// Called from the common `impl Hooks` in `lib.rs`.
pub fn use_item_on_block(host: HostSide, event: &mut UseItemOnBlockEvent<'_>) -> Flow {
    let click = event.click;
    let HostSide::Server(server) = host else { return Flow::Continue };

    let dimension = click.dimension.key().to_string();
    let Some(level) = server.level(&dimension) else { return Flow::Continue };
    let Some(block_key) = level.block(&*server, click.pos) else { return Flow::Continue };
    let block_id = block_key.id(&*server);
    let Some(crop) = crop_for(&block_id) else { return Flow::Continue };

    // Maturity first: an immature crop must stay untouched, in every phase.
    let Some(age) = level.block_property(&*server, click.pos, "age") else { return Flow::Continue };
    if age != crop.max_age {
        return Flow::Continue;
    }

    if !matches!(&event.phase, UsePhase::ItemBeforeBlock) {
        return Flow::Continue;
    }

    // Any hand content is allowed except bone meal.
    let Some(bone_meal) = item_key_of(&*server, BONE_MEAL) else { return Flow::Continue };
    if click.stack.map(|stack| stack.item()) == Some(bone_meal) {
        return Flow::Continue;
    }

    // Roll the crop's loot table with the clicked stack as tool, without breaking the block.
    let entity = server.player(click.player).map(|player| player.entity());
    let Ok(Some(drops)) = level.block_drops(&mut *server, click.pos, click.stack, entity) else {
        return Flow::Continue;
    };

    // Replant: same crop, `age=0`. If the write is refused, nothing is dropped and vanilla runs.
    // Cocoa hangs on a side of the log: keep its `facing`.
    let replant_id = match level.block_property(&*server, click.pos, "facing") {
        Some(facing) => format!("{}[age=0,facing={facing}]", crop.block),
        None => format!("{}[age=0]", crop.block),
    };
    let Some(replant) = server.block_state_id(&replant_id) else { return Flow::Continue };
    let flags = BlockUpdateFlags::CLIENTS | BlockUpdateFlags::NEIGHBORS;
    if !matches!(level.set_block(&mut *server, click.pos, replant, flags), Ok(true)) {
        return Flow::Continue;
    }

    // Replanting eats exactly one seed/produce item when the roll produced one.
    let seed = item_key_of(&*server, crop.seed);
    let mut eaten = false;
    for stack in drops {
        let is_seed = !eaten && seed == Some(stack.item());
        let stack = if is_seed {
            eaten = true;
            match stack.shrink(1) {
                Some(rest) => rest,
                None => continue,
            }
        } else {
            stack
        };
        let _ = level.pop_resource(&mut *server, click.pos, stack);
    }

    let at = block_center(click.pos);
    let _ = level.play_sound(&mut *server, crop.sound, at, SoundSource::Blocks, 1.0, 1.0);

    // No advancement trigger: the API has none.
    *event.cancellation_result = InteractionResult::Success;
    Flow::Cancel
}

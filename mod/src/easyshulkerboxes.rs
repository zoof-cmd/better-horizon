// SPDX-License-Identifier: MPL-2.0
//! Port of **Easy Shulker Boxes 26.3.3** to the native Horizon `better_horizon` module.
//!
//! This file is licensed under MPL-2.0 (port of Easy Shulker Boxes by Fuzs).
//! Source: https://github.com/Fuzss/easy-shulker-boxes
//! Original author: **Fuzs**; license **MPL-2.0**; environment `*` (both sides).
//! Version ported: `26.3.3` (`easyshulkerboxes-v26.3.3-mc26.3.x+fabric.jar`).
//!
//! Ported behavior: right-click a shulker box in inventory to interact with its
//! contents without placing it:
//! - Right-click with an item on cursor (not a shulker box): insert that item
//!   into the shulker box's first empty slot, cursor becomes empty.
//! - Right-click with empty cursor on a shulker box: take the item from the
//!   last occupied slot in the shulker box onto the cursor.
//! - Otherwise vanilla behavior.
//!
//! Not ported:
//! - Ender chest interaction (original has a datapack for that, not code);
//! - Reinforced Shulker Boxes integration (requires their items to be registered);
//! - Tooltip preview (requires ItemPart::tooltip hook, not available here);
//! - Config screen (original uses Cloth Config).

use mod_api::*;
use mod_api::__private::{item_key_id, item_key};
use mod_api::nbt::{Tag, Compound, JavaString};

const MOD_ID: &str = "better_horizon";
const MODULE_KEY: &str = "easyshulkerboxes";

/// Encode an ItemStack into an NBT Compound suitable for `minecraft:container` list.
/// Host-less registry lookups; `item_stacked_on_other` gets no host.
fn encode(stack: &ItemStack) -> Option<Compound> {
    let id = item_key_id(stack.item())?; // host-less item key -> id
    let mut compound = Compound::new();
    compound.insert(JavaString::from("id"), Tag::String(id.into()));
    compound.insert(JavaString::from("count"), Tag::Int(stack.count() as i32));
    // components
    if let Some(comps) = stack.components() {
        let mut comp_compound = comps.as_nbt().clone();
        // add damage if present
        if let Some(dmg) = stack.damage_component() {
            comp_compound.insert(JavaString::from("minecraft:damage"), Tag::Int(dmg as i32));
        }
        if !comp_compound.is_empty() {
            compound.insert(JavaString::from("components"), Tag::Compound(comp_compound));
        }
    }
    Some(compound)
}

/// Decode an NBT Compound (from container list item) into an ItemStack.
/// Host-less registry lookups; `item_stacked_on_other` gets no host.
fn decode(compound: &Compound) -> Option<ItemStack> {
    let id = compound.iter().find(|(k, _)| k.to_string_lossy() == "id")?.1;
    let id_str = match id {
        Tag::String(s) => s.as_str(),
        _ => return None,
    };
    let count = compound.iter().find(|(k, _)| k.to_string_lossy() == "count")?.1;
    let count_val = match count {
        Tag::Int(i) => *i as u32,
        _ => return None,
    };
    let item_key = item_key(id_str)?; // host-less id -> item key
    let mut stack = ItemStack::new(item_key, count_val)?;
    if let Some(comps_tag) = compound.iter().find(|(k, _)| k.to_string_lossy() == "components")?.1 {
        if let Tag::Compound(comp_compound) = comps_tag {
            stack.apply_components(comp_compound).ok()?;
        }
    }
    Some(stack)
}

/// Get the container list from a shulker box's `minecraft:container` component.
fn get_container(stack: &ItemStack) -> Vec<Compound> {
    let Some(comps) = stack.components() else { return Vec::new() };
    let nbt = comps.as_nbt();
    let Some(container_tag) = nbt.iter().find(|(k, _)| k.to_string_lossy() == "minecraft:container")?.1 else {
        return Vec::new();
    };
    let Tag::List(list) = container_tag else { return Vec::new() };
    list.iter().filter_map(|tag| {
        if let Tag::Compound(c) = tag { Some(c.clone()) } else { None }
    }).collect()
}

/// Set the container list on a shulker box stack.
fn set_container(stack: &mut ItemStack, container: Vec<Compound>) -> Result<(), StackError> {
    let mut patch = Compound::new();
    let list = container.into_iter().map(Tag::Compound).collect::<Vec<Tag>>();
    patch.insert(JavaString::from("minecraft:container"), Tag::List(list));
    stack.apply_components(&patch)
}

/// Find first empty slot in container (0..27).
fn find_empty_slot(container: &[Compound]) -> Option<usize> {
    let mut occupied = [false; 27];
    for entry in container {
        if let Some(slot_tag) = entry.iter().find(|(k, _)| k.to_string_lossy() == "slot")?.1 {
            if let Tag::Int(slot) = slot_tag {
                let idx = *slot as usize;
                if idx < 27 { occupied[idx] = true; }
            }
        }
    }
    (0..27).find(|&i| !occupied[i])
}

/// Find last occupied slot in container (max slot index).
fn find_last_occupied_slot(container: &[Compound]) -> Option<usize> {
    let mut max_slot = None;
    for entry in container {
        if let Some(slot_tag) = entry.iter().find(|(k, _)| k.to_string_lossy() == "slot")?.1 {
            if let Tag::Int(slot) = slot_tag {
                let idx = *slot as usize;
                if idx < 27 {
                    max_slot = max_slot.map_or(Some(idx), |m| Some(m.max(idx)));
                }
            }
        }
    }
    max_slot
}

/// Check if an item is a shulker box by its id suffix.
fn is_shulker_box(stack: &ItemStack, context: &dyn LoopContext) -> bool {
    // Try context.registry for item id; fallback to crate::item_id if available
    // Since we can't use context.item_id, we use the private item_key_id
    let Some(id) = item_key_id(stack.item()) else { return false };
    id.ends_with("shulker_box")
}

/// `Hooks::item_stacked_on_other`: right-click interaction with shulker box in inventory.
pub fn item_stacked_on_other(context: &dyn LoopContext, event: &mut ItemStackedOnOtherEvent<'_, '_>) -> Flow {
    // Check module toggle
    if context.setting(MOD_ID, MODULE_KEY).as_deref() == Some("false") {
        return Flow::Continue;
    }

    // Only right-click (primary = false for right click)
    if event.event.primary {
        return Flow::Continue;
    }

    let stacked = event.event;
    let player = stacked.player?; // None on server? but hook runs on both sides

    // Get the clicked slot (the shulker box)
    let clicked_slot = stacked.clicked;
    let shulker_opt = clicked_slot.item();
    let Some(mut shulker) = shulker_opt else { return Flow::Continue };

    // Must be exactly 1 shulker box
    if shulker.count() != 1 || !is_shulker_box(&shulker, context) {
        return Flow::Continue;
    }

    // Get cursor stack
    let carried = stacked.carried.get();
    let cursor_is_shulker = carried.as_ref().map(|s| is_shulker_box(s, context)).unwrap_or(false);

    // Case 1: cursor has an item (not a shulker box) -> insert into shulker
    if let Some(mut cursor_stack) = carried.cloned() {
        if cursor_is_shulker {
            return Flow::Continue; // cannot put shulker in shulker
        }

        // Read container
        let mut container = get_container(&shulker);
        // Find first empty slot
        let Some(empty_slot) = find_empty_slot(&container) else {
            return Flow::Continue; // full
        }

        // Encode cursor item with slot
        let mut item_compound = encode(&cursor_stack)?;
        item_compound.insert(JavaString::from("slot"), Tag::Int(empty_slot as i32));
        container.push(item_compound);

        // Write back to shulker
        if set_container(&mut shulker, container).is_err() {
            return Flow::Continue;
        }

        // Update slot: take 1 shulker, put modified one back
        let taken = clicked_slot.safe_take(1, 1);
        if taken.is_none() {
            return Flow::Continue;
        }
        let remainder = clicked_slot.safe_insert(Some(shulker), 1);
        if remainder.is_some() {
            return Flow::Continue; // shouldn't happen
        }

        // Clear cursor
        stacked.carried.set(None);
        return Flow::Cancel;
    }

    // Case 2: cursor empty -> take from last occupied slot
    if carried.is_none() {
        let container = get_container(&shulker);
        let Some(last_slot) = find_last_occupied_slot(&container) else {
            return Flow::Continue; // empty
        };

        // Find the entry for that slot
        let entry_idx = container.iter().position(|e| {
            e.iter().find(|(k, _)| k.to_string_lossy() == "slot")?.1
                .as_int().map(|i| i as usize) == Some(last_slot)
        })?;
        let entry = container.remove(entry_idx);

        // Decode the item
        let Some(item) = entry.iter().find(|(k, _)| k.to_string_lossy() == "item")?.1.as_compound() else {
            return Flow::Continue;
        };
        let Some(mut extracted) = decode(item) else {
            return Flow::Continue;
        };

        // Write back shulker with updated container
        if set_container(&mut shulker, container).is_err() {
            return Flow::Continue;
        }

        // Update slot
        let taken = clicked_slot.safe_take(1, 1);
        if taken.is_none() {
            return Flow::Continue;
        }
        let remainder = clicked_slot.safe_insert(Some(shulker), 1);
        if remainder.is_some() {
            return Flow::Continue;
        }

        // Put extracted item on cursor
        stacked.carried.set(Some(extracted));
        return Flow::Cancel;
    }

    Flow::Continue
}

// Helper extension methods for Tag (not in API, but useful)
trait TagExt {
    fn as_compound(&self) -> Option<&Compound>;
    fn as_int(&self) -> Option<i32>;
}

impl TagExt for Tag {
    fn as_compound(&self) -> Option<&Compound> {
        if let Tag::Compound(c) = self { Some(c) } else { None }
    }
    fn as_int(&self) -> Option<i32> {
        if let Tag::Int(i) = self { Some(*i) } else { None }
    }
}
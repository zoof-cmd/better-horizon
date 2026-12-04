// SPDX-License-Identifier: MPL-2.0
//! Port of **Easy Shulker Boxes 26.3.3** to the native Horizon `better_horizon` module.
//!
//! This file is licensed under MPL-2.0 (port of Easy Shulker Boxes by Fuzs).
//! Source: https://github.com/Fuzss/easy-shulker-boxes
//!
//! Ported behaviour, in any inventory or container screen, with the right mouse button on a
//! shulker box (a stack of one):
//! - holding a stack that is not a shulker box: the stack goes into the box's first empty
//!   slot;
//! - holding nothing: the box's last filled slot comes out onto the cursor.
//!
//! Not ported: the original's tooltip preview (ShulkerBoxTooltip already lists the contents),
//! merging into partly filled stacks, ender chests, the bundle and backpack support of its
//! Item Interactions library, its config.
//!
//! The hook runs inside the pickup click on both sides (the client's prediction and the
//! server), with no host: the answer depends on the click alone, so both agree.

use mod_api::*;

/// A shulker box holds 27 slots.
const SLOTS: i32 = 27;

/// One field of an NBT compound (its keys are Java strings).
fn field<'a>(compound: &'a Compound, key: &str) -> Option<&'a Tag> {
    compound.iter().find(|(k, _)| k.to_string_lossy() == key).map(|(_, v)| v)
}

// Host-less registry lookups: `item_stacked_on_other` gets no host.
fn item_id(stack: &ItemStack) -> Option<&'static str> {
    mod_api::__private::item_key_id(stack.item())
}

fn is_shulker_box(stack: &ItemStack) -> bool {
    item_id(stack).is_some_and(|id| id.ends_with("shulker_box"))
}

/// A stack as vanilla's item NBT: `{id, count, components?}`.
fn encode(stack: &ItemStack) -> Option<Compound> {
    let mut item = Compound::new();
    item.insert("id".into(), Tag::String(item_id(stack)?.into()));
    item.insert("count".into(), Tag::Int(i32::try_from(stack.count()).ok()?));
    let mut components = stack.components().map(|c| c.as_nbt().clone()).unwrap_or_default();
    if let Some(damage) = stack.damage_component() {
        components.insert("minecraft:damage".into(), Tag::Int(i32::try_from(damage).ok()?));
    }
    if !components.is_empty() {
        item.insert("components".into(), Tag::Compound(components));
    }
    Some(item)
}

fn decode(item: &Compound) -> Option<ItemStack> {
    let Tag::String(id) = field(item, "id")? else { return None };
    let count = match field(item, "count") {
        None => 1,
        Some(Tag::Int(n)) => u32::try_from(*n).ok()?,
        Some(Tag::Byte(n)) => u32::try_from(*n).ok()?,
        Some(Tag::Short(n)) => u32::try_from(*n).ok()?,
        Some(_) => return None,
    };
    let key = mod_api::__private::item_key(&id.to_string_lossy())?;
    let mut stack = ItemStack::new(key, count)?;
    if let Some(Tag::Compound(components)) = field(item, "components") {
        stack.apply_components(components).ok()?;
    }
    Some(stack)
}

/// The box's `minecraft:container`: `(slot, item)` entries.
fn contents(shulker: &ItemStack) -> Vec<(i32, Compound)> {
    let Some(components) = shulker.components() else { return Vec::new() };
    let Some(Tag::List(entries)) = field(components.as_nbt(), "minecraft:container") else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in entries {
        let Tag::Compound(entry) = entry else { continue };
        if let (Some(Tag::Int(slot)), Some(Tag::Compound(item))) =
            (field(entry, "slot"), field(entry, "item"))
        {
            out.push((*slot, item.clone()));
        }
    }
    out
}

/// The box with its `minecraft:container` replaced by `entries`.
fn with_contents(shulker: &ItemStack, entries: Vec<(i32, Compound)>) -> Option<ItemStack> {
    let list = entries
        .into_iter()
        .map(|(slot, item)| {
            let mut entry = Compound::new();
            entry.insert("slot".into(), Tag::Int(slot));
            entry.insert("item".into(), Tag::Compound(item));
            Tag::Compound(entry)
        })
        .collect();
    let mut patch = Compound::new();
    patch.insert("minecraft:container".into(), Tag::List(list));
    let mut changed = shulker.clone();
    changed.apply_components(&patch).ok()?;
    Some(changed)
}

/// Swaps the clicked slot's box for `$changed`; on any refusal the slot keeps its box.
/// A macro: the slot's trait is not exported, so no function can name its type.
macro_rules! replace {
    ($clicked:expr, $changed:expr) => {{
        match $clicked.safe_take(1, 1) {
            None => false,
            Some(original) => {
                if $clicked.safe_insert(Some($changed), 1).is_none() {
                    true
                } else {
                    // The changed box did not go in: put the original back as it was.
                    let _ = $clicked.safe_insert(Some(original), 1);
                    false
                }
            }
        }
    }};
}

pub fn item_stacked_on_other(context: &dyn LoopContext, event: &mut ItemStackedOnOtherEvent<'_, '_>) -> Flow {
    if context.setting(crate::MOD_ID, "easyshulkerboxes").as_deref() == Some("false") {
        return Flow::Continue;
    }
    let click = &mut *event.event;
    if click.primary || !click.clicked.allow_modification() || !click.clicked.may_pickup() {
        return Flow::Continue;
    }
    let Some(shulker) = click.clicked.item() else { return Flow::Continue };
    if shulker.count() != 1 || !is_shulker_box(&shulker) {
        return Flow::Continue;
    }
    let mut entries = contents(&shulker);

    match click.carried.get().cloned() {
        // Put the carried stack into the first empty slot.
        Some(carried) => {
            if is_shulker_box(&carried) {
                return Flow::Continue;
            }
            let Some(free) = (0..SLOTS).find(|s| entries.iter().all(|(used, _)| used != s)) else {
                return Flow::Continue;
            };
            let Some(item) = encode(&carried) else { return Flow::Continue };
            entries.push((free, item));
            let Some(changed) = with_contents(&shulker, entries) else { return Flow::Continue };
            if !replace!(click.clicked, changed) {
                return Flow::Continue;
            }
            click.carried.set(None);
            Flow::Cancel
        }
        // Take the last filled slot out onto the cursor.
        None => {
            let Some(last) = entries.iter().map(|(slot, _)| *slot).filter(|s| *s < SLOTS).max() else {
                return Flow::Continue;
            };
            let Some(at) = entries.iter().position(|(slot, _)| *slot == last) else {
                return Flow::Continue;
            };
            let (_, item) = entries.remove(at);
            let Some(taken) = decode(&item) else { return Flow::Continue };
            let Some(changed) = with_contents(&shulker, entries) else { return Flow::Continue };
            if !replace!(click.clicked, changed) {
                return Flow::Continue;
            }
            click.carried.set(Some(taken));
            Flow::Cancel
        }
    }
}

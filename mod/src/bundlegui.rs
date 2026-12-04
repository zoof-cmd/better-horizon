// SPDX-License-Identifier: MIT
//! Port of **BundleGui 1.0.0** to the native Horizon `better_horizon` module.
//!
//! This file is licensed under MIT (port of BundleGui by BoboTweaks; the jar ships the
//! licence as `LICENSE_bundlegui` and names no source repository).
//!
//! Ported behaviour: sneak and right-click with a bundle in the air to open a window that
//! shows what the bundle holds. Click a stack in the window to take it into the inventory;
//! click a stack in your inventory to put as much of it as fits into the bundle.
//!
//! Differences from the original:
//! - the window is a vanilla chest menu, not BundleGui's own textured screen;
//! - every click moves a whole stack (no half stacks, no dragging);
//! - a plain right-click with a bundle stays vanilla.
//!
//! The bundle in the player's hand is the only truth: the window is a picture of it,
//! redrawn after each move, so nothing can be duplicated through it.

use std::sync::Mutex;

use mod_api::*;

/// An open bundle window: player, window id, the hand holding the bundle, rows shown.
#[derive(Clone, Copy)]
struct Open {
    player: u128,
    window: i32,
    hand: Hand,
    rows: u8,
}

static OPEN: Mutex<Vec<Open>> = Mutex::new(Vec::new());

/// Rows for `len` stacks, with one free row to show there is room (1 to 6).
fn rows_for(len: usize) -> u8 {
    (len / 9 + 1).clamp(1, 6) as u8
}

fn forget(player: u128) {
    if let Ok(mut open) = OPEN.lock() {
        open.retain(|o| o.player != player);
    }
}

fn find(player: u128, window: i32) -> Option<Open> {
    OPEN.lock().ok()?.iter().copied().find(|o| o.player == player && o.window == window)
}

/// The bundle's stacks, front first, as the window's own slots.
fn menu_items(server: &dyn ServerHost, bundle: &ItemStack, rows: u8) -> Vec<Option<ItemStack>> {
    let mut items = server.item_bundle_slots(bundle).unwrap_or_default();
    items.resize(usize::from(rows) * 9, None);
    items
}

fn title(server: &dyn ServerHost, bundle: &ItemStack) -> Text {
    bundle.display_name(server).unwrap_or_else(|| {
        let id = bundle.item().id(server).replace(':', ".");
        Text::translate(format!("item.{id}"), Vec::new())
    })
}

/// Opens (or, with `InPlace`, reshapes) the window for the bundle in `hand`.
fn open(
    server: &mut dyn ServerHost,
    player: u128,
    hand: Hand,
    bundle: &ItemStack,
    replace: MenuReplace,
) -> bool {
    let len = server.item_bundle_slots(bundle).map_or(0, |s| s.len());
    let rows = rows_for(len);
    let items = menu_items(server, bundle, rows);
    let name = title(server, bundle);
    // The lock is never held across a host call: closing the old window runs `menu_closed`.
    forget(player);
    let Ok(Some(window)) = server.open_menu(player, rows, name, items, replace) else {
        return false;
    };
    if let Ok(mut open) = OPEN.lock() {
        open.push(Open { player, window, hand, rows });
    }
    true
}

/// Redraws the window after the bundle changed; reshapes it when its rows no longer fit.
fn refresh(server: &mut dyn ServerHost, at: Open, bundle: &ItemStack) {
    let len = server.item_bundle_slots(bundle).map_or(0, |s| s.len());
    if rows_for(len) != at.rows {
        open(server, at.player, at.hand, bundle, MenuReplace::InPlace);
    } else {
        let items = menu_items(server, bundle, at.rows);
        let _ = server.menu_set_items(at.player, at.window, items);
    }
}

/// Sneak + right-click with a bundle (tag `minecraft:bundles`) opens the window.
pub struct BundlePart;

impl ItemPart for BundlePart {
    fn use_item(&self, host: HostSide, event: &mut UseItemEvent<'_>) -> Option<InteractionResult> {
        let HostSide::Server(server) = host else { return None };
        if server.setting(crate::MOD_ID, "bundlegui").as_deref() == Some("false") {
            return None;
        }
        let player = server.players().player(event.player)?;
        if player.entity().is_shift_key_down(&*server) != Some(true) {
            return None; // a plain right-click empties the bundle as in vanilla
        }
        server.item_bundle_slots(event.stack)?;
        let bundle = event.stack.clone();
        open(&mut *server, event.player, event.hand, &bundle, MenuReplace::CloseFirst)
            .then_some(InteractionResult::Consume)
    }
}

pub fn register(r: &mut dyn Registrar, _cx: &RegistrationContext) {
    r.item_part_tag("minecraft:bundles", BundlePart);
}

/// Player inventory slot of a chest-menu slot past the window's own: the 27 main slots
/// (inventory 9..=35), then the hotbar (0..=8).
fn inventory_slot(slot: i32, rows: u8) -> Option<u32> {
    let index = u32::try_from(slot - i32::from(rows) * 9).ok()?;
    match index {
        0..=26 => Some(index + 9),
        27..=35 => Some(index - 27),
        _ => None,
    }
}

pub fn menu_clicked(server: &mut dyn ServerHost, event: &mut MenuClickedEvent) {
    let Some(at) = find(event.uuid, event.window) else { return };
    let Some(player) = server.players().player(at.player) else { return };
    let Some(living) = server.living(player.entity()) else { return };
    let bundle = match living.hand_item(&*server, at.hand) {
        Some(stack) if server.item_bundle_slots(&stack).is_some() => stack,
        // The bundle left the hand: the window shows nothing real any more.
        _ => {
            forget(at.player);
            server.close_menu(at.player);
            return;
        }
    };
    let own = i32::from(at.rows) * 9;
    let changed = if (0..own).contains(&event.slot) {
        take(server, player, &bundle, event.slot as usize)
    } else if let Some(slot) = inventory_slot(event.slot, at.rows) {
        put(server, player, at.hand, &bundle, slot)
    } else {
        None
    };
    let Some(bundle) = changed else { return };
    if !matches!(living.set_hand_item(&mut *server, at.hand, Some(bundle.clone())), Ok(true)) {
        return;
    }
    refresh(server, at, &bundle);
}

/// Takes the bundle's stack `index` into the player's inventory. Gives the new bundle, or
/// None when nothing moved (no room, or no such stack). Writes the inventory itself.
fn take(server: &mut dyn ServerHost, player: PlayerRef, bundle: &ItemStack, index: usize) -> Option<ItemStack> {
    let count = server.item_bundle_slots(bundle)?.len();
    if index >= count {
        return None;
    }
    // Extract takes only the front stack: lift the ones before `index`, then put them back.
    let mut rest = bundle.clone();
    let mut lifted = Vec::new();
    for _ in 0..index {
        let (Some(stack), next) = server.item_bundle_extract(&rest, 0, u32::MAX)? else { return None };
        lifted.push(stack);
        rest = next;
    }
    let (Some(wanted), mut rest) = server.item_bundle_extract(&rest, 0, u32::MAX)? else { return None };
    for stack in lifted.into_iter().rev() {
        let (went, next) = server.item_bundle_insert_slot(&rest, 0, &stack)?;
        if went != stack.count() {
            return None; // could not rebuild the bundle exactly: change nothing
        }
        rest = next;
    }
    give(server, player, wanted)?;
    Some(rest)
}

/// Puts all of `stack` into the main inventory (0..=35): first onto equal stacks, then into
/// empty slots. Writes only when everything fits; None (and nothing written) otherwise.
fn give(server: &mut dyn ServerHost, player: PlayerRef, stack: ItemStack) -> Option<()> {
    let slots = player.inventory_slots(&*server)?;
    let max = server.max_stack_size(stack.item())?.max(1);
    let mut left = stack.count();
    let mut writes: Vec<(u32, ItemStack)> = Vec::new();
    for (slot, existing) in &slots {
        if left == 0 {
            break;
        }
        if *slot > 35 || !existing.is_stackable_with(&stack) || existing.count() >= max {
            continue;
        }
        let add = left.min(max - existing.count());
        let mut grown = existing.clone();
        grown.set_count(existing.count() + add).ok()?;
        writes.push((*slot, grown));
        left -= add;
    }
    for slot in 0..=35u32 {
        if left == 0 {
            break;
        }
        if slots.iter().any(|(s, _)| *s == slot) {
            continue;
        }
        let add = left.min(max);
        let mut part = stack.clone();
        part.set_count(add).ok()?;
        writes.push((slot, part));
        left -= add;
    }
    if left > 0 {
        return None;
    }
    for (slot, value) in writes {
        player.set_inventory_slot(&mut *server, slot, Some(value)).ok()?;
    }
    Some(())
}

/// Puts as much of inventory slot `slot` as fits into the bundle. Gives the new bundle, or
/// None when nothing moved. Writes the inventory slot itself.
fn put(
    server: &mut dyn ServerHost,
    player: PlayerRef,
    hand: Hand,
    bundle: &ItemStack,
    slot: u32,
) -> Option<ItemStack> {
    // The bundle being shown cannot go into itself.
    if hand == Hand::Main && player.selected_slot(&*server) == Some(slot as usize) {
        return None;
    }
    let stack = player
        .inventory_slots(&*server)?
        .into_iter()
        .find(|(s, _)| *s == slot)
        .map(|(_, stack)| stack)?;
    if server.item_bundle_capacity(bundle, 0, &stack) == 0 {
        return None;
    }
    let (went, next) = server.item_bundle_insert_slot(bundle, 0, &stack)?;
    if went == 0 {
        return None;
    }
    let left = stack.count().saturating_sub(went);
    let remaining = if left == 0 {
        None
    } else {
        let mut rest = stack.clone();
        rest.set_count(left).ok()?;
        Some(rest)
    };
    player.set_inventory_slot(&mut *server, slot, remaining).ok()?;
    Some(next)
}

pub fn menu_closed(_server: &mut dyn ServerHost, event: &mut MenuClosedEvent) {
    if let Ok(mut open) = OPEN.lock() {
        open.retain(|o| !(o.player == event.uuid && o.window == event.window));
    }
}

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
//! The bundle in the player's hand is the only truth: the window is a picture of it, redrawn
//! after each move. Every move is one Horizon transaction over the game's own bundle handler
//! (`BundleItems`, vanilla's weight rules) and the inventory slots: all of it or nothing.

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

/// The bundle in the player's hand, through the game's bundle handler.
fn bundle(player: u128, hand: Hand) -> BundleItems {
    BundleItems::new(ItemPlace::PlayerHand { player, hand })
}

/// Whether the player holds a bundle in `hand` (the handler has no slots for anything else).
fn holds_bundle(server: &mut dyn ServerHost, player: u128, hand: Hand) -> bool {
    bundle(player, hand).size(server) > 0
}

/// The bundle's stacks, front first.
fn contents(server: &mut dyn ServerHost, player: u128, hand: Hand) -> Vec<ItemStack> {
    let handler = bundle(player, hand);
    let mut stacks = Vec::new();
    for index in 0..handler.size(server) {
        let amount = handler.amount(server, index);
        if let Some(stack) = handler.resource(server, index).and_then(|r| r.to_stack(amount)) {
            stacks.push(stack);
        }
    }
    stacks
}

fn title(server: &mut dyn ServerHost, player: u128, hand: Hand) -> Text {
    let held = ItemPlace::PlayerHand { player, hand }.stack(server);
    held.as_ref()
        .and_then(|stack| stack.display_name(&*server))
        .unwrap_or_else(|| {
            let id = held.map_or_else(|| "minecraft:bundle".to_owned(), |s| s.item().id(&*server));
            Text::translate(format!("item.{}", id.replace(':', ".")), Vec::new())
        })
}

fn menu_items(stacks: Vec<ItemStack>, rows: u8) -> Vec<Option<ItemStack>> {
    let mut items: Vec<Option<ItemStack>> = stacks.into_iter().map(Some).collect();
    items.resize(usize::from(rows) * 9, None);
    items
}

/// Opens (or, with `InPlace`, reshapes) the window for the bundle in `hand`.
fn open(server: &mut dyn ServerHost, player: u128, hand: Hand, replace: MenuReplace) -> bool {
    let stacks = contents(server, player, hand);
    let rows = rows_for(stacks.len());
    let name = title(server, player, hand);
    // The lock is never held across a host call: closing the old window runs `menu_closed`.
    forget(player);
    let Ok(Some(window)) = server.open_menu(player, rows, name, menu_items(stacks, rows), replace)
    else {
        return false;
    };
    if let Ok(mut open) = OPEN.lock() {
        open.push(Open { player, window, hand, rows });
    }
    true
}

/// Redraws the window after the bundle changed; reshapes it when its rows no longer fit.
fn refresh(server: &mut dyn ServerHost, at: Open) {
    let stacks = contents(server, at.player, at.hand);
    if rows_for(stacks.len()) != at.rows {
        open(server, at.player, at.hand, MenuReplace::InPlace);
    } else {
        let _ = server.menu_set_items(at.player, at.window, menu_items(stacks, at.rows));
    }
}

/// Sneak + right-click with a bundle (tag `minecraft:bundles`) opens the window.
pub struct BundlePart;

#[mod_api::horizon_part]
impl ItemPart for BundlePart {
    fn use_item(&self, host: HostSide, event: &mut UseItemEvent<'_>) -> Option<InteractionResult> {
        let HostSide::Server(server) = host else { return None };
        if server.setting(crate::MOD_ID, "bundlegui").as_deref() == Some("false") {
            return None;
        }
        let player = server.player(event.player)?;
        if player.entity().is_shift_key_down(&*server) != Some(true) {
            return None; // a plain right-click empties the bundle as in vanilla
        }
        if !holds_bundle(&mut *server, event.player, event.hand) {
            return None;
        }
        open(&mut *server, event.player, event.hand, MenuReplace::CloseFirst)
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
    if !holds_bundle(server, at.player, at.hand) {
        // The bundle left the hand: the window shows nothing real any more.
        forget(at.player);
        server.close_menu(at.player);
        return;
    }
    let own = i32::from(at.rows) * 9;
    let moved = if (0..own).contains(&event.slot) {
        take(server, at, event.slot as usize)
    } else if let Some(slot) = inventory_slot(event.slot, at.rows) {
        put(server, at, slot)
    } else {
        false
    };
    if moved {
        refresh(server, at);
    }
}

/// Takes the bundle's stack `index` into the inventory, in one transaction. The handler gives
/// out only the front stack, so the ones before `index` are lifted and put back in order.
fn take(server: &mut dyn ServerHost, at: Open, index: usize) -> bool {
    let stacks = contents(server, at.player, at.hand);
    let Some(wanted) = stacks.get(index).cloned() else { return false };
    let Some(plan) = plan_give(server, at.player, &wanted) else { return false };
    let handler = bundle(at.player, at.hand);
    server
        .transaction(|host, tx| {
            for stack in stacks.iter().take(index + 1) {
                let res = ItemResource::of(stack);
                if handler.extract(host, tx, 0, &res, stack.count()) != stack.count() {
                    return Err(());
                }
            }
            for stack in stacks.iter().take(index).rev() {
                let res = ItemResource::of(stack);
                if handler.insert(host, tx, 0, &res, stack.count()) != stack.count() {
                    return Err(());
                }
            }
            let res = ItemResource::of(&wanted);
            for &(slot, amount) in &plan {
                let place = ItemPlace::PlayerSlot { player: at.player, slot: slot as i32 };
                if place.insert(host, tx, &res, amount) != amount {
                    return Err(());
                }
            }
            Ok(())
        })
        .is_ok()
}

/// Where all of `stack` fits in the main inventory (0..=35): first onto equal stacks, then
/// into empty slots, as (slot, amount). None when it does not all fit.
fn plan_give(server: &mut dyn ServerHost, player: u128, stack: &ItemStack) -> Option<Vec<(u32, u32)>> {
    let slots = server.player(player)?.inventory_slots(&*server)?;
    let max = server.max_stack_size(stack.item())?.max(1);
    let mut left = stack.count();
    let mut plan = Vec::new();
    for (slot, existing) in &slots {
        if left > 0 && *slot <= 35 && existing.is_stackable_with(stack) && existing.count() < max {
            let add = left.min(max - existing.count());
            plan.push((*slot, add));
            left -= add;
        }
    }
    for slot in 0..=35u32 {
        if left > 0 && !slots.iter().any(|(s, _)| *s == slot) {
            let add = left.min(max);
            plan.push((slot, add));
            left -= add;
        }
    }
    (left == 0).then_some(plan)
}

/// Puts as much of inventory slot `slot` as the bundle takes into it, in one transaction.
fn put(server: &mut dyn ServerHost, at: Open, slot: u32) -> bool {
    let Some(player) = server.player(at.player) else { return false };
    // The bundle being shown cannot go into itself.
    if at.hand == Hand::Main && player.selected_slot(&*server) == Some(slot as usize) {
        return false;
    }
    let place = ItemPlace::PlayerSlot { player: at.player, slot: slot as i32 };
    let Some(res) = place.resource(server) else { return false };
    let amount = place.amount(server);
    let handler = bundle(at.player, at.hand);
    server
        .transaction(|host, tx| {
            let went = handler.insert(host, tx, 0, &res, amount);
            if went == 0 || place.extract(host, tx, &res, went) != went {
                return Err(());
            }
            Ok(())
        })
        .is_ok()
}

pub fn menu_closed(_server: &mut dyn ServerHost, event: &mut MenuClosedEvent) {
    if let Ok(mut open) = OPEN.lock() {
        open.retain(|o| !(o.player == event.uuid && o.window == event.window));
    }
}

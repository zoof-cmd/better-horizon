// SPDX-License-Identifier: MIT
//! Port of **BundleGui 1.0.0** to the native Horizon `better_horizon` module.
//!
//! This file is licensed under MIT (port of BundleGui by BoboTweaks; the jar ships the
//! licence as `LICENSE_bundlegui` and names no source repository). The textures under
//! `assets/better_horizon/textures/gui/sprites/bundlegui/` are BundleGui's own, same licence.
//!
//! Ported behaviour: sneak and right-click with a bundle in the air to open BundleGui's
//! window: the bundle's stacks in a scrolling 7-column panel over your inventory, in the
//! bundle's colour.
//! - Click a stack in the panel to take it onto the cursor; Shift-click sends it to the
//!   inventory.
//! - Click the panel while carrying a stack to put as much of it as fits into the bundle.
//! - The inventory part works as the normal inventory (clicks, Shift-click, dropping).
//!
//! How: the client opens the player's own inventory screen, draws BundleGui's window in its
//! place and maps clicks on it to ordinary inventory clicks. Moves in and out of the bundle
//! go to the server as one small payload each; the server makes them in one transaction over
//! the game's bundle handler (vanilla's weight rules) and the cursor: all of it or nothing.
//!
//! Not ported: the original's removal modes beyond cursor/inventory, its drag gestures.

use std::sync::{Mutex, OnceLock};

use mod_api::*;

// ---------------------------------------------------------------- layout (BundleScreen)

const GUI_W: f32 = 176.0;
const GUI_H: f32 = 210.0;
/// The item panel (`itemHolder`), its scroll track and knob.
const HOLDER: [f32; 4] = [12.0, 7.0, 152.0, 106.0];
const TRACK: [f32; 4] = [157.0, 7.0, 7.0, 106.0];
const KNOB_X: f32 = 158.0;
const KNOB_SIZE: f32 = 6.0;
const KNOB_TRAVEL: f32 = 100.0;
/// The panel's slot grid: origin, step (20-pixel slots overlapping by one), columns, rows.
const GRID: [f32; 2] = [21.0, 11.0];
const STEP: f32 = 19.0;
const SLOT: f32 = 20.0;
const COLUMNS: usize = 7;
const VISIBLE_ROWS: usize = 5;
/// The player's inventory (`BundleMenu.addPlayerInventory`): main rows, then the hotbar.
const INV_X: f32 = 8.0;
const INV_Y: f32 = 129.0;
const HOTBAR_Y: f32 = 187.0;

// ---------------------------------------------------------------- the payload

/// What the client asks of the bundle at inventory-menu slot `slot`.
#[derive(PayloadCodec)]
struct BundleAction {
    /// The bundle's slot in the player's inventory menu (9..=44, 45 the off hand).
    slot: VarInt,
    /// `TAKE_TO_CURSOR`, `TAKE_TO_INVENTORY` or `INSERT_CARRIED`.
    op: VarInt,
    /// For a take: which stack, front first.
    index: VarInt,
}

const TAKE_TO_CURSOR: i32 = 0;
const TAKE_TO_INVENTORY: i32 = 1;
const INSERT_CARRIED: i32 = 2;

static TO_SERVER: OnceLock<ToServer<BundleAction>> = OnceLock::new();

pub fn register(r: &mut dyn Registrar, _cx: &RegistrationContext) {
    r.item_part_tag("minecraft:bundles", BundlePart);
    let token = r.payload_handlers().registrar("1").play_to_server_typed::<BundleAction>(
        PayloadId("better_horizon:bundle_action".into()),
        |action, cx| {
            let player = cx.player().map_err(|e| format!("{e:?}"))?;
            let server = cx.server_host().map_err(|e| format!("{e:?}"))?;
            // A refused move is not an error of the connection: nothing happens.
            server_action(server, player, &action);
            Ok(())
        },
    );
    let _ = TO_SERVER.set(token);
}

// ---------------------------------------------------------------- server

/// The player-slot number (`ItemPlace::PlayerSlot`) of inventory-menu slot `slot`.
fn player_slot(slot: i32) -> Option<i32> {
    match slot {
        9..=35 => Some(slot),
        36..=44 => Some(slot - 36),
        45 => Some(-106),
        _ => None,
    }
}

fn server_action(server: &mut dyn ServerHost, player: PlayerRef, action: &BundleAction) {
    if server.setting(crate::MOD_ID, "bundlegui").as_deref() == Some("false") {
        return;
    }
    let uuid = player.uuid();
    let Some(slot) = player_slot(action.slot.0) else { return };
    // Only the player's own inventory menu: its cursor is the one the client sees.
    let Some(menu) = player.container_menu(&*server) else { return };
    if menu.slot_count(&*server) != Some(46) {
        return;
    }
    let bundle = BundleItems::new(ItemPlace::PlayerSlot { player: uuid, slot });
    if bundle.size(server) == 0 {
        return; // not a bundle
    }
    let cursor = ItemPlace::PlayerCursor { menu };
    let index = usize::try_from(action.index.0).unwrap_or(usize::MAX);
    match action.op.0 {
        TAKE_TO_CURSOR => {
            if cursor.amount(server) == 0 {
                take(server, &bundle, index, |host, tx, stack| {
                    let res = ItemResource::of(stack);
                    cursor.insert(host, tx, &res, stack.count()) == stack.count()
                });
            }
        }
        TAKE_TO_INVENTORY => {
            take(server, &bundle, index, |host, tx, stack| give(host, tx, uuid, stack));
        }
        INSERT_CARRIED => {
            let Some(res) = cursor.resource(server) else { return };
            let amount = cursor.amount(server);
            let _ = server.transaction(|host, tx| {
                let went = bundle.insert(host, tx, 0, &res, amount);
                if went == 0 || cursor.extract(host, tx, &res, went) != went {
                    return Err(());
                }
                Ok(())
            });
        }
        _ => {}
    }
}

/// The bundle's stacks, front first.
fn server_contents(server: &mut dyn ServerHost, bundle: &BundleItems) -> Vec<ItemStack> {
    let mut stacks = Vec::new();
    for index in 0..bundle.size(server) {
        let amount = bundle.amount(server, index);
        if let Some(stack) = bundle.resource(server, index).and_then(|r| r.to_stack(amount)) {
            stacks.push(stack);
        }
    }
    stacks
}

/// Takes stack `index` out of the bundle and hands it to `place`, in one transaction. The
/// handler gives out only the front stack, so the ones before `index` are lifted and put back
/// in their order.
fn take(
    server: &mut dyn ServerHost,
    bundle: &BundleItems,
    index: usize,
    place: impl FnOnce(&mut dyn ServerHost, &Transaction, &ItemStack) -> bool,
) {
    let stacks = server_contents(server, bundle);
    let Some(wanted) = stacks.get(index).cloned() else { return };
    let _ = server.transaction(|host, tx| {
        for stack in stacks.iter().take(index + 1) {
            let res = ItemResource::of(stack);
            if bundle.extract(host, tx, 0, &res, stack.count()) != stack.count() {
                return Err(());
            }
        }
        for stack in stacks.iter().take(index).rev() {
            let res = ItemResource::of(stack);
            if bundle.insert(host, tx, 0, &res, stack.count()) != stack.count() {
                return Err(());
            }
        }
        if place(host, tx, &wanted) { Ok(()) } else { Err(()) }
    });
}

/// Puts all of `stack` into the main inventory (0..=35): onto equal stacks first, then into
/// empty slots. False (the transaction then rolls back) when it does not all fit.
fn give(host: &mut dyn ServerHost, tx: &Transaction, player: u128, stack: &ItemStack) -> bool {
    let Some(max) = host.max_stack_size(stack.item()) else { return false };
    let max = max.max(1);
    let res = ItemResource::of(stack);
    let mut left = stack.count();
    // Two passes: stacks that match first, empty slots second.
    for pass in 0..2 {
        for slot in 0..=35 {
            if left == 0 {
                return true;
            }
            let place = ItemPlace::PlayerSlot { player, slot };
            let here = place.amount(host);
            let fits = match place.resource(host) {
                Some(r) if pass == 0 => r.matches(stack) && here < max,
                None => pass == 1,
                _ => false,
            };
            if fits {
                let add = left.min(max - here);
                if place.insert(host, tx, &res, add) != add {
                    return false;
                }
                left -= add;
            }
        }
    }
    left == 0
}

// ---------------------------------------------------------------- the right-click

/// Sneak + right-click with a bundle (tag `minecraft:bundles`) opens the window. Both sides
/// answer `Consume`, so the vanilla use (emptying the bundle) never runs then.
pub struct BundlePart;

#[mod_api::horizon_part]
impl ItemPart for BundlePart {
    fn use_item(&self, host: HostSide, event: &mut UseItemEvent<'_>) -> Option<InteractionResult> {
        match host {
            HostSide::Server(server) => {
                if server.setting(crate::MOD_ID, "bundlegui").as_deref() == Some("false") {
                    return None;
                }
                let player = server.player(event.player)?;
                (player.entity().is_shift_key_down(&*server) == Some(true))
                    .then_some(InteractionResult::Consume)
            }
            HostSide::Client(client) => {
                if client.setting(crate::MOD_ID, "bundlegui").as_deref() == Some("false") {
                    return None;
                }
                let player = client.local_player()?;
                if player.entity().is_shift_key_down(&*client) != Some(true) {
                    return None;
                }
                let slot = match event.hand {
                    Hand::Main => 36 + player.selected_slot(&*client)?,
                    Hand::Off => 45,
                };
                if let Ok(mut state) = CLIENT.lock() {
                    *state = Some(Window { slot, scroll: 0.0, opened: false });
                }
                Some(InteractionResult::Consume)
            }
        }
    }
}

// ---------------------------------------------------------------- client

/// The open window: the bundle's inventory-menu slot and the panel's scroll (0..=1).
#[derive(Clone, Copy)]
struct Window {
    slot: usize,
    scroll: f32,
    /// Whether the inventory screen was opened for it.
    opened: bool,
}

static CLIENT: Mutex<Option<Window>> = Mutex::new(None);
/// The window's top-left corner as last drawn, for hit tests in input hooks.
static ORIGIN: Mutex<[f32; 2]> = Mutex::new([0.0, 0.0]);

fn window() -> Option<Window> {
    CLIENT.lock().ok().and_then(|w| *w)
}

fn close_window() {
    if let Ok(mut state) = CLIENT.lock() {
        *state = None;
    }
}

/// Opens the inventory for a window asked for by the right-click; forgets the window once
/// its screen is gone.
pub fn client_tick_post(client: &mut dyn ClientHost) {
    let Some(win) = window() else { return };
    if !win.opened {
        if client.open_inventory() {
            if let Ok(mut state) = CLIENT.lock() {
                if let Some(w) = state.as_mut() {
                    w.opened = true;
                }
            }
        } else {
            close_window();
        }
    } else if client.current_screen().is_none_or(|s| s.id != "inventory") {
        close_window();
    }
}

/// The window's inventory menu, while it is the screen up.
fn live(client: &dyn ClientHost) -> Option<(Window, MenuRef)> {
    let win = window().filter(|w| w.opened)?;
    let menu = client.screen_menu()?;
    (menu.slot_count(client) == Some(46)).then_some((win, menu))
}

/// The bundle's stacks, front first, from its `minecraft:bundle_contents`.
fn contents(client: &dyn ClientHost, menu: MenuRef, slot: usize) -> Option<Vec<ItemStack>> {
    let bundle = menu.slot(client, slot)??;
    let list = bundle
        .components()?
        .as_nbt()
        .iter()
        .find(|(key, _)| key.to_string_lossy() == "minecraft:bundle_contents")
        .map(|(_, tag)| tag)?;
    let Tag::List(entries) = list else { return None };
    let mut stacks = Vec::new();
    for entry in entries {
        if let Tag::Compound(c) = entry {
            if let Some(stack) = ItemStack::from_nbt(client, c) {
                stacks.push(stack);
            }
        }
    }
    Some(stacks)
}

/// BundleGui's texture folder for the bundle's item.
fn colour(client: &dyn ClientHost, menu: MenuRef, slot: usize) -> String {
    let id = menu
        .slot(client, slot)
        .flatten()
        .map(|s| s.item().id(client))
        .unwrap_or_default();
    match id.strip_prefix("minecraft:").and_then(|p| p.strip_suffix("_bundle")) {
        Some(c) => format!("{}-bundle", c.replace('_', "-")),
        None => "leather-bundle".to_owned(),
    }
}

fn rows(count: usize) -> usize {
    count.div_ceil(COLUMNS)
}

/// The first panel row shown at scroll `scroll`.
fn first_row(count: usize, scroll: f32) -> usize {
    let hidden = rows(count).saturating_sub(VISIBLE_ROWS);
    (scroll * hidden as f32).round() as usize
}

fn inside(at: [f32; 2], rect: [f32; 4]) -> bool {
    at[0] >= rect[0] && at[0] < rect[0] + rect[2] && at[1] >= rect[1] && at[1] < rect[1] + rect[3]
}

/// The panel stack under `at` (window coordinates), by index.
fn panel_hit(at: [f32; 2], count: usize, scroll: f32) -> Option<usize> {
    let col = ((at[0] - GRID[0]) / STEP).floor();
    let row = ((at[1] - GRID[1]) / STEP).floor();
    if col < 0.0 || row < 0.0 || col as usize >= COLUMNS || row as usize >= VISIBLE_ROWS {
        return None;
    }
    let index = (first_row(count, scroll) + row as usize) * COLUMNS + col as usize;
    (index < count).then_some(index)
}

/// Inventory-menu slot of the player-inventory cell under `at` (window coordinates).
fn inventory_hit(at: [f32; 2]) -> Option<usize> {
    let col = ((at[0] - INV_X + 1.0) / 18.0).floor();
    if !(0.0..9.0).contains(&col) {
        return None;
    }
    let col = col as usize;
    if (HOTBAR_Y - 1.0..HOTBAR_Y + 17.0).contains(&at[1]) {
        return Some(36 + col);
    }
    let row = ((at[1] - INV_Y + 1.0) / 18.0).floor();
    (0.0..3.0).contains(&row).then(|| 9 + row as usize * 9 + col)
}

/// Where inventory-menu slot `slot` (9..=44) draws its item, in window coordinates.
fn inventory_at(slot: usize) -> [f32; 2] {
    if slot >= 36 {
        [INV_X + (slot - 36) as f32 * 18.0, HOTBAR_Y]
    } else {
        let i = slot - 9;
        [INV_X + (i % 9) as f32 * 18.0, INV_Y + (i / 9) as f32 * 18.0]
    }
}

fn draw_stack(draw: &mut dyn DrawContext, stack: &ItemStack, at: [f32; 2]) {
    let count = stack.count();
    let text = (count > 1).then(|| count.to_string());
    draw.gui_draw_item_with(stack, at, text.as_deref());
}

/// Hides the stock inventory screen while the window is up.
pub fn screen_render_pre(client: &dyn ClientHost) -> Flow {
    if live(client).is_some() { Flow::Cancel } else { Flow::Continue }
}

/// Draws BundleGui's window in the inventory's place.
pub fn screen_render_post(client: &dyn ClientHost, event: &mut ScreenRenderPostEvent<'_>) {
    let Some((win, menu)) = live(client) else { return };
    let draw = &mut *event.draw;
    let [w, h] = draw.size();
    let [x, y] = [((w - GUI_W) / 2.0).floor(), ((h - GUI_H) / 2.0).floor()];
    if let Ok(mut origin) = ORIGIN.lock() {
        *origin = [x, y];
    }
    let mouse = event.screen.mouse;
    let local = [mouse[0] - x, mouse[1] - y];
    let tex = format!("better_horizon:gui/sprites/bundlegui/{}/", colour(client, menu, win.slot));
    let sprite = |draw: &mut dyn DrawContext, name: &str, size: [f32; 2], at: [f32; 4]| {
        draw.sprite(&format!("{tex}{name}"), [0.0, 0.0, size[0], size[1]], at, None)
    };

    draw.draw_menu_background([0.0, 0.0, w, h], true);
    sprite(draw, "bundle-gui", [GUI_W, GUI_H], [x, y, GUI_W, GUI_H]);
    sprite(draw, "bundle-item-holder", [153.0, 106.0], [x + HOLDER[0], y + HOLDER[1], HOLDER[2], HOLDER[3]]);
    sprite(draw, "bundle-scroll-background", [7.0, 106.0], [x + TRACK[0], y + TRACK[1], TRACK[2], TRACK[3]]);
    let knob_y = TRACK[1] + (win.scroll * KNOB_TRAVEL).round();
    sprite(draw, "bundle-scroll-knob", [6.0, 6.0], [x + KNOB_X, y + knob_y, KNOB_SIZE, KNOB_SIZE]);

    let mut hovered: Option<ItemStack> = None;
    let stacks = contents(client, menu, win.slot).unwrap_or_default();
    let first = first_row(stacks.len(), win.scroll) * COLUMNS;
    for (shown, stack) in stacks.iter().enumerate().skip(first).take(COLUMNS * VISIBLE_ROWS) {
        let cell = shown - first;
        let sx = x + GRID[0] + (cell % COLUMNS) as f32 * STEP;
        let sy = y + GRID[1] + (cell / COLUMNS) as f32 * STEP;
        sprite(draw, "bundle-item-slot", [18.0, 18.0], [sx, sy, SLOT, SLOT]);
        draw_stack(draw, stack, [sx + 2.0, sy + 2.0]);
    }
    if let Some(i) = panel_hit(local, stacks.len(), win.scroll) {
        let cell = i - first;
        let sx = x + GRID[0] + (cell % COLUMNS) as f32 * STEP + 2.0;
        let sy = y + GRID[1] + (cell / COLUMNS) as f32 * STEP + 2.0;
        draw.fill([sx, sy, 16.0, 16.0], 0x80FF_FFFF);
        hovered = stacks.get(i).cloned();
    }

    for slot in 9..=44 {
        let [ix, iy] = inventory_at(slot);
        if let Some(Some(stack)) = menu.slot(client, slot) {
            draw_stack(draw, &stack, [x + ix, y + iy]);
        }
    }
    if let Some(slot) = inventory_hit(local) {
        let [ix, iy] = inventory_at(slot);
        draw.fill([x + ix, y + iy, 16.0, 16.0], 0x80FF_FFFF);
        if hovered.is_none() {
            hovered = menu.slot(client, slot).flatten();
        }
    }

    match menu.carried(client).flatten() {
        Some(carried) => draw_stack(draw, &carried, [mouse[0] - 8.0, mouse[1] - 8.0]),
        None => {
            if let Some(stack) = hovered {
                let name = Text::literal(client.hover_name(&stack));
                let _ = draw.gui_tooltip(&[name], mouse);
            }
        }
    }
}

/// Clicks and scrolls on the window: the panel asks the server, the inventory part becomes
/// the ordinary inventory click on the slot drawn there. Nothing reaches the hidden screen.
pub fn container_mouse_input_pre(client: &mut dyn ClientHost, event: &mut ContainerMouseInputPreEvent) -> Flow {
    let Some((win, menu)) = live(&*client) else { return Flow::Continue };
    let origin = ORIGIN.lock().map(|o| *o).unwrap_or_default();
    let cursor = client.cursor();
    let at = [cursor[0] - origin[0], cursor[1] - origin[1]];
    let count = contents(&*client, menu, win.slot).map_or(0, |s| s.len());
    match event.input {
        ContainerMouseInput::Scroll([_, dy]) => {
            let hidden = rows(count).saturating_sub(VISIBLE_ROWS);
            if hidden > 0 && inside(at, HOLDER) {
                let scroll = (win.scroll - dy as f32 / hidden as f32).clamp(0.0, 1.0);
                if let Ok(mut state) = CLIENT.lock() {
                    if let Some(w) = state.as_mut() {
                        w.scroll = scroll;
                    }
                }
            }
        }
        ContainerMouseInput::Button { button, pressed: true, .. } if button == 0 || button == 1 => {
            let shift = event.modifiers & 1 != 0;
            let mouse = if button == 0 { MouseButton::Left } else { MouseButton::Right };
            let carrying = menu.carried(&*client).flatten().is_some();
            if inside(at, HOLDER) {
                let op = if carrying {
                    Some((INSERT_CARRIED, 0))
                } else {
                    panel_hit(at, count, win.scroll)
                        .map(|i| (if shift { TAKE_TO_INVENTORY } else { TAKE_TO_CURSOR }, i))
                };
                if let (Some((op, index)), Some(token)) = (op, TO_SERVER.get()) {
                    let action = BundleAction {
                        slot: VarInt(win.slot as i32),
                        op: VarInt(op),
                        index: VarInt(index as i32),
                    };
                    let _ = token.send(client, &action);
                }
            } else if let Some(slot) = inventory_hit(at) {
                let click = if shift {
                    MenuClick::QuickMove { slot }
                } else {
                    MenuClick::Pickup { slot: Some(slot), button: mouse }
                };
                menu.click(client, &[click]);
            } else if !inside(at, [0.0, 0.0, GUI_W, GUI_H]) && carrying {
                menu.click(client, &[MenuClick::Pickup { slot: None, button: mouse }]);
            }
        }
        _ => {}
    }
    Flow::Cancel
}

pub fn screen_closing() {
    close_window();
}

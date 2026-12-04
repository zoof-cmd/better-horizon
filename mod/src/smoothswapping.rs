// SPDX-License-Identifier: LGPL-3.0-only
//! Port of **Smooth Swapping 0.9.11** by **Schauweg and Riflusso** to the native
//! Horizon `better_horizon` module.
//! Source: <https://github.com/Schauweg/Smooth-Swapping>. The original is licensed
//! under GNU LGPL 3.0; this port uses `LGPL-3.0-only`.
//!
//! Ported: smooth movement of stacks between slots of the open container, including
//! shift-clicks, swaps and transfers from the carried stack; cubic ease-out motion;
//! hiding the destination stack until its animation finishes.
//! Not ported: the original configuration UI and animations outside container screens.

use std::sync::Mutex;
use std::time::{Duration, Instant};

use mod_api::*;

const ANIMATION_TIME: Duration = Duration::from_millis(200);
const MAX_CHANGED_SLOTS: usize = 40;
const SLOT_ITEM_SIZE: f32 = 16.0;
const SLOT_BACKGROUND: u32 = 0xFF8B_8B8B;

struct Animation {
    to: usize,
    from: [f32; 2],
    stack: ItemStack,
    count_text: String,
    start: Instant,
}

struct State {
    // TODO(api): MenuRef is not known to implement PartialEq here, so the documented
    // slot-count fallback is used; a different menu with the same size is not detected.
    menu_slots: Option<usize>,
    slots: Vec<Option<ItemStack>>,
    carried: Option<ItemStack>,
    animations: Vec<Animation>,
}

impl State {
    const fn new() -> Self {
        Self {
            menu_slots: None,
            slots: Vec::new(),
            carried: None,
            animations: Vec::new(),
        }
    }
}

static STATE: Mutex<State> = Mutex::new(State::new());

struct Snapshot {
    slots: Vec<Option<ItemStack>>,
    carried: Option<ItemStack>,
}

fn reset_state() {
    if let Ok(mut state) = STATE.lock() {
        *state = State::new();
    }
}

fn snapshot(host: &dyn ClientHost, menu: MenuRef, count: usize) -> Option<Snapshot> {
    let mut slots = Vec::with_capacity(count);
    for index in 0..count {
        slots.push(menu.slot(host, index)?);
    }
    Some(Snapshot {
        slots,
        carried: menu.carried(host)?,
    })
}

fn same_stack(old: &Option<ItemStack>, new: &Option<ItemStack>) -> bool {
    match (old, new) {
        (None, None) => true,
        (Some(old), Some(new)) => {
            old.count() == new.count() && old.is_stackable_with(new)
        }
        _ => false,
    }
}

fn item_origin(slot: [f32; 4]) -> [f32; 2] {
    [
        slot[0] + (slot[2] - SLOT_ITEM_SIZE) / 2.0,
        slot[1] + (slot[3] - SLOT_ITEM_SIZE) / 2.0,
    ]
}

/// Animates items which arrived in a container slot since the previous rendered frame.
pub fn screen_render_post(host: &dyn ClientHost, event: &mut ScreenRenderPostEvent<'_>) {
    let Some(menu) = host.screen_menu() else {
        reset_state();
        return;
    };
    let Some(count) = menu.slot_count(host) else {
        reset_state();
        return;
    };
    let Some(current) = snapshot(host, menu, count) else {
        reset_state();
        return;
    };
    let Some(boxes) = menu.slot_boxes(host) else {
        reset_state();
        return;
    };

    if let Ok(mut state) = STATE.lock() {
        if state.menu_slots != Some(count) || state.slots.len() != count {
            state.menu_slots = Some(count);
            state.slots = current.slots;
            state.carried = current.carried;
            state.animations.clear();
            return;
        }

        let now = Instant::now();
        state
            .animations
            .retain(|animation| now.duration_since(animation.start) < ANIMATION_TIME);

        let changed = state
            .slots
            .iter()
            .zip(current.slots.iter())
            .filter(|(old, new)| !same_stack(old, new))
            .count();

        if changed > MAX_CHANGED_SLOTS {
            state.slots = current.slots;
            state.carried = current.carried;
            state.animations.clear();
            return;
        }

        let mut started = Vec::new();
        for to in 0..count {
            let Some(new_stack) = current.slots.get(to).and_then(Option::as_ref) else {
                continue;
            };
            let old_stack = state.slots.get(to).and_then(Option::as_ref);
            let moved = match old_stack {
                Some(old) if old.is_stackable_with(new_stack) => {
                    new_stack.count().saturating_sub(old.count())
                }
                _ => new_stack.count(),
            };
            if moved == 0 {
                continue;
            }

            let mut from = None;
            for (index, old_source) in state.slots.iter().enumerate() {
                if index == to {
                    continue;
                }
                let Some(old_source) = old_source else {
                    continue;
                };
                if !old_source.is_stackable_with(new_stack) {
                    continue;
                }
                let remaining = match current.slots.get(index) {
                    Some(Some(new_source)) if new_source.is_stackable_with(old_source) => {
                        new_source.count()
                    }
                    _ => 0,
                };
                if old_source.count().saturating_sub(remaining) == moved {
                    if let Some(Some(slot)) = boxes.get(index) {
                        from = Some(item_origin(*slot));
                        break;
                    }
                }
            }

            if from.is_none() {
                if let Some(old_carried) = state.carried.as_ref() {
                    if old_carried.is_stackable_with(new_stack) {
                        let remaining = match current.carried.as_ref() {
                            Some(new_carried) if new_carried.is_stackable_with(old_carried) => {
                                new_carried.count()
                            }
                            _ => 0,
                        };
                        if old_carried.count().saturating_sub(remaining) == moved {
                            from = Some([
                                event.screen.mouse[0] - SLOT_ITEM_SIZE / 2.0,
                                event.screen.mouse[1] - SLOT_ITEM_SIZE / 2.0,
                            ]);
                        }
                    }
                }
            }

            if let Some(from) = from {
                started.push(Animation {
                    to,
                    from,
                    stack: new_stack.clone(),
                    count_text: if moved > 1 {
                        moved.to_string()
                    } else {
                        String::new()
                    },
                    start: now,
                });
            }
        }

        state.animations.retain(|running| {
            started
                .iter()
                .all(|animation| animation.to != running.to)
        });
        state.animations.extend(started);
        state.slots = current.slots;
        state.carried = current.carried;

        for animation in &state.animations {
            let Some(Some(slot)) = boxes.get(animation.to) else {
                continue;
            };
            let target = item_origin(*slot);
            let draw = &mut *event.draw;
            draw.fill(
                [target[0], target[1], SLOT_ITEM_SIZE, SLOT_ITEM_SIZE],
                SLOT_BACKGROUND,
            );

            let elapsed = now.duration_since(animation.start).as_secs_f32();
            let t = (elapsed / ANIMATION_TIME.as_secs_f32()).clamp(0.0, 1.0);
            let eased = 1.0 - (1.0 - t).powi(3);
            let at = [
                animation.from[0] + (target[0] - animation.from[0]) * eased,
                animation.from[1] + (target[1] - animation.from[1]) * eased,
            ];
            draw.gui_draw_item_with(&animation.stack, at, Some(&animation.count_text));
        }
    }
}

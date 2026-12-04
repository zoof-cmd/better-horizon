// SPDX-License-Identifier: MIT
//!
//! Port of Shulker Box Tooltip (MIT) by MisterPeModder
//! Original: https://github.com/MisterPeModder/ShulkerBoxTooltip
//! Version: 5.4.2+26.3
//!
//! Ported:
//! - Show container contents in tooltip for shulker boxes, chests, barrels
//!   Text format: "<Name> ×N", up to 6 entries + "...and K more"
//!
//! Not ported:
//! - Icon grid rendering in tooltip (requires render_tooltip hooks)
//! - Shift preview for detailed view
//! - Map rendering
//! - Ender chest contents

use mod_api::*;

struct ContainerComponent;

impl Component for ContainerComponent {
    type Value = Vec<(String, i32)>;

    fn id(&self) -> &str {
        "minecraft:container"
    }

    /// Vanilla's `minecraft:container`: a list of `{slot, item: {id, count, components}}`.
    /// Equal ids are summed, in slot order of their first appearance (stable between frames).
    fn decode(&self, value: &Tag) -> Option<Self::Value> {
        let Tag::List(entries) = value else { return None };
        let mut counts: Vec<(String, i32)> = Vec::new();
        for entry in entries {
            let Some(item) = entry.get("item") else { continue };
            let Some(Tag::String(id)) = item.get("id") else { continue };
            let id = id.to_string_lossy();
            let count = match item.get("count") {
                Some(Tag::Int(n)) => *n,
                Some(Tag::Byte(n)) => i32::from(*n),
                Some(Tag::Short(n)) => i32::from(*n),
                _ => 1,
            };
            match counts.iter_mut().find(|(seen, _)| *seen == id) {
                Some((_, total)) => *total += count,
                None => counts.push((id, count)),
            }
        }
        (!counts.is_empty()).then_some(counts)
    }

    fn encode(&self, _: Self::Value) -> Tag {
        Tag::List(Vec::new())
    }
}

pub fn item_tooltip(host: &dyn ClientHost, event: &mut ItemTooltipEvent<'_>) {
    let container_component = ContainerComponent;
    let Some(contents) = event.stack.get(&container_component) else {
        return;
    };

    if contents.is_empty() {
        return;
    }

    const MAX_LINES: usize = 6;
    let total_entries = contents.len();
    let entries_to_show = std::cmp::min(total_entries, MAX_LINES);
    let remaining = total_entries - entries_to_show;

    for (item_id, count) in contents.iter().take(entries_to_show) {
        let key = item_id.replace(':', ".");
        let display_name = host
            .translate(&format!("item.{key}"))
            .or_else(|| host.translate(&format!("block.{key}")))
            .unwrap_or_else(|| item_id.split(':').nth(1).unwrap_or(item_id).to_string());

        let line = Text::literal(format!("{} ×{}", display_name, count));
        event.lines.push((line, 0xAAAAAA));
    }

    if remaining > 0 {
        let more_line = Text::literal(format!("…and {} more", remaining));
        event.lines.push((more_line, 0xAAAAAA));
    }
}

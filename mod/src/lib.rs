//! Better Horizon: Fabric quality-of-life mods ported to Horizon as one native mod.
//!
//! Each port is a module under `src/`, with its own toggle in the mod's settings
//! (`SettingSpec::toggle`), and keeps the licence and credits of the mod it ports
//! (`NOTICE.md`). `register` declares the toggles; each hook asks the modules whose
//! toggle is on.
use mod_api::*;

mod bundlegui;
mod clickthrough;
mod disable_front_camera;
mod easyshulkerboxes;
mod fallingtree;
mod hidearmor;
mod flyspeed;
mod invmove;
mod overflowingbars;
mod rightclickharvest;
mod shearablevines;
mod shulkerboxtooltip;
mod smooth_steps;
mod smoothswapping;
mod unbound_third_person;
mod universalbonemeal;
mod visuality;

const MOD_ID: &str = "better_horizon";

/// Every module: its settings key (also the toggle's translation key suffix) and default.
const MODULES: &[(&str, bool)] = &[
    ("shearablevines", true),
    ("rightclickharvest", true),
    ("universalbonemeal", true),
    ("fallingtree", true),
    ("disable_front_camera", true),
    ("flyspeed", true),
    ("shulkerboxtooltip", true),
    ("smooth_steps", true),
    ("invmove", true),
    ("bundlegui", true),
    ("hidearmor", true),
    ("easyshulkerboxes", true),
    ("smoothswapping", true),
    ("clickthrough", true),
    ("visuality", true),
    ("overflowingbars", true),
    ("unbound_third_person", true),
];

/// Whether module `key` is on: the player's toggle, else its default (on).
fn on(stored: Option<String>) -> bool {
    stored.as_deref() != Some("false")
}

fn enabled(host: &HostSide, key: &str) -> bool {
    on(match host {
        HostSide::Server(s) => s.setting(MOD_ID, key),
        HostSide::Client(c) => c.setting(MOD_ID, key),
    })
}

#[derive(Default)]
struct Mod;

#[mod_api::horizon_mod]
impl Hooks for Mod {
    fn register(&self, r: &mut dyn Registrar, cx: &RegistrationContext) {
        for &(key, default) in MODULES {
            let spec = SettingSpec::toggle(key, format!("{MOD_ID}.module.{key}"), default)
                .tooltip(format!("{MOD_ID}.module.{key}.tooltip"));
            let _ = r.register_setting(spec);
        }
        shearablevines::register(r, cx);
        bundlegui::register(r, cx);
        hidearmor::register(r, cx);
    }

    fn use_item_on_block(&self, mut host: HostSide, event: &mut UseItemOnBlockEvent<'_>) -> Flow {
        if enabled(&host, "shearablevines") {
            if let Flow::Cancel = shearablevines::use_item_on_block(host.reborrow(), event) {
                return Flow::Cancel;
            }
        }
        if enabled(&host, "rightclickharvest") {
            if let Flow::Cancel = rightclickharvest::use_item_on_block(host.reborrow(), event) {
                return Flow::Cancel;
            }
        }
        // The module reads its own toggle (on both sides, so the prediction agrees).
        clickthrough::use_item_on_block(host, event)
    }

    fn health_hud(
        &self,
        host: &mut dyn ClientHost,
        event: &mut HealthHudEvent<'_>,
    ) -> Option<Vec<GuiDraw>> {
        if on(host.setting(MOD_ID, "overflowingbars")) {
            overflowingbars::health_hud(host, event)
        } else {
            None
        }
    }

    fn level_tick_post(&self, host: HostSide, event: &mut LevelTickPostEvent) {
        // Client only; the module reads its own toggle.
        visuality::level_tick_post(host, event);
    }

    fn entity_interact(&self, host: HostSide, event: &mut EntityInteractEvent<'_>) -> Option<InteractionResult> {
        clickthrough::entity_interact(host, event)
    }

    fn bonemeal(&self, host: HostSide, event: &mut BonemealEvent<'_>) -> Flow {
        if !enabled(&host, "universalbonemeal") {
            return Flow::Continue;
        }
        universalbonemeal::bonemeal(host, event)
    }

    // The bundle window exists only after a right-click the toggle allowed, so the screen
    // hooks need no toggle check.
    fn screen_render_pre(&self, host: &dyn ClientHost, _event: &mut ScreenRenderPreEvent<'_>) -> Flow {
        bundlegui::screen_render_pre(host)
    }

    fn screen_render_post(&self, host: &dyn ClientHost, event: &mut ScreenRenderPostEvent<'_>) {
        // The bundle window replaces the inventory's drawing: no slot animation over it.
        if let Flow::Cancel = bundlegui::screen_render_pre(host) {
            bundlegui::screen_render_post(host, event);
        } else if on(host.setting(MOD_ID, "smoothswapping")) {
            smoothswapping::screen_render_post(host, event);
        }
    }

    fn container_mouse_input_pre(
        &self,
        host: &mut dyn ClientHost,
        event: &mut ContainerMouseInputPreEvent,
    ) -> Flow {
        bundlegui::container_mouse_input_pre(host, event)
    }

    fn item_stacked_on_other(
        &self,
        context: &dyn LoopContext,
        event: &mut ItemStackedOnOtherEvent<'_, '_>,
    ) -> Flow {
        easyshulkerboxes::item_stacked_on_other(context, event)
    }

    fn render_worn_equipment(&self, host: &dyn ClientHost, event: &mut RenderWornEquipmentEvent<'_>) {
        if on(host.setting(MOD_ID, "hidearmor")) {
            hidearmor::render_worn_equipment(host, event);
        }
    }

    fn screen_closing(&self, _host: &dyn ClientHost, _event: &mut ScreenClosingEvent<'_>) {
        bundlegui::screen_closing();
    }

    fn break_block(&self, host: &mut dyn ServerHost, event: &mut BreakBlockEvent<'_>) -> Flow {
        if !on(host.setting(MOD_ID, "fallingtree")) {
            return Flow::Continue;
        }
        fallingtree::break_block(host, event)
    }

    fn camera_type_cycle(&self, host: &mut dyn ClientHost, event: &mut CameraTypeCycleEvent<'_>) {
        if on(host.setting(MOD_ID, "disable_front_camera")) {
            disable_front_camera::camera_type_cycle(host, event);
        }
    }

    fn client_tick_post(&self, host: &mut dyn ClientHost, event: &mut ClientTickPostEvent) {
        // Off: the tick forgets the flying player, so the multiplier stops applying.
        if on(host.setting(MOD_ID, "flyspeed")) {
            flyspeed::client_tick_post(host, event);
        } else {
            flyspeed::forget();
        }
        bundlegui::client_tick_post(host);
        if on(host.setting(MOD_ID, "hidearmor")) {
            hidearmor::client_tick_post(host);
        }
    }

    fn render_frame_pre(&self, host: &mut dyn ClientHost, event: &mut RenderFramePreEvent) {
        // Always called: the module restores the player's view when the mode ends.
        let active = on(host.setting(MOD_ID, "unbound_third_person"));
        unbound_third_person::render_frame_pre(host, event, active);
    }

    fn camera_distance(&self, host: &dyn ClientHost, event: &mut CameraDistanceEvent<'_>) {
        if on(host.setting(MOD_ID, "unbound_third_person")) {
            unbound_third_person::camera_distance(host, event);
        }
    }

    fn camera_pose(&self, host: &dyn ClientHost, event: &mut CameraPoseEvent<'_>) {
        if on(host.setting(MOD_ID, "smooth_steps")) {
            smooth_steps::camera_pose(host, event);
        }
        if on(host.setting(MOD_ID, "unbound_third_person")) {
            unbound_third_person::camera_pose(host, event);
        }
    }

    fn movement_input(&self, host: &dyn ClientHost, event: &mut MovementInputEvent) {
        if on(host.setting(MOD_ID, "invmove")) {
            invmove::movement_input(host, event);
        }
        if on(host.setting(MOD_ID, "unbound_third_person")) {
            unbound_third_person::movement_input(host, event);
        }
    }

    fn mouse_scrolling(&self, host: &mut dyn ClientHost, event: &mut MouseScrollingEvent) -> Flow {
        if !on(host.setting(MOD_ID, "flyspeed")) {
            return Flow::Continue;
        }
        flyspeed::mouse_scrolling(host, event)
    }

    fn item_tooltip(&self, host: &dyn ClientHost, event: &mut ItemTooltipEvent<'_>) {
        if on(host.setting(MOD_ID, "shulkerboxtooltip")) {
            shulkerboxtooltip::item_tooltip(host, event);
        }
    }

    fn living_flying_speed(&self, context: &dyn LoopContext, event: &mut LivingFlyingSpeedEvent<'_>) {
        flyspeed::living_flying_speed(context, event);
    }
}

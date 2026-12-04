//! Better Horizon: Fabric quality-of-life mods ported to Horizon as one native mod.
//!
//! Each port is a module under `src/`, with its own toggle in the mod's settings
//! (`SettingSpec::toggle`), and keeps the licence and credits of the mod it ports
//! (`NOTICE.md`). `register` declares the toggles; each hook asks the modules whose
//! toggle is on.
use mod_api::*;

mod disable_front_camera;
mod easy_freecam;
mod fallingtree;
mod flyspeed;
mod invmove;
mod rightclickharvest;
mod shearablevines;
mod shulkerboxtooltip;
mod smooth_steps;
mod universalbonemeal;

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
    ("easy_freecam", true),
    ("smooth_steps", true),
    ("invmove", true),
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
        easy_freecam::register(r, cx);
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
        Flow::Continue
    }

    fn bonemeal(&self, host: HostSide, event: &mut BonemealEvent<'_>) -> Flow {
        if !enabled(&host, "universalbonemeal") {
            return Flow::Continue;
        }
        universalbonemeal::bonemeal(host, event)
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
        if on(host.setting(MOD_ID, "easy_freecam")) {
            easy_freecam::client_tick_post(host, event);
        } else {
            easy_freecam::disable();
        }
    }

    fn camera_pose(&self, host: &dyn ClientHost, event: &mut CameraPoseEvent<'_>) {
        // Smooth the player's own camera first; a free camera then replaces the position.
        if on(host.setting(MOD_ID, "smooth_steps")) {
            smooth_steps::camera_pose(host, event);
        }
        easy_freecam::camera_pose(host, event);
    }

    fn movement_input(&self, host: &dyn ClientHost, event: &mut MovementInputEvent) {
        if on(host.setting(MOD_ID, "invmove")) {
            invmove::movement_input(host, event);
        }
        // A free camera takes whatever movement there is, last.
        easy_freecam::movement_input(host, event);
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

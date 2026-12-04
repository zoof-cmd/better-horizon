//! Better Horizon: Fabric quality-of-life mods ported to Horizon as one native mod.
//!
//! Each port is a module under `src/`, with its own toggle in the mod's settings
//! (`SettingSpec::toggle`), and keeps the licence and credits of the mod it ports
//! (`NOTICE.md`). `register` declares the toggles; each hook asks the modules whose
//! toggle is on.
use mod_api::*;

mod fallingtree;
mod rightclickharvest;
mod shearablevines;
mod universalbonemeal;

const MOD_ID: &str = "better_horizon";

/// Every module: its settings key (also the toggle's translation key suffix) and default.
const MODULES: &[(&str, bool)] = &[
    ("shearablevines", true),
    ("rightclickharvest", true),
    ("universalbonemeal", true),
    ("fallingtree", true),
];

/// Whether module `key` is on: the player's toggle, else its default (on).
fn enabled(host: &HostSide, key: &str) -> bool {
    let stored = match host {
        HostSide::Server(s) => s.setting(MOD_ID, key),
        HostSide::Client(c) => c.setting(MOD_ID, key),
    };
    stored.as_deref() != Some("false")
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
        if host.setting(MOD_ID, "fallingtree").as_deref() == Some("false") {
            return Flow::Continue;
        }
        fallingtree::break_block(host, event)
    }
}

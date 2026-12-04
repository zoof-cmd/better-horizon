//! Better Horizon: Fabric quality-of-life mods ported to Horizon as one native mod.
//!
//! Each port is a module under `src/`, with its own toggle in the mod's settings
//! (`SettingSpec::toggle`), and keeps the licence and credits of the mod it ports
//! (`NOTICE.md`). `register` declares the toggles; each hook asks the modules whose
//! toggle is on.
use mod_api::{Hooks, Registrar, RegistrationContext};

#[derive(Default)]
struct Mod;

#[mod_api::horizon_mod]
impl Hooks for Mod {
    fn register(&self, _r: &mut dyn Registrar, _cx: &RegistrationContext) {}
}

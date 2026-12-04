// SPDX-License-Identifier: MIT
//! Port of **Visuality 0.7.15** to the native Horizon `better_horizon` module.
//!
//! Source: <https://github.com/PinkGoosik/visuality>
//! Original author: **PinkGoosik**.
//! License: **MIT**, retaining upstream attribution.
//!
//! Ported behavior (client side only, vanilla particles, custom textures none):
//! - each client level tick about 200 random positions are sampled in the cube ±16 blocks around
//!   the local player, as vanilla's `animateTick` does for block particles;
//! - `minecraft:amethyst_cluster`, `minecraft:small_amethyst_bud`, `minecraft:medium_amethyst_bud`
//!   and `minecraft:large_amethyst_bud` emit a `minecraft:wax_on` particle around the bud, drifting
//!   with a small random velocity, with a 1-in-5 chance per sampled position;
//! - `minecraft:soul_sand` and `minecraft:soul_soil` emit a `minecraft:soul` particle rising from
//!   their top face, with a 1-in-9 chance per sampled position;
//! - every particle is submitted through `ClientHost::add_particle`, so the client's own provider,
//!   camera-distance and particle count limits still apply, and nothing is sent to the server;
//! - the whole loop is skipped while `better_horizon`'s `visuality` setting is `"false"`.
//!
//! Not ported:
//! - **the sparks around a charged creeper** (upstream reads a charged creeper's power and draws
//!   sparks at it): this vocabulary has no read of a creeper's charge on a client.
//!   TODO(api): a charged-entity flag read would restore it.
//! - upstream's own **config file and particle-count settings**: only the module toggle is kept.

use mod_api::*;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};

const SETTING_MOD: &str = "better_horizon";
const SETTING_KEY: &str = "visuality";

/// Positions sampled per level tick, mirroring vanilla's per-block particle picks.
const SAMPLES_PER_TICK: usize = 200;

/// Vanilla's own particles, so no provider is registered by this module.
const PARTICLE_WAX_ON: &str = "minecraft:wax_on";
const PARTICLE_SOUL: &str = "minecraft:soul";

/// The blocks each particle kind appears around.
const AMETHYST_BLOCKS: [&str; 4] = [
    "minecraft:amethyst_cluster",
    "minecraft:small_amethyst_bud",
    "minecraft:medium_amethyst_bud",
    "minecraft:large_amethyst_bud",
];
const SOUL_BLOCKS: [&str; 2] = ["minecraft:soul_sand", "minecraft:soul_soil"];

/// Particle keys resolve once when the provider table loads; `None` until then.
static WAX_ON: OnceLock<ParticleKey> = OnceLock::new();
static SOUL: OnceLock<ParticleKey> = OnceLock::new();

fn wax_on() -> Option<ParticleKey> {
    once_particle_key(&WAX_ON, PARTICLE_WAX_ON)
}

fn soul() -> Option<ParticleKey> {
    once_particle_key(&SOUL, PARTICLE_SOUL)
}

/// A particle key resolved at most once. A `None` answer is the provider table not being there yet;
/// it is retried on the next tick, never cached.
fn once_particle_key(slot: &OnceLock<ParticleKey>, id: &str) -> Option<ParticleKey> {
    if let Some(key) = slot.get() {
        return Some(*key);
    }
    let identifier = Identifier::parse(id).ok()?;
    let key = mod_api::__private::particle_key(&identifier)?;
    // A racing tick may have settled the key first; both values are the same key.
    let _ = slot.set(key);
    Some(key)
}

/// A 64-bit xorshift state. Zero is not a state xorshift can leave, so it seeds lazily.
static RNG_STATE: AtomicU64 = AtomicU64::new(0);

fn next_random() -> u64 {
    let mut state = RNG_STATE.load(Ordering::Relaxed);
    loop {
        if state == 0 {
            state = 0x9E3779B97F4A7C15 ^ tick_seed();
        }
        let mut next = state;
        next ^= next << 13;
        next ^= next >> 7;
        next ^= next << 17;
        match RNG_STATE.compare_exchange(state, next, Ordering::Relaxed, Ordering::Relaxed) {
            Ok(_) => return next,
            Err(actual) => state = actual,
        }
    }
}

/// A cheap non-zero seed, so two runs in one process do not share a stream.
fn tick_seed() -> u64 {
    use std::time::{SystemTime, UNIX_EPOCH};
    match SystemTime::now().duration_since(UNIX_EPOCH) {
        Ok(elapsed) => elapsed.as_nanos() as u64,
        Err(_) => 0x9E3779B97F4A7C15,
    }
}

/// A whole number in `0..bound`.
fn random_below(bound: u64) -> u64 {
    next_random() % bound
}

/// A signed coordinate step inside `-span..=span`.
fn random_step(span: u64) -> f64 {
    random_below(span * 2 + 1) as f64 - span as f64
}

/// A velocity in ±`spread`.
fn random_velocity(spread: f64) -> [f64; 3] {
    [random_step(3) / 15.0, random_step(3) / 15.0, random_step(3) / 15.0].map(|axis| axis * spread)
}

/// One particle a sampled position draws: what is submitted and where.
struct Particle {
    options: ParticleOptions,
    at: [f64; 3],
    velocity: [f64; 3],
}

/// The particle the sampled position draws, or `None` when the block there glows or none of the
/// rare chances hit.
fn particle_at(client: &mut dyn ClientHost, level: LevelRef, at: [f64; 3]) -> Option<Particle> {
    let pos = [at[0].floor() as i32, at[1].floor() as i32, at[2].floor() as i32];
    let block_id = level.block(&*client, pos)?.id(&*client);

    if AMETHYST_BLOCKS.contains(&block_id.as_str()) {
        if random_below(5) != 0 {
            return None;
        }
        // The spark glows at the middle of the bud's block, nowhere near the sampled point.
        let at_bud = [
            pos[0] as f64 + 0.5 + random_step(2) * 0.25,
            pos[1] as f64 + 0.5 + random_step(2) * 0.25,
            pos[2] as f64 + 0.5 + random_step(2) * 0.25,
        ];
        return Some(Particle {
            options: ParticleOptions::simple(wax_on()?),
            at: at_bud,
            velocity: random_velocity(0.02),
        });
    }

    if SOUL_BLOCKS.contains(&block_id.as_str()) {
        if random_below(9) != 0 {
            return None;
        }
        // The soul escapes from the top face with a horizontal spread.
        let on_top = [
            pos[0] as f64 + 0.5 + random_step(1) * 0.5,
            pos[1] as f64 + 1.0,
            pos[2] as f64 + 0.5 + random_step(1) * 0.5,
        ];
        return Some(Particle {
            options: ParticleOptions::simple(soul()?),
            at: on_top,
            velocity: [random_step(2) * 0.01, 0.05, random_step(2) * 0.01],
        });
    }

    None
}

/// Called from the common `impl Hooks` in `lib.rs`.
pub fn level_tick_post(host: HostSide, _event: &mut LevelTickPostEvent) {
    let HostSide::Client(client) = host else { return };

    if client.setting(SETTING_MOD, SETTING_KEY).as_deref() == Some("false") {
        return;
    }

    let Some(player) = client.local_player() else { return };
    let center = player.entity().position(&*client);
    // TODO(api): no read of a charged entity's power exists on a client, so the sparks around a
    // charged creeper are the one part of the original this port leaves out.
    let Some(center) = center else { return };
    let Some(level) = player.entity().level(&*client) else { return };

    for _ in 0..SAMPLES_PER_TICK {
        // The cube ±16 blocks around the player, as `animateTick` samples it.
        let at = [
            center[0] + random_step(16),
            center[1] + random_step(16),
            center[2] + random_step(16),
        ];
        let Some(particle) = particle_at(&mut *client, level, at) else { continue };
        // Submitted to the client's own particle engine: no server round trip, no provider of ours.
        let _ = client.add_particle(&particle.options, particle.at, particle.velocity);
    }
}
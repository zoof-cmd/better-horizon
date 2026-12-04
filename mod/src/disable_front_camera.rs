// SPDX-License-Identifier: MIT
//! Port of **disable front camera 1.2.22** to the native Horizon `better_horizon` module.
//!
//! This file is licensed under MIT (port of disable front camera by DrHirsch).
//! Source: jar `disable_front_camera-fabric-1.2.22.jar`; its `fabric.mod.json` names no repository,
//! only the id `disable_front_camera` (the jar's own README is the only description upstream ships).
//! Original author: **DrHirsch**; license **MIT**; environment `client`.
//! Version ported: `1.2.22`.
//!
//! Ported behavior: F5 skips the mirrored third-person camera. Vanilla cycles
//! `FirstPerson -> ThirdPersonBack -> ThirdPersonFront -> FirstPerson`; the cycle is rewritten so
//! that after `ThirdPersonBack` it goes straight back to `FirstPerson`, i.e.
//! `FirstPerson -> ThirdPersonBack -> FirstPerson`.
//!
//! Not ported: the upstream mixin into `Options.setCameraType`/`CameraType.cycle` — this uses the
//! dedicated `camera_type_cycle` hook instead, so nothing else changes. There is no config: upstream
//! has none either.

use mod_api::*;

/// `Hooks::camera_type_cycle`: once per F5 press, before the camera type changes.
/// Client-side, no return value.
pub fn camera_type_cycle(_client: &mut dyn ClientHost, event: &mut CameraTypeCycleEvent<'_>) {
    // `is_mirrored()` is `CameraType.isMirrored`, i.e. third person in front.
    if event.next.is_mirrored() {
        *event.next = CameraType::FirstPerson;
    }
}

// SPDX-License-Identifier: MIT
//! Port of **Unbound Third Person 1.0.6** by **Xeonz** to the native Horizon
//! `better_horizon` module. This file is licensed under MIT.
//! Source: `UnboundThirdPerson-mc26.3-v1.0.6-fabric-no-zoom-animation.jar`; its
//! `fabric.mod.json` names no source repository.
//!
//! Ported: a 360-degree mouse-driven camera in third-person back view, four blocks
//! behind the player; camera-relative WASD; smooth turning of the player towards the
//! movement direction; restoration of the player's view when the mode ends.
//! Not ported: zoom, custom keys, profiles and the configuration UI, shoulder swap and
//! the original camera transitions. The known one-frame head jerk while the mouse moves
//! remains: vanilla's mouse turn is visible for a frame before the player is turned back.

use std::sync::Mutex;
use std::time::Instant;

use mod_api::*;

const CAMERA_DISTANCE: f32 = 4.0;
const TURN_SPEED: f32 = 720.0;

struct State {
    active: bool,
    cam_yaw: f32,
    cam_pitch: f32,
    anchor: [f32; 2],
    move_yaw: Option<f32>,
    last_frame: Option<Instant>,
}

impl State {
    const fn new() -> Self {
        Self {
            active: false,
            cam_yaw: 0.0,
            cam_pitch: 0.0,
            anchor: [0.0, 0.0],
            move_yaw: None,
            last_frame: None,
        }
    }
}

static STATE: Mutex<State> = Mutex::new(State::new());

fn local_rotation(host: &dyn ClientHost) -> Option<[f32; 2]> {
    let player = host.local_player()?;
    host.entity_rotation(player.entity())
}

fn is_active(host: &dyn ClientHost) -> bool {
    if host.camera_type() != CameraType::ThirdPersonBack {
        return false;
    }
    if let Ok(state) = STATE.lock() {
        state.active
    } else {
        false
    }
}

fn wrap_degrees(angle: f32) -> f32 {
    (angle + 180.0).rem_euclid(360.0) - 180.0
}

fn approach_angle(from: f32, target: f32, maximum_step: f32) -> f32 {
    let difference = wrap_degrees(target - from);
    from + difference.clamp(-maximum_step, maximum_step)
}

/// Hooks::render_frame_pre: move the vanilla mouse delta onto the free camera and restore
/// the player rotation before Horizon applies this frame's mouse input.
pub fn render_frame_pre(host: &mut dyn ClientHost, _event: &mut RenderFramePreEvent, enabled: bool) {
    let now = Instant::now();
    let third_person = enabled && host.camera_type() == CameraType::ThirdPersonBack;
    let rotation = local_rotation(host);

    if let Ok(mut state) = STATE.lock() {
        let elapsed = match state.last_frame {
            Some(last) => now.saturating_duration_since(last).as_secs_f32(),
            None => 1.0 / 60.0,
        };
        state.last_frame = Some(now);

        let Some(rotation) = rotation else {
            *state = State::new();
            state.last_frame = Some(now);
            return;
        };

        if !third_person {
            if state.active {
                let _ = host.set_local_rotation(state.cam_yaw, state.cam_pitch);
            }
            state.active = false;
            state.move_yaw = None;
            return;
        }

        if !state.active {
            state.active = true;
            state.cam_yaw = rotation[0];
            state.cam_pitch = rotation[1];
            state.anchor = rotation;
            state.move_yaw = None;
            return;
        }

        state.cam_yaw += rotation[0] - state.anchor[0];
        state.cam_pitch = (state.cam_pitch + rotation[1] - state.anchor[1]).clamp(-90.0, 90.0);

        let target = match state.move_yaw {
            Some(yaw) => yaw,
            None => state.anchor[0],
        };
        let yaw = approach_angle(state.anchor[0], target, TURN_SPEED * elapsed);
        let pitch = state.cam_pitch;
        if host.set_local_rotation(yaw, pitch).is_ok() {
            state.anchor = [yaw, pitch];
        } else {
            *state = State::new();
            state.last_frame = Some(now);
        }
    }
}

/// Hooks::camera_distance: zero vanilla's boom so camera_pose starts at the player's eyes.
pub fn camera_distance(host: &dyn ClientHost, event: &mut CameraDistanceEvent<'_>) {
    if is_active(host) {
        event.distance = 0.0;
    }
}

/// Hooks::camera_pose: include the latest mouse delta without writing through a read-only
/// host, then place the camera four blocks backwards along its own view direction.
pub fn camera_pose(host: &dyn ClientHost, event: &mut CameraPoseEvent<'_>) {
    if !is_active(host) {
        return;
    }
    let Some(rotation) = local_rotation(host) else {
        return;
    };

    if let Ok(state) = STATE.lock() {
        if !state.active {
            return;
        }
        let yaw = state.cam_yaw + rotation[0] - state.anchor[0];
        let pitch = (state.cam_pitch + rotation[1] - state.anchor[1]).clamp(-90.0, 90.0);
        event.yaw = yaw;
        event.pitch = pitch;

        let yaw_radians = yaw.to_radians();
        let pitch_radians = pitch.to_radians();
        let pitch_cosine = pitch_radians.cos();
        let direction = [
            -yaw_radians.sin() * pitch_cosine,
            -pitch_radians.sin(),
            yaw_radians.cos() * pitch_cosine,
        ];

        // Stop in front of the first block between the eyes and the camera, as vanilla does.
        let eye = *event.position;
        let far = [
            eye[0] - f64::from(direction[0] * CAMERA_DISTANCE),
            eye[1] - f64::from(direction[1] * CAMERA_DISTANCE),
            eye[2] - f64::from(direction[2] * CAMERA_DISTANCE),
        ];
        let level = host.local_player().and_then(|p| p.entity().level(host));
        let hit = level.and_then(|l| l.clip(host, eye, far, ClipBlock::Collider, ClipFluid::None));
        let distance = match hit {
            Some(hit) if !hit.miss => {
                let d = (0..3)
                    .map(|a| (hit.location[a] - eye[a]).powi(2))
                    .sum::<f64>()
                    .sqrt() as f32;
                (d - 0.2).clamp(0.0, CAMERA_DISTANCE)
            }
            _ => CAMERA_DISTANCE,
        };
        for axis in 0..3 {
            event.position[axis] -= f64::from(direction[axis] * distance);
        }
    }
}

/// Hooks::movement_input: rotate WASD into the camera's frame and leave the game a single
/// forward impulse while the player smoothly turns towards that world-space direction.
pub fn movement_input(host: &dyn ClientHost, event: &mut MovementInputEvent) {
    if host.camera_type() != CameraType::ThirdPersonBack {
        return;
    }

    if let Ok(mut state) = STATE.lock() {
        if !state.active {
            return;
        }
        let pressed = event.forward_key || event.backward_key || event.left_key || event.right_key;
        let forward = event.forward;
        let strafe = event.strafe;
        let length = (forward * forward + strafe * strafe).sqrt();

        if pressed && length > 0.0001 {
            let movement_yaw = state.cam_yaw + (-strafe).atan2(forward).to_degrees();
            state.move_yaw = Some(movement_yaw);
            event.forward = length.min(1.0);
            event.strafe = 0.0;
            event.forward_key = true;
            event.backward_key = false;
            event.left_key = false;
            event.right_key = false;
        } else {
            state.move_yaw = None;
        }
    }
}

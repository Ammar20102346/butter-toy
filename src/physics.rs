//! Pure, renderer-independent soft-body toy simulation.
//!
//! The butter is a compact "modal" soft body: a rigid pose (position, angle,
//! velocity) plus a handful of spring modes (squash, shear, bend, local dent,
//! directional stretch). That gives organic squash-and-stretch, wobble and
//! drag deformation at a tiny fraction of the cost of a particle/soft-body
//! physics engine. Everything settles to exact zero, which lets the Wayland
//! frontend stop drawing and wake up only for input.

use std::f64::consts::{PI, TAU};
use std::time::Instant;

use crate::block::{contour_base, geometry};
pub use crate::block::CONTOUR_POINTS;

pub const WINDOW: f64 = 720.0;
pub const HALF: f64 = 360.0;

pub const FLOOR_GAP: f64 = 14.0;
pub const DOCK_RIGHT: f64 = 118.0;
/// Extra forgiving grab/poke margin around the visible stick, in logical pixels.
/// On a 27" 2560x1440 monitor 40 px is roughly 1 cm; overridable via `hit_margin`.
pub const HIT_MARGIN_DEFAULT: f64 = 40.0;
/// Resting position leaves this many pixels of the butter's top peeking above
/// the bottom screen edge (the rest of the body sits just out of view).
pub const REST_VISIBLE_PEEK: f64 = 34.0;

const SUBSTEP: f64 = 1.0 / 240.0;
const GRAVITY: f64 = 2050.0;
const GROUND_FRICTION: f64 = 5.6;
const GROUND_STOP: f64 = 5.0;
const AIR_DRAG: f64 = 0.16;
const ANG_AIR_DRAG: f64 = 0.75;
const FLOOR_REST: f64 = 0.44;
const WALL_REST: f64 = 0.50;
const CEIL_REST: f64 = 0.42;
const FLOOR_BOUNCE_MIN: f64 = 58.0;
const WALL_BOUNCE_MIN: f64 = 42.0;
const SETTLE_HOLD: f64 = 0.12;

const K_SQUASH: f64 = 230.0;
const C_SQUASH: f64 = 7.2;
const K_SHEAR: f64 = 190.0;
const C_SHEAR: f64 = 4.6;
const K_BEND: f64 = 160.0;
const C_BEND: f64 = 4.2;
const K_DENT: f64 = 290.0;
const C_DENT: f64 = 9.2;
const K_STRETCH: f64 = 200.0;
const C_STRETCH: f64 = 7.6;
const K_BOW: f64 = 170.0;
const C_BOW: f64 = 5.8;
const K_KNEAD: f64 = 260.0;
const C_KNEAD: f64 = 9.6;
const DENT_SIGMA: f64 = 0.55;
const MAX_BOW: f64 = 22.0;

const K_ANGLE_GROUND: f64 = 150.0;
const C_ANGLE_GROUND: f64 = 18.0;
const K_DRAG: f64 = 480.0;
const C_DRAG: f64 = 38.0;
const MAX_DRAG_STRETCH: f64 = 21.0;
const MAX_SPEED: f64 = 2400.0;

const K_RISE: f64 = 135.0;
const C_RISE: f64 = 9.6;
const RISE_TILT: f64 = 0.11;
const K_TUCK: f64 = 170.0;
const C_TUCK: f64 = 18.5;

const HIT_SPEED: f64 = 1550.0;
const HIT_MIN_TRAVEL: f64 = 32.0;
const HIT_COOLDOWN: f64 = 0.40;

const MAX_SOUND_EVENTS: usize = 4;

/// Small fixed pool of melted-butter trail samples left behind during fast kneading.
/// Consecutive samples are joined into one smooth, tapered liquid ribbon.
pub const MAX_TRAIL: usize = 24;
const TRAIL_SPEED_MIN: f64 = 380.0;
const TRAIL_INTERVAL: f64 = 0.016;

#[derive(Clone, Copy, Debug)]
pub struct TrailNode {
    /// World/screen position in monitor logical pixels.
    pub pos: [f64; 2],
    /// Base half-thickness of the smear at this point.
    pub width: f64,
    pub life: f32,
    pub max_life: f32,
    /// Monotonic emission order; consecutive samples form one ribbon.
    pub seq: u32,
}

impl Default for TrailNode {
    fn default() -> Self {
        Self { pos: [0.0, 0.0], width: 0.0, life: 0.0, max_life: 1.0, seq: 0 }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Mode {
    OnDemand,
    Persistent,
}

impl Mode {
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "on-demand" | "ondemand" | "on_demand" | "summon" => Some(Self::OnDemand),
            "persistent" | "persist" | "dock" => Some(Self::Persistent),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::OnDemand => "on-demand",
            Self::Persistent => "persistent",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::OnDemand => "On-demand",
            Self::Persistent => "Persistent",
        }
    }

    pub fn toggled(self) -> Self {
        match self {
            Self::OnDemand => Self::Persistent,
            Self::Persistent => Self::OnDemand,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Skin {
    Classic,
    Minimal,
    Melty,
}

impl Skin {
    pub const ALL: [Skin; 3] = [Skin::Classic, Skin::Minimal, Skin::Melty];

    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "classic" | "pat" | "kawaii" => Some(Self::Classic),
            "minimal" | "minimalist" | "plain" => Some(Self::Minimal),
            "melty" | "melted" | "blob" | "puddle" => Some(Self::Melty),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Classic => "classic",
            Self::Minimal => "minimal",
            Self::Melty => "melty",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Classic => "Classic stick",
            Self::Minimal => "Minimal",
            Self::Melty => "Melty stick",
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::Classic => Self::Minimal,
            Self::Minimal => Self::Melty,
            Self::Melty => Self::Classic,
        }
    }

    pub fn prev(self) -> Self {
        match self {
            Self::Classic => Self::Melty,
            Self::Minimal => Self::Classic,
            Self::Melty => Self::Minimal,
        }
    }

    /// Overall half-width / half-height of the upright 3D stick.
    pub fn dims(self) -> (f64, f64) {
        let ext = geometry(self).ext;
        (ext[0], ext[1])
    }

    pub fn has_face(self) -> bool {
        !matches!(self, Self::Minimal)
    }

    /// Lowest point of the upright, undeformed silhouette.
    pub fn base_bottom(self) -> f64 {
        let mut pts = [[0.0; 2]; CONTOUR_POINTS];
        contour_base(self, &mut pts);
        pts.iter().map(|p| p[1]).fold(f64::NEG_INFINITY, f64::max)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Resting,
    Rising,
    Active,
    Tucking,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TuckReason {
    Rest,
    Exit,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Expression {
    Content,
    Happy,
    Sleeping,
    Squeezed,
    Surprised,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SoundKind {
    Squish,
    Stretch,
    Impact,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SoundEvent {
    pub kind: SoundKind,
    /// 0.0 - 1.0-ish perceived intensity.
    pub strength: f32,
}

/// Small fixed helpers used by both physics and rendering.
#[inline]
pub fn rotate(v: [f64; 2], angle: f64) -> [f64; 2] {
    let (s, c) = angle.sin_cos();
    [v[0] * c - v[1] * s, v[0] * s + v[1] * c]
}

#[inline]
fn norm(v: [f64; 2]) -> f64 {
    (v[0] * v[0] + v[1] * v[1]).sqrt()
}

#[inline]
fn normalize(v: [f64; 2]) -> [f64; 2] {
    let n = norm(v);
    if n > 1e-9 {
        [v[0] / n, v[1] / n]
    } else {
        [0.0, 0.0]
    }
}

#[inline]
fn clamp_vec(v: [f64; 2], max_len: f64) -> [f64; 2] {
    let n = norm(v);
    if n > max_len && n > 1e-9 {
        [v[0] * max_len / n, v[1] * max_len / n]
    } else {
        v
    }
}

#[inline]
fn wrap_pi(mut a: f64) -> f64 {
    while a > PI {
        a -= TAU;
    }
    while a < -PI {
        a += TAU;
    }
    a
}

#[inline]
fn smoothstep(e0: f64, e1: f64, x: f64) -> f64 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[inline]
fn spring(x: &mut f64, v: &mut f64, target: f64, k: f64, c: f64, dt: f64) {
    let a = (target - *x) * k - *v * c;
    *v += a * dt;
    *x += *v * dt;
}

#[derive(Clone, Copy, Debug, Default)]
pub struct StretchBasis {
    pub xx: f64,
    pub xy: f64,
    pub yy: f64,
}

pub struct World {
    pub mode: Mode,
    pub skin: Skin,
    pub screen_w: f64,
    pub screen_h: f64,
    pub phase: Phase,
    /// Forgiving pointer halo around the silhouette (logical pixels).
    pub hit_margin: f64,

    /// Visual center of the butter in monitor logical pixels. The companion
    /// window is always positioned so its center coincides with this point.
    pub pos: [f64; 2],
    pub vel: [f64; 2],
    pub angle: f64,
    pub ang_vel: f64,

    // Spring modes.
    pub squash: f64,
    pub squash_v: f64,
    pub shear: f64,
    pub shear_v: f64,
    pub bend: f64,
    pub bend_v: f64,
    /// Local dent displacement (pixels) and its normalized location on the stick.
    pub dent: [f64; 2],
    pub dent_v: [f64; 2],
    pub dent_pos: [f64; 2],
    pub dent_target: [f64; 2],
    /// Directional stretch vector (pixels at the rim); used for drag lag and slaps.
    pub stretch: [f64; 2],
    pub stretch_v: [f64; 2],
    pub stretch_target: [f64; 2],
    /// Local "bowing" displacement (pixels) concentrated around `bow_pos_v`, so
    /// pulling the middle of the tall stick bends it like soft dough.
    pub bow: [f64; 2],
    pub bow_v: [f64; 2],
    pub bow_target: [f64; 2],
    pub bow_pos_v: f64,
    /// Orientation frozen at the moment of grabbing: while held, the stick keeps
    /// whatever tilt it had (it never twists itself upright in your hand).
    pub grab_angle: f64,
    /// Depth of the local thumb-shaped indentation (0 = flat, 1 = pressed in).
    pub knead: f64,
    pub knead_v: f64,

    // Presentation animation scalars.
    pub pose: f64,
    pub pose_v: f64,
    pub tuck: f64,
    pub tuck_v: f64,
    pub tuck_reason: TuckReason,
    tuck_from: [f64; 2],
    tuck_from_angle: f64,

    // Interaction state.
    pub pressing: bool,
    pub dragging: bool,
    pub pointer_world: [f64; 2],
    pub pointer_vel: [f64; 2],
    anchor_local: [f64; 2],
    press_start_world: [f64; 2],
    last_sample_world: [f64; 2],
    last_sample_time: Instant,

    // Hover-swipe detection.
    hover_tracking: bool,
    hover_last_world: [f64; 2],
    hover_last_time: Instant,
    hover_vel: [f64; 2],
    hover_acc: [f64; 2],
    swipe_cooldown: f64,
    post_release_cd: f64,

    // Sleep / lifecycle.
    pub grounded: bool,
    pub sleeping: bool,
    pub exit_ready: bool,
    pub happy_timer: f64,
    settle_timer: f64,
    last_update: Instant,

    sounds: [Option<SoundEvent>; MAX_SOUND_EVENTS],

    // Melted-butter smear samples emitted while whirling the stick quickly.
    pub trail: [Option<TrailNode>; MAX_TRAIL],
    trail_cursor: usize,
    trail_emit_acc: f64,
    trail_seed: u32,
    trail_seq: u32,
}

impl World {
    pub fn new(mode: Mode, skin: Skin, now: Instant) -> Self {
        Self {
            mode,
            skin,
            screen_w: 0.0,
            screen_h: 0.0,
            phase: Phase::Resting,
            hit_margin: HIT_MARGIN_DEFAULT,
            pos: [0.0, 0.0],
            vel: [0.0, 0.0],
            angle: 0.0,
            ang_vel: 0.0,
            squash: 0.0,
            squash_v: 0.0,
            shear: 0.0,
            shear_v: 0.0,
            bend: 0.0,
            bend_v: 0.0,
            dent: [0.0, 0.0],
            dent_v: [0.0, 0.0],
            dent_pos: [0.0, 0.0],
            dent_target: [0.0, 0.0],
            stretch: [0.0, 0.0],
            stretch_v: [0.0, 0.0],
            stretch_target: [0.0, 0.0],
            bow: [0.0, 0.0],
            bow_v: [0.0, 0.0],
            bow_target: [0.0, 0.0],
            bow_pos_v: 0.0,
            grab_angle: 0.0,
            knead: 0.0,
            knead_v: 0.0,
            pose: 0.0,
            pose_v: 0.0,
            tuck: 0.0,
            tuck_v: 0.0,
            tuck_reason: TuckReason::Rest,
            tuck_from: [0.0, 0.0],
            tuck_from_angle: 0.0,
            pressing: false,
            dragging: false,
            pointer_world: [0.0, 0.0],
            pointer_vel: [0.0, 0.0],
            anchor_local: [0.0, 0.0],
            press_start_world: [0.0, 0.0],
            last_sample_world: [0.0, 0.0],
            last_sample_time: now,
            hover_tracking: false,
            hover_last_world: [0.0, 0.0],
            hover_last_time: now,
            hover_vel: [0.0, 0.0],
            hover_acc: [0.0, 0.0],
            swipe_cooldown: 0.0,
            post_release_cd: 0.0,
            grounded: false,
            sleeping: true,
            exit_ready: false,
            happy_timer: 0.0,
            settle_timer: 0.0,
            last_update: now,
            sounds: [None; MAX_SOUND_EVENTS],
            trail: [None; MAX_TRAIL],
            trail_cursor: 0,
            trail_emit_acc: 0.0,
            trail_seed: 0x51A7_C0DE,
            trail_seq: 1,
        }
    }

    fn clear_trails(&mut self) {
        self.trail = [None; MAX_TRAIL];
        self.trail_cursor = 0;
        self.trail_emit_acc = 0.0;
    }

    fn next_trail_rand(&mut self) -> f64 {
        self.trail_seed = self.trail_seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        ((self.trail_seed >> 8) & 0x00FF_FFFF) as f64 / 16_777_216.0
    }

    /// Number of live smear droplets (fixed pool; at most `MAX_TRAIL`).
    pub fn trail_count(&self) -> usize {
        self.trail.iter().filter(|t| t.is_some()).count()
    }

    fn age_trails(&mut self, dt: f64) {
        for slot in self.trail.iter_mut() {
            if let Some(node) = slot {
                node.life -= dt as f32;
                if node.life <= 0.0 {
                    *slot = None;
                }
            }
        }
    }

    fn emit_butter_trail(&mut self, dt: f64) {
        let speed = norm(self.vel);
        if speed < TRAIL_SPEED_MIN {
            self.trail_emit_acc = (self.trail_emit_acc - dt).max(0.0);
            return;
        }
        self.trail_emit_acc = (self.trail_emit_acc + dt).min(TRAIL_INTERVAL * 2.0);
        while self.trail_emit_acc >= TRAIL_INTERVAL {
            self.trail_emit_acc -= TRAIL_INTERVAL;
            let dir = [self.vel[0] / speed, self.vel[1] / speed];
            let perp = [-dir[1], dir[0]];
            let (ex, ey) = self.screen_extents();
            let reach = ex * dir[0].abs() + ey * dir[1].abs();
            let r0 = self.next_trail_rand();
            let r1 = self.next_trail_rand();
            let r2 = self.next_trail_rand();
            // Spawn just behind the trailing edge, with only a whisper of lateral
            // jitter so consecutive samples stay on one smooth smear curve.
            let back = reach * 0.56;
            let side = (r0 - 0.5) * (ex.min(ey) * 0.10);
            let pos = [
                self.pos[0] - dir[0] * back + perp[0] * side,
                self.pos[1] - dir[1] * back + perp[1] * side,
            ];
            let width = 13.5 + 5.5 * r1 + (speed / 220.0).min(5.0);
            let life = 0.17 + 0.06 * r2;
            let node = TrailNode {
                pos,
                width,
                life: life as f32,
                max_life: life as f32,
                seq: self.trail_seq,
            };
            self.trail_seq = self.trail_seq.wrapping_add(1).max(1);
            let idx = self.trail_cursor % MAX_TRAIL;
            self.trail[idx] = Some(node);
            self.trail_cursor = (self.trail_cursor + 1) % MAX_TRAIL;
        }
    }

    // ---------------------------------------------------------------------
    // Layout / lifecycle
    // ---------------------------------------------------------------------

    pub fn is_configured(&self) -> bool {
        self.screen_w > 0.0 && self.screen_h > 0.0
    }

    pub fn floor_y(&self) -> f64 {
        self.screen_h - FLOOR_GAP
    }

    pub fn dock_rest(&self) -> [f64; 2] {
        let bottom = self.skin.base_bottom();
        [
            self.screen_w - DOCK_RIGHT,
            self.screen_h + (bottom - REST_VISIBLE_PEEK).max(0.0),
        ]
    }

    pub fn dock_active(&self) -> [f64; 2] {
        [self.screen_w - DOCK_RIGHT, self.floor_y() - self.skin.base_bottom()]
    }

    /// Initialize or update the monitor size. The first call decides whether
    /// the toy starts resting (persistent) or rising playfully (on-demand or
    /// explicitly awakened). Returns true if a redraw is needed.
    pub fn configure_screen(&mut self, w: f64, h: f64, now: Instant, start_awake: bool) -> bool {
        let w = w.max(360.0);
        let h = h.max(360.0);
        if !self.is_configured() {
            self.screen_w = w;
            self.screen_h = h;
            self.last_update = now;
            if self.mode == Mode::OnDemand || start_awake {
                self.begin_rise(now);
            } else {
                self.enter_rest();
            }
            return true;
        }
        if (self.screen_w - w).abs() < 0.5 && (self.screen_h - h).abs() < 0.5 {
            return false;
        }
        let old_dock = self.dock_active();
        self.screen_w = w;
        self.screen_h = h;
        self.last_update = now;
        match self.phase {
            Phase::Resting => {
                self.enter_rest();
            }
            Phase::Rising => {
                self.sync_rise_pose();
            }
            Phase::Tucking => {
                self.sync_tuck_pose();
            }
            Phase::Active => {
                let was_home = (self.pos[0] - old_dock[0]).abs() < 6.0
                    && (self.pos[1] - old_dock[1]).abs() < 8.0;
                if was_home && self.sleeping && self.grounded && !self.pressing {
                    // A settled dock companion simply follows the new corner.
                    self.pos = self.dock_active();
                    self.vel = [0.0, 0.0];
                    self.angle = 0.0;
                    self.ang_vel = 0.0;
                    self.settle_timer = 0.0;
                } else {
                    let (ex, ey) = self.screen_extents();
                    let floor = self.floor_y();
                    self.pos[0] = self.pos[0].clamp(ex.min(w * 0.5), (w - ex).max(w * 0.5));
                    self.pos[1] = self.pos[1].clamp(ey.min(floor), (floor - ey).max(0.0));
                    self.grounded = false;
                    self.sleeping = false;
                    self.settle_timer = 0.0;
                    self.happy_timer = 0.0;
                }
            }
        }
        true
    }

    pub fn is_animating(&self) -> bool {
        match self.phase {
            Phase::Resting => false,
            Phase::Rising | Phase::Tucking => !self.exit_ready,
            Phase::Active => !self.sleeping,
        }
    }

    pub fn is_resting(&self) -> bool {
        self.phase == Phase::Resting
    }

    fn clear_springs(&mut self) {
        self.squash = 0.0;
        self.squash_v = 0.0;
        self.shear = 0.0;
        self.shear_v = 0.0;
        self.bend = 0.0;
        self.bend_v = 0.0;
        self.dent = [0.0, 0.0];
        self.dent_v = [0.0, 0.0];
        self.dent_target = [0.0, 0.0];
        self.dent_pos = [0.0, 0.0];
        self.stretch = [0.0, 0.0];
        self.stretch_v = [0.0, 0.0];
        self.stretch_target = [0.0, 0.0];
        self.bow = [0.0, 0.0];
        self.bow_v = [0.0, 0.0];
        self.bow_target = [0.0, 0.0];
        self.bow_pos_v = 0.0;
        self.grab_angle = 0.0;
        self.knead = 0.0;
        self.knead_v = 0.0;
        self.angle = 0.0;
        self.ang_vel = 0.0;
        self.happy_timer = 0.0;
    }

    fn reset_pose(&mut self) {
        self.vel = [0.0, 0.0];
        self.angle = 0.0;
        self.ang_vel = 0.0;
        self.pressing = false;
        self.dragging = false;
        self.exit_ready = false;
        self.settle_timer = 0.0;
        self.pointer_vel = [0.0, 0.0];
        self.hover_tracking = false;
        self.clear_springs();
        self.clear_trails();
    }

    fn enter_rest(&mut self) {
        self.phase = Phase::Resting;
        self.reset_pose();
        self.pose = 0.0;
        self.pose_v = 0.0;
        self.tuck = 0.0;
        self.tuck_v = 0.0;
        self.pos = self.dock_rest();
        self.grounded = false;
        self.sleeping = true;
        self.exit_ready = false;
    }

    /// Start the playful rise from the bottom-right dock.
    pub fn begin_rise(&mut self, now: Instant) {
        self.phase = Phase::Rising;
        self.reset_pose();
        self.pose = 0.0;
        self.pose_v = 0.0;
        self.tuck = 0.0;
        self.tuck_v = 0.0;
        self.pos = self.dock_rest();
        // Arrives slightly squashed, like a soft pat being nudged up.
        self.squash = 0.14;
        self.squash_v = -0.6;
        self.grounded = false;
        self.sleeping = false;
        self.last_update = now;
        self.emit_sound(SoundKind::Squish, 0.32);
    }

    /// Wake from the persistent resting nook. Returns true if a wake began.
    pub fn wake(&mut self, now: Instant) -> bool {
        if self.phase != Phase::Resting {
            return false;
        }
        self.begin_rise(now);
        true
    }

    fn sync_rise_pose(&mut self) {
        let a = self.dock_active();
        let r = self.dock_rest();
        self.pos = [r[0] + (a[0] - r[0]) * self.pose, r[1] + (a[1] - r[1]) * self.pose];
        self.angle = RISE_TILT * (1.0 - self.pose);
    }

    fn sync_tuck_pose(&mut self) {
        let r = self.dock_rest();
        self.pos = [
            self.tuck_from[0] + (r[0] - self.tuck_from[0]) * self.tuck,
            self.tuck_from[1] + (r[1] - self.tuck_from[1]) * self.tuck,
        ];
        self.angle = self.tuck_from_angle * (1.0 - self.tuck);
    }

    /// Tuck the butter away. `TuckReason::Exit` makes it slide out and mark
    /// `exit_ready` (used by on-demand dismiss); `TuckReason::Rest` parks it in
    /// the persistent resting nook.
    pub fn tuck(&mut self, reason: TuckReason, now: Instant) -> bool {
        if self.phase == Phase::Resting || self.phase == Phase::Tucking || self.exit_ready {
            return false;
        }
        self.phase = Phase::Tucking;
        self.tuck_reason = reason;
        self.tuck = 0.0;
        self.tuck_v = 0.0;
        self.tuck_from = self.pos;
        self.pose = 0.0;
        self.pose_v = 0.0;
        self.tuck_from_angle = self.angle;
        self.pressing = false;
        self.dragging = false;
        self.grounded = false;
        self.sleeping = false;
        self.exit_ready = false;
        self.settle_timer = 0.0;
        self.happy_timer = 0.0;
        self.dent_target = [0.0, 0.0];
        self.stretch_target = [0.0, 0.0];
        self.bow_target = [0.0, 0.0];
        self.hover_tracking = false;
        self.pointer_vel = [0.0, 0.0];
        self.last_update = now;
        self.emit_sound(SoundKind::Squish, 0.28);
        true
    }

    /// Jump straight to resting (used for defensive resets and tests).
    pub fn force_rest(&mut self) {
        self.enter_rest();
    }

    // ---------------------------------------------------------------------
    // Simulation step
    // ---------------------------------------------------------------------

    /// Advance the simulation to `now`. Safe to call at any event rate; sub-
    /// steps are fixed for stability and the whole call is a no-op while idle.
    pub fn advance(&mut self, now: Instant) {
        if !self.is_configured() {
            self.last_update = now;
            return;
        }
        let delta = now.saturating_duration_since(self.last_update).as_secs_f64();
        self.last_update = now;
        if delta <= 0.0 || !self.is_animating() {
            return;
        }
        let mut dt = delta.min(0.10);
        while dt > 1e-9 {
            let step_dt = dt.min(SUBSTEP);
            self.step(step_dt);
            dt -= step_dt;
            if !self.is_animating() {
                break;
            }
        }
    }

    fn step(&mut self, dt: f64) {
        self.age_trails(dt);
        match self.phase {
            Phase::Resting => {}
            Phase::Rising => self.step_rising(dt),
            Phase::Tucking => self.step_tucking(dt),
            Phase::Active => self.step_active(dt),
        }
    }

    fn step_rising(&mut self, dt: f64) {
        spring(&mut self.pose, &mut self.pose_v, 1.0, K_RISE, C_RISE, dt);
        self.shape_to_rest(dt);
        self.clamp_shapes();
        self.sync_rise_pose();
        if (self.pose - 1.0).abs() < 0.004 && self.pose_v.abs() < 0.045 {
            self.phase = Phase::Active;
            self.pose = 1.0;
            self.pose_v = 0.0;
            self.tuck = 0.0;
            self.tuck_v = 0.0;
            self.pos = self.dock_active();
            self.angle = 0.0;
            self.ang_vel = 0.0;
            self.vel = [0.0, 0.0];
            self.grounded = true;
            self.sleeping = false;
            self.settle_timer = 0.0;
            // Keep any remaining squash wobble alive in Active.
            let (ex, ey) = self.screen_extents();
            if self.grounded {
                self.pos[1] = self.floor_y() - ey;
            }
            self.pos[0] = self.pos[0].clamp(ex, (self.screen_w - ex).max(ex));
        }
    }

    fn step_tucking(&mut self, dt: f64) {
        spring(&mut self.tuck, &mut self.tuck_v, 1.0, K_TUCK, C_TUCK, dt);
        self.shape_to_rest(dt);
        self.clamp_shapes();
        self.sync_tuck_pose();
        if (self.tuck - 1.0).abs() < 0.003 && self.tuck_v.abs() < 0.04 {
            self.tuck = 1.0;
            self.tuck_v = 0.0;
            self.pos = self.dock_rest();
            self.angle = 0.0;
            if self.tuck_reason == TuckReason::Exit {
                self.exit_ready = true;
            } else {
                self.enter_rest();
            }
        }
    }

    fn shape_to_rest(&mut self, dt: f64) {
        spring(&mut self.squash, &mut self.squash_v, 0.0, K_SQUASH, C_SQUASH, dt);
        spring(&mut self.shear, &mut self.shear_v, 0.0, K_SHEAR, C_SHEAR, dt);
        spring(&mut self.bend, &mut self.bend_v, 0.0, K_BEND, C_BEND, dt);
        for i in 0..2 {
            spring(&mut self.dent[i], &mut self.dent_v[i], 0.0, K_DENT, C_DENT, dt);
            spring(&mut self.stretch[i], &mut self.stretch_v[i], 0.0, K_STRETCH, C_STRETCH, dt);
            spring(&mut self.bow[i], &mut self.bow_v[i], 0.0, K_BOW, C_BOW, dt);
        }
        spring(&mut self.knead, &mut self.knead_v, 0.0, K_KNEAD, C_KNEAD, dt);
    }

    fn step_active(&mut self, dt: f64) {
        self.happy_timer = (self.happy_timer - dt).max(0.0);
        self.swipe_cooldown = (self.swipe_cooldown - dt).max(0.0);
        self.post_release_cd = (self.post_release_cd - dt).max(0.0);

        if self.pressing && self.dragging {
            self.step_drag(dt);
        } else {
            self.step_free(dt);
        }
        self.step_shape(dt);
        self.clamp_shapes();

        if self.pressing || self.happy_timer > 0.0 {
            self.settle_timer = 0.0;
            return;
        }
        let calm = self.grounded
            && self.vel[0].abs() < 3.0
            && self.vel[1].abs() < 3.0
            && self.ang_vel.abs() < 0.025
            && self.angle.abs() < 0.010
            && self.squash.abs() < 0.004
            && self.squash_v.abs() < 0.035
            && self.shear.abs() < 0.004
            && self.shear_v.abs() < 0.035
            && self.bend.abs() < 0.004
            && self.bend_v.abs() < 0.035
            && norm(self.dent) < 0.08
            && norm(self.dent_v) < 0.8
            && norm(self.stretch) < 0.12
            && norm(self.stretch_v) < 0.9
            && norm(self.bow) < 0.12
            && norm(self.bow_v) < 0.9
            && self.knead.abs() < 0.006
            && self.knead_v.abs() < 0.04
            && self.trail_count() == 0;
        if calm {
            self.settle_timer += dt;
            if self.settle_timer >= SETTLE_HOLD {
                self.snap_to_sleep();
            }
        } else {
            self.settle_timer = 0.0;
        }
    }

    fn step_free(&mut self, dt: f64) {
        let floor = self.floor_y();
        if self.grounded {
            if self.vel[1] < -1.0 {
                self.grounded = false;
            } else {
                self.vel[1] = 0.0;
            }
        }
        if self.grounded {
            self.vel[0] *= (-GROUND_FRICTION * dt).exp();
            if self.vel[0].abs() < GROUND_STOP {
                self.vel[0] = 0.0;
            }
            let a = -K_ANGLE_GROUND * self.angle - C_ANGLE_GROUND * self.ang_vel;
            self.ang_vel += a * dt;
            self.angle += self.ang_vel * dt;
            self.ang_vel *= (-0.8 * dt).exp();
            self.pos[0] += self.vel[0] * dt;
            self.resolve_grounded_contacts();
        } else {
            self.vel[1] += GRAVITY * dt;
            self.vel[0] *= (-AIR_DRAG * dt).exp();
            self.vel[1] *= (-AIR_DRAG * 0.45 * dt).exp();
            self.ang_vel *= (-ANG_AIR_DRAG * dt).exp();
            self.pos[0] += self.vel[0] * dt;
            self.pos[1] += self.vel[1] * dt;
            self.angle += self.ang_vel * dt;
            if self.angle.abs() > 24.0 {
                self.angle = wrap_pi(self.angle);
            }
            self.resolve_air_contacts(floor);
        }
    }

    fn resolve_grounded_contacts(&mut self) {
        let (ex, ey) = self.screen_extents();
        let floor = self.floor_y();
        self.pos[1] = floor - ey;
        self.pos[0] = self.pos[0].clamp(ex.min(self.screen_w * 0.5), (self.screen_w - ex).max(self.screen_w * 0.5));
        let min_x = ex;
        let max_x = (self.screen_w - ex).max(min_x);
        if self.pos[0] < min_x {
            self.pos[0] = min_x;
            if self.vel[0] < 0.0 {
                let impact = -self.vel[0];
                self.vel[0] = impact * WALL_REST;
                if impact > WALL_BOUNCE_MIN {
                    self.squash_v -= (impact * 0.0058).min(4.5);
                    self.emit_sound(SoundKind::Impact, ((0.2 + impact / 1500.0).min(0.8)) as f32);
                }
            }
        } else if self.pos[0] > max_x {
            self.pos[0] = max_x;
            if self.vel[0] > 0.0 {
                let impact = self.vel[0];
                self.vel[0] = -impact * WALL_REST;
                if impact > WALL_BOUNCE_MIN {
                    self.squash_v -= (impact * 0.0058).min(4.5);
                    self.emit_sound(SoundKind::Impact, ((0.2 + impact / 1500.0).min(0.8)) as f32);
                }
            }
        }
        // Keep the center from ever peeking above the ceiling on tiny screens.
        if self.pos[1] - ey < 0.0 {
            self.pos[1] = ey;
        }
    }

    fn resolve_air_contacts(&mut self, floor: f64) {
        let (ex, ey) = self.screen_extents();
        let (ex, ey) = (ex.max(1.0), ey.max(1.0));

        // Left / right.
        if self.pos[0] - ex < 0.0 {
            self.pos[0] = ex;
            if self.vel[0] < 0.0 {
                let impact = -self.vel[0];
                self.vel[0] = impact * WALL_REST;
                if impact > WALL_BOUNCE_MIN {
                    self.squash_v -= (impact * 0.0058).min(4.5);
                    self.ang_vel += (self.vel[1] * 0.0012).clamp(-2.5, 2.5);
                    self.ang_vel = self.ang_vel.clamp(-6.5, 6.5);
                    self.emit_sound(SoundKind::Impact, ((0.22 + impact / 1700.0).min(0.85)) as f32);
                }
            }
        } else if self.pos[0] + ex > self.screen_w {
            self.pos[0] = self.screen_w - ex;
            if self.vel[0] > 0.0 {
                let impact = self.vel[0];
                self.vel[0] = -impact * WALL_REST;
                if impact > WALL_BOUNCE_MIN {
                    self.squash_v -= (impact * 0.0058).min(4.5);
                    self.ang_vel -= (self.vel[1] * 0.0012).clamp(-2.5, 2.5);
                    self.ang_vel = self.ang_vel.clamp(-6.5, 6.5);
                    self.emit_sound(SoundKind::Impact, ((0.22 + impact / 1700.0).min(0.85)) as f32);
                }
            }
        }

        // Ceiling.
        if self.pos[1] - ey < 0.0 {
            self.pos[1] = ey;
            if self.vel[1] < 0.0 {
                let impact = -self.vel[1];
                self.vel[1] = impact * CEIL_REST;
                if impact > WALL_BOUNCE_MIN {
                    self.squash_v += (impact * 0.0045).min(3.5);
                    self.emit_sound(SoundKind::Impact, ((0.2 + impact / 1600.0).min(0.75)) as f32);
                }
            }
        }

        // Floor.
        if self.pos[1] + ey >= floor {
            self.pos[1] = floor - ey;
            if self.vel[1] > 0.0 {
                let impact = self.vel[1];
                if impact > FLOOR_BOUNCE_MIN {
                    self.vel[1] = -impact * FLOOR_REST;
                    self.grounded = false;
                    self.squash_v += (impact * 0.0058).min(4.8);
                    self.shear_v += (self.vel[0] * 0.0040).clamp(-2.4, 2.4);
                    self.bend_v += (self.vel[0] * 0.0030).clamp(-2.4, 2.4);
                    self.bow_target = [0.0, 0.0];
                    self.bow_pos_v = 0.0;
                    self.bow_v[0] += (self.vel[0] * 0.040).clamp(-65.0, 65.0);
                    self.bow_v[1] += (impact * 0.010).clamp(0.0, 22.0);
                    self.ang_vel += (-self.vel[0] * 0.0012).clamp(-1.8, 1.8);
                    self.ang_vel = self.ang_vel.clamp(-6.5, 6.5);
                    self.emit_sound(SoundKind::Impact, (impact / 1100.0).clamp(0.16, 0.95) as f32);
                } else {
                    self.vel[1] = 0.0;
                    self.grounded = true;
                    self.angle = wrap_pi(self.angle);
                }
            } else if self.vel[1].abs() < 8.0 {
                self.vel[1] = 0.0;
                if !self.grounded {
                    self.grounded = true;
                    self.angle = wrap_pi(self.angle);
                }
            }
        }
    }

    fn step_drag(&mut self, dt: f64) {
        let anchor_rot = rotate(self.anchor_local, self.angle);
        let target = [
            self.pointer_world[0] - anchor_rot[0],
            self.pointer_world[1] - anchor_rot[1],
        ];
        let ax = (target[0] - self.pos[0]) * K_DRAG - self.vel[0] * C_DRAG;
        let ay = (target[1] - self.pos[1]) * K_DRAG - self.vel[1] * C_DRAG;
        self.vel[0] = (self.vel[0] + ax * dt).clamp(-MAX_SPEED * 1.4, MAX_SPEED * 1.4);
        self.vel[1] = (self.vel[1] + ay * dt).clamp(-MAX_SPEED * 1.4, MAX_SPEED * 1.4);
        self.pos[0] += self.vel[0] * dt;
        self.pos[1] += self.vel[1] * dt;

        // Holding keeps the stick's orientation exactly as it was when grabbed:
        // no automatic uprighting, no torque twist. Spin is quickly damped and
        // the tilt is frozen at `grab_angle` for the whole drag.
        self.ang_vel *= (-16.0 * dt).exp();
        if self.ang_vel.abs() < 0.02 {
            self.ang_vel = 0.0;
        }
        self.angle = self.grab_angle;
        let lag = [target[0] - self.pos[0], target[1] - self.pos[1]];

        // Keep the stick itself inside the monitor, so pulling against an edge
        // stretches it like taffy while the trailing side stays planted.
        let (ex, ey) = self.screen_extents();
        let floor = self.floor_y();
        let min_x = ex;
        let max_x = (self.screen_w - ex).max(min_x);
        let min_y = ey;
        let max_y = (floor - ey).max(min_y);
        if self.pos[0] < min_x {
            self.pos[0] = min_x;
            if self.vel[0] < 0.0 {
                self.vel[0] = 0.0;
            }
        } else if self.pos[0] > max_x {
            self.pos[0] = max_x;
            if self.vel[0] > 0.0 {
                self.vel[0] = 0.0;
            }
        }
        if self.pos[1] < min_y {
            self.pos[1] = min_y;
            if self.vel[1] < 0.0 {
                self.vel[1] = 0.0;
            }
        } else if self.pos[1] > max_y {
            self.pos[1] = max_y;
            if self.vel[1] > 0.0 {
                self.vel[1] = 0.0;
            }
        }

        // Lag between the pointer's target and the stick's mass centre drives
        // directional stretch, a local bow around the grip height, and the
        // thumb-like dent at the grabbed point. This is what makes a drag feel
        // like kneading soft butter instead of rigidly moving a sprite.
        let lag_local = rotate(lag, -self.angle);
        let pull_target = [lag_local[0] * 0.28, lag_local[1] * 0.28];
        self.stretch_target = clamp_vec(pull_target, MAX_DRAG_STRETCH);
        self.bow_target = clamp_vec([lag_local[0] * 0.25, lag_local[1] * 0.25], MAX_BOW);

        let (hw, hh) = self.skin.dims();
        let uv = clamp_vec([self.anchor_local[0] / hw, self.anchor_local[1] / hh], 0.86);
        self.dent_pos = uv;
        self.bow_pos_v = (self.anchor_local[1] / hh).clamp(-0.88, 0.88);
        let inward = {
            let n = normalize(self.anchor_local);
            if norm(self.anchor_local) > 6.0 {
                [-n[0], -n[1]]
            } else {
                [0.0, 0.0]
            }
        };
        self.dent_target = [inward[0] * 11.0, inward[1] * 11.0];
        self.grounded = false;
        self.emit_butter_trail(dt);
    }

    fn step_shape(&mut self, dt: f64) {
        spring(&mut self.squash, &mut self.squash_v, 0.0, K_SQUASH, C_SQUASH, dt);
        spring(&mut self.shear, &mut self.shear_v, 0.0, K_SHEAR, C_SHEAR, dt);
        spring(&mut self.bend, &mut self.bend_v, 0.0, K_BEND, C_BEND, dt);
        for i in 0..2 {
            let dtar = if self.pressing { self.dent_target[i] } else { 0.0 };
            let star = if self.pressing && self.dragging { self.stretch_target[i] } else { 0.0 };
            let btar = if self.pressing && self.dragging { self.bow_target[i] } else { 0.0 };
            spring(&mut self.dent[i], &mut self.dent_v[i], dtar, K_DENT, C_DENT, dt);
            spring(&mut self.stretch[i], &mut self.stretch_v[i], star, K_STRETCH, C_STRETCH, dt);
            spring(&mut self.bow[i], &mut self.bow_v[i], btar, K_BOW, C_BOW, dt);
        }
        let knead_target = if self.pressing { 1.0 } else { 0.0 };
        spring(&mut self.knead, &mut self.knead_v, knead_target, K_KNEAD, C_KNEAD, dt);
    }

    fn clamp_shapes(&mut self) {
        clamp_scalar(&mut self.squash, &mut self.squash_v, -0.32, 0.38);
        clamp_scalar(&mut self.shear, &mut self.shear_v, -0.68, 0.68);
        clamp_scalar(&mut self.bend, &mut self.bend_v, -0.48, 0.48);
        let dent = clamp_vec(self.dent, 22.0);
        if (dent[0] - self.dent[0]).abs() > 1e-9 || (dent[1] - self.dent[1]).abs() > 1e-9 {
            let n = normalize(self.dent);
            self.dent = dent;
            let dot = self.dent_v[0] * n[0] + self.dent_v[1] * n[1];
            if dot > 0.0 {
                self.dent_v[0] -= n[0] * dot;
                self.dent_v[1] -= n[1] * dot;
            }
        }
        let stretch = clamp_vec(self.stretch, 58.0);
        if (stretch[0] - self.stretch[0]).abs() > 1e-9 || (stretch[1] - self.stretch[1]).abs() > 1e-9 {
            let n = normalize(self.stretch);
            self.stretch = stretch;
            let dot = self.stretch_v[0] * n[0] + self.stretch_v[1] * n[1];
            if dot > 0.0 {
                self.stretch_v[0] -= n[0] * dot;
                self.stretch_v[1] -= n[1] * dot;
            }
        }
        let bow = clamp_vec(self.bow, MAX_BOW);
        if (bow[0] - self.bow[0]).abs() > 1e-9 || (bow[1] - self.bow[1]).abs() > 1e-9 {
            let n = normalize(self.bow);
            self.bow = bow;
            let dot = self.bow_v[0] * n[0] + self.bow_v[1] * n[1];
            if dot > 0.0 {
                self.bow_v[0] -= n[0] * dot;
                self.bow_v[1] -= n[1] * dot;
            }
        }
        clamp_scalar(&mut self.knead, &mut self.knead_v, 0.0, 1.25);
    }

    fn snap_to_sleep(&mut self) {
        self.clear_springs();
        self.vel = [0.0, 0.0];
        self.ang_vel = 0.0;
        self.angle = 0.0;
        self.dent_target = [0.0, 0.0];
        self.stretch_target = [0.0, 0.0];
        self.bow_target = [0.0, 0.0];
        self.pressing = false;
        self.dragging = false;
        self.settle_timer = 0.0;
        self.happy_timer = 0.0;
        let (ex, ey) = self.screen_extents();
        let floor = self.floor_y();
        self.pos[0] = self.pos[0].clamp(ex, (self.screen_w - ex).max(ex));
        self.pos[1] = floor - ey;
        self.grounded = true;
        self.sleeping = true;
    }

    // ---------------------------------------------------------------------
    // Input methods (the frontend must call `advance(now)` before these)
    // ---------------------------------------------------------------------

    /// True if the point (monitor logical pixels) is inside the deformed pat.
    pub fn contains_world(&self, world_pos: [f64; 2]) -> bool {
        let local = rotate(
            [world_pos[0] - self.pos[0], world_pos[1] - self.pos[1]],
            -self.angle,
        );
        let mut poly = [[0.0; 2]; CONTOUR_POINTS];
        self.contour_local(&mut poly);
        point_in_polygon(local, &poly)
    }

    /// True if the point is inside the silhouette or within `margin` logical
    /// pixels of it (Euclidean distance to the deformed outline). Used for the
    /// forgiving "almost touching" grab/poke area.
    pub fn contains_world_margin(&self, world_pos: [f64; 2], margin: f64) -> bool {
        if self.contains_world(world_pos) {
            return true;
        }
        if margin <= 0.0 {
            return false;
        }
        let p = rotate(
            [world_pos[0] - self.pos[0], world_pos[1] - self.pos[1]],
            -self.angle,
        );
        let mut poly = [[0.0; 2]; CONTOUR_POINTS];
        self.contour_local(&mut poly);
        let m2 = margin * margin;
        for i in 0..CONTOUR_POINTS {
            let a = poly[i];
            let b = poly[(i + 1) % CONTOUR_POINTS];
            if dist_point_segment_sq(p, a, b) <= m2 {
                return true;
            }
        }
        false
    }

    /// Left button pressed at `world_pos`.
    ///
    /// - Persistent resting butter wakes instead of being poked immediately.
    /// - Pressing a rising butter finishes its entrance so input never feels lost.
    pub fn try_press(&mut self, world_pos: [f64; 2], now: Instant) -> bool {
        if self.phase == Phase::Resting {
            self.wake(now);
            return false;
        }
        if self.phase == Phase::Tucking {
            return false;
        }
        if self.phase == Phase::Rising {
            if self.pose < 0.28 {
                return false;
            }
            // Snap the entrance to active at its current visual position.
            self.phase = Phase::Active;
            self.pose = 1.0;
            self.pose_v = 0.0;
            self.grounded = false;
            self.sleeping = false;
            self.settle_timer = 0.0;
        }
        if !self.contains_world_margin(world_pos, self.hit_margin) {
            return false;
        }

        // Catching: pressing an airborne stick grabs it immediately instead of
        // waiting for 4.5 px of drag. Its momentum is arrested by the drag
        // spring while the pointer holds it; releasing without moving drops it
        // gently, moving throws it again.
        let catching = !self.grounded;
        self.sleeping = false;
        self.settle_timer = 0.0;
        self.happy_timer = 0.0;
        self.pressing = true;
        self.dragging = catching;
        if catching {
            self.vel[0] *= 0.12;
            self.vel[1] *= 0.12;
            self.ang_vel *= 0.20;
            self.ang_vel = self.ang_vel.clamp(-2.0, 2.0);
        }
        self.press_start_world = world_pos;
        self.pointer_world = world_pos;
        self.pointer_vel = [0.0, 0.0];
        self.last_sample_world = world_pos;
        self.last_sample_time = now;
        self.hover_tracking = false;
        self.grab_angle = self.angle;

        let (hw, hh) = self.skin.dims();
        let local = rotate(
            [world_pos[0] - self.pos[0], world_pos[1] - self.pos[1]],
            -self.angle,
        );
        self.anchor_local = local;
        let uv_raw = [local[0] / hw, local[1] / hh];
        let r = (uv_raw[0] * uv_raw[0] + uv_raw[1] * uv_raw[1]).sqrt();

        // Inward normal of the rounded silhouette in local pixel space.
        let n = if r > 0.10 {
            let g = [uv_raw[0] / hw, uv_raw[1] / hh];
            let ng = normalize(g);
            [-ng[0], -ng[1]]
        } else {
            [0.0, 1.0]
        };
        let local_weight = smoothstep(0.18, 0.72, r.min(1.0));
        let depth = match self.skin {
            Skin::Classic => 20.0,
            Skin::Minimal => 16.0,
            Skin::Melty => 23.0,
        };
        // Even a central press carves a real indentation: the `knead` spring
        // pinches the surrounding surface inward (see `deform_base`), while the
        // directional dent is strongest near an edge where the outline caves in.
        let depth = depth * (0.34 + 0.66 * local_weight);
        self.dent_pos = clamp_vec(uv_raw, 0.86);
        self.dent_target = [n[0] * depth, n[1] * depth];
        self.dent_v[0] += self.dent_target[0] * 5.5;
        self.dent_v[1] += self.dent_target[1] * 5.5;
        self.bow_pos_v = (uv_raw[1]).clamp(-0.88, 0.88);
        self.knead_v += 4.5;

        // Pressing also excites the secondary jelly modes: the block bows,
        // shears and bends a little before the thumb print settles in place.
        let lateral = uv_raw[0].clamp(-1.0, 1.0);
        let vertical = uv_raw[1].clamp(-1.0, 1.0);
        let press_strength = 0.85 + 0.35 * local_weight;
        self.squash_v += press_strength * (2.5 * n[1] + 0.45);
        self.shear_v += press_strength * (-1.35 * n[0] + 1.1 * lateral);
        self.bend_v += press_strength * (1.25 * lateral - 0.5 * n[0]);
        self.bow_v[0] += 55.0 * (lateral + 0.30 * if vertical <= 0.0 { 1.0 } else { -1.0 });
        self.bow_v[1] += 48.0 * (vertical + 0.18);
        self.ang_vel += (n[0] * 0.35).clamp(-0.5, 0.5);

        self.emit_sound(SoundKind::Squish, (0.55 + 0.40 * local_weight) as f32);
        true
    }

    /// Pointer motion. Handles both held-drag input and (when `allow_swipe` is
    /// true) hover swipes. Returns true if a hover swipe hit was applied.
    pub fn pointer_move(&mut self, world_pos: [f64; 2], now: Instant, allow_swipe: bool) -> bool {
        if self.pressing {
            self.drag_to(world_pos, now);
            return false;
        }
        if allow_swipe {
            self.hover_move(world_pos, now)
        } else {
            self.hover_tracking = false;
            false
        }
    }

    fn drag_to(&mut self, world_pos: [f64; 2], now: Instant) {
        self.record_pointer_sample(world_pos, now);
        self.pointer_world = world_pos;
        if !self.dragging {
            let dx = world_pos[0] - self.press_start_world[0];
            let dy = world_pos[1] - self.press_start_world[1];
            if (dx * dx + dy * dy).sqrt() > 4.5 {
                self.dragging = true;
                // Latch whatever orientation the stick has at grab time.
                self.grab_angle = self.angle;
                self.grounded = false;
                self.happy_timer = 0.0;
                self.settle_timer = 0.0;
                self.swipe_cooldown = 0.25;
                self.emit_sound(SoundKind::Stretch, 0.42);
            }
        }
    }

    fn record_pointer_sample(&mut self, world_pos: [f64; 2], now: Instant) {
        let dt = now.saturating_duration_since(self.last_sample_time).as_secs_f64();
        let raw = [
            (world_pos[0] - self.last_sample_world[0]) / dt.max(0.001),
            (world_pos[1] - self.last_sample_world[1]) / dt.max(0.001),
        ];
        let raw = clamp_vec(raw, 4200.0);
        if dt > 0.12 {
            self.pointer_vel = raw;
        } else {
            self.pointer_vel[0] = self.pointer_vel[0] * 0.45 + raw[0] * 0.55;
            self.pointer_vel[1] = self.pointer_vel[1] * 0.45 + raw[1] * 0.55;
        }
        self.pointer_vel = clamp_vec(self.pointer_vel, 3600.0);
        self.last_sample_world = world_pos;
        self.last_sample_time = now;
    }

    /// Left button released. Performs the throw if the butter was dragged.
    pub fn try_release(&mut self, world_pos: [f64; 2], now: Instant) -> bool {
        if !self.pressing {
            return false;
        }
        self.pointer_world = world_pos;
        let still_fresh = now.saturating_duration_since(self.last_sample_time).as_secs_f64() < 0.09;
        let pvel = if still_fresh { self.pointer_vel } else { [0.0, 0.0] };
        let speed = norm(pvel);

        if self.dragging {
            if speed > 45.0 {
                let scale = (MAX_SPEED / speed).min(1.0);
                self.vel = [pvel[0] * scale, pvel[1] * scale];
                let anchor_rot = rotate(self.anchor_local, self.angle);
                // Free rotation is normal once it leaves the hand: an off-centre
                // flick gives the usual spin, while the held tilt only persists
                // for as long as it is actually being held.
                let spin = (anchor_rot[0] * pvel[1] - anchor_rot[1] * pvel[0]) * 0.00035;
                self.ang_vel = spin.clamp(-3.0, 3.0);
            }
            // If the pointer stopped before release, keep the small spring
            // velocity and simply let the butter drop.
            self.grounded = false;
            self.happy_timer = if speed < 220.0 { 0.45 } else { 0.0 };
            self.swipe_cooldown = 0.22;
            self.post_release_cd = 0.16;
            self.settle_timer = 0.0;
            // A little rebound jiggle as the stored pull energy snaps back.
            let (ex, ey) = self.skin.dims();
            let lateral = (self.anchor_local[0] / ex).clamp(-1.0, 1.0);
            self.squash_v += 1.6;
            self.shear_v += 2.0 * lateral + (pvel[0] * 0.0016).clamp(-1.6, 1.6);
            self.bend_v += 1.2 * lateral;
            self.bow_v[0] += 32.0 * lateral;
            let _ = ey;
            self.emit_sound(SoundKind::Stretch, 0.26);
        } else {
            // A tap/poke: let the dent rebound and give the whole block a
            // proper jelly wobble (shear, bend, bow, squash all ringing together).
            let (ex, ey) = self.skin.dims();
            let lateral = (self.anchor_local[0] / ex).clamp(-1.0, 1.0);
            let vertical = (self.anchor_local[1] / ey).clamp(-1.0, 1.0);
            let tip = if vertical <= 0.0 { 1.0 } else { -1.0 };
            let kick = (0.75 * lateral + 0.72 * tip).clamp(-1.0, 1.0);
            self.bow_pos_v = vertical.clamp(-0.82, 0.82);
            self.squash_v += 3.2;
            self.shear_v += 7.2 * kick + 2.8 * lateral;
            self.bend_v += 5.0 * kick;
            self.bow_v[0] += 140.0 * kick;
            self.bow_v[1] += 80.0 * tip * (0.40 + 0.35 * vertical.abs());
            self.knead_v += 1.8;
            self.happy_timer = 0.60;
            self.swipe_cooldown = 0.16;
            self.post_release_cd = 0.16;
            self.settle_timer = 0.0;
        }
        self.pressing = false;
        self.dragging = false;
        self.dent_target = [0.0, 0.0];
        self.stretch_target = [0.0, 0.0];
        self.bow_target = [0.0, 0.0];
        self.pointer_vel = [0.0, 0.0];
        true
    }

    /// Drop any ongoing press without throwing (used if a grab is lost).
    pub fn cancel_press(&mut self) {
        self.pressing = false;
        self.dragging = false;
        self.dent_target = [0.0, 0.0];
        self.stretch_target = [0.0, 0.0];
        self.bow_target = [0.0, 0.0];
        self.grounded = false;
        self.pointer_vel = [0.0, 0.0];
    }

    /// Called when the pointer enters our surface. Sets up hover tracking.
    pub fn hover_enter(&mut self, world_pos: [f64; 2], now: Instant) {
        self.hover_tracking = true;
        self.hover_last_world = world_pos;
        self.hover_last_time = now;
        self.hover_vel = [0.0, 0.0];
        self.hover_acc = [0.0, 0.0];
    }

    pub fn hover_leave(&mut self) {
        self.hover_tracking = false;
        self.hover_acc = [0.0, 0.0];
        self.hover_vel = [0.0, 0.0];
    }

    fn hover_move(&mut self, world_pos: [f64; 2], now: Instant) -> bool {
        if self.phase != Phase::Active || self.pressing || self.post_release_cd > 0.0 {
            if self.phase != Phase::Active {
                self.hover_tracking = false;
            }
            return false;
        }
        if !self.hover_tracking {
            self.hover_enter(world_pos, now);
            return false;
        }
        let dt = now.saturating_duration_since(self.hover_last_time).as_secs_f64();
        let delta = [
            world_pos[0] - self.hover_last_world[0],
            world_pos[1] - self.hover_last_world[1],
        ];
        self.hover_last_world = world_pos;
        self.hover_last_time = now;
        if dt <= 0.0 || dt > 0.14 {
            self.hover_vel = [0.0, 0.0];
            self.hover_acc = [0.0, 0.0];
            return false;
        }
        let raw_vel = clamp_vec([delta[0] / dt, delta[1] / dt], 5200.0);
        self.hover_vel[0] = self.hover_vel[0] * 0.35 + raw_vel[0] * 0.65;
        self.hover_vel[1] = self.hover_vel[1] * 0.35 + raw_vel[1] * 0.65;
        let raw_speed = norm(raw_vel);
        let vel_speed = norm(self.hover_vel);
        if raw_speed < HIT_SPEED || vel_speed < HIT_SPEED * 0.75 {
            // Decay stale travel when the cursor slows down.
            self.hover_acc[0] *= 0.5;
            self.hover_acc[1] *= 0.5;
            return false;
        }
        if self.swipe_cooldown > 0.0 {
            return false;
        }
        let dir = normalize(self.hover_vel);
        // Only accumulate travel while moving in a consistent direction.
        let dot = self.hover_acc[0] * dir[0] + self.hover_acc[1] * dir[1];
        if dot < 0.0 {
            self.hover_acc = delta;
        } else {
            self.hover_acc[0] += delta[0];
            self.hover_acc[1] += delta[1];
        }
        let travel = norm(self.hover_acc);
        // Only slap butter that is resting/sliding on the floor. While it is
        // airborne a fast pointer approach is almost always an attempt to catch
        // it, so hover motion must not knock it away.
        if self.grounded && travel >= HIT_MIN_TRAVEL && self.contains_world(world_pos) {
            let hit_vel = [dir[0] * raw_speed.max(vel_speed), dir[1] * raw_speed.max(vel_speed)];
            self.apply_swipe_hit(world_pos, hit_vel);
            self.hover_acc = [0.0, 0.0];
            self.swipe_cooldown = HIT_COOLDOWN;
            return true;
        }
        false
    }

    fn apply_swipe_hit(&mut self, world_pos: [f64; 2], world_vel: [f64; 2]) {
        let speed = norm(world_vel);
        if speed < 1.0 {
            return;
        }
        let dir_w = normalize(world_vel);
        let dir_l = rotate(dir_w, -self.angle);
        let strength = (speed / 1500.0).clamp(0.62, 1.35);
        let impulse = (speed * 0.42 + 150.0).clamp(380.0, 1040.0);

        self.sleeping = false;
        self.settle_timer = 0.0;
        self.happy_timer = 0.0;
        self.grounded = false;
        self.vel[0] += dir_w[0] * impulse;
        self.vel[1] += dir_w[1] * impulse;
        self.stretch_v[0] += dir_l[0] * 250.0 * strength;
        self.stretch_v[1] += dir_l[1] * 250.0 * strength;

        let (hw, hh) = self.skin.dims();
        let local = rotate(
            [world_pos[0] - self.pos[0], world_pos[1] - self.pos[1]],
            -self.angle,
        );
        let uv = clamp_vec([local[0] / hw, local[1] / hh], 0.86);
        self.dent_pos = uv;
        self.dent_target = [0.0, 0.0];
        self.dent_v[0] += dir_l[0] * 300.0 * strength;
        self.dent_v[1] += dir_l[1] * 300.0 * strength;

        let horiz = dir_l[0].abs();
        let vert = dir_l[1].abs();
        self.squash_v += (horiz - vert) * 1.6 * strength + 1.3 * strength;
        self.shear_v += dir_l[0] * 2.8 * strength;
        self.bend_v += dir_l[0] * 2.0 * strength;
        self.bow_pos_v = uv[1].clamp(-0.7, 0.7);
        self.bow_v[0] += dir_l[0] * 62.0 * strength;
        self.bow_v[1] += dir_l[1] * 28.0 * strength;
        let spin = (local[0] * dir_l[1] - local[1] * dir_l[0]) * impulse * 0.000028;
        self.ang_vel = (self.ang_vel + spin.clamp(-2.3, 2.3)).clamp(-6.5, 6.5);
        self.emit_sound(SoundKind::Impact, (0.42 + 0.42 * strength) as f32);
    }

    /// Skin switch (menu, CLI or IPC). Returns false if unchanged.
    pub fn set_skin(&mut self, skin: Skin) -> bool {
        if self.skin == skin {
            return false;
        }
        self.skin = skin;
        let (ex, ey) = self.screen_extents();
        match self.phase {
            Phase::Resting => self.enter_rest(),
            Phase::Rising => self.sync_rise_pose(),
            Phase::Tucking => self.sync_tuck_pose(),
            Phase::Active => {
                let floor = self.floor_y();
                self.pos[0] = self.pos[0].clamp(ex, (self.screen_w - ex).max(ex));
                if self.grounded || self.pos[1] + ey > floor {
                    self.pos[1] = floor - ey;
                    self.grounded = true;
                }
                self.sleeping = false;
                self.settle_timer = 0.0;
                self.squash_v += 0.9;
                if self.happy_timer <= 0.0 {
                    self.happy_timer = 0.45;
                }
            }
        }
        true
    }

    // ---------------------------------------------------------------------
    // Geometry
    // ---------------------------------------------------------------------

    /// Linear basis of the directional stretch tensor for the current state.
    pub fn stretch_basis(&self) -> StretchBasis {
        let (ex, _) = self.skin.dims();
        let mag = norm(self.stretch);
        if mag < 1e-6 {
            return StretchBasis { xx: 1.0, xy: 0.0, yy: 1.0 };
        }
        let ux = self.stretch[0] / mag;
        let uy = self.stretch[1] / mag;
        let eps = (mag / ex * 0.55).clamp(0.0, 0.18);
        let along = 1.0 + eps;
        let perp = 1.0 / (1.0 + eps).sqrt();
        StretchBasis {
            xx: perp + (along - perp) * ux * ux,
            xy: (along - perp) * ux * uy,
            yy: perp + (along - perp) * uy * uy,
        }
    }

    /// Affine part of the deformation (shear/bend, squash, directional stretch).
    fn affine_base(&self, base: [f64; 2], uv: [f64; 2]) -> [f64; 2] {
        let (ex, _ey) = self.skin.dims();
        let sx = 1.0 + self.squash;
        let sy = 1.0 / sx;
        let mut x = base[0];
        let mut y = base[1];
        x += self.shear * (-uv[1]) * ex * 0.32;
        x += self.bend * (uv[1] * uv[1] - 0.38) * ex * 0.30;
        x *= sx;
        y *= sy;
        let sb = self.stretch_basis();
        [sb.xx * x + sb.xy * y, sb.xy * x + sb.yy * y]
    }

    /// Deform one base-space point of the butter stick. `uv` is the point
    /// normalized by the stick's half extents; the thumb dent is centred on
    /// `dent_pos` in that same normalized space.
    pub fn deform_base(&self, base: [f64; 2], uv: [f64; 2]) -> [f64; 2] {
        let (ex, ey) = self.skin.dims();
        let q = self.affine_base(base, uv);

        // The dent centre and the point's affine images.
        let dent_base = [self.dent_pos[0] * ex, self.dent_pos[1] * ey];
        let qc = self.affine_base(dent_base, self.dent_pos);

        let du = uv[0] - self.dent_pos[0];
        let dv = uv[1] - self.dent_pos[1];
        let d2 = du * du + dv * dv;
        let w_in = (-d2 / (2.0 * DENT_SIGMA * DENT_SIGMA)).exp();
        let d = d2.sqrt();
        let ring = (-((d - 0.98) * (d - 0.98)) / (2.0 * 0.36 * 0.36)).exp();

        // Kneading: pull nearby material inward toward the thumb print while
        // pushing a soft ring outward around it (volume has to go somewhere).
        let pinch = 0.38 * self.knead * w_in;
        let ring_push = 0.15 * self.knead * ring;
        let toward = [qc[0] - q[0], qc[1] - q[1]];
        let mut x = q[0] + toward[0] * (pinch - ring_push);
        let mut y = q[1] + toward[1] * (pinch - ring_push);

        // Local bowing around the held height, like bending a soft stick.
        let bow_w = (-((uv[1] - self.bow_pos_v) * (uv[1] - self.bow_pos_v))
            / (2.0 * 0.42 * 0.42))
            .exp();
        x += self.bow[0] * bow_w;
        y += self.bow[1] * bow_w;

        // Directional thumb dent (caves in edges) with a slight bulge ring.
        let w = w_in - 0.22 * ring;
        x += self.dent[0] * w;
        y += self.dent[1] * w;
        [x, y]
    }

    /// Extra displacement beyond the affine part, in deformed local pixels.
    /// Used by the renderer to warp facial features along with the surface.
    pub fn extra_disp_base(&self, base: [f64; 2]) -> [f64; 2] {
        let (ex, ey) = self.skin.dims();
        let uv = [base[0] / ex, base[1] / ey];
        let q = self.affine_base(base, uv);
        let d = self.deform_base(base, uv);
        [d[0] - q[0], d[1] - q[1]]
    }

    /// Map a base-space point (any face corner, highlight path, ...) into
    /// deformed body-local coordinates.
    pub fn map_base_point(&self, base: [f64; 2]) -> [f64; 2] {
        let (ex, ey) = self.skin.dims();
        self.deform_base(base, [base[0] / ex, base[1] / ey])
    }

    /// Deformed silhouette contour in body-local coordinates (unrotated).
    pub fn contour_local(&self, out: &mut [[f64; 2]; CONTOUR_POINTS]) {
        let (ex, ey) = self.skin.dims();
        let mut base = [[0.0; 2]; CONTOUR_POINTS];
        contour_base(self.skin, &mut base);
        for (i, dst) in out.iter_mut().enumerate() {
            let b = base[i];
            *dst = self.deform_base(b, [b[0] / ex, b[1] / ey]);
        }
    }

    /// Deformed contour in monitor coordinates (world space).
    pub fn contour_world(&self, out: &mut [[f64; 2]; CONTOUR_POINTS]) {
        self.contour_local(out);
        for p in out.iter_mut() {
            let r = rotate(*p, self.angle);
            *p = [r[0] + self.pos[0], r[1] + self.pos[1]];
        }
    }

    /// Axis-aligned half extents of the rotated, deformed silhouette.
    pub fn screen_extents(&self) -> (f64, f64) {
        let mut pts = [[0.0; 2]; CONTOUR_POINTS];
        self.contour_local(&mut pts);
        let (s, c) = self.angle.sin_cos();
        let mut ex: f64 = 0.0;
        let mut ey: f64 = 0.0;
        for p in &pts {
            let x = c * p[0] - s * p[1];
            let y = s * p[0] + c * p[1];
            ex = ex.max(x.abs());
            ey = ey.max(y.abs());
        }
        (ex.max(1.0), ey.max(1.0))
    }

    pub fn expression(&self) -> Expression {
        match self.phase {
            Phase::Resting => Expression::Sleeping,
            Phase::Tucking => Expression::Sleeping,
            Phase::Rising => Expression::Surprised,
            Phase::Active => {
                if self.pressing && self.dragging {
                    Expression::Surprised
                } else if self.pressing {
                    Expression::Squeezed
                } else if !self.grounded && norm(self.vel) > 90.0 {
                    Expression::Surprised
                } else if self.happy_timer > 0.0 {
                    Expression::Happy
                } else {
                    Expression::Content
                }
            }
        }
    }

    /// Distance above the floor for shadow scaling (0 = resting on the floor).
    pub fn height_above_floor(&self) -> f64 {
        let (_, ey) = self.screen_extents();
        (self.screen_h - FLOOR_GAP - (self.pos[1] + ey)).max(0.0)
    }

    // ---------------------------------------------------------------------
    // Sound request queue (fixed size, no allocation)
    // ---------------------------------------------------------------------

    fn emit_sound(&mut self, kind: SoundKind, strength: f32) {
        let strength = strength.clamp(0.05, 1.2);
        for ev in self.sounds.iter_mut().flatten() {
            if ev.kind == kind {
                if strength > ev.strength {
                    ev.strength = strength;
                }
                return;
            }
        }
        for slot in self.sounds.iter_mut() {
            if slot.is_none() {
                *slot = Some(SoundEvent { kind, strength });
                return;
            }
        }
    }

    pub fn take_sounds(&mut self) -> [Option<SoundEvent>; MAX_SOUND_EVENTS] {
        std::mem::replace(&mut self.sounds, [None; MAX_SOUND_EVENTS])
    }
}

fn clamp_scalar(x: &mut f64, v: &mut f64, lo: f64, hi: f64) {
    if *x < lo {
        *x = lo;
        if *v < 0.0 {
            *v = 0.0;
        }
    } else if *x > hi {
        *x = hi;
        if *v > 0.0 {
            *v = 0.0;
        }
    }
}

/// Point-in-polygon (even-odd) against the deformed silhouette.
pub fn point_in_polygon(p: [f64; 2], poly: &[[f64; 2]]) -> bool {
    let mut inside = false;
    let n = poly.len();
    let mut j = n - 1;
    for i in 0..n {
        let a = poly[i];
        let b = poly[j];
        if (a[1] > p[1]) != (b[1] > p[1]) {
            let x = (b[0] - a[0]) * (p[1] - a[1]) / (b[1] - a[1]) + a[0];
            if p[0] < x {
                inside = !inside;
            }
        }
        j = i;
    }
    inside
}

fn dist_point_segment_sq(p: [f64; 2], a: [f64; 2], b: [f64; 2]) -> f64 {
    let ab = [b[0] - a[0], b[1] - a[1]];
    let ap = [p[0] - a[0], p[1] - a[1]];
    let len2 = ab[0] * ab[0] + ab[1] * ab[1];
    let t = if len2 > 1e-12 {
        ((ap[0] * ab[0] + ap[1] * ab[1]) / len2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let dx = p[0] - (a[0] + ab[0] * t);
    let dy = p[1] - (a[1] + ab[1] * t);
    dx * dx + dy * dy
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    const W: f64 = 2560.0;
    const H: f64 = 1440.0;

    struct Sim {
        world: World,
        base: Instant,
        t: f64,
    }

    impl Sim {
        fn new(mode: Mode, skin: Skin, awake: bool) -> Self {
            let base = Instant::now();
            let mut world = World::new(mode, skin, base);
            world.configure_screen(W, H, base, awake);
            Self { world, base, t: 0.0 }
        }

        fn now(&self) -> Instant {
            self.base + Duration::from_secs_f64(self.t)
        }

        fn step(&mut self, dt: f64) {
            self.t += dt;
            self.world.advance(self.now());
        }

        fn run(&mut self, secs: f64) {
            let steps = (secs / (1.0 / 120.0)).ceil() as usize;
            for _ in 0..steps {
                self.step(1.0 / 120.0);
            }
        }

        fn run_until_settled(&mut self, max_secs: f64) -> f64 {
            let steps = (max_secs * 120.0) as usize;
            for i in 0..steps {
                self.step(1.0 / 120.0);
                if !self.world.is_animating() {
                    return (i + 1) as f64 / 120.0;
                }
            }
            f64::INFINITY
        }

        fn assert_sane(&self) {
            let w = &self.world;
            assert!(w.pos[0].is_finite() && w.pos[1].is_finite(), "non-finite pos");
            assert!(w.vel[0].is_finite() && w.vel[1].is_finite(), "non-finite vel");
            assert!(w.angle.is_finite() && w.ang_vel.is_finite(), "non-finite angle");
            assert!(w.squash.is_finite() && w.shear.is_finite() && w.bend.is_finite());
        }

        fn assert_on_screen(&self) {
            let w = &self.world;
            let (ex, ey) = w.screen_extents();
            let floor = w.floor_y();
            assert!(w.pos[0] - ex >= -0.75, "left leak: {} - {}", w.pos[0], ex);
            assert!(w.pos[0] + ex <= w.screen_w + 0.75, "right leak: {} + {} > {}", w.pos[0], ex, w.screen_w);
            assert!(w.pos[1] - ey >= -0.75, "top leak");
            assert!(w.pos[1] + ey <= floor + 0.75, "floor leak: {} + {} > {}", w.pos[1], ey, floor);
        }
    }

    fn press_point(world: &World, dx: f64, dy: f64) -> [f64; 2] {
        [world.pos[0] + dx, world.pos[1] + dy]
    }

    #[test]
    fn on_demand_rises_playfully_and_settles_exactly() {
        let mut sim = Sim::new(Mode::OnDemand, Skin::Classic, true);
        assert_eq!(sim.world.phase, Phase::Rising);
        assert!(sim.world.is_animating());
        assert!((sim.world.pos[1] - sim.world.dock_rest()[1]).abs() < 1e-6);
        let mut saw_overshoot = false;
        for _ in 0..240 {
            sim.step(1.0 / 120.0);
            if sim.world.phase == Phase::Rising && sim.world.pos[1] < sim.world.dock_active()[1] - 1.0 {
                saw_overshoot = true;
            }
        }
        assert!(saw_overshoot, "rise should overshoot a little for playfulness");
        let settle = sim.run_until_settled(5.0);
        assert!(settle.is_finite(), "rise must settle");
        assert_eq!(sim.world.phase, Phase::Active);
        assert!(sim.world.sleeping);
        assert!(!sim.world.is_animating());
        let dock = sim.world.dock_active();
        assert!((sim.world.pos[0] - dock[0]).abs() < 0.01);
        assert!((sim.world.pos[1] - dock[1]).abs() < 0.05);
        assert_eq!(sim.world.vel, [0.0, 0.0]);
        assert_eq!(sim.world.squash, 0.0);
        assert_eq!(sim.world.stretch, [0.0, 0.0]);
        assert_eq!(sim.world.dent, [0.0, 0.0]);
        sim.assert_sane();
        sim.assert_on_screen();
        // Nothing moves after settling, even when time passes.
        let before = (sim.world.pos, sim.world.angle, sim.world.squash);
        sim.run(8.0);
        assert_eq!(before, (sim.world.pos, sim.world.angle, sim.world.squash));
        assert!(sim.world.sleeping);
    }

    #[test]
    fn persistent_rests_without_animating_and_wakes_on_demand() {
        let mut sim = Sim::new(Mode::Persistent, Skin::Melty, false);
        assert_eq!(sim.world.phase, Phase::Resting);
        assert!(!sim.world.is_animating());
        assert!(sim.world.sleeping);
        assert_eq!(sim.world.expression(), Expression::Sleeping);
        let before = sim.world.pos;
        sim.run(3.0);
        assert_eq!(sim.world.pos, before);
        assert!(!sim.world.is_animating());

        let now = sim.now();
        assert!(sim.world.wake(now));
        assert!(!sim.world.wake(now), "second wake while rising is a no-op");
        assert_eq!(sim.world.phase, Phase::Rising);
        assert!(sim.run_until_settled(5.0).is_finite());
        assert_eq!(sim.world.phase, Phase::Active);
        assert!(sim.world.sleeping);

        let now = sim.now();
        assert!(sim.world.tuck(TuckReason::Rest, now));
        assert!(sim.run_until_settled(5.0).is_finite());
        assert_eq!(sim.world.phase, Phase::Resting);
        assert!(!sim.world.is_animating());
        assert_eq!(sim.world.pos, sim.world.dock_rest());
    }

    #[test]
    fn dismiss_tucks_out_and_marks_exit() {
        let mut sim = Sim::new(Mode::OnDemand, Skin::Minimal, true);
        sim.run_until_settled(5.0);
        assert_eq!(sim.world.phase, Phase::Active);
        let now = sim.now();
        assert!(sim.world.tuck(TuckReason::Exit, now));
        assert!(!sim.world.exit_ready);
        assert!(sim.world.is_animating());
        let t = sim.run_until_settled(5.0);
        assert!(t.is_finite());
        assert!(sim.world.exit_ready, "on-demand dismiss must request exit");
        assert!(!sim.world.is_animating());
        assert_eq!(sim.world.phase, Phase::Tucking);
        // It stays parked past the bottom edge.
        assert!(sim.world.pos[1] > sim.world.screen_h);
    }

    #[test]
    fn poke_compresses_locally_and_rebounds_to_rest() {
        let mut sim = Sim::new(Mode::OnDemand, Skin::Classic, true);
        sim.run_until_settled(5.0);
        let start = press_point(&sim.world, -34.0, -16.0);
        let now = sim.now();
        assert!(sim.world.try_press(start, now), "press inside the stick must register");
        assert!(sim.world.pressing);
        assert_eq!(sim.world.expression(), Expression::Squeezed);
        let first_sounds = sim.world.take_sounds();
        assert!(first_sounds.iter().flatten().any(|s| s.kind == SoundKind::Squish));
        for _ in 0..14 {
            sim.step(1.0 / 120.0);
        }
        assert!(norm(sim.world.dent) > 1.0, "dent should be visible under the pointer");
        assert!(sim.world.squash.abs() > 0.01, "press should also squash the whole pat a little");
        let peak_dent = norm(sim.world.dent);
        assert!(peak_dent > 2.0, "poke dent too weak: {peak_dent}");
        // Pressing outside the body must not register (here: after release).
        assert!(sim.world.try_release(start, sim.now()));
        assert!(!sim.world.pressing);
        assert_eq!(sim.world.expression(), Expression::Happy);
        let mut rebound_seen = false;
        let mut max_after_release = 0.0f64;
        for _ in 0..60 {
            sim.step(1.0 / 120.0);
            let d = norm(sim.world.dent);
            max_after_release = max_after_release.max(d);
            if sim.world.stretch[0] != 0.0 || sim.world.squash.abs() > 0.001 {
                rebound_seen = true;
            }
        }
        assert!(max_after_release > 0.3, "dent should spring back smoothly, not snap to zero");
        assert!(rebound_seen, "shape should visibly rebound");
        let t = sim.run_until_settled(6.0);
        assert!(t.is_finite(), "poke must settle");
        assert!(sim.world.sleeping);
        assert_eq!(sim.world.dent, [0.0, 0.0]);
        assert_eq!(sim.world.squash, 0.0);
        assert!((sim.world.pos[1] - sim.world.dock_active()[1]).abs() < 0.05);
        assert!((sim.world.pos[0] - sim.world.dock_active()[0]).abs() < 18.0, "asymmetric poke nudged it sideways: {:?}", sim.world.pos);
        sim.assert_sane();
        sim.assert_on_screen();
    }

    #[test]
    fn kneading_pinches_inward_bows_the_block_and_recovers() {
        let mut sim = Sim::new(Mode::OnDemand, Skin::Classic, true);
        sim.run_until_settled(5.0);
        let start = sim.world.pos; // press right in the middle of the front face
        assert!(sim.world.try_press(start, sim.now()));
        sim.run(0.22);
        assert!(sim.world.pressing);
        assert!(sim.world.knead > 0.5, "center press must engage kneading: {}", sim.world.knead);
        let (ex, ey) = Skin::Classic.dims();
        let dent = sim.world.dent_pos;
        // A point to the right of the dent should be pulled toward it (inward),
        // not merely translated: that is the concave pinch that reads as a dent.
        let nearby = [(dent[0] + 0.22) * ex, dent[1] * ey];
        let ed = sim.world.extra_disp_base(nearby);
        assert!(ed[0] < -1.0, "kneading should pull nearby surface inward: {ed:?}");
        // Volume has to go somewhere: while the centre caves in, the outer rim
        // bulges outward (a soft ring of displaced butter around the thumb).
        let rim = sim.world.extra_disp_base([ex, 0.0]);
        assert!(rim[0] > 0.5, "rim beside a centre press should bulge outward: {rim:?}");
        let _ = ey;

        // Now drag sideways: a visible bow develops around the grip height,
        // together with a persistent thumb dent und kneading.
        let mut p = start;
        for i in 1..=18 {
            let f = i as f64 / 18.0;
            p = [start[0] + 120.0 * f, start[1] - 25.0 * f];
            sim.step(1.0 / 120.0);
            sim.world.pointer_move(p, sim.now(), false);
        }
        assert!(sim.world.dragging);
        assert!(norm(sim.world.bow) > 4.0, "drag should bow the stick: {:?}", sim.world.bow);
        // A centred grip has no directional rim dent; the thumb print comes from
        // the local kneading field, which stays deep while held and moving.
        assert!(sim.world.knead > 0.4, "knead should stay deep while dragging: {}", sim.world.knead);
        sim.assert_sane();

        // Releasing lets dent, bow and knead spring back to exact zero.
        assert!(sim.world.try_release(p, sim.now()));
        let t = sim.run_until_settled(12.0);
        assert!(t.is_finite());
        assert!(sim.world.sleeping);
        assert_eq!(sim.world.bow, [0.0, 0.0]);
        assert_eq!(sim.world.knead, 0.0);
        sim.assert_on_screen();
    }

    #[test]
    fn tap_release_rings_like_jelly_in_several_modes() {
        let mut sim = Sim::new(Mode::OnDemand, Skin::Classic, true);
        sim.run_until_settled(5.0);
        let p = press_point(&sim.world, 8.0, -18.0);
        assert!(sim.world.try_press(p, sim.now()));
        for _ in 0..10 {
            sim.step(1.0 / 120.0);
        }
        assert!(sim.world.try_release(p, sim.now()));
        let (mut max_q, mut max_s, mut max_b, mut max_bow) = (0.0f64, 0.0f64, 0.0f64, 0.0f64);
        let (mut rev_q, mut rev_s, mut rev_b, mut rev_bow) = (0, 0, 0, 0);
        let (mut prev_q, mut prev_s, mut prev_b, mut prev_bow) = (
            sim.world.squash,
            sim.world.shear,
            sim.world.bend,
            sim.world.bow[0],
        );
        let mut t_settle = f64::INFINITY;
        for i in 0..960 {
            sim.step(1.0 / 120.0);
            let w = &sim.world;
            max_q = max_q.max(w.squash.abs());
            max_s = max_s.max(w.shear.abs());
            max_b = max_b.max(w.bend.abs());
            max_bow = max_bow.max(w.bow[0].abs());
            if prev_q * w.squash < 0.0 { rev_q += 1; }
            if prev_s * w.shear < 0.0 { rev_s += 1; }
            if prev_b * w.bend < 0.0 { rev_b += 1; }
            if prev_bow * w.bow[0] < 0.0 { rev_bow += 1; }
            prev_q = w.squash; prev_s = w.shear; prev_b = w.bend; prev_bow = w.bow[0];
            if !w.is_animating() && t_settle.is_infinite() {
                t_settle = (i + 1) as f64 / 120.0;
                break;
            }
        }
        assert!(max_q > 0.06, "squash wobble too weak: {max_q}");
        assert!(max_s > 0.08, "side-to-side shear wobble too weak: {max_s}");
        assert!(max_b > 0.05, "bend wobble too weak: {max_b}");
        assert!(max_bow > 2.0, "bow rebound too weak: {max_bow}");
        assert!(rev_q >= 1 && rev_s >= 1 && rev_b >= 1 && rev_bow >= 1, "expected visible back-and-forth ringing in all modes");
        assert!(t_settle.is_finite() && t_settle < 7.0, "jelly must settle: {t_settle}");
        assert!(sim.world.sleeping);
        sim.assert_on_screen();
    }

    #[test]
    fn drag_stretch_is_bounded_and_not_taffy() {
        let mut sim = Sim::new(Mode::OnDemand, Skin::Classic, true);
        sim.run_until_settled(5.0);
        let start = press_point(&sim.world, -20.0, 0.0);
        assert!(sim.world.try_press(start, sim.now()));
        let mut max_eps: f64 = 0.0;
        let mut max_bow: f64 = 0.0;
        for i in 1..=24 {
            let f = i as f64 / 24.0;
            let p = [start[0] + 320.0 * f, start[1] - 60.0 * f];
            sim.step(1.0 / 120.0);
            sim.world.pointer_move(p, sim.now(), false);
            let sb = sim.world.stretch_basis();
            // Largest principal stretch factor of the directional stretch tensor.
            let mean = 0.5 * (sb.xx + sb.yy);
            let rad = (0.25 * (sb.xx - sb.yy) * (sb.xx - sb.yy) + sb.xy * sb.xy).sqrt();
            max_eps = max_eps.max(mean + rad - 1.0);
            max_bow = max_bow.max(norm(sim.world.bow));
        }
        assert!(max_eps <= 0.19, "stretch should stay subtle: {max_eps}");
        assert!(max_bow <= 22.5, "bow too extreme: {max_bow}");
        assert!(sim.world.try_release([start[0] + 320.0, start[1] - 60.0], sim.now()));
        assert!(sim.run_until_settled(12.0).is_finite());
        sim.assert_on_screen();
    }

    #[test]
    fn can_catch_and_hold_butter_while_it_is_flying() {
        let mut sim = Sim::new(Mode::OnDemand, Skin::Classic, true);
        sim.run_until_settled(5.0);
        // Launch it across the screen.
        sim.world.pos = [900.0, 760.0];
        sim.world.vel = [1100.0, -260.0];
        sim.world.angle = 0.35;
        sim.world.ang_vel = 1.8;
        sim.world.grounded = false;
        sim.world.sleeping = false;
        sim.world.settle_timer = 0.0;
        sim.run(0.12);
        assert!(sim.world.is_animating());
        assert!(norm(sim.world.vel) > 300.0);

        // Click on the flying stick where it is right now: it must be caught
        // immediately (no 4.5 px drag threshold, no rigid-body escape).
        let catch = [sim.world.pos[0] - 14.0, sim.world.pos[1] + 6.0];
        assert!(sim.world.try_press(catch, sim.now()), "press on airborne stick must register");
        assert!(sim.world.pressing);
        assert!(sim.world.dragging, "airborne press should engage the grab immediately");
        assert!(norm(sim.world.vel) < 250.0, "flight momentum should be arrested on catch: {:?}", sim.world.vel);
        assert_eq!(sim.world.expression(), Expression::Surprised);

        // Hold the pointer still for half a second: the stick must stay in the
        // hand (roughly at the catch location), not continue flying or fall.
        let caught_pos = sim.world.pos;
        sim.run(0.5);
        assert!(sim.world.pressing && sim.world.dragging);
        assert!(
            (sim.world.pos[0] - caught_pos[0]).abs() < 25.0
                && (sim.world.pos[1] - caught_pos[1]).abs() < 35.0,
            "caught stick drifted away from the hand: {:?} -> {:?}",
            caught_pos,
            sim.world.pos
        );
        assert!(!sim.world.grounded, "held stick should be suspended in the hand");
        sim.assert_on_screen();

        // Carry it while held, then release with a flick: it should be thrown
        // from the hand and settle normally.
        let mut p = catch;
        for i in 1..=14 {
            let f = i as f64 / 14.0;
            p = [catch[0] - 220.0 * f, catch[1] - 120.0 * f];
            sim.step(1.0 / 120.0);
            sim.world.pointer_move(p, sim.now(), false);
        }
        assert!(sim.world.try_release(p, sim.now()));
        assert!(!sim.world.pressing && !sim.world.dragging);
        let t = sim.run_until_settled(15.0);
        assert!(t.is_finite(), "re-thrown stick must settle");
        assert!(sim.world.sleeping);
        sim.assert_on_screen();
    }

    #[test]
    fn gentle_catch_then_release_drops_without_throwing() {
        let mut sim = Sim::new(Mode::OnDemand, Skin::Classic, true);
        sim.run_until_settled(5.0);
        sim.world.pos = [1200.0, 820.0];
        sim.world.vel = [0.0, 0.0];
        sim.world.grounded = false;
        sim.world.sleeping = false;
        sim.world.settle_timer = 0.0;
        let p = [sim.world.pos[0], sim.world.pos[1]];
        assert!(sim.world.try_press(p, sim.now()));
        assert!(sim.world.dragging);
        sim.run(0.25);
        let held = sim.world.pos;
        assert!(sim.world.try_release(p, sim.now()));
        assert_eq!(sim.world.expression(), Expression::Happy);
        // It should start falling straight down from the hand, not be launched.
        sim.run(0.2);
        assert!(sim.world.pos[1] > held[1] + 20.0, "dropped stick should fall under gravity");
        assert!(sim.world.pos[0] > held[0] - 15.0 && sim.world.pos[0] < held[0] + 15.0);
        let t = sim.run_until_settled(12.0);
        assert!(t.is_finite());
        assert!(sim.world.sleeping);
        sim.assert_on_screen();
    }

    #[test]
    fn catching_airborne_stick_is_possible_after_fast_hover_approach() {
        let mut sim = Sim::new(Mode::OnDemand, Skin::Classic, true);
        sim.run_until_settled(5.0);
        sim.world.pos = [1280.0, 700.0];
        sim.world.vel = [260.0, -80.0];
        sim.world.grounded = false;
        sim.world.sleeping = false;
        sim.world.settle_timer = 0.0;
        sim.assert_sane();
        // Swoop the pointer quickly across the flying stick: this must NOT be
        // treated as a slap (which would knock it away from the catcher).
        let start = [sim.world.pos[0] - 70.0, sim.world.pos[1] + 4.0];
        sim.world.hover_enter(start, sim.now());
        let mut hit = false;
        for i in 0..8 {
            let p = [start[0] + 20.0 * (i + 1) as f64, start[1]];
            sim.step(1.0 / 120.0);
            if sim.world.pointer_move(p, sim.now(), true) {
                hit = true;
            }
            // Keep the stick airborne while the pointer crosses it.
            sim.world.grounded = false;
        }
        assert!(!hit, "hover motion over an airborne stick must never slap it");
        // Now press at the stick's current location and catch it.
        let catch = [sim.world.pos[0], sim.world.pos[1]];
        assert!(sim.world.try_press(catch, sim.now()));
        assert!(sim.world.dragging);
        sim.run(0.35);
        assert!(sim.world.pressing && sim.world.dragging);
        assert!(sim.world.try_release(catch, sim.now()));
        let t = sim.run_until_settled(15.0);
        assert!(t.is_finite(), "caught-then-released stick should settle");
        assert!(sim.world.sleeping);
    }

    #[test]
    fn hit_halo_lets_you_poke_from_just_outside_the_silhouette() {
        let mut sim = Sim::new(Mode::OnDemand, Skin::Classic, true);
        sim.run_until_settled(5.0);
        let (ex, _) = sim.world.screen_extents();
        let just_outside = [sim.world.pos[0] + ex + 14.0, sim.world.pos[1] + 10.0];
        assert!(!sim.world.contains_world(just_outside), "test point should be outside the drawn shape");
        assert!(sim.world.contains_world_margin(just_outside, HIT_MARGIN_DEFAULT));
        let far = [sim.world.pos[0] + ex + HIT_MARGIN_DEFAULT + 16.0, sim.world.pos[1]];
        assert!(!sim.world.contains_world_margin(far, HIT_MARGIN_DEFAULT));
        // Pressing in the halo grabs/pokes just like touching the surface.
        assert!(sim.world.try_press(just_outside, sim.now()));
        assert!(sim.world.pressing);
        assert!(sim.world.try_release(just_outside, sim.now()));
        assert!(sim.run_until_settled(8.0).is_finite());
        // Disabling the margin (0) restores strict visual-only hit testing.
        sim.world.hit_margin = 0.0;
        assert!(!sim.world.try_press(just_outside, sim.now()));
        assert!(!sim.world.pressing);
    }

    #[test]
    fn press_outside_is_ignored() {
        let mut sim = Sim::new(Mode::OnDemand, Skin::Classic, true);
        sim.run_until_settled(5.0);
        let now = sim.now();
        // Far outside both the silhouette and its forgiving grab halo.
        let outside = press_point(&sim.world, 0.0, -220.0);
        assert!(!sim.world.try_press(outside, now));
        assert!(!sim.world.pressing);
        assert!(!sim.world.is_animating());
    }

    #[test]
    fn dragging_stretches_with_lag_and_release_throws() {
        let mut sim = Sim::new(Mode::OnDemand, Skin::Classic, true);
        sim.run_until_settled(5.0);
        let start = press_point(&sim.world, -36.0, -22.0);
        let mut p = start;
        assert!(sim.world.try_press(start, sim.now()));
        let mut max_stretch: f64 = 0.0;
        for i in 1..=24 {
            let f = i as f64 / 24.0;
            p = [start[0] - 180.0 * f, start[1] - 150.0 * f];
            sim.step(1.0 / 120.0);
            sim.world.pointer_move(p, sim.now(), false);
            assert!(sim.world.dragging, "drag should engage after threshold");
            max_stretch = max_stretch.max(norm(sim.world.stretch));
            sim.assert_sane();
        }
        assert!(max_stretch > 8.0, "drag should stretch visibly: {max_stretch}");
        // Grabbing from the settled upright pose must keep it upright (the old
        // off-centre torque tilt is intentionally gone).
        assert!(sim.world.angle.abs() < 0.01, "held orientation drifted: {}", sim.world.angle);
        assert_eq!(sim.world.expression(), Expression::Surprised);
        let sounds = sim.world.take_sounds();
        assert!(sounds.iter().flatten().any(|s| s.kind == SoundKind::Stretch));
        sim.assert_on_screen();

        // Release while moving: velocity should follow the pointer direction.
        assert!(sim.world.try_release(p, sim.now()));
        assert!(!sim.world.pressing && !sim.world.dragging);
        assert!(sim.world.vel[0] < -200.0 && sim.world.vel[1] < -200.0, "throw velocity: {:?}", sim.world.vel);
        let speed = norm(sim.world.vel);
        assert!(speed <= MAX_SPEED + 1.0);
        assert!(norm(sim.world.stretch_target) == 0.0);
        // Off-centre throw spins freely again once released from the hand.
        assert!(sim.world.ang_vel.abs() > 0.5, "thrown stick should spin normally: {}", sim.world.ang_vel);

        // Let it fly, bounce and settle completely.
        let mut saw_airborne = false;
        let mut landed = false;
        let t = sim.run_until_settled(12.0);
        // Sample some steps for bounds while settling.
        sim.assert_sane();
        assert!(t.is_finite(), "thrown butter must settle");
        assert!(sim.world.sleeping);
        assert!(sim.world.grounded);
        assert_eq!(sim.world.vel, [0.0, 0.0]);
        assert_eq!(sim.world.ang_vel, 0.0);
        sim.assert_on_screen();
        // Check floor contact at rest.
        let (_, ey) = sim.world.screen_extents();
        assert!((sim.world.pos[1] + ey - sim.world.floor_y()).abs() < 0.01);
        let _ = (&mut saw_airborne, &mut landed);
    }

    #[test]
    fn holding_keeps_whatever_tilt_it_had_instead_of_standing_it_up() {
        let mut sim = Sim::new(Mode::OnDemand, Skin::Classic, true);
        sim.run_until_settled(5.0);
        // A stick flying/lying tilted at ~35 degrees.
        let tilt = 0.62;
        sim.world.pos = [1200.0, 760.0];
        sim.world.vel = [120.0, 40.0];
        sim.world.angle = tilt;
        sim.world.ang_vel = 1.4;
        sim.world.grounded = false;
        sim.world.sleeping = false;
        sim.world.settle_timer = 0.0;
        sim.step(1.0 / 240.0);
        let tilted_at_grab = sim.world.angle;
        let p = [sim.world.pos[0], sim.world.pos[1]];
        assert!(sim.world.try_press(p, sim.now()));
        assert!(sim.world.dragging);
        // Hold still: the tilt must stay frozen (no rotating back upright).
        for _ in 0..40 {
            sim.step(1.0 / 60.0);
            assert!(
                (sim.world.angle - tilted_at_grab).abs() < 1e-9,
                "tilt changed while held: {} -> {}",
                tilted_at_grab,
                sim.world.angle
            );
        }
        // Drag around while held: still exactly the same tilt.
        let mut p = p;
        for i in 1..=20 {
            let f = i as f64 / 20.0;
            p = [p[0] - 180.0 * f, p[1] - 90.0 * f];
            sim.step(1.0 / 120.0);
            sim.world.pointer_move(p, sim.now(), false);
            assert!((sim.world.angle - tilted_at_grab).abs() < 1e-9);
            assert!(sim.world.ang_vel.abs() < 0.02);
        }
        assert!(sim.world.pressing && sim.world.dragging);
        // Letting go drops it; once it lands the normal grounded upright spring
        // takes over, but the hold itself never forced it upright.
        assert!(sim.world.try_release(p, sim.now()));
        let t = sim.run_until_settled(15.0);
        assert!(t.is_finite());
        assert!(sim.world.sleeping);
        sim.assert_on_screen();
    }

    #[test]
    fn caught_flying_stick_keeps_its_airborne_orientation() {
        let mut sim = Sim::new(Mode::OnDemand, Skin::Melty, true);
        sim.run_until_settled(5.0);
        sim.world.pos = [1100.0, 720.0];
        sim.world.vel = [900.0, -180.0];
        sim.world.angle = -1.05;
        sim.world.ang_vel = -3.2;
        sim.world.grounded = false;
        sim.world.sleeping = false;
        sim.world.settle_timer = 0.0;
        sim.step(1.0 / 240.0);
        let caught_tilt = sim.world.angle;
        // Catch it near the middle (handle rotation: click at the world position
        // of its local centre; the contour surrounds it).
        let p = [sim.world.pos[0], sim.world.pos[1]];
        assert!(sim.world.try_press(p, sim.now()));
        assert!(sim.world.dragging);
        sim.run(0.45);
        assert!(
            (sim.world.angle - caught_tilt).abs() < 1e-9,
            "caught stick must keep its tilt: {} -> {}",
            caught_tilt,
            sim.world.angle
        );
        assert!(sim.world.pressing);
        assert!(sim.world.try_release(p, sim.now()));
        assert!(sim.run_until_settled(15.0).is_finite());
        assert!(sim.world.sleeping);
        sim.assert_on_screen();
    }

    #[test]
    fn fast_whirl_emits_bounded_melted_trails_that_fade_before_sleep() {
        let mut sim = Sim::new(Mode::OnDemand, Skin::Classic, true);
        sim.run_until_settled(5.0);
        let start = sim.world.pos;

        // Slow drag: must not produce any smear droplets.
        assert!(sim.world.try_press(start, sim.now()));
        for i in 1..=40 {
            let p = [start[0] + 0.9 * i as f64, start[1]];
            sim.step(1.0 / 120.0);
            sim.world.pointer_move(p, sim.now(), false);
        }
        assert!(sim.world.dragging);
        assert_eq!(sim.world.trail_count(), 0, "slow kneading should stay clean (no trail)");
        assert!(sim.world.try_release([start[0] + 36.0, start[1]], sim.now()));
        assert!(sim.run_until_settled(10.0).is_finite());
        let centre = sim.world.pos;
        assert!(sim.world.try_press(centre, sim.now()));
        let mut max_live = 0usize;
        for i in 1..=110 {
            let a = i as f64 * 0.105;
            let p = [centre[0] + 68.0 * a.cos(), centre[1] + 68.0 * a.sin()];
            sim.step(1.0 / 120.0);
            sim.world.pointer_move(p, sim.now(), false);
            max_live = max_live.max(sim.world.trail_count());
        }
        assert!(sim.world.dragging);
        assert!(max_live >= 4, "fast whirl should leave visible butter smears: {max_live}");
        assert!(max_live <= MAX_TRAIL, "trail pool must stay bounded: {max_live}");
        let live_at_release = sim.world.trail_count();
        assert!(live_at_release >= 1);
        let last = [centre[0] + 68.0 * (110.0f64 * 0.105).cos(), centre[1] + 68.0 * (110.0f64 * 0.105).sin()];
        assert!(sim.world.try_release(last, sim.now()));
        let t = sim.run_until_settled(15.0);
        assert!(t.is_finite(), "whirled stick must settle");
        assert!(sim.world.sleeping);
        assert_eq!(sim.world.trail_count(), 0, "every smear must fade before sleep");
        sim.assert_on_screen();
        sim.assert_sane();
    }

    #[test]
    fn holding_still_before_release_does_not_throw() {
        let mut sim = Sim::new(Mode::OnDemand, Skin::Classic, true);
        sim.run_until_settled(5.0);
        let start = press_point(&sim.world, 20.0, -10.0);
        assert!(sim.world.try_press(start, sim.now()));
        for i in 1..=12 {
            let f = i as f64 / 12.0;
            let p = [start[0] + 40.0 * f, start[1] - 30.0 * f];
            sim.step(1.0 / 120.0);
            sim.world.pointer_move(p, sim.now(), false);
        }
        let held = [start[0] + 40.0, start[1] - 30.0];
        // Hold still for 0.3s (no motion events): stale pointer velocity must be ignored.
        sim.run(0.3);
        assert!(sim.world.try_release(held, sim.now()));
        let speed = norm(sim.world.vel);
        assert!(speed < 120.0, "stale flick velocity was used: {speed}");
        let t = sim.run_until_settled(10.0);
        assert!(t.is_finite());
        assert!(sim.world.sleeping);
        sim.assert_on_screen();
    }

    #[test]
    fn fast_throw_bounces_off_walls_without_escaping() {
        let mut sim = Sim::new(Mode::OnDemand, Skin::Classic, true);
        sim.run_until_settled(5.0);
        // Place it mid-air in the middle of the screen and throw it left hard.
        sim.world.pos = [1280.0, 900.0];
        sim.world.vel = [-2100.0, -250.0];
        sim.world.grounded = false;
        sim.world.sleeping = false;
        sim.world.settle_timer = 0.0;
        for direction in [-1.0f64, 1.0] {
            // Reset mid-air in the center and throw hard toward one side.
            sim.world.pos = [1280.0, 900.0];
            sim.world.vel = [direction * 2100.0, -250.0];
            sim.world.grounded = false;
            sim.world.sleeping = false;
            sim.world.settle_timer = 0.0;
            let mut saw_wall = false;
            let mut prev_vx = sim.world.vel[0];
            for _ in 0..(14.0 * 240.0) as usize {
                sim.step(1.0 / 240.0);
                sim.assert_sane();
                let (ex, ey) = sim.world.screen_extents();
                assert!(sim.world.pos[0] - ex >= -0.75);
                assert!(sim.world.pos[0] + ex <= W + 0.75);
                assert!(sim.world.pos[1] + ey <= sim.world.floor_y() + 0.75);
                if prev_vx * direction > 50.0 && sim.world.vel[0] * direction < -50.0 {
                    saw_wall = true;
                }
                prev_vx = sim.world.vel[0];
                if !sim.world.is_animating() {
                    break;
                }
            }
            assert!(saw_wall, "expected a soft bounce off the {} edge", if direction < 0.0 { "left" } else { "right" });
            assert!(sim.world.sleeping, "must settle after bouncing");
            assert!(sim.world.pos[0] > 0.0 && sim.world.pos[0] < W);
            sim.assert_on_screen();
        }
    }

    #[test]
    fn fast_hover_swipe_slaps_but_slow_motion_does_not() {
        let mut sim = Sim::new(Mode::OnDemand, Skin::Classic, true);
        sim.run_until_settled(5.0);
        // Slow hover: no slap.
        let p0 = press_point(&sim.world, -70.0, 5.0);
        sim.world.hover_enter(p0, sim.now());
        let mut p = p0;
        for _ in 0..40 {
            p[0] += 1.0;
            sim.step(1.0 / 120.0);
            assert!(!sim.world.pointer_move(p, sim.now(), true), "slow hover must not slap");
        }
        assert!(sim.world.sleeping);

        // Fast swipe across the stick: triggers a soft hit exactly once.
        // (Move it away from the right dock so the first bounce doesn't mask the push.)
        sim.world.pos = [1100.0, sim.world.floor_y() - Skin::Classic.base_bottom()];
        sim.world.sleeping = true;
        let start = press_point(&sim.world, -78.0, 8.0);
        sim.world.hover_enter(start, sim.now());
        let mut hit = false;
        for i in 0..8 {
            let p = [start[0] + 22.0 * (i + 1) as f64, start[1] - 1.0 * (i + 1) as f64];
            sim.step(1.0 / 120.0);
            if sim.world.pointer_move(p, sim.now(), true) {
                if hit {
                    panic!("swipe should only hit once per cooldown");
                }
                hit = true;
            }
        }
        assert!(hit, "fast swipe was not recognized as a slap");
        assert!(sim.world.vel[0] > 300.0, "slap should push the butter: {:?}", sim.world.vel);
        assert!(sim.world.is_animating());
        sim.world.hover_leave();
        let t = sim.run_until_settled(12.0);
        assert!(t.is_finite(), "slap should settle");
        assert!(sim.world.sleeping);
        sim.assert_on_screen();
        sim.assert_sane();
    }

    #[test]
    fn floor_bounces_decay_and_never_jitter() {
        for skin in Skin::ALL {
            let mut sim = Sim::new(Mode::OnDemand, skin, true);
            sim.run_until_settled(5.0);
            sim.world.pos = [900.0, 620.0];
            sim.world.vel = [240.0, 40.0];
            sim.world.grounded = false;
            sim.world.sleeping = false;
            sim.world.settle_timer = 0.0;
            let t = sim.run_until_settled(15.0);
            assert!(t.is_finite(), "{skin:?} did not settle");
            assert!(sim.world.sleeping);
            assert!(sim.world.grounded);
            assert_eq!(sim.world.vel, [0.0, 0.0]);
            assert_eq!(sim.world.squash, 0.0);
            assert_eq!(sim.world.dent, [0.0, 0.0]);
            sim.assert_on_screen();
            sim.assert_sane();
        }
    }

    #[test]
    fn screen_resize_keeps_butter_safe() {
        let mut sim = Sim::new(Mode::OnDemand, Skin::Classic, true);
        sim.run_until_settled(5.0);
        let now = sim.now();
        assert!(sim.world.configure_screen(1280.0, 720.0, now, false));
        // Settled at the old dock: it follows the new bottom-right corner.
        assert_eq!(sim.world.phase, Phase::Active);
        assert!(sim.world.sleeping);
        sim.assert_on_screen();
        sim.run_until_settled(5.0);
        assert_eq!(sim.world.phase, Phase::Active);
        sim.assert_on_screen();
        assert!((sim.world.pos[0] - (1280.0 - DOCK_RIGHT)).abs() < 1.0);
        assert!((sim.world.pos[1] - (720.0 - FLOOR_GAP - Skin::Classic.base_bottom())).abs() < 0.5);

        // Active thrown/airborne state clamps into the smaller screen.
        sim.world.pos = [1200.0, 300.0];
        sim.world.vel = [600.0, -100.0];
        sim.world.grounded = false;
        sim.world.sleeping = false;
        sim.world.settle_timer = 0.0;
        assert!(sim.world.configure_screen(800.0, 600.0, sim.now(), false));
        sim.assert_on_screen();
        let t = sim.run_until_settled(12.0);
        assert!(t.is_finite());
        sim.assert_on_screen();
        assert!(sim.world.sleeping);
    }

    #[test]
    fn random_abuse_always_settles_inside_the_screen() {
        for skin in Skin::ALL {
            let mut sim = Sim::new(Mode::OnDemand, skin, true);
            sim.run_until_settled(5.0);
            let mut state = 0x1234_5678u32;
            let mut next = || {
                state ^= state << 13;
                state ^= state >> 17;
                state ^= state << 5;
                (state >> 8) as f64 / 16_777_216.0
            };
            for round in 0..14 {
                let (ex, ey) = sim.world.screen_extents();
                let dx = (next() * 1.6 - 0.8) * ex;
                let dy = (next() * 1.2 - 0.6) * ey;
                let start = [sim.world.pos[0] + dx, sim.world.pos[1] + dy];
                let _ = sim.world.try_press(start, sim.now());
                let mut p = start;
                let target_x = 300.0 + (sim.world.screen_w - 600.0) * next();
                let target_y = 250.0 + (sim.world.screen_h - 750.0) * next();
                let steps = 10 + (next() * 20.0) as usize;
                for i in 1..=steps {
                    let f = i as f64 / steps as f64;
                    p = [start[0] + (target_x - start[0]) * f, start[1] + (target_y - start[1]) * f];
                    sim.step(1.0 / 120.0);
                    sim.world.pointer_move(p, sim.now(), false);
                    sim.assert_sane();
                }
                if round % 3 == 0 {
                    // Pause then drop.
                    sim.run(0.15);
                }
                let _ = sim.world.try_release(p, sim.now());
                assert!(sim.world.is_animating() || sim.world.sleeping);
                let t = sim.run_until_settled(15.0);
                assert!(t.is_finite(), "{skin:?} round {round} failed to settle");
                assert!(sim.world.sleeping);
                sim.assert_on_screen();
                sim.assert_sane();
                sim.world.take_sounds();
            }
        }
    }

    #[test]
    fn expression_state_transitions() {
        let mut sim = Sim::new(Mode::OnDemand, Skin::Classic, true);
        assert_eq!(sim.world.expression(), Expression::Surprised);
        sim.run_until_settled(5.0);
        assert_eq!(sim.world.expression(), Expression::Content);
        let p = press_point(&sim.world, -20.0, -10.0);
        assert!(sim.world.try_press(p, sim.now()));
        assert_eq!(sim.world.expression(), Expression::Squeezed);
        sim.step(1.0 / 60.0);
        sim.world.pointer_move([p[0] + 120.0, p[1] - 40.0], sim.now(), false);
        sim.step(1.0 / 60.0);
        assert_eq!(sim.world.expression(), Expression::Surprised);
        sim.world.try_release([p[0] + 120.0, p[1] - 40.0], sim.now());
        sim.run(0.05);
        assert_eq!(sim.world.expression(), Expression::Surprised, "fast throw still looks surprised");
        sim.run_until_settled(12.0);
        assert_eq!(sim.world.expression(), Expression::Content);
        // A quick tap shows the happy face on release.
        let p = press_point(&sim.world, 0.0, 0.0);
        assert!(sim.world.try_press(p, sim.now()));
        sim.step(1.0 / 120.0);
        assert!(sim.world.try_release(p, sim.now()));
        assert_eq!(sim.world.expression(), Expression::Happy);
    }

    #[test]
    fn tucking_during_rise_works_and_press_during_rise_finishes_entrance() {
        let mut sim = Sim::new(Mode::Persistent, Skin::Classic, false);
        let now = sim.now();
        sim.world.wake(now);
        sim.step(1.0 / 60.0);
        sim.step(1.0 / 60.0);
        let now = sim.now();
        assert!(sim.world.tuck(TuckReason::Rest, now));
        assert!(sim.run_until_settled(5.0).is_finite());
        assert_eq!(sim.world.phase, Phase::Resting);

        // Press while rising (late enough) snaps into active interaction.
        sim.world.wake(sim.now());
        sim.run(0.15);
        let p = sim.world.pos; // center of pat at its current visual location
        assert!(sim.world.try_press(p, sim.now()));
        assert_eq!(sim.world.phase, Phase::Active);
        assert!(sim.world.pressing);
    }
}

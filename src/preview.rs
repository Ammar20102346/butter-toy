//! Offline renderer used for `butter-toy preview` and visual smoke tests.
//! Renders a single frame at the toy's native 720x720 logical geometry.

use std::fs::File;
use std::io::BufWriter;
use std::time::{Duration, Instant};

use cairo::{Context, Format, ImageSurface};

use crate::menu::MenuAction;
use crate::physics::{Mode, Phase, Skin, World, WINDOW};
use crate::render::{render_scene, UiState};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PreviewState {
    Idle,
    Press,
    Drag,
    Fly,
    Rest,
    Waking,
    Happy,
    Jelly,
    Whirl,
    Menu,
}

impl PreviewState {
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "idle" | "settled" => Some(Self::Idle),
            "press" | "poke" | "pressed" => Some(Self::Press),
            "drag" | "stretch" => Some(Self::Drag),
            "fly" | "throw" | "thrown" => Some(Self::Fly),
            "rest" | "resting" | "tucked" => Some(Self::Rest),
            "waking" | "rise" | "rising" => Some(Self::Waking),
            "happy" => Some(Self::Happy),
            "jelly" | "wobble" | "jiggle" => Some(Self::Jelly),
            "whirl" | "smear" | "trail" => Some(Self::Whirl),
            "menu" => Some(Self::Menu),
            _ => None,
        }
    }
}

/// Render one preview frame to a transparent PNG.
pub fn generate(
    skin: Skin,
    state: PreviewState,
    menu_open: bool,
    out_path: &std::path::Path,
) -> Result<(), String> {
    let base = Instant::now();
    let mut world = World::new(Mode::OnDemand, skin, base);
    world.configure_screen(2560.0, 1440.0, base, true);
    let mut t = 0.0f64;
    let mut now = |dt: f64| {
        t += dt;
        base + Duration::from_secs_f64(t)
    };
    // Settle into the dock unless we need to show the rise itself.
    if state != PreviewState::Waking {
        for _ in 0..300 {
            world.advance(now(1.0 / 60.0));
            if world.phase == Phase::Active && world.sleeping {
                break;
            }
        }
    }
    let mut ui = UiState { sound_on: true, menu_open: false, hovered: None, pressed: None };

    match state {
        PreviewState::Idle => {}
        PreviewState::Menu => {
            ui.menu_open = true;
            ui.hovered = Some(MenuAction::Skin(Skin::Melty));
        }
        PreviewState::Rest => {
            // Persistent mode: start resting in the bottom-right nook.
            let mut w = World::new(Mode::Persistent, skin, base);
            w.configure_screen(2560.0, 1440.0, base, false);
            world = w;
        }
        PreviewState::Waking => {
            for _ in 0..23 {
                world.advance(now(1.0 / 60.0));
            }
        }
        PreviewState::Press => {
            let p = [world.pos[0] - 34.0, world.pos[1] - 18.0];
            world.try_press(p, now(0.0));
            for _ in 0..8 {
                world.advance(now(1.0 / 60.0));
            }
        }
        PreviewState::Drag => {
            let start = [world.pos[0] - 38.0, world.pos[1] - 20.0];
            world.try_press(start, now(0.0));
            let mut p;
            for i in 1..=16 {
                let f = i as f64 / 16.0;
                p = [start[0] + 150.0 * f, start[1] - 150.0 * f];
                let n = now(1.0 / 120.0);
                world.advance(n);
                world.pointer_move(p, n, false);
            }
        }
        PreviewState::Fly => {
            let start = [world.pos[0] - 30.0, world.pos[1] - 16.0];
            world.try_press(start, now(0.0));
            let mut p = start;
            for i in 1..=14 {
                let f = i as f64 / 14.0;
                p = [start[0] - 260.0 * f, start[1] - 200.0 * f];
                let n = now(1.0 / 120.0);
                world.advance(n);
                world.pointer_move(p, n, false);
            }
            let n = now(1.0 / 120.0);
            world.try_release(p, n);
            for _ in 0..10 {
                world.advance(now(1.0 / 60.0));
            }
        }
        PreviewState::Happy => {
            let p = [world.pos[0] - 10.0, world.pos[1] - 6.0];
            world.try_press(p, now(0.0));
            for _ in 0..6 {
                world.advance(now(1.0 / 60.0));
            }
            world.try_release(p, now(0.0));
            for _ in 0..10 {
                world.advance(now(1.0 / 60.0));
            }
        }
        PreviewState::Whirl => {
            // Held and whirled quickly in a circle: melted-butter smears trail behind.
            let centre = world.pos;
            let r = 70.0;
            let start = [centre[0] + r, centre[1]];
            world.try_press(start, now(0.0));
            for i in 1..=44 {
                let a = i as f64 * 0.19;
                let p = [centre[0] + r * a.cos(), centre[1] + r * a.sin()];
                let n = now(1.0 / 120.0);
                world.advance(n);
                world.pointer_move(p, n, false);
            }
        }
        PreviewState::Jelly => {
            // A centre tap released ~0.15 s ago: near the first big rebound of
            // the jelly ringing (the happy face is still showing).
            let p = [world.pos[0] + 4.0, world.pos[1] - 6.0];
            world.try_press(p, now(0.0));
            for _ in 0..9 {
                world.advance(now(1.0 / 60.0));
            }
            world.try_release(p, now(0.0));
            for _ in 0..9 {
                world.advance(now(1.0 / 60.0));
            }
        }
    }
    if menu_open && !ui.menu_open {
        ui.menu_open = true;
    }
    if ui.menu_open {
        ui.hovered = Some(MenuAction::Skin(Skin::Melty));
    }

    let surface = ImageSurface::create(Format::ARgb32, WINDOW as i32, WINDOW as i32)
        .map_err(|e| format!("preview surface: {e}"))?;
    {
        let cr = Context::new(&surface).map_err(|e| format!("preview context: {e}"))?;
        render_scene(&cr, &world, &ui).map_err(|e| format!("preview draw: {e}"))?;
    }
    surface.flush();
    if let Some(parent) = out_path.parent() {
        if !parent.as_os_str().is_empty() {
            let _ = std::fs::create_dir_all(parent);
        }
    }
    let file = File::create(out_path).map_err(|e| format!("create {}: {e}", out_path.display()))?;
    surface
        .write_to_png(&mut BufWriter::new(file))
        .map_err(|e| format!("write PNG: {e}"))?;
    Ok(())
}

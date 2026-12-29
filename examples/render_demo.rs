//! Renders a deterministic demo animation of the real simulation + renderer.
//!
//! Usage:
//!   cargo run --release --example render_demo -- /tmp/butter-demo-frames
//!
//! Each frame is a 480x480 PNG: the real `butter_toy::render::render_scene`
//! output composited over a neutral dotted desktop-like backdrop so movement,
//! jelly wobble and the butter smear ribbon are easy to see.

use std::fs::{self, File};
use std::io::BufWriter;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use butter_toy::physics::{Mode, Skin, World, HALF};
use butter_toy::render::{render_scene, UiState};
use cairo::{Context, Format, ImageSurface, LinearGradient, Operator, RadialGradient};

const FPS: f64 = 24.0;
const FRAMES: usize = 244;
const OUT: i32 = 520;

fn draw_backdrop(cr: &Context) -> Result<(), cairo::Error> {
    let bg = LinearGradient::new(0.0, 0.0, OUT as f64, OUT as f64);
    bg.add_color_stop_rgb(0.0, 0.115, 0.125, 0.165);
    bg.add_color_stop_rgb(0.55, 0.155, 0.165, 0.215);
    bg.add_color_stop_rgb(1.0, 0.105, 0.110, 0.150);
    cr.set_source(&bg)?;
    cr.paint()?;

    // Soft warm glow behind where the butter lives.
    let o = OUT as f64 * 0.5;
    let glow = RadialGradient::new(o - 10.0, o - 20.0, 10.0, o - 10.0, o - 20.0, 330.0);
    glow.add_color_stop_rgba(0.0, 0.55, 0.36, 0.12, 0.24);
    glow.add_color_stop_rgba(1.0, 0.55, 0.36, 0.12, 0.0);
    cr.set_source(&glow)?;
    cr.paint()?;

    // Subtle dot grid so the motion reads clearly.
    cr.set_source_rgba(0.85, 0.84, 0.78, 0.075);
    let mut y = 16.0;
    while y < OUT as f64 {
        let mut x = 16.0;
        while x < OUT as f64 {
            cr.new_path();
            cr.arc(x, y, 1.15, 0.0, std::f64::consts::TAU);
            cr.fill()?;
            x += 32.0;
        }
        y += 32.0;
    }
    Ok(())
}

fn main() {
    let out_dir = std::env::args()
        .nth(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/tmp/butter-demo-frames"));
    fs::create_dir_all(&out_dir).expect("create frame dir");

    let base = Instant::now();
    let mut t = 0.0f64;
    let at = |seconds: f64| base + Duration::from_secs_f64(seconds);
    let mut world = World::new(Mode::OnDemand, Skin::Classic, base);
    world.configure_screen(2560.0, 1440.0, base, true);
    // Camera tracks the dock area (the butter rises from rest to active dock).
    let dock_x = 2560.0 - 118.0;
    let camera = [dock_x - 15.0, 1365.0];

    let scene = ImageSurface::create(Format::ARgb32, 720, 720).expect("scene surface");
    let frame = ImageSurface::create(Format::ARgb32, OUT, OUT).expect("frame surface");
    let ui = UiState { sound_on: true, menu_open: false, hovered: None, pressed: None };

    // Scripted interaction track (frame indices at 24 fps).
    let tap1_press = 34usize;
    let tap1_release = 42usize;
    let whirl1_press = 76usize;
    let whirl1_steps = 31usize;
    let whirl1_release = whirl1_press + whirl1_steps + 9;
    let skin2 = 140usize;
    let tap2_press = 165usize;
    let tap2_release = 172usize;
    let skin3 = 190usize;
    let whirl2_press = 199usize;
    let whirl2_steps = 32usize;
    let whirl2_release = whirl2_press + whirl2_steps + 6;

    let mut held: Option<([f64; 2], f64, f64)> = None; // (centre, radius, current angle)

    for f in 0..FRAMES {
        let time = at(t);
        world.advance(time);

        // --- scripted input ---
        if f == tap1_press {
            let p = [world.pos[0] - 8.0, world.pos[1] - 12.0];
            world.try_press(p, time);
        } else if f == tap1_release {
            let p = [world.pos[0] - 8.0, world.pos[1] - 12.0];
            // release wherever the pointer is (stationary during the tap)
            let _ = world.try_release(p, time);
        } else if f == whirl1_press {
            let centre = world.pos;
            let r = 56.0;
            let p = [centre[0] + r, centre[1]];
            world.try_press(p, time);
            held = Some((centre, r, 0.0));
        } else if f > whirl1_press && f < whirl1_press + whirl1_steps {
            if let Some((centre, r, a0)) = held {
                let a = a0 + 0.44;
                let p = [centre[0] + r * a.cos(), centre[1] + r * a.sin()];
                world.advance(time);
                world.pointer_move(p, time, false);
                held = Some((centre, r, a));
            }
        } else if f == whirl1_release {
            if let Some((centre, r, a)) = held {
                let p = [centre[0] + r * a.cos(), centre[1] + r * a.sin()];
                let _ = world.try_release(p, time);
            }
            held = None;
        } else if f == skin2 {
            world.set_skin(Skin::Minimal);
        } else if f == tap2_press {
            let p = [world.pos[0] + 6.0, world.pos[1] - 14.0];
            world.try_press(p, time);
        } else if f == tap2_release {
            let p = [world.pos[0] + 6.0, world.pos[1] - 14.0];
            let _ = world.try_release(p, time);
        } else if f == skin3 {
            world.set_skin(Skin::Melty);
        } else if f == whirl2_press {
            let centre = world.pos;
            let r = 50.0;
            let p = [centre[0] + r, centre[1]];
            world.try_press(p, time);
            held = Some((centre, r, 0.0));
        } else if f > whirl2_press && f < whirl2_press + whirl2_steps {
            if let Some((centre, r, a0)) = held {
                let a = a0 + 0.46;
                let p = [centre[0] + r * a.cos(), centre[1] + r * a.sin()];
                world.advance(time);
                world.pointer_move(p, time, false);
                held = Some((centre, r, a));
            }
        } else if f == whirl2_release {
            if let Some((centre, r, a)) = held {
                let p = [centre[0] + r * a.cos(), centre[1] + r * a.sin()];
                let _ = world.try_release(p, time);
            }
            held = None;
        }

        // Time advances once per frame (physics uses fixed substeps internally).
        t += 1.0 / FPS;
        world.advance(at(t));

        // --- render real scene ---
        {
            let cr = Context::new(&scene).expect("scene cr");
            cr.set_operator(Operator::Clear);
            let _ = cr.paint();
            cr.set_operator(Operator::Over);
            render_scene(&cr, &world, &ui).expect("render scene");
        }
        {
            let cr = Context::new(&frame).expect("frame cr");
            draw_backdrop(&cr).expect("backdrop");
            let c = OUT as f64 * 0.5;
            let ox = c + world.pos[0] - camera[0] - HALF;
            let oy = c + world.pos[1] - camera[1] - HALF;
            cr.set_source_surface(&scene, ox.round(), oy.round()).expect("scene source");
            cr.paint().expect("paint scene");
        }
        let path = out_dir.join(format!("frame_{f:04}.png"));
        let file = File::create(&path).expect("create frame file");
        frame.write_to_png(&mut BufWriter::new(file)).expect("write png");
    }
    println!("wrote {FRAMES} frames to {}", out_dir.display());
}

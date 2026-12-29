//! Cairo software renderer for the butter and its context menu.
//!
//! Everything is vector-drawn straight into the wl_shm buffer. The colored
//! region is small and rendering only happens on input or while a spring is
//! still moving, so CPU/GPU cost is negligible.

use std::f64::consts::{PI, TAU};

use cairo::{
    Context, Error as CairoError, FontSlant, FontWeight, LinearGradient, LineCap, LineJoin,
    Matrix, Operator, RadialGradient,
};

use crate::block::{geometry, rounded_corners};
use crate::menu::{
    divider_ys, hide_label, layout as menu_layout, MenuAction, MENU_H, MENU_W, PAD,
};
use crate::physics::{
    Expression, Mode, Phase, Skin, StretchBasis, TrailNode, World, CONTOUR_POINTS, HALF,
    MAX_TRAIL,
};

pub struct UiState {
    pub sound_on: bool,
    pub menu_open: bool,
    pub hovered: Option<MenuAction>,
    pub pressed: Option<MenuAction>,
}

impl Default for UiState {
    fn default() -> Self {
        Self { sound_on: true, menu_open: false, hovered: None, pressed: None }
    }
}

fn rgba(r: f64, g: f64, b: f64, a: f64) -> (f64, f64, f64, f64) {
    (r, g, b, a)
}

fn set_color(cr: &Context, c: (f64, f64, f64, f64)) {
    cr.set_source_rgba(c.0, c.1, c.2, c.3);
}

fn with_alpha(c: (f64, f64, f64), a: f64) -> (f64, f64, f64, f64) {
    (c.0, c.1, c.2, a)
}

/// Compute the menu's origin in window-local coordinates. Called every frame
/// so the menu follows the stick and flips away from monitor edges.
pub fn menu_origin_local(world: &World) -> (f64, f64) {
    let (ex, _ey) = world.screen_extents();
    let margin = 10.0;
    let gap = 14.0;
    let right_x = world.pos[0] + ex + gap;
    let x_screen_opt = if right_x + MENU_W <= world.screen_w - margin {
        right_x
    } else {
        world.pos[0] - ex - gap - MENU_W
    };
    let max_x = (world.screen_w - MENU_W - margin).max(margin);
    let x_screen = x_screen_opt.clamp(margin, max_x);
    let max_y = (world.screen_h - MENU_H - margin).max(margin);
    let y_screen = (world.pos[1] - MENU_H * 0.5).clamp(margin, max_y);
    (x_screen - (world.pos[0] - HALF), y_screen - (world.pos[1] - HALF))
}

pub fn render_scene(cr: &Context, world: &World, ui: &UiState) -> Result<(), CairoError> {
    cr.save()?;
    cr.set_operator(Operator::Clear);
    cr.paint()?;
    cr.set_operator(Operator::Over);
    // Keep the caller's device scale transform (used for HiDPI buffers).
    if world.is_configured() {
        draw_butter(cr, world)?;
        if ui.menu_open {
            let (ox, oy) = menu_origin_local(world);
            draw_menu(cr, world, ui, ox, oy)?;
        }
    }
    cr.restore()?;
    Ok(())
}

// -------------------------------------------------------------------------
// Palette & path helpers
// -------------------------------------------------------------------------

struct Palette {
    top: (f64, f64, f64),
    mid: (f64, f64, f64),
    low: (f64, f64, f64),
    shade: (f64, f64, f64),
    outline: (f64, f64, f64),
    ink: (f64, f64, f64),
    blush: (f64, f64, f64),
    pool: (f64, f64, f64),
    side_hi: (f64, f64, f64),
    side_lo: (f64, f64, f64),
    bevel: (f64, f64, f64),
}

fn palette(skin: Skin) -> Palette {
    match skin {
        Skin::Classic => Palette {
            top: (1.0, 0.958, 0.710),
            mid: (1.0, 0.868, 0.395),
            low: (0.952, 0.718, 0.232),
            shade: (0.770, 0.480, 0.115),
            outline: (0.800, 0.552, 0.160),
            ink: (0.340, 0.220, 0.140),
            blush: (1.0, 0.490, 0.370),
            pool: (0.960, 0.720, 0.250),
            side_hi: (0.978, 0.768, 0.300),
            side_lo: (0.858, 0.608, 0.180),
            bevel: (0.902, 0.662, 0.220),
        },
        Skin::Minimal => Palette {
            top: (1.0, 0.988, 0.910),
            mid: (1.0, 0.930, 0.655),
            low: (0.962, 0.826, 0.478),
            shade: (0.790, 0.592, 0.262),
            outline: (0.815, 0.652, 0.315),
            ink: (0.380, 0.290, 0.190),
            blush: (1.0, 0.550, 0.430),
            pool: (0.970, 0.820, 0.460),
            side_hi: (0.952, 0.822, 0.482),
            side_lo: (0.868, 0.704, 0.360),
            bevel: (0.900, 0.748, 0.420),
        },
        Skin::Melty => Palette {
            top: (1.0, 0.948, 0.682),
            mid: (1.0, 0.846, 0.398),
            low: (0.946, 0.688, 0.214),
            shade: (0.745, 0.455, 0.105),
            outline: (0.790, 0.540, 0.150),
            ink: (0.335, 0.215, 0.135),
            blush: (1.0, 0.470, 0.350),
            pool: (0.930, 0.660, 0.200),
            side_hi: (0.930, 0.688, 0.232),
            side_lo: (0.824, 0.564, 0.154),
            bevel: (0.872, 0.612, 0.184),
        },
    }
}

fn mix(a: (f64, f64, f64), b: (f64, f64, f64), t: f64) -> (f64, f64, f64) {
    (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t, a.2 + (b.2 - a.2) * t)
}

fn rounded_rect(cr: &Context, x: f64, y: f64, w: f64, h: f64, r: f64) {
    let r = r.min(w * 0.5).min(h * 0.5).max(0.0);
    cr.new_sub_path();
    cr.arc(x + w - r, y + r, r, -PI * 0.5, 0.0);
    cr.arc(x + w - r, y + h - r, r, 0.0, PI * 0.5);
    cr.arc(x + r, y + h - r, r, PI * 0.5, PI);
    cr.arc(x + r, y + r, r, PI, PI * 1.5);
    cr.close_path();
}

fn ellipse_path(cr: &Context, cx: f64, cy: f64, rx: f64, ry: f64, rot: f64) {
    let _ = cr.save();
    cr.translate(cx, cy);
    cr.rotate(rot);
    cr.scale(rx.max(0.001), ry.max(0.001));
    cr.new_sub_path();
    cr.arc(0.0, 0.0, 1.0, 0.0, TAU);
    let _ = cr.restore();
}

/// Rounded polygon built from quadratic corner trims, matching the contour
/// sampler used by the physics so the hit region tracks what is drawn.
fn rounded_poly_path(cr: &Context, pts: &[[f64; 2]], trim: f64) {
    let n = pts.len();
    if n < 3 {
        return;
    }
    let (entry, exit) = rounded_corners(pts, trim);
    cr.new_sub_path();
    cr.move_to(exit[0][0], exit[0][1]);
    for k in 1..=n {
        let j = k % n;
        cr.line_to(entry[j][0], entry[j][1]);
        let c = pts[j];
        let en = entry[j];
        let ex = exit[j];
        cr.curve_to(
            en[0] + 2.0 / 3.0 * (c[0] - en[0]),
            en[1] + 2.0 / 3.0 * (c[1] - en[1]),
            ex[0] + 2.0 / 3.0 * (c[0] - ex[0]),
            ex[1] + 2.0 / 3.0 * (c[1] - ex[1]),
            ex[0],
            ex[1],
        );
    }
    cr.close_path();
}

// -------------------------------------------------------------------------
// Butter rendering: a soft 3D butter stick
// -------------------------------------------------------------------------

fn draw_butter(cr: &Context, world: &World) -> Result<(), CairoError> {
    let (ex, ey) = world.screen_extents();
    let pal = palette(world.skin);
    draw_trails(cr, world, &pal)?;
    draw_shadow(cr, world, ex, ey)?;

    let mut local = [[0.0; 2]; CONTOUR_POINTS];
    world.contour_local(&mut local);

    cr.save()?;
    cr.translate(HALF, HALF);
    cr.rotate(world.angle);
    draw_block(cr, world, &pal)?;
    if world.phase == Phase::Resting && world.skin.has_face() {
        draw_zzz(cr, world, &pal)?;
    }
    cr.restore()?;
    Ok(())
}

/// Melted-butter smear: consecutive trail samples are stitched into one smooth,
/// tapered liquid ribbon with a soft golden gradient, darker rim and creamy gloss
/// streak, instead of separate beads. Short-lived and drawn under the butter.
fn draw_trails(cr: &Context, world: &World, pal: &Palette) -> Result<(), CairoError> {
    let mut nodes = [TrailNode::default(); MAX_TRAIL];
    let mut n = 0usize;
    for node in world.trail.iter().flatten() {
        if n < MAX_TRAIL {
            nodes[n] = *node;
            n += 1;
        }
    }
    if n == 0 {
        return Ok(());
    }
    // Emission order = ribbon order (insertion sort; tiny fixed array).
    for i in 1..n {
        let key = nodes[i];
        let mut j = i;
        while j > 0 && nodes[j - 1].seq > key.seq {
            nodes[j] = nodes[j - 1];
            j -= 1;
        }
        nodes[j] = key;
    }
    // Stitch every live sample into one ribbon in emission order. Samples can
    // expire slightly out of order (their lifetimes vary a little), so never
    // split the ribbon on a missing sequence number: a gap in the middle would
    // break the smear into separate "beads". Connecting the remaining live
    // neighbours keeps it one smooth liquid smear.
    draw_smear_ribbon(cr, world, pal, &nodes[..n])?;
    Ok(())
}

fn draw_smear_ribbon(
    cr: &Context,
    world: &World,
    pal: &Palette,
    nodes: &[TrailNode],
) -> Result<(), CairoError> {
    const SUB: usize = 4;
    const MAXS: usize = MAX_TRAIL * SUB + 2;
    let n = nodes.len();
    if n == 0 {
        return Ok(());
    }

    // World-anchored trail samples -> window-local coordinates + tapered radii.
    let mut raw = [[0.0; 2]; MAX_TRAIL];
    let mut rad = [0.0f64; MAX_TRAIL];
    let mut sum_t = 0.0f64;
    for i in 0..n {
        let nd = &nodes[i];
        raw[i] = [HALF + (nd.pos[0] - world.pos[0]), HALF + (nd.pos[1] - world.pos[1])];
        let t = (nd.life / nd.max_life.max(1e-4)).clamp(0.0, 1.0) as f64;
        sum_t += t;
        // Fresh butter near the stick is thick; the old tail melts down thin.
        rad[i] = nd.width * (0.18 + 0.88 * t) * (1.0 + 0.20 * (1.0 - t));
    }
    let fade = (sum_t / n as f64).powf(0.55);
    if fade < 0.02 {
        return Ok(());
    }
    let light = mix(pal.top, (1.0, 1.0, 0.94), 0.30);
    let base = pal.mid;
    let deep = mix(pal.low, pal.shade, 0.10);

    // Single young sample: a small rounded drop (still liquid-looking).
    if n == 1 {
        let (x, y) = (raw[0][0], raw[0][1]);
        let r = rad[0].max(1.0);
        ellipse_path(cr, x, y, r * 1.25, r * 0.9, -0.2);
        let g = LinearGradient::new(x - r, y - r, x + r, y + r);
        g.add_color_stop_rgba(0.0, light.0, light.1, light.2, 0.9 * fade);
        g.add_color_stop_rgba(1.0, deep.0, deep.1, deep.2, 0.75 * fade);
        cr.set_source(&g)?;
        cr.fill()?;
        return Ok(());
    }

    // Catmull-Rom smooth centerline with interpolated thickness.
    let mut cen = [[0.0; 2]; MAXS];
    let mut rr = [0.0f64; MAXS];
    let mut m = 0usize;
    for i in 0..n - 1 {
        let p0 = raw[i.saturating_sub(1)];
        let p1 = raw[i];
        let p2 = raw[i + 1];
        let p3 = raw[(i + 2).min(n - 1)];
        for k in 0..SUB {
            if m >= MAXS {
                break;
            }
            let u = k as f64 / SUB as f64;
            let u2 = u * u;
            let u3 = u2 * u;
            let x = 0.5
                * (2.0 * p1[0]
                    + (-p0[0] + p2[0]) * u
                    + (2.0 * p0[0] - 5.0 * p1[0] + 4.0 * p2[0] - p3[0]) * u2
                    + (-p0[0] + 3.0 * p1[0] - 3.0 * p2[0] + p3[0]) * u3);
            let y = 0.5
                * (2.0 * p1[1]
                    + (-p0[1] + p2[1]) * u
                    + (2.0 * p0[1] - 5.0 * p1[1] + 4.0 * p2[1] - p3[1]) * u2
                    + (-p0[1] + 3.0 * p1[1] - 3.0 * p2[1] + p3[1]) * u3);
            cen[m] = [x, y];
            rr[m] = rad[i] + (rad[i + 1] - rad[i]) * u;
            m += 1;
        }
    }
    if m < MAXS {
        cen[m] = raw[n - 1];
        rr[m] = rad[n - 1];
        m += 1;
    }
    if m < 2 {
        return Ok(());
    }

    // Offsets along the normal at each sample.
    let mut left = [[0.0; 2]; MAXS];
    let mut right = [[0.0; 2]; MAXS];
    let mut nrm = [[0.0; 2]; MAXS];
    let mut tan = [[0.0; 2]; MAXS];
    for j in 0..m {
        let a = cen[j.saturating_sub(1)];
        let b = cen[(j + 1).min(m - 1)];
        let mut tx = b[0] - a[0];
        let ty = b[1] - a[1];
        let len = (tx * tx + ty * ty).sqrt();
        if len > 1e-6 {
            tx /= len;
        } else {
            tx = 1.0;
        }
        let ty_n = if len > 1e-6 { ty / len } else { 0.0 };
        let t = [tx, ty_n];
        let nn = [-t[1], t[0]];
        tan[j] = t;
        nrm[j] = nn;
        let r = rr[j].max(0.35);
        left[j] = [cen[j][0] + nn[0] * r, cen[j][1] + nn[1] * r];
        right[j] = [cen[j][0] - nn[0] * r, cen[j][1] - nn[1] * r];
    }

    // Bounds for the liquid gradient.
    let (mut min_x, mut min_y, mut max_x, mut max_y) =
        (f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
    for j in 0..m {
        for p in [left[j], right[j]] {
            min_x = min_x.min(p[0]);
            min_y = min_y.min(p[1]);
            max_x = max_x.max(p[0]);
            max_y = max_y.max(p[1]);
        }
    }

    // Closed ribbon: left side, rounded fat front cap, right side reversed.
    cr.new_sub_path();
    cr.move_to(left[0][0], left[0][1]);
    for p in &left[1..m] {
        cr.line_to(p[0], p[1]);
    }
    let end = cen[m - 1];
    let t_end = tan[m - 1];
    let n_end = nrm[m - 1];
    let r_end = rr[m - 1].max(0.35);
    for (cn, sn) in [(0.5f64, 0.866f64), (0.0, 1.0), (-0.5, 0.866)] {
        cr.line_to(
            end[0] + (n_end[0] * cn + t_end[0] * sn) * r_end,
            end[1] + (n_end[1] * cn + t_end[1] * sn) * r_end,
        );
    }
    for j in (0..m).rev() {
        cr.line_to(right[j][0], right[j][1]);
    }
    // Small rounded tail cap for the oldest, thinnest end.
    let start = cen[0];
    let t_start = tan[0];
    let n_start = nrm[0];
    let r_start = rr[0].max(0.25);
    for (cn, sn) in [(-0.5f64, -0.866f64), (0.0, -1.0), (0.5, -0.866)] {
        cr.line_to(
            start[0] + (-n_start[0] * cn - t_start[0] * sn) * r_start,
            start[1] + (-n_start[1] * cn - t_start[1] * sn) * r_start,
        );
    }
    cr.close_path();

    if max_x - min_x < 1.0 {
        max_x = min_x + 1.0;
    }
    if max_y - min_y < 1.0 {
        max_y = min_y + 1.0;
    }
    let g = LinearGradient::new(min_x, min_y, max_x, max_y);
    g.add_color_stop_rgba(0.0, light.0, light.1, light.2, 0.98 * fade);
    g.add_color_stop_rgba(0.46, base.0, base.1, base.2, 0.96 * fade);
    g.add_color_stop_rgba(1.0, deep.0, deep.1, deep.2, 0.92 * fade);
    cr.set_source(&g)?;
    cr.fill_preserve()?;
    cr.set_source_rgba(pal.shade.0, pal.shade.1, pal.shade.2, 0.52 * fade);
    cr.set_line_width(1.7);
    cr.set_line_join(LineJoin::Round);
    cr.stroke()?;

    // Creamy wet gloss streak riding on the upper-left side of the smear.
    let mut first = 0usize;
    while first < m && rr[first] < 1.1 {
        first += 1;
    }
    let mut last = m;
    while last > first && rr[last - 1] < 1.1 {
        last -= 1;
    }
    if last > first + 1 {
        cr.new_path();
        for j in first..last {
            let r = rr[j];
            let ox = -0.27 * r;
            let oy = -0.30 * r;
            let lx = cen[j][0] + ox + nrm[j][0] * r * 0.30;
            let ly = cen[j][1] + oy + nrm[j][1] * r * 0.30;
            if j == first {
                cr.move_to(lx, ly);
            } else {
                cr.line_to(lx, ly);
            }
        }
        for j in (first..last).rev() {
            let r = rr[j];
            let ox = -0.27 * r;
            let oy = -0.30 * r;
            cr.line_to(cen[j][0] + ox - nrm[j][0] * r * 0.30, cen[j][1] + oy - nrm[j][1] * r * 0.30);
        }
        cr.close_path();
        cr.set_source_rgba(1.0, 0.995, 0.92, 0.68 * fade);
        cr.fill()?;
    }
    Ok(())
}

fn draw_shadow(cr: &Context, world: &World, ex: f64, ey: f64) -> Result<(), CairoError> {
    let h = world.height_above_floor();
    let lift = (h / 300.0).clamp(0.0, 0.65);
    let k = 1.0 - lift * 0.55;
    let rx = ex * (0.90 + 0.08 * lift);
    let ry = 12.0 * (0.72 + 0.28 * k);
    let cy = HALF + ey - 1.0;

    cr.save()?;
    cr.translate(HALF, cy);
    cr.scale(1.0, ry / rx);
    let g = RadialGradient::new(0.0, 0.0, rx * 0.08, 0.0, 0.0, rx);
    g.add_color_stop_rgba(0.0, 0.20, 0.13, 0.05, 0.29 * k);
    g.add_color_stop_rgba(0.55, 0.20, 0.13, 0.05, 0.16 * k);
    g.add_color_stop_rgba(1.0, 0.20, 0.13, 0.05, 0.0);
    cr.set_source(&g)?;
    cr.new_path();
    cr.arc(0.0, 0.0, rx, 0.0, TAU);
    cr.fill()?;
    cr.restore()?;
    Ok(())
}

fn base_segment(
    cr: &Context,
    world: &World,
    a: [f64; 2],
    b: [f64; 2],
    width: f64,
    color: (f64, f64, f64, f64),
) -> Result<(), CairoError> {
    let pa = world.map_base_point(a);
    let pb = world.map_base_point(b);
    cr.new_path();
    cr.move_to(pa[0], pa[1]);
    cr.line_to(pb[0], pb[1]);
    cr.set_line_cap(LineCap::Round);
    cr.set_line_width(width);
    set_color(cr, color);
    cr.stroke()?;
    Ok(())
}

fn top_gloss(
    cr: &Context,
    world: &World,
    a: [f64; 2],
    b: [f64; 2],
    width: f64,
    alpha: f64,
) -> Result<(), CairoError> {
    base_segment(cr, world, a, b, width * 2.1, rgba(1.0, 1.0, 0.93, alpha * 0.20))?;
    base_segment(cr, world, a, b, width, rgba(1.0, 1.0, 0.96, alpha))?;
    Ok(())
}

fn base_curve3(
    cr: &Context,
    world: &World,
    a: [f64; 2],
    b: [f64; 2],
    c: [f64; 2],
    width: f64,
    color: (f64, f64, f64, f64),
) -> Result<(), CairoError> {
    let pa = world.map_base_point(a);
    let pb = world.map_base_point(b);
    let pc = world.map_base_point(c);
    cr.new_path();
    cr.move_to(pa[0], pa[1]);
    cr.curve_to(
        pa[0] + 2.0 / 3.0 * (pb[0] - pa[0]),
        pa[1] + 2.0 / 3.0 * (pb[1] - pa[1]),
        pc[0] + 2.0 / 3.0 * (pb[0] - pc[0]),
        pc[1] + 2.0 / 3.0 * (pb[1] - pc[1]),
        pc[0],
        pc[1],
    );
    cr.set_line_cap(LineCap::Round);
    cr.set_line_join(LineJoin::Round);
    cr.set_line_width(width);
    set_color(cr, color);
    cr.stroke()?;
    Ok(())
}

fn build_smooth_closed_path(cr: &Context, pts: &[[f64; 2]]) {
    let n = pts.len();
    if n < 3 {
        return;
    }
    cr.new_sub_path();
    cr.move_to(pts[0][0], pts[0][1]);
    for i in 0..n {
        let p0 = pts[(i + n - 1) % n];
        let p1 = pts[i];
        let p2 = pts[(i + 1) % n];
        let p3 = pts[(i + 2) % n];
        let c1 = [p1[0] + (p2[0] - p0[0]) / 6.0, p1[1] + (p2[1] - p0[1]) / 6.0];
        let c2 = [p2[0] - (p3[0] - p1[0]) / 6.0, p2[1] - (p3[1] - p1[1]) / 6.0];
        cr.curve_to(c1[0], c1[1], c2[0], c2[1], p2[0], p2[1]);
    }
    cr.close_path();
}

/// Build a face polygon with subdivided, deformed edges and rounded corners only
/// at the real face corners. Subdivision lets bending and dents curve the faces
/// smoothly instead of leaving flat rigid quads.
fn mapped_face_path(cr: &Context, world: &World, corners: &[[f64; 2]], trim: f64, steps: usize) {
    const MAX_B: usize = 48;
    let m = corners.len();
    let mut pts = [[0.0; 2]; MAX_B];
    let mut is_corner = [false; MAX_B];
    let mut n = 0usize;
    let steps = steps.max(1);
    for i in 0..m {
        let a = corners[i];
        let b = corners[(i + 1) % m];
        for k in 0..steps {
            let f = k as f64 / steps as f64;
            let base = [a[0] + (b[0] - a[0]) * f, a[1] + (b[1] - a[1]) * f];
            if n < MAX_B {
                pts[n] = world.map_base_point(base);
                is_corner[n] = k == 0;
                n += 1;
            }
        }
    }
    if n < 3 {
        return;
    }
    let mut entry = [[0.0; 2]; MAX_B];
    let mut exit = [[0.0; 2]; MAX_B];
    for i in 0..n {
        let p = pts[(i + n - 1) % n];
        let c = pts[i];
        let q = pts[(i + 1) % n];
        if is_corner[i] {
            let lin = ((p[0] - c[0]).powi(2) + (p[1] - c[1]).powi(2)).sqrt();
            let lout = ((q[0] - c[0]).powi(2) + (q[1] - c[1]).powi(2)).sqrt();
            let d = trim.min(lin * 0.42).min(lout * 0.42);
            let nx = |vx: f64, vy: f64, len: f64| -> [f64; 2] {
                if len > 1e-9 {
                    [vx / len, vy / len]
                } else {
                    [0.0, 0.0]
                }
            };
            let din = nx(p[0] - c[0], p[1] - c[1], lin);
            let dout = nx(q[0] - c[0], q[1] - c[1], lout);
            entry[i] = [c[0] + din[0] * d, c[1] + din[1] * d];
            exit[i] = [c[0] + dout[0] * d, c[1] + dout[1] * d];
        } else {
            entry[i] = c;
            exit[i] = c;
        }
    }
    cr.new_sub_path();
    cr.move_to(exit[0][0], exit[0][1]);
    for k in 1..=n {
        let j = k % n;
        cr.line_to(entry[j][0], entry[j][1]);
        if is_corner[j] {
            let c = pts[j];
            let en = entry[j];
            let ex = exit[j];
            cr.curve_to(
                en[0] + 2.0 / 3.0 * (c[0] - en[0]),
                en[1] + 2.0 / 3.0 * (c[1] - en[1]),
                ex[0] + 2.0 / 3.0 * (c[0] - ex[0]),
                ex[1] + 2.0 / 3.0 * (c[1] - ex[1]),
                ex[0],
                ex[1],
            );
        } else {
            cr.line_to(exit[j][0], exit[j][1]);
        }
    }
    cr.close_path();
}

fn bevel_edge(
    cr: &Context,
    world: &World,
    a_base: [f64; 2],
    b_base: [f64; 2],
    width: f64,
    alpha: f64,
) -> Result<(), CairoError> {
    const STEPS: usize = 8;
    cr.new_path();
    for k in 0..=STEPS {
        let f = k as f64 / STEPS as f64;
        let base = [a_base[0] + (b_base[0] - a_base[0]) * f, a_base[1] + (b_base[1] - a_base[1]) * f];
        let p = world.map_base_point(base);
        if k == 0 {
            cr.move_to(p[0], p[1]);
        } else {
            cr.line_to(p[0], p[1]);
        }
    }
    cr.set_line_cap(LineCap::Round);
    cr.set_line_join(LineJoin::Round);
    cr.set_line_width(width);
    cr.set_source_rgba(1.0, 0.995, 0.90, alpha);
    cr.stroke()?;
    Ok(())
}

/// Soft concave shading at the thumb dent so an inward press reads clearly on
/// the 3D faces (shadow on the upper-left inside, light on the lower-right rim).
fn draw_dimple(
    cr: &Context,
    world: &World,
    pal: &Palette,
    contour: &[[f64; 2]; CONTOUR_POINTS],
    ext_x: f64,
    ext_y: f64,
) -> Result<(), CairoError> {
    let strength = (world.knead * 0.88 + norm2(world.dent) / 46.0).clamp(0.0, 1.0);
    if strength < 0.015 {
        return Ok(());
    }
    let base_c = [world.dent_pos[0] * ext_x, world.dent_pos[1] * ext_y];
    let c = world.map_base_point(base_c);
    let radius = (ext_x.min(ext_y) * 0.62).clamp(34.0, 54.0) * (0.86 + 0.14 * strength);

    cr.save()?;
    build_smooth_closed_path(cr, contour);
    cr.clip();

    // Inward shadow, biased toward the upper-left.
    let sx = c[0] - radius * 0.10;
    let sy = c[1] - radius * 0.12;
    let sh = RadialGradient::new(sx, sy, radius * 0.04, sx, sy, radius);
    sh.add_color_stop_rgba(0.0, pal.shade.0, pal.shade.1, pal.shade.2, 0.34 * strength);
    sh.add_color_stop_rgba(0.55, pal.shade.0, pal.shade.1, pal.shade.2, 0.15 * strength);
    sh.add_color_stop_rgba(1.0, pal.shade.0, pal.shade.1, pal.shade.2, 0.0);
    cr.set_source(&sh)?;
    cr.new_path();
    cr.arc(sx, sy, radius, 0.0, TAU);
    cr.fill()?;

    // Soft reflected light on the opposite side of the dent.
    let hx = c[0] + radius * 0.22;
    let hy = c[1] + radius * 0.24;
    let hr = radius * 0.56;
    let hl = RadialGradient::new(hx, hy, 0.0, hx, hy, hr);
    hl.add_color_stop_rgba(0.0, 1.0, 0.99, 0.88, 0.34 * strength);
    hl.add_color_stop_rgba(0.6, 1.0, 0.99, 0.88, 0.10 * strength);
    hl.add_color_stop_rgba(1.0, 1.0, 0.99, 0.88, 0.0);
    cr.set_source(&hl)?;
    cr.new_path();
    cr.arc(hx, hy, hr, 0.0, TAU);
    cr.fill()?;
    cr.restore()?;
    Ok(())
}

#[inline]
fn norm2(v: [f64; 2]) -> f64 {
    (v[0] * v[0] + v[1] * v[1]).sqrt()
}

fn draw_block(cr: &Context, world: &World, pal: &Palette) -> Result<(), CairoError> {
    let skin = world.skin;
    let g = geometry(skin);
    let (ext_x, ext_y) = (g.ext[0], g.ext[1]);

    let mut contour = [[0.0; 2]; CONTOUR_POINTS];
    world.contour_local(&mut contour);

    // Soft melting pool peeking out from under the melty stick.
    if skin == Skin::Melty {
        cr.save()?;
        cr.translate(0.0, 4.5);
        cr.scale(1.035, 1.035);
        build_smooth_closed_path(cr, &contour);
        cr.set_source_rgba(pal.pool.0, pal.pool.1, pal.pool.2, 0.235);
        cr.fill()?;
        cr.restore()?;
    }

    // Silhouette underlay: the warm bevel color visible where rounded faces meet.
    build_smooth_closed_path(cr, &contour);
    cr.set_source_rgba(pal.bevel.0, pal.bevel.1, pal.bevel.2, 1.0);
    cr.fill()?;

    // ---- Right end face (shaded) ----
    mapped_face_path(cr, world, &g.right, g.face_round * 0.85, 6);
    cr.save()?;
    cr.clip();
    let r_top = world.map_base_point(g.right[1]);
    let r_bot = world.map_base_point(g.right[2]);
    let gr = LinearGradient::new(r_top[0], r_top[1], r_bot[0] + 2.0, r_bot[1]);
    gr.add_color_stop_rgb(0.0, pal.side_hi.0, pal.side_hi.1, pal.side_hi.2);
    gr.add_color_stop_rgb(0.55, pal.side_lo.0, pal.side_lo.1, pal.side_lo.2);
    gr.add_color_stop_rgb(1.0, pal.shade.0, pal.shade.1, pal.shade.2);
    cr.set_source(&gr)?;
    cr.rectangle(-ext_x * 2.5, -ext_y * 2.5, ext_x * 5.0, ext_y * 5.0);
    cr.fill()?;
    let sheen = LinearGradient::new(r_top[0], r_top[1], r_bot[0], r_bot[1]);
    sheen.add_color_stop_rgba(0.0, 1.0, 0.96, 0.80, 0.22);
    sheen.add_color_stop_rgba(0.5, 1.0, 0.96, 0.80, 0.05);
    sheen.add_color_stop_rgba(1.0, 1.0, 0.96, 0.80, 0.0);
    cr.set_source(&sheen)?;
    cr.rectangle(-ext_x * 2.5, -ext_y * 2.5, ext_x * 5.0, ext_y * 5.0);
    cr.fill()?;
    cr.restore()?;

    // ---- Top face (bright, glossy) ----
    mapped_face_path(cr, world, &g.top, g.face_round, 6);
    cr.save()?;
    cr.clip();
    let t_a = world.map_base_point(g.top[0]);
    let t_b = world.map_base_point(g.top[2]);
    let gt = LinearGradient::new(t_a[0], t_a[1], t_b[0], t_b[1]);
    let t_hi = mix(pal.top, (1.0, 1.0, 1.0), 0.32);
    let t_lo = mix(pal.top, pal.mid, 0.62);
    gt.add_color_stop_rgb(0.0, t_hi.0, t_hi.1, t_hi.2);
    gt.add_color_stop_rgb(0.48, pal.top.0, pal.top.1, pal.top.2);
    gt.add_color_stop_rgb(1.0, t_lo.0, t_lo.1, t_lo.2);
    cr.set_source(&gt)?;
    cr.rectangle(-ext_x * 2.5, -ext_y * 2.5, ext_x * 5.0, ext_y * 5.0);
    cr.fill()?;

    let top_c = world.map_base_point([0.0, (g.top[0][1] + g.top[2][1]) * 0.5]);
    let glow = RadialGradient::new(top_c[0], top_c[1], 2.0, top_c[0], top_c[1], ext_x * 0.95);
    glow.add_color_stop_rgba(0.0, 1.0, 1.0, 0.94, 0.38);
    glow.add_color_stop_rgba(0.6, 1.0, 1.0, 0.92, 0.10);
    glow.add_color_stop_rgba(1.0, 1.0, 1.0, 0.90, 0.0);
    cr.set_source(&glow)?;
    cr.rectangle(-ext_x * 2.5, -ext_y * 2.5, ext_x * 5.0, ext_y * 5.0);
    cr.fill()?;

    let top_cy = (g.top[0][1] + g.top[2][1]) * 0.5;
    match skin {
        Skin::Classic => {
            top_gloss(cr, world, [-46.0, top_cy - 5.0], [-8.0, top_cy - 1.0], 7.4, 0.55)?;
            top_gloss(cr, world, [2.0, top_cy - 3.0], [18.0, top_cy - 2.0], 5.8, 0.34)?;
        }
        Skin::Minimal => {
            base_curve3(
                cr,
                world,
                [-38.0, top_cy - 3.0],
                [-6.0, top_cy + 4.0],
                [32.0, top_cy - 1.0],
                2.5,
                with_alpha(pal.shade, 0.24),
            )?;
            base_curve3(
                cr,
                world,
                [-38.0, top_cy - 5.2],
                [-6.0, top_cy + 1.8],
                [32.0, top_cy - 3.2],
                1.35,
                rgba(1.0, 0.995, 0.90, 0.62),
            )?;
            base_curve3(
                cr,
                world,
                [-32.0, top_cy + 8.0],
                [-2.0, top_cy + 13.0],
                [24.0, top_cy + 9.0],
                2.2,
                with_alpha(pal.shade, 0.20),
            )?;
            base_curve3(
                cr,
                world,
                [-32.0, top_cy + 6.0],
                [-2.0, top_cy + 11.0],
                [24.0, top_cy + 7.0],
                1.25,
                rgba(1.0, 0.995, 0.90, 0.56),
            )?;
            top_gloss(cr, world, [-52.0, top_cy - 9.0], [-34.0, top_cy - 6.0], 4.2, 0.44)?;
        }
        Skin::Melty => {
            top_gloss(cr, world, [-42.0, top_cy - 4.0], [-8.0, top_cy - 1.0], 7.2, 0.56)?;
            top_gloss(cr, world, [3.0, top_cy - 2.0], [17.0, top_cy - 1.0], 5.4, 0.35)?;
        }
    }
    bevel_edge(cr, world, g.top[3], g.top[2], 1.8, 0.28)?;
    cr.restore()?;

    // ---- Front face (hero face, warm golden) ----
    mapped_face_path(cr, world, &g.front[..g.front_n], g.face_round, 6);
    cr.save()?;
    cr.clip();
    let f_a = world.map_base_point(g.front[0]);
    let f_b = world.map_base_point(g.front[2]);
    let gf = LinearGradient::new(f_a[0], f_a[1] - 8.0, f_b[0], f_b[1] + 8.0);
    let f_top = mix(pal.top, pal.mid, 0.42);
    gf.add_color_stop_rgb(0.0, f_top.0, f_top.1, f_top.2);
    gf.add_color_stop_rgb(0.36, pal.mid.0, pal.mid.1, pal.mid.2);
    gf.add_color_stop_rgb(1.0, pal.low.0, pal.low.1, pal.low.2);
    cr.set_source(&gf)?;
    cr.rectangle(-ext_x * 2.5, -ext_y * 2.5, ext_x * 5.0, ext_y * 5.0);
    cr.fill()?;

    let glow_c = world.map_base_point([
        g.face_center[0] - g.width_half * 0.32,
        g.front[0][1] + g.front_height * 0.30,
    ]);
    let fglow = RadialGradient::new(glow_c[0], glow_c[1], 2.0, glow_c[0], glow_c[1], ext_x * 0.84);
    fglow.add_color_stop_rgba(0.0, 1.0, 0.99, 0.86, 0.34);
    fglow.add_color_stop_rgba(0.55, 1.0, 0.98, 0.82, 0.10);
    fglow.add_color_stop_rgba(1.0, 1.0, 0.98, 0.82, 0.0);
    cr.set_source(&fglow)?;
    cr.rectangle(-ext_x * 2.5, -ext_y * 2.5, ext_x * 5.0, ext_y * 5.0);
    cr.fill()?;

    let under = LinearGradient::new(0.0, ext_y * 0.02, 0.0, ext_y * 1.08);
    let under_a = if skin == Skin::Melty { 0.40 } else { 0.28 };
    under.add_color_stop_rgba(0.0, pal.shade.0, pal.shade.1, pal.shade.2, 0.0);
    under.add_color_stop_rgba(1.0, pal.shade.0, pal.shade.1, pal.shade.2, under_a);
    cr.set_source(&under)?;
    cr.rectangle(-ext_x * 2.5, -ext_y * 2.5, ext_x * 5.0, ext_y * 5.0);
    cr.fill()?;

    if skin == Skin::Melty {
        let pool_c = world.map_base_point([g.face_center[0], g.front[3][1] + g.sag * 0.25]);
        let pl = RadialGradient::new(pool_c[0], pool_c[1], 2.0, pool_c[0], pool_c[1], g.width_half * 0.72);
        pl.add_color_stop_rgba(0.0, pal.shade.0, pal.shade.1, pal.shade.2, 0.34);
        pl.add_color_stop_rgba(0.6, pal.shade.0, pal.shade.1, pal.shade.2, 0.12);
        pl.add_color_stop_rgba(1.0, pal.shade.0, pal.shade.1, pal.shade.2, 0.0);
        cr.set_source(&pl)?;
        cr.rectangle(-ext_x * 2.5, -ext_y * 2.5, ext_x * 5.0, ext_y * 5.0);
        cr.fill()?;
    }

    // Soft top-edge inner light and a small specular dab on the front-left.
    let x_fl = g.front[0][0];
    let x_fr = g.front[1][0];
    let y_ft = g.front[0][1];
    base_segment(
        cr,
        world,
        [x_fl + g.face_round + 4.0, y_ft + 2.6],
        [x_fr - g.face_round - 4.0, y_ft + 2.6],
        2.0,
        rgba(1.0, 0.995, 0.92, 0.30),
    )?;
    let hl_y = y_ft + if skin == Skin::Melty { 9.5 } else { 12.5 };
    base_segment(
        cr,
        world,
        [x_fl + 15.0, hl_y + 2.0],
        [x_fl + 34.0, hl_y - 1.0],
        4.8,
        rgba(1.0, 1.0, 0.95, 0.42),
    )?;
    cr.restore()?;

    // ---- Thumb-dent shading clipped to the silhouette ----
    draw_dimple(cr, world, pal, &contour, ext_x, ext_y)?;

    // ---- Soft bevel highlights on the three shared ridges ----
    cr.save()?;
    build_smooth_closed_path(cr, &contour);
    cr.clip();
    bevel_edge(cr, world, g.top[1], g.top[2], 1.9, 0.26)?; // top / right
    bevel_edge(cr, world, g.top[0], g.top[1], 2.1, 0.46)?; // top / front
    bevel_edge(cr, world, g.front[1], g.front[2], 1.85, 0.28)?; // front / right
    cr.restore()?;

    // ---- Face on the front face (features follow bow + dents) ----
    if skin.has_face() {
        draw_face(cr, world, pal)?;
    }

    // Crisp soft outline around the whole silhouette (matches the hit contour).
    build_smooth_closed_path(cr, &contour);
    let outline = LinearGradient::new(-ext_x, -ext_y, ext_x, ext_y);
    outline.add_color_stop_rgba(0.0, pal.outline.0, pal.outline.1, pal.outline.2, 0.85);
    outline.add_color_stop_rgba(0.5, pal.outline.0, pal.outline.1, pal.outline.2, 0.78);
    outline.add_color_stop_rgba(1.0, pal.shade.0, pal.shade.1, pal.shade.2, 0.88);
    cr.set_source(&outline)?;
    cr.set_line_width(1.7);
    cr.set_line_join(LineJoin::Round);
    cr.stroke()?;
    Ok(())
}

fn face_matrix(world: &World, ext_x: f64, ext_y: f64) -> Matrix {
    let sx = 1.0 + world.squash;
    let sy = 1.0 / sx;
    let sf = -world.shear * ext_x * 0.32 / ext_y;
    let sb: StretchBasis = world.stretch_basis();

    let l00 = sb.xx * sx;
    let l01 = sb.xy * sy;
    let l10 = sb.xy * sx;
    let l11 = sb.yy * sy;

    // M = (L3 * L2) * L1, where L1 applies the shear x' = x + sf*y.
    let m00 = l00;
    let m01 = l00 * sf + l01;
    let m10 = l10;
    let m11 = l10 * sf + l11;
    Matrix::new(m00, m10, m01, m11, 0.0, 0.0)
}

fn draw_face(cr: &Context, world: &World, pal: &Palette) -> Result<(), CairoError> {
    let g = geometry(world.skin);
    let classic = world.skin == Skin::Classic;
    let expr = world.expression();
    let m = face_matrix(world, g.ext[0], g.ext[1]);
    let det = m.xx() * m.yy() - m.xy() * m.yx();
    let (inv_xx, inv_xy, inv_yx, inv_yy) = if det.abs() > 1e-6 {
        (m.yy() / det, -m.xy() / det, -m.yx() / det, m.xx() / det)
    } else {
        (1.0, 0.0, 0.0, 1.0)
    };

    cr.save()?;
    cr.transform(m);
    cr.translate(g.face_center[0], g.face_center[1]);
    let fs = if classic { 1.16 } else { 1.05 };
    cr.scale(fs, fs);

    // Warp facial features by the nonlinear part of the deformation (local
    // kneading, bowing) so the face sinks and bends with the soft surface.
    let delta = |rx: f64, ry: f64| -> (f64, f64) {
        let base = [g.face_center[0] + rx, g.face_center[1] + ry];
        let ed = world.extra_disp_base(base);
        let bx = inv_xx * ed[0] + inv_xy * ed[1];
        let by = inv_yx * ed[0] + inv_yy * ed[1];
        (bx * fs, by * fs)
    };

    // Offsets are relative to the centre of the tall front face.
    let (eye_x, eye_y, mouth_y, cheek_x, cheek_y) = if classic {
        (25.5, -6.0, 21.0, 39.0, 12.0)
    } else {
        (25.5, -2.0, 20.0, 41.0, 10.0)
    };
    let eye_rx = if classic { 5.8 } else { 5.3 };
    let eye_ry = if classic { 8.3 } else { 7.3 };
    let ink = with_alpha(pal.ink, 0.96);

    let d_eye_l = delta(-eye_x, eye_y);
    let d_eye_r = delta(eye_x, eye_y);

    // Cheeks first, under the eyes and mouth.
    let cheek_alpha = match expr {
        Expression::Happy => 0.50,
        Expression::Squeezed => 0.52,
        Expression::Surprised => 0.30,
        Expression::Sleeping => 0.24,
        Expression::Content => 0.38,
    };
    for sign in [-1.0, 1.0] {
        let d = delta(sign * cheek_x, cheek_y);
        draw_cheek(cr, sign * cheek_x + d.0, cheek_y + d.1, pal.blush, cheek_alpha)?;
    }

    let lx = -eye_x + d_eye_l.0;
    let ly = eye_y + d_eye_l.1;
    let rx = eye_x + d_eye_r.0;
    let ry = eye_y + d_eye_r.1;

    match expr {
        Expression::Content => {
            if classic {
                draw_dot_eye(cr, lx, ly, eye_rx, eye_ry, ink)?;
                draw_dot_eye(cr, rx, ry, eye_rx, eye_ry, ink)?;
            } else {
                draw_arc_eye(cr, lx, ly, 6.3, false, ink, 2.3)?;
                draw_arc_eye(cr, rx, ry, 6.3, false, ink, 2.3)?;
            }
        }
        Expression::Happy => {
            let r = if classic { 6.6 } else { 6.3 };
            draw_arc_eye(cr, lx, ly + 1.0, r, true, ink, 2.45)?;
            draw_arc_eye(cr, rx, ry + 1.0, r, true, ink, 2.45)?;
        }
        Expression::Sleeping => {
            draw_arc_eye(cr, lx, ly - 0.5, 6.0, false, ink, 2.3)?;
            draw_arc_eye(cr, rx, ry - 0.5, 6.0, false, ink, 2.3)?;
        }
        Expression::Squeezed => {
            draw_squeezed_eye(cr, lx, ly, false, ink)?;
            draw_squeezed_eye(cr, rx, ry, true, ink)?;
        }
        Expression::Surprised => {
            draw_dot_eye(cr, lx, ly, eye_rx + 0.6, eye_ry + 1.1, ink)?;
            draw_dot_eye(cr, rx, ry, eye_rx + 0.6, eye_ry + 1.1, ink)?;
        }
    }

    let d_mouth = delta(0.0, mouth_y);
    cr.save()?;
    cr.translate(d_mouth.0, d_mouth.1);
    draw_mouth(cr, expr, classic, mouth_y, ink, pal.blush)?;
    cr.restore()?;
    cr.restore()?;
    Ok(())
}

fn draw_cheek(
    cr: &Context,
    x: f64,
    y: f64,
    blush: (f64, f64, f64),
    alpha: f64,
) -> Result<(), CairoError> {
    cr.save()?;
    cr.translate(x, y);
    cr.scale(1.0, 0.50);
    let g = RadialGradient::new(0.0, 0.0, 0.0, 0.0, 0.0, 16.0);
    g.add_color_stop_rgba(0.0, blush.0, blush.1, blush.2, alpha);
    g.add_color_stop_rgba(0.55, blush.0, blush.1, blush.2, alpha * 0.48);
    g.add_color_stop_rgba(1.0, blush.0, blush.1, blush.2, 0.0);
    cr.set_source(&g)?;
    cr.new_path();
    cr.arc(0.0, 0.0, 16.0, 0.0, TAU);
    cr.fill()?;
    cr.restore()?;
    Ok(())
}

fn draw_dot_eye(
    cr: &Context,
    x: f64,
    y: f64,
    rx: f64,
    ry: f64,
    ink: (f64, f64, f64, f64),
) -> Result<(), CairoError> {
    ellipse_path(cr, x, y, rx, ry, 0.0);
    set_color(cr, ink);
    cr.fill()?;

    // Bright catch-light and a smaller secondary glint.
    ellipse_path(cr, x - rx * 0.28, y - ry * 0.32, rx * 0.34, ry * 0.30, -0.2);
    cr.set_source_rgba(1.0, 1.0, 0.98, 0.94);
    cr.fill()?;
    ellipse_path(cr, x + rx * 0.28, y + ry * 0.36, rx * 0.16, ry * 0.15, 0.0);
    cr.set_source_rgba(1.0, 1.0, 0.98, 0.55);
    cr.fill()?;
    Ok(())
}

fn draw_arc_eye(
    cr: &Context,
    x: f64,
    y: f64,
    radius: f64,
    happy_arch: bool,
    ink: (f64, f64, f64, f64),
    width: f64,
) -> Result<(), CairoError> {
    cr.new_path();
    if happy_arch {
        // "∩" happy eyes.
        cr.arc(x, y, radius, PI + 0.34, TAU - 0.34);
    } else {
        // "∪" closed, relaxed eyes.
        cr.save()?;
        cr.translate(x, y - radius * 0.15);
        cr.scale(1.0, 0.92);
        cr.arc(0.0, 0.0, radius, 0.16 * PI, 0.84 * PI);
        cr.restore()?;
    }
    set_color(cr, ink);
    cr.set_line_width(width);
    cr.set_line_cap(LineCap::Round);
    cr.set_line_join(LineJoin::Round);
    cr.stroke()?;
    Ok(())
}

fn draw_squeezed_eye(
    cr: &Context,
    x: f64,
    y: f64,
    right_side: bool,
    ink: (f64, f64, f64, f64),
) -> Result<(), CairoError> {
    let s = if right_side { -1.0 } else { 1.0 };
    cr.new_path();
    cr.move_to(x - 5.6 * s, y - 5.2);
    cr.line_to(x + 3.8 * s, y);
    cr.line_to(x - 5.6 * s, y + 5.2);
    set_color(cr, ink);
    cr.set_line_width(2.45);
    cr.set_line_cap(LineCap::Round);
    cr.set_line_join(LineJoin::Round);
    cr.stroke()?;
    Ok(())
}

fn draw_mouth(
    cr: &Context,
    expr: Expression,
    classic: bool,
    y: f64,
    ink: (f64, f64, f64, f64),
    blush: (f64, f64, f64),
) -> Result<(), CairoError> {
    cr.set_line_cap(LineCap::Round);
    cr.set_line_join(LineJoin::Round);
    match expr {
        Expression::Content => {
            if classic {
                draw_omega(cr, y, 3.75, ink, 2.0)?;
            } else {
                // A small contented smile for the melty stick.
                cr.new_path();
                cr.arc(0.0, y - 2.2, 4.8, 0.22 * PI, 0.78 * PI);
                set_color(cr, ink);
                cr.set_line_width(2.0);
                cr.stroke()?;
            }
        }
        Expression::Sleeping => {
            draw_omega(cr, y, 3.0, ink, 1.85)?;
        }
        Expression::Happy => {
            // Open "D" smile with a tiny tongue.
            cr.new_path();
            cr.move_to(-5.9, y - 1.8);
            cr.curve_to(-5.2, y + 5.9, 5.2, y + 5.9, 5.9, y - 1.8);
            cr.close_path();
            set_color(cr, ink);
            cr.fill_preserve()?;
            cr.save()?;
            cr.clip();
            ellipse_path(cr, 0.0, y + 3.6, 3.4, 2.1, 0.0);
            cr.set_source_rgba(1.0, 0.52, 0.47, 0.95);
            cr.fill()?;
            cr.restore()?;
        }
        Expression::Surprised => {
            ellipse_path(cr, 0.0, y + 1.6, 2.9, 3.9, 0.0);
            set_color(cr, ink);
            cr.fill()?;
            ellipse_path(cr, -0.9, y + 0.2, 0.8, 1.0, 0.0);
            cr.set_source_rgba(1.0, 1.0, 0.98, 0.32);
            cr.fill()?;
        }
        Expression::Squeezed => {
            cr.new_path();
            cr.move_to(-4.2, y + 1.3);
            cr.curve_to(-1.9, y - 2.2, 1.9, y - 2.2, 4.2, y + 1.3);
            set_color(cr, ink);
            cr.set_line_width(2.1);
            cr.stroke()?;
        }
    }
    let _ = blush;
    Ok(())
}

fn draw_omega(
    cr: &Context,
    y: f64,
    r: f64,
    ink: (f64, f64, f64, f64),
    width: f64,
) -> Result<(), CairoError> {
    set_color(cr, ink);
    cr.set_line_width(width);
    cr.new_path();
    cr.arc(-r, y, r, 0.0, PI);
    cr.stroke()?;
    cr.new_path();
    cr.arc(r, y, r, 0.0, PI);
    cr.stroke()?;
    Ok(())
}

fn draw_zzz(cr: &Context, world: &World, pal: &Palette) -> Result<(), CairoError> {
    let (ex, ey) = world.skin.dims();
    let ink = pal.ink;
    // Hand-drawn vector z's (no font loading needed while resting).
    let items: [(f64, f64, f64, f64, f64); 3] = [
        (ex * 0.62, -ey - 11.0, 14.0, 0.92, -0.10),
        (ex * 0.82, -ey - 28.0, 10.8, 0.78, 0.10),
        (ex * 0.94, -ey - 42.0, 8.0, 0.62, 0.18),
    ];
    for (x, y, size, alpha, rot) in items {
        let w = size * 0.72;
        let h = size * 0.80;
        let stroke = size * 0.24;
        cr.save()?;
        cr.translate(x, y);
        cr.rotate(rot);
        cr.set_line_cap(LineCap::Round);
        cr.set_line_join(LineJoin::Round);
        let z_path = |cr: &Context| {
            cr.new_path();
            cr.move_to(-w * 0.5, -h * 0.5);
            cr.line_to(w * 0.5, -h * 0.5);
            cr.line_to(-w * 0.5, h * 0.5);
            cr.line_to(w * 0.5, h * 0.5);
        };
        // Warm outline first, then the cream letter body.
        z_path(cr);
        cr.set_source_rgba(ink.0, ink.1, ink.2, (alpha * 0.72).min(0.72));
        cr.set_line_width(stroke + 1.9);
        cr.stroke()?;
        z_path(cr);
        cr.set_source_rgba(1.0, 0.965, 0.84, alpha);
        cr.set_line_width(stroke);
        cr.stroke()?;
        cr.restore()?;
    }
    Ok(())
}

// -------------------------------------------------------------------------
// Context menu
// -------------------------------------------------------------------------

const MENU_INK: (f64, f64, f64) = (0.345, 0.250, 0.170);
const MENU_MUTED: (f64, f64, f64) = (0.560, 0.470, 0.375);
const MENU_ACCENT: (f64, f64, f64) = (0.545, 0.385, 0.165);
const MENU_ACCENT_SOFT: (f64, f64, f64) = (0.700, 0.500, 0.200);

fn set_font(cr: &Context, size: f64, bold: bool) {
    cr.select_font_face(
        "DejaVu Sans",
        FontSlant::Normal,
        if bold { FontWeight::Bold } else { FontWeight::Normal },
    );
    cr.set_font_size(size);
}

fn text_width(cr: &Context, text: &str, size: f64, bold: bool) -> Result<f64, CairoError> {
    set_font(cr, size, bold);
    let ext = cr.text_extents(text)?;
    Ok(ext.x_advance())
}

fn draw_text(
    cr: &Context,
    text: &str,
    x: f64,
    baseline: f64,
    size: f64,
    bold: bool,
    color: (f64, f64, f64, f64),
) -> Result<f64, CairoError> {
    set_font(cr, size, bold);
    set_color(cr, color);
    cr.move_to(x, baseline);
    cr.show_text(text)?;
    let ext = cr.text_extents(text)?;
    Ok(ext.x_advance())
}

fn draw_spaced_text(
    cr: &Context,
    text: &str,
    x: f64,
    baseline: f64,
    size: f64,
    spacing: f64,
    color: (f64, f64, f64, f64),
) -> Result<(), CairoError> {
    set_font(cr, size, true);
    set_color(cr, color);
    let mut cursor = x;
    for ch in text.chars() {
        let s = ch.to_string();
        cr.move_to(cursor, baseline);
        cr.show_text(&s)?;
        cursor += cr.text_extents(&s)?.x_advance() + spacing;
    }
    Ok(())
}

fn draw_menu(
    cr: &Context,
    world: &World,
    ui: &UiState,
    ox: f64,
    oy: f64,
) -> Result<(), CairoError> {
    // Soft layered drop shadow.
    for i in (1..=6).rev() {
        let grow = i as f64 * 2.3;
        let alpha = 0.030 * (1.0 - (i as f64 - 1.0) / 6.5);
        rounded_rect(
            cr,
            ox - grow * 0.50,
            oy - grow * 0.22 + 5.0 + grow * 0.35,
            MENU_W + grow,
            MENU_H + grow * 0.55,
            17.0 + grow * 0.4,
        );
        cr.set_source_rgba(0.22, 0.14, 0.06, alpha);
        cr.fill()?;
    }

    // Creamy paper panel.
    rounded_rect(cr, ox, oy, MENU_W, MENU_H, 16.0);
    let panel = LinearGradient::new(0.0, oy, 0.0, oy + MENU_H);
    panel.add_color_stop_rgb(0.0, 1.0, 0.992, 0.965);
    panel.add_color_stop_rgb(1.0, 1.0, 0.958, 0.885);
    cr.set_source(&panel)?;
    cr.fill_preserve()?;
    cr.set_source_rgba(0.760, 0.630, 0.450, 0.42);
    cr.set_line_width(1.0);
    cr.stroke()?;

    // Section caption.
    draw_spaced_text(
        cr,
        "STYLE",
        ox + PAD + 10.0,
        oy + PAD + 13.0,
        8.8,
        1.25,
        with_alpha(MENU_MUTED, 0.88),
    )?;

    // Dividers.
    for dy in divider_ys() {
        let y = oy + dy + 0.5;
        cr.new_path();
        cr.move_to(ox + 13.0, y);
        cr.line_to(ox + MENU_W - 13.0, y);
        cr.set_source_rgba(0.760, 0.650, 0.500, 0.32);
        cr.set_line_width(1.0);
        cr.stroke()?;
    }

    for row in menu_layout(ox, oy) {
        let selected = matches!(row.action, MenuAction::Skin(s) if s == world.skin);
        let hovered = ui.hovered == Some(row.action);
        let pressed = ui.pressed == Some(row.action) && hovered;

        if hovered || selected {
            rounded_rect(cr, row.x, row.y + 1.0, row.w, row.h - 2.0, 9.0);
            if pressed {
                cr.set_source_rgba(0.955, 0.885, 0.760, 0.92);
            } else if selected {
                cr.set_source_rgba(1.0, 0.895, 0.605, if hovered { 0.92 } else { 0.78 });
            } else {
                cr.set_source_rgba(0.965, 0.925, 0.865, 0.78);
            }
            cr.fill()?;
        }

        let cy = row.y + row.h * 0.5;
        let icon_cx = row.x + 21.0;
        let text_x = row.x + 43.0;
        let right = row.x + row.w - 12.0;
        let baseline = cy + 4.2;

        match row.action {
            MenuAction::Skin(skin) => {
                draw_skin_chip(cr, skin, icon_cx, cy, selected)?;
                let color = if selected {
                    with_alpha(MENU_INK, 1.0)
                } else {
                    with_alpha(MENU_INK, 0.88)
                };
                draw_text(cr, skin.label(), text_x, baseline, 12.3, selected, color)?;
                if selected {
                    draw_check(cr, right - 8.0, cy, MENU_ACCENT);
                }
            }
            MenuAction::ToggleSound => {
                draw_speaker_icon(cr, icon_cx, cy, ui.sound_on)?;
                draw_text(cr, "Sound", text_x, baseline, 12.3, false, with_alpha(MENU_INK, 0.90))?;
                draw_switch(cr, right - 16.0, cy, ui.sound_on)?;
            }
            MenuAction::ToggleMode => {
                draw_mode_icon(cr, icon_cx, cy, world.mode)?;
                draw_text(cr, "Mode", text_x, baseline, 12.3, false, with_alpha(MENU_INK, 0.90))?;
                draw_mode_badge(cr, right, cy, world.mode)?;
            }
            MenuAction::Hide => {
                draw_tuck_icon(cr, icon_cx, cy, MENU_ACCENT_SOFT)?;
                draw_text(
                    cr,
                    hide_label(world.mode),
                    text_x,
                    baseline,
                    12.3,
                    false,
                    with_alpha(MENU_INK, 0.90),
                )?;
            }
            MenuAction::Quit => {
                draw_quit_icon(cr, icon_cx, cy)?;
                draw_text(
                    cr,
                    "Quit",
                    text_x,
                    baseline,
                    12.3,
                    false,
                    rgba(0.58, 0.345, 0.275, 0.95),
                )?;
            }
        }
    }
    Ok(())
}

fn draw_check(cr: &Context, cx: f64, cy: f64, color: (f64, f64, f64)) {
    cr.save().ok();
    cr.translate(cx, cy);
    cr.new_path();
    cr.move_to(-4.8, 0.2);
    cr.line_to(-1.2, 3.8);
    cr.line_to(5.0, -3.8);
    cr.set_source_rgb(color.0, color.1, color.2);
    cr.set_line_width(2.1);
    cr.set_line_cap(LineCap::Round);
    cr.set_line_join(LineJoin::Round);
    cr.stroke().ok();
    cr.restore().ok();
}

fn draw_switch(cr: &Context, cx: f64, cy: f64, on: bool) -> Result<(), CairoError> {
    let w = 34.0;
    let h = 19.0;
    rounded_rect(cr, cx - w * 0.5, cy - h * 0.5, w, h, h * 0.5);
    if on {
        cr.set_source_rgba(0.965, 0.770, 0.300, 0.95);
    } else {
        cr.set_source_rgba(0.880, 0.825, 0.750, 0.95);
    }
    cr.fill_preserve()?;
    cr.set_source_rgba(0.450, 0.335, 0.200, 0.16);
    cr.set_line_width(1.0);
    cr.stroke()?;

    let kx = cx + if on { 7.5 } else { -7.5 };
    ellipse_path(cr, kx, cy + 1.0, 7.3, 7.3, 0.0);
    cr.set_source_rgba(0.35, 0.24, 0.10, 0.16);
    cr.fill()?;
    ellipse_path(cr, kx, cy, 6.9, 6.9, 0.0);
    cr.set_source_rgba(1.0, 0.995, 0.975, 1.0);
    cr.fill()?;
    ellipse_path(cr, kx - 2.0, cy - 2.2, 2.3, 1.6, -0.4);
    cr.set_source_rgba(1.0, 1.0, 1.0, 0.9);
    cr.fill()?;
    Ok(())
}

fn draw_mode_badge(cr: &Context, right: f64, cy: f64, mode: Mode) -> Result<(), CairoError> {
    let label = mode.label();
    let size = 10.2;
    let tw = text_width(cr, label, size, true)?;
    let w = tw + 16.0;
    let h = 21.0;
    let x = right - w;
    rounded_rect(cr, x, cy - h * 0.5, w, h, h * 0.5);
    cr.set_source_rgba(0.955, 0.905, 0.810, 0.95);
    cr.fill()?;
    draw_text(
        cr,
        label,
        x + 8.0,
        cy + 3.6,
        size,
        true,
        with_alpha(MENU_ACCENT, 0.95),
    )?;
    Ok(())
}

fn draw_skin_chip(cr: &Context, skin: Skin, cx: f64, cy: f64, _selected: bool) -> Result<(), CairoError> {
    let pal = palette(skin);
    cr.save()?;
    cr.translate(cx, cy);
    cr.set_line_join(LineJoin::Round);
    cr.set_line_cap(LineCap::Round);

    let (front, nf, top, right) = match skin {
        Skin::Classic => (
            [[-8.0, -6.4], [4.0, -6.4], [4.0, 8.0], [-8.0, 8.0], [-8.0, 8.0]],
            4,
            [[-8.0, -6.4], [4.0, -6.4], [8.2, -10.0], [-3.8, -10.0]],
            [[4.0, -6.4], [8.2, -10.0], [8.2, 4.4], [4.0, 8.0]],
        ),
        Skin::Minimal => (
            [[-8.0, -6.2], [4.0, -6.2], [4.0, 8.2], [-8.0, 8.2], [-8.0, 8.2]],
            4,
            [[-8.0, -6.2], [4.0, -6.2], [8.2, -9.8], [-3.8, -9.8]],
            [[4.0, -6.2], [8.2, -9.8], [8.2, 4.6], [4.0, 8.2]],
        ),
        Skin::Melty => (
            [[-8.0, -5.6], [4.0, -5.6], [4.0, 6.8], [-2.0, 9.8], [-8.0, 7.6]],
            5,
            [[-8.0, -5.6], [4.0, -5.6], [8.2, -9.2], [-3.8, -9.2]],
            [[4.0, -5.6], [8.2, -9.2], [8.2, 3.2], [4.0, 6.8]],
        ),
    };
    let trim_front = if skin == Skin::Melty { 3.4 } else { 2.8 };
    let trim_top = if skin == Skin::Melty { 2.3 } else { 1.9 };

    // Top face.
    rounded_poly_path(cr, &top, trim_top);
    let tg = LinearGradient::new(-6.0, -10.0, 5.0, -4.0);
    let t_hi = mix(pal.top, (1.0, 1.0, 1.0), 0.35);
    tg.add_color_stop_rgb(0.0, t_hi.0, t_hi.1, t_hi.2);
    tg.add_color_stop_rgb(1.0, pal.top.0, pal.top.1, pal.top.2);
    cr.set_source(&tg)?;
    cr.fill_preserve()?;
    cr.set_source_rgba(pal.outline.0, pal.outline.1, pal.outline.2, 0.75);
    cr.set_line_width(0.9);
    cr.stroke()?;

    // Right end face.
    rounded_poly_path(cr, &right, trim_top);
    let rg = LinearGradient::new(4.0, -9.0, 8.0, 7.0);
    rg.add_color_stop_rgb(0.0, pal.side_hi.0, pal.side_hi.1, pal.side_hi.2);
    rg.add_color_stop_rgb(1.0, pal.side_lo.0, pal.side_lo.1, pal.side_lo.2);
    cr.set_source(&rg)?;
    cr.fill_preserve()?;
    cr.set_source_rgba(pal.outline.0, pal.outline.1, pal.outline.2, 0.75);
    cr.set_line_width(0.9);
    cr.stroke()?;

    // Front face.
    rounded_poly_path(cr, &front[..nf], trim_front);
    let fg = LinearGradient::new(-7.0, -7.0, 4.0, 9.0);
    let f_hi = mix(pal.top, pal.mid, 0.45);
    fg.add_color_stop_rgb(0.0, f_hi.0, f_hi.1, f_hi.2);
    fg.add_color_stop_rgb(0.45, pal.mid.0, pal.mid.1, pal.mid.2);
    fg.add_color_stop_rgb(1.0, pal.low.0, pal.low.1, pal.low.2);
    cr.set_source(&fg)?;
    cr.fill_preserve()?;
    cr.set_source_rgba(pal.outline.0, pal.outline.1, pal.outline.2, 0.85);
    cr.set_line_width(0.95);
    cr.stroke()?;

    // Top gloss dab.
    cr.new_path();
    cr.move_to(-5.2, -7.8);
    cr.line_to(-0.6, -7.5);
    cr.set_source_rgba(1.0, 1.0, 0.96, 0.62);
    cr.set_line_width(1.5);
    cr.stroke()?;

    match skin {
        Skin::Classic => {
            let ink = with_alpha(pal.ink, 0.95);
            ellipse_path(cr, -4.1, 1.0, 0.95, 1.3, 0.0);
            set_color(cr, ink);
            cr.fill()?;
            ellipse_path(cr, 0.3, 1.0, 0.95, 1.3, 0.0);
            cr.fill()?;
            ellipse_path(cr, -4.4, 0.5, 0.3, 0.4, 0.0);
            cr.set_source_rgba(1.0, 1.0, 0.97, 0.9);
            cr.fill()?;
            ellipse_path(cr, 0.0, 0.5, 0.3, 0.4, 0.0);
            cr.fill()?;
            cr.set_source_rgba(pal.blush.0, pal.blush.1, pal.blush.2, 0.55);
            ellipse_path(cr, -5.8, 2.9, 1.4, 0.8, 0.0);
            cr.fill()?;
            ellipse_path(cr, 2.0, 2.9, 1.4, 0.8, 0.0);
            cr.fill()?;
            set_color(cr, ink);
            cr.set_line_width(0.8);
            cr.new_path();
            cr.arc(-2.6, 3.7, 0.65, 0.0, PI);
            cr.stroke()?;
            cr.new_path();
            cr.arc(-1.3, 3.7, 0.65, 0.0, PI);
            cr.stroke()?;
        }
        Skin::Minimal => {
            cr.set_source_rgba(1.0, 1.0, 0.94, 0.55);
            cr.set_line_width(0.8);
            rounded_rect(cr, -6.1, -4.5, 8.3, 10.4, 1.8);
            cr.stroke()?;
            cr.set_source_rgba(pal.shade.0, pal.shade.1, pal.shade.2, 0.35);
            cr.set_line_width(0.9);
            for (x0, x1) in [(-2.6, 1.6), (-1.8, 2.2)] {
                cr.new_path();
                cr.move_to(x0, -8.6);
                cr.line_to(x1, -8.5);
                cr.stroke()?;
            }
        }
        Skin::Melty => {
            let ink = with_alpha(pal.ink, 0.95);
            for sx in [-4.0, 0.4] {
                cr.new_path();
                cr.arc(sx, 0.3, 1.35, 0.15 * PI, 0.85 * PI);
                set_color(cr, ink);
                cr.set_line_width(0.85);
                cr.stroke()?;
            }
            cr.new_path();
            cr.arc(-1.8, 3.1, 1.0, 0.22 * PI, 0.78 * PI);
            set_color(cr, ink);
            cr.stroke()?;
        }
    }
    cr.restore()?;
    Ok(())
}

fn draw_speaker_icon(cr: &Context, cx: f64, cy: f64, on: bool) -> Result<(), CairoError> {
    cr.save()?;
    cr.translate(cx, cy);
    let ink = with_alpha(MENU_INK, 0.76);
    set_color(cr, ink);
    cr.new_path();
    cr.move_to(-8.5, -3.0);
    cr.line_to(-4.8, -3.0);
    cr.line_to(-0.4, -6.6);
    cr.line_to(-0.4, 6.6);
    cr.line_to(-4.8, 3.0);
    cr.line_to(-8.5, 3.0);
    cr.close_path();
    cr.fill()?;
    cr.set_line_width(1.75);
    cr.set_line_cap(LineCap::Round);
    if on {
        cr.new_path();
        cr.arc(-0.2, 0.0, 4.4, -0.85, 0.85);
        cr.stroke()?;
        cr.new_path();
        cr.arc(-0.2, 0.0, 8.0, -0.80, 0.80);
        cr.set_source_rgba(MENU_INK.0, MENU_INK.1, MENU_INK.2, 0.50);
        cr.stroke()?;
    } else {
        cr.set_source_rgba(0.60, 0.40, 0.32, 0.92);
        cr.new_path();
        cr.move_to(3.0, -3.6);
        cr.line_to(9.4, 3.6);
        cr.move_to(9.4, -3.6);
        cr.line_to(3.0, 3.6);
        cr.set_line_width(1.9);
        cr.stroke()?;
    }
    cr.restore()?;
    Ok(())
}

fn draw_mode_icon(cr: &Context, cx: f64, cy: f64, mode: Mode) -> Result<(), CairoError> {
    cr.save()?;
    cr.translate(cx, cy);
    match mode {
        Mode::OnDemand => {
            // A little spark/bolt: appears when summoned.
            cr.new_path();
            cr.move_to(1.6, -8.4);
            cr.line_to(-4.8, 1.0);
            cr.line_to(-0.5, 1.0);
            cr.line_to(-1.8, 8.2);
            cr.line_to(5.0, -2.0);
            cr.line_to(0.8, -2.0);
            cr.close_path();
            cr.set_source_rgb(0.86, 0.62, 0.22);
            cr.fill()?;
        }
        Mode::Persistent => {
            // A little tucked dock / tray with a down chevron.
            cr.set_source_rgba(MENU_INK.0, MENU_INK.1, MENU_INK.2, 0.72);
            cr.set_line_width(1.9);
            cr.set_line_cap(LineCap::Round);
            cr.set_line_join(LineJoin::Round);
            cr.new_path();
            cr.move_to(0.0, -7.5);
            cr.line_to(0.0, 1.8);
            cr.move_to(-4.2, -1.8);
            cr.line_to(0.0, 2.0);
            cr.line_to(4.2, -1.8);
            cr.stroke()?;
            cr.new_path();
            cr.move_to(-7.0, 5.0);
            cr.line_to(-7.0, 7.2);
            cr.line_to(7.0, 7.2);
            cr.line_to(7.0, 5.0);
            cr.stroke()?;
        }
    }
    cr.restore()?;
    Ok(())
}

fn draw_tuck_icon(cr: &Context, cx: f64, cy: f64, color: (f64, f64, f64)) -> Result<(), CairoError> {
    cr.save()?;
    cr.translate(cx, cy);
    set_color(cr, with_alpha(color, 0.85));
    cr.set_line_width(1.9);
    cr.set_line_cap(LineCap::Round);
    cr.set_line_join(LineJoin::Round);
    cr.new_path();
    cr.move_to(0.0, -7.0);
    cr.line_to(0.0, 3.2);
    cr.move_to(-4.2, -0.8);
    cr.line_to(0.0, 3.6);
    cr.line_to(4.2, -0.8);
    cr.stroke()?;
    cr.new_path();
    cr.move_to(-7.0, 6.4);
    cr.line_to(7.0, 6.4);
    cr.stroke()?;
    cr.restore()?;
    Ok(())
}

fn draw_quit_icon(cr: &Context, cx: f64, cy: f64) -> Result<(), CairoError> {
    cr.save()?;
    cr.translate(cx, cy);
    cr.set_source_rgba(0.62, 0.385, 0.305, 0.90);
    cr.set_line_width(2.0);
    cr.set_line_cap(LineCap::Round);
    cr.new_path();
    cr.move_to(-5.2, -5.2);
    cr.line_to(5.2, 5.2);
    cr.move_to(5.2, -5.2);
    cr.line_to(-5.2, 5.2);
    cr.stroke()?;
    cr.restore()?;
    Ok(())
}


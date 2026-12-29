//! Geometry of the elongated 3D butter stick.
//!
//! The butter is drawn as a soft, rounded cuboid in an oblique projection with
//! three visible faces: a golden front face, a bright top face and a shaded
//! right end. All physics, collision and rendering share these base shapes.

use crate::physics::Skin;

/// Number of samples around the silhouette used for physics and input strips.
pub const CONTOUR_POINTS: usize = 72;
/// Largest vertex count of any face/silhouette polygon.
pub const MAX_POLY: usize = 8;

#[derive(Clone, Copy, Debug)]
pub struct BlockGeometry {
    /// Overall axis-aligned half extents of the upright block.
    pub ext: [f64; 2],
    /// Front face outline, clockwise from front-top-left.
    pub front: [[f64; 2]; 5],
    pub front_n: usize,
    /// Top face: front-left, front-right, back-right, back-left.
    pub top: [[f64; 2]; 4],
    /// Right end face: front-top, back-top, back-bottom, front-bottom.
    pub right: [[f64; 2]; 4],
    /// Outer silhouette, clockwise from back-top-left.
    pub silhouette: [[f64; 2]; 7],
    pub sil_n: usize,
    /// Quadratic corner trim distances (in base pixels).
    pub face_round: f64,
    pub sil_round: f64,
    /// Visual centre of the front face.
    pub face_center: [f64; 2],
    /// Characteristic dimensions (useful for decoration placement).
    pub width_half: f64,
    pub front_height: f64,
    pub depth_x: f64,
    pub depth_y: f64,
    pub sag: f64,
}

#[allow(clippy::too_many_arguments)]
/// Build a box centred on the origin. The front face is `2*w` wide and `hf`
/// tall; the depth extrusion goes up-right by `(dx, dyy)`.
fn box_geometry(
    w: f64,
    hf: f64,
    dx: f64,
    dyy: f64,
    face_round: f64,
    sil_round: f64,
    sag: f64,
    melty: bool,
) -> BlockGeometry {
    let (xfl, xfr, xbl, xbr) = (-w - dx * 0.5, w - dx * 0.5, -w + dx * 0.5, w + dx * 0.5);
    // The melty sag adds extra height below; shift everything up by half of
    // it so the silhouette stays centred on the body origin.
    let y_off = -sag * 0.5;
    let y_tb = -(hf + dyy) * 0.5 + y_off;
    let y_ft = (dyy - hf) * 0.5 + y_off;
    let y_fb = (dyy + hf) * 0.5 + y_off;
    let y_bb = y_tb + hf;
    let ftl = [xfl, y_ft];
    let ftr = [xfr, y_ft];
    let fbr = [xfr, y_fb];
    let fbl = [xfl, y_fb];
    let btl = [xbl, y_tb];
    let btr = [xbr, y_tb];
    let bbr = [xbr, y_bb + sag * 0.35];
    if melty {
        let fbm = [-dx * 0.5, y_fb + sag];
        BlockGeometry {
            ext: [w + dx * 0.5, y_fb + sag],
            front: [ftl, ftr, fbr, fbm, fbl],
            front_n: 5,
            top: [ftl, ftr, btr, btl],
            right: [ftr, btr, bbr, fbr],
            silhouette: [btl, btr, bbr, fbr, fbm, fbl, ftl],
            sil_n: 7,
            face_round,
            sil_round,
            face_center: [-dx * 0.5, y_ft + hf * 0.46],
            width_half: w,
            front_height: hf,
            depth_x: dx,
            depth_y: dyy,
            sag,
        }
    } else {
        BlockGeometry {
            ext: [w + dx * 0.5, (hf + dyy) * 0.5],
            front: [ftl, ftr, fbr, fbl, fbl],
            front_n: 4,
            top: [ftl, ftr, btr, btl],
            right: [ftr, btr, bbr, fbr],
            silhouette: [btl, btr, bbr, fbr, fbl, ftl, ftl],
            sil_n: 6,
            face_round,
            sil_round,
            face_center: [-dx * 0.5, dyy * 0.5],
            width_half: w,
            front_height: hf,
            depth_x: dx,
            depth_y: dyy,
            sag: 0.0,
        }
    }
}

/// Geometry of the tall, lengthwise 3D butter stick for each skin.
pub fn geometry(skin: Skin) -> BlockGeometry {
    match skin {
        // Classic: a tall yellow butter block with a big kawaii face.
        Skin::Classic => box_geometry(64.0, 172.0, 40.0, 46.0, 15.0, 22.0, 0.0, false),
        // Minimal: a slightly slimmer, taller pale block without a face.
        Skin::Minimal => box_geometry(66.0, 168.0, 40.0, 46.0, 13.0, 19.0, 0.0, false),
        // Melty: a softer tall stick that slumps and pools at the bottom.
        Skin::Melty => box_geometry(60.0, 150.0, 36.0, 42.0, 18.0, 26.0, 14.0, true),
    }
}

fn dist(a: [f64; 2], b: [f64; 2]) -> f64 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2)).sqrt()
}

fn normalize(v: [f64; 2]) -> [f64; 2] {
    let n = (v[0] * v[0] + v[1] * v[1]).sqrt();
    if n > 1e-9 {
        [v[0] / n, v[1] / n]
    } else {
        [0.0, 0.0]
    }
}

/// Compute quadratic-corner entry/exit points for a closed polygon.
pub fn rounded_corners(
    pts: &[[f64; 2]],
    trim: f64,
) -> ([[f64; 2]; MAX_POLY], [[f64; 2]; MAX_POLY]) {
    let n = pts.len();
    let mut entry = [[0.0; 2]; MAX_POLY];
    let mut exit = [[0.0; 2]; MAX_POLY];
    for i in 0..n {
        let p = pts[(i + n - 1) % n];
        let c = pts[i];
        let q = pts[(i + 1) % n];
        let lin = dist(p, c);
        let lout = dist(c, q);
        let d = trim.min(lin * 0.42).min(lout * 0.42);
        let din = normalize([p[0] - c[0], p[1] - c[1]]);
        let dout = normalize([q[0] - c[0], q[1] - c[1]]);
        entry[i] = [c[0] + din[0] * d, c[1] + din[1] * d];
        exit[i] = [c[0] + dout[0] * d, c[1] + dout[1] * d];
    }
    (entry, exit)
}

fn quad_point(p0: [f64; 2], c: [f64; 2], p2: [f64; 2], t: f64) -> [f64; 2] {
    let u = 1.0 - t;
    [
        u * u * p0[0] + 2.0 * u * t * c[0] + t * t * p2[0],
        u * u * p0[1] + 2.0 * u * t * c[1] + t * t * p2[1],
    ]
}

/// Sample the upright, undeformed silhouette into exactly `CONTOUR_POINTS`
/// evenly spaced base points (clockwise).
pub fn contour_base(skin: Skin, out: &mut [[f64; 2]; CONTOUR_POINTS]) {
    let g = geometry(skin);
    let sil = &g.silhouette[..g.sil_n];
    let (entry, exit) = rounded_corners(sil, g.sil_round);
    let mut raw = [[0.0; 2]; 96];
    let mut m = 0usize;
    for i in 0..g.sil_n {
        let p0 = entry[i];
        let c = sil[i];
        let p2 = exit[i];
        // Six samples along each rounded corner.
        for k in 0..6 {
            let t = k as f64 / 5.0;
            raw[m] = quad_point(p0, c, p2, t);
            m += 1;
        }
        // Six interior samples along the straight edge to the next corner.
        let nxt = (i + 1) % g.sil_n;
        let a = exit[i];
        let b = entry[nxt];
        for k in 1..=6 {
            let t = k as f64 / 7.0;
            raw[m] = [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t];
            m += 1;
        }
    }

    // Arc-length resample the closed polyline uniformly into CONTOUR_POINTS.
    let mut cum = [0.0f64; 97];
    for i in 0..m {
        let a = raw[i];
        let b = raw[(i + 1) % m];
        cum[i + 1] = cum[i] + dist(a, b);
    }
    let total = cum[m];
    if total <= 1e-9 {
        for p in out.iter_mut() {
            *p = [0.0, 0.0];
        }
        return;
    }
    let mut seg = 0usize;
    for (k, dst) in out.iter_mut().enumerate() {
        let target = total * k as f64 / CONTOUR_POINTS as f64;
        while seg + 1 < m && cum[seg + 1] < target {
            seg += 1;
        }
        let a = raw[seg];
        let b = raw[(seg + 1) % m];
        let len = (cum[seg + 1] - cum[seg]).max(1e-9);
        let t = ((target - cum[seg]) / len).clamp(0.0, 1.0);
        *dst = [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t];
    }
}

/// Small fixed set of integer rectangles for a Wayland input region.
pub const MAX_INPUT_RECTS: usize = 24;

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct StripRects {
    pub rects: [(i32, i32, i32, i32); MAX_INPUT_RECTS],
    pub len: usize,
}

impl StripRects {
    pub fn empty() -> Self {
        Self { rects: [(0, 0, 0, 0); MAX_INPUT_RECTS], len: 0 }
    }

    pub fn push(&mut self, x: i32, y: i32, w: i32, h: i32) {
        if self.len < MAX_INPUT_RECTS && w > 0 && h > 0 {
            self.rects[self.len] = (x, y, w, h);
            self.len += 1;
        }
    }

    pub fn as_slice(&self) -> &[(i32, i32, i32, i32)] {
        &self.rects[..self.len]
    }

    /// Test helper: does any rectangle contain the point (x, y)?
    pub fn covers_point(&self, x: f64, y: f64) -> bool {
        self.as_slice().iter().any(|&(rx, ry, rw, rh)| {
            x >= rx as f64 && x <= (rx + rw) as f64 && y >= ry as f64 && y <= (ry + rh) as f64
        })
    }
}

/// Build horizontal input-region strips around the deformed contour in
/// window-local coordinates. `margin` expands the region outward to form the
/// forgiving touch halo, with rounded top/bottom caps from sqrt(m^2 - dy^2).
pub fn input_strip_rects(
    contour_local: &[[f64; 2]; CONTOUR_POINTS],
    angle: f64,
    half: f64,
    margin: f64,
    bands: usize,
) -> StripRects {
    let mut out = StripRects::empty();
    let bands = bands.max(1);
    let margin = margin.max(0.0);
    let (sin, cos) = angle.sin_cos();
    let mut poly = [[0.0; 2]; CONTOUR_POINTS];
    let mut min_y = f64::INFINITY;
    let mut max_y = f64::NEG_INFINITY;
    for (dst, p) in poly.iter_mut().zip(contour_local.iter()) {
        let x = cos * p[0] - sin * p[1];
        let y = sin * p[0] + cos * p[1];
        *dst = [half + x, half + y];
        min_y = min_y.min(dst[1]);
        max_y = max_y.max(dst[1]);
    }
    let n = poly.len();
    let y_lo = min_y - margin;
    let y_hi = max_y + margin;
    if y_hi <= y_lo {
        return out;
    }
    let band_h = (y_hi - y_lo) / bands as f64;
    for b in 0..bands {
        let ys = y_lo + b as f64 * band_h;
        let ye = ys + band_h;
        let yc = (ys + ye) * 0.5;
        let mut lo_x = f64::INFINITY;
        let mut hi_x = f64::NEG_INFINITY;
        for i in 0..n {
            let a = poly[i];
            let c = poly[(i + 1) % n];
            if a[1] >= ys && a[1] <= ye {
                lo_x = lo_x.min(a[0]);
                hi_x = hi_x.max(a[0]);
            }
            for line_y in [ys, ye] {
                if (a[1] < line_y && c[1] > line_y) || (c[1] < line_y && a[1] > line_y) {
                    let t = (line_y - a[1]) / (c[1] - a[1]);
                    let x = a[0] + t * (c[0] - a[0]);
                    lo_x = lo_x.min(x);
                    hi_x = hi_x.max(x);
                }
            }
        }
        if !lo_x.is_finite() || !hi_x.is_finite() {
            // Band lies completely above or below the silhouette: give it the
            // span of the nearest cap (top/bottom plateau) so the rounded halo
            // above/below the stick still receives pointer events.
            let (nearest_y, cap_top) = if ye < min_y {
                (min_y, true)
            } else if ys > max_y {
                (max_y, false)
            } else {
                continue;
            };
            lo_x = f64::INFINITY;
            hi_x = f64::NEG_INFINITY;
            for p in &poly {
                let is_cap = if cap_top { p[1] <= nearest_y + 0.75 } else { p[1] >= nearest_y - 0.75 };
                if is_cap {
                    lo_x = lo_x.min(p[0]);
                    hi_x = hi_x.max(p[0]);
                }
            }
            if !lo_x.is_finite() || !hi_x.is_finite() {
                continue;
            }
        }
        let dy = if yc < min_y {
            min_y - yc
        } else if yc > max_y {
            yc - max_y
        } else {
            0.0
        };
        let pad = if dy > 0.0 {
            (margin * margin - dy * dy).max(0.0).sqrt()
        } else {
            margin
        };
        let x0 = (lo_x - pad).floor() as i32;
        let x1 = (hi_x + pad).ceil() as i32;
        let y0 = ys.floor() as i32;
        let y1 = ye.ceil() as i32;
        out.push(x0, y0, x1 - x0, y1 - y0);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn geometry_is_3d_elongated_and_centered() {
        for skin in Skin::ALL {
            let g = geometry(skin);
            assert!(g.ext[1] > g.ext[0] * 1.2, "{skin:?} should be clearly tall/lengthwise");
            assert!(g.depth_x > 30.0 && g.depth_y > 30.0, "{skin:?} should have real 3D depth");
            assert!(g.front_height > g.width_half * 2.0 * 1.15, "{skin:?} front face should be a tall rectangle");
            let (_, _) = (g.front_round_check(), ());
            // Silhouette covers all three faces within its bounding box.
            let mut min = [f64::INFINITY; 2];
            let mut max = [f64::NEG_INFINITY; 2];
            for p in g.silhouette[..g.sil_n].iter().chain(g.front[..g.front_n].iter()).chain(g.top.iter()).chain(g.right.iter()) {
                assert!(p[0].is_finite() && p[1].is_finite());
                min[0] = min[0].min(p[0]);
                min[1] = min[1].min(p[1]);
                max[0] = max[0].max(p[0]);
                max[1] = max[1].max(p[1]);
            }
            assert!((max[0] - g.ext[0]).abs() < 0.6, "{skin:?} x max {}", max[0]);
            assert!((min[0] + g.ext[0]).abs() < 0.6, "{skin:?} x min {}", min[0]);
            assert!((max[1] - g.ext[1]).abs() < 0.6, "{skin:?} y max {}", max[1]);
            assert!((min[1] + g.ext[1]).abs() < 0.6, "{skin:?} y min {}", min[1]);
        }
    }

    #[test]
    fn contour_is_closed_and_inside_geometry_bounds() {
        for skin in Skin::ALL {
            let g = geometry(skin);
            let mut pts = [[0.0; 2]; CONTOUR_POINTS];
            contour_base(skin, &mut pts);
            let mut max_x: f64 = 0.0;
            let mut min_x: f64 = 0.0;
            let mut max_y: f64 = 0.0;
            let mut min_y: f64 = 0.0;
            for p in pts {
                assert!(p[0].is_finite() && p[1].is_finite());
                max_x = max_x.max(p[0]);
                min_x = min_x.min(p[0]);
                max_y = max_y.max(p[1]);
                min_y = min_y.min(p[1]);
                // All silhouette vertices lie inside or on the sampled contour.
                assert!(p[0] >= -g.ext[0] - 1.0 && p[0] <= g.ext[0] + 1.0);
                assert!(p[1] >= -g.ext[1] - 1.0 && p[1] <= g.ext[1] + 1.0);
            }
            // Rounded corners trim the sharp bounding box by a few pixels.
            assert!(max_x > g.ext[0] - 7.0 && max_x <= g.ext[0] + 1.0, "{skin:?} max_x {max_x}");
            assert!(min_x < -g.ext[0] + 7.0 && min_x >= -g.ext[0] - 1.0, "{skin:?} min_x {min_x}");
            assert!(max_y > g.ext[1] - 7.0 && max_y <= g.ext[1] + 1.0, "{skin:?} max_y {max_y}");
            assert!(min_y < -g.ext[1] + 7.0 && min_y >= -g.ext[1] - 1.0, "{skin:?} min_y {min_y}");
            // Neighbour spacing should be positive and reasonably even.
            for i in 0..CONTOUR_POINTS {
                let d = dist(pts[i], pts[(i + 1) % CONTOUR_POINTS]);
                assert!(d > 1.0, "{skin:?} degenerate contour spacing {d}");
            }
        }
    }

    impl BlockGeometry {
        fn front_round_check(&self) -> (usize, usize) {
            assert!(self.front_n >= 4 && self.front_n <= 5);
            assert!(self.sil_n >= 6 && self.sil_n <= 7);
            (self.front_n, self.sil_n)
        }
    }
    #[test]
    fn input_strips_cover_silhouette_and_forgiving_halo_but_not_far_points() {
        use crate::physics::{World, Mode, HALF};
        use std::time::Instant;
        for skin in Skin::ALL {
            let mut w = World::new(Mode::OnDemand, skin, Instant::now());
            w.configure_screen(2560.0, 1440.0, Instant::now(), false);
            let mut contour = [[0.0; 2]; CONTOUR_POINTS];
            w.contour_local(&mut contour);
            // Find a mid-height silhouette edge point and its extreme.
            let (mut right_edge, mut right_y, mut top_edge, mut bot_edge) =
                (f64::NEG_INFINITY, 0.0, f64::INFINITY, f64::NEG_INFINITY);
            for p in contour {
                if p[0] > right_edge { right_edge = p[0]; right_y = p[1]; }
                top_edge = top_edge.min(p[1]);
                bot_edge = bot_edge.max(p[1]);
            }
            let strips = input_strip_rects(&contour, 0.0, HALF, 40.0, 11);
            assert!(!strips.as_slice().is_empty());
            // Points just outside the silhouette within ~40 px are interactive.
            let near_right = [HALF + right_edge + 24.0, HALF + right_y];
            let near_top = [HALF + 0.0, HALF + top_edge - 24.0];
            let near_bottom = [HALF + 0.0, HALF + bot_edge + 24.0];
            assert!(strips.covers_point(near_right[0], near_right[1]), "{skin:?} right halo missing");
            assert!(strips.covers_point(near_top[0], near_top[1]), "{skin:?} top halo missing");
            assert!(strips.covers_point(near_bottom[0], near_bottom[1]), "{skin:?} bottom halo missing");
            // Points clearly beyond the 40 px margin stay click-through.
            let far_right = [HALF + right_edge + 62.0, HALF + right_y];
            let far_top = [HALF + 0.0, HALF + top_edge - 62.0];
            assert!(!strips.covers_point(far_right[0], far_right[1]), "{skin:?} halo too wide (right)");
            assert!(!strips.covers_point(far_top[0], far_top[1]), "{skin:?} halo too tall (top)");
            // Margin 0 keeps only the silhouette (no 24 px halo).
            let tight = input_strip_rects(&contour, 0.0, HALF, 0.0, 11);
            assert!(!tight.covers_point(near_right[0], near_right[1]), "{skin:?} margin 0 should be tight");
        }
    }

}

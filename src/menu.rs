//! Context-menu layout shared by rendering and hit testing.

use crate::physics::{Mode, Skin};

pub const MENU_W: f64 = 204.0;
pub const PAD: f64 = 8.0;
pub const SECTION_H: f64 = 21.0;
pub const SKIN_ROW_H: f64 = 30.0;
pub const ACTION_ROW_H: f64 = 32.0;
pub const DIV_H: f64 = 9.0;
pub const MENU_H: f64 = PAD + SECTION_H + 3.0 * SKIN_ROW_H + DIV_H + 2.0 * ACTION_ROW_H + DIV_H + 2.0 * ACTION_ROW_H + PAD;
pub const ROW_COUNT: usize = 7;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MenuAction {
    Skin(Skin),
    ToggleSound,
    ToggleMode,
    Hide,
    Quit,
}

#[derive(Clone, Copy, Debug)]
pub struct MenuRow {
    pub action: MenuAction,
    /// Menu-local coordinates.
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

pub fn skin_row_top(i: usize) -> f64 {
    PAD + SECTION_H + i as f64 * SKIN_ROW_H
}

pub fn sound_row_top() -> f64 {
    skin_row_top(3) + DIV_H
}

pub fn mode_row_top() -> f64 {
    sound_row_top() + ACTION_ROW_H
}

pub fn hide_row_top() -> f64 {
    mode_row_top() + ACTION_ROW_H + DIV_H
}

pub fn quit_row_top() -> f64 {
    hide_row_top() + ACTION_ROW_H
}

/// Divider y positions (menu-local).
pub fn divider_ys() -> [f64; 2] {
    [skin_row_top(3) + DIV_H * 0.5, mode_row_top() + ACTION_ROW_H + DIV_H * 0.5]
}

pub fn layout(origin_x: f64, origin_y: f64) -> [MenuRow; ROW_COUNT] {
    let inner_x = origin_x + PAD;
    let inner_w = MENU_W - 2.0 * PAD;
    let skin = |i: usize, s: Skin| MenuRow {
        action: MenuAction::Skin(s),
        x: inner_x,
        y: origin_y + skin_row_top(i),
        w: inner_w,
        h: SKIN_ROW_H,
    };
    [
        skin(0, Skin::Classic),
        skin(1, Skin::Minimal),
        skin(2, Skin::Melty),
        MenuRow {
            action: MenuAction::ToggleSound,
            x: inner_x,
            y: origin_y + sound_row_top(),
            w: inner_w,
            h: ACTION_ROW_H,
        },
        MenuRow {
            action: MenuAction::ToggleMode,
            x: inner_x,
            y: origin_y + mode_row_top(),
            w: inner_w,
            h: ACTION_ROW_H,
        },
        MenuRow {
            action: MenuAction::Hide,
            x: inner_x,
            y: origin_y + hide_row_top(),
            w: inner_w,
            h: ACTION_ROW_H,
        },
        MenuRow {
            action: MenuAction::Quit,
            x: inner_x,
            y: origin_y + quit_row_top(),
            w: inner_w,
            h: ACTION_ROW_H,
        },
    ]
}

pub fn hit_test(origin_x: f64, origin_y: f64, px: f64, py: f64) -> Option<MenuAction> {
    if px < origin_x || px > origin_x + MENU_W || py < origin_y || py > origin_y + MENU_H {
        return None;
    }
    for row in layout(origin_x, origin_y) {
        if px >= row.x && px <= row.x + row.w && py >= row.y && py <= row.y + row.h {
            return Some(row.action);
        }
    }
    None
}

pub fn hide_label(mode: Mode) -> &'static str {
    match mode {
        Mode::OnDemand => "Dismiss",
        Mode::Persistent => "Tuck away",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_fits_menu_and_rows_do_not_overlap() {
        let rows = layout(100.0, 50.0);
        let last = rows[rows.len() - 1];
        assert!(last.y + last.h <= 50.0 + MENU_H + 0.001);
        for w in rows.windows(2) {
            assert!(w[0].y + w[0].h <= w[1].y + 1e-9, "rows overlap: {:?} {:?}", w[0], w[1]);
        }
    }

    #[test]
    fn hit_test_finds_each_row_and_rejects_outside() {
        let (ox, oy) = (40.0, 60.0);
        for row in layout(ox, oy) {
            let hit = hit_test(ox, oy, row.x + row.w * 0.5, row.y + row.h * 0.5);
            assert_eq!(hit, Some(row.action));
        }
        assert_eq!(hit_test(ox, oy, ox - 1.0, oy + 20.0), None);
        assert_eq!(hit_test(ox, oy, ox + 20.0, oy + MENU_H + 1.0), None);
        // Padding / divider zones hit nothing.
        assert_eq!(hit_test(ox, oy, ox + 3.0, oy + 100.0), None);
    }
}

//! Wayland layer-shell frontend, event loop and input handling.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use cairo::{Context as CairoContext, Format as CairoFormat, ImageSurface};
use smithay_client_toolkit::{
    compositor::{CompositorHandler, CompositorState, FrameCallbackData, Region},
    delegate_registry,
    output::{OutputHandler, OutputState},
    registry::{ProvidesRegistryState, RegistryState},
    registry_handlers,
    seat::{
        pointer::{
            CursorIcon, PointerEvent, PointerEventKind, PointerHandler, ThemeSpec, ThemedPointer,
            BTN_LEFT, BTN_RIGHT,
        },
        Capability, SeatHandler, SeatState,
    },
    shell::{
        wlr_layer::{
            Anchor, KeyboardInteractivity, Layer, LayerShell, LayerShellHandler, LayerSurface,
            LayerSurfaceConfigure,
        },
        WaylandSurface,
    },
    shm::{slot::SlotPool, Shm, ShmHandler},
};
use wayland_client::{
    globals::registry_queue_init,
    protocol::{wl_output, wl_pointer, wl_seat, wl_shm, wl_surface},
    Connection, QueueHandle,
};

use crate::audio::Audio;
use crate::block::{input_strip_rects, StripRects};
use crate::config::{persist_settings, Config};
use crate::ipc::{Command, MuteArg, SkinArg};
use crate::menu::{self, MenuAction, MENU_H, MENU_W};
use crate::physics::{
    Mode, Phase, Skin, SoundEvent, TuckReason, World, CONTOUR_POINTS, HALF, WINDOW,
};
use crate::render::{menu_origin_local, render_scene, UiState};

const BODY_BANDS: usize = 11;

/// Optional tracing (`BUTTER_TOY_DEBUG=1`) for diagnosing compositor/input quirks.
fn debug_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("BUTTER_TOY_DEBUG").is_some())
}

fn dbg(args: std::fmt::Arguments<'_>) {
    if debug_on() {
        eprintln!("[butter] {args}");
    }
}

pub struct AppOptions {
    pub config_path: PathBuf,
    pub sound_on: bool,
    pub idle_tuck_secs: f64,
    pub output: Option<String>,
    pub hit_margin: f64,
    pub start_awake: bool,
}

pub struct App {
    registry_state: RegistryState,
    output_state: OutputState,
    seat_state: SeatState,
    compositor_state: CompositorState,
    layer_shell: LayerShell,
    shm: Shm,
    pointer: Option<ThemedPointer<()>>,
    layer: Option<LayerSurface>,
    region: Option<Region>,
    pool: Option<SlotPool>,

    configured: bool,
    frame_pending: bool,
    needs_redraw: bool,
    buffer_scale: i32,
    /// Exact center (monitor coordinates) of the butter in the last committed
    /// buffer/surface. Pointer events use coordinates local to that surface, so
    /// converting them to world space must be anchored here — not at the newer,
    /// not-yet-drawn physics position.
    last_commit_center: [f64; 2],
    layer_output: Option<wl_output::WlOutput>,
    active_output: Option<wl_output::WlOutput>,
    prev_input_rects: StripRects,

    pub world: World,
    sound_on: bool,
    audio: Audio,
    menu_open: bool,
    hovered: Option<MenuAction>,
    pressed: Option<MenuAction>,
    pointer_inside: bool,
    pointer_local: Option<(f64, f64)>,
    current_cursor: Option<CursorIcon>,

    config_path: PathBuf,
    idle_tuck_secs: f64,
    idle_deadline: Option<Instant>,
    start_awake: bool,
    output_name: Option<String>,
    pub exit: bool,
}

impl App {
    #[allow(clippy::too_many_arguments)]
    pub fn new_with_queue(
        registry_state: RegistryState,
        output_state: OutputState,
        seat_state: SeatState,
        compositor_state: CompositorState,
        layer_shell: LayerShell,
        shm: Shm,
        opts: AppOptions,
        mode: Mode,
        skin: Skin,
    ) -> Self {
        let now = Instant::now();
        let audio = Audio::new(0.55);
        let mut world = World::new(mode, skin, now);
        world.hit_margin = opts.hit_margin.clamp(0.0, 96.0);
        Self {
            registry_state,
            output_state,
            seat_state,
            compositor_state,
            layer_shell,
            shm,
            pointer: None,
            layer: None,
            region: None,
            pool: None,
            configured: false,
            frame_pending: false,
            needs_redraw: false,
            buffer_scale: 1,
            last_commit_center: [HALF, HALF],
            layer_output: None,
            active_output: None,
            prev_input_rects: StripRects::empty(),
            world,
            sound_on: opts.sound_on,
            audio,
            menu_open: false,
            hovered: None,
            pressed: None,
            pointer_inside: false,
            pointer_local: None,
            current_cursor: None,
            config_path: opts.config_path,
            idle_tuck_secs: opts.idle_tuck_secs,
            idle_deadline: None,
            start_awake: opts.start_awake,
            output_name: opts.output,
            exit: false,
        }
    }

    pub fn set_audio_volume(&mut self, volume: f32) {
        self.audio.set_volume(volume);
    }

    // ---------------------------------------------------------------------
    // Initialization
    // ---------------------------------------------------------------------

    pub fn finish_initialization(
        &mut self,
        conn: &Connection,
        qh: &QueueHandle<Self>,
    ) -> Result<(), String> {
        let now = Instant::now();
        // If an explicit output was requested, bind the layer surface to it.
        let target = if let Some(name) = self.output_name.clone() {
            let mut found = None;
            for o in self.output_state.outputs() {
                let matches = self
                    .output_state
                    .info(&o)
                    .and_then(|i| i.name.as_deref().map(|n| n == name.as_str()))
                    .unwrap_or(false);
                if matches {
                    found = Some(o);
                    break;
                }
            }
            if found.is_none() {
                eprintln!("butter-toy: output {name:?} not found; using the compositor's active output");
            }
            found
        } else {
            None
        };
        if let Some(o) = target.clone() {
            self.layer_output = Some(o.clone());
            self.active_output = Some(o);
        }

        let surface = self.compositor_state.create_surface(qh);
        let layer = self.layer_shell.create_layer_surface(
            qh,
            surface,
            Layer::Overlay,
            Some("butter-toy"),
            target.as_ref(),
        );
        layer.set_anchor(Anchor::TOP | Anchor::LEFT);
        layer.set_size(WINDOW as u32, WINDOW as u32);
        layer.set_keyboard_interactivity(KeyboardInteractivity::None);
        layer.set_exclusive_zone(-1);
        layer.set_margin(0, 0, 0, 0);

        let region = Region::new(&self.compositor_state).map_err(|e| format!("wl_region: {e}"))?;
        layer.wl_surface().set_input_region(Some(region.wl_region()));
        self.region = Some(region);

        let pool = SlotPool::new((WINDOW * WINDOW * 4.0 * 2.0) as usize, &self.shm)
            .map_err(|e| format!("wl_shm pool: {e}"))?;
        self.pool = Some(pool);
        self.layer = Some(layer.clone());
        layer.commit();

        // We might already know the chosen output (explicit target or a
        // surface-enter that raced in); configure the world if so.
        self.refresh_screen(now);
        self.flush_wayland(conn);
        Ok(())
    }

    fn flush_wayland(&self, conn: &Connection) {
        let _ = conn.flush();
    }

    fn our_surface(&self) -> Option<wl_surface::WlSurface> {
        self.layer.as_ref().map(|l| l.wl_surface().clone())
    }

    // ---------------------------------------------------------------------
    // Screen / output handling
    // ---------------------------------------------------------------------

    fn pick_screen_info(&self) -> (f64, f64, i32) {
        let selected = self.active_output.clone().or_else(|| self.layer_output.clone());
        if let Some(o) = selected {
            if let Some((w, h, s)) = self.output_size(&o) {
                return (w, h, s);
            }
        }
        // Fall back to the largest advertised output.
        let mut best: Option<(i32, f64, f64, i32)> = None;
        for o in self.output_state.outputs() {
            if let Some((w, h, s)) = self.output_size(&o) {
                let area = (w * h) as i32;
                if best.as_ref().map_or(true, |b| area > b.0) {
                    best = Some((area, w, h, s));
                }
            }
        }
        if let Some((_, w, h, s)) = best {
            (w, h, s)
        } else {
            (1920.0, 1080.0, 1)
        }
    }

    fn output_size(&self, o: &wl_output::WlOutput) -> Option<(f64, f64, i32)> {
        let info = self.output_state.info(o)?;
        let (w, h) = info.logical_size?;
        if w <= 0 || h <= 0 {
            return None;
        }
        Some((w as f64, h as f64, info.scale_factor.max(1)))
    }

    /// Re-read output geometry/scale and feed it to the simulation. Called on
    /// configure, output changes, surface-enter and startup.
    fn refresh_screen(&mut self, now: Instant) -> bool {
        let (w, h, scale) = self.pick_screen_info();
        let scale = scale.clamp(1, 2);
        let mut changed = false;
        if scale != self.buffer_scale {
            self.buffer_scale = scale;
            changed = true;
        }
        if !self.world.is_configured() {
            self.world.configure_screen(w, h, now, self.start_awake);
            changed = true;
        } else if self.world.configure_screen(w, h, now, false) {
            changed = true;
        }
        if changed {
            self.needs_redraw = true;
        }
        changed
    }

    // ---------------------------------------------------------------------
    // Event-loop helpers
    // ---------------------------------------------------------------------

    pub fn idle_timeout_ms(&self, now: Instant) -> i32 {
        match self.idle_deadline {
            Some(deadline) => {
                let rem = deadline.saturating_duration_since(now);
                let ms = rem.as_millis().min(i32::MAX as u128) as i32;
                if rem.subsec_nanos() > 0 && ms < i32::MAX {
                    ms + 1
                } else {
                    ms
                }
            }
            None => -1,
        }
    }

    /// Advance simulation, flush requested effects and draw a frame if the
    /// compositor has released us and something actually changed.
    pub fn service(&mut self, qh: &QueueHandle<Self>) {
        let now = Instant::now();
        self.world.advance(now);
        self.pump_sounds();
        if self.world.exit_ready {
            self.exit = true;
            return;
        }
        if self.exit {
            return;
        }
        if let Some(deadline) = self.idle_deadline {
            if now >= deadline {
                self.idle_deadline = None;
                if self.can_idle_tuck() {
                    dbg(format_args!("idle tuck"));
                    self.menu_open = false;
                    self.hovered = None;
                    self.pressed = None;
                    self.world.tuck(TuckReason::Rest, now);
                    self.needs_redraw = true;
                }
            }
        }
        self.refresh_idle(now);
        if self.needs_redraw && !self.frame_pending && self.configured && self.layer.is_some() {
            if let Err(e) = self.draw(qh, now) {
                eprintln!("butter-toy: render error: {e}");
                self.exit = true;
            }
        }
        self.refresh_idle(now);
    }

    fn can_idle_tuck(&self) -> bool {
        self.world.mode == Mode::Persistent
            && self.world.phase == Phase::Active
            && self.world.sleeping
            && !self.world.pressing
            && !self.menu_open
            && !self.pointer_inside
    }

    fn refresh_idle(&mut self, now: Instant) {
        let want = self.idle_tuck_secs > 0.0 && self.can_idle_tuck();
        if want {
            if self.idle_deadline.is_none() {
                self.idle_deadline = Some(now + Duration::from_secs_f64(self.idle_tuck_secs));
            }
        } else {
            self.idle_deadline = None;
        }
    }

    fn pump_sounds(&mut self) {
        let events: [Option<SoundEvent>; 4] = self.world.take_sounds();
        if !self.sound_on {
            return;
        }
        for ev in events.into_iter().flatten() {
            self.audio.play(ev.kind, ev.strength);
        }
    }

    fn play_ui_sound(&mut self, kind: crate::physics::SoundKind, strength: f32) {
        if self.sound_on {
            self.audio.play(kind, strength);
        }
    }

    // ---------------------------------------------------------------------
    // Rendering
    // ---------------------------------------------------------------------

    fn draw(&mut self, qh: &QueueHandle<Self>, now: Instant) -> Result<(), String> {
        let Some(layer) = self.layer.clone() else {
            return Ok(());
        };
        let Some(pool) = self.pool.as_mut() else {
            return Ok(());
        };
        self.world.advance(now);
        let scale = self.buffer_scale.clamp(1, 2);
        let pw = WINDOW as i32 * scale;
        let ph = WINDOW as i32 * scale;
        let stride = pw * 4;

        let origin_x = (self.world.pos[0] - HALF).round() as i32;
        let origin_y = (self.world.pos[1] - HALF).round() as i32;
        dbg(format_args!(
            "draw scale={} origin=({},{}) screen=({}x{}) world_pos=({:.1},{:.1})",
            scale, origin_x, origin_y, self.world.screen_w, self.world.screen_h, self.world.pos[0], self.world.pos[1]
        ));
        layer.set_margin(origin_y, 0, 0, origin_x);
        self.last_commit_center = [origin_x as f64 + HALF, origin_y as f64 + HALF];

        let (buffer, canvas) = pool
            .create_buffer(pw, ph, stride, wl_shm::Format::Argb8888)
            .map_err(|e| format!("buffer: {e}"))?;

        {
            // SAFETY: `canvas` outlives the image surface and context below; both
            // are dropped before the buffer is attached and the slice is reused.
            let image = unsafe {
                ImageSurface::create_for_data_unsafe(
                    canvas.as_mut_ptr(),
                    CairoFormat::ARgb32,
                    pw,
                    ph,
                    stride,
                )
            }
            .map_err(|e| format!("cairo surface: {e}"))?;
            {
                let cr = CairoContext::new(&image).map_err(|e| format!("cairo context: {e}"))?;
                cr.scale(scale as f64, scale as f64);
                let ui = UiState {
                    sound_on: self.sound_on,
                    menu_open: self.menu_open,
                    hovered: self.hovered,
                    pressed: self.pressed,
                };
                render_scene(&cr, &self.world, &ui).map_err(|e| format!("cairo draw: {e}"))?;
            }
            image.flush();
        }

        let wl_surface = layer.wl_surface().clone();
        let rects = self.compute_input_rects();
        self.update_input_region(&layer, &rects);

        wl_surface.set_buffer_scale(scale);
        wl_surface.damage_buffer(0, 0, pw, ph);
        let animating = self.world.is_animating();
        if animating {
            wl_surface.frame(qh, FrameCallbackData(wl_surface.clone()));
            self.frame_pending = true;
        } else {
            self.frame_pending = false;
        }
        buffer.attach_to(&wl_surface).map_err(|e| format!("attach: {e}"))?;
        layer.commit();
        self.needs_redraw = false;
        Ok(())
    }

    fn compute_input_rects(&self) -> StripRects {
        let margin = self.world.hit_margin.clamp(0.0, 96.0);
        // While the context menu is open it behaves like a modal popup: the
        // hull of the (padded) stick and the menu stays interactive so the
        // pointer can cross the transparent gap without dismissing the menu.
        if self.menu_open {
            let mut out = StripRects::empty();
            let (ex, ey) = self.world.screen_extents();
            let (ox, oy) = menu_origin_local(&self.world);
            let pad = margin + 6.0;
            let bx0 = HALF - ex - pad;
            let by0 = HALF - ey - pad;
            let bx1 = HALF + ex + pad;
            let by1 = HALF + ey + pad;
            let x0 = bx0.min(ox.floor()).floor() as i32;
            let y0 = by0.min(oy.floor()).floor() as i32;
            let x1 = bx1.max((ox + MENU_W).ceil()).ceil() as i32;
            let y1 = by1.max((oy + MENU_H).ceil()).ceil() as i32;
            out.push(x0, y0, x1 - x0, y1 - y0);
            return out;
        }
        let mut contour = [[0.0; 2]; CONTOUR_POINTS];
        self.world.contour_local(&mut contour);
        input_strip_rects(&contour, self.world.angle, HALF, margin, BODY_BANDS)
    }

    fn update_input_region(&mut self, layer: &LayerSurface, rects: &StripRects) {
        if self.prev_input_rects == *rects {
            return;
        }
        if let Some(region) = &self.region {
            for r in self.prev_input_rects.as_slice() {
                region.subtract(r.0, r.1, r.2, r.3);
            }
            for r in rects.as_slice() {
                region.add(r.0, r.1, r.2, r.3);
            }
            layer.wl_surface().set_input_region(Some(region.wl_region()));
            self.prev_input_rects = *rects;
        }
    }

    // ---------------------------------------------------------------------
    // Input
    // ---------------------------------------------------------------------

    /// Convert a surface-local pointer position to simulation coordinates.
    ///
    /// The butter is always drawn at window-local `(HALF, HALF)`, and pointer
    /// coordinates are local to the last *committed* surface position. Anchoring
    /// the conversion at `last_commit_center` therefore recovers the real cursor
    /// world position. Using the newer physics `world.pos` here would add the
    /// not-yet-drawn lead of the body on every motion event: during a fast drag
    /// the body would run ahead and, when the pointer stopped, stay offset from
    /// the cursor. Keeping this anchored at the drawn frame makes the spring
    /// converge exactly under the pointer when motion stops.
    fn local_to_world(&self, local: (f64, f64)) -> [f64; 2] {
        [
            self.last_commit_center[0] + (local.0 - HALF),
            self.last_commit_center[1] + (local.1 - HALF),
        ]
    }

    fn close_menu(&mut self) {
        if self.menu_open {
            self.menu_open = false;
            self.hovered = None;
            self.pressed = None;
            self.needs_redraw = true;
        }
    }

    fn update_menu_hover(&mut self, local: (f64, f64)) {
        let (ox, oy) = menu_origin_local(&self.world);
        let hovered = menu::hit_test(ox, oy, local.0, local.1);
        if hovered != self.hovered {
            self.hovered = hovered;
            self.needs_redraw = true;
        }
    }

    fn apply_menu_action(&mut self, action: MenuAction, now: Instant) {
        dbg(format_args!("menu action {:?} (mode={}, skin={})", action, self.world.mode.name(), self.world.skin.name()));
        match action {
            MenuAction::Skin(skin) => {
                if self.world.set_skin(skin) {
                    self.persist();
                    self.play_ui_sound(crate::physics::SoundKind::Squish, 0.30);
                }
            }
            MenuAction::ToggleSound => {
                self.sound_on = !self.sound_on;
                self.persist();
                if self.sound_on {
                    self.play_ui_sound(crate::physics::SoundKind::Squish, 0.30);
                }
            }
            MenuAction::ToggleMode => {
                self.world.mode = self.world.mode.toggled();
                self.persist();
                self.play_ui_sound(crate::physics::SoundKind::Squish, 0.24);
            }
            MenuAction::Hide => {
                self.close_menu();
                let reason = match self.world.mode {
                    Mode::OnDemand => TuckReason::Exit,
                    Mode::Persistent => TuckReason::Rest,
                };
                self.idle_deadline = None;
                self.world.tuck(reason, now);
            }
            MenuAction::Quit => {
                self.exit = true;
            }
        }
        self.pressed = None;
        self.hovered = None;
        self.needs_redraw = true;
        self.refresh_idle(now);
    }

    fn persist(&self) {
        if let Err(e) = persist_settings(&self.config_path, self.world.mode, self.world.skin, self.sound_on) {
            eprintln!(
                "butter-toy: could not save settings to {}: {e}",
                self.config_path.display()
            );
        }
    }

    fn handle_pointer_events(
        &mut self,
        conn: &Connection,
        _qh: &QueueHandle<Self>,
        events: &[PointerEvent],
    ) {
        let Some(our_surface) = self.our_surface() else {
            return;
        };
        let now = Instant::now();
        self.world.advance(now);
        let mut force_cursor = false;
        let mut changed = false;

        for ev in events {
            if ev.surface != our_surface {
                continue;
            }
            let local = ev.position;
            let world_pos = self.local_to_world(local);
            self.pointer_local = Some(local);
            dbg(format_args!(
                "ptr {:?} local=({:.1},{:.1}) rel=({:.1},{:.1}) pos=({:.1},{:.1}) menu={} hovered={:?} pressed={:?} mode={} phase={:?} press={} drag={}",
                ev.kind, local.0, local.1, local.0 - HALF, local.1 - HALF,
                self.world.pos[0], self.world.pos[1],
                self.menu_open, self.hovered, self.pressed, self.world.mode.name(), self.world.phase,
                self.world.pressing, self.world.dragging
            ));
            match &ev.kind {
                PointerEventKind::Enter { .. } => {
                    self.pointer_inside = true;
                    self.idle_deadline = None;
                    force_cursor = true;
                    changed = true;
                    match self.world.phase {
                        Phase::Resting => {
                            if self.world.mode == Mode::Persistent {
                                self.world.wake(now);
                            }
                        }
                        Phase::Active | Phase::Rising => {
                            self.world.hover_enter(world_pos, now);
                        }
                        Phase::Tucking => {}
                    }
                }
                PointerEventKind::Leave { .. } => {
                    self.pointer_inside = false;
                    self.world.hover_leave();
                    force_cursor = true;
                    if self.menu_open && !self.world.pressing {
                        self.close_menu();
                        changed = true;
                    }
                    // While pressing, keep the implicit grab state: a Release
                    // usually arrives in the same frame.
                }
                PointerEventKind::Motion { .. } => {
                    if self.menu_open {
                        // A menu is modal for our tiny surface; hovering never
                        // swipes the butter by accident.
                        if self.pressed.is_none() {
                            self.update_menu_hover(local);
                        }
                    } else if self.world.pressing {
                        self.world.pointer_move(world_pos, now, false);
                        changed = true;
                    } else {
                        let hit = self.world.pointer_move(world_pos, now, true);
                        if hit || self.world.is_animating() {
                            changed = true;
                        }
                    }
                }
                PointerEventKind::Press { button, .. } => {
                    if *button == BTN_RIGHT {
                        if self.menu_open {
                            self.close_menu();
                        } else if self.world.phase == Phase::Active
                            && self
                                .world
                                .contains_world_margin(world_pos, self.world.hit_margin)
                        {
                            self.menu_open = true;
                            self.hovered = None;
                            self.pressed = None;
                            self.world.hover_leave();
                            self.idle_deadline = None;
                            changed = true;
                        }
                    } else if *button == BTN_LEFT {
                        if self.menu_open {
                            let (ox, oy) = menu_origin_local(&self.world);
                            if let Some(action) = menu::hit_test(ox, oy, local.0, local.1) {
                                self.pressed = Some(action);
                                self.hovered = Some(action);
                            } else {
                                // Clicking the stick while the menu is open
                                // simply dismisses the menu.
                                self.close_menu();
                            }
                            changed = true;
                        } else if self.world.try_press(world_pos, now) {
                            changed = true;
                        }
                    }
                }
                PointerEventKind::Release { button, .. } => {
                    if *button == BTN_LEFT {
                        if self.menu_open {
                            if let Some(action) = self.pressed.take() {
                                let (ox, oy) = menu_origin_local(&self.world);
                                if menu::hit_test(ox, oy, local.0, local.1) == Some(action) {
                                    self.apply_menu_action(action, now);
                                }
                                changed = true;
                            }
                        } else if self.world.try_release(world_pos, now) {
                            changed = true;
                        }
                    }
                }
                PointerEventKind::Axis { .. } => {}
            }
        }
        if changed {
            self.needs_redraw = true;
        }
        self.update_cursor(conn, force_cursor);
    }

    fn desired_cursor(&self) -> CursorIcon {
        if self.menu_open {
            if self.hovered.is_some() || self.pressed.is_some() {
                CursorIcon::Pointer
            } else {
                CursorIcon::Default
            }
        } else if self.world.pressing {
            if self.world.dragging {
                CursorIcon::Grabbing
            } else {
                CursorIcon::Grab
            }
        } else if matches!(self.world.phase, Phase::Active | Phase::Rising) {
            if let Some(local) = self.pointer_local {
                let wp = self.local_to_world(local);
                if self.world.contains_world_margin(wp, self.world.hit_margin) {
                    CursorIcon::Grab
                } else {
                    CursorIcon::Default
                }
            } else {
                CursorIcon::Default
            }
        } else {
            CursorIcon::Default
        }
    }

    fn update_cursor(&mut self, conn: &Connection, force: bool) {
        let icon = self.desired_cursor();
        if force || self.current_cursor != Some(icon) {
            if let Some(ptr) = &self.pointer {
                if ptr.set_cursor(conn, icon).is_ok() {
                    self.current_cursor = Some(icon);
                }
            }
        }
    }

    // ---------------------------------------------------------------------
    // IPC commands
    // ---------------------------------------------------------------------

    pub fn apply_command(&mut self, cmd: Command, now: Instant) -> String {
        dbg(format_args!("ipc {:?} (mode={}, phase={:?})", cmd, self.world.mode.name(), self.world.phase));
        self.world.advance(now);
        let reply = match cmd {
            Command::Toggle => match self.world.mode {
                Mode::OnDemand => {
                    match self.world.phase {
                        Phase::Rising | Phase::Active => {
                            self.close_menu();
                            self.world.tuck(TuckReason::Exit, now);
                            self.idle_deadline = None;
                            self.needs_redraw = true;
                            "ok tucking".to_string()
                        }
                        Phase::Tucking => "ok busy".to_string(),
                        Phase::Resting => "ok resting".to_string(),
                    }
                }
                Mode::Persistent => match self.world.phase {
                    Phase::Resting => {
                        self.world.wake(now);
                        self.needs_redraw = true;
                        "ok waking".to_string()
                    }
                    Phase::Rising | Phase::Active => {
                        self.close_menu();
                        self.world.tuck(TuckReason::Rest, now);
                        self.idle_deadline = None;
                        self.needs_redraw = true;
                        "ok tucking".to_string()
                    }
                    Phase::Tucking => "ok busy".to_string(),
                },
            },
            Command::Summon => {
                if self.world.phase == Phase::Resting {
                    self.world.wake(now);
                    self.needs_redraw = true;
                    "ok waking".to_string()
                } else {
                    "ok already-visible".to_string()
                }
            }
            Command::Hide => match self.world.phase {
                Phase::Resting => "ok resting".to_string(),
                Phase::Tucking => "ok busy".to_string(),
                _ => {
                    self.close_menu();
                    let reason = match self.world.mode {
                        Mode::OnDemand => TuckReason::Exit,
                        Mode::Persistent => TuckReason::Rest,
                    };
                    self.idle_deadline = None;
                    self.world.tuck(reason, now);
                    self.needs_redraw = true;
                    "ok tucking".to_string()
                }
            },
            Command::Quit => {
                self.exit = true;
                "ok bye".to_string()
            }
            Command::Status => self.status_string(now),
            Command::Skin(arg) => {
                let new_skin = match arg {
                    SkinArg::Set(s) => s,
                    SkinArg::Next => self.world.skin.next(),
                    SkinArg::Prev => self.world.skin.prev(),
                };
                if self.world.set_skin(new_skin) {
                    self.persist();
                    self.play_ui_sound(crate::physics::SoundKind::Squish, 0.30);
                    self.needs_redraw = true;
                }
                format!("ok skin={}", self.world.skin.name())
            }
            Command::Mute(arg) => {
                let new_value = match arg {
                    MuteArg::On => true,
                    MuteArg::Off => false,
                    MuteArg::Toggle => !self.sound_on,
                };
                let changed = new_value != self.sound_on;
                self.sound_on = new_value;
                if changed {
                    self.persist();
                    self.needs_redraw = true;
                    if self.sound_on {
                        self.play_ui_sound(crate::physics::SoundKind::Squish, 0.30);
                    }
                }
                format!("ok sound={}", if self.sound_on { "on" } else { "off" })
            }
            Command::Mode(new_mode) => {
                if self.world.mode != new_mode {
                    self.world.mode = new_mode;
                    self.persist();
                    self.needs_redraw = true;
                    self.play_ui_sound(crate::physics::SoundKind::Squish, 0.24);
                }
                // Leaving persistent rest for on-demand: show the stick so the
                // user can actually play with it.
                if new_mode == Mode::OnDemand && self.world.phase == Phase::Resting {
                    self.world.wake(now);
                }
                self.refresh_idle(now);
                format!("ok mode={}", self.world.mode.name())
            }
        };
        self.pump_sounds();
        reply
    }

    fn status_string(&self, _now: Instant) -> String {
        let phase = match self.world.phase {
            Phase::Resting => "resting",
            Phase::Rising => "rising",
            Phase::Active => {
                if self.world.pressing {
                    "pressing"
                } else if self.world.sleeping {
                    "active-settled"
                } else {
                    "active"
                }
            }
            Phase::Tucking => "tucking",
        };
        format!(
            "ok mode={} skin={} sound={} phase={} pid={}",
            self.world.mode.name(),
            self.world.skin.name(),
            if self.sound_on { "on" } else { "off" },
            phase,
            std::process::id()
        )
    }
}

// -------------------------------------------------------------------------
// SCTK handler implementations
// -------------------------------------------------------------------------

impl ProvidesRegistryState for App {
    fn registry(&mut self) -> &mut RegistryState {
        &mut self.registry_state
    }

    registry_handlers![OutputState, SeatState];
}

impl ShmHandler for App {
    fn shm_state(&mut self) -> &mut Shm {
        &mut self.shm
    }
}

impl CompositorHandler for App {
    fn scale_factor_changed(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        surface: &wl_surface::WlSurface,
        new_factor: i32,
    ) {
        if self.our_surface().as_ref() == Some(surface) {
            let scale = new_factor.clamp(1, 2);
            if scale != self.buffer_scale {
                self.buffer_scale = scale;
                self.needs_redraw = true;
            }
        }
    }

    fn transform_changed(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _surface: &wl_surface::WlSurface,
        _new_transform: wl_output::Transform,
    ) {
    }

    fn frame(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        surface: &wl_surface::WlSurface,
        _time: u32,
    ) {
        if self.our_surface().as_ref() == Some(surface) {
            self.frame_pending = false;
            // Always produce one more frame after a callback; if the sim has
            // settled meanwhile this becomes the final static frame and no new
            // callback is requested.
            self.needs_redraw = true;
        }
    }

    fn surface_enter(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        surface: &wl_surface::WlSurface,
        output: &wl_output::WlOutput,
    ) {
        if self.our_surface().as_ref() == Some(surface) {
            self.active_output = Some(output.clone());
            self.refresh_screen(Instant::now());
        }
    }

    fn surface_leave(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _surface: &wl_surface::WlSurface,
        _output: &wl_output::WlOutput,
    ) {
    }
}

impl OutputHandler for App {
    fn output_state(&mut self) -> &mut OutputState {
        &mut self.output_state
    }

    fn new_output(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _output: wl_output::WlOutput,
    ) {
    }

    fn update_output(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        output: wl_output::WlOutput,
    ) {
        let relevant = self.active_output.as_ref() == Some(&output)
            || self.layer_output.as_ref() == Some(&output)
            || (self.active_output.is_none() && self.layer.is_some());
        if relevant {
            self.refresh_screen(Instant::now());
        }
    }

    fn output_destroyed(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        output: wl_output::WlOutput,
    ) {
        if self.active_output.as_ref() == Some(&output) {
            self.active_output = None;
        }
        if self.layer_output.as_ref() == Some(&output) {
            self.layer_output = None;
        }
        if self.layer.is_some() && !self.configured {
            self.refresh_screen(Instant::now());
        }
    }
}

impl SeatHandler for App {
    fn seat_state(&mut self) -> &mut SeatState {
        &mut self.seat_state
    }

    fn new_seat(&mut self, _conn: &Connection, _qh: &QueueHandle<Self>, _seat: wl_seat::WlSeat) {}

    fn new_capability(
        &mut self,
        _conn: &Connection,
        qh: &QueueHandle<Self>,
        seat: wl_seat::WlSeat,
        capability: Capability,
    ) {
        if capability == Capability::Pointer && self.pointer.is_none() {
            let cursor_surface = self.compositor_state.create_surface(qh);
            match self.seat_state.get_pointer_with_theme::<_, ()>(
                qh,
                &seat,
                self.shm.wl_shm(),
                cursor_surface,
                ThemeSpec::default(),
            ) {
                Ok(ptr) => self.pointer = Some(ptr),
                Err(e) => eprintln!("butter-toy: pointer unavailable: {e}"),
            }
        }
    }

    fn remove_capability(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _seat: wl_seat::WlSeat,
        capability: Capability,
    ) {
        if capability == Capability::Pointer {
            if let Some(ptr) = self.pointer.take() {
                ptr.pointer().release();
            }
            self.current_cursor = None;
        }
    }

    fn remove_seat(&mut self, _conn: &Connection, _qh: &QueueHandle<Self>, _seat: wl_seat::WlSeat) {}
}

impl LayerShellHandler for App {
    fn closed(&mut self, _conn: &Connection, _qh: &QueueHandle<Self>, _layer: &LayerSurface) {
        // Compositor closed our surface (for example the monitor was removed).
        // Exit cleanly; the next toggle will spawn fresh on the active monitor.
        self.exit = true;
    }

    fn configure(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _layer: &LayerSurface,
        _configure: LayerSurfaceConfigure,
        _serial: u32,
    ) {
        let now = Instant::now();
        let info = self.pick_screen_info();
        let _ = _layer;
        dbg(format_args!(
            "configure size=({},{}) screen={:?} buffer_scale={}",
            _configure.new_size.0, _configure.new_size.1, info, self.buffer_scale
        ));
        self.configured = true;
        self.refresh_screen(now);
        self.needs_redraw = true;
    }
}

impl PointerHandler for App {
    fn pointer_frame(
        &mut self,
        conn: &Connection,
        qh: &QueueHandle<Self>,
        _pointer: &wl_pointer::WlPointer,
        events: &[PointerEvent],
    ) {
        self.handle_pointer_events(conn, qh, events);
    }
}

delegate_registry!(App);
smithay_client_toolkit::delegate_dispatch2!(App);

// -------------------------------------------------------------------------
// Entry point / poll loop
// -------------------------------------------------------------------------

static SIGNAL_FLAG: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

extern "C" fn on_signal(_sig: libc::c_int) {
    SIGNAL_FLAG.store(true, std::sync::atomic::Ordering::SeqCst);
}

fn install_signal_handlers() {
    unsafe {
        libc::signal(libc::SIGINT, on_signal as *const () as usize);
        libc::signal(libc::SIGTERM, on_signal as *const () as usize);
        libc::signal(libc::SIGHUP, on_signal as *const () as usize);
    }
}

/// Connect and run the toy until dismissed, quit, signaled or disconnected.
pub fn run(opts: AppOptions, config: &Config, mode: Mode, skin: Skin) -> Result<(), String> {
    SIGNAL_FLAG.store(false, std::sync::atomic::Ordering::SeqCst);
    install_signal_handlers();

    // Claim the single-instance socket before touching Wayland so a second
    // invocation cannot flash a layer surface on screen.
    let ipc_path = Config::socket_path();
    let server = match crate::ipc::IpcServer::bind(&ipc_path) {
        Ok(s) => s,
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
            return Err("another butter-toy instance is already running".into());
        }
        Err(e) => {
            return Err(format!("cannot bind control socket {}: {e}", ipc_path.display()));
        }
    };

    let conn = Connection::connect_to_env()
        .map_err(|e| format!("cannot connect to Wayland (is WAYLAND_DISPLAY set?): {e}"))?;
    let (globals, mut event_queue) =
        registry_queue_init(&conn).map_err(|e| format!("Wayland registry init failed: {e}"))?;
    let qh = event_queue.handle();

    let compositor = CompositorState::bind(&globals, &qh)
        .map_err(|e| format!("wl_compositor unavailable: {e}"))?;
    let layer_shell =
        LayerShell::bind(&globals, &qh).map_err(|e| format!("zwlr_layer_shell_v1 unavailable: {e}"))?;
    let shm = Shm::bind(&globals, &qh).map_err(|e| format!("wl_shm unavailable: {e}"))?;
    let registry_state = RegistryState::new(&globals);
    let output_state = OutputState::new(&globals, &qh);
    let seat_state = SeatState::new(&globals, &qh);

    let mut app = App::new_with_queue(
        registry_state,
        output_state,
        seat_state,
        compositor,
        layer_shell,
        shm,
        opts,
        mode,
        skin,
    );
    app.set_audio_volume(config.volume);

    // Discover outputs and pointer capability before creating the layer surface.
    event_queue
        .roundtrip(&mut app)
        .map_err(|e| format!("Wayland roundtrip failed: {e}"))?;
    app.finish_initialization(&conn, &qh)?;

    // First configure is needed before we can attach a buffer.
    event_queue
        .roundtrip(&mut app)
        .map_err(|e| format!("Wayland configure failed: {e}"))?;
    // Service once so the first rising/resting frame is committed before we
    // block in poll.
    app.service(&qh);

    let result = poll_loop(&mut event_queue, &mut app, &qh, &server);
    // Explicitly drop app before returning so Wayland objects and buffers are
    // released deterministically; the socket is removed by IpcServer::drop.
    drop(app);
    let _ = conn.flush();
    result
}

fn poll_loop(
    event_queue: &mut wayland_client::EventQueue<App>,
    app: &mut App,
    qh: &QueueHandle<App>,
    server: &crate::ipc::IpcServer,
) -> Result<(), String> {
    loop {
        event_queue
            .dispatch_pending(app)
            .map_err(|e| format!("Wayland dispatch failed: {e}"))?;
        app.service(qh);
        event_queue.flush().map_err(|e| format!("Wayland flush failed: {e}"))?;
        if app.exit || SIGNAL_FLAG.load(std::sync::atomic::Ordering::SeqCst) {
            break;
        }

        let now = Instant::now();
        let timeout = app.idle_timeout_ms(now);
        let ipc_fd = server.raw_fd();

        let handled_something;
        match event_queue.prepare_read() {
            Some(guard) => {
                let mut fds = [
                    libc::pollfd {
                        fd: std::os::fd::AsRawFd::as_raw_fd(&guard.connection_fd()),
                        events: libc::POLLIN,
                        revents: 0,
                    },
                    libc::pollfd { fd: ipc_fd, events: libc::POLLIN, revents: 0 },
                ];
                let rc = unsafe { libc::poll(fds.as_mut_ptr(), 2, timeout) };
                if rc < 0 {
                    let err = std::io::Error::last_os_error();
                    drop(guard);
                    if err.kind() == std::io::ErrorKind::Interrupted {
                        continue;
                    }
                    return Err(format!("poll failed: {err}"));
                }
                if fds[0].revents & (libc::POLLIN | libc::POLLHUP | libc::POLLERR) != 0 {
                    match guard.read() {
                        Ok(_) => {}
                        Err(wayland_client::backend::WaylandError::Io(e))
                            if e.kind() == std::io::ErrorKind::WouldBlock => {}
                        Err(e) => return Err(format!("Wayland read failed: {e}")),
                    }
                } else {
                    drop(guard);
                }
                handled_something = rc > 0 && (fds[1].revents & libc::POLLIN != 0);
            }
            None => {
                // Events are already queued; dispatch them on the next turn.
                handled_something = false;
                std::thread::yield_now();
            }
        }

        if handled_something {
            let now = Instant::now();
            for req in server.accept_requests() {
                let reply = match &req.command {
                    Ok(cmd) => app.apply_command(cmd.clone(), now),
                    Err(e) => format!("error: {e}"),
                };
                req.reply(&reply);
            }
        }
        if app.exit {
            break;
        }
        // Loop back to dispatch Wayland events and service the redraw.
    }
    Ok(())
}

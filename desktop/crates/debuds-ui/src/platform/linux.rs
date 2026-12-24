use std::os::fd::{AsRawFd, RawFd};
use std::sync::Arc;
use std::time::{Duration, Instant};

use debuds_core::formatting::compute_popup_position;
use tiny_skia::Pixmap;

use crate::layout::WindowMode;
use crate::paint::rgba_premul_to_bgra_premul_in_place;
use crate::platform::{
    ANIM_INTERVAL_MS, PULSE_INTERVAL_MS, RELATIVE_TIME_INTERVAL_MS, UiController,
};

struct WakePipe {
    read_fd: RawFd,
    write_fd: RawFd,
}

impl WakePipe {
    fn new() -> Option<Self> {
        let mut fds = [0i32; 2];
        let rc = unsafe { libc::pipe2(fds.as_mut_ptr(), libc::O_NONBLOCK | libc::O_CLOEXEC) };
        if rc != 0 {
            return None;
        }
        Some(Self {
            read_fd: fds[0],
            write_fd: fds[1],
        })
    }

    fn drain(&self) {
        let mut buf = [0u8; 64];
        loop {
            let n = unsafe {
                libc::read(
                    self.read_fd,
                    buf.as_mut_ptr() as *mut libc::c_void,
                    buf.len(),
                )
            };
            if n <= 0 {
                break;
            }
        }
    }
}

impl Drop for WakePipe {
    fn drop(&mut self) {
        unsafe {
            libc::close(self.read_fd);
            libc::close(self.write_fd);
        }
    }
}

struct TimerTracker {
    next_rel: Option<Instant>,
    next_pulse: Option<Instant>,
    next_anim: Option<Instant>,
}

impl TimerTracker {
    fn new() -> Self {
        Self {
            next_rel: None,
            next_pulse: None,
            next_anim: None,
        }
    }

    fn sync_and_fire(&mut self, ctrl: &mut UiController) {
        let now = Instant::now();

        if ctrl.model.needs_relative_time_timer() {
            match self.next_rel {
                Some(deadline) if now >= deadline => {
                    ctrl.on_relative_time_tick();
                    self.next_rel =
                        Some(now + Duration::from_millis(RELATIVE_TIME_INTERVAL_MS as u64));
                }
                None => {
                    self.next_rel =
                        Some(now + Duration::from_millis(RELATIVE_TIME_INTERVAL_MS as u64));
                }
                _ => {}
            }
        } else {
            self.next_rel = None;
        }

        if ctrl.model.needs_pulse_timer() {
            match self.next_pulse {
                Some(deadline) if now >= deadline => {
                    ctrl.on_pulse_tick();
                    self.next_pulse = Some(now + Duration::from_millis(PULSE_INTERVAL_MS as u64));
                }
                None => {
                    self.next_pulse = Some(now + Duration::from_millis(PULSE_INTERVAL_MS as u64));
                }
                _ => {}
            }
        } else {
            self.next_pulse = None;
        }

        if ctrl.has_active_animations() {
            match self.next_anim {
                Some(deadline) if now >= deadline => {
                    ctrl.step_animations(now);
                    if ctrl.has_active_animations() {
                        self.next_anim = Some(now + Duration::from_millis(ANIM_INTERVAL_MS as u64));
                    } else {
                        self.next_anim = None;
                    }
                }
                None => {
                    self.next_anim = Some(now + Duration::from_millis(ANIM_INTERVAL_MS as u64));
                }
                _ => {}
            }
        } else {
            self.next_anim = None;
        }

        if let Some(deadline) = ctrl.error_hint_deadline
            && now >= deadline
        {
            ctrl.on_error_hint_expired();
        }
    }

    fn poll_timeout_ms(&self, ctrl: &UiController) -> i32 {
        let now = Instant::now();
        let mut earliest: Option<Instant> = None;
        for candidate in [
            self.next_rel,
            self.next_pulse,
            self.next_anim,
            ctrl.error_hint_deadline,
        ]
        .into_iter()
        .flatten()
        {
            earliest = Some(match earliest {
                Some(cur) => cur.min(candidate),
                None => candidate,
            });
        }
        match earliest {
            None => -1, // Infinite block when idle (0% CPU)
            Some(deadline) => {
                let rem = deadline.saturating_duration_since(now);
                rem.as_millis().min(i32::MAX as u128) as i32
            }
        }
    }
}

pub fn run(ctrl: UiController) {
    let prefer_wayland = std::env::var_os("WAYLAND_DISPLAY").is_some();
    if prefer_wayland {
        if let Err(ctrl) = wayland_shell::try_run(ctrl) {
            x11_shell::run(*ctrl);
        }
    } else {
        x11_shell::run(ctrl);
    }
}

mod x11_shell {
    use super::*;
    use x11rb::connection::Connection;
    use x11rb::protocol::Event;
    use x11rb::protocol::xproto::{
        AtomEnum, ColormapAlloc, ConnectionExt, CreateGCAux, CreateWindowAux, EventMask, GrabMode,
        ImageFormat, PropMode, Screen, VisualClass, WindowClass,
    };
    use x11rb::rust_connection::RustConnection;
    use x11rb::wrapper::ConnectionExt as WrapperConnectionExt;
    use x11rb::{COPY_DEPTH_FROM_PARENT, CURRENT_TIME, NONE};

    pub fn run(mut ctrl: UiController) {
        let Ok((conn, screen_num)) = RustConnection::connect(None) else {
            ctrl.client.close();
            return;
        };
        let Some(pipe) = WakePipe::new() else {
            ctrl.client.close();
            return;
        };

        let write_fd = pipe.write_fd;
        ctrl.client.set_wakeup(Arc::new(move || {
            let b: u8 = 1;
            unsafe {
                let _ = libc::write(write_fd, &b as *const u8 as *const libc::c_void, 1);
            }
        }));

        let screen = &conn.setup().roots[screen_num];
        let scale = detect_x11_scale(&conn, screen.root);
        let is_popup = ctrl.layout.is_popup || ctrl.layout.is_menu;

        let mut phys_w = (ctrl.layout.width * scale).round().max(1.0) as u16;
        let mut phys_h = (ctrl.layout.height * scale).round().max(1.0) as u16;

        let work = (
            0i32,
            0i32,
            screen.width_in_pixels as i32,
            screen.height_in_pixels as i32,
        );
        let (win_x, win_y) = if is_popup {
            let margin = (10.0 * scale).round() as i32;
            match ctrl.model.mode {
                WindowMode::Popup {
                    anchor: Some(anchor),
                }
                | WindowMode::Menu {
                    anchor: Some(anchor),
                } => compute_popup_position(anchor, (phys_w as i32, phys_h as i32), work, margin),
                _ => (
                    (work.2 - phys_w as i32 - margin).max(margin),
                    (work.3 - phys_h as i32 - margin).max(margin),
                ),
            }
        } else {
            (
                ((work.2 - phys_w as i32) / 2).max(0),
                ((work.3 - phys_h as i32) / 2).max(0),
            )
        };

        let Ok(win_id) = conn.generate_id() else {
            ctrl.client.clear_wakeup();
            ctrl.client.close();
            return;
        };
        let Ok(gc_id) = conn.generate_id() else {
            ctrl.client.clear_wakeup();
            ctrl.client.close();
            return;
        };

        let event_mask = EventMask::EXPOSURE
            | EventMask::BUTTON_PRESS
            | EventMask::BUTTON_RELEASE
            | EventMask::POINTER_MOTION
            | EventMask::LEAVE_WINDOW
            | EventMask::KEY_PRESS
            | EventMask::FOCUS_CHANGE
            | EventMask::STRUCTURE_NOTIFY;

        let mut created_colormap: Option<u32> = None;
        let (create_depth, put_depth, visual_id, win_aux) = if is_popup
            && let Some(argb_visual) = find_argb32_visual(screen)
            && let Ok(cmap_id) = conn.generate_id()
            && conn
                .create_colormap(ColormapAlloc::NONE, cmap_id, screen.root, argb_visual)
                .is_ok()
        {
            created_colormap = Some(cmap_id);
            (
                32u8,
                32u8,
                argb_visual,
                CreateWindowAux::new()
                    .colormap(cmap_id)
                    .background_pixel(0)
                    .border_pixel(0)
                    .event_mask(event_mask)
                    .override_redirect(1),
            )
        } else {
            let mut aux = CreateWindowAux::new()
                .background_pixel(screen.black_pixel)
                .event_mask(event_mask);
            if is_popup {
                aux = aux.override_redirect(1);
            }
            (COPY_DEPTH_FROM_PARENT, screen.root_depth, 0u32, aux)
        };

        if conn
            .create_window(
                create_depth,
                win_id,
                screen.root,
                win_x as i16,
                win_y as i16,
                phys_w,
                phys_h,
                0,
                WindowClass::INPUT_OUTPUT,
                visual_id,
                &win_aux,
            )
            .is_err()
        {
            if let Some(cmap) = created_colormap {
                let _ = conn.free_colormap(cmap);
            }
            ctrl.client.clear_wakeup();
            ctrl.client.close();
            return;
        }

        let _ = conn.create_gc(gc_id, win_id, &CreateGCAux::new());

        let wm_protocols = intern_atom(&conn, b"WM_PROTOCOLS");
        let wm_delete = intern_atom(&conn, b"WM_DELETE_WINDOW");
        if let (Some(proto), Some(del)) = (wm_protocols, wm_delete) {
            let _ =
                conn.change_property32(PropMode::REPLACE, win_id, proto, AtomEnum::ATOM, &[del]);
        }

        let _ = conn.change_property8(
            PropMode::REPLACE,
            win_id,
            AtomEnum::WM_NAME,
            AtomEnum::STRING,
            b"Debuds",
        );

        if !is_popup {
            let mut hints = [0u32; 18];
            hints[0] = (1 << 4) | (1 << 5); // PMinSize | PMaxSize
            hints[5] = phys_w as u32; // min_width
            hints[6] = phys_h as u32; // min_height
            hints[7] = phys_w as u32; // max_width
            hints[8] = phys_h as u32; // max_height
            let _ = conn.change_property32(
                PropMode::REPLACE,
                win_id,
                AtomEnum::WM_NORMAL_HINTS,
                AtomEnum::WM_SIZE_HINTS,
                &hints,
            );
        }

        let _ = conn.map_window(win_id);
        if is_popup {
            let _ = conn.grab_pointer(
                true,
                win_id,
                EventMask::BUTTON_PRESS | EventMask::BUTTON_RELEASE | EventMask::POINTER_MOTION,
                GrabMode::ASYNC,
                GrabMode::ASYNC,
                NONE,
                NONE,
                CURRENT_TIME,
            );
            let _ =
                conn.grab_keyboard(true, win_id, CURRENT_TIME, GrabMode::ASYNC, GrabMode::ASYNC);
        }
        let _ = conn.flush();

        let mut timers = TimerTracker::new();
        let mut pixmap: Option<Pixmap> = None;
        let x11_fd = conn.stream().as_raw_fd();

        loop {
            ctrl.drain_ipc();
            timers.sync_and_fire(&mut ctrl);

            if ctrl.should_exit {
                break;
            }

            if ctrl.should_focus_main {
                ctrl.should_focus_main = false;
                let _ = conn.configure_window(
                    win_id,
                    &x11rb::protocol::xproto::ConfigureWindowAux::new()
                        .stack_mode(x11rb::protocol::xproto::StackMode::ABOVE),
                );
                let _ = conn.flush();
            }

            if ctrl.size_changed {
                ctrl.size_changed = false;
                phys_w = (ctrl.layout.width * scale).round().max(1.0) as u16;
                phys_h = (ctrl.layout.height * scale).round().max(1.0) as u16;
                if is_popup {
                    let margin = (10.0 * scale).round() as i32;
                    let (nx, ny) = match ctrl.model.mode {
                        WindowMode::Popup {
                            anchor: Some(anchor),
                        }
                        | WindowMode::Menu {
                            anchor: Some(anchor),
                        } => compute_popup_position(
                            anchor,
                            (phys_w as i32, phys_h as i32),
                            work,
                            margin,
                        ),
                        _ => (
                            (work.2 - phys_w as i32 - margin).max(margin),
                            (work.3 - phys_h as i32 - margin).max(margin),
                        ),
                    };
                    let _ = conn.configure_window(
                        win_id,
                        &x11rb::protocol::xproto::ConfigureWindowAux::new()
                            .x(nx)
                            .y(ny)
                            .width(phys_w as u32)
                            .height(phys_h as u32),
                    );
                } else {
                    let mut hints = [0u32; 18];
                    hints[0] = (1 << 4) | (1 << 5); // PMinSize | PMaxSize
                    hints[5] = phys_w as u32;
                    hints[6] = phys_h as u32;
                    hints[7] = phys_w as u32;
                    hints[8] = phys_h as u32;
                    let _ = conn.change_property32(
                        PropMode::REPLACE,
                        win_id,
                        AtomEnum::WM_NORMAL_HINTS,
                        AtomEnum::WM_SIZE_HINTS,
                        &hints,
                    );
                    let _ = conn.configure_window(
                        win_id,
                        &x11rb::protocol::xproto::ConfigureWindowAux::new()
                            .width(phys_w as u32)
                            .height(phys_h as u32),
                    );
                }
                let _ = conn.flush();
                ctrl.dirty = true;
            }

            if ctrl.dirty {
                ctrl.dirty = false;
                let pw = (phys_w as u32).max(1);
                let ph = (phys_h as u32).max(1);
                let needs_alloc = match &pixmap {
                    Some(pm) => pm.width() != pw || pm.height() != ph,
                    None => true,
                };
                if needs_alloc {
                    pixmap = Pixmap::new(pw, ph);
                }
                if let Some(pm) = pixmap.as_mut() {
                    ctrl.render_into_pixmap(pm, scale);
                    rgba_premul_to_bgra_premul_in_place(pm.data_mut());
                    let _ = conn.put_image(
                        ImageFormat::Z_PIXMAP,
                        win_id,
                        gc_id,
                        phys_w,
                        phys_h,
                        0,
                        0,
                        0,
                        put_depth,
                        pm.data(),
                    );
                    let _ = conn.flush();
                }
            }

            let timeout = timers.poll_timeout_ms(&ctrl);
            let mut pfds = [
                libc::pollfd {
                    fd: x11_fd,
                    events: libc::POLLIN,
                    revents: 0,
                },
                libc::pollfd {
                    fd: pipe.read_fd,
                    events: libc::POLLIN,
                    revents: 0,
                },
            ];
            let rc = unsafe { libc::poll(pfds.as_mut_ptr(), pfds.len() as libc::nfds_t, timeout) };
            if rc < 0 {
                continue;
            }
            if pfds[1].revents & libc::POLLIN != 0 {
                pipe.drain();
            }

            while let Ok(Some(ev)) = conn.poll_for_event() {
                match ev {
                    Event::Expose(_) => {
                        ctrl.dirty = true;
                    }
                    Event::MotionNotify(m) => {
                        ctrl.on_mouse_move(m.event_x as f32 / scale, m.event_y as f32 / scale);
                    }
                    Event::LeaveNotify(_) => {
                        ctrl.on_mouse_leave();
                    }
                    Event::ButtonPress(b) => {
                        let outside = b.event_x < 0
                            || b.event_y < 0
                            || b.event_x >= phys_w as i16
                            || b.event_y >= phys_h as i16;
                        if is_popup && outside {
                            ctrl.should_exit = true;
                        } else if b.detail == 1 {
                            ctrl.on_mouse_down(b.event_x as f32 / scale, b.event_y as f32 / scale);
                        }
                    }
                    Event::ButtonRelease(b) if b.detail == 1 => {
                        ctrl.on_mouse_up(b.event_x as f32 / scale, b.event_y as f32 / scale);
                    }
                    Event::KeyPress(k) => {
                        // X11 keycode 9 is Escape on standard evdev keymaps
                        if is_popup && k.detail == 9 {
                            ctrl.should_exit = true;
                        }
                    }
                    Event::FocusOut(_) if is_popup => {
                        ctrl.should_exit = true;
                    }
                    Event::ClientMessage(cm) => {
                        if let Some(del) = wm_delete
                            && cm.data.as_data32()[0] == del
                        {
                            ctrl.should_exit = true;
                        }
                    }
                    Event::DestroyNotify(_) => {
                        ctrl.should_exit = true;
                    }
                    _ => {}
                }
            }
        }

        if is_popup {
            let _ = conn.ungrab_pointer(CURRENT_TIME);
            let _ = conn.ungrab_keyboard(CURRENT_TIME);
        }
        let _ = conn.destroy_window(win_id);
        if let Some(cmap) = created_colormap {
            let _ = conn.free_colormap(cmap);
        }
        let _ = conn.flush();
        ctrl.client.clear_wakeup();
        ctrl.client.close();
    }

    fn find_argb32_visual(screen: &Screen) -> Option<u32> {
        for depth in &screen.allowed_depths {
            if depth.depth == 32 {
                for visual in &depth.visuals {
                    if visual.class == VisualClass::TRUE_COLOR {
                        return Some(visual.visual_id);
                    }
                }
            }
        }
        None
    }

    fn intern_atom(conn: &RustConnection, name: &[u8]) -> Option<u32> {
        conn.intern_atom(false, name)
            .ok()?
            .reply()
            .ok()
            .map(|r| r.atom)
    }

    fn detect_x11_scale(conn: &RustConnection, root: u32) -> f32 {
        if let Ok(raw) = std::env::var("GDK_SCALE")
            && let Ok(val) = raw.parse::<f32>()
            && val >= 0.5
        {
            return val.clamp(0.5, 4.0);
        }
        if let Ok(cookie) = conn.get_property(
            false,
            root,
            AtomEnum::RESOURCE_MANAGER,
            AtomEnum::STRING,
            0,
            65_536,
        ) && let Ok(reply) = cookie.reply()
            && let Ok(text) = std::str::from_utf8(&reply.value)
        {
            for line in text.lines() {
                let trimmed = line.trim();
                if let Some(rest) = trimmed.strip_prefix("Xft.dpi:")
                    && let Ok(dpi) = rest.trim().parse::<f32>()
                    && dpi >= 48.0
                {
                    return (dpi / 96.0).clamp(0.5, 4.0);
                }
            }
        }
        1.0
    }
}

mod wayland_shell {
    use super::*;
    use std::fs::File;
    use std::os::fd::AsFd;
    use std::ptr;
    use std::sync::atomic::{AtomicBool, Ordering};

    use wayland_client::protocol::{
        wl_buffer, wl_compositor, wl_keyboard, wl_output, wl_pointer, wl_registry, wl_seat, wl_shm,
        wl_shm_pool, wl_surface,
    };
    use wayland_client::{Connection, Dispatch, QueueHandle, WEnum};
    use wayland_protocols::xdg::decoration::zv1::client::{
        zxdg_decoration_manager_v1, zxdg_toplevel_decoration_v1,
    };
    use wayland_protocols::xdg::shell::client::{xdg_surface, xdg_toplevel, xdg_wm_base};
    use wayland_protocols_wlr::layer_shell::v1::client::{
        zwlr_layer_shell_v1, zwlr_layer_surface_v1,
    };

    struct ShmSlot {
        pool: wl_shm_pool::WlShmPool,
        buffer: wl_buffer::WlBuffer,
        ptr: *mut u8,
        size: usize,
        width: u32,
        height: u32,
        in_use: Arc<AtomicBool>,
    }

    impl ShmSlot {
        fn new(
            shm: &wl_shm::WlShm,
            qh: &QueueHandle<WaylandState>,
            width: u32,
            height: u32,
        ) -> Option<Self> {
            let stride = (width * 4) as i32;
            let size = (width as usize) * (height as usize) * 4;
            let file = create_anonymous_file()?;
            file.set_len(size as u64).ok()?;
            let ptr = unsafe {
                libc::mmap(
                    ptr::null_mut(),
                    size,
                    libc::PROT_READ | libc::PROT_WRITE,
                    libc::MAP_SHARED,
                    file.as_raw_fd(),
                    0,
                )
            };
            if ptr == libc::MAP_FAILED {
                return None;
            }
            let pool = shm.create_pool(file.as_fd(), size as i32, qh, ());
            let in_use = Arc::new(AtomicBool::new(false));
            let buffer = pool.create_buffer(
                0,
                width as i32,
                height as i32,
                stride,
                wl_shm::Format::Argb8888,
                qh,
                in_use.clone(),
            );
            Some(Self {
                pool,
                buffer,
                ptr: ptr as *mut u8,
                size,
                width,
                height,
                in_use,
            })
        }
    }

    impl Drop for ShmSlot {
        fn drop(&mut self) {
            self.buffer.destroy();
            self.pool.destroy();
            unsafe {
                libc::munmap(self.ptr as *mut libc::c_void, self.size);
            }
        }
    }

    struct WaylandState {
        compositor: Option<wl_compositor::WlCompositor>,
        shm: Option<wl_shm::WlShm>,
        wm_base: Option<xdg_wm_base::XdgWmBase>,
        layer_shell: Option<zwlr_layer_shell_v1::ZwlrLayerShellV1>,
        decoration_manager: Option<zxdg_decoration_manager_v1::ZxdgDecorationManagerV1>,
        outputs: Vec<wl_output::WlOutput>,
        seat: Option<wl_seat::WlSeat>,
        pointer: Option<wl_pointer::WlPointer>,
        keyboard: Option<wl_keyboard::WlKeyboard>,
        surface: Option<wl_surface::WlSurface>,
        configured: bool,
        closed: bool,
        pointer_x: f32,
        pointer_y: f32,
        scale: i32,
        has_preferred_scale: bool,
        ctrl: UiController,
    }

    impl Dispatch<wl_registry::WlRegistry, ()> for WaylandState {
        fn event(
            state: &mut Self,
            registry: &wl_registry::WlRegistry,
            event: wl_registry::Event,
            _: &(),
            _: &Connection,
            qh: &QueueHandle<Self>,
        ) {
            if let wl_registry::Event::Global {
                name,
                interface,
                version,
            } = event
            {
                match interface.as_str() {
                    "wl_compositor" => {
                        state.compositor = Some(registry.bind(name, version.min(6), qh, ()));
                    }
                    "wl_shm" => {
                        state.shm = Some(registry.bind(name, version.min(1), qh, ()));
                    }
                    "xdg_wm_base" => {
                        state.wm_base = Some(registry.bind(name, version.min(2), qh, ()));
                    }
                    "zwlr_layer_shell_v1" => {
                        state.layer_shell = Some(registry.bind(name, version.min(4), qh, ()));
                    }
                    "zxdg_decoration_manager_v1" => {
                        state.decoration_manager =
                            Some(registry.bind(name, version.min(1), qh, ()));
                    }
                    "wl_output" => {
                        state
                            .outputs
                            .push(registry.bind(name, version.min(4), qh, ()));
                    }
                    "wl_seat" => {
                        state.seat = Some(registry.bind(name, version.min(5), qh, ()));
                    }
                    _ => {}
                }
            }
        }
    }

    impl Dispatch<wl_compositor::WlCompositor, ()> for WaylandState {
        fn event(
            _: &mut Self,
            _: &wl_compositor::WlCompositor,
            _: wl_compositor::Event,
            _: &(),
            _: &Connection,
            _: &QueueHandle<Self>,
        ) {
        }
    }

    impl Dispatch<wl_output::WlOutput, ()> for WaylandState {
        fn event(
            state: &mut Self,
            _: &wl_output::WlOutput,
            event: wl_output::Event,
            _: &(),
            _: &Connection,
            _: &QueueHandle<Self>,
        ) {
            if let wl_output::Event::Scale { factor } = event
                && !state.has_preferred_scale
                && factor >= 1
                && factor != state.scale
            {
                state.scale = factor;
                if let Some(ref surface) = state.surface {
                    surface.set_buffer_scale(factor);
                }
                state.ctrl.fonts.clear_glyphs();
                state.ctrl.dirty = true;
            }
        }
    }

    impl Dispatch<wl_surface::WlSurface, ()> for WaylandState {
        fn event(
            state: &mut Self,
            surface: &wl_surface::WlSurface,
            event: wl_surface::Event,
            _: &(),
            _: &Connection,
            _: &QueueHandle<Self>,
        ) {
            if let wl_surface::Event::PreferredBufferScale { factor } = event
                && factor >= 1
            {
                state.has_preferred_scale = true;
                if factor != state.scale {
                    state.scale = factor;
                    surface.set_buffer_scale(factor);
                    state.ctrl.fonts.clear_glyphs();
                    state.ctrl.dirty = true;
                }
            }
        }
    }

    impl Dispatch<wl_shm::WlShm, ()> for WaylandState {
        fn event(
            _: &mut Self,
            _: &wl_shm::WlShm,
            _: wl_shm::Event,
            _: &(),
            _: &Connection,
            _: &QueueHandle<Self>,
        ) {
        }
    }

    impl Dispatch<wl_shm_pool::WlShmPool, ()> for WaylandState {
        fn event(
            _: &mut Self,
            _: &wl_shm_pool::WlShmPool,
            _: wl_shm_pool::Event,
            _: &(),
            _: &Connection,
            _: &QueueHandle<Self>,
        ) {
        }
    }

    impl Dispatch<wl_buffer::WlBuffer, Arc<AtomicBool>> for WaylandState {
        fn event(
            _: &mut Self,
            _: &wl_buffer::WlBuffer,
            event: wl_buffer::Event,
            in_use: &Arc<AtomicBool>,
            _: &Connection,
            _: &QueueHandle<Self>,
        ) {
            if matches!(event, wl_buffer::Event::Release) {
                in_use.store(false, Ordering::Release);
            }
        }
    }

    impl Dispatch<xdg_wm_base::XdgWmBase, ()> for WaylandState {
        fn event(
            _: &mut Self,
            wm_base: &xdg_wm_base::XdgWmBase,
            event: xdg_wm_base::Event,
            _: &(),
            _: &Connection,
            _: &QueueHandle<Self>,
        ) {
            if let xdg_wm_base::Event::Ping { serial } = event {
                wm_base.pong(serial);
            }
        }
    }

    impl Dispatch<xdg_surface::XdgSurface, ()> for WaylandState {
        fn event(
            state: &mut Self,
            xdg_surface: &xdg_surface::XdgSurface,
            event: xdg_surface::Event,
            _: &(),
            _: &Connection,
            _: &QueueHandle<Self>,
        ) {
            if let xdg_surface::Event::Configure { serial } = event {
                xdg_surface.ack_configure(serial);
                state.configured = true;
                state.ctrl.dirty = true;
            }
        }
    }

    impl Dispatch<xdg_toplevel::XdgToplevel, ()> for WaylandState {
        fn event(
            state: &mut Self,
            _: &xdg_toplevel::XdgToplevel,
            event: xdg_toplevel::Event,
            _: &(),
            _: &Connection,
            _: &QueueHandle<Self>,
        ) {
            if matches!(event, xdg_toplevel::Event::Close) {
                state.closed = true;
            }
        }
    }

    impl Dispatch<zxdg_decoration_manager_v1::ZxdgDecorationManagerV1, ()> for WaylandState {
        fn event(
            _: &mut Self,
            _: &zxdg_decoration_manager_v1::ZxdgDecorationManagerV1,
            _: zxdg_decoration_manager_v1::Event,
            _: &(),
            _: &Connection,
            _: &QueueHandle<Self>,
        ) {
        }
    }

    impl Dispatch<zxdg_toplevel_decoration_v1::ZxdgToplevelDecorationV1, ()> for WaylandState {
        fn event(
            _: &mut Self,
            _: &zxdg_toplevel_decoration_v1::ZxdgToplevelDecorationV1,
            _: zxdg_toplevel_decoration_v1::Event,
            _: &(),
            _: &Connection,
            _: &QueueHandle<Self>,
        ) {
        }
    }

    impl Dispatch<zwlr_layer_shell_v1::ZwlrLayerShellV1, ()> for WaylandState {
        fn event(
            _: &mut Self,
            _: &zwlr_layer_shell_v1::ZwlrLayerShellV1,
            _: zwlr_layer_shell_v1::Event,
            _: &(),
            _: &Connection,
            _: &QueueHandle<Self>,
        ) {
        }
    }

    impl Dispatch<zwlr_layer_surface_v1::ZwlrLayerSurfaceV1, ()> for WaylandState {
        fn event(
            state: &mut Self,
            layer_surface: &zwlr_layer_surface_v1::ZwlrLayerSurfaceV1,
            event: zwlr_layer_surface_v1::Event,
            _: &(),
            _: &Connection,
            _: &QueueHandle<Self>,
        ) {
            match event {
                zwlr_layer_surface_v1::Event::Configure { serial, .. } => {
                    layer_surface.ack_configure(serial);
                    state.configured = true;
                    state.ctrl.dirty = true;
                }
                zwlr_layer_surface_v1::Event::Closed => {
                    state.closed = true;
                }
                _ => {}
            }
        }
    }

    impl Dispatch<wl_seat::WlSeat, ()> for WaylandState {
        fn event(
            state: &mut Self,
            seat: &wl_seat::WlSeat,
            event: wl_seat::Event,
            _: &(),
            _: &Connection,
            qh: &QueueHandle<Self>,
        ) {
            if let wl_seat::Event::Capabilities {
                capabilities: WEnum::Value(caps),
            } = event
            {
                if caps.contains(wl_seat::Capability::Pointer) && state.pointer.is_none() {
                    state.pointer = Some(seat.get_pointer(qh, ()));
                }
                if caps.contains(wl_seat::Capability::Keyboard) && state.keyboard.is_none() {
                    state.keyboard = Some(seat.get_keyboard(qh, ()));
                }
            }
        }
    }

    impl Dispatch<wl_pointer::WlPointer, ()> for WaylandState {
        fn event(
            state: &mut Self,
            _: &wl_pointer::WlPointer,
            event: wl_pointer::Event,
            _: &(),
            _: &Connection,
            _: &QueueHandle<Self>,
        ) {
            match event {
                wl_pointer::Event::Motion {
                    surface_x,
                    surface_y,
                    ..
                } => {
                    state.pointer_x = surface_x as f32;
                    state.pointer_y = surface_y as f32;
                    state.ctrl.on_mouse_move(state.pointer_x, state.pointer_y);
                }
                wl_pointer::Event::Leave { .. } => {
                    state.ctrl.on_mouse_leave();
                }
                wl_pointer::Event::Button {
                    button,
                    state: WEnum::Value(btn_state),
                    ..
                } => {
                    // BTN_LEFT == 272
                    if button == 272 {
                        match btn_state {
                            wl_pointer::ButtonState::Pressed => {
                                state.ctrl.on_mouse_down(state.pointer_x, state.pointer_y);
                            }
                            wl_pointer::ButtonState::Released => {
                                state.ctrl.on_mouse_up(state.pointer_x, state.pointer_y);
                            }
                            _ => {}
                        }
                    }
                }
                _ => {}
            }
        }
    }

    impl Dispatch<wl_keyboard::WlKeyboard, ()> for WaylandState {
        fn event(
            state: &mut Self,
            _: &wl_keyboard::WlKeyboard,
            event: wl_keyboard::Event,
            _: &(),
            _: &Connection,
            _: &QueueHandle<Self>,
        ) {
            match event {
                wl_keyboard::Event::Key {
                    key,
                    state: WEnum::Value(wl_keyboard::KeyState::Pressed),
                    ..
                } => {
                    // Linux input KEY_ESC == 1
                    if (state.ctrl.layout.is_popup || state.ctrl.layout.is_menu) && key == 1 {
                        state.closed = true;
                    }
                }
                wl_keyboard::Event::Leave { .. }
                    if state.ctrl.layout.is_popup || state.ctrl.layout.is_menu =>
                {
                    state.closed = true;
                }
                _ => {}
            }
        }
    }

    pub fn try_run(ctrl: UiController) -> Result<(), Box<UiController>> {
        let Ok(conn) = Connection::connect_to_env() else {
            return Err(Box::new(ctrl));
        };
        let Some(pipe) = WakePipe::new() else {
            return Err(Box::new(ctrl));
        };

        let mut event_queue = conn.new_event_queue::<WaylandState>();
        let qh = event_queue.handle();

        let mut state = WaylandState {
            compositor: None,
            shm: None,
            wm_base: None,
            layer_shell: None,
            decoration_manager: None,
            outputs: Vec::new(),
            seat: None,
            pointer: None,
            keyboard: None,
            surface: None,
            configured: false,
            closed: false,
            pointer_x: 0.0,
            pointer_y: 0.0,
            scale: 1,
            has_preferred_scale: false,
            ctrl,
        };

        let display = conn.display();
        let _registry = display.get_registry(&qh, ());
        if event_queue.roundtrip(&mut state).is_err() {
            return Err(Box::new(state.ctrl));
        }

        let (Some(compositor), Some(shm)) = (state.compositor.clone(), state.shm.clone()) else {
            return Err(Box::new(state.ctrl));
        };

        let surface = compositor.create_surface(&qh, ());
        if state.scale > 1 {
            surface.set_buffer_scale(state.scale);
        }
        state.surface = Some(surface.clone());

        let is_popup = state.ctrl.layout.is_popup || state.ctrl.layout.is_menu;
        let _layer_surface_hold;
        let _xdg_surface_hold;
        let _xdg_toplevel_hold;
        let _xdg_decoration_hold;

        if is_popup && let Some(layer_shell) = state.layer_shell.clone() {
            let ls = layer_shell.get_layer_surface(
                &surface,
                None,
                zwlr_layer_shell_v1::Layer::Overlay,
                "debuds-popup".into(),
                &qh,
                (),
            );
            let popup_w = state.ctrl.layout.width.round() as u32;
            let popup_h = state.ctrl.layout.height.round() as u32;
            ls.set_size(popup_w, popup_h);
            let (anchor, (top, right, bottom, left)) =
                compute_layer_shell_anchor(state.ctrl.model.mode, popup_w as i32);
            ls.set_anchor(anchor);
            ls.set_margin(top, right, bottom, left);
            ls.set_keyboard_interactivity(zwlr_layer_surface_v1::KeyboardInteractivity::OnDemand);
            _layer_surface_hold = Some(ls);
            _xdg_surface_hold = None;
            _xdg_toplevel_hold = None;
            _xdg_decoration_hold = None;
        } else if let Some(wm_base) = state.wm_base.clone() {
            let xs = wm_base.get_xdg_surface(&surface, &qh, ());
            let tl = xs.get_toplevel(&qh, ());
            tl.set_title("Debuds".into());
            tl.set_app_id("com.ky598.debuds".into());
            let w = state.ctrl.layout.width.round() as i32;
            let h = state.ctrl.layout.height.round() as i32;
            tl.set_min_size(w, h);
            tl.set_max_size(w, h);
            let dec = state.decoration_manager.as_ref().map(|dm| {
                let d = dm.get_toplevel_decoration(&tl, &qh, ());
                d.set_mode(zxdg_toplevel_decoration_v1::Mode::ServerSide);
                d
            });
            _layer_surface_hold = None;
            _xdg_surface_hold = Some(xs);
            _xdg_toplevel_hold = Some(tl);
            _xdg_decoration_hold = dec;
        } else {
            return Err(Box::new(state.ctrl));
        }

        surface.commit();
        let _ = conn.flush();

        let write_fd = pipe.write_fd;
        state.ctrl.client.set_wakeup(Arc::new(move || {
            let b: u8 = 1;
            unsafe {
                let _ = libc::write(write_fd, &b as *const u8 as *const libc::c_void, 1);
            }
        }));

        let mut timers = TimerTracker::new();
        let mut pixmap: Option<Pixmap> = None;
        let mut shm_slots: [Option<ShmSlot>; 2] = [None, None];
        let wl_fd = conn.as_fd().as_raw_fd();

        loop {
            state.ctrl.drain_ipc();
            timers.sync_and_fire(&mut state.ctrl);

            if state.closed || state.ctrl.should_exit {
                break;
            }

            if state.ctrl.size_changed {
                state.ctrl.size_changed = false;
                if let Some(ref ls) = _layer_surface_hold {
                    ls.set_size(
                        state.ctrl.layout.width.round() as u32,
                        state.ctrl.layout.height.round() as u32,
                    );
                    surface.commit();
                } else if let Some(ref tl) = _xdg_toplevel_hold {
                    let w = state.ctrl.layout.width.round() as i32;
                    let h = state.ctrl.layout.height.round() as i32;
                    tl.set_min_size(w, h);
                    tl.set_max_size(w, h);
                    surface.commit();
                }
                state.ctrl.dirty = true;
            }

            if state.configured && state.ctrl.dirty {
                state.ctrl.dirty = false;
                let scale_f = state.scale.max(1) as f32;
                let w = (state.ctrl.layout.width * scale_f).round().max(1.0) as u32;
                let h = (state.ctrl.layout.height * scale_f).round().max(1.0) as u32;
                let needs_alloc = match &pixmap {
                    Some(pm) => pm.width() != w || pm.height() != h,
                    None => true,
                };
                if needs_alloc {
                    pixmap = Pixmap::new(w, h);
                }
                if let Some(pm) = pixmap.as_mut() {
                    state.ctrl.render_into_pixmap(pm, scale_f);
                    rgba_premul_to_bgra_premul_in_place(pm.data_mut());
                    let slot_idx = shm_slots
                        .iter()
                        .position(|s| {
                            s.as_ref()
                                .map(|slot| !slot.in_use.load(Ordering::Acquire))
                                .unwrap_or(true)
                        })
                        .unwrap_or(0);
                    let needs_slot = match &shm_slots[slot_idx] {
                        Some(slot) => slot.width != w || slot.height != h,
                        None => true,
                    };
                    if needs_slot {
                        shm_slots[slot_idx] = ShmSlot::new(&shm, &qh, w, h);
                    }
                    if let Some(ref slot) = shm_slots[slot_idx] {
                        let bytes = pm.data();
                        if bytes.len() <= slot.size {
                            unsafe {
                                ptr::copy_nonoverlapping(bytes.as_ptr(), slot.ptr, bytes.len());
                            }
                            slot.in_use.store(true, Ordering::Release);
                            surface.attach(Some(&slot.buffer), 0, 0);
                            surface.damage_buffer(0, 0, w as i32, h as i32);
                            surface.commit();
                        }
                    }
                }
            }

            let _ = event_queue.dispatch_pending(&mut state);
            let _ = conn.flush();

            if state.closed || state.ctrl.should_exit {
                break;
            }

            if state.ctrl.dirty
                || (state.ctrl.has_active_animations() && timers.next_anim.is_none())
            {
                continue;
            }

            if let Some(guard) = event_queue.prepare_read() {
                let timeout = timers.poll_timeout_ms(&state.ctrl);
                let mut pfds = [
                    libc::pollfd {
                        fd: wl_fd,
                        events: libc::POLLIN,
                        revents: 0,
                    },
                    libc::pollfd {
                        fd: pipe.read_fd,
                        events: libc::POLLIN,
                        revents: 0,
                    },
                ];
                let rc =
                    unsafe { libc::poll(pfds.as_mut_ptr(), pfds.len() as libc::nfds_t, timeout) };
                if rc > 0 && pfds[0].revents & libc::POLLIN != 0 {
                    let _ = guard.read();
                } else {
                    drop(guard);
                }
                if rc > 0 && pfds[1].revents & libc::POLLIN != 0 {
                    pipe.drain();
                }
                let _ = event_queue.dispatch_pending(&mut state);
            }
        }

        state.ctrl.client.clear_wakeup();
        state.ctrl.client.close();
        Ok(())
    }

    fn compute_layer_shell_anchor(
        mode: WindowMode,
        popup_w: i32,
    ) -> (zwlr_layer_surface_v1::Anchor, (i32, i32, i32, i32)) {
        use zwlr_layer_surface_v1::Anchor;
        if let WindowMode::Popup {
            anchor: Some((ax, ay, aw, ah)),
        }
        | WindowMode::Menu {
            anchor: Some((ax, ay, aw, ah)),
        } = mode
        {
            if ay < 200 {
                let top = (ay + ah + 8).max(10);
                let left = (ax + aw / 2 - popup_w / 2).max(10);
                return (Anchor::Top | Anchor::Left, (top, 10, 10, left));
            }
            if ax > 400 {
                return (Anchor::Bottom | Anchor::Right, (10, 10, 10, 10));
            }
            let left = (ax + aw / 2 - popup_w / 2).max(10);
            return (Anchor::Bottom | Anchor::Left, (10, 10, 10, left));
        }
        (Anchor::Top | Anchor::Right, (10, 10, 10, 10))
    }

    fn create_anonymous_file() -> Option<File> {
        use std::os::fd::FromRawFd;
        let name = c"debuds-ui-shm";
        let fd = unsafe { libc::memfd_create(name.as_ptr(), libc::MFD_CLOEXEC) };
        if fd >= 0 {
            return Some(unsafe { File::from_raw_fd(fd) });
        }
        None
    }
}

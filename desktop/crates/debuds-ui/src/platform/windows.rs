use std::ffi::c_void;
use std::mem::size_of;
use std::ptr;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use debuds_core::formatting::compute_popup_position;
use debuds_core::icon::{TRAY_ICON_SIZE, render_earbud_icon_rgba, rgba_to_bgra_premultiplied};
use tiny_skia::Pixmap;
use windows::Win32::Foundation::{
    COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM,
};
use windows::Win32::Graphics::Gdi::{
    AC_SRC_ALPHA, AC_SRC_OVER, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION, BeginPaint,
    CreateBitmap, CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject,
    EndPaint, GetDC, HBITMAP, HDC, HGDIOBJ, MONITOR_DEFAULTTONEAREST, MONITORINFO,
    MonitorFromPoint, MonitorFromWindow, PAINTSTRUCT, ReleaseDC, SelectObject,
};
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress, LoadLibraryW};
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForMonitor, GetDpiForWindow,
    GetSystemMetricsForDpi, MDT_EFFECTIVE_DPI, SetProcessDpiAwarenessContext,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    ReleaseCapture, SetCapture, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent, VK_ESCAPE,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CS_HREDRAW, CS_VREDRAW, CreateIconIndirect, CreateWindowExW, DefWindowProcW,
    DestroyIcon, DestroyWindow, DispatchMessageW, GWLP_USERDATA, GetCursorPos, GetMessageW,
    GetSystemMenu, GetWindowLongPtrW, HICON, HTCAPTION, HTCLIENT, ICONINFO, IDC_ARROW, IDC_HAND,
    IMAGE_ICON, IsWindow, KillTimer, LR_DEFAULTCOLOR, LoadCursorW, LoadImageW, MF_SEPARATOR,
    MF_STRING, MSG, PM_REMOVE, PeekMessageW, PostMessageW, PostQuitMessage, RegisterClassExW,
    SM_CXICON, SM_CXSMICON, SM_CYICON, SM_CYSMICON, SW_MINIMIZE, SW_RESTORE, SW_SHOW,
    SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOZORDER, SendMessageW, SetCursor, SetForegroundWindow,
    SetTimer, SetWindowLongPtrW, SetWindowPos, ShowWindow, TranslateMessage, ULW_ALPHA,
    UpdateLayeredWindow, WA_INACTIVE, WM_ACTIVATE, WM_APP, WM_CLOSE, WM_DESTROY, WM_DPICHANGED,
    WM_ERASEBKGND, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_NCDESTROY,
    WM_NCLBUTTONDOWN, WM_PAINT, WM_QUIT, WM_SETCURSOR, WM_SYSCOMMAND, WM_TIMER, WNDCLASSEXW,
    WS_EX_APPWINDOW, WS_EX_LAYERED, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_MINIMIZEBOX, WS_POPUP,
    WS_SYSMENU,
};
use windows::core::{HRESULT, PCWSTR, s, w};

type DwmFlushFn = unsafe extern "system" fn() -> HRESULT;

fn dwm_flush() -> bool {
    static DWM_FLUSH: OnceLock<Option<DwmFlushFn>> = OnceLock::new();
    let func = *DWM_FLUSH.get_or_init(|| unsafe {
        let hmod = LoadLibraryW(w!("dwmapi.dll")).ok()?;
        let proc = GetProcAddress(hmod, s!("DwmFlush"))?;
        Some(std::mem::transmute::<
            unsafe extern "system" fn() -> isize,
            DwmFlushFn,
        >(proc))
    });
    match func {
        Some(f) => unsafe { f() }.is_ok(),
        None => false,
    }
}

use crate::layout::WindowMode;
use crate::paint::rgba_premul_to_bgra_premul_in_place;
use crate::platform::{
    ERROR_HINT_DURATION_MS, PULSE_INTERVAL_MS, RELATIVE_TIME_INTERVAL_MS, UiController,
};

const WM_IPC_WAKE: u32 = WM_APP + 1;
const WM_MOUSELEAVE: u32 = 0x02A3;
const IDM_QUIT_DEBUDS: usize = 0x1000;

const TIMER_RELATIVE_TIME: usize = 1;
const TIMER_PULSE: usize = 2;
const TIMER_ERROR_HINT: usize = 3;

struct LayeredSurface {
    mem_dc: HDC,
    hbmp: HBITMAP,
    old_obj: HGDIOBJ,
    bits_ptr: *mut u8,
    width: i32,
    height: i32,
}

impl LayeredSurface {
    fn new(width: i32, height: i32) -> Option<Self> {
        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                biHeight: -height, // top-down DIB
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        unsafe {
            let screen_dc = GetDC(None);
            let mem_dc = CreateCompatibleDC(Some(screen_dc));
            let _ = ReleaseDC(None, screen_dc);
            if mem_dc.0.is_null() {
                return None;
            }
            let mut bits_ptr: *mut c_void = ptr::null_mut();
            let Ok(hbmp) =
                CreateDIBSection(Some(mem_dc), &bmi, DIB_RGB_COLORS, &mut bits_ptr, None, 0)
            else {
                let _ = DeleteDC(mem_dc);
                return None;
            };
            if bits_ptr.is_null() {
                let _ = DeleteObject(HGDIOBJ(hbmp.0));
                let _ = DeleteDC(mem_dc);
                return None;
            }
            let old_obj = SelectObject(mem_dc, HGDIOBJ(hbmp.0));
            Some(Self {
                mem_dc,
                hbmp,
                old_obj,
                bits_ptr: bits_ptr as *mut u8,
                width,
                height,
            })
        }
    }
}

impl Drop for LayeredSurface {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.mem_dc, self.old_obj);
            let _ = DeleteObject(HGDIOBJ(self.hbmp.0));
            let _ = DeleteDC(self.mem_dc);
        }
    }
}

struct WindowState {
    ctrl: UiController,
    scale: f32,
    tracking_mouse: bool,
    timer_rel_active: bool,
    timer_pulse_active: bool,
    timer_err_active: bool,
    pixmap: Option<Pixmap>,
    layered_surface: Option<LayeredSurface>,
}

impl WindowState {
    fn is_transient(&self) -> bool {
        self.ctrl.layout.is_popup || self.ctrl.layout.is_menu
    }

    fn sync_timers(&mut self, hwnd: HWND) {
        let want_rel = self.ctrl.model.needs_relative_time_timer();
        if want_rel != self.timer_rel_active {
            unsafe {
                if want_rel {
                    let _ = SetTimer(
                        Some(hwnd),
                        TIMER_RELATIVE_TIME,
                        RELATIVE_TIME_INTERVAL_MS,
                        None,
                    );
                } else {
                    let _ = KillTimer(Some(hwnd), TIMER_RELATIVE_TIME);
                }
            }
            self.timer_rel_active = want_rel;
        }

        let want_pulse = self.ctrl.model.needs_pulse_timer();
        if want_pulse != self.timer_pulse_active {
            unsafe {
                if want_pulse {
                    let _ = SetTimer(Some(hwnd), TIMER_PULSE, PULSE_INTERVAL_MS, None);
                } else {
                    let _ = KillTimer(Some(hwnd), TIMER_PULSE);
                }
            }
            self.timer_pulse_active = want_pulse;
        }

        let want_err = self.ctrl.error_hint_deadline.is_some();
        if want_err != self.timer_err_active {
            unsafe {
                if want_err {
                    let _ = SetTimer(Some(hwnd), TIMER_ERROR_HINT, ERROR_HINT_DURATION_MS, None);
                } else {
                    let _ = KillTimer(Some(hwnd), TIMER_ERROR_HINT);
                }
            }
            self.timer_err_active = want_err;
        }
    }

    fn physical_client_size(&self) -> (i32, i32) {
        let w = (self.ctrl.layout.width * self.scale).round().max(1.0) as i32;
        let h = (self.ctrl.layout.height * self.scale).round().max(1.0) as i32;
        (w, h)
    }

    fn handle_size_change(&mut self, hwnd: HWND) {
        if !self.ctrl.size_changed {
            return;
        }
        self.ctrl.size_changed = false;
        if self.is_transient() {
            reposition_popup(hwnd, self);
        } else {
            let (pw, ph) = self.physical_client_size();
            unsafe {
                let _ = SetWindowPos(
                    hwnd,
                    None,
                    0,
                    0,
                    pw,
                    ph,
                    SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE,
                );
            }
        }
        self.ctrl.dirty = true;
    }

    fn request_repaint(&mut self, hwnd: HWND) {
        if !self.ctrl.dirty {
            return;
        }
        self.ctrl.dirty = false;
        present_layered_window(hwnd, self);
    }
}

fn is_window_animating(hwnd: HWND) -> bool {
    if !unsafe { IsWindow(Some(hwnd)).as_bool() } {
        return false;
    }
    let state_ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const WindowState };
    if state_ptr.is_null() {
        return false;
    }
    unsafe { (*state_ptr).ctrl.has_active_animations() }
}

pub fn run(ctrl: UiController) {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }

    let is_popup = ctrl.layout.is_popup;
    let is_menu = ctrl.layout.is_menu;
    let is_transient = is_popup || is_menu;
    let hinstance: HINSTANCE = unsafe { GetModuleHandleW(None).unwrap_or_default() }.into();
    let (init_dpi, work_area) = initial_monitor_dpi_and_work_area(ctrl.model.mode);
    let scale = (init_dpi as f32 / 96.0).max(0.5);

    let (icon_lg, icon_sm) = load_window_icons(hinstance, init_dpi);

    let class_name = if is_menu {
        w!("DebudsMenuWindowClass")
    } else if is_popup {
        w!("DebudsPopupWindowClass")
    } else {
        w!("DebudsMainWindowClass")
    };

    let wc = WNDCLASSEXW {
        cbSize: size_of::<WNDCLASSEXW>() as u32,
        style: CS_HREDRAW | CS_VREDRAW,
        lpfnWndProc: Some(wnd_proc),
        hInstance: hinstance,
        hIcon: icon_lg,
        hIconSm: icon_sm,
        hCursor: unsafe { LoadCursorW(None, IDC_ARROW).unwrap_or_default() },
        lpszClassName: class_name,
        ..Default::default()
    };
    unsafe {
        RegisterClassExW(&wc);
    }

    let phys_w = (ctrl.layout.width * scale).round().max(1.0) as i32;
    let phys_h = (ctrl.layout.height * scale).round().max(1.0) as i32;

    let (style, ex_style, win_x, win_y, win_w, win_h) = if is_transient {
        let margin = (10.0 * scale).round() as i32;
        let (px, py) = compute_popup_xy(ctrl.model.mode, work_area, phys_w, phys_h, margin);
        (
            WS_POPUP,
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_LAYERED,
            px,
            py,
            phys_w,
            phys_h,
        )
    } else {
        let style = WS_POPUP | WS_MINIMIZEBOX | WS_SYSMENU;
        let ex_style = WS_EX_LAYERED | WS_EX_APPWINDOW;
        let wx = work_area.left + ((work_area.right - work_area.left) - phys_w) / 2;
        let wy = work_area.top + ((work_area.bottom - work_area.top) - phys_h) / 2;
        (style, ex_style, wx, wy, phys_w, phys_h)
    };

    let title = w!("Debuds");

    let hwnd = match unsafe {
        CreateWindowExW(
            ex_style,
            class_name,
            title,
            style,
            win_x,
            win_y,
            win_w,
            win_h,
            None,
            None,
            Some(hinstance),
            None,
        )
    } {
        Ok(h) if !h.0.is_null() => h,
        _ => {
            destroy_icon_if_valid(icon_lg);
            destroy_icon_if_valid(icon_sm);
            return;
        }
    };

    // Re-read actual window DPI in case monitor differs
    let actual_dpi = unsafe { GetDpiForWindow(hwnd) };
    let final_scale = if actual_dpi > 0 {
        (actual_dpi as f32 / 96.0).max(0.5)
    } else {
        scale
    };

    if !is_transient {
        append_quit_menu_item(hwnd);
    }

    let hwnd_raw = hwnd.0 as isize;
    ctrl.client.set_wakeup(Arc::new(move || {
        let h = HWND(hwnd_raw as *mut c_void);
        unsafe {
            let _ = PostMessageW(Some(h), WM_IPC_WAKE, WPARAM(0), LPARAM(0));
        }
    }));

    let mut state = Box::new(WindowState {
        ctrl,
        scale: final_scale,
        tracking_mouse: false,
        timer_rel_active: false,
        timer_pulse_active: false,
        timer_err_active: false,
        pixmap: None,
        layered_surface: None,
    });
    state.sync_timers(hwnd);

    // Sync window geometry if actual window DPI differs from initial monitor estimate
    if (final_scale - scale).abs() > 0.01 {
        if is_transient {
            reposition_popup(hwnd, &state);
        } else {
            let (pw, ph) = state.physical_client_size();
            let actual_work = monitor_work_area_for_hwnd(hwnd);
            let wx = actual_work.left + ((actual_work.right - actual_work.left) - pw) / 2;
            let wy = actual_work.top + ((actual_work.bottom - actual_work.top) - ph) / 2;
            unsafe {
                let _ = SetWindowPos(hwnd, None, wx, wy, pw, ph, SWP_NOZORDER | SWP_NOACTIVATE);
            }
        }
    }

    let state_ptr = Box::into_raw(state);
    unsafe {
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, state_ptr as isize);
    }

    // Drain any IPC messages that arrived before wakeup was wired
    unsafe {
        let _ = PostMessageW(Some(hwnd), WM_IPC_WAKE, WPARAM(0), LPARAM(0));
    }

    unsafe {
        let state_ref = &mut *state_ptr;
        state_ref.ctrl.dirty = false;
        present_layered_window(hwnd, state_ref);
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
    }

    // Hybrid 0%-idle / DWM VSync-locked animation message loop
    let mut msg = MSG::default();
    loop {
        if !is_window_animating(hwnd) {
            let res = unsafe { GetMessageW(&mut msg, None, 0, 0) };
            if res.0 <= 0 {
                break;
            }
            unsafe {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        } else {
            let mut quit = false;
            while unsafe { PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() } {
                if msg.message == WM_QUIT {
                    quit = true;
                    break;
                }
                unsafe {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
            if quit {
                break;
            }

            let still_animating = if unsafe { IsWindow(Some(hwnd)).as_bool() } {
                let ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut WindowState };
                if !ptr.is_null() {
                    let state_ref = unsafe { &mut *ptr };
                    if state_ref.ctrl.has_active_animations() {
                        state_ref.ctrl.step_animations(Instant::now());
                        state_ref.sync_timers(hwnd);
                        state_ref.ctrl.dirty = false;
                        present_layered_window(hwnd, state_ref);
                    }
                    state_ref.ctrl.has_active_animations()
                } else {
                    false
                }
            } else {
                false
            };

            if still_animating && !dwm_flush() {
                std::thread::sleep(Duration::from_millis(8));
            }
        }
    }

    destroy_icon_if_valid(icon_lg);
    destroy_icon_if_valid(icon_sm);
}

unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let state_ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut WindowState };
    if state_ptr.is_null() {
        return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
    }
    if msg == WM_NCDESTROY {
        unsafe {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            let boxed = Box::from_raw(state_ptr);
            boxed.ctrl.client.clear_wakeup();
            drop(boxed);
        }
        return LRESULT(0);
    }
    let state = unsafe { &mut *state_ptr };

    match msg {
        WM_ERASEBKGND => LRESULT(1),

        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            unsafe {
                let _ = BeginPaint(hwnd, &mut ps);
                let _ = EndPaint(hwnd, &ps);
            }
            present_layered_window(hwnd, state);
            LRESULT(0)
        }

        WM_IPC_WAKE => {
            state.ctrl.drain_ipc();
            if state.ctrl.should_exit {
                unsafe {
                    let _ = DestroyWindow(hwnd);
                }
                return LRESULT(0);
            }
            if state.ctrl.should_focus_main {
                state.ctrl.should_focus_main = false;
                unsafe {
                    let _ = ShowWindow(hwnd, SW_RESTORE);
                    let _ = SetForegroundWindow(hwnd);
                }
            }
            state.handle_size_change(hwnd);
            state.sync_timers(hwnd);
            state.request_repaint(hwnd);
            LRESULT(0)
        }

        WM_TIMER => {
            match wparam.0 {
                TIMER_RELATIVE_TIME => state.ctrl.on_relative_time_tick(),
                TIMER_PULSE => state.ctrl.on_pulse_tick(),
                TIMER_ERROR_HINT => {
                    state.ctrl.on_error_hint_expired();
                    state.handle_size_change(hwnd);
                }
                _ => {}
            }
            state.sync_timers(hwnd);
            state.request_repaint(hwnd);
            LRESULT(0)
        }

        WM_MOUSEMOVE => {
            if !state.tracking_mouse {
                let mut tme = TRACKMOUSEEVENT {
                    cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                };
                unsafe {
                    let _ = TrackMouseEvent(&mut tme);
                }
                state.tracking_mouse = true;
            }
            let (lx, ly) = unpack_logical_xy(lparam, state.scale);
            state.ctrl.on_mouse_move(lx, ly);
            state.request_repaint(hwnd);
            LRESULT(0)
        }

        WM_MOUSELEAVE => {
            state.tracking_mouse = false;
            state.ctrl.on_mouse_leave();
            state.request_repaint(hwnd);
            LRESULT(0)
        }

        WM_SETCURSOR => {
            let hit_code = (lparam.0 & 0xFFFF) as u32;
            if hit_code == HTCLIENT {
                let cursor_id = if state.ctrl.model.hovered.is_some() {
                    IDC_HAND
                } else {
                    IDC_ARROW
                };
                if let Ok(hcur) = unsafe { LoadCursorW(None, cursor_id) } {
                    unsafe {
                        SetCursor(Some(hcur));
                    }
                }
                return LRESULT(1);
            }
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }

        WM_LBUTTONDOWN => {
            let (lx, ly) = unpack_logical_xy(lparam, state.scale);
            if !state.is_transient()
                && ly <= 38.0
                && state
                    .ctrl
                    .layout
                    .hit_test(&state.ctrl.model, lx, ly)
                    .is_none()
            {
                unsafe {
                    SendMessageW(
                        hwnd,
                        WM_NCLBUTTONDOWN,
                        Some(WPARAM(HTCAPTION as usize)),
                        Some(LPARAM(0)),
                    );
                }
                return LRESULT(0);
            }
            unsafe {
                SetCapture(hwnd);
            }
            state.ctrl.on_mouse_down(lx, ly);
            state.request_repaint(hwnd);
            LRESULT(0)
        }

        WM_LBUTTONUP => {
            unsafe {
                let _ = ReleaseCapture();
            }
            let (lx, ly) = unpack_logical_xy(lparam, state.scale);
            state.ctrl.on_mouse_up(lx, ly);
            if state.ctrl.should_exit {
                unsafe {
                    let _ = DestroyWindow(hwnd);
                }
                return LRESULT(0);
            }
            if state.ctrl.should_minimize {
                state.ctrl.should_minimize = false;
                state.ctrl.dirty = true;
                state.request_repaint(hwnd);
                unsafe {
                    let _ = ShowWindow(hwnd, SW_MINIMIZE);
                }
                return LRESULT(0);
            }
            state.handle_size_change(hwnd);
            state.sync_timers(hwnd);
            state.request_repaint(hwnd);
            LRESULT(0)
        }

        WM_DPICHANGED => {
            let new_dpi = (wparam.0 & 0xFFFF) as u32;
            if new_dpi > 0 {
                state.scale = (new_dpi as f32 / 96.0).max(0.5);
                state.ctrl.fonts.clear_glyphs();
                let (pw, ph) = state.physical_client_size();
                if state.is_transient() {
                    reposition_popup(hwnd, state);
                } else {
                    unsafe {
                        let (x, y, flags) = if lparam.0 != 0 {
                            let suggested = *(lparam.0 as *const RECT);
                            (suggested.left, suggested.top, SWP_NOZORDER | SWP_NOACTIVATE)
                        } else {
                            (0, 0, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE)
                        };
                        let _ = SetWindowPos(hwnd, None, x, y, pw, ph, flags);
                    }
                }
                state.ctrl.dirty = true;
                state.request_repaint(hwnd);
            }
            LRESULT(0)
        }

        WM_ACTIVATE => {
            if state.is_transient() && (wparam.0 & 0xFFFF) as u32 == WA_INACTIVE {
                unsafe {
                    let _ = DestroyWindow(hwnd);
                }
                return LRESULT(0);
            }
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }

        WM_KEYDOWN => {
            if state.is_transient() && wparam.0 as u16 == VK_ESCAPE.0 {
                unsafe {
                    let _ = DestroyWindow(hwnd);
                }
                return LRESULT(0);
            }
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }

        WM_SYSCOMMAND => {
            if (wparam.0 & 0xFFF0) == IDM_QUIT_DEBUDS {
                state.ctrl.quit_daemon();
                unsafe {
                    let _ = DestroyWindow(hwnd);
                }
                return LRESULT(0);
            }
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }

        WM_CLOSE => {
            unsafe {
                let _ = DestroyWindow(hwnd);
            }
            LRESULT(0)
        }

        WM_DESTROY => {
            unsafe {
                let _ = KillTimer(Some(hwnd), TIMER_RELATIVE_TIME);
                let _ = KillTimer(Some(hwnd), TIMER_PULSE);
                let _ = KillTimer(Some(hwnd), TIMER_ERROR_HINT);
                PostQuitMessage(0);
            }
            LRESULT(0)
        }

        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

fn unpack_logical_xy(lparam: LPARAM, scale: f32) -> (f32, f32) {
    let px = (lparam.0 & 0xFFFF) as i16 as f32;
    let py = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32;
    (px / scale, py / scale)
}

fn append_quit_menu_item(hwnd: HWND) {
    unsafe {
        let hmenu = GetSystemMenu(hwnd, false);
        if !hmenu.0.is_null() {
            let _ = AppendMenuW(hmenu, MF_SEPARATOR, 0, PCWSTR::null());
            let _ = AppendMenuW(hmenu, MF_STRING, IDM_QUIT_DEBUDS, w!("Quit Debuds"));
        }
    }
}

fn ensure_rendered_frame(state: &mut WindowState, pw: i32, ph: i32) -> bool {
    let w = pw.max(1) as u32;
    let h = ph.max(1) as u32;
    let needs_alloc = match &state.pixmap {
        Some(pm) => pm.width() != w || pm.height() != h,
        None => true,
    };
    if needs_alloc {
        state.pixmap = Pixmap::new(w, h);
    }
    let Some(pm) = state.pixmap.as_mut() else {
        return false;
    };
    state.ctrl.render_into_pixmap(pm, state.scale);
    rgba_premul_to_bgra_premul_in_place(pm.data_mut());
    true
}

fn present_layered_window(hwnd: HWND, state: &mut WindowState) {
    let (pw, ph) = state.physical_client_size();
    if !ensure_rendered_frame(state, pw, ph) {
        return;
    }
    let needs_surface = match &state.layered_surface {
        Some(surf) => surf.width != pw || surf.height != ph,
        None => true,
    };
    if needs_surface {
        state.layered_surface = LayeredSurface::new(pw, ph);
    }
    let (Some(pixmap), Some(surface)) = (state.pixmap.as_ref(), state.layered_surface.as_ref())
    else {
        return;
    };

    unsafe {
        let bytes = pixmap.data();
        ptr::copy_nonoverlapping(bytes.as_ptr(), surface.bits_ptr, bytes.len());
        let screen_dc = GetDC(None);
        let size = SIZE { cx: pw, cy: ph };
        let src_pt = POINT { x: 0, y: 0 };
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: 255,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        let _ = UpdateLayeredWindow(
            hwnd,
            Some(screen_dc),
            None,
            Some(&size),
            Some(surface.mem_dc),
            Some(&src_pt),
            COLORREF(0),
            Some(&blend),
            ULW_ALPHA,
        );
        let _ = ReleaseDC(None, screen_dc);
    }
}

fn reposition_popup(hwnd: HWND, state: &WindowState) {
    let (pw, ph) = state.physical_client_size();
    let work_area = monitor_work_area_for_hwnd(hwnd);
    let margin = (10.0 * state.scale).round() as i32;
    let (px, py) = compute_popup_xy(state.ctrl.model.mode, work_area, pw, ph, margin);
    unsafe {
        let _ = SetWindowPos(hwnd, None, px, py, pw, ph, SWP_NOZORDER | SWP_NOACTIVATE);
    }
}

fn compute_popup_xy(
    mode: WindowMode,
    work_area: RECT,
    phys_w: i32,
    phys_h: i32,
    margin: i32,
) -> (i32, i32) {
    let work = (
        work_area.left,
        work_area.top,
        work_area.right - work_area.left,
        work_area.bottom - work_area.top,
    );
    if let WindowMode::Popup {
        anchor: Some(anchor),
    }
    | WindowMode::Menu {
        anchor: Some(anchor),
    } = mode
    {
        compute_popup_position(anchor, (phys_w, phys_h), work, margin)
    } else {
        let x = (work_area.right - phys_w - margin).max(work_area.left + margin);
        let y = (work_area.bottom - phys_h - margin).max(work_area.top + margin);
        (x, y)
    }
}

fn initial_monitor_dpi_and_work_area(mode: WindowMode) -> (u32, RECT) {
    let pt = match mode {
        WindowMode::Popup {
            anchor: Some((ax, ay, aw, ah)),
        }
        | WindowMode::Menu {
            anchor: Some((ax, ay, aw, ah)),
        } => POINT {
            x: ax + aw / 2,
            y: ay + ah / 2,
        },
        _ => {
            let mut p = POINT::default();
            unsafe {
                let _ = GetCursorPos(&mut p);
            }
            p
        }
    };
    unsafe {
        let hmon = MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let work = if windows::Win32::Graphics::Gdi::GetMonitorInfoW(hmon, &mut mi).as_bool() {
            mi.rcWork
        } else {
            RECT {
                left: 0,
                top: 0,
                right: 1920,
                bottom: 1040,
            }
        };
        let mut dpi_x: u32 = 96;
        let mut dpi_y: u32 = 96;
        if GetDpiForMonitor(hmon, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y).is_err() {
            dpi_x = 96;
        }
        (dpi_x.max(96), work)
    }
}

fn monitor_work_area_for_hwnd(hwnd: HWND) -> RECT {
    unsafe {
        let hmon = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if windows::Win32::Graphics::Gdi::GetMonitorInfoW(hmon, &mut mi).as_bool() {
            mi.rcWork
        } else {
            RECT {
                left: 0,
                top: 0,
                right: 1920,
                bottom: 1040,
            }
        }
    }
}

fn destroy_icon_if_valid(icon: HICON) {
    if !icon.0.is_null() {
        unsafe {
            let _ = DestroyIcon(icon);
        }
    }
}

fn load_window_icons(hinstance: HINSTANCE, dpi: u32) -> (HICON, HICON) {
    let cx_lg = unsafe { GetSystemMetricsForDpi(SM_CXICON, dpi) }.max(16);
    let cy_lg = unsafe { GetSystemMetricsForDpi(SM_CYICON, dpi) }.max(16);
    let cx_sm = unsafe { GetSystemMetricsForDpi(SM_CXSMICON, dpi) }.max(16);
    let cy_sm = unsafe { GetSystemMetricsForDpi(SM_CYSMICON, dpi) }.max(16);

    let icon_lg = load_embedded_icon(hinstance, cx_lg, cy_lg).unwrap_or_else(create_fallback_icon);
    let icon_sm = load_embedded_icon(hinstance, cx_sm, cy_sm).unwrap_or_else(create_fallback_icon);
    (icon_lg, icon_sm)
}

fn load_embedded_icon(hinstance: HINSTANCE, cx: i32, cy: i32) -> Option<HICON> {
    let handle = unsafe {
        LoadImageW(
            Some(hinstance),
            PCWSTR(ptr::without_provenance(1)),
            IMAGE_ICON,
            cx,
            cy,
            LR_DEFAULTCOLOR,
        )
    }
    .ok()?;
    if handle.0.is_null() {
        None
    } else {
        Some(HICON(handle.0))
    }
}

/// Renders a crisp 32x32 SDF earbud icon as a fallback Win32 HICON if embedded resource loading fails.
fn create_fallback_icon() -> HICON {
    const SIZE: usize = TRAY_ICON_SIZE;
    // Blue accent badge ink (#3B82F6 -> premultiplied BGRA)
    let rgba = render_earbud_icon_rgba([59, 130, 246]);
    let bgra = rgba_to_bgra_premultiplied(&rgba);

    let bmi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: SIZE as i32,
            biHeight: -(SIZE as i32),
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };

    unsafe {
        let mut bits_ptr: *mut c_void = ptr::null_mut();
        let Ok(color_bmp) = CreateDIBSection(None, &bmi, DIB_RGB_COLORS, &mut bits_ptr, None, 0)
        else {
            return HICON::default();
        };
        if !bits_ptr.is_null() {
            ptr::copy_nonoverlapping(bgra.as_ptr(), bits_ptr as *mut u8, bgra.len());
        }
        let mask_bytes = [0u8; SIZE * (SIZE / 8)];
        let mask_bmp: HBITMAP = CreateBitmap(
            SIZE as i32,
            SIZE as i32,
            1,
            1,
            Some(mask_bytes.as_ptr() as *const c_void),
        );
        let ii = ICONINFO {
            fIcon: true.into(),
            xHotspot: 0,
            yHotspot: 0,
            hbmMask: mask_bmp,
            hbmColor: color_bmp,
        };
        let icon = CreateIconIndirect(&ii).unwrap_or_default();
        let _ = DeleteObject(HGDIOBJ(color_bmp.0));
        let _ = DeleteObject(HGDIOBJ(mask_bmp.0));
        icon
    }
}

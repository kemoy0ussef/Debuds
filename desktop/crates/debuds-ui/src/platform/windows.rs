use std::ffi::c_void;
use std::mem::size_of;
use std::ptr;
use std::sync::Arc;

use debuds_core::formatting::compute_popup_position;
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows::Win32::Graphics::Dwm::{DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute};
use windows::Win32::Graphics::Gdi::{
    AC_SRC_ALPHA, AC_SRC_OVER, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION, BeginPaint,
    CreateBitmap, CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject,
    EndPaint, GetDC, HBITMAP, HGDIOBJ, InvalidateRect, MONITOR_DEFAULTTONEAREST, MONITORINFO,
    MonitorFromPoint, MonitorFromWindow, PAINTSTRUCT, ReleaseDC, SelectObject, SetDIBitsToDevice,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{
    AdjustWindowRectExForDpi, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForMonitor,
    GetDpiForWindow, MDT_EFFECTIVE_DPI, SetProcessDpiAwarenessContext,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    ReleaseCapture, SetCapture, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent, VK_ESCAPE,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CS_HREDRAW, CS_VREDRAW, CreateIconIndirect, CreateWindowExW, DefWindowProcW,
    DestroyIcon, DestroyWindow, DispatchMessageW, GWLP_USERDATA, GetCursorPos, GetMessageW,
    GetSystemMenu, GetWindowLongPtrW, HICON, HTCLIENT, ICONINFO, IDC_ARROW, IDC_HAND, KillTimer,
    LoadCursorW, MF_SEPARATOR, MF_STRING, MSG, PostMessageW, PostQuitMessage, RegisterClassW,
    SW_RESTORE, SW_SHOW, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOZORDER, SetCursor, SetForegroundWindow,
    SetTimer, SetWindowLongPtrW, SetWindowPos, ShowWindow, TranslateMessage, ULW_ALPHA,
    UpdateLayeredWindow, WA_INACTIVE, WINDOW_EX_STYLE, WM_ACTIVATE, WM_APP, WM_CLOSE, WM_DESTROY,
    WM_DPICHANGED, WM_ERASEBKGND, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE,
    WM_NCDESTROY, WM_PAINT, WM_SETCURSOR, WM_SYSCOMMAND, WM_TIMER, WNDCLASSW, WS_CAPTION,
    WS_CLIPCHILDREN, WS_EX_LAYERED, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_MINIMIZEBOX, WS_OVERLAPPED,
    WS_POPUP, WS_SYSMENU,
};
use windows::core::{PCWSTR, w};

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

struct WindowState {
    ctrl: UiController,
    scale: f32,
    tracking_mouse: bool,
    timer_rel_active: bool,
    timer_pulse_active: bool,
    timer_err_active: bool,
}

impl WindowState {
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

    fn request_repaint(&mut self, hwnd: HWND) {
        if !self.ctrl.dirty {
            return;
        }
        self.ctrl.dirty = false;
        if self.ctrl.layout.is_popup {
            present_layered_popup(hwnd, self);
        } else {
            unsafe {
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
        }
    }
}

pub fn run(ctrl: UiController) {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }

    let is_popup = ctrl.layout.is_popup;
    let hinstance = unsafe { GetModuleHandleW(None).unwrap_or_default() };
    let icon = create_earbud_icon();

    let class_name = if is_popup {
        w!("DebudsPopupWindowClass")
    } else {
        w!("DebudsMainWindowClass")
    };

    let wc = WNDCLASSW {
        style: CS_HREDRAW | CS_VREDRAW,
        lpfnWndProc: Some(wnd_proc),
        hInstance: hinstance.into(),
        hIcon: icon,
        hCursor: unsafe { LoadCursorW(None, IDC_ARROW).unwrap_or_default() },
        lpszClassName: class_name,
        ..Default::default()
    };
    unsafe {
        RegisterClassW(&wc);
    }

    let (init_dpi, work_area) = initial_monitor_dpi_and_work_area(ctrl.model.mode);
    let scale = (init_dpi as f32 / 96.0).max(0.5);

    let phys_w = (ctrl.layout.width * scale).round().max(1.0) as i32;
    let phys_h = (ctrl.layout.height * scale).round().max(1.0) as i32;

    let (style, ex_style, win_x, win_y, win_w, win_h) = if is_popup {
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
        let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX | WS_CLIPCHILDREN;
        let ex_style = WINDOW_EX_STYLE(0);
        let mut rect = RECT {
            left: 0,
            top: 0,
            right: phys_w,
            bottom: phys_h,
        };
        unsafe {
            let _ = AdjustWindowRectExForDpi(&mut rect, style, false, ex_style, init_dpi);
        }
        let ww = rect.right - rect.left;
        let wh = rect.bottom - rect.top;
        let wx = work_area.left + ((work_area.right - work_area.left) - ww) / 2;
        let wy = work_area.top + ((work_area.bottom - work_area.top) - wh) / 2;
        (style, ex_style, wx, wy, ww, wh)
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
            Some(hinstance.into()),
            None,
        )
    } {
        Ok(h) if !h.0.is_null() => h,
        _ => {
            if !icon.0.is_null() {
                unsafe {
                    let _ = DestroyIcon(icon);
                }
            }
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

    if !is_popup {
        apply_immersive_dark_mode(hwnd, ctrl.model.state.resolved_dark());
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
    });
    state.sync_timers(hwnd);

    // Sync window geometry if actual window DPI differs from initial monitor estimate
    if (final_scale - scale).abs() > 0.01 {
        if is_popup {
            reposition_popup(hwnd, &state);
        } else {
            let (pw, ph) = state.physical_client_size();
            let actual_work = monitor_work_area_for_hwnd(hwnd);
            let mut rect = RECT {
                left: 0,
                top: 0,
                right: pw,
                bottom: ph,
            };
            unsafe {
                let _ = AdjustWindowRectExForDpi(&mut rect, style, false, ex_style, actual_dpi);
                let ww = rect.right - rect.left;
                let wh = rect.bottom - rect.top;
                let wx = actual_work.left + ((actual_work.right - actual_work.left) - ww) / 2;
                let wy = actual_work.top + ((actual_work.bottom - actual_work.top) - wh) / 2;
                let _ = SetWindowPos(hwnd, None, wx, wy, ww, wh, SWP_NOZORDER | SWP_NOACTIVATE);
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

    if is_popup {
        unsafe {
            let state_ref = &mut *state_ptr;
            present_layered_popup(hwnd, state_ref);
            let _ = ShowWindow(hwnd, SW_SHOW);
            let _ = SetForegroundWindow(hwnd);
        }
    } else {
        unsafe {
            let _ = ShowWindow(hwnd, SW_SHOW);
            let _ = SetForegroundWindow(hwnd);
        }
    }

    let mut msg = MSG::default();
    unsafe {
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }

    if !icon.0.is_null() {
        unsafe {
            let _ = DestroyIcon(icon);
        }
    }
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
            if state.ctrl.layout.is_popup {
                let mut ps = PAINTSTRUCT::default();
                unsafe {
                    let _ = BeginPaint(hwnd, &mut ps);
                    let _ = EndPaint(hwnd, &ps);
                }
                present_layered_popup(hwnd, state);
            } else {
                paint_main_window(hwnd, state);
            }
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
            if state.ctrl.dark_changed && !state.ctrl.layout.is_popup {
                state.ctrl.dark_changed = false;
                apply_immersive_dark_mode(hwnd, state.ctrl.model.state.resolved_dark());
            }
            if state.ctrl.size_changed && state.ctrl.layout.is_popup {
                state.ctrl.size_changed = false;
                reposition_popup(hwnd, state);
            }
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
                    if state.ctrl.size_changed && state.ctrl.layout.is_popup {
                        state.ctrl.size_changed = false;
                        reposition_popup(hwnd, state);
                    }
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
            unsafe {
                SetCapture(hwnd);
            }
            let (lx, ly) = unpack_logical_xy(lparam, state.scale);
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
            if state.ctrl.dark_changed && !state.ctrl.layout.is_popup {
                state.ctrl.dark_changed = false;
                apply_immersive_dark_mode(hwnd, state.ctrl.model.state.resolved_dark());
            }
            if state.ctrl.size_changed && state.ctrl.layout.is_popup {
                state.ctrl.size_changed = false;
                reposition_popup(hwnd, state);
            }
            state.sync_timers(hwnd);
            state.request_repaint(hwnd);
            LRESULT(0)
        }

        WM_DPICHANGED => {
            let new_dpi = (wparam.0 & 0xFFFF) as u32;
            if new_dpi > 0 {
                state.scale = (new_dpi as f32 / 96.0).max(0.5);
                let (pw, ph) = state.physical_client_size();
                if state.ctrl.layout.is_popup {
                    reposition_popup(hwnd, state);
                } else {
                    let style =
                        WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX | WS_CLIPCHILDREN;
                    let mut rect = RECT {
                        left: 0,
                        top: 0,
                        right: pw,
                        bottom: ph,
                    };
                    unsafe {
                        let _ = AdjustWindowRectExForDpi(
                            &mut rect,
                            style,
                            false,
                            WINDOW_EX_STYLE(0),
                            new_dpi,
                        );
                        let _ = SetWindowPos(
                            hwnd,
                            None,
                            0,
                            0,
                            rect.right - rect.left,
                            rect.bottom - rect.top,
                            SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE,
                        );
                    }
                }
                state.ctrl.dirty = true;
                state.request_repaint(hwnd);
            }
            LRESULT(0)
        }

        WM_ACTIVATE => {
            if state.ctrl.layout.is_popup && (wparam.0 & 0xFFFF) as u32 == WA_INACTIVE {
                unsafe {
                    let _ = DestroyWindow(hwnd);
                }
                return LRESULT(0);
            }
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }

        WM_KEYDOWN => {
            if state.ctrl.layout.is_popup && wparam.0 as u16 == VK_ESCAPE.0 {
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

fn apply_immersive_dark_mode(hwnd: HWND, dark: bool) {
    let val: i32 = if dark { 1 } else { 0 };
    unsafe {
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            &val as *const i32 as *const c_void,
            size_of::<i32>() as u32,
        );
    }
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

fn paint_main_window(hwnd: HWND, state: &mut WindowState) {
    let (pw, ph) = state.physical_client_size();
    let Some(mut pixmap) = state
        .ctrl
        .render_to_pixmap(pw as u32, ph as u32, state.scale)
    else {
        return;
    };
    rgba_premul_to_bgra_premul_in_place(pixmap.data_mut());

    let bmi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: pw,
            biHeight: -ph, // top-down DIB
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };

    let mut ps = PAINTSTRUCT::default();
    unsafe {
        let hdc = BeginPaint(hwnd, &mut ps);
        if !hdc.0.is_null() {
            let _ = SetDIBitsToDevice(
                hdc,
                0,
                0,
                pw as u32,
                ph as u32,
                0,
                0,
                0,
                ph as u32,
                pixmap.data().as_ptr() as *const c_void,
                &bmi,
                DIB_RGB_COLORS,
            );
        }
        let _ = EndPaint(hwnd, &ps);
    }
}

fn present_layered_popup(hwnd: HWND, state: &mut WindowState) {
    let (pw, ph) = state.physical_client_size();
    let Some(mut pixmap) = state
        .ctrl
        .render_to_pixmap(pw as u32, ph as u32, state.scale)
    else {
        return;
    };
    rgba_premul_to_bgra_premul_in_place(pixmap.data_mut());

    let bmi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: pw,
            biHeight: -ph,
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
        let mut bits_ptr: *mut c_void = ptr::null_mut();
        let hbmp_res = CreateDIBSection(Some(mem_dc), &bmi, DIB_RGB_COLORS, &mut bits_ptr, None, 0);
        if let Ok(hbmp) = hbmp_res
            && !bits_ptr.is_null()
        {
            let bytes = pixmap.data();
            ptr::copy_nonoverlapping(bytes.as_ptr(), bits_ptr as *mut u8, bytes.len());
            let old = SelectObject(mem_dc, HGDIOBJ(hbmp.0));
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
                Some(mem_dc),
                Some(&src_pt),
                COLORREF(0),
                Some(&blend),
                ULW_ALPHA,
            );
            SelectObject(mem_dc, old);
            let _ = DeleteObject(HGDIOBJ(hbmp.0));
        }
        let _ = DeleteDC(mem_dc);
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

/// Renders a crisp 32x32 SDF earbud icon as a Win32 HICON.
fn create_earbud_icon() -> HICON {
    const SIZE: usize = 32;
    let mut bgra = vec![0u8; SIZE * SIZE * 4];
    for py in 0..SIZE {
        for px in 0..SIZE {
            let mut hits = 0u32;
            for sy in 0..4 {
                for sx in 0..4 {
                    let nx = (px as f32 + (sx as f32 + 0.5) / 4.0) / SIZE as f32;
                    let ny = (py as f32 + (sy as f32 + 0.5) / 4.0) / SIZE as f32;
                    if is_inside_earbud_pair(nx, ny) {
                        hits += 1;
                    }
                }
            }
            if hits > 0 {
                let alpha = ((hits * 255 + 8) / 16).min(255) as u8;
                let a = alpha as u32;
                let idx = (py * SIZE + px) * 4;
                // Blue accent badge ink (#3B82F6 -> premultiplied BGRA)
                bgra[idx] = ((246 * a + 127) / 255) as u8;
                bgra[idx + 1] = ((130 * a + 127) / 255) as u8;
                bgra[idx + 2] = ((59 * a + 127) / 255) as u8;
                bgra[idx + 3] = alpha;
            }
        }
    }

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

fn is_inside_earbud_pair(nx: f32, ny: f32) -> bool {
    let lx = nx - 0.30;
    let ly = ny - 0.36;
    let left_head = (lx * lx) / (0.145 * 0.145) + (ly * ly) / (0.165 * 0.165) <= 1.0;
    let left_stem = sd_capsule(nx, ny, 0.34, 0.44, 0.37, 0.78) <= 0.052;

    let rx = nx - 0.70;
    let ry = ny - 0.36;
    let right_head = (rx * rx) / (0.145 * 0.145) + (ry * ry) / (0.165 * 0.165) <= 1.0;
    let right_stem = sd_capsule(nx, ny, 0.66, 0.44, 0.63, 0.78) <= 0.052;

    left_head || left_stem || right_head || right_stem
}

fn sd_capsule(px: f32, py: f32, ax: f32, ay: f32, bx: f32, by: f32) -> f32 {
    let pax = px - ax;
    let pay = py - ay;
    let bax = bx - ax;
    let bay = by - ay;
    let denom = bax * bax + bay * bay;
    let h = if denom > 1e-6 {
        ((pax * bax + pay * bay) / denom).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let dx = pax - bax * h;
    let dy = pay - bay * h;
    (dx * dx + dy * dy).sqrt()
}

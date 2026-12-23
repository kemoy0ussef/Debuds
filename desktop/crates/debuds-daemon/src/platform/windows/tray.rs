use std::ffi::c_void;
use std::mem::size_of;
use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use debuds_core::formatting::format_tray_tooltip;
use debuds_core::icon::{TRAY_ICON_SIZE, render_tray_icon_rgba, rgba_to_bgra_premultiplied};
use debuds_core::model::{AppStateSnapshot, ConnectionStatus, DeviceSnapshot};
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateBitmap, CreateDIBSection, DIB_RGB_COLORS,
    DeleteObject,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Shell::{
    NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY, NOTIFYICONDATAW,
    NOTIFYICONIDENTIFIER, Shell_NotifyIconGetRect, Shell_NotifyIconW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CREATESTRUCTW, CreateIconIndirect, CreatePopupMenu, CreateWindowExW,
    DefWindowProcW, DestroyIcon, DestroyMenu, DestroyWindow, DispatchMessageW, GWLP_USERDATA,
    GetCursorPos, GetMessageW, GetWindowLongPtrW, HICON, ICONINFO, MF_STRING, MSG, PostMessageW,
    PostQuitMessage, RegisterClassW, RegisterWindowMessageW, SetForegroundWindow,
    SetWindowLongPtrW, TPM_NONOTIFY, TPM_RETURNCMD, TPM_RIGHTBUTTON, TrackPopupMenu,
    TranslateMessage, UnregisterClassW, WM_APP, WM_CLOSE, WM_CONTEXTMENU, WM_DESTROY, WM_LBUTTONUP,
    WM_NCCREATE, WM_NCDESTROY, WM_NULL, WM_RBUTTONUP, WNDCLASSW, WS_EX_TOOLWINDOW,
    WS_OVERLAPPEDWINDOW,
};
use windows::core::w;

use crate::platform::windows::bluetooth::system_taskbar_light_mode;

const TRAY_UID: u32 = 1;
const WM_TRAY_CALLBACK: u32 = WM_APP + 1;
const WM_TRAY_UPDATE_SNAPSHOT: u32 = WM_APP + 2;
const WM_TRAY_REFRESH_ICON: u32 = WM_APP + 3;
const WM_TRAY_SHUTDOWN: u32 = WM_APP + 4;

const ID_MENU_OPEN: usize = 1001;
const ID_MENU_QUIT: usize = 1002;

pub type TrayRectCallback = Arc<dyn Fn((i32, i32, i32, i32)) + Send + Sync>;

pub struct TrayCallbacks {
    pub on_left_click: TrayRectCallback,
    pub on_open_main: Arc<dyn Fn() + Send + Sync>,
    pub on_quit: Arc<dyn Fn() + Send + Sync>,
}

enum TrayAction {
    LeftClick((i32, i32, i32, i32)),
    OpenMain,
}

pub struct WindowsTray {
    hwnd: Arc<AtomicIsize>,
    latest_snapshot: Arc<Mutex<DeviceSnapshot>>,
    join: Mutex<Option<JoinHandle<()>>>,
    action_join: Mutex<Option<JoinHandle<()>>>,
}

impl WindowsTray {
    pub fn start(initial: DeviceSnapshot, callbacks: TrayCallbacks) -> Arc<Self> {
        let hwnd_slot = Arc::new(AtomicIsize::new(0));
        let hwnd_for_thread = hwnd_slot.clone();
        let latest_snapshot = Arc::new(Mutex::new(initial));
        let snapshot_for_thread = latest_snapshot.clone();
        let (ready_tx, ready_rx) = std::sync::mpsc::sync_channel::<bool>(1);

        let (action_tx, action_rx) = std::sync::mpsc::channel::<TrayAction>();
        let on_left_click = callbacks.on_left_click.clone();
        let on_open_main = callbacks.on_open_main.clone();
        let action_join = std::thread::Builder::new()
            .name("debuds-win-tray-actions".into())
            .spawn(move || {
                while let Ok(action) = action_rx.recv() {
                    match action {
                        TrayAction::LeftClick(rect) => (on_left_click)(rect),
                        TrayAction::OpenMain => (on_open_main)(),
                    }
                }
            })
            .ok();

        let join = std::thread::Builder::new()
            .name("debuds-win-tray".into())
            .spawn(move || {
                let class_name = w!("DebudsTrayMessageWindow");
                let Ok(module) = (unsafe { GetModuleHandleW(None) }) else {
                    let _ = ready_tx.send(false);
                    return;
                };
                let hinstance = HINSTANCE(module.0);

                let wnd_class = WNDCLASSW {
                    lpfnWndProc: Some(tray_wnd_proc),
                    hInstance: hinstance,
                    lpszClassName: class_name,
                    ..Default::default()
                };
                let atom = unsafe { RegisterClassW(&wnd_class) };
                if atom == 0 {
                    let _ = ready_tx.send(false);
                    return;
                }

                let taskbar_created_msg = unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) };
                let icon = create_tray_hicon(system_taskbar_light_mode());

                let state = Box::new(TrayWindowState {
                    on_quit: callbacks.on_quit,
                    action_tx,
                    latest_snapshot: snapshot_for_thread,
                    taskbar_created_msg,
                    hicon: icon,
                    is_visible: false,
                    tooltip: "Redmi Buds 6 Play".to_string(),
                });
                let state_ptr = Box::into_raw(state);

                let created = unsafe {
                    CreateWindowExW(
                        WS_EX_TOOLWINDOW,
                        class_name,
                        w!("DebudsTrayWindow"),
                        WS_OVERLAPPEDWINDOW,
                        0,
                        0,
                        0,
                        0,
                        None,
                        None,
                        Some(hinstance),
                        Some(state_ptr.cast::<c_void>()),
                    )
                };

                let Ok(hwnd) = created else {
                    unsafe {
                        let boxed = Box::from_raw(state_ptr);
                        if !boxed.hicon.is_invalid() {
                            let _ = DestroyIcon(boxed.hicon);
                        }
                        let _ = UnregisterClassW(class_name, Some(hinstance));
                    }
                    let _ = ready_tx.send(false);
                    return;
                };

                hwnd_for_thread.store(hwnd.0 as isize, Ordering::Release);
                let _ = ready_tx.send(true);
                let _ = unsafe {
                    PostMessageW(Some(hwnd), WM_TRAY_UPDATE_SNAPSHOT, WPARAM(0), LPARAM(0))
                };

                let mut msg = MSG::default();
                while unsafe { GetMessageW(&mut msg, None, 0, 0) }.as_bool() {
                    unsafe {
                        let _ = TranslateMessage(&msg);
                        DispatchMessageW(&msg);
                    }
                }

                hwnd_for_thread.store(0, Ordering::Release);
                let _ = unsafe { UnregisterClassW(class_name, Some(hinstance)) };
            })
            .ok();

        if join.is_some() {
            let _ = ready_rx.recv();
        }

        Arc::new(Self {
            hwnd: hwnd_slot,
            latest_snapshot,
            join: Mutex::new(join),
            action_join: Mutex::new(action_join),
        })
    }

    pub fn on_state(&self, state: &AppStateSnapshot) {
        if let Ok(mut guard) = self.latest_snapshot.lock() {
            *guard = state.device.clone();
        }
        self.post_message(WM_TRAY_UPDATE_SNAPSHOT);
    }

    pub fn refresh_icon(&self) {
        self.post_message(WM_TRAY_REFRESH_ICON);
    }

    pub fn shutdown_sync(&self) {
        let raw_hwnd = self.hwnd.swap(0, Ordering::AcqRel);
        if raw_hwnd != 0 {
            let hwnd = HWND(raw_hwnd as *mut c_void);
            let _ = unsafe { PostMessageW(Some(hwnd), WM_TRAY_SHUTDOWN, WPARAM(0), LPARAM(0)) };
        }
        if let Ok(mut guard) = self.join.lock()
            && let Some(handle) = guard.take()
            && handle.thread().id() != std::thread::current().id()
        {
            let _ = handle.join();
        }
        if let Ok(mut guard) = self.action_join.lock()
            && let Some(handle) = guard.take()
            && handle.thread().id() != std::thread::current().id()
        {
            let _ = handle.join();
        }
    }

    fn post_message(&self, msg: u32) {
        let raw_hwnd = self.hwnd.load(Ordering::Acquire);
        if raw_hwnd != 0 {
            let hwnd = HWND(raw_hwnd as *mut c_void);
            let _ = unsafe { PostMessageW(Some(hwnd), msg, WPARAM(0), LPARAM(0)) };
        }
    }
}

struct TrayWindowState {
    on_quit: Arc<dyn Fn() + Send + Sync>,
    action_tx: std::sync::mpsc::Sender<TrayAction>,
    latest_snapshot: Arc<Mutex<DeviceSnapshot>>,
    taskbar_created_msg: u32,
    hicon: HICON,
    is_visible: bool,
    tooltip: String,
}

impl TrayWindowState {
    fn build_nid(&self, hwnd: HWND) -> NOTIFYICONDATAW {
        let mut nid = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hwnd,
            uID: TRAY_UID,
            uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
            uCallbackMessage: WM_TRAY_CALLBACK,
            hIcon: self.hicon,
            ..Default::default()
        };
        write_wide_tip(&mut nid.szTip, &self.tooltip);
        nid
    }

    fn add_icon(&mut self, hwnd: HWND) {
        let nid = self.build_nid(hwnd);
        if unsafe { Shell_NotifyIconW(NIM_ADD, &nid) }.as_bool() {
            self.is_visible = true;
        }
    }

    fn modify_icon(&self, hwnd: HWND) {
        if !self.is_visible {
            return;
        }
        let nid = self.build_nid(hwnd);
        let _ = unsafe { Shell_NotifyIconW(NIM_MODIFY, &nid) };
    }

    fn delete_icon(&mut self, hwnd: HWND) {
        if !self.is_visible {
            return;
        }
        let nid = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hwnd,
            uID: TRAY_UID,
            ..Default::default()
        };
        let _ = unsafe { Shell_NotifyIconW(NIM_DELETE, &nid) };
        self.is_visible = false;
    }

    fn apply_snapshot(&mut self, hwnd: HWND) {
        let snap = match self.latest_snapshot.lock() {
            Ok(g) => g.clone(),
            Err(poisoned) => poisoned.into_inner().clone(),
        };

        let should_show = match snap.status {
            ConnectionStatus::Connected => true,
            ConnectionStatus::Disconnected => false,
            ConnectionStatus::Connecting => self.is_visible,
        };

        if should_show {
            self.tooltip = format_tray_tooltip(&snap);
            if self.is_visible {
                self.modify_icon(hwnd);
            } else {
                self.add_icon(hwnd);
            }
        } else {
            self.delete_icon(hwnd);
        }
    }

    fn refresh_icon(&mut self, hwnd: HWND) {
        let new_icon = create_tray_hicon(system_taskbar_light_mode());
        if new_icon.is_invalid() {
            return;
        }
        let old = self.hicon;
        self.hicon = new_icon;
        if self.is_visible {
            self.modify_icon(hwnd);
        }
        if !old.is_invalid() {
            unsafe {
                let _ = DestroyIcon(old);
            }
        }
    }

    fn show_context_menu(&self, hwnd: HWND) {
        let Ok(hmenu) = (unsafe { CreatePopupMenu() }) else {
            return;
        };
        let _ = unsafe { AppendMenuW(hmenu, MF_STRING, ID_MENU_OPEN, w!("Open Debuds")) };
        let _ = unsafe { AppendMenuW(hmenu, MF_STRING, ID_MENU_QUIT, w!("Quit")) };

        let mut pt = POINT::default();
        let _ = unsafe { GetCursorPos(&mut pt) };
        let _ = unsafe { SetForegroundWindow(hwnd) };
        let cmd = unsafe {
            TrackPopupMenu(
                hmenu,
                TPM_RIGHTBUTTON | TPM_RETURNCMD | TPM_NONOTIFY,
                pt.x,
                pt.y,
                None,
                hwnd,
                None,
            )
        };
        let _ = unsafe { DestroyMenu(hmenu) };
        let _ = unsafe { PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0)) };

        match cmd.0 as usize {
            ID_MENU_OPEN => {
                let _ = self.action_tx.send(TrayAction::OpenMain);
            }
            ID_MENU_QUIT => (self.on_quit)(),
            _ => {}
        }
    }

    fn query_icon_rect(&self, hwnd: HWND) -> (i32, i32, i32, i32) {
        let id = NOTIFYICONIDENTIFIER {
            cbSize: size_of::<NOTIFYICONIDENTIFIER>() as u32,
            hWnd: hwnd,
            uID: TRAY_UID,
            ..Default::default()
        };
        if let Ok(rect) = unsafe { Shell_NotifyIconGetRect(&id) }
            && rect.right > rect.left
            && rect.bottom > rect.top
        {
            return rect_to_tuple(rect);
        }

        let mut pt = POINT::default();
        let _ = unsafe { GetCursorPos(&mut pt) };
        (pt.x - 16, pt.y - 16, 32, 32)
    }
}

fn rect_to_tuple(r: RECT) -> (i32, i32, i32, i32) {
    (r.left, r.top, r.right - r.left, r.bottom - r.top)
}

fn write_wide_tip(dst: &mut [u16], text: &str) {
    dst.fill(0);
    let max_units = dst.len().saturating_sub(1);
    for (slot, unit) in dst.iter_mut().take(max_units).zip(text.encode_utf16()) {
        *slot = unit;
    }
}

fn create_tray_hicon(light_taskbar: bool) -> HICON {
    let rgba = render_tray_icon_rgba(light_taskbar);
    let bgra = rgba_to_bgra_premultiplied(&rgba);

    let bmi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: TRAY_ICON_SIZE as i32,
            biHeight: -(TRAY_ICON_SIZE as i32), // top-down DIB
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };

    let mut bits_ptr: *mut c_void = std::ptr::null_mut();
    let Ok(hbm_color) =
        (unsafe { CreateDIBSection(None, &bmi, DIB_RGB_COLORS, &mut bits_ptr, None, 0) })
    else {
        return HICON::default();
    };
    if bits_ptr.is_null() {
        unsafe {
            let _ = DeleteObject(hbm_color.into());
        }
        return HICON::default();
    }

    unsafe {
        std::ptr::copy_nonoverlapping(bgra.as_ptr(), bits_ptr.cast::<u8>(), bgra.len());
    }

    let hbm_mask =
        unsafe { CreateBitmap(TRAY_ICON_SIZE as i32, TRAY_ICON_SIZE as i32, 1, 1, None) };
    if hbm_mask.is_invalid() {
        unsafe {
            let _ = DeleteObject(hbm_color.into());
        }
        return HICON::default();
    }

    let icon_info = ICONINFO {
        fIcon: true.into(),
        xHotspot: 0,
        yHotspot: 0,
        hbmMask: hbm_mask,
        hbmColor: hbm_color,
    };

    let hicon = unsafe { CreateIconIndirect(&icon_info) }.unwrap_or_default();
    unsafe {
        let _ = DeleteObject(hbm_color.into());
        let _ = DeleteObject(hbm_mask.into());
    }
    hicon
}

unsafe extern "system" fn tray_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_NCCREATE {
        let cs = lparam.0 as *const CREATESTRUCTW;
        if !cs.is_null() {
            let state_ptr = unsafe { (*cs).lpCreateParams as isize };
            unsafe {
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, state_ptr);
            }
        }
        return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
    }

    let state_ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut TrayWindowState;
    if state_ptr.is_null() {
        return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
    }

    let state = unsafe { &mut *state_ptr };

    if state.taskbar_created_msg != 0 && msg == state.taskbar_created_msg {
        if state.is_visible {
            state.is_visible = false;
            state.add_icon(hwnd);
        }
        return LRESULT(0);
    }

    match msg {
        WM_TRAY_CALLBACK => {
            match lparam.0 as u32 {
                WM_LBUTTONUP => {
                    let rect = state.query_icon_rect(hwnd);
                    let _ = state.action_tx.send(TrayAction::LeftClick(rect));
                }
                WM_RBUTTONUP | WM_CONTEXTMENU => {
                    state.show_context_menu(hwnd);
                }
                _ => {}
            }
            return LRESULT(0);
        }
        WM_TRAY_UPDATE_SNAPSHOT => {
            state.apply_snapshot(hwnd);
            return LRESULT(0);
        }
        WM_TRAY_REFRESH_ICON => {
            state.refresh_icon(hwnd);
            return LRESULT(0);
        }
        WM_TRAY_SHUTDOWN | WM_CLOSE => {
            state.delete_icon(hwnd);
            let _ = unsafe { DestroyWindow(hwnd) };
            return LRESULT(0);
        }
        WM_DESTROY => {
            state.delete_icon(hwnd);
            unsafe { PostQuitMessage(0) };
            return LRESULT(0);
        }
        WM_NCDESTROY => {
            unsafe {
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                let boxed = Box::from_raw(state_ptr);
                if !boxed.hicon.is_invalid() {
                    let _ = DestroyIcon(boxed.hicon);
                }
            }
            return LRESULT(0);
        }
        _ => {}
    }

    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

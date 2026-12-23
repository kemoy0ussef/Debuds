use std::ffi::c_void;
use std::mem::size_of;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use debuds_core::model::DisconnectedReason;
use debuds_core::transport::{
    BluetoothAddress, BluetoothTransport, RfcommStream, StreamEvent, TransportProbe,
    TransportSignal,
};
use tokio::sync::{Mutex as AsyncMutex, mpsc};
use windows::Win32::Devices::Bluetooth::{
    AF_BTH, BLUETOOTH_DEVICE_INFO, BLUETOOTH_DEVICE_SEARCH_PARAMS, BLUETOOTH_FIND_RADIO_PARAMS,
    BTHPROTO_RFCOMM, BluetoothFindDeviceClose, BluetoothFindFirstDevice, BluetoothFindFirstRadio,
    BluetoothFindNextDevice, BluetoothFindNextRadio, BluetoothFindRadioClose,
    BluetoothIsConnectable, GUID_BLUETOOTH_HCI_EVENT, GUID_BLUETOOTH_L2CAP_EVENT,
    GUID_BLUETOOTH_RADIO_IN_RANGE, GUID_BLUETOOTH_RADIO_OUT_OF_RANGE,
    GUID_BTHPORT_DEVICE_INTERFACE, SOCKADDR_BTH,
};
use windows::Win32::Foundation::{
    CloseHandle, ERROR_SUCCESS, HANDLE, HINSTANCE, HWND, LPARAM, LRESULT, WAIT_OBJECT_0, WPARAM,
};
use windows::Win32::Networking::WinSock::{
    FD_CLOSE, FD_READ, FD_SET, FIONBIO, INVALID_SOCKET, SD_BOTH, SEND_RECV_FLAGS, SO_ERROR,
    SOCK_STREAM, SOCKADDR, SOCKET, SOCKET_ERROR, SOL_SOCKET, TIMEVAL, WSA_INFINITE, WSACloseEvent,
    WSACreateEvent, WSADATA, WSAEINPROGRESS, WSAEVENT, WSAEWOULDBLOCK, WSAEnumNetworkEvents,
    WSAEventSelect, WSAGetLastError, WSANETWORKEVENTS, WSASetEvent, WSAStartup,
    WSAWaitForMultipleEvents, closesocket, getsockopt, ioctlsocket, recv, select, send, shutdown,
    socket,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Power::{
    HPOWERNOTIFY, RegisterSuspendResumeNotification, UnregisterSuspendResumeNotification,
};
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
use windows::Win32::UI::WindowsAndMessaging::{
    CREATESTRUCTW, CreateWindowExW, DBT_CUSTOMEVENT, DBT_DEVICEARRIVAL, DBT_DEVICEREMOVECOMPLETE,
    DBT_DEVNODES_CHANGED, DBT_DEVTYP_DEVICEINTERFACE, DBT_DEVTYP_HANDLE,
    DEV_BROADCAST_DEVICEINTERFACE_W, DEV_BROADCAST_HANDLE, DEV_BROADCAST_HDR,
    DEVICE_NOTIFY_WINDOW_HANDLE, DefWindowProcW, DestroyWindow, DispatchMessageW, GWLP_USERDATA,
    GetMessageW, GetWindowLongPtrW, HDEVNOTIFY, MSG, PBT_APMRESUMEAUTOMATIC, PBT_APMRESUMESUSPEND,
    PBT_APMSUSPEND, PostMessageW, PostQuitMessage, RegisterClassW, RegisterDeviceNotificationW,
    SetWindowLongPtrW, TranslateMessage, UnregisterClassW, UnregisterDeviceNotification, WM_CLOSE,
    WM_DESTROY, WM_DEVICECHANGE, WM_NCCREATE, WM_NCDESTROY, WM_POWERBROADCAST, WM_SETTINGCHANGE,
    WNDCLASSW, WS_EX_TOOLWINDOW, WS_OVERLAPPEDWINDOW,
};
use windows::core::{PCWSTR, PSTR, w};

const TARGET_DEVICE_NAME: &str = "redmi buds 6 play";
const RFCOMM_CHANNEL: u32 = 6;
const CONNECT_TIMEOUT: Duration = Duration::from_millis(4500);
const CONNECT_POLL_SLICE_US: i32 = 200_000;
const SEND_WAIT_TIMEOUT_US: i32 = 500_000;

static WINSOCK_INIT: OnceLock<Result<(), i32>> = OnceLock::new();

fn ensure_winsock() -> Result<(), ()> {
    let result = WINSOCK_INIT.get_or_init(|| {
        let mut data = WSADATA::default();
        let code = unsafe { WSAStartup(0x0202, &mut data) };
        if code == 0 { Ok(()) } else { Err(code) }
    });
    result.map_err(|_| ())
}

fn read_personalize_dword(value_name: PCWSTR) -> Option<u32> {
    let subkey = w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize");
    let mut data: u32 = 0;
    let mut size: u32 = size_of::<u32>() as u32;

    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            subkey,
            value_name,
            RRF_RT_REG_DWORD,
            None,
            Some((&raw mut data).cast::<c_void>()),
            Some(&mut size),
        )
    };

    if status == ERROR_SUCCESS {
        Some(data)
    } else {
        None
    }
}

/// Returns `true` when Windows apps are configured to use dark mode (`AppsUseLightTheme == 0`).
pub fn system_apps_dark_mode() -> bool {
    read_personalize_dword(w!("AppsUseLightTheme")).is_some_and(|v| v == 0)
}

/// Returns `true` when the Windows taskbar/shell uses light mode (`SystemUsesLightTheme == 1`).
pub fn system_taskbar_light_mode() -> bool {
    read_personalize_dword(w!("SystemUsesLightTheme")).is_some_and(|v| v == 1)
}

#[derive(Debug, Clone, Copy)]
struct PairedCandidate {
    address: u64,
    exact_name: bool,
    connected: bool,
    authenticated: bool,
}

fn decode_utf16_name(buf: &[u16]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end]).trim().to_string()
}

fn has_powered_bluetooth_radio() -> bool {
    let params = BLUETOOTH_FIND_RADIO_PARAMS {
        dwSize: size_of::<BLUETOOTH_FIND_RADIO_PARAMS>() as u32,
    };
    let mut radio_handle = HANDLE::default();
    let Ok(find_handle) = (unsafe { BluetoothFindFirstRadio(&params, &mut radio_handle) }) else {
        return false;
    };

    let mut any_powered = false;
    loop {
        if !radio_handle.is_invalid() {
            if unsafe { BluetoothIsConnectable(Some(radio_handle)) }.as_bool() {
                any_powered = true;
            }
            unsafe {
                let _ = CloseHandle(radio_handle);
            }
        }
        let mut next_radio = HANDLE::default();
        if unsafe { BluetoothFindNextRadio(find_handle, &mut next_radio) }.is_err() {
            break;
        }
        radio_handle = next_radio;
    }

    let _ = unsafe { BluetoothFindRadioClose(find_handle) };
    any_powered
}

fn discover_paired_candidates() -> Vec<PairedCandidate> {
    let params = BLUETOOTH_DEVICE_SEARCH_PARAMS {
        dwSize: size_of::<BLUETOOTH_DEVICE_SEARCH_PARAMS>() as u32,
        fReturnAuthenticated: true.into(),
        fReturnRemembered: true.into(),
        fReturnUnknown: false.into(),
        fReturnConnected: true.into(),
        fIssueInquiry: false.into(),
        cTimeoutMultiplier: 0,
        hRadio: HANDLE::default(),
    };

    let mut device_info = BLUETOOTH_DEVICE_INFO {
        dwSize: size_of::<BLUETOOTH_DEVICE_INFO>() as u32,
        ..Default::default()
    };

    let Ok(find_handle) = (unsafe { BluetoothFindFirstDevice(&params, &mut device_info) }) else {
        return Vec::new();
    };

    let mut candidates = Vec::new();
    loop {
        let name_lower = decode_utf16_name(&device_info.szName).to_lowercase();
        let exact_name = name_lower == TARGET_DEVICE_NAME;
        let contains_name = exact_name || name_lower.contains(TARGET_DEVICE_NAME);

        if contains_name {
            let address = unsafe { device_info.Address.Anonymous.ullLong };
            if address != 0 {
                candidates.push(PairedCandidate {
                    address,
                    exact_name,
                    connected: device_info.fConnected.as_bool(),
                    authenticated: device_info.fAuthenticated.as_bool(),
                });
            }
        }

        device_info = BLUETOOTH_DEVICE_INFO {
            dwSize: size_of::<BLUETOOTH_DEVICE_INFO>() as u32,
            ..Default::default()
        };
        if unsafe { BluetoothFindNextDevice(find_handle, &mut device_info) }.is_err() {
            break;
        }
    }

    let _ = unsafe { BluetoothFindDeviceClose(find_handle) };

    candidates.sort_by_key(|c| (!c.exact_name, !c.connected, !c.authenticated));
    candidates
}

struct RadioRegistration {
    radio_handle: HANDLE,
    notify_handle: HDEVNOTIFY,
}

struct EventWindowState {
    signal_tx: mpsc::UnboundedSender<TransportSignal>,
    theme_callback: Option<Arc<dyn Fn() + Send + Sync>>,
    power_notify: Option<HPOWERNOTIFY>,
    interface_notify: Option<HDEVNOTIFY>,
    radio_registrations: Vec<RadioRegistration>,
}

impl EventWindowState {
    fn unregister_radios(&mut self) {
        for reg in self.radio_registrations.drain(..) {
            unsafe {
                let _ = UnregisterDeviceNotification(reg.notify_handle);
                let _ = CloseHandle(reg.radio_handle);
            }
        }
    }

    fn register_radios(&mut self, hwnd: HWND) {
        self.unregister_radios();

        let params = BLUETOOTH_FIND_RADIO_PARAMS {
            dwSize: size_of::<BLUETOOTH_FIND_RADIO_PARAMS>() as u32,
        };
        let mut radio_handle = HANDLE::default();
        let Ok(find_handle) = (unsafe { BluetoothFindFirstRadio(&params, &mut radio_handle) })
        else {
            return;
        };

        loop {
            if !radio_handle.is_invalid() {
                let filter = DEV_BROADCAST_HANDLE {
                    dbch_size: size_of::<DEV_BROADCAST_HANDLE>() as u32,
                    dbch_devicetype: DBT_DEVTYP_HANDLE.0,
                    dbch_handle: radio_handle,
                    ..Default::default()
                };
                let registered = unsafe {
                    RegisterDeviceNotificationW(
                        HANDLE(hwnd.0),
                        (&raw const filter).cast::<c_void>(),
                        DEVICE_NOTIFY_WINDOW_HANDLE,
                    )
                };
                match registered {
                    Ok(notify_handle) => {
                        self.radio_registrations.push(RadioRegistration {
                            radio_handle,
                            notify_handle,
                        });
                    }
                    Err(_) => unsafe {
                        let _ = CloseHandle(radio_handle);
                    },
                }
            }

            let mut next_radio = HANDLE::default();
            if unsafe { BluetoothFindNextRadio(find_handle, &mut next_radio) }.is_err() {
                break;
            }
            radio_handle = next_radio;
        }

        let _ = unsafe { BluetoothFindRadioClose(find_handle) };
    }

    fn register_all(&mut self, hwnd: HWND) {
        if let Ok(power) = unsafe {
            RegisterSuspendResumeNotification(HANDLE(hwnd.0), DEVICE_NOTIFY_WINDOW_HANDLE)
        } {
            self.power_notify = Some(power);
        }

        let iface_filter = DEV_BROADCAST_DEVICEINTERFACE_W {
            dbcc_size: size_of::<DEV_BROADCAST_DEVICEINTERFACE_W>() as u32,
            dbcc_devicetype: DBT_DEVTYP_DEVICEINTERFACE.0,
            dbcc_reserved: 0,
            dbcc_classguid: GUID_BTHPORT_DEVICE_INTERFACE,
            dbcc_name: [0],
        };
        if let Ok(notify) = unsafe {
            RegisterDeviceNotificationW(
                HANDLE(hwnd.0),
                (&raw const iface_filter).cast::<c_void>(),
                DEVICE_NOTIFY_WINDOW_HANDLE,
            )
        } {
            self.interface_notify = Some(notify);
        }

        self.register_radios(hwnd);
    }

    fn unregister_all(&mut self) {
        self.unregister_radios();
        if let Some(notify) = self.interface_notify.take() {
            unsafe {
                let _ = UnregisterDeviceNotification(notify);
            }
        }
        if let Some(power) = self.power_notify.take() {
            unsafe {
                let _ = UnregisterSuspendResumeNotification(power);
            }
        }
    }
}

unsafe fn pcwstr_equals_ascii_ignore_case(ptr: PCWSTR, expected: &str) -> bool {
    if ptr.is_null() {
        return false;
    }
    let mut len = 0usize;
    while len < 64 {
        let ch = unsafe { *ptr.0.add(len) };
        if ch == 0 {
            break;
        }
        len += 1;
    }
    if len != expected.len() {
        return false;
    }
    let slice = unsafe { std::slice::from_raw_parts(ptr.0, len) };
    slice
        .iter()
        .zip(expected.bytes())
        .all(|(&wide, ascii)| u8::try_from(wide).is_ok_and(|b| b.eq_ignore_ascii_case(&ascii)))
}

unsafe extern "system" fn event_wnd_proc(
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

    let state_ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut EventWindowState;
    if state_ptr.is_null() {
        return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
    }

    let state = unsafe { &mut *state_ptr };

    match msg {
        WM_POWERBROADCAST => {
            match wparam.0 as u32 {
                PBT_APMSUSPEND => {
                    let _ = state.signal_tx.send(TransportSignal::SystemSuspend);
                }
                PBT_APMRESUMEAUTOMATIC | PBT_APMRESUMESUSPEND => {
                    state.register_radios(hwnd);
                    let _ = state.signal_tx.send(TransportSignal::SystemResume);
                }
                _ => {}
            }
            return LRESULT(1);
        }
        WM_DEVICECHANGE => {
            let event_code = wparam.0 as u32;
            match event_code {
                DBT_CUSTOMEVENT if lparam.0 != 0 => {
                    let hdr = lparam.0 as *const DEV_BROADCAST_HDR;
                    if unsafe { (*hdr).dbch_devicetype } == DBT_DEVTYP_HANDLE {
                        let handle_evt = lparam.0 as *const DEV_BROADCAST_HANDLE;
                        let guid = unsafe { (*handle_evt).dbch_eventguid };
                        if guid == GUID_BLUETOOTH_HCI_EVENT
                            || guid == GUID_BLUETOOTH_L2CAP_EVENT
                            || guid == GUID_BLUETOOTH_RADIO_IN_RANGE
                            || guid == GUID_BLUETOOTH_RADIO_OUT_OF_RANGE
                        {
                            let _ = state.signal_tx.send(TransportSignal::WakeReconnect);
                        }
                    }
                }
                DBT_DEVICEARRIVAL | DBT_DEVICEREMOVECOMPLETE => {
                    if lparam.0 != 0 {
                        let hdr = lparam.0 as *const DEV_BROADCAST_HDR;
                        if unsafe { (*hdr).dbch_devicetype } == DBT_DEVTYP_DEVICEINTERFACE {
                            state.register_radios(hwnd);
                            let _ = state.signal_tx.send(TransportSignal::WakeReconnect);
                        }
                    }
                }
                DBT_DEVNODES_CHANGED => {
                    let _ = state.signal_tx.send(TransportSignal::WakeReconnect);
                }
                _ => {}
            }
            return LRESULT(1);
        }
        WM_SETTINGCHANGE => {
            let setting = PCWSTR(lparam.0 as *const u16);
            if unsafe { pcwstr_equals_ascii_ignore_case(setting, "ImmersiveColorSet") } {
                let _ = state.signal_tx.send(TransportSignal::SystemThemeChanged {
                    is_dark: system_apps_dark_mode(),
                });
                if let Some(cb) = state.theme_callback.as_ref() {
                    cb();
                }
            }
            return LRESULT(0);
        }
        WM_CLOSE => {
            let _ = unsafe { DestroyWindow(hwnd) };
            return LRESULT(0);
        }
        WM_DESTROY => {
            state.unregister_all();
            unsafe { PostQuitMessage(0) };
            return LRESULT(0);
        }
        WM_NCDESTROY => {
            unsafe {
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                drop(Box::from_raw(state_ptr));
            }
            return LRESULT(0);
        }
        _ => {}
    }

    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

struct WindowsEventWatcher {
    hwnd: Arc<AtomicIsize>,
    join: Mutex<Option<JoinHandle<()>>>,
}

impl WindowsEventWatcher {
    fn start(
        signal_tx: mpsc::UnboundedSender<TransportSignal>,
        theme_callback: Option<Arc<dyn Fn() + Send + Sync>>,
    ) -> Self {
        let hwnd_slot = Arc::new(AtomicIsize::new(0));
        let hwnd_for_thread = hwnd_slot.clone();
        let (ready_tx, ready_rx) = std::sync::mpsc::sync_channel::<bool>(1);

        let handle = std::thread::Builder::new()
            .name("debuds-win-bt-events".into())
            .spawn(move || {
                let class_name = w!("DebudsBtEventTopLevelWindow");
                let Ok(module) = (unsafe { GetModuleHandleW(None) }) else {
                    let _ = ready_tx.send(false);
                    return;
                };
                let hinstance = HINSTANCE(module.0);

                let wnd_class = WNDCLASSW {
                    lpfnWndProc: Some(event_wnd_proc),
                    hInstance: hinstance,
                    lpszClassName: class_name,
                    ..Default::default()
                };
                let atom = unsafe { RegisterClassW(&wnd_class) };
                if atom == 0 {
                    let _ = ready_tx.send(false);
                    return;
                }

                let state = Box::new(EventWindowState {
                    signal_tx,
                    theme_callback,
                    power_notify: None,
                    interface_notify: None,
                    radio_registrations: Vec::new(),
                });
                let state_ptr = Box::into_raw(state);

                let created = unsafe {
                    CreateWindowExW(
                        WS_EX_TOOLWINDOW,
                        class_name,
                        w!("DebudsEventListener"),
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
                        drop(Box::from_raw(state_ptr));
                        let _ = UnregisterClassW(class_name, Some(hinstance));
                    }
                    let _ = ready_tx.send(false);
                    return;
                };

                hwnd_for_thread.store(hwnd.0 as isize, Ordering::Release);
                let _ = ready_tx.send(true);

                let installed_ptr =
                    unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut EventWindowState;
                if !installed_ptr.is_null() {
                    unsafe {
                        (*installed_ptr).register_all(hwnd);
                    }
                }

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

        if handle.is_some() {
            let _ = ready_rx.recv();
        }

        Self {
            hwnd: hwnd_slot,
            join: Mutex::new(handle),
        }
    }

    fn shutdown_sync(&self) {
        let raw_hwnd = self.hwnd.swap(0, Ordering::AcqRel);
        if raw_hwnd != 0 {
            let hwnd = HWND(raw_hwnd as *mut c_void);
            let _ = unsafe { PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0)) };
        }
        if let Ok(mut guard) = self.join.lock()
            && let Some(handle) = guard.take()
            && handle.thread().id() != std::thread::current().id()
        {
            let _ = handle.join();
        }
    }
}

struct SocketGuard(Option<SOCKET>);

impl SocketGuard {
    fn new(sock: SOCKET) -> Self {
        Self(Some(sock))
    }

    fn disarm(&mut self) -> SOCKET {
        self.0.take().unwrap_or(INVALID_SOCKET)
    }
}

impl Drop for SocketGuard {
    fn drop(&mut self) {
        if let Some(sock) = self.0.take()
            && sock != INVALID_SOCKET
        {
            unsafe {
                let _ = shutdown(sock, SD_BOTH);
                let _ = closesocket(sock);
            }
        }
    }
}

fn connect_rfcomm_blocking(
    address: u64,
    cancel: &AtomicBool,
) -> Result<SOCKET, DisconnectedReason> {
    if ensure_winsock().is_err() {
        return Err(DisconnectedReason::Waiting);
    }

    let raw_socket = unsafe { socket(i32::from(AF_BTH), SOCK_STREAM, BTHPROTO_RFCOMM as i32) }
        .map_err(|_| DisconnectedReason::Waiting)?;
    let mut guard = SocketGuard::new(raw_socket);

    let mut nonblocking: u32 = 1;
    if unsafe { ioctlsocket(raw_socket, FIONBIO, &mut nonblocking) } == SOCKET_ERROR {
        return Err(DisconnectedReason::Waiting);
    }

    let sockaddr = SOCKADDR_BTH {
        addressFamily: AF_BTH,
        btAddr: address,
        serviceClassId: windows::core::GUID::zeroed(),
        port: RFCOMM_CHANNEL,
    };

    let connect_res = unsafe {
        windows::Win32::Networking::WinSock::connect(
            raw_socket,
            (&raw const sockaddr).cast::<SOCKADDR>(),
            size_of::<SOCKADDR_BTH>() as i32,
        )
    };

    if connect_res == SOCKET_ERROR {
        let err = unsafe { WSAGetLastError() };
        if err != WSAEWOULDBLOCK && err != WSAEINPROGRESS {
            return Err(DisconnectedReason::Waiting);
        }

        let start = Instant::now();
        loop {
            if cancel.load(Ordering::Acquire) || start.elapsed() >= CONNECT_TIMEOUT {
                return Err(DisconnectedReason::Waiting);
            }

            let mut write_fds = FD_SET {
                fd_count: 1,
                fd_array: [INVALID_SOCKET; 64],
            };
            write_fds.fd_array[0] = raw_socket;

            let mut except_fds = FD_SET {
                fd_count: 1,
                fd_array: [INVALID_SOCKET; 64],
            };
            except_fds.fd_array[0] = raw_socket;

            let timeout = TIMEVAL {
                tv_sec: 0,
                tv_usec: CONNECT_POLL_SLICE_US,
            };

            let ready = unsafe {
                select(
                    0,
                    None,
                    Some(&mut write_fds),
                    Some(&mut except_fds),
                    Some(&timeout),
                )
            };

            if ready == SOCKET_ERROR {
                return Err(DisconnectedReason::Waiting);
            }
            if ready == 0 {
                continue;
            }
            if except_fds.fd_count > 0 {
                return Err(DisconnectedReason::Waiting);
            }
            if write_fds.fd_count > 0 {
                let mut so_error: i32 = 0;
                let mut opt_len = size_of::<i32>() as i32;
                let opt_res = unsafe {
                    getsockopt(
                        raw_socket,
                        SOL_SOCKET,
                        SO_ERROR,
                        PSTR((&raw mut so_error).cast::<u8>()),
                        &mut opt_len,
                    )
                };
                if opt_res == SOCKET_ERROR || so_error != 0 {
                    return Err(DisconnectedReason::Waiting);
                }
                break;
            }
        }
    }

    let mut blocking: u32 = 0;
    if unsafe { ioctlsocket(raw_socket, FIONBIO, &mut blocking) } == SOCKET_ERROR {
        return Err(DisconnectedReason::Waiting);
    }

    Ok(guard.disarm())
}

fn send_all_blocking(sock: SOCKET, data: &[u8]) -> Result<(), ()> {
    let mut offset = 0;
    while offset < data.len() {
        let sent = unsafe { send(sock, &data[offset..], SEND_RECV_FLAGS(0)) };
        if sent > 0 {
            offset += sent as usize;
            continue;
        }
        if sent == SOCKET_ERROR && unsafe { WSAGetLastError() } == WSAEWOULDBLOCK {
            let mut write_fds = FD_SET {
                fd_count: 1,
                fd_array: [INVALID_SOCKET; 64],
            };
            write_fds.fd_array[0] = sock;
            let timeout = TIMEVAL {
                tv_sec: 0,
                tv_usec: SEND_WAIT_TIMEOUT_US,
            };
            let ready = unsafe { select(0, None, Some(&mut write_fds), None, Some(&timeout)) };
            if ready > 0 {
                continue;
            }
        }
        return Err(());
    }
    Ok(())
}

struct WindowsSocketInner {
    sock: AtomicUsize,
    stop_flag: AtomicBool,
    stop_event: AtomicIsize,
    write_lock: Mutex<()>,
    reader_join: Mutex<Option<JoinHandle<()>>>,
}

impl WindowsSocketInner {
    fn signal_stop_event(&self) {
        let raw_ev = self.stop_event.load(Ordering::Acquire);
        if raw_ev != 0 {
            unsafe {
                let _ = WSASetEvent(WSAEVENT(raw_ev));
            }
        }
    }

    fn close_blocking(&self) {
        self.stop_flag.store(true, Ordering::Release);
        self.signal_stop_event();

        let raw = self.sock.load(Ordering::Acquire);
        if raw != INVALID_SOCKET.0 {
            unsafe {
                let _ = shutdown(SOCKET(raw), SD_BOTH);
            }
        }

        if let Ok(mut guard) = self.reader_join.lock()
            && let Some(handle) = guard.take()
            && handle.thread().id() != std::thread::current().id()
        {
            let _ = handle.join();
        }

        let _write_guard = self.write_lock.lock();
        let raw_to_close = self.sock.swap(INVALID_SOCKET.0, Ordering::AcqRel);
        if raw_to_close != INVALID_SOCKET.0 {
            unsafe {
                let _ = closesocket(SOCKET(raw_to_close));
            }
        }
    }
}

impl Drop for WindowsSocketInner {
    fn drop(&mut self) {
        let raw_ev = self.stop_event.swap(0, Ordering::AcqRel);
        if raw_ev != 0 {
            unsafe {
                let _ = WSACloseEvent(WSAEVENT(raw_ev));
            }
        }
    }
}

#[derive(Clone)]
pub struct WindowsSocket {
    inner: Arc<WindowsSocketInner>,
    registry: Arc<Mutex<Option<Arc<WindowsSocketInner>>>>,
}

impl RfcommStream for WindowsSocket {
    async fn write_all(&self, data: &[u8]) -> Result<(), ()> {
        let inner = self.inner.clone();
        let payload = data.to_vec();
        tokio::task::spawn_blocking(move || {
            let _guard = inner.write_lock.lock().map_err(|_| ())?;
            let raw = inner.sock.load(Ordering::Acquire);
            if raw == INVALID_SOCKET.0 {
                return Err(());
            }
            send_all_blocking(SOCKET(raw), &payload)
        })
        .await
        .map_err(|_| ())?
    }

    async fn close(&self) {
        let inner = self.inner.clone();
        let registry = self.registry.clone();
        let _ = tokio::task::spawn_blocking(move || {
            inner.close_blocking();
            if let Ok(mut slot) = registry.lock()
                && slot.as_ref().is_some_and(|cur| Arc::ptr_eq(cur, &inner))
            {
                *slot = None;
            }
        })
        .await;
    }
}

pub struct WindowsTransport {
    connect_lock: AsyncMutex<()>,
    active_inner: Arc<Mutex<Option<Arc<WindowsSocketInner>>>>,
    theme_callback: Option<Arc<dyn Fn() + Send + Sync>>,
    watcher: Mutex<Option<WindowsEventWatcher>>,
}

impl WindowsTransport {
    pub fn new(theme_callback: Option<Arc<dyn Fn() + Send + Sync>>) -> Self {
        Self {
            connect_lock: AsyncMutex::new(()),
            active_inner: Arc::new(Mutex::new(None)),
            theme_callback,
            watcher: Mutex::new(None),
        }
    }
}

impl BluetoothTransport for WindowsTransport {
    type Stream = WindowsSocket;

    fn subscribe_signals(&self) -> mpsc::UnboundedReceiver<TransportSignal> {
        let (tx, rx) = mpsc::unbounded_channel();
        let watcher = WindowsEventWatcher::start(tx, self.theme_callback.clone());
        if let Ok(mut guard) = self.watcher.lock()
            && let Some(prev) = guard.replace(watcher)
        {
            prev.shutdown_sync();
        }
        rx
    }

    async fn probe(&self) -> TransportProbe {
        let (powered, candidates) = tokio::task::spawn_blocking(|| {
            if !has_powered_bluetooth_radio() {
                (false, Vec::new())
            } else {
                (true, discover_paired_candidates())
            }
        })
        .await
        .unwrap_or((false, Vec::new()));

        if !powered {
            return TransportProbe::Unavailable(DisconnectedReason::BluetoothOff);
        }
        if candidates.is_empty() {
            return TransportProbe::Unavailable(DisconnectedReason::NotPaired);
        }
        let targets: Vec<BluetoothAddress> = candidates
            .into_iter()
            .filter(|c| c.connected)
            .map(|c| BluetoothAddress::from_u64_le(c.address))
            .collect();
        if targets.is_empty() {
            return TransportProbe::Unavailable(DisconnectedReason::Waiting);
        }
        TransportProbe::Ready { targets }
    }

    async fn open(
        &self,
        addr: BluetoothAddress,
        cancel: &Arc<AtomicBool>,
    ) -> Result<(Self::Stream, mpsc::UnboundedReceiver<StreamEvent>), DisconnectedReason> {
        let _single_flight = self.connect_lock.lock().await;

        let previous = self
            .active_inner
            .lock()
            .ok()
            .and_then(|mut slot| slot.take());
        if let Some(prev) = previous {
            let _ = tokio::task::spawn_blocking(move || prev.close_blocking()).await;
        }

        if cancel.load(Ordering::Acquire) {
            return Err(DisconnectedReason::Waiting);
        }
        let cancel_poll = cancel.clone();
        let address = addr.to_u64_le();

        let sock =
            tokio::task::spawn_blocking(move || connect_rfcomm_blocking(address, &cancel_poll))
                .await
                .map_err(|_| DisconnectedReason::Waiting)??;

        let Ok(sock_event) = (unsafe { WSACreateEvent() }) else {
            unsafe {
                let _ = shutdown(sock, SD_BOTH);
                let _ = closesocket(sock);
            }
            return Err(DisconnectedReason::Waiting);
        };
        let Ok(stop_event) = (unsafe { WSACreateEvent() }) else {
            unsafe {
                let _ = WSACloseEvent(sock_event);
                let _ = shutdown(sock, SD_BOTH);
                let _ = closesocket(sock);
            }
            return Err(DisconnectedReason::Waiting);
        };
        if unsafe { WSAEventSelect(sock, Some(sock_event), (FD_READ | FD_CLOSE) as i32) }
            == SOCKET_ERROR
        {
            unsafe {
                let _ = WSACloseEvent(sock_event);
                let _ = WSACloseEvent(stop_event);
                let _ = shutdown(sock, SD_BOTH);
                let _ = closesocket(sock);
            }
            return Err(DisconnectedReason::Waiting);
        }

        let (tx, rx) = mpsc::unbounded_channel();
        let inner = Arc::new(WindowsSocketInner {
            sock: AtomicUsize::new(sock.0),
            stop_flag: AtomicBool::new(false),
            stop_event: AtomicIsize::new(stop_event.0),
            write_lock: Mutex::new(()),
            reader_join: Mutex::new(None),
        });

        let sock_event_raw = sock_event.0;
        let stop_event_raw = stop_event.0;
        let reader_inner = inner.clone();
        let join_handle = std::thread::Builder::new()
            .name("debuds-win-bt-reader".into())
            .spawn(move || {
                let sock_ev = WSAEVENT(sock_event_raw);
                let events = [
                    HANDLE(sock_event_raw as *mut c_void),
                    HANDLE(stop_event_raw as *mut c_void),
                ];
                let mut buf = [0u8; 1024];

                'outer: loop {
                    if reader_inner.stop_flag.load(Ordering::Acquire) {
                        break;
                    }
                    let raw = reader_inner.sock.load(Ordering::Acquire);
                    if raw == INVALID_SOCKET.0 {
                        break;
                    }
                    let sock = SOCKET(raw);

                    let wait =
                        unsafe { WSAWaitForMultipleEvents(&events, false, WSA_INFINITE, false) };
                    if wait != WAIT_OBJECT_0 || reader_inner.stop_flag.load(Ordering::Acquire) {
                        break;
                    }

                    let mut net_events = WSANETWORKEVENTS::default();
                    if unsafe { WSAEnumNetworkEvents(sock, sock_ev, &mut net_events) }
                        == SOCKET_ERROR
                    {
                        break;
                    }

                    if (net_events.lNetworkEvents & (FD_READ as i32)) != 0 {
                        loop {
                            let n = unsafe { recv(sock, &mut buf, SEND_RECV_FLAGS(0)) };
                            if n > 0 {
                                let _ = tx.send(StreamEvent::Bytes(buf[..n as usize].to_vec()));
                            } else if n == 0 {
                                break 'outer;
                            } else if unsafe { WSAGetLastError() } == WSAEWOULDBLOCK {
                                break;
                            } else {
                                break 'outer;
                            }
                        }
                    }

                    if (net_events.lNetworkEvents & (FD_CLOSE as i32)) != 0 {
                        break;
                    }
                }

                unsafe {
                    let _ = WSACloseEvent(sock_ev);
                }
                let _ = tx.send(StreamEvent::Disconnected);
            })
            .map_err(|_| {
                unsafe {
                    let _ = WSACloseEvent(sock_event);
                }
                inner.close_blocking();
                DisconnectedReason::Waiting
            })?;

        if let Ok(mut slot) = inner.reader_join.lock() {
            *slot = Some(join_handle);
        }
        if let Ok(mut active) = self.active_inner.lock() {
            *active = Some(inner.clone());
        }

        Ok((
            WindowsSocket {
                inner,
                registry: self.active_inner.clone(),
            },
            rx,
        ))
    }

    fn shutdown_sync(&self) {
        if let Ok(mut guard) = self.watcher.lock()
            && let Some(watcher) = guard.take()
        {
            watcher.shutdown_sync();
        }
        let active = self
            .active_inner
            .lock()
            .ok()
            .and_then(|mut slot| slot.take());
        if let Some(inner) = active {
            inner.close_blocking();
        }
    }
}

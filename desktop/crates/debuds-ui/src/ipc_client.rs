use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use debuds_core::ipc::{
    ClientMessage, ClientRequest, MAX_IPC_LINE_BYTES, ServerMessage, UiRole, decode_message,
    encode_message,
};
use debuds_core::model::{AppStateSnapshot, DeviceSnapshot, ThemeMode};

use crate::layout::WindowMode;

pub type WakeCallback = Arc<dyn Fn() + Send + Sync>;

pub enum ConnectOutcome {
    FocusedExisting,
    Ready {
        client: IpcClient,
        rx: mpsc::Receiver<ServerMessage>,
        initial_state: AppStateSnapshot,
        pending_messages: Vec<ServerMessage>,
    },
    Failed,
}

pub struct IpcClient {
    writer: Arc<Mutex<PlatformWriter>>,
    next_id: AtomicU64,
    closed: Arc<AtomicBool>,
    wakeup: Arc<Mutex<Option<WakeCallback>>>,
    reader_join: Mutex<Option<JoinHandle<()>>>,
}

impl IpcClient {
    pub fn connect_and_bootstrap(mode: WindowMode) -> ConnectOutcome {
        let Some((reader, writer)) = connect_or_autostart_daemon() else {
            return ConnectOutcome::Failed;
        };

        let (tx, rx) = mpsc::channel::<ServerMessage>();
        let closed = Arc::new(AtomicBool::new(false));
        let wakeup: Arc<Mutex<Option<WakeCallback>>> = Arc::new(Mutex::new(None));

        let reader_closed = closed.clone();
        let reader_wakeup = wakeup.clone();
        let reader_join = std::thread::Builder::new()
            .name("debuds-ui-ipc-reader".into())
            .spawn(move || {
                run_reader_loop(reader, tx, reader_closed, reader_wakeup);
            })
            .ok();

        let client = Self {
            writer: Arc::new(Mutex::new(writer)),
            next_id: AtomicU64::new(1),
            closed,
            wakeup,
            reader_join: Mutex::new(reader_join),
        };

        let mut pending_messages = Vec::new();

        if matches!(mode, WindowMode::Main) {
            let focus_id = client.send_request(ClientRequest::FocusOrOpenMain);
            let deadline = Instant::now() + Duration::from_millis(400);
            while let Some(rem) = deadline.checked_duration_since(Instant::now()) {
                match rx.recv_timeout(rem) {
                    Ok(ServerMessage::CommandResult { id, ok, .. }) if id == focus_id => {
                        if ok {
                            client.close();
                            return ConnectOutcome::FocusedExisting;
                        }
                        break;
                    }
                    Ok(other) => pending_messages.push(other),
                    Err(_) => break,
                }
            }
        }

        let role = match mode {
            WindowMode::Main => UiRole::Main,
            WindowMode::Popup { .. } | WindowMode::Menu { .. } => UiRole::Popup,
        };
        let sub_id = client.send_request(ClientRequest::Subscribe { role });

        let mut initial_state: Option<AppStateSnapshot> = None;
        let deadline = Instant::now() + Duration::from_millis(300);
        while initial_state.is_none() {
            let Some(rem) = deadline.checked_duration_since(Instant::now()) else {
                break;
            };
            match rx.recv_timeout(rem) {
                Ok(ServerMessage::State(snap)) => {
                    initial_state = Some(snap);
                }
                Ok(ServerMessage::CommandResult { id, .. }) if id == sub_id => {}
                Ok(other) => pending_messages.push(other),
                Err(_) => break,
            }
        }

        let state = initial_state.unwrap_or_else(|| AppStateSnapshot {
            device: DeviceSnapshot::initial(None),
            auto_low_latency: false,
            launch_at_login: false,
            theme: ThemeMode::System,
            system_dark: false,
        });

        ConnectOutcome::Ready {
            client,
            rx,
            initial_state: state,
            pending_messages,
        }
    }

    pub fn set_wakeup(&self, cb: WakeCallback) {
        if let Ok(mut guard) = self.wakeup.lock() {
            *guard = Some(cb);
        }
    }

    pub fn clear_wakeup(&self) {
        if let Ok(mut guard) = self.wakeup.lock() {
            *guard = None;
        }
    }

    pub fn set_low_latency(&self, enabled: bool) -> u64 {
        self.send_request(ClientRequest::SetLowLatency { enabled })
    }

    pub fn set_auto_low_latency(&self, enabled: bool) -> u64 {
        self.send_request(ClientRequest::SetAutoLowLatency { enabled })
    }

    pub fn set_launch_at_login(&self, enabled: bool) -> u64 {
        self.send_request(ClientRequest::SetLaunchAtLogin { enabled })
    }

    pub fn set_theme(&self, mode: ThemeMode) -> u64 {
        self.send_request(ClientRequest::SetTheme { mode })
    }

    pub fn retry_connection(&self) -> u64 {
        self.send_request(ClientRequest::RetryConnection)
    }

    pub fn open_main_window(&self) -> u64 {
        self.send_request(ClientRequest::OpenMainWindow)
    }

    pub fn quit_daemon(&self) -> u64 {
        self.send_request(ClientRequest::QuitDaemon)
    }

    pub fn close(&self) {
        self.clear_wakeup();
        if self.closed.swap(true, Ordering::AcqRel) {
            return;
        }
        if let Ok(mut guard) = self.writer.lock() {
            guard.cancel_io();
        }
        if let Ok(mut guard) = self.reader_join.lock()
            && let Some(handle) = guard.take()
            && handle.thread().id() != std::thread::current().id()
        {
            let _ = handle.join();
        }
        if let Ok(mut guard) = self.writer.lock() {
            guard.close();
        }
    }

    #[cfg(test)]
    pub(crate) fn new_test() -> Self {
        Self {
            writer: Arc::new(Mutex::new(PlatformWriter::dummy())),
            next_id: AtomicU64::new(1),
            closed: Arc::new(AtomicBool::new(true)),
            wakeup: Arc::new(Mutex::new(None)),
            reader_join: Mutex::new(None),
        }
    }

    fn send_request(&self, request: ClientRequest) -> u64 {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let msg = ClientMessage { id, request };
        if let Ok(encoded) = encode_message(&msg)
            && let Ok(mut guard) = self.writer.lock()
        {
            let _ = guard.write_all(encoded.as_bytes());
        }
        id
    }
}

impl Drop for IpcClient {
    fn drop(&mut self) {
        self.close();
    }
}

pub fn quit_running_daemon() -> bool {
    let Some((mut reader, mut writer)) = connect_once() else {
        return false;
    };

    let msg = ClientMessage {
        id: 1,
        request: ClientRequest::QuitDaemon,
    };
    if let Ok(encoded) = encode_message(&msg) {
        let _ = writer.write_all(encoded.as_bytes());
    }

    reader.wait_for_close(Duration::from_millis(2500));
    writer.close();
    true
}

fn spawn_daemon_background() {
    let exe = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("debuds"));
    let mut cmd = Command::new(exe);
    cmd.arg("--background")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());

    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        const DETACHED_PROCESS: u32 = 0x0000_0008;
        cmd.creation_flags(CREATE_NO_WINDOW | DETACHED_PROCESS);
    }

    let _ = cmd.spawn();
}

fn connect_or_autostart_daemon() -> Option<(PlatformReader, PlatformWriter)> {
    if let Some(pair) = connect_once() {
        return Some(pair);
    }

    spawn_daemon_background();

    let deadline = Instant::now() + Duration::from_millis(1500);
    while Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(25));
        if let Some(pair) = connect_once() {
            return Some(pair);
        }
    }
    None
}

fn run_reader_loop(
    mut reader: PlatformReader,
    tx: mpsc::Sender<ServerMessage>,
    closed: Arc<AtomicBool>,
    wakeup: Arc<Mutex<Option<WakeCallback>>>,
) {
    let mut line_buf = Vec::with_capacity(1024);
    let mut chunk = [0u8; 2048];
    let mut discarding_oversized = false;

    loop {
        if closed.load(Ordering::Acquire) {
            break;
        }
        let n = match reader.read_some(&mut chunk) {
            Ok(0) | Err(()) => break,
            Ok(n) => n,
        };

        for &b in &chunk[..n] {
            if b == b'\n' {
                if !discarding_oversized
                    && !line_buf.is_empty()
                    && let Ok(line) = std::str::from_utf8(&line_buf)
                    && let Ok(msg) = decode_message::<ServerMessage>(line)
                {
                    let _ = tx.send(msg);
                    if let Ok(guard) = wakeup.lock()
                        && let Some(cb) = guard.as_ref()
                    {
                        cb();
                    }
                }
                line_buf.clear();
                discarding_oversized = false;
            } else if !discarding_oversized {
                if line_buf.len() < MAX_IPC_LINE_BYTES {
                    line_buf.push(b);
                } else {
                    line_buf.clear();
                    discarding_oversized = true;
                }
            }
        }
    }
}

#[cfg(target_os = "windows")]
mod platform_ipc {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
    use std::time::{Duration, Instant};

    use windows::Win32::Foundation::{
        CloseHandle, ERROR_IO_PENDING, ERROR_PIPE_BUSY, GENERIC_READ, GENERIC_WRITE, GetLastError,
        HANDLE, INVALID_HANDLE_VALUE, WAIT_OBJECT_0,
    };
    use windows::Win32::Storage::FileSystem::{
        CreateFileW, FILE_FLAG_OVERLAPPED, FILE_SHARE_NONE, OPEN_EXISTING, ReadFile, WriteFile,
    };
    use windows::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
    use windows::Win32::System::Pipes::WaitNamedPipeW;
    use windows::Win32::System::Threading::{
        CreateEventW, INFINITE, SetEvent, WaitForMultipleObjects, WaitForSingleObject,
    };
    use windows::core::PCWSTR;

    pub struct SharedPipeHandle {
        raw: AtomicIsize,
        closing: AtomicBool,
        cancel_event: HANDLE,
    }

    unsafe impl Send for SharedPipeHandle {}
    unsafe impl Sync for SharedPipeHandle {}

    impl SharedPipeHandle {
        fn new(handle: HANDLE, cancel_event: HANDLE) -> Arc<Self> {
            Arc::new(Self {
                raw: AtomicIsize::new(handle.0 as isize),
                closing: AtomicBool::new(false),
                cancel_event,
            })
        }

        fn load(&self) -> Option<HANDLE> {
            if self.closing.load(Ordering::Acquire) {
                return None;
            }
            let v = self.raw.load(Ordering::Acquire);
            if v == 0 || v == INVALID_HANDLE_VALUE.0 as isize {
                None
            } else {
                Some(HANDLE(v as *mut std::ffi::c_void))
            }
        }

        fn cancel_io(&self) {
            self.closing.store(true, Ordering::Release);
            if !self.cancel_event.is_invalid() {
                unsafe {
                    let _ = SetEvent(self.cancel_event);
                }
            }
            let v = self.raw.load(Ordering::Acquire);
            if v != 0 && v != INVALID_HANDLE_VALUE.0 as isize {
                let h = HANDLE(v as *mut std::ffi::c_void);
                unsafe {
                    let _ = CancelIoEx(h, None);
                }
            }
        }
    }

    impl Drop for SharedPipeHandle {
        fn drop(&mut self) {
            self.closing.store(true, Ordering::Release);
            let v = self
                .raw
                .swap(INVALID_HANDLE_VALUE.0 as isize, Ordering::AcqRel);
            if v != 0 && v != INVALID_HANDLE_VALUE.0 as isize {
                let h = HANDLE(v as *mut std::ffi::c_void);
                unsafe {
                    let _ = CloseHandle(h);
                }
            }
            if !self.cancel_event.is_invalid() {
                unsafe {
                    let _ = CloseHandle(self.cancel_event);
                }
            }
        }
    }

    pub struct PlatformReader {
        pipe: Arc<SharedPipeHandle>,
        event: HANDLE,
    }

    unsafe impl Send for PlatformReader {}

    impl PlatformReader {
        pub fn read_some(&mut self, buf: &mut [u8]) -> Result<usize, ()> {
            let Some(handle) = self.pipe.load() else {
                return Err(());
            };
            let mut ov = OVERLAPPED {
                hEvent: self.event,
                ..Default::default()
            };
            let mut bytes_read: u32 = 0;
            let res = unsafe { ReadFile(handle, Some(buf), Some(&mut bytes_read), Some(&mut ov)) };
            if res.is_ok() {
                return Ok(bytes_read as usize);
            }
            let err = unsafe { GetLastError() };
            if err != ERROR_IO_PENDING {
                return Err(());
            }
            let wait_handles = [self.event, self.pipe.cancel_event];
            let wait = unsafe { WaitForMultipleObjects(&wait_handles, false, INFINITE) };
            if wait != WAIT_OBJECT_0 {
                let mut transferred: u32 = 0;
                unsafe {
                    let _ = CancelIoEx(handle, Some(&ov));
                    let _ = GetOverlappedResult(handle, &ov, &mut transferred, true);
                }
                return Err(());
            }
            let mut transferred: u32 = 0;
            unsafe { GetOverlappedResult(handle, &ov, &mut transferred, false) }.map_err(|_| ())?;
            Ok(transferred as usize)
        }

        pub fn wait_for_close(&mut self, timeout: Duration) {
            let deadline = Instant::now() + timeout;
            let mut buf = [0u8; 512];
            while let Some(rem) = deadline.checked_duration_since(Instant::now()) {
                let Some(handle) = self.pipe.load() else {
                    break;
                };
                let mut ov = OVERLAPPED {
                    hEvent: self.event,
                    ..Default::default()
                };
                let mut bytes_read: u32 = 0;
                let res = unsafe {
                    ReadFile(handle, Some(&mut buf), Some(&mut bytes_read), Some(&mut ov))
                };
                if res.is_ok() {
                    if bytes_read == 0 {
                        break;
                    }
                    continue;
                }
                let err = unsafe { GetLastError() };
                if err != ERROR_IO_PENDING {
                    break;
                }
                let wait_ms = rem.as_millis().min(u128::from(u32::MAX - 1)) as u32;
                let wait_handles = [self.event, self.pipe.cancel_event];
                let wait = unsafe { WaitForMultipleObjects(&wait_handles, false, wait_ms) };
                if wait != WAIT_OBJECT_0 {
                    let mut transferred: u32 = 0;
                    unsafe {
                        let _ = CancelIoEx(handle, Some(&ov));
                        let _ = GetOverlappedResult(handle, &ov, &mut transferred, true);
                    }
                    break;
                }
                let mut transferred: u32 = 0;
                if unsafe { GetOverlappedResult(handle, &ov, &mut transferred, false) }.is_err()
                    || transferred == 0
                {
                    break;
                }
            }
        }
    }

    impl Drop for PlatformReader {
        fn drop(&mut self) {
            if !self.event.is_invalid() {
                unsafe {
                    let _ = CloseHandle(self.event);
                }
            }
        }
    }

    pub struct PlatformWriter {
        pipe: Option<Arc<SharedPipeHandle>>,
        event: HANDLE,
    }

    unsafe impl Send for PlatformWriter {}

    impl PlatformWriter {
        pub fn write_all(&mut self, data: &[u8]) -> Result<(), ()> {
            let Some(handle) = self.pipe.as_ref().and_then(|p| p.load()) else {
                return Err(());
            };
            let mut offset = 0;
            while offset < data.len() {
                let mut ov = OVERLAPPED {
                    hEvent: self.event,
                    ..Default::default()
                };
                let mut written: u32 = 0;
                let res = unsafe {
                    WriteFile(
                        handle,
                        Some(&data[offset..]),
                        Some(&mut written),
                        Some(&mut ov),
                    )
                };
                if res.is_ok() {
                    offset += written as usize;
                    continue;
                }
                let err = unsafe { GetLastError() };
                if err != ERROR_IO_PENDING {
                    return Err(());
                }
                let wait = unsafe { WaitForSingleObject(self.event, 1500) };
                if wait != WAIT_OBJECT_0 {
                    let mut transferred: u32 = 0;
                    unsafe {
                        let _ = CancelIoEx(handle, Some(&ov));
                        let _ = GetOverlappedResult(handle, &ov, &mut transferred, true);
                    }
                    return Err(());
                }
                let mut transferred: u32 = 0;
                unsafe { GetOverlappedResult(handle, &ov, &mut transferred, false) }
                    .map_err(|_| ())?;
                if transferred == 0 {
                    return Err(());
                }
                offset += transferred as usize;
            }
            Ok(())
        }

        pub fn cancel_io(&mut self) {
            if let Some(pipe) = self.pipe.as_ref() {
                pipe.cancel_io();
            }
        }

        pub fn close(&mut self) {
            if let Some(pipe) = self.pipe.take() {
                pipe.cancel_io();
            }
        }

        #[cfg(test)]
        pub fn dummy() -> Self {
            Self {
                pipe: None,
                event: INVALID_HANDLE_VALUE,
            }
        }
    }

    impl Drop for PlatformWriter {
        fn drop(&mut self) {
            if !self.event.is_invalid() {
                unsafe {
                    let _ = CloseHandle(self.event);
                }
            }
        }
    }

    pub fn connect_once() -> Option<(PlatformReader, PlatformWriter)> {
        let mut wide: Vec<u16> = debuds_core::ipc::windows_pipe_name()
            .encode_utf16()
            .collect();
        wide.push(0);

        for attempt in 0..2 {
            let handle = unsafe {
                CreateFileW(
                    PCWSTR(wide.as_ptr()),
                    GENERIC_READ.0 | GENERIC_WRITE.0,
                    FILE_SHARE_NONE,
                    None,
                    OPEN_EXISTING,
                    FILE_FLAG_OVERLAPPED,
                    None,
                )
            };

            match handle {
                Ok(h) => {
                    let read_event = match unsafe { CreateEventW(None, true, false, None) } {
                        Ok(ev) => ev,
                        Err(_) => {
                            unsafe {
                                let _ = CloseHandle(h);
                            }
                            return None;
                        }
                    };
                    let write_event = match unsafe { CreateEventW(None, true, false, None) } {
                        Ok(ev) => ev,
                        Err(_) => {
                            unsafe {
                                let _ = CloseHandle(read_event);
                                let _ = CloseHandle(h);
                            }
                            return None;
                        }
                    };
                    let cancel_event = match unsafe { CreateEventW(None, true, false, None) } {
                        Ok(ev) => ev,
                        Err(_) => {
                            unsafe {
                                let _ = CloseHandle(write_event);
                                let _ = CloseHandle(read_event);
                                let _ = CloseHandle(h);
                            }
                            return None;
                        }
                    };
                    let shared = SharedPipeHandle::new(h, cancel_event);
                    return Some((
                        PlatformReader {
                            pipe: shared.clone(),
                            event: read_event,
                        },
                        PlatformWriter {
                            pipe: Some(shared),
                            event: write_event,
                        },
                    ));
                }
                Err(_) => {
                    let err = unsafe { GetLastError() };
                    if err == ERROR_PIPE_BUSY && attempt == 0 {
                        let _ = unsafe { WaitNamedPipeW(PCWSTR(wide.as_ptr()), 250) };
                        continue;
                    }
                    return None;
                }
            }
        }
        None
    }
}

#[cfg(target_os = "linux")]
mod platform_ipc {
    use std::io::{Read, Write};
    use std::net::Shutdown;
    use std::os::unix::net::UnixStream;
    use std::time::{Duration, Instant};

    pub struct PlatformReader(UnixStream);

    impl PlatformReader {
        pub fn read_some(&mut self, buf: &mut [u8]) -> Result<usize, ()> {
            self.0.read(buf).map_err(|_| ())
        }

        pub fn wait_for_close(&mut self, timeout: Duration) {
            let deadline = Instant::now() + timeout;
            let mut buf = [0u8; 512];
            while let Some(rem) = deadline.checked_duration_since(Instant::now()) {
                if self.0.set_read_timeout(Some(rem)).is_err() {
                    break;
                }
                match self.0.read(&mut buf) {
                    Ok(0) => break,
                    Ok(_) => continue,
                    Err(err) if err.kind() == std::io::ErrorKind::Interrupted => continue,
                    Err(_) => break,
                }
            }
        }
    }

    pub struct PlatformWriter(Option<UnixStream>);

    impl PlatformWriter {
        pub fn write_all(&mut self, data: &[u8]) -> Result<(), ()> {
            let Some(stream) = self.0.as_mut() else {
                return Err(());
            };
            stream.write_all(data).map_err(|_| ())?;
            stream.flush().map_err(|_| ())
        }

        pub fn cancel_io(&mut self) {
            if let Some(stream) = self.0.as_ref() {
                let _ = stream.shutdown(Shutdown::Both);
            }
        }

        pub fn close(&mut self) {
            if let Some(stream) = self.0.take() {
                let _ = stream.shutdown(Shutdown::Both);
            }
        }

        #[cfg(test)]
        pub fn dummy() -> Self {
            Self(None)
        }
    }

    pub fn connect_once() -> Option<(PlatformReader, PlatformWriter)> {
        let stream = UnixStream::connect(debuds_core::ipc::unix_socket_path()).ok()?;
        let reader_stream = stream.try_clone().ok()?;
        Some((PlatformReader(reader_stream), PlatformWriter(Some(stream))))
    }
}

#[cfg(not(any(target_os = "windows", target_os = "linux")))]
mod platform_ipc {
    pub struct PlatformReader;
    impl PlatformReader {
        pub fn read_some(&mut self, _buf: &mut [u8]) -> Result<usize, ()> {
            Err(())
        }

        pub fn wait_for_close(&mut self, _timeout: std::time::Duration) {}
    }

    pub struct PlatformWriter;
    impl PlatformWriter {
        pub fn write_all(&mut self, _data: &[u8]) -> Result<(), ()> {
            Err(())
        }
        pub fn cancel_io(&mut self) {}
        pub fn close(&mut self) {}

        #[cfg(test)]
        pub fn dummy() -> Self {
            Self
        }
    }

    pub fn connect_once() -> Option<(PlatformReader, PlatformWriter)> {
        None
    }
}

use platform_ipc::{PlatformReader, PlatformWriter, connect_once};

use std::collections::HashMap;
use std::mem::size_of;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use debuds_core::model::DisconnectedReason;
use debuds_core::transport::{
    BluetoothAddress, BluetoothTransport, RfcommStream, StreamEvent, TransportProbe,
    TransportSignal,
};
use tokio::io::unix::AsyncFd;
use tokio::sync::{Mutex as AsyncMutex, Notify, mpsc};
use zbus::zvariant::{OwnedObjectPath, OwnedValue};

use crate::platform::linux::protocol_helpers::{
    bdaddr_from_bluetooth_address, parse_bluez_device_match, parse_portal_color_scheme,
};

const AF_BLUETOOTH: libc::c_int = 31;
const BTPROTO_RFCOMM: libc::c_int = 3;
const RFCOMM_CHANNEL: u8 = 6;
const CONNECT_TIMEOUT: Duration = Duration::from_millis(4500);
const CONNECT_POLL_SLICE_MS: libc::c_int = 200;

#[repr(C)]
struct SockAddrRc {
    rc_family: libc::sa_family_t,
    rc_bdaddr: [u8; 6],
    rc_channel: u8,
}

type ManagedObjects = HashMap<OwnedObjectPath, HashMap<String, HashMap<String, OwnedValue>>>;

pub async fn system_apps_dark_mode() -> bool {
    let Ok(conn) = zbus::Connection::session().await else {
        return false;
    };
    let reply = conn
        .call_method(
            Some("org.freedesktop.portal.Desktop"),
            "/org/freedesktop/portal/desktop",
            Some("org.freedesktop.portal.Settings"),
            "Read",
            &("org.freedesktop.appearance", "color-scheme"),
        )
        .await;
    let Ok(msg) = reply else {
        return false;
    };
    let body = msg.body();
    if let Ok(outer) = body.deserialize::<OwnedValue>() {
        let mut val: zbus::zvariant::Value<'_> = outer.into();
        while let zbus::zvariant::Value::Value(inner) = val {
            val = *inner;
        }
        if let zbus::zvariant::Value::U32(scheme) = val {
            return parse_portal_color_scheme(scheme).unwrap_or(false);
        }
    }
    false
}

struct FdGuard(Option<RawFd>);

impl FdGuard {
    fn new(fd: RawFd) -> Self {
        Self(Some(fd))
    }

    fn disarm(&mut self) -> RawFd {
        self.0.take().unwrap_or(-1)
    }
}

impl Drop for FdGuard {
    fn drop(&mut self) {
        if let Some(fd) = self.0.take()
            && fd >= 0
        {
            unsafe {
                libc::shutdown(fd, libc::SHUT_RDWR);
                libc::close(fd);
            }
        }
    }
}

fn connect_rfcomm_blocking(
    addr: BluetoothAddress,
    cancel: &AtomicBool,
) -> Result<RawFd, DisconnectedReason> {
    let fd = unsafe {
        libc::socket(
            AF_BLUETOOTH,
            libc::SOCK_STREAM | libc::SOCK_NONBLOCK | libc::SOCK_CLOEXEC,
            BTPROTO_RFCOMM,
        )
    };
    if fd < 0 {
        return Err(DisconnectedReason::Waiting);
    }
    let mut guard = FdGuard::new(fd);

    let sockaddr = SockAddrRc {
        rc_family: AF_BLUETOOTH as libc::sa_family_t,
        rc_bdaddr: bdaddr_from_bluetooth_address(addr),
        rc_channel: RFCOMM_CHANNEL,
    };

    let rc = unsafe {
        libc::connect(
            fd,
            (&raw const sockaddr).cast::<libc::sockaddr>(),
            size_of::<SockAddrRc>() as libc::socklen_t,
        )
    };

    if rc < 0 {
        let err = std::io::Error::last_os_error().raw_os_error().unwrap_or(0);
        if err != libc::EINPROGRESS && err != libc::EAGAIN {
            return Err(DisconnectedReason::Waiting);
        }

        let start = Instant::now();
        loop {
            if cancel.load(Ordering::Acquire) || start.elapsed() >= CONNECT_TIMEOUT {
                return Err(DisconnectedReason::Waiting);
            }

            let mut pfd = libc::pollfd {
                fd,
                events: libc::POLLOUT,
                revents: 0,
            };
            let ready = unsafe { libc::poll(&mut pfd, 1, CONNECT_POLL_SLICE_MS) };
            if ready < 0 {
                let err = std::io::Error::last_os_error().raw_os_error().unwrap_or(0);
                if err == libc::EINTR {
                    continue;
                }
                return Err(DisconnectedReason::Waiting);
            }
            if ready == 0 {
                continue;
            }
            if (pfd.revents & (libc::POLLERR | libc::POLLHUP | libc::POLLNVAL)) != 0 {
                return Err(DisconnectedReason::Waiting);
            }
            if (pfd.revents & libc::POLLOUT) != 0 {
                let mut so_error: libc::c_int = 0;
                let mut opt_len = size_of::<libc::c_int>() as libc::socklen_t;
                let opt_rc = unsafe {
                    libc::getsockopt(
                        fd,
                        libc::SOL_SOCKET,
                        libc::SO_ERROR,
                        (&raw mut so_error).cast::<libc::c_void>(),
                        &mut opt_len,
                    )
                };
                if opt_rc < 0 || so_error != 0 {
                    return Err(DisconnectedReason::Waiting);
                }
                break;
            }
        }
    }

    // Keep fd non-blocking for tokio::io::unix::AsyncFd
    Ok(guard.disarm())
}

struct LinuxSocketInner {
    async_fd: Arc<AsyncFd<OwnedFd>>,
    closed: AtomicBool,
    stop_notify: Arc<Notify>,
    write_lock: AsyncMutex<()>,
    reader_task: Mutex<Option<tokio::task::JoinHandle<()>>>,
}

impl LinuxSocketInner {
    fn signal_close(&self) {
        if !self.closed.swap(true, Ordering::AcqRel) {
            unsafe {
                libc::shutdown(self.async_fd.as_raw_fd(), libc::SHUT_RDWR);
            }
            self.stop_notify.notify_waiters();
        }
    }

    async fn close_async(&self) {
        self.signal_close();
        let handle = self.reader_task.lock().ok().and_then(|mut g| g.take());
        if let Some(handle) = handle {
            handle.abort();
            let _ = handle.await;
        }
    }

    fn close_sync(&self) {
        self.signal_close();
        if let Ok(mut guard) = self.reader_task.lock()
            && let Some(handle) = guard.take()
        {
            handle.abort();
        }
    }
}

#[derive(Clone)]
pub struct LinuxSocket {
    inner: Arc<LinuxSocketInner>,
    registry: Arc<Mutex<Option<Arc<LinuxSocketInner>>>>,
}

impl RfcommStream for LinuxSocket {
    async fn write_all(&self, data: &[u8]) -> Result<(), ()> {
        let _guard = self.inner.write_lock.lock().await;
        if self.inner.closed.load(Ordering::Acquire) {
            return Err(());
        }
        let mut offset = 0;
        while offset < data.len() {
            let mut ready = self.inner.async_fd.writable().await.map_err(|_| ())?;
            let fd = self.inner.async_fd.as_raw_fd();
            let sent = unsafe {
                libc::send(
                    fd,
                    data[offset..].as_ptr().cast::<libc::c_void>(),
                    data.len() - offset,
                    libc::MSG_NOSIGNAL,
                )
            };
            if sent > 0 {
                offset += sent as usize;
            } else if sent == 0 {
                return Err(());
            } else {
                let err = std::io::Error::last_os_error().raw_os_error().unwrap_or(0);
                if err == libc::EAGAIN || err == libc::EWOULDBLOCK {
                    ready.clear_ready();
                    continue;
                }
                if err == libc::EINTR {
                    continue;
                }
                return Err(());
            }
        }
        Ok(())
    }

    async fn close(&self) {
        self.inner.close_async().await;
        if let Ok(mut slot) = self.registry.lock()
            && slot
                .as_ref()
                .is_some_and(|cur| Arc::ptr_eq(cur, &self.inner))
        {
            *slot = None;
        }
    }
}

pub struct LinuxTransport {
    connect_lock: AsyncMutex<()>,
    active_inner: Arc<Mutex<Option<Arc<LinuxSocketInner>>>>,
    shutdown_flag: Arc<AtomicBool>,
    system_conn: Arc<AsyncMutex<Option<zbus::Connection>>>,
    session_conn: Arc<AsyncMutex<Option<zbus::Connection>>>,
}

impl LinuxTransport {
    pub fn new() -> Self {
        Self {
            connect_lock: AsyncMutex::new(()),
            active_inner: Arc::new(Mutex::new(None)),
            shutdown_flag: Arc::new(AtomicBool::new(false)),
            system_conn: Arc::new(AsyncMutex::new(None)),
            session_conn: Arc::new(AsyncMutex::new(None)),
        }
    }

    async fn get_system_conn(&self) -> Option<zbus::Connection> {
        let mut guard = self.system_conn.lock().await;
        if let Some(conn) = guard.as_ref() {
            return Some(conn.clone());
        }
        let conn = zbus::Connection::system().await.ok()?;
        *guard = Some(conn.clone());
        Some(conn)
    }

    async fn reset_system_conn(&self) {
        let mut guard = self.system_conn.lock().await;
        *guard = None;
    }
}

impl BluetoothTransport for LinuxTransport {
    type Stream = LinuxSocket;

    fn subscribe_signals(&self) -> mpsc::UnboundedReceiver<TransportSignal> {
        let (tx, rx) = mpsc::unbounded_channel();
        let shutdown = self.shutdown_flag.clone();
        let system_conn = self.system_conn.clone();
        let session_conn = self.session_conn.clone();

        tokio::spawn(async move {
            let _ = watch_dbus_signals(tx, shutdown, system_conn, session_conn).await;
        });

        rx
    }

    async fn probe(&self) -> TransportProbe {
        let Some(conn) = self.get_system_conn().await else {
            return TransportProbe::Unavailable(DisconnectedReason::BluetoothOff);
        };
        let reply = match conn
            .call_method(
                Some("org.bluez"),
                "/",
                Some("org.freedesktop.DBus.ObjectManager"),
                "GetManagedObjects",
                &(),
            )
            .await
        {
            Ok(r) => r,
            Err(_) => {
                self.reset_system_conn().await;
                return TransportProbe::Unavailable(DisconnectedReason::BluetoothOff);
            }
        };

        let Ok(objects) = reply.body().deserialize::<ManagedObjects>() else {
            return TransportProbe::Unavailable(DisconnectedReason::BluetoothOff);
        };

        let mut any_powered_adapter = false;
        let mut matched_devices: Vec<(bool, bool, BluetoothAddress)> = Vec::new();

        for interfaces in objects.values() {
            if let Some(adapter) = interfaces.get("org.bluez.Adapter1")
                && let Some(powered) = adapter.get("Powered")
                && bool::try_from(powered).unwrap_or(false)
            {
                any_powered_adapter = true;
            }

            if let Some(device) = interfaces.get("org.bluez.Device1") {
                let paired = device
                    .get("Paired")
                    .and_then(|v| bool::try_from(v).ok())
                    .unwrap_or(false);
                if !paired {
                    continue;
                }
                let name = device.get("Name").and_then(|v| <&str>::try_from(v).ok());
                let alias = device.get("Alias").and_then(|v| <&str>::try_from(v).ok());
                let Some(exact) = parse_bluez_device_match(name, alias) else {
                    continue;
                };
                let connected = device
                    .get("Connected")
                    .and_then(|v| bool::try_from(v).ok())
                    .unwrap_or(false);
                let Some(addr_str) = device.get("Address").and_then(|v| <&str>::try_from(v).ok())
                else {
                    continue;
                };
                if let Ok(addr) = addr_str.parse::<BluetoothAddress>() {
                    matched_devices.push((exact, connected, addr));
                }
            }
        }

        if !any_powered_adapter {
            return TransportProbe::Unavailable(DisconnectedReason::BluetoothOff);
        }
        if matched_devices.is_empty() {
            return TransportProbe::Unavailable(DisconnectedReason::NotPaired);
        }

        matched_devices.sort_by_key(|(exact, connected, _)| (!*exact, !*connected));
        let targets: Vec<BluetoothAddress> = matched_devices
            .into_iter()
            .filter(|(_, connected, _)| *connected)
            .map(|(_, _, addr)| addr)
            .collect();

        if targets.is_empty() {
            TransportProbe::Unavailable(DisconnectedReason::Waiting)
        } else {
            TransportProbe::Ready { targets }
        }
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
            prev.close_async().await;
        }

        if cancel.load(Ordering::Acquire) {
            return Err(DisconnectedReason::Waiting);
        }
        let cancel_poll = cancel.clone();

        let fd = tokio::task::spawn_blocking(move || connect_rfcomm_blocking(addr, &cancel_poll))
            .await
            .map_err(|_| DisconnectedReason::Waiting)??;

        let owned_fd = unsafe { OwnedFd::from_raw_fd(fd) };
        // SAFETY: `owned_fd` owns a valid, open non-blocking RFCOMM socket fd and keeps
        // it alive and unchanged for the lifetime of the `AsyncFd`.
        let async_fd = Arc::new(
            unsafe { AsyncFd::register(owned_fd) }.map_err(|_| DisconnectedReason::Waiting)?,
        );

        let (tx, rx) = mpsc::unbounded_channel();
        let stop_notify = Arc::new(Notify::new());
        let inner = Arc::new(LinuxSocketInner {
            async_fd: async_fd.clone(),
            closed: AtomicBool::new(false),
            stop_notify: stop_notify.clone(),
            write_lock: AsyncMutex::new(()),
            reader_task: Mutex::new(None),
        });

        let reader_inner = inner.clone();
        let reader_handle = tokio::spawn(async move {
            let mut buf = [0u8; 1024];
            'outer: loop {
                if reader_inner.closed.load(Ordering::Acquire) {
                    break;
                }
                let mut guard = tokio::select! {
                    _ = stop_notify.notified() => break,
                    res = async_fd.readable() => match res {
                        Ok(g) => g,
                        Err(_) => break,
                    },
                };

                loop {
                    let n = unsafe {
                        libc::recv(
                            async_fd.as_raw_fd(),
                            buf.as_mut_ptr().cast::<libc::c_void>(),
                            buf.len(),
                            0,
                        )
                    };
                    if n > 0 {
                        let _ = tx.send(StreamEvent::Bytes(buf[..n as usize].to_vec()));
                    } else if n == 0 {
                        break 'outer;
                    } else {
                        let err = std::io::Error::last_os_error().raw_os_error().unwrap_or(0);
                        if err == libc::EAGAIN || err == libc::EWOULDBLOCK {
                            guard.clear_ready();
                            break;
                        }
                        if err == libc::EINTR {
                            continue;
                        }
                        break 'outer;
                    }
                }
            }
            let _ = tx.send(StreamEvent::Disconnected);
        });

        if let Ok(mut slot) = inner.reader_task.lock() {
            *slot = Some(reader_handle);
        }
        if let Ok(mut active) = self.active_inner.lock() {
            *active = Some(inner.clone());
        }

        Ok((
            LinuxSocket {
                inner,
                registry: self.active_inner.clone(),
            },
            rx,
        ))
    }

    fn shutdown_sync(&self) {
        self.shutdown_flag.store(true, Ordering::Release);
        let active = self
            .active_inner
            .lock()
            .ok()
            .and_then(|mut slot| slot.take());
        if let Some(inner) = active {
            inner.close_sync();
        }
    }
}

async fn next_message(stream: &mut zbus::MessageStream) -> Option<zbus::Result<zbus::Message>> {
    use zbus::export::futures_core::Stream;
    std::future::poll_fn(|cx| std::pin::Pin::new(&mut *stream).poll_next(cx)).await
}

async fn watch_dbus_signals(
    tx: mpsc::UnboundedSender<TransportSignal>,
    shutdown: Arc<AtomicBool>,
    system_conn_slot: Arc<AsyncMutex<Option<zbus::Connection>>>,
    session_conn_slot: Arc<AsyncMutex<Option<zbus::Connection>>>,
) -> zbus::Result<()> {
    use zbus::MatchRule;

    // System bus watcher: BlueZ & logind sleep/resume
    let tx_sys = tx.clone();
    let shutdown_sys = shutdown.clone();
    tokio::spawn(async move {
        let conn = {
            let mut guard = system_conn_slot.lock().await;
            if let Some(c) = guard.as_ref() {
                c.clone()
            } else {
                let Ok(c) = zbus::Connection::system().await else {
                    return;
                };
                *guard = Some(c.clone());
                c
            }
        };
        let mut stream = zbus::MessageStream::from(&conn);
        let rules = [
            "type='signal',sender='org.bluez',interface='org.freedesktop.DBus.Properties',member='PropertiesChanged',arg0='org.bluez.Device1'",
            "type='signal',sender='org.bluez',interface='org.freedesktop.DBus.Properties',member='PropertiesChanged',arg0='org.bluez.Adapter1'",
            "type='signal',sender='org.bluez',interface='org.freedesktop.DBus.ObjectManager',member='InterfacesAdded'",
            "type='signal',sender='org.bluez',interface='org.freedesktop.DBus.ObjectManager',member='InterfacesRemoved'",
            "type='signal',sender='org.freedesktop.login1',interface='org.freedesktop.login1.Manager',member='PrepareForSleep'",
        ];
        for rule in rules {
            if let Ok(parsed) = MatchRule::try_from(rule) {
                let _ = conn
                    .call_method(
                        Some("org.freedesktop.DBus"),
                        "/org/freedesktop/DBus",
                        Some("org.freedesktop.DBus"),
                        "AddMatch",
                        &(parsed.to_string(),),
                    )
                    .await;
            }
        }

        while let Some(Ok(msg)) = next_message(&mut stream).await {
            if shutdown_sys.load(Ordering::Acquire) {
                break;
            }
            let header = msg.header();
            let member = header.member().map(|m| m.as_str()).unwrap_or("");
            if member == "PrepareForSleep" {
                if let Ok(going_to_sleep) = msg.body().deserialize::<bool>() {
                    let sig = if going_to_sleep {
                        TransportSignal::SystemSuspend
                    } else {
                        TransportSignal::SystemResume
                    };
                    let _ = tx_sys.send(sig);
                }
            } else if member == "PropertiesChanged" {
                if let Ok((iface, changed, _invalidated)) =
                    msg.body()
                        .deserialize::<(String, HashMap<String, OwnedValue>, Vec<String>)>()
                    && (iface == "org.bluez.Device1" || iface == "org.bluez.Adapter1")
                    && (changed.contains_key("Connected")
                        || changed.contains_key("Paired")
                        || changed.contains_key("Powered"))
                {
                    let _ = tx_sys.send(TransportSignal::WakeReconnect);
                }
            } else if matches!(member, "InterfacesAdded" | "InterfacesRemoved") {
                let _ = tx_sys.send(TransportSignal::WakeReconnect);
            }
        }
    });

    // Session bus watcher: XDG Portal color-scheme changes
    let session = {
        let mut guard = session_conn_slot.lock().await;
        if let Some(c) = guard.as_ref() {
            c.clone()
        } else {
            let Ok(c) = zbus::Connection::session().await else {
                return Ok(());
            };
            *guard = Some(c.clone());
            c
        }
    };
    let mut session_stream = zbus::MessageStream::from(&session);
    let portal_rule =
        "type='signal',interface='org.freedesktop.portal.Settings',member='SettingChanged'";
    let _ = session
        .call_method(
            Some("org.freedesktop.DBus"),
            "/org/freedesktop/DBus",
            Some("org.freedesktop.DBus"),
            "AddMatch",
            &(portal_rule,),
        )
        .await;

    while let Some(Ok(msg)) = next_message(&mut session_stream).await {
        if shutdown.load(Ordering::Acquire) {
            break;
        }
        if msg.header().member().map(|m| m.as_str()) == Some("SettingChanged")
            && let Ok((namespace, key, value)) =
                msg.body().deserialize::<(String, String, OwnedValue)>()
            && namespace == "org.freedesktop.appearance"
            && key == "color-scheme"
            && let Ok(raw) = u32::try_from(value)
            && let Some(is_dark) = parse_portal_color_scheme(raw)
        {
            let _ = tx.send(TransportSignal::SystemThemeChanged { is_dark });
        }
    }

    Ok(())
}

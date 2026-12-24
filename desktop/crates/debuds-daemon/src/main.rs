#![cfg_attr(
    all(target_os = "windows", not(debug_assertions)),
    windows_subsystem = "windows"
)]

mod autostart;
mod ipc_server;
mod launcher;
mod platform;

use std::sync::Arc;

use debuds_core::logging;
use debuds_core::manager::CoreController;
use debuds_core::storage::{AppPreferencesStore, resolve_app_data_dir};
use tokio::sync::{mpsc, watch};

use crate::ipc_server::IpcHub;

fn main() {
    #[cfg(target_os = "windows")]
    unsafe {
        use windows::Win32::UI::HiDpi::{
            DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
        };
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }

    let background = std::env::args().any(|arg| arg == "--background");

    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("failed to build single-threaded Tokio runtime");

    #[cfg(target_os = "windows")]
    let _single_instance =
        match platform::windows::single_instance::SingleInstanceGuard::try_acquire() {
            Some(guard) => guard,
            None => {
                if !background {
                    let focused = rt.block_on(ipc_server::send_focus_or_open_main_to_existing());
                    if !focused {
                        launcher::spawn_ui_main();
                    }
                }
                return;
            }
        };

    #[cfg(target_os = "linux")]
    let _single_instance =
        match platform::linux::single_instance::SingleInstanceGuard::try_acquire() {
            Some(guard) => guard,
            None => {
                if !background {
                    let focused = rt.block_on(ipc_server::send_focus_or_open_main_to_existing());
                    if !focused {
                        launcher::spawn_ui_main();
                    }
                }
                return;
            }
        };

    let app_data_dir = resolve_app_data_dir();
    let prefs = AppPreferencesStore::new(app_data_dir.clone()).load();
    if prefs.launch_at_login
        && let Err(err) = autostart::sync_autostart(true)
    {
        logging::log_error("autostart", &format!("startup sync failed: {err}"));
    }

    rt.block_on(run_daemon(app_data_dir, background));
}

async fn run_daemon(app_data_dir: std::path::PathBuf, background: bool) {
    let hub = IpcHub::new();
    let (quit_tx, mut quit_rx) = mpsc::unbounded_channel::<()>();
    let (shutdown_tx, shutdown_rx) = watch::channel(false);

    #[cfg(target_os = "windows")]
    let (controller, actor_fut, tray) = {
        use platform::windows::bluetooth::{WindowsTransport, system_apps_dark_mode};
        use platform::windows::tray::{TrayCallbacks, WindowsTray};

        let initial_dark = system_apps_dark_mode();
        let hub_click = hub.clone();
        let hub_menu = hub.clone();

        let tray = WindowsTray::start(
            debuds_core::model::DeviceSnapshot::initial(None),
            TrayCallbacks {
                on_left_click: Arc::new(move |rect| {
                    hub_click.toggle_popup(Some(rect));
                }),
                on_right_click: Arc::new(move |rect| {
                    hub_menu.open_tray_menu(Some(rect));
                }),
            },
        );

        let tray_for_theme = tray.clone();
        let transport = Arc::new(WindowsTransport::new(Some(Arc::new(move || {
            tray_for_theme.refresh_icon();
        }))));

        let (controller, actor_fut) = CoreController::start(transport, app_data_dir, initial_dark);
        tray.on_state(&controller.current_state());
        (controller, actor_fut, tray)
    };

    #[cfg(target_os = "linux")]
    let (controller, actor_fut, tray) = {
        use platform::linux::bluetooth::{LinuxTransport, system_apps_dark_mode};
        use platform::linux::tray::{LinuxTray, TrayCallbacks};

        let initial_dark = system_apps_dark_mode().await;
        let hub_click = hub.clone();
        let hub_open = hub.clone();
        let quit_tray = quit_tx.clone();

        let tray = LinuxTray::start(TrayCallbacks {
            on_left_click: Arc::new(move |rect| {
                hub_click.toggle_popup(Some(rect));
            }),
            on_open_main: Arc::new(move || {
                hub_open.focus_or_spawn_main();
            }),
            on_quit: Arc::new(move || {
                let _ = quit_tray.send(());
            }),
        })
        .await;

        let transport = Arc::new(LinuxTransport::new());
        let (controller, actor_fut) = CoreController::start(transport, app_data_dir, initial_dark);
        tray.on_state(&controller.current_state());
        (controller, actor_fut, tray)
    };

    let actor_handle = tokio::spawn(actor_fut);

    let mut state_rx = controller.subscribe_state();
    let hub_state = hub.clone();
    let tray_state = tray.clone();
    let state_task = tokio::spawn(async move {
        while state_rx.changed().await.is_ok() {
            let snap = state_rx.borrow().clone();
            hub_state.broadcast_state(&snap);
            tray_state.on_state(&snap);
        }
    });

    let ipc_hub = hub.clone();
    let ipc_ctrl = controller.clone();
    let ipc_quit = quit_tx.clone();
    let ipc_handle = tokio::spawn(async move {
        if let Err(err) = ipc_server::serve_ipc(ipc_hub, ipc_ctrl, ipc_quit, shutdown_rx).await {
            logging::log_error("ipc_server", &format!("serve_ipc exited with error: {err}"));
        }
    });

    if !background {
        launcher::spawn_ui_main();
    }

    wait_for_shutdown_signal(&mut quit_rx).await;

    hub.broadcast_shutdown();
    let _ = shutdown_tx.send(true);
    controller.shutdown_sync();
    tray.shutdown_sync();

    state_task.abort();
    let _ = tokio::time::timeout(std::time::Duration::from_secs(2), ipc_handle).await;
    let _ = tokio::time::timeout(std::time::Duration::from_secs(2), actor_handle).await;
}

async fn wait_for_shutdown_signal(quit_rx: &mut mpsc::UnboundedReceiver<()>) {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        let mut sigterm = signal(SignalKind::terminate()).ok();
        tokio::select! {
            _ = quit_rx.recv() => {}
            _ = tokio::signal::ctrl_c() => {}
            _ = async {
                if let Some(ref mut s) = sigterm {
                    s.recv().await;
                } else {
                    std::future::pending::<()>().await;
                }
            } => {}
        }
    }

    #[cfg(not(unix))]
    {
        tokio::select! {
            _ = quit_rx.recv() => {}
            _ = tokio::signal::ctrl_c() => {}
        }
    }
}

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use debuds_core::formatting::format_tray_tooltip;
use debuds_core::model::{AppStateSnapshot, ConnectionStatus};
use zbus::interface;
use zbus::object_server::SignalEmitter;
use zbus::zvariant::{OwnedObjectPath, Value};

use crate::icon::{TRAY_ICON_SIZE, render_tray_icon_rgba, rgba_to_argb_be};

pub type TrayRectCallback = Arc<dyn Fn((i32, i32, i32, i32)) + Send + Sync>;

pub struct TrayCallbacks {
    pub on_left_click: TrayRectCallback,
    pub on_open_main: Arc<dyn Fn() + Send + Sync>,
    pub on_quit: Arc<dyn Fn() + Send + Sync>,
}

struct SharedTrayState {
    status: String,
    tooltip: String,
    icon_argb: Vec<u8>,
    visible: bool,
    registered: bool,
}

struct StatusNotifierItem {
    shared: Arc<Mutex<SharedTrayState>>,
    callbacks: Arc<TrayCallbacks>,
}

#[interface(name = "org.kde.StatusNotifierItem")]
impl StatusNotifierItem {
    #[zbus(property)]
    fn category(&self) -> &'static str {
        "Hardware"
    }

    #[zbus(property)]
    fn id(&self) -> &'static str {
        "debuds"
    }

    #[zbus(property)]
    fn title(&self) -> &'static str {
        "Redmi Buds 6 Play"
    }

    #[zbus(property)]
    fn status(&self) -> String {
        self.shared
            .lock()
            .map(|s| s.status.clone())
            .unwrap_or_else(|_| "Passive".to_string())
    }

    #[zbus(property)]
    fn item_is_menu(&self) -> bool {
        false
    }

    #[zbus(property)]
    fn menu(&self) -> OwnedObjectPath {
        OwnedObjectPath::try_from("/MenuBar").expect("valid menu path")
    }

    #[zbus(property)]
    fn icon_pixmap(&self) -> Vec<(i32, i32, Vec<u8>)> {
        let bytes = self
            .shared
            .lock()
            .map(|s| s.icon_argb.clone())
            .unwrap_or_default();
        vec![(TRAY_ICON_SIZE as i32, TRAY_ICON_SIZE as i32, bytes)]
    }

    #[zbus(property)]
    fn tool_tip(&self) -> (String, Vec<(i32, i32, Vec<u8>)>, String, String) {
        let tip = self
            .shared
            .lock()
            .map(|s| s.tooltip.clone())
            .unwrap_or_else(|_| "Redmi Buds 6 Play".to_string());
        (
            String::new(),
            Vec::new(),
            "Redmi Buds 6 Play".to_string(),
            tip,
        )
    }

    fn activate(&self, x: i32, y: i32) {
        (self.callbacks.on_left_click)((x, y, 24, 24));
    }

    #[zbus(signal)]
    async fn new_status(emitter: &SignalEmitter<'_>, status: &str) -> zbus::Result<()>;

    #[zbus(signal)]
    async fn new_tool_tip(emitter: &SignalEmitter<'_>) -> zbus::Result<()>;

    #[zbus(signal)]
    async fn new_icon(emitter: &SignalEmitter<'_>) -> zbus::Result<()>;
}

struct DbusMenu {
    callbacks: Arc<TrayCallbacks>,
}

#[interface(name = "com.canonical.dbusmenu")]
impl DbusMenu {
    #[zbus(property)]
    fn version(&self) -> u32 {
        3
    }

    #[zbus(property)]
    fn status(&self) -> &'static str {
        "normal"
    }

    fn get_layout(
        &self,
        _parent_id: i32,
        _recursion_depth: i32,
        _property_names: Vec<String>,
    ) -> (
        u32,
        (i32, HashMap<String, Value<'static>>, Vec<Value<'static>>),
    ) {
        let open_item = make_menu_item(1, "Open Debuds");
        let quit_item = make_menu_item(2, "Quit");
        let mut root_props = HashMap::new();
        root_props.insert("children-display".to_string(), Value::from("submenu"));
        (1, (0, root_props, vec![open_item, quit_item]))
    }

    fn event(&self, id: i32, event_id: &str, _data: Value<'_>, _timestamp: u32) {
        if event_id == "clicked" {
            match id {
                1 => (self.callbacks.on_open_main)(),
                2 => (self.callbacks.on_quit)(),
                _ => {}
            }
        }
    }
}

fn make_menu_item(id: i32, label: &'static str) -> Value<'static> {
    let mut props: HashMap<String, Value<'static>> = HashMap::new();
    props.insert("label".to_string(), Value::from(label));
    props.insert("enabled".to_string(), Value::from(true));
    props.insert("visible".to_string(), Value::from(true));
    let children: Vec<Value<'static>> = Vec::new();
    Value::from((id, props, children))
}

pub struct LinuxTray {
    shared: Arc<Mutex<SharedTrayState>>,
    conn: Mutex<Option<zbus::Connection>>,
}

impl LinuxTray {
    pub async fn start(callbacks: TrayCallbacks) -> Arc<Self> {
        let rgba = render_tray_icon_rgba(false);
        let shared = Arc::new(Mutex::new(SharedTrayState {
            status: "Passive".to_string(),
            tooltip: "Redmi Buds 6 Play".to_string(),
            icon_argb: rgba_to_argb_be(&rgba),
            visible: false,
            registered: false,
        }));

        let cb = Arc::new(callbacks);
        let sni = StatusNotifierItem {
            shared: shared.clone(),
            callbacks: cb.clone(),
        };
        let menu = DbusMenu { callbacks: cb };

        let conn = zbus::connection::Builder::session()
            .ok()
            .and_then(|b| b.serve_at("/StatusNotifierItem", sni).ok())
            .and_then(|b| b.serve_at("/MenuBar", menu).ok());

        let built = match conn {
            Some(builder) => builder.build().await.ok(),
            None => None,
        };

        Arc::new(Self {
            shared,
            conn: Mutex::new(built),
        })
    }

    pub fn on_state(self: &Arc<Self>, state: &AppStateSnapshot) {
        let (should_show, need_register) = {
            let mut guard = match self.shared.lock() {
                Ok(g) => g,
                Err(poisoned) => poisoned.into_inner(),
            };
            let show = match state.device.status {
                ConnectionStatus::Connected => true,
                ConnectionStatus::Disconnected => false,
                ConnectionStatus::Connecting => guard.visible,
            };
            let register = show && !guard.registered;
            if register {
                guard.registered = true;
            }
            guard.visible = show;
            guard.status = if show {
                "Active".to_string()
            } else {
                "Passive".to_string()
            };
            if show {
                guard.tooltip = format_tray_tooltip(&state.device);
            }
            let light_panel = !state.resolved_dark();
            guard.icon_argb = rgba_to_argb_be(&render_tray_icon_rgba(light_panel));
            (show, register)
        };

        let conn = self.conn.lock().ok().and_then(|g| g.clone());
        if let Some(conn) = conn {
            tokio::spawn(async move {
                if need_register && let Some(unique) = conn.unique_name() {
                    let _ = conn
                        .call_method(
                            Some("org.kde.StatusNotifierWatcher"),
                            "/StatusNotifierWatcher",
                            Some("org.kde.StatusNotifierWatcher"),
                            "RegisterStatusNotifierItem",
                            &(unique.as_str(),),
                        )
                        .await;
                }
                if let Ok(iface_ref) = conn
                    .object_server()
                    .interface::<_, StatusNotifierItem>("/StatusNotifierItem")
                    .await
                {
                    let emitter = iface_ref.signal_emitter();
                    let status = if should_show { "Active" } else { "Passive" };
                    let _ = StatusNotifierItem::new_status(emitter, status).await;
                    let _ = StatusNotifierItem::new_tool_tip(emitter).await;
                    let _ = StatusNotifierItem::new_icon(emitter).await;
                }
            });
        }
    }

    pub fn shutdown_sync(&self) {
        if let Ok(mut guard) = self.conn.lock() {
            *guard = None;
        }
    }
}

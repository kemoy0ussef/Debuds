use std::fmt;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::model::{AppStateSnapshot, ThemeMode};

pub const MAX_IPC_LINE_BYTES: usize = 65_536;
pub const WINDOWS_PIPE_NAME: &str = r"\\.\pipe\debuds-daemon-v1";

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum UiRole {
    Main,
    Popup,
    #[default]
    Observer,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClientMessage {
    pub id: u64,
    pub request: ClientRequest,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum ClientRequest {
    Subscribe {
        #[serde(default)]
        role: UiRole,
    },
    SetLowLatency {
        enabled: bool,
    },
    SetAutoLowLatency {
        enabled: bool,
    },
    SetLaunchAtLogin {
        enabled: bool,
    },
    SetTheme {
        mode: ThemeMode,
    },
    RetryConnection,
    FocusOrOpenMain,
    OpenMainWindow,
    QuitDaemon,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", content = "payload", rename_all = "camelCase")]
pub enum ServerMessage {
    State(AppStateSnapshot),
    CommandResult {
        id: u64,
        ok: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        error: Option<String>,
    },
    FocusMainWindow,
    DismissPopup,
    Shutdown,
}

#[derive(Debug)]
pub enum IpcCodecError {
    TooLarge { len: usize, max: usize },
    Json(serde_json::Error),
}

impl fmt::Display for IpcCodecError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooLarge { len, max } => {
                write!(f, "IPC line too large: {len} bytes (max {max})")
            }
            Self::Json(err) => write!(f, "IPC JSON error: {err}"),
        }
    }
}

impl std::error::Error for IpcCodecError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::TooLarge { .. } => None,
            Self::Json(err) => Some(err),
        }
    }
}

impl From<serde_json::Error> for IpcCodecError {
    fn from(value: serde_json::Error) -> Self {
        Self::Json(value)
    }
}

pub fn encode_message<T: Serialize>(msg: &T) -> Result<String, serde_json::Error> {
    let mut json = serde_json::to_string(msg)?;
    json.push('\n');
    Ok(json)
}

pub fn decode_message<T: for<'de> Deserialize<'de>>(line: &str) -> Result<T, IpcCodecError> {
    if line.len() > MAX_IPC_LINE_BYTES {
        return Err(IpcCodecError::TooLarge {
            len: line.len(),
            max: MAX_IPC_LINE_BYTES,
        });
    }
    let trimmed = line.trim_end_matches(['\r', '\n']);
    Ok(serde_json::from_str(trimmed)?)
}

pub fn windows_pipe_name() -> &'static str {
    WINDOWS_PIPE_NAME
}

pub fn unix_socket_path() -> PathBuf {
    if let Some(dir) = std::env::var_os("XDG_RUNTIME_DIR")
        && !dir.is_empty()
    {
        return PathBuf::from(dir).join("debuds-daemon-v1.sock");
    }
    #[cfg(unix)]
    {
        unsafe extern "C" {
            fn geteuid() -> u32;
        }
        let uid = unsafe { geteuid() };
        PathBuf::from(format!("/tmp/debuds-daemon-v1-{uid}.sock"))
    }
    #[cfg(not(unix))]
    {
        PathBuf::from("/tmp/debuds-daemon-v1.sock")
    }
}

pub fn default_ipc_endpoint() -> String {
    #[cfg(target_os = "windows")]
    {
        windows_pipe_name().to_string()
    }

    #[cfg(not(target_os = "windows"))]
    {
        unix_socket_path().to_string_lossy().into_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{ConnectionStatus, DeviceSnapshot, EarbudBattery};

    #[test]
    fn roundtrips_client_messages_as_ndjson() {
        let requests = [
            ClientRequest::Subscribe { role: UiRole::Main },
            ClientRequest::Subscribe {
                role: UiRole::Popup,
            },
            ClientRequest::Subscribe {
                role: UiRole::Observer,
            },
            ClientRequest::SetLowLatency { enabled: true },
            ClientRequest::SetAutoLowLatency { enabled: false },
            ClientRequest::SetLaunchAtLogin { enabled: true },
            ClientRequest::SetTheme {
                mode: ThemeMode::Dark,
            },
            ClientRequest::RetryConnection,
            ClientRequest::FocusOrOpenMain,
            ClientRequest::OpenMainWindow,
            ClientRequest::QuitDaemon,
        ];

        for (idx, req) in requests.into_iter().enumerate() {
            let msg = ClientMessage {
                id: idx as u64 + 1,
                request: req,
            };
            let encoded = encode_message(&msg).expect("encode client message");
            assert!(encoded.ends_with('\n'));
            assert_eq!(encoded.matches('\n').count(), 1);
            let decoded: ClientMessage = decode_message(&encoded).expect("decode client message");
            assert_eq!(decoded, msg);
        }

        // Subscribe without explicit role defaults to Observer
        let default_role: ClientMessage =
            decode_message(r#"{"id":99,"request":{"type":"subscribe"}}"#).expect("default role");
        assert_eq!(
            default_role.request,
            ClientRequest::Subscribe {
                role: UiRole::Observer
            }
        );
    }

    #[test]
    fn roundtrips_server_messages_as_ndjson() {
        let mut device = DeviceSnapshot::initial(None);
        device.status = ConnectionStatus::Connected;
        device.reason = None;
        device.left = Some(EarbudBattery {
            percentage: 88,
            is_charging: true,
        });

        let messages = [
            ServerMessage::State(AppStateSnapshot {
                device,
                auto_low_latency: true,
                launch_at_login: true,
                theme: ThemeMode::Light,
                system_dark: true,
            }),
            ServerMessage::CommandResult {
                id: 7,
                ok: true,
                error: None,
            },
            ServerMessage::CommandResult {
                id: 8,
                ok: false,
                error: Some("Earbuds are disconnected".to_string()),
            },
            ServerMessage::FocusMainWindow,
            ServerMessage::DismissPopup,
            ServerMessage::Shutdown,
        ];

        for msg in messages {
            let encoded = encode_message(&msg).expect("encode server message");
            assert!(encoded.ends_with('\n'));
            let decoded: ServerMessage = decode_message(&encoded).expect("decode server message");
            assert_eq!(decoded, msg);
        }
    }

    #[test]
    fn rejects_oversized_ipc_lines() {
        let oversized = "a".repeat(MAX_IPC_LINE_BYTES + 1);
        let err = decode_message::<ClientMessage>(&oversized).expect_err("must reject");
        assert!(matches!(
            err,
            IpcCodecError::TooLarge {
                len,
                max: MAX_IPC_LINE_BYTES
            } if len == MAX_IPC_LINE_BYTES + 1
        ));
    }

    #[test]
    fn endpoint_helpers_return_expected_formats() {
        assert_eq!(windows_pipe_name(), r"\\.\pipe\debuds-daemon-v1");
        let sock = unix_socket_path();
        let file_name = sock.file_name().and_then(|n| n.to_str()).unwrap_or("");
        assert!(
            file_name.starts_with("debuds-daemon-v1") && file_name.ends_with(".sock"),
            "unexpected unix socket filename: {file_name}"
        );
        assert!(!default_ipc_endpoint().is_empty());
    }
}

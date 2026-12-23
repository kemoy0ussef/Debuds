use serde::{Deserialize, Serialize};

use crate::storage::StoredCaseBattery;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ConnectionStatus {
    Connected,
    Connecting,
    Disconnected,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DisconnectedReason {
    Waiting,
    NotPaired,
    PermissionRequired,
    BluetoothOff,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ThemeMode {
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EarbudBattery {
    pub percentage: u8,
    pub is_charging: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CaseBattery {
    pub percentage: Option<u8>,
    pub is_charging: bool,
    pub is_live: bool,
    pub last_updated_at: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LowLatencyState {
    pub enabled: Option<bool>,
    pub pending: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceSnapshot {
    pub status: ConnectionStatus,
    pub reason: Option<DisconnectedReason>,
    pub left: Option<EarbudBattery>,
    pub right: Option<EarbudBattery>,
    #[serde(rename = "case")]
    pub case_battery: CaseBattery,
    pub low_latency: LowLatencyState,
}

impl DeviceSnapshot {
    pub fn initial(last_case: Option<StoredCaseBattery>) -> Self {
        Self {
            status: ConnectionStatus::Disconnected,
            reason: Some(DisconnectedReason::Waiting),
            left: None,
            right: None,
            case_battery: CaseBattery {
                percentage: last_case.map(|c| c.percentage),
                is_charging: false,
                is_live: false,
                last_updated_at: last_case.and_then(|c| c.updated_at),
            },
            low_latency: LowLatencyState {
                enabled: None,
                pending: false,
            },
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppStateSnapshot {
    pub device: DeviceSnapshot,
    pub auto_low_latency: bool,
    #[serde(default)]
    pub launch_at_login: bool,
    pub theme: ThemeMode,
    pub system_dark: bool,
}

impl AppStateSnapshot {
    pub fn resolved_dark(&self) -> bool {
        match self.theme {
            ThemeMode::System => self.system_dark,
            ThemeMode::Light => false,
            ThemeMode::Dark => true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolved_dark_honors_theme_override_and_system_fallback() {
        let base = AppStateSnapshot {
            device: DeviceSnapshot::initial(None),
            auto_low_latency: false,
            launch_at_login: false,
            theme: ThemeMode::System,
            system_dark: true,
        };
        assert!(base.resolved_dark());

        let system_light = AppStateSnapshot {
            system_dark: false,
            ..base.clone()
        };
        assert!(!system_light.resolved_dark());

        let forced_light = AppStateSnapshot {
            theme: ThemeMode::Light,
            system_dark: true,
            ..base.clone()
        };
        assert!(!forced_light.resolved_dark());

        let forced_dark = AppStateSnapshot {
            theme: ThemeMode::Dark,
            system_dark: false,
            ..base
        };
        assert!(forced_dark.resolved_dark());
    }
}

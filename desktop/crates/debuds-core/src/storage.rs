use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::model::ThemeMode;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StoredCaseBattery {
    pub percentage: u8,
    pub updated_at: Option<u64>,
}

#[derive(Debug, Serialize, Deserialize)]
struct PersistedTelemetry {
    last_case_percentage: u8,
    #[serde(default)]
    last_case_updated_at: Option<u64>,
}

#[derive(Debug, Clone)]
pub struct CaseBatteryStore {
    path: PathBuf,
}

impl CaseBatteryStore {
    pub fn new(app_data_dir: PathBuf) -> Self {
        Self {
            path: app_data_dir.join("case_battery.json"),
        }
    }

    pub fn load(&self) -> Option<StoredCaseBattery> {
        let raw = fs::read_to_string(&self.path).ok()?;
        let parsed: PersistedTelemetry = serde_json::from_str(&raw).ok()?;
        if parsed.last_case_percentage <= 100 {
            Some(StoredCaseBattery {
                percentage: parsed.last_case_percentage,
                updated_at: parsed.last_case_updated_at,
            })
        } else {
            None
        }
    }

    pub fn save(&self, percentage: u8, updated_at: Option<u64>) -> std::io::Result<()> {
        if percentage > 100 {
            return Ok(());
        }
        let payload = serde_json::to_string(&PersistedTelemetry {
            last_case_percentage: percentage,
            last_case_updated_at: updated_at,
        })
        .map_err(std::io::Error::other)?;

        atomic_write(&self.path, &payload)
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoredPreferences {
    #[serde(default)]
    pub auto_low_latency: bool,
    #[serde(default)]
    pub autostart_initialized: bool,
    #[serde(default)]
    pub theme: ThemeMode,
}

#[derive(Debug, Clone)]
pub struct AppPreferencesStore {
    path: PathBuf,
}

impl AppPreferencesStore {
    pub fn new(app_data_dir: PathBuf) -> Self {
        Self {
            path: app_data_dir.join("preferences.json"),
        }
    }

    pub fn load(&self) -> StoredPreferences {
        fs::read_to_string(&self.path)
            .ok()
            .and_then(|raw| serde_json::from_str::<StoredPreferences>(&raw).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, prefs: StoredPreferences) -> std::io::Result<()> {
        let payload = serde_json::to_string(&prefs).map_err(std::io::Error::other)?;
        atomic_write(&self.path, &payload)
    }
}

fn atomic_write(path: &Path, payload: &str) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let tmp_path = path.with_extension("json.tmp");
    fs::write(&tmp_path, payload)?;
    match fs::rename(&tmp_path, path) {
        Ok(()) => Ok(()),
        Err(err) => {
            if cfg!(target_os = "windows") && path.exists() {
                let _ = fs::remove_file(path);
                if fs::rename(&tmp_path, path).is_ok() {
                    return Ok(());
                }
            }
            let _ = fs::remove_file(&tmp_path);
            Err(err)
        }
    }
}

pub fn resolve_app_data_dir() -> PathBuf {
    #[cfg(target_os = "windows")]
    {
        if let Some(dir) = non_empty_env_path("APPDATA") {
            return dir.join("Debuds");
        }
        if let Some(dir) = non_empty_env_path("LOCALAPPDATA") {
            return dir.join("Debuds");
        }
        std::env::temp_dir().join("Debuds")
    }

    #[cfg(not(target_os = "windows"))]
    {
        if let Some(dir) = non_empty_env_path("XDG_CONFIG_HOME") {
            return dir.join("debuds");
        }
        if let Some(home) = non_empty_env_path("HOME") {
            return home.join(".config").join("debuds");
        }
        std::env::temp_dir().join("debuds")
    }
}

fn non_empty_env_path(key: &str) -> Option<PathBuf> {
    let val = std::env::var_os(key)?;
    if val.is_empty() {
        None
    } else {
        Some(PathBuf::from(val))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unique_test_dir(label: &str) -> PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        std::env::temp_dir().join(format!("debuds_{label}_{}_{nanos}", std::process::id()))
    }

    #[test]
    fn persists_and_overwrites_case_percentage() {
        let dir = unique_test_dir("case_storage");
        let _ = fs::remove_dir_all(&dir);
        let store = CaseBatteryStore::new(dir.clone());

        assert_eq!(store.load(), None);
        store.save(72, Some(1_700_000_100)).expect("save 72");
        assert_eq!(
            store.load(),
            Some(StoredCaseBattery {
                percentage: 72,
                updated_at: Some(1_700_000_100),
            })
        );

        store.save(95, Some(1_700_000_500)).expect("overwrite 95");
        assert_eq!(
            store.load(),
            Some(StoredCaseBattery {
                percentage: 95,
                updated_at: Some(1_700_000_500),
            })
        );

        // Out-of-range percentage is ignored
        store.save(105, Some(1_700_000_900)).expect("ignore >100");
        assert_eq!(
            store.load(),
            Some(StoredCaseBattery {
                percentage: 95,
                updated_at: Some(1_700_000_500),
            })
        );

        // Legacy JSON without last_case_updated_at still loads cleanly
        fs::write(
            dir.join("case_battery.json"),
            r#"{"last_case_percentage":64}"#,
        )
        .expect("write legacy json");
        assert_eq!(
            store.load(),
            Some(StoredCaseBattery {
                percentage: 64,
                updated_at: None,
            })
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn persists_and_recovers_preferences_with_theme_backwards_compat() {
        let dir = unique_test_dir("prefs_storage");
        let _ = fs::remove_dir_all(&dir);
        let store = AppPreferencesStore::new(dir.clone());

        assert_eq!(store.load(), StoredPreferences::default());

        let updated = StoredPreferences {
            auto_low_latency: true,
            autostart_initialized: true,
            theme: ThemeMode::Dark,
        };
        store.save(updated).expect("save prefs");
        assert_eq!(store.load(), updated);

        // Legacy preferences.json without `theme` field defaults to ThemeMode::System
        fs::write(
            dir.join("preferences.json"),
            r#"{"auto_low_latency":true,"autostart_initialized":false}"#,
        )
        .expect("write legacy prefs");
        assert_eq!(
            store.load(),
            StoredPreferences {
                auto_low_latency: true,
                autostart_initialized: false,
                theme: ThemeMode::System,
            }
        );

        // Corrupt JSON falls back to default
        fs::write(dir.join("preferences.json"), "{corrupt").expect("write corrupt");
        assert_eq!(store.load(), StoredPreferences::default());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn resolve_app_data_dir_returns_non_empty_debuds_path() {
        let dir = resolve_app_data_dir();
        let file_name = dir.file_name().and_then(|n| n.to_str()).expect("dir name");
        assert!(file_name.eq_ignore_ascii_case("debuds"));
    }
}

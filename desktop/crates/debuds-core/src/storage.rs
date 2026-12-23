use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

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
    pub launch_at_login: bool,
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

static TMP_COUNTER: AtomicU64 = AtomicU64::new(0);

fn unique_tmp_path(path: &Path) -> PathBuf {
    let seq = TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let pid = std::process::id();
    let base = path.file_name().and_then(|n| n.to_str()).unwrap_or("file");
    let tmp_name = format!(".{base}.{pid}.{seq}.tmp");
    match path.parent() {
        Some(parent) => parent.join(tmp_name),
        None => PathBuf::from(tmp_name),
    }
}

#[cfg(target_os = "windows")]
fn replace_file(src: &Path, dst: &Path) -> std::io::Result<()> {
    use std::os::windows::ffi::OsStrExt;

    const MOVEFILE_REPLACE_EXISTING: u32 = 0x1;
    const MOVEFILE_WRITE_THROUGH: u32 = 0x8;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn MoveFileExW(
            lp_existing_file_name: *const u16,
            lp_new_file_name: *const u16,
            dw_flags: u32,
        ) -> i32;
    }

    let src_wide: Vec<u16> = src.as_os_str().encode_wide().chain(Some(0)).collect();
    let dst_wide: Vec<u16> = dst.as_os_str().encode_wide().chain(Some(0)).collect();

    let ok = unsafe {
        MoveFileExW(
            src_wide.as_ptr(),
            dst_wide.as_ptr(),
            MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
        )
    };
    if ok != 0 {
        Ok(())
    } else {
        Err(std::io::Error::last_os_error())
    }
}

#[cfg(not(target_os = "windows"))]
fn replace_file(src: &Path, dst: &Path) -> std::io::Result<()> {
    fs::rename(src, dst)
}

fn atomic_write(path: &Path, payload: &str) -> std::io::Result<()> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)?;
    }
    let tmp_path = unique_tmp_path(path);
    if let Err(err) = fs::write(&tmp_path, payload) {
        let _ = fs::remove_file(&tmp_path);
        return Err(err);
    }
    if let Err(err) = replace_file(&tmp_path, path) {
        let _ = fs::remove_file(&tmp_path);
        return Err(err);
    }
    Ok(())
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
            launch_at_login: true,
            theme: ThemeMode::Dark,
        };
        store.save(updated).expect("save prefs");
        assert_eq!(store.load(), updated);

        // Legacy preferences.json without `theme` or `launch_at_login` defaults cleanly
        fs::write(
            dir.join("preferences.json"),
            r#"{"auto_low_latency":true,"autostart_initialized":true}"#,
        )
        .expect("write legacy prefs");
        assert_eq!(
            store.load(),
            StoredPreferences {
                auto_low_latency: true,
                launch_at_login: false,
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

    #[test]
    fn atomic_write_overwrites_cleanly_without_leaving_temp_files() {
        let dir = unique_test_dir("atomic_overwrite");
        let _ = fs::remove_dir_all(&dir);
        let target = dir.join("state.json");

        atomic_write(&target, r#"{"v":1}"#).expect("initial write");
        assert_eq!(fs::read_to_string(&target).expect("read v1"), r#"{"v":1}"#);

        atomic_write(&target, r#"{"v":2}"#).expect("overwrite write");
        assert_eq!(fs::read_to_string(&target).expect("read v2"), r#"{"v":2}"#);

        let entries: Vec<_> = fs::read_dir(&dir)
            .expect("read dir")
            .filter_map(|e| e.ok())
            .collect();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].file_name(), "state.json");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn atomic_write_failure_preserves_target_and_cleans_up_temp() {
        let dir = unique_test_dir("atomic_fail_dir");
        let _ = fs::remove_dir_all(&dir);
        let target_dir = dir.join("target.json");
        fs::create_dir_all(&target_dir).expect("create target dir");
        let sentinel = target_dir.join("keep.txt");
        fs::write(&sentinel, "intact").expect("write sentinel");

        let res = atomic_write(&target_dir, "replacement");
        assert!(res.is_err(), "replacing a directory must fail");
        assert_eq!(
            fs::read_to_string(&sentinel).expect("sentinel intact"),
            "intact"
        );

        let entries: Vec<_> = fs::read_dir(&dir)
            .expect("read parent dir")
            .filter_map(|e| e.ok())
            .collect();
        assert_eq!(entries.len(), 1, "temp file must be cleaned up on failure");
        assert_eq!(entries[0].file_name(), "target.json");

        #[cfg(target_os = "windows")]
        {
            let ro_target = dir.join("readonly.json");
            fs::write(&ro_target, "original").expect("write readonly target");
            let mut perms = fs::metadata(&ro_target).expect("metadata").permissions();
            perms.set_readonly(true);
            fs::set_permissions(&ro_target, perms).expect("set readonly");

            let ro_res = atomic_write(&ro_target, "overwrite");
            assert!(
                ro_res.is_err(),
                "replacing a read-only file on Windows must fail"
            );
            assert_eq!(
                fs::read_to_string(&ro_target).expect("original preserved"),
                "original"
            );

            let remaining: Vec<_> = fs::read_dir(&dir)
                .expect("read parent dir")
                .filter_map(|e| e.ok())
                .map(|e| e.file_name())
                .collect();
            assert_eq!(remaining.len(), 2, "no temp files should remain");

            let mut clear_perms = fs::metadata(&ro_target).expect("metadata").permissions();
            #[allow(clippy::permissions_set_readonly_false)]
            clear_perms.set_readonly(false);
            let _ = fs::set_permissions(&ro_target, clear_perms);
        }

        let _ = fs::remove_dir_all(&dir);
    }
}

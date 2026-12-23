use std::path::Path;

use debuds_core::storage::AppPreferencesStore;

#[allow(dead_code)]
pub fn format_windows_run_command(exe_path: &str) -> String {
    format!("\"{exe_path}\" --background")
}

#[allow(dead_code)]
pub fn format_linux_autostart_desktop(exe_path: &str) -> String {
    format!(
        "[Desktop Entry]\n\
         Type=Application\n\
         Version=1.0\n\
         Name=Debuds\n\
         Comment=Redmi Buds 6 Play battery and low-latency companion\n\
         Exec=\"{exe_path}\" --background\n\
         Terminal=false\n\
         X-GNOME-Autostart-enabled=true\n"
    )
}

pub fn ensure_autostart_registered_once(app_data_dir: &Path) {
    let store = AppPreferencesStore::new(app_data_dir.to_path_buf());
    let mut prefs = store.load();
    if prefs.autostart_initialized {
        return;
    }

    let Ok(exe_path) = std::env::current_exe() else {
        return;
    };
    let Some(exe_str) = exe_path.to_str() else {
        return;
    };

    if register_platform_autostart(exe_str).is_ok() {
        prefs.autostart_initialized = true;
        let _ = store.save(prefs);
    }
}

#[cfg(target_os = "windows")]
fn register_platform_autostart(exe_path: &str) -> Result<(), ()> {
    use windows::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE, REG_SZ, RegCloseKey, RegOpenKeyExW, RegSetValueExW,
    };
    use windows::core::w;

    let cmd = format_windows_run_command(exe_path);
    let mut wide: Vec<u16> = cmd.encode_utf16().collect();
    wide.push(0);
    let byte_slice =
        unsafe { std::slice::from_raw_parts(wide.as_ptr().cast::<u8>(), wide.len() * 2) };

    let mut hkey = HKEY::default();
    let open_res = unsafe {
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            w!(r"Software\Microsoft\Windows\CurrentVersion\Run"),
            Some(0),
            KEY_SET_VALUE,
            &mut hkey,
        )
    };
    if open_res.is_err() {
        return Err(());
    }

    let set_res = unsafe { RegSetValueExW(hkey, w!("Debuds"), Some(0), REG_SZ, Some(byte_slice)) };
    let _ = unsafe { RegCloseKey(hkey) };
    if set_res.is_ok() { Ok(()) } else { Err(()) }
}

#[cfg(target_os = "linux")]
fn register_platform_autostart(exe_path: &str) -> Result<(), ()> {
    let config_dir = std::env::var_os("XDG_CONFIG_HOME")
        .filter(|v| !v.is_empty())
        .map(std::path::PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME")
                .filter(|v| !v.is_empty())
                .map(|h| std::path::PathBuf::from(h).join(".config"))
        })
        .ok_or(())?;

    let autostart_dir = config_dir.join("autostart");
    std::fs::create_dir_all(&autostart_dir).map_err(|_| ())?;
    let desktop_path = autostart_dir.join("debuds.desktop");
    let contents = format_linux_autostart_desktop(exe_path);
    std::fs::write(desktop_path, contents).map_err(|_| ())
}

#[cfg(not(any(target_os = "windows", target_os = "linux")))]
fn register_platform_autostart(_exe_path: &str) -> Result<(), ()> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_windows_run_command_with_quotes_and_background_flag() {
        assert_eq!(
            format_windows_run_command(r"C:\Program Files\Debuds\debuds-daemon.exe"),
            r#""C:\Program Files\Debuds\debuds-daemon.exe" --background"#
        );
    }

    #[test]
    fn formats_linux_autostart_desktop_entry() {
        let entry = format_linux_autostart_desktop("/usr/local/bin/debuds-daemon");
        assert!(entry.contains("[Desktop Entry]"));
        assert!(entry.contains("Name=Debuds"));
        assert!(entry.contains("Exec=\"/usr/local/bin/debuds-daemon\" --background"));
        assert!(entry.contains("Terminal=false"));
        assert!(entry.contains("X-GNOME-Autostart-enabled=true"));
    }
}

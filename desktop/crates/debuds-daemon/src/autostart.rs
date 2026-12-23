#[cfg(any(target_os = "windows", test))]
pub fn format_windows_run_command(exe_path: &str) -> String {
    format!("\"{exe_path}\" --background")
}

#[cfg(any(target_os = "linux", test))]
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

pub fn sync_autostart(enabled: bool) -> Result<(), String> {
    if enabled {
        let exe_path = std::env::current_exe()
            .map_err(|err| format!("Failed to resolve executable path: {err}"))?;
        let exe_str = exe_path
            .to_str()
            .ok_or_else(|| "Executable path is not valid UTF-8".to_string())?;
        register_platform_autostart(exe_str)
    } else {
        unregister_platform_autostart()
    }
}

#[cfg(target_os = "windows")]
fn register_platform_autostart(exe_path: &str) -> Result<(), String> {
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
        return Err(format!("Failed to open Run registry key: {open_res:?}"));
    }

    let set_res = unsafe { RegSetValueExW(hkey, w!("Debuds"), Some(0), REG_SZ, Some(byte_slice)) };
    let _ = unsafe { RegCloseKey(hkey) };
    if set_res.is_ok() {
        Ok(())
    } else {
        Err(format!("Failed to write Run registry value: {set_res:?}"))
    }
}

#[cfg(target_os = "windows")]
fn unregister_platform_autostart() -> Result<(), String> {
    use windows::Win32::Foundation::ERROR_FILE_NOT_FOUND;
    use windows::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE, RegCloseKey, RegDeleteValueW, RegOpenKeyExW,
    };
    use windows::core::w;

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
    if open_res == ERROR_FILE_NOT_FOUND {
        return Ok(());
    }
    if open_res.is_err() {
        return Err(format!("Failed to open Run registry key: {open_res:?}"));
    }

    let del_res = unsafe { RegDeleteValueW(hkey, w!("Debuds")) };
    let _ = unsafe { RegCloseKey(hkey) };
    if del_res.is_ok() || del_res == ERROR_FILE_NOT_FOUND {
        Ok(())
    } else {
        Err(format!("Failed to delete Run registry value: {del_res:?}"))
    }
}

#[cfg(target_os = "linux")]
fn linux_autostart_desktop_path() -> Result<std::path::PathBuf, String> {
    let config_dir = std::env::var_os("XDG_CONFIG_HOME")
        .filter(|v| !v.is_empty())
        .map(std::path::PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME")
                .filter(|v| !v.is_empty())
                .map(|h| std::path::PathBuf::from(h).join(".config"))
        })
        .ok_or_else(|| "Unable to resolve XDG config directory".to_string())?;
    Ok(config_dir.join("autostart").join("debuds.desktop"))
}

#[cfg(target_os = "linux")]
fn register_platform_autostart(exe_path: &str) -> Result<(), String> {
    let desktop_path = linux_autostart_desktop_path()?;
    if let Some(parent) = desktop_path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|err| format!("Failed to create autostart directory: {err}"))?;
    }
    let contents = format_linux_autostart_desktop(exe_path);
    std::fs::write(&desktop_path, contents)
        .map_err(|err| format!("Failed to write autostart entry: {err}"))
}

#[cfg(target_os = "linux")]
fn unregister_platform_autostart() -> Result<(), String> {
    let desktop_path = linux_autostart_desktop_path()?;
    match std::fs::remove_file(&desktop_path) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(format!("Failed to remove autostart entry: {err}")),
    }
}

#[cfg(not(any(target_os = "windows", target_os = "linux")))]
fn register_platform_autostart(_exe_path: &str) -> Result<(), String> {
    Ok(())
}

#[cfg(not(any(target_os = "windows", target_os = "linux")))]
fn unregister_platform_autostart() -> Result<(), String> {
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

use std::path::PathBuf;
use std::process::{Command, Stdio};

fn ui_binary_name() -> &'static str {
    if cfg!(target_os = "windows") {
        "debuds-ui.exe"
    } else {
        "debuds-ui"
    }
}

pub fn resolve_ui_binary() -> PathBuf {
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        let sibling = dir.join(ui_binary_name());
        if sibling.is_file() {
            return sibling;
        }
    }
    PathBuf::from(ui_binary_name())
}

pub fn spawn_ui_main() {
    let bin = resolve_ui_binary();
    let mut cmd = Command::new(&bin);
    configure_detached(&mut cmd);
    if let Err(err) = cmd.spawn() {
        debuds_core::logging::log_error(
            "launcher",
            &format!("failed to spawn UI main ({}): {err}", bin.display()),
        );
    }
}

pub fn spawn_ui_popup(anchor: Option<(i32, i32, i32, i32)>) {
    let bin = resolve_ui_binary();
    let mut cmd = Command::new(&bin);
    cmd.arg("--popup");
    if let Some((x, y, w, h)) = anchor {
        cmd.arg("--anchor").arg(format!("{x},{y},{w},{h}"));
    }
    configure_detached(&mut cmd);
    if let Err(err) = cmd.spawn() {
        debuds_core::logging::log_error(
            "launcher",
            &format!("failed to spawn UI popup ({}): {err}", bin.display()),
        );
    }
}

#[cfg(target_os = "windows")]
pub fn spawn_ui_menu(anchor: Option<(i32, i32, i32, i32)>) {
    let bin = resolve_ui_binary();
    let mut cmd = Command::new(&bin);
    cmd.arg("--menu");
    if let Some((x, y, w, h)) = anchor {
        cmd.arg("--anchor").arg(format!("{x},{y},{w},{h}"));
    }
    configure_detached(&mut cmd);
    if let Err(err) = cmd.spawn() {
        debuds_core::logging::log_error(
            "launcher",
            &format!("failed to spawn UI menu ({}): {err}", bin.display()),
        );
    }
}

fn configure_detached(cmd: &mut Command) {
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());

    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        const DETACHED_PROCESS: u32 = 0x0000_0008;
        cmd.creation_flags(CREATE_NO_WINDOW | DETACHED_PROCESS);
    }
}

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::Path;
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::storage::resolve_app_data_dir;

const MAX_LOG_BYTES: u64 = 256 * 1024;

static DEBUG_ENABLED: OnceLock<bool> = OnceLock::new();
static LOG_LOCK: Mutex<()> = Mutex::new(());

fn debug_enabled() -> bool {
    *DEBUG_ENABLED.get_or_init(|| std::env::var_os("DEBUDS_LOG").is_some_and(|v| v == "1"))
}

fn unix_timestamp_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn append_line_to(path: &Path, line: &str) {
    let _guard = match LOG_LOCK.lock() {
        Ok(g) => g,
        Err(poisoned) => poisoned.into_inner(),
    };
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        let _ = fs::create_dir_all(parent);
    }
    let truncate = fs::metadata(path)
        .map(|m| m.len() >= MAX_LOG_BYTES)
        .unwrap_or(false);
    let mut opts = OpenOptions::new();
    opts.create(true).write(true);
    if truncate {
        opts.truncate(true);
    } else {
        opts.append(true);
    }
    if let Ok(mut file) = opts.open(path) {
        let _ = file.write_all(line.as_bytes());
    }
}

fn write_record(level: &str, component: &str, msg: &str) {
    let line = format!(
        "[{}] [{level}] [{component}] {msg}\n",
        unix_timestamp_secs()
    );
    #[cfg(debug_assertions)]
    {
        eprint!("{line}");
    }
    let log_path = resolve_app_data_dir().join("debuds.log");
    append_line_to(&log_path, &line);
}

pub fn log_error(component: &str, msg: &str) {
    write_record("ERROR", component, msg);
}

pub fn log_debug(component: &str, msg: &str) {
    if debug_enabled() {
        write_record("DEBUG", component, msg);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn append_line_rolls_when_log_exceeds_max_bytes() {
        let dir = std::env::temp_dir().join(format!(
            "debuds_log_test_{}_{}",
            std::process::id(),
            unix_timestamp_secs()
        ));
        let _ = fs::remove_dir_all(&dir);
        let path = dir.join("debuds.log");

        fs::create_dir_all(&dir).expect("create dir");
        fs::write(&path, vec![b'x'; MAX_LOG_BYTES as usize + 16]).expect("seed oversized log");

        append_line_to(&path, "[0] [ERROR] [test] fresh\n");
        let content = fs::read_to_string(&path).expect("read rolled log");
        assert_eq!(content, "[0] [ERROR] [test] fresh\n");

        append_line_to(&path, "[1] [DEBUG] [test] second\n");
        let content = fs::read_to_string(&path).expect("read appended log");
        assert_eq!(
            content,
            "[0] [ERROR] [test] fresh\n[1] [DEBUG] [test] second\n"
        );

        let _ = fs::remove_dir_all(&dir);
    }
}

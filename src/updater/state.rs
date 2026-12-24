//! Persistent updater state under `%LOCALAPPDATA%\rs-launcher\update-state.json`
//! and cleanup for stale installer downloads in `%LOCALAPPDATA%\rs-launcher\updates\`.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// Minimum interval between automatic startup update checks (6 hours).
pub const AUTO_CHECK_INTERVAL_SECS: u64 = 6 * 3600;

pub fn updates_dir() -> PathBuf {
    crate::db::default_data_dir().join("updates")
}

pub fn state_path() -> PathBuf {
    crate::db::default_data_dir().join("update-state.json")
}

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

pub fn load_last_check_secs(path: &Path) -> u64 {
    let Ok(raw) = fs::read_to_string(path) else {
        return 0;
    };
    crate::updater::feed::extract_json_u64(&raw, "last_check_secs").unwrap_or(0)
}

pub fn save_last_check_secs(path: &Path, secs: u64) {
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let body = format!("{{\n  \"last_check_secs\": {secs}\n}}\n");
    let _ = fs::write(path, body);
}

pub fn should_auto_check(path: &Path) -> bool {
    let last = load_last_check_secs(path);
    unix_now().saturating_sub(last) >= AUTO_CHECK_INTERVAL_SECS
}

pub fn record_check_now(path: &Path) {
    save_last_check_secs(path, unix_now());
}

/// Removes leftover `.part` files and old installer `.exe` files older than `keep_file`.
pub fn cleanup_old_downloads(dir: &Path, keep_file: Option<&str>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let p = entry.path();
        let Some(name) = p.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if keep_file.is_some_and(|k| k == name) {
            continue;
        }
        if name.ends_with(".part")
            || (name.starts_with("rs-launcher-setup-") && name.ends_with(".exe"))
        {
            let _ = fs::remove_file(p);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn state_roundtrip_and_throttle() {
        let tmp = std::env::temp_dir().join(format!("rs_launcher_upd_state_{}.json", std::process::id()));
        let _ = fs::remove_file(&tmp);
        assert!(should_auto_check(&tmp));
        save_last_check_secs(&tmp, unix_now());
        assert!(!should_auto_check(&tmp));
        let _ = fs::remove_file(&tmp);
    }
}

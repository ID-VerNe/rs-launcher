//! Lightweight GitHub Releases auto-updater modeled after `abdm-rs`.

pub mod download;
pub mod feed;
pub mod state;
pub mod types;

pub use download::{download_and_verify, sha256_file};
pub use feed::{MANIFEST_URL, check_for_updates, parse_manifest, sanitize_asset_name};
pub use state::{
    AUTO_CHECK_INTERVAL_SECS, cleanup_old_downloads, record_check_now, should_auto_check,
    state_path, updates_dir,
};
pub use types::{UpdateInfo, UpdateStatus, Version, current_version, is_newer_version, parse_version};

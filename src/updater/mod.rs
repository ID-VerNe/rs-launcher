//! Lightweight GitHub Releases auto-updater modeled after `abdm-rs`.

pub mod download;
pub mod feed;
pub mod state;
pub mod types;
pub mod verify;

pub use download::{download_and_verify, sha256_file};
pub(crate) use feed::{CurlDownloadError, curl_download_to_file};
pub use feed::{
    MANIFEST_URL, check_for_updates, is_allowed_release_url, parse_manifest,
    parse_manifest_with_key, sanitize_asset_name, system_curl_path,
};
pub use state::{
    AUTO_CHECK_INTERVAL_SECS, cleanup_old_downloads, record_check_now, should_auto_check,
    state_path, updates_dir,
};
pub use types::{
    UpdateInfo, UpdateStatus, Version, current_version, is_newer_version, parse_version,
};
pub use verify::{RELEASE_SIGNING_PUBLIC_KEY, verify_ed25519, verify_manifest_signature};

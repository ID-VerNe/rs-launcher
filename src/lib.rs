//! Core library for `rs-launcher`, a lightweight pure-Win32 Windows desktop launcher and file
//! search utility.
//!
//! Pure logic modules (`model`, `db`, `search`, `theme`, `ui_state`, `updater`, `icon_pool`) are
//! kept decoupled from Win32 window handles so they remain deterministically unit-testable, while
//! `ui_paint` is conditionally compiled on Windows (`#[cfg(windows)]`).

pub mod db;
pub mod everything_mgr;
pub mod favicon;
pub mod icon_cache;
pub mod icon_pool;
pub mod model;
pub mod search;
pub mod theme;
#[cfg(windows)]
pub mod ui_paint;
pub mod ui_state;
pub mod updater;
pub mod win_shell;

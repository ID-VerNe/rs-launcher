//! Everything binary discovery, silent config initialization, optional embedded extraction,
//! and background startup management.

use std::env;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

#[cfg(windows)]
use std::os::windows::process::CommandExt;

use crate::search;
#[cfg(windows)]
use crate::win_shell::format::CREATE_NO_WINDOW;
use crate::win_shell::format::write_atomic;

/// Minimal portable `Everything.ini` written when no config file exists next to a bundled
/// `Everything.exe`. Keeps Everything running silently for IPC without update popups or a
/// duplicate tray icon.
const DEFAULT_EVERYTHING_INI: &str = r#"[Everything]
alpha_instance=0
run_in_background=1
run_as_admin=1
show_tray_icon=0
check_for_updates_on_startup=0
ipc=1
auto_include_fixed_volumes=1
auto_include_removable_volumes=0
create_usn_journal=1
show_window_on_startup=0
allow_multiple_instances=0
"#;

const DEFAULT_PLUGINS_INI: &str = "[IbEverythingExt.dll]\r\nenabled=1\r\n";

#[cfg(feature = "embed-everything")]
const EMBEDDED_EVERYTHING_EXE: &[u8] = include_bytes!("../vendor/everything/Everything.exe");
#[cfg(feature = "embed-everything")]
const EMBEDDED_EVERYTHING_LICENSE: &str = r#"Everything Copyright (C) 2018 David Carpenter

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
"#;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EverythingStatus {
    /// Everything IPC window is already active.
    Running,
    /// A bundled or installed binary was launched with `-startup`.
    Starting(PathBuf),
    /// A binary was found but failed to launch.
    StartFailed { path: PathBuf, error: String },
    /// No running instance and no binary found locally.
    NotInstalled,
}

/// Persistent directory for Everything's index database (`Everything.db`), decoupled from the
/// binary install directory so upgrades/reinstalls keep the cached index intact.
pub fn everything_db_dir() -> PathBuf {
    crate::db::default_data_dir().join("everything")
}

/// Full path to the persistent `Everything.db` file.
pub fn everything_db_path() -> PathBuf {
    everything_db_dir().join("Everything.db")
}

/// Default extraction directory when built with `--features embed-everything`.
pub fn embedded_everything_dir() -> PathBuf {
    everything_db_dir()
}

/// Returns candidate paths for `Everything.exe` in discovery priority order.
pub fn candidate_paths(exe_dir: Option<&Path>, appdata_dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Some(dir) = exe_dir {
        out.push(dir.join("Everything.exe"));
        out.push(dir.join("everything").join("Everything.exe"));
    }
    out.push(appdata_dir.join("Everything.exe"));
    for var in ["ProgramFiles", "ProgramFiles(x86)"] {
        if let Some(base) = env::var_os(var) {
            out.push(PathBuf::from(base).join("Everything").join("Everything.exe"));
        }
    }
    if let Some(local) = env::var_os("LOCALAPPDATA") {
        out.push(PathBuf::from(local).join("Everything").join("Everything.exe"));
    }
    out
}

/// Finds the highest-priority existing `Everything.exe` on disk.
pub fn find_everything_exe() -> Option<PathBuf> {
    let exe_dir = env::current_exe().ok().and_then(|p| p.parent().map(Path::to_path_buf));
    let appdata_dir = embedded_everything_dir();
    candidate_paths(exe_dir.as_deref(), &appdata_dir)
        .into_iter()
        .find(|p| p.is_file())
}

/// Writes a default silent `Everything.ini` (and `Plugins.ini` when `IbEverythingExt.dll` is
/// present) into `dir` if none exists yet.
pub fn ensure_everything_config(dir: &Path) -> io::Result<bool> {
    fs::create_dir_all(dir)?;
    let mut wrote = false;
    let ini_path = dir.join("Everything.ini");
    if !ini_path.exists() {
        write_atomic(&ini_path, DEFAULT_EVERYTHING_INI.as_bytes())?;
        wrote = true;
    }
    let plugins_ini = dir.join("Plugins.ini");
    if !plugins_ini.exists() && dir.join("Plugins").join("IbEverythingExt.dll").is_file() {
        write_atomic(&plugins_ini, DEFAULT_PLUGINS_INI.as_bytes())?;
        wrote = true;
    }
    Ok(wrote)
}

/// Extracts the embedded `Everything.exe` (only compiled when `--features embed-everything` is
/// enabled) into `target_dir` if absent, along with `License.txt` and default `Everything.ini`.
#[cfg(feature = "embed-everything")]
pub fn extract_embedded_to(target_dir: &Path) -> io::Result<PathBuf> {
    fs::create_dir_all(target_dir)?;
    let exe_path = target_dir.join("Everything.exe");
    if !exe_path.is_file() {
        fs::write(&exe_path, EMBEDDED_EVERYTHING_EXE)?;
    }
    let license_path = target_dir.join("License.txt");
    if !license_path.is_file() {
        fs::write(&license_path, EMBEDDED_EVERYTHING_LICENSE)?;
    }
    ensure_everything_config(target_dir)?;
    Ok(exe_path)
}

/// Returns `true` if the current process holds an elevated (Administrator) token.
#[cfg(windows)]
pub fn is_process_elevated() -> bool {
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
    use windows_sys::Win32::Security::{
        GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation,
    };
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

    unsafe {
        let mut token: HANDLE = std::ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return false;
        }
        let mut elev = TOKEN_ELEVATION { TokenIsElevated: 0 };
        let mut ret_len: u32 = 0;
        let ok = GetTokenInformation(
            token,
            TokenElevation,
            &mut elev as *mut _ as *mut _,
            std::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut ret_len,
        );
        CloseHandle(token);
        ok != 0 && elev.TokenIsElevated != 0
    }
}

#[cfg(not(windows))]
pub fn is_process_elevated() -> bool {
    false
}

/// Launches `Everything.exe -startup` silently without opening a window.
/// If this process is already elevated (the default via `requireAdministrator` manifest), spawns
/// `Everything.exe` directly inheriting admin privileges with no second UAC prompt.
/// Otherwise, falls back to `ShellExecuteW("runas", ...)` for bundled copies.
pub fn start_everything_silent(exe_path: &Path) -> io::Result<()> {
    let in_system = exe_path
        .parent()
        .is_some_and(|dir| dir.to_string_lossy().to_lowercase().contains("\\program files"));
    if let Some(dir) = exe_path.parent() {
        if !in_system {
            let _ = ensure_everything_config(dir);
        }
    }
    let db_path = everything_db_path();
    if !in_system {
        if let Some(db_dir) = db_path.parent() {
            let _ = fs::create_dir_all(db_dir);
        }
    }
    #[cfg(windows)]
    if !in_system && !is_process_elevated() {
        use windows_sys::Win32::UI::WindowsAndMessaging::SW_HIDE;
        let file = exe_path.to_string_lossy();
        let dir = exe_path.parent().map(|d| d.to_string_lossy());
        let args = format!("-startup -db \"{}\"", db_path.to_string_lossy());
        let res = crate::win_shell::shell_execute(
            0,
            "runas",
            &file,
            Some(&args),
            dir.as_deref(),
            SW_HIDE,
        );
        if res > 32 {
            return Ok(());
        }
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "Failed to launch Everything.exe with elevation (UAC declined or blocked)",
        ));
    }
    let mut cmd = Command::new(exe_path);
    cmd.arg("-startup");
    if !in_system {
        cmd.arg("-db").arg(&db_path);
    }
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);
    cmd.spawn()?;
    Ok(())
}

/// Ensures Everything is running if available (or extracts the embedded binary when built with
/// `--features embed-everything`). Safe to call from a background startup thread.
pub fn ensure_running() -> EverythingStatus {
    if search::is_everything_running() {
        return EverythingStatus::Running;
    }

    #[cfg(feature = "embed-everything")]
    {
        let dir = embedded_everything_dir();
        if let Err(err) = extract_embedded_to(&dir) {
            return EverythingStatus::StartFailed {
                path: dir.join("Everything.exe"),
                error: err.to_string(),
            };
        }
    }

    let Some(exe) = find_everything_exe() else {
        return EverythingStatus::NotInstalled;
    };

    match start_everything_silent(&exe) {
        Ok(()) => EverythingStatus::Starting(exe),
        Err(err) => EverythingStatus::StartFailed {
            path: exe,
            error: err.to_string(),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn candidate_paths_prioritizes_exe_dir_then_appdata() {
        let exe_dir = Path::new(r"D:\app");
        let appdata = Path::new(r"C:\Users\u\AppData\Roaming\rs-launcher\everything");
        let list = candidate_paths(Some(exe_dir), appdata);
        assert_eq!(list[0], PathBuf::from(r"D:\app\Everything.exe"));
        assert_eq!(list[1], PathBuf::from(r"D:\app\everything\Everything.exe"));
        assert_eq!(list[2], appdata.join("Everything.exe"));
    }

    #[test]
    fn candidate_paths_handles_missing_exe_dir() {
        let appdata = Path::new(r"C:\data\everything");
        let list = candidate_paths(None, appdata);
        assert_eq!(list[0], appdata.join("Everything.exe"));
    }

    #[test]
    fn ensure_everything_config_writes_once_and_preserves_existing() {
        let dir = env::temp_dir().join(format!(
            "rs_launcher_ev_cfg_test_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);

        assert!(ensure_everything_config(&dir).unwrap());
        let ini = dir.join("Everything.ini");
        let first = fs::read_to_string(&ini).unwrap();
        assert!(first.contains("run_in_background=1"));
        assert!(first.contains("show_tray_icon=0"));
        assert!(first.contains("show_window_on_startup=0"));

        fs::write(&ini, "[Everything]\ncustom=1\n").unwrap();
        assert!(!ensure_everything_config(&dir).unwrap());
        assert_eq!(
            fs::read_to_string(&ini).unwrap(),
            "[Everything]\ncustom=1\n"
        );

        let _ = fs::remove_dir_all(&dir);
    }
}

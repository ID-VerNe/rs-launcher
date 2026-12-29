//! Everything binary discovery (with elevated ACL and path-safety restrictions), silent config
//! initialization, optional embedded extraction, and background startup management.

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

/// Default index-level folder exclusions written to `Everything.ini` (`exclude_folders`).
/// Keeps system noise and dev/build/cache environments out of `Everything.db` so queries stay
/// fast and results are not flooded by `node_modules`, `.venv`, `.cargo`, etc.
pub const DEFAULT_EXCLUDE_FOLDERS: &str = "node_modules;.pnpm;.pnpm-store;.npm;.yarn;bower_components;.venv;venv;.virtualenv;__pycache__;site-packages;.conda;miniconda3;anaconda3;.cargo;.rustup;*\\target\\debug;*\\target\\release;*\\go\\pkg;.gradle;.m2;.nuget;.git;.cache;$Recycle.Bin;*\\WinSxS;*\\WindowsApps;*\\Windows\\Recent;*\\Windows\\Prefetch;*\\CrashDumps;*\\WER\\ReportArchive";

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
exclude_list_enabled=1
exclude_folders=node_modules;.pnpm;.pnpm-store;.npm;.yarn;bower_components;.venv;venv;.virtualenv;__pycache__;site-packages;.conda;miniconda3;anaconda3;.cargo;.rustup;*\target\debug;*\target\release;*\go\pkg;.gradle;.m2;.nuget;.git;.cache;$Recycle.Bin;*\WinSxS;*\WindowsApps;*\Windows\Recent;*\Windows\Prefetch;*\CrashDumps;*\WER\ReportArchive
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

#[derive(Debug, Clone)]
struct DiscoveryEnv {
    program_files: Option<PathBuf>,
    program_files_x86: Option<PathBuf>,
    local_appdata: Option<PathBuf>,
    appdata: Option<PathBuf>,
    user_profile: Option<PathBuf>,
    temp: Option<PathBuf>,
    tmp: Option<PathBuf>,
    default_data_dir: PathBuf,
}

impl DiscoveryEnv {
    fn from_system() -> Self {
        let env_path = |var: &str| {
            env::var_os(var)
                .map(PathBuf::from)
                .filter(|p| !p.as_os_str().is_empty())
        };
        Self {
            program_files: env_path("ProgramFiles"),
            program_files_x86: env_path("ProgramFiles(x86)"),
            local_appdata: env_path("LOCALAPPDATA"),
            appdata: env_path("APPDATA"),
            user_profile: env_path("USERPROFILE"),
            temp: env_path("TEMP"),
            tmp: env_path("TMP"),
            default_data_dir: crate::db::default_data_dir(),
        }
    }

    fn is_user_writable_path(&self, path: &Path) -> bool {
        let bases = [
            self.local_appdata.as_deref(),
            self.appdata.as_deref(),
            self.user_profile.as_deref(),
            self.temp.as_deref(),
            self.tmp.as_deref(),
            Some(self.default_data_dir.as_path()),
        ];
        bases
            .into_iter()
            .flatten()
            .any(|base| path_is_within(path, base))
    }
}

fn normalize_windows_path(path: &Path) -> String {
    path.to_string_lossy()
        .replace('/', "\\")
        .trim_end_matches('\\')
        .to_ascii_lowercase()
}

fn path_is_within(path: &Path, base: &Path) -> bool {
    let norm_base = normalize_windows_path(base);
    if norm_base.is_empty() {
        return false;
    }
    let norm_path = normalize_windows_path(path);
    norm_path == norm_base
        || norm_path
            .strip_prefix(&norm_base)
            .is_some_and(|rest| rest.starts_with('\\'))
}

fn is_bundled_everything_in_dir(exe_path: &Path, exe_dir: Option<&Path>) -> bool {
    let (Some(parent), Some(dir)) = (exe_path.parent(), exe_dir) else {
        return false;
    };
    let norm_parent = normalize_windows_path(parent);
    norm_parent == normalize_windows_path(dir)
        || norm_parent == normalize_windows_path(&dir.join("everything"))
}

/// Verifies via Windows ACLs that `dir` exists, is owned by `Administrators`, `SYSTEM`, or
/// `TrustedInstaller`, and has a non-null DACL that grants no write/modify/delete/ownership
/// rights to non-privileged principals (such as `Users`, `Everyone`, or `Authenticated Users`).
/// Fails closed (`false`) if ACL inspection fails or on non-Windows platforms.
#[cfg(windows)]
pub fn is_dir_admin_protected(dir: &Path) -> bool {
    use std::ffi::c_void;
    use std::ptr::null_mut;
    use windows_sys::Win32::Foundation::{ERROR_SUCCESS, GENERIC_ALL, GENERIC_WRITE, LocalFree};
    use windows_sys::Win32::Security::Authorization::{
        ConvertStringSidToSidW, GetNamedSecurityInfoW, SE_FILE_OBJECT,
    };
    use windows_sys::Win32::Security::{
        ACCESS_ALLOWED_ACE, ACE_HEADER, ACL, ACL_SIZE_INFORMATION, AclSizeInformation,
        CreateWellKnownSid, DACL_SECURITY_INFORMATION, EqualSid, GetAce, GetAclInformation,
        INHERIT_ONLY_ACE, OWNER_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID,
        SECURITY_MAX_SID_SIZE, WELL_KNOWN_SID_TYPE, WinBuiltinAdministratorsSid, WinLocalSystemSid,
    };
    use windows_sys::Win32::Storage::FileSystem::{
        DELETE, FILE_APPEND_DATA, FILE_DELETE_CHILD, FILE_WRITE_ATTRIBUTES, FILE_WRITE_DATA,
        FILE_WRITE_EA, WRITE_DAC, WRITE_OWNER,
    };
    use windows_sys::Win32::System::SystemServices::ACCESS_ALLOWED_ACE_TYPE;

    const WRITE_RIGHTS_MASK: u32 = FILE_WRITE_DATA
        | FILE_APPEND_DATA
        | FILE_WRITE_EA
        | FILE_DELETE_CHILD
        | FILE_WRITE_ATTRIBUTES
        | DELETE
        | WRITE_DAC
        | WRITE_OWNER
        | GENERIC_WRITE
        | GENERIC_ALL;

    // NT SERVICE\TrustedInstaller well-known service SID.
    const TRUSTED_INSTALLER_SID: &str =
        "S-1-5-80-956008885-3418522649-1831038044-1853292631-2271478464";

    if !dir.is_dir() {
        return false;
    }

    fn build_well_known_sid(kind: WELL_KNOWN_SID_TYPE) -> Option<Vec<u8>> {
        let mut buf = vec![0u8; SECURITY_MAX_SID_SIZE as usize];
        let mut size = buf.len() as u32;
        let ok =
            unsafe { CreateWellKnownSid(kind, null_mut(), buf.as_mut_ptr() as PSID, &mut size) };
        if ok != 0 {
            buf.truncate(size as usize);
            Some(buf)
        } else {
            None
        }
    }

    struct LocalMemGuard(*mut c_void);
    impl Drop for LocalMemGuard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    LocalFree(self.0);
                }
            }
        }
    }

    let Some(admin_sid) = build_well_known_sid(WinBuiltinAdministratorsSid) else {
        return false;
    };
    let Some(system_sid) = build_well_known_sid(WinLocalSystemSid) else {
        return false;
    };

    let ti_sid_w = crate::win_shell::to_wide(TRUSTED_INSTALLER_SID);
    let mut ti_sid: PSID = null_mut();
    let ti_ok = unsafe { ConvertStringSidToSidW(ti_sid_w.as_ptr(), &mut ti_sid) };
    let ti_sid_ptr: PSID = if ti_ok != 0 { ti_sid } else { null_mut() };
    let _ti_guard = LocalMemGuard(ti_sid_ptr);

    let is_privileged_sid = |sid: PSID| -> bool {
        if sid.is_null() {
            return false;
        }
        unsafe {
            EqualSid(sid, admin_sid.as_ptr() as PSID) != 0
                || EqualSid(sid, system_sid.as_ptr() as PSID) != 0
                || (!ti_sid_ptr.is_null() && EqualSid(sid, ti_sid_ptr) != 0)
        }
    };

    let path_w = crate::win_shell::to_wide(&dir.to_string_lossy());
    let mut owner_sid: PSID = null_mut();
    let mut dacl: *mut ACL = null_mut();
    let mut sd: PSECURITY_DESCRIPTOR = null_mut();

    let status = unsafe {
        GetNamedSecurityInfoW(
            path_w.as_ptr(),
            SE_FILE_OBJECT,
            OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
            &mut owner_sid,
            null_mut(),
            &mut dacl,
            null_mut(),
            &mut sd,
        )
    };
    let _sd_guard = LocalMemGuard(sd);

    if status != ERROR_SUCCESS || owner_sid.is_null() || dacl.is_null() {
        return false;
    }

    if !is_privileged_sid(owner_sid) {
        return false;
    }

    let mut size_info = ACL_SIZE_INFORMATION {
        AceCount: 0,
        AclBytesInUse: 0,
        AclBytesFree: 0,
    };
    let info_ok = unsafe {
        GetAclInformation(
            dacl as *const ACL,
            &mut size_info as *mut _ as *mut c_void,
            std::mem::size_of::<ACL_SIZE_INFORMATION>() as u32,
            AclSizeInformation,
        )
    };
    if info_ok == 0 {
        return false;
    }

    for i in 0..size_info.AceCount {
        let mut ace_ptr: *mut c_void = null_mut();
        if unsafe { GetAce(dacl as *const ACL, i, &mut ace_ptr) } == 0 || ace_ptr.is_null() {
            return false;
        }
        let header = unsafe { &*(ace_ptr as *const ACE_HEADER) };
        if u32::from(header.AceType) == ACCESS_ALLOWED_ACE_TYPE
            && (u32::from(header.AceFlags) & INHERIT_ONLY_ACE) == 0
        {
            let ace = unsafe { &*(ace_ptr as *const ACCESS_ALLOWED_ACE) };
            if (ace.Mask & WRITE_RIGHTS_MASK) != 0 {
                let sid_ptr = std::ptr::addr_of!(ace.SidStart) as PSID;
                if !is_privileged_sid(sid_ptr) {
                    return false;
                }
            }
        }
    }

    true
}

#[cfg(not(windows))]
pub fn is_dir_admin_protected(_dir: &Path) -> bool {
    false
}

fn candidate_paths_with_policy(
    exe_dir: Option<&Path>,
    appdata_dir: &Path,
    elevated: bool,
    env_dirs: &DiscoveryEnv,
    is_dir_trusted: impl Fn(&Path) -> bool,
) -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Some(dir) = exe_dir {
        if !elevated || (!env_dirs.is_user_writable_path(dir) && is_dir_trusted(dir)) {
            out.push(dir.join("Everything.exe"));
        }
        let bundled_dir = dir.join("everything");
        if !elevated
            || (!env_dirs.is_user_writable_path(&bundled_dir) && is_dir_trusted(&bundled_dir))
        {
            out.push(bundled_dir.join("Everything.exe"));
        }
    }
    if !elevated {
        out.push(appdata_dir.join("Everything.exe"));
    }
    for base in [&env_dirs.program_files, &env_dirs.program_files_x86]
        .into_iter()
        .flatten()
    {
        if !elevated || !env_dirs.is_user_writable_path(base) {
            out.push(base.join("Everything").join("Everything.exe"));
        }
    }
    if !elevated && let Some(local) = env_dirs.local_appdata.as_ref() {
        out.push(local.join("Everything").join("Everything.exe"));
    }
    out
}

/// Returns candidate paths for `Everything.exe` in discovery priority order.
/// When running elevated, excludes user-writable locations (`%LOCALAPPDATA%`, `%APPDATA%`,
/// and any `exe_dir` that is not Administrator-protected).
pub fn candidate_paths(exe_dir: Option<&Path>, appdata_dir: &Path) -> Vec<PathBuf> {
    let env_dirs = DiscoveryEnv::from_system();
    candidate_paths_with_policy(
        exe_dir,
        appdata_dir,
        is_process_elevated(),
        &env_dirs,
        is_dir_admin_protected,
    )
}

/// Validates a user-selected `Everything.exe` path before persisting or launching it.
/// Requires an existing file with an `.exe` extension (case-insensitive).
pub fn validate_everything_exe_path(path: &Path) -> Result<PathBuf, &'static str> {
    if path.as_os_str().is_empty() {
        return Err("请选择有效的 Everything.exe 可执行文件");
    }
    let is_exe = path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("exe"));
    if !is_exe {
        return Err("请选择 .exe 可执行文件（例如 Everything.exe）");
    }
    if !path.is_file() {
        return Err("所选 Everything.exe 文件不存在");
    }
    Ok(path.to_path_buf())
}

fn resolve_everything_exe_with_policy(
    custom_path: Option<&Path>,
    exe_dir: Option<&Path>,
    appdata_dir: &Path,
    elevated: bool,
    env_dirs: &DiscoveryEnv,
    is_dir_trusted: impl Fn(&Path) -> bool,
) -> Option<PathBuf> {
    let path_allowed = |p: &Path| {
        !elevated
            || p.parent()
                .is_some_and(|dir| !env_dirs.is_user_writable_path(dir) && is_dir_trusted(dir))
    };

    if let Some(custom) = custom_path
        && let Ok(valid) = validate_everything_exe_path(custom)
        && path_allowed(&valid)
    {
        return Some(valid);
    }
    candidate_paths_with_policy(exe_dir, appdata_dir, elevated, env_dirs, &is_dir_trusted)
        .into_iter()
        .find(|p| p.is_file() && path_allowed(p))
}

/// Resolves the highest-priority existing `Everything.exe`, checking `custom_path` before
/// `candidate_paths`.
pub fn resolve_everything_exe(
    custom_path: Option<&Path>,
    exe_dir: Option<&Path>,
    appdata_dir: &Path,
) -> Option<PathBuf> {
    let env_dirs = DiscoveryEnv::from_system();
    resolve_everything_exe_with_policy(
        custom_path,
        exe_dir,
        appdata_dir,
        is_process_elevated(),
        &env_dirs,
        is_dir_admin_protected,
    )
}

/// Finds the highest-priority existing `Everything.exe` on disk, checking `custom_path` first.
pub fn find_everything_exe_with_custom(custom_path: Option<&Path>) -> Option<PathBuf> {
    let exe_dir = env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf));
    let appdata_dir = embedded_everything_dir();
    resolve_everything_exe(custom_path, exe_dir.as_deref(), &appdata_dir)
}

/// Finds the highest-priority existing `Everything.exe` on disk.
pub fn find_everything_exe() -> Option<PathBuf> {
    find_everything_exe_with_custom(None)
}

/// Writes a default silent `Everything.ini` (and `Plugins.ini` when `IbEverythingExt.dll` is
/// present) into `dir` if none exists yet. When an existing `Everything.ini` contains an empty
/// `exclude_folders=` line, populates it with `DEFAULT_EXCLUDE_FOLDERS` without overwriting any
/// user-customized non-empty exclusion list.
pub fn ensure_everything_config(dir: &Path) -> io::Result<bool> {
    fs::create_dir_all(dir)?;
    let mut wrote = false;
    let ini_path = dir.join("Everything.ini");
    if !ini_path.exists() {
        write_atomic(&ini_path, DEFAULT_EVERYTHING_INI.as_bytes())?;
        wrote = true;
    } else if let Ok(existing) = fs::read_to_string(&ini_path)
        && let Some(patched) = patch_empty_exclude_folders(&existing)
    {
        write_atomic(&ini_path, patched.as_bytes())?;
        wrote = true;
    }
    let plugins_ini = dir.join("Plugins.ini");
    if !plugins_ini.exists() && dir.join("Plugins").join("IbEverythingExt.dll").is_file() {
        write_atomic(&plugins_ini, DEFAULT_PLUGINS_INI.as_bytes())?;
        wrote = true;
    }
    Ok(wrote)
}

fn patch_empty_exclude_folders(content: &str) -> Option<String> {
    let eol = if content.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    };
    let mut changed = false;
    let lines: Vec<String> = content
        .lines()
        .map(|line| {
            if line.trim_end() == "exclude_folders=" {
                changed = true;
                format!("exclude_folders={DEFAULT_EXCLUDE_FOLDERS}")
            } else {
                line.to_string()
            }
        })
        .collect();
    if !changed {
        return None;
    }
    let mut out = lines.join(eol);
    if content.ends_with('\n') {
        out.push_str(eol);
    }
    Some(out)
}

#[cfg_attr(not(feature = "embed-everything"), allow(dead_code))]
fn ensure_extract_allowed(
    target_dir: &Path,
    elevated: bool,
    env_dirs: &DiscoveryEnv,
    is_dir_trusted: impl Fn(&Path) -> bool,
) -> io::Result<()> {
    if elevated && (env_dirs.is_user_writable_path(target_dir) || !is_dir_trusted(target_dir)) {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "管理员模式下禁止向用户可写目录释放 Everything.exe",
        ));
    }
    Ok(())
}

/// Extracts the embedded `Everything.exe` (only compiled when `--features embed-everything` is
/// enabled) into `target_dir` if absent, along with `License.txt` and default `Everything.ini`.
/// Disallowed when running elevated against a user-writable or non-admin-protected directory.
#[cfg(feature = "embed-everything")]
pub fn extract_embedded_to(target_dir: &Path) -> io::Result<PathBuf> {
    let env_dirs = DiscoveryEnv::from_system();
    ensure_extract_allowed(
        target_dir,
        is_process_elevated(),
        &env_dirs,
        is_dir_admin_protected,
    )?;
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

fn ensure_spawn_allowed(
    exe_path: &Path,
    elevated: bool,
    env_dirs: &DiscoveryEnv,
    is_dir_trusted: impl Fn(&Path) -> bool,
) -> io::Result<()> {
    if !elevated {
        return Ok(());
    }
    let Some(parent) = exe_path.parent() else {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "拒绝在管理员模式下启动路径无效的 Everything.exe",
        ));
    };
    if env_dirs.is_user_writable_path(parent) || !is_dir_trusted(parent) {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "拒绝在管理员模式下从非受保护目录启动 Everything.exe",
        ));
    }
    Ok(())
}

/// Launches `Everything.exe -startup` silently without opening a window.
/// If this process is already elevated (the default via `requireAdministrator` manifest),
/// verifies that `exe_path`'s parent directory is Administrator-protected before spawning
/// `Everything.exe` directly inheriting admin privileges with no second UAC prompt.
/// Otherwise, falls back to `ShellExecuteW("runas", ...)` for bundled copies.
pub fn start_everything_silent(exe_path: &Path) -> io::Result<()> {
    let elevated = is_process_elevated();
    let env_dirs = DiscoveryEnv::from_system();
    ensure_spawn_allowed(exe_path, elevated, &env_dirs, is_dir_admin_protected)?;

    let current_exe_dir = env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf));
    let is_bundled = is_bundled_everything_in_dir(exe_path, current_exe_dir.as_deref());
    let in_standalone_system = !is_bundled
        && exe_path.parent().is_some_and(|dir| {
            dir.to_string_lossy()
                .to_lowercase()
                .contains("\\program files")
        });
    if let Some(dir) = exe_path.parent()
        && !in_standalone_system
    {
        let _ = ensure_everything_config(dir);
    }
    let db_path = everything_db_path();
    if !in_standalone_system && let Some(db_dir) = db_path.parent() {
        let _ = fs::create_dir_all(db_dir);
    }
    #[cfg(windows)]
    if !in_standalone_system && !elevated {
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
            "未获得管理员权限或启动被拦截",
        ));
    }
    let mut cmd = Command::new(exe_path);
    cmd.arg("-startup");
    if !in_standalone_system {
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
    ensure_running_with_custom_path(None)
}

/// Ensures Everything is running, prioritizing a user-configured `custom_path` before default
/// discovery locations. Safe to call from a background thread.
pub fn ensure_running_with_custom_path(custom_path: Option<&Path>) -> EverythingStatus {
    if search::is_everything_running() {
        return EverythingStatus::Running;
    }

    #[cfg(feature = "embed-everything")]
    {
        if !is_process_elevated() {
            let dir = embedded_everything_dir();
            if let Err(err) = extract_embedded_to(&dir) {
                return EverythingStatus::StartFailed {
                    path: dir.join("Everything.exe"),
                    error: err.to_string(),
                };
            }
        }
    }

    let Some(exe) = find_everything_exe_with_custom(custom_path) else {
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

    fn sample_env() -> DiscoveryEnv {
        DiscoveryEnv {
            program_files: Some(PathBuf::from(r"C:\Program Files")),
            program_files_x86: Some(PathBuf::from(r"C:\Program Files (x86)")),
            local_appdata: Some(PathBuf::from(r"C:\Users\u\AppData\Local")),
            appdata: Some(PathBuf::from(r"C:\Users\u\AppData\Roaming")),
            user_profile: Some(PathBuf::from(r"C:\Users\u")),
            temp: Some(PathBuf::from(r"C:\Users\u\AppData\Local\Temp")),
            tmp: Some(PathBuf::from(r"C:\Users\u\AppData\Local\Temp")),
            default_data_dir: PathBuf::from(r"C:\Users\u\AppData\Local\rs-launcher"),
        }
    }

    #[test]
    fn candidate_paths_prioritizes_exe_dir_then_appdata() {
        let env_dirs = sample_env();
        let exe_dir = Path::new(r"D:\app");
        let appdata = Path::new(r"C:\Users\u\AppData\Roaming\rs-launcher\everything");
        let list = candidate_paths_with_policy(Some(exe_dir), appdata, false, &env_dirs, |_| true);
        assert_eq!(list[0], exe_dir.join("Everything.exe"));
        assert_eq!(list[1], exe_dir.join("everything").join("Everything.exe"));
        assert_eq!(list[2], appdata.join("Everything.exe"));
    }

    #[test]
    fn candidate_paths_handles_missing_exe_dir() {
        let env_dirs = sample_env();
        let appdata = Path::new(r"C:\data\everything");
        let list = candidate_paths_with_policy(None, appdata, false, &env_dirs, |_| true);
        assert_eq!(list[0], appdata.join("Everything.exe"));
    }

    #[test]
    fn candidate_paths_elevated_excludes_user_writable_locations() {
        let env_dirs = sample_env();
        let pf = env_dirs.program_files.as_ref().unwrap();
        let pf86 = env_dirs.program_files_x86.as_ref().unwrap();
        let user_exe_dir = env_dirs
            .local_appdata
            .as_ref()
            .unwrap()
            .join("Programs")
            .join("rs-launcher");
        let local_appdata_ev = env_dirs.default_data_dir.join("everything");
        let roaming_appdata_ev = env_dirs
            .appdata
            .as_ref()
            .unwrap()
            .join("rs-launcher")
            .join("everything");
        let expected_system = vec![
            pf.join("Everything").join("Everything.exe"),
            pf86.join("Everything").join("Everything.exe"),
        ];

        // Even if the ACL predicate were permissive, user-profile paths are always excluded.
        for appdata in [&local_appdata_ev, &roaming_appdata_ev] {
            let list =
                candidate_paths_with_policy(Some(&user_exe_dir), appdata, true, &env_dirs, |_| {
                    true
                });
            assert!(
                !list.iter().any(|p| env_dirs.is_user_writable_path(p)),
                "elevated candidates must not include user-writable paths: {list:?}"
            );
            assert_eq!(list, expected_system);
        }

        // A non-profile exe_dir that fails the ACL trust check is also excluded when elevated.
        let writable_non_profile = Path::new(r"D:\WritableDir");
        let list = candidate_paths_with_policy(
            Some(writable_non_profile),
            &local_appdata_ev,
            true,
            &env_dirs,
            |_| false,
        );
        assert_eq!(list, expected_system);

        // An Administrator-protected Program Files install dir is included first when elevated.
        let pf_exe_dir = pf.join("rs-launcher");
        let list = candidate_paths_with_policy(
            Some(&pf_exe_dir),
            &local_appdata_ev,
            true,
            &env_dirs,
            |d| normalize_windows_path(d).starts_with(r"c:\program files\rs-launcher"),
        );
        assert_eq!(
            list,
            vec![
                pf_exe_dir.join("Everything.exe"),
                pf_exe_dir.join("everything").join("Everything.exe"),
                pf.join("Everything").join("Everything.exe"),
                pf86.join("Everything").join("Everything.exe"),
            ]
        );
    }

    #[test]
    fn ensure_spawn_and_extract_guards_fail_closed_when_elevated() {
        let env_dirs = sample_env();
        let pf = env_dirs.program_files.as_ref().unwrap();
        let pf_ev = pf
            .join("rs-launcher")
            .join("everything")
            .join("Everything.exe");
        let local_ev = env_dirs
            .default_data_dir
            .join("everything")
            .join("Everything.exe");
        let roaming_ev = env_dirs
            .appdata
            .as_ref()
            .unwrap()
            .join("rs-launcher")
            .join("everything")
            .join("Everything.exe");
        let untrusted_dir_ev = Path::new(r"D:\TempShare").join("Everything.exe");

        // Elevated + ACL failure => PermissionDenied.
        let err = ensure_spawn_allowed(&pf_ev, true, &env_dirs, |_| false).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::PermissionDenied);

        // Elevated + user-writable env path => PermissionDenied even if ACL stub returns true.
        for bad in [&local_ev, &roaming_ev] {
            let err = ensure_spawn_allowed(bad, true, &env_dirs, |_| true).unwrap_err();
            assert_eq!(err.kind(), io::ErrorKind::PermissionDenied);
        }

        // Elevated + non-profile directory failing ACL => PermissionDenied.
        let err = ensure_spawn_allowed(&untrusted_dir_ev, true, &env_dirs, |_| false).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::PermissionDenied);

        // Elevated + protected Program Files directory => Ok.
        assert!(ensure_spawn_allowed(&pf_ev, true, &env_dirs, |_| true).is_ok());

        // Non-elevated => Ok.
        assert!(ensure_spawn_allowed(&local_ev, false, &env_dirs, |_| false).is_ok());

        // Embedded extraction into default_data_dir / user-writable dirs is disallowed while elevated.
        let data_ev_dir = env_dirs.default_data_dir.join("everything");
        let err = ensure_extract_allowed(&data_ev_dir, true, &env_dirs, |_| true).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::PermissionDenied);

        let err = ensure_extract_allowed(Path::new(r"D:\Writable"), true, &env_dirs, |_| false)
            .unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::PermissionDenied);

        assert!(ensure_extract_allowed(&data_ev_dir, false, &env_dirs, |_| false).is_ok());
    }

    #[test]
    fn is_bundled_everything_distinguishes_bundled_from_standalone_program_files() {
        let pf = Path::new(r"C:\Program Files");
        let exe_dir = pf.join("rs-launcher");
        assert!(is_bundled_everything_in_dir(
            &exe_dir.join("everything").join("Everything.exe"),
            Some(&exe_dir),
        ));
        assert!(is_bundled_everything_in_dir(
            &Path::new(r"c:\program files")
                .join("rs-launcher")
                .join("Everything.exe"),
            Some(&exe_dir),
        ));
        assert!(!is_bundled_everything_in_dir(
            &pf.join("Everything").join("Everything.exe"),
            Some(&exe_dir),
        ));
    }

    #[cfg(windows)]
    #[test]
    fn is_dir_admin_protected_checks_real_windows_acls() {
        let missing = env::temp_dir().join(format!(
            "rs_launcher_acl_missing_dir_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&missing);
        assert!(!is_dir_admin_protected(&missing));
        assert!(!is_dir_admin_protected(&env::temp_dir()));
        if let Some(pf) = env::var_os("ProgramFiles") {
            let pf_path = PathBuf::from(pf);
            if pf_path.is_dir() {
                assert!(is_dir_admin_protected(&pf_path));
            }
        }
    }

    #[test]
    fn ensure_everything_config_writes_once_and_preserves_existing() {
        let dir = env::temp_dir().join(format!("rs_launcher_ev_cfg_test_{}", std::process::id()));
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

        // Existing ini with empty exclude_folders= gets populated without touching other keys.
        fs::write(&ini, "[Everything]\ncustom=1\nexclude_folders=\n").unwrap();
        assert!(ensure_everything_config(&dir).unwrap());
        let patched = fs::read_to_string(&ini).unwrap();
        assert!(patched.contains("custom=1"));
        assert!(patched.contains(&format!("exclude_folders={DEFAULT_EXCLUDE_FOLDERS}")));

        // Non-empty user exclude_folders= is left untouched.
        fs::write(&ini, "[Everything]\nexclude_folders=D:\\Custom\n").unwrap();
        assert!(!ensure_everything_config(&dir).unwrap());
        assert_eq!(
            fs::read_to_string(&ini).unwrap(),
            "[Everything]\nexclude_folders=D:\\Custom\n"
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn validate_everything_exe_path_checks_existence_and_exe_extension() {
        let dir = env::temp_dir().join(format!(
            "rs_launcher_ev_validate_test_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let valid_exe = dir.join("Everything.exe");
        let upper_exe = dir.join("EVERYTHING.EXE");
        let not_exe = dir.join("Everything.txt");
        let missing_exe = dir.join("Missing.exe");
        fs::write(&valid_exe, b"stub").unwrap();
        fs::write(&upper_exe, b"stub").unwrap();
        fs::write(&not_exe, b"stub").unwrap();

        assert_eq!(
            validate_everything_exe_path(&valid_exe),
            Ok(valid_exe.clone())
        );
        assert_eq!(
            validate_everything_exe_path(&upper_exe),
            Ok(upper_exe.clone())
        );
        assert!(validate_everything_exe_path(Path::new("")).is_err());
        assert!(validate_everything_exe_path(&not_exe).is_err());
        assert!(validate_everything_exe_path(&missing_exe).is_err());
        assert!(validate_everything_exe_path(&dir).is_err());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn resolve_everything_exe_prioritizes_valid_custom_path_and_falls_back() {
        let root = env::temp_dir().join(format!(
            "rs_launcher_ev_precedence_test_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        let exe_dir = root.join("bin");
        let appdata_dir = root.join("appdata");
        let custom_dir = root.join("portable");
        fs::create_dir_all(&exe_dir).unwrap();
        fs::create_dir_all(&appdata_dir).unwrap();
        fs::create_dir_all(&custom_dir).unwrap();

        let bundled = exe_dir.join("Everything.exe");
        let custom = custom_dir.join("Everything.exe");
        let bad_ext = custom_dir.join("Everything.bat");
        fs::write(&bundled, b"bundled").unwrap();
        fs::write(&custom, b"custom").unwrap();
        fs::write(&bad_ext, b"bad").unwrap();

        let env_dirs = sample_env();

        // Valid custom path takes precedence over bundled exe_dir candidate when non-elevated.
        assert_eq!(
            resolve_everything_exe_with_policy(
                Some(&custom),
                Some(&exe_dir),
                &appdata_dir,
                false,
                &env_dirs,
                |_| true,
            ),
            Some(custom.clone())
        );

        // Missing or non-.exe custom path falls back to default candidate_paths.
        let missing = custom_dir.join("DoesNotExist.exe");
        assert_eq!(
            resolve_everything_exe_with_policy(
                Some(&missing),
                Some(&exe_dir),
                &appdata_dir,
                false,
                &env_dirs,
                |_| true,
            ),
            Some(bundled.clone())
        );
        assert_eq!(
            resolve_everything_exe_with_policy(
                Some(&bad_ext),
                Some(&exe_dir),
                &appdata_dir,
                false,
                &env_dirs,
                |_| true,
            ),
            Some(bundled.clone())
        );
        assert_eq!(
            resolve_everything_exe_with_policy(
                None,
                Some(&exe_dir),
                &appdata_dir,
                false,
                &env_dirs,
                |_| true,
            ),
            Some(bundled.clone())
        );

        // When elevated, an untrusted custom path is rejected and falls back to trusted exe_dir.
        assert_eq!(
            resolve_everything_exe_with_policy(
                Some(&custom),
                Some(&exe_dir),
                &appdata_dir,
                true,
                &env_dirs,
                |dir| dir == exe_dir,
            ),
            Some(bundled)
        );

        // When elevated and neither custom nor candidates are trusted, resolves to None.
        assert_eq!(
            resolve_everything_exe_with_policy(
                Some(&custom),
                Some(&exe_dir),
                &appdata_dir,
                true,
                &env_dirs,
                |_| false,
            ),
            None
        );

        let _ = fs::remove_dir_all(&root);
    }
}

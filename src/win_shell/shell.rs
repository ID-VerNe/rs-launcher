//! Shell execution actions, file metadata preview, icon extraction, and picker dialogs.

use std::ffi::c_void;
use std::path::Path;
use std::ptr::null;

use crate::model::{FileMeta, ShortcutKind};

#[cfg(windows)]
use windows_sys::Win32::Foundation::SYSTEMTIME;
use windows_sys::Win32::Foundation::{FILETIME, HWND, MAX_PATH};
#[cfg(windows)]
use windows_sys::Win32::Storage::FileSystem::FileTimeToLocalFileTime;
use windows_sys::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_NORMAL, GetFileAttributesExW, GetFileExInfoStandard,
    WIN32_FILE_ATTRIBUTE_DATA,
};
use windows_sys::Win32::System::Com::{
    COINIT_APARTMENTTHREADED, CoInitializeEx, CoTaskMemFree, CoUninitialize,
};
use windows_sys::Win32::UI::Controls::Dialogs::{
    GetOpenFileNameW, OFN_FILEMUSTEXIST, OFN_NOCHANGEDIR, OFN_PATHMUSTEXIST, OPENFILENAMEW,
};
use windows_sys::Win32::UI::Shell::{
    BIF_NEWDIALOGSTYLE, BIF_RETURNONLYFSDIRS, BROWSEINFOW, ILCreateFromPathW, ILFree,
    OAIF_ALLOW_REGISTRATION, OAIF_EXEC, OPENASINFO, SEE_MASK_INVOKEIDLIST, SHBrowseForFolderW,
    SHFILEINFOW, SHGFI_ICON, SHGFI_LARGEICON, SHGFI_SMALLICON, SHGFI_USEFILEATTRIBUTES,
    SHGetFileInfoW, SHGetPathFromIDListW, SHOpenFolderAndSelectItems, SHOpenWithDialog,
    SHELLEXECUTEINFOW, ShellExecuteExW, ShellExecuteW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{DestroyIcon, HICON, SW_SHOWNORMAL};

#[cfg(windows)]
use super::format::format_systemtime;
use super::format::{display_name_from_path, file_type_label, format_size, from_wide, to_wide};

// ============================================================================
// Shell actions (8-item action panel + shared helper)
// ============================================================================

/// Shared wrapper around `ShellExecuteW`. Returns the raw `HINSTANCE` value as `isize`
/// (values `> 32` indicate success per Win32 contract).
pub fn shell_execute(
    hwnd: isize,
    verb: &str,
    file: &str,
    params: Option<&str>,
    dir: Option<&str>,
    show_cmd: i32,
) -> isize {
    let verb_w = to_wide(verb);
    let file_w = to_wide(file);
    let params_w = params.map(to_wide);
    let dir_w = dir.map(to_wide);
    let params_ptr = params_w.as_ref().map_or(null(), |v| v.as_ptr());
    let dir_ptr = dir_w.as_ref().map_or(null(), |v| v.as_ptr());

    unsafe {
        ShellExecuteW(
            hwnd as HWND,
            verb_w.as_ptr(),
            file_w.as_ptr(),
            params_ptr,
            dir_ptr,
            show_cmd,
        ) as isize
    }
}

/// Opens a file, folder, or URL with its default handler.
/// Returns `true` when `ShellExecuteW` reports success (`> 32`).
pub fn open_target(target: &str) -> bool {
    shell_execute(0, "open", target, None, None, SW_SHOWNORMAL) > 32
}

/// Opens the Windows "Open with" dialog for the target file using `SHOpenWithDialog`
/// (avoiding `rundll32.exe` command-line interpolation).
pub fn open_with(target: &str) {
    let _com = ComGuard::init_sta();
    let target_w = to_wide(target);
    let info = OPENASINFO {
        pcszFile: target_w.as_ptr(),
        pcszClass: null(),
        oaifInFlags: OAIF_ALLOW_REGISTRATION | OAIF_EXEC,
    };
    unsafe {
        SHOpenWithDialog(std::ptr::null_mut(), &info);
    }
}

/// Launches the target with elevated privileges via UAC prompt.
pub fn run_as_admin(target: &str) {
    shell_execute(0, "runas", target, None, None, SW_SHOWNORMAL);
}

/// Reveals the target in File Explorer (`SHOpenFolderAndSelectItems` for files, direct folder
/// open for directories) without raw command-line string interpolation.
/// Returns `true` when the target or its parent directory exists and Explorer launches successfully.
pub fn reveal_in_explorer(target: &str) -> bool {
    let p = Path::new(target);
    if p.is_dir() {
        shell_execute(0, "open", target, None, None, SW_SHOWNORMAL) > 32
    } else if p.exists() {
        let _com = ComGuard::init_sta();
        let target_w = to_wide(target);
        unsafe {
            let pidl = ILCreateFromPathW(target_w.as_ptr());
            if pidl.is_null() {
                return false;
            }
            let hr = SHOpenFolderAndSelectItems(pidl, 0, null(), 0);
            ILFree(pidl);
            hr >= 0
        }
    } else if let Some(parent) = p.parent().and_then(|d| d.to_str()) {
        if !parent.is_empty() && Path::new(parent).exists() {
            return shell_execute(0, "open", parent, None, None, SW_SHOWNORMAL) > 32;
        }
        false
    } else {
        false
    }
}

/// Opens the Windows Properties dialog for the target.
pub fn show_properties(hwnd: isize, target: &str) {
    let verb_w = to_wide("properties");
    let file_w = to_wide(target);

    unsafe {
        let mut info: SHELLEXECUTEINFOW = std::mem::zeroed();
        info.cbSize = std::mem::size_of::<SHELLEXECUTEINFOW>() as u32;
        info.fMask = SEE_MASK_INVOKEIDLIST;
        info.hwnd = hwnd as HWND;
        info.lpVerb = verb_w.as_ptr();
        info.lpFile = file_w.as_ptr();
        info.nShow = SW_SHOWNORMAL;
        ShellExecuteExW(&mut info);
    }
}

// ============================================================================
// File metadata preview
// ============================================================================

#[cfg(windows)]
#[link(name = "kernel32")]
unsafe extern "system" {
    fn FileTimeToSystemTime(
        lp_file_time: *const FILETIME,
        lp_system_time: *mut SYSTEMTIME,
    ) -> i32;
}

fn filetime_to_string(ft: FILETIME) -> String {
    #[cfg(windows)]
    unsafe {
        let mut local_ft = FILETIME {
            dwLowDateTime: 0,
            dwHighDateTime: 0,
        };
        let mut st: SYSTEMTIME = std::mem::zeroed();
        if FileTimeToLocalFileTime(&ft, &mut local_ft) != 0
            && FileTimeToSystemTime(&local_ft, &mut st) != 0
        {
            return format_systemtime(st);
        }
    }
    #[cfg(not(windows))]
    let _ = ft;
    String::new()
}

/// Collects metadata for the ActionPanel preview pane.
/// Handles URLs and missing files gracefully without panicking.
pub fn get_file_meta(target: &str, kind: ShortcutKind) -> FileMeta {
    if kind == ShortcutKind::Url {
        return FileMeta {
            name: target.to_string(),
            file_type: "网址".to_string(),
            location: target.to_string(),
            size_bytes: 0,
            size_text: "-".to_string(),
            modified_text: "-".to_string(),
            is_dir: false,
        };
    }

    let path = Path::new(target);
    let name = display_name_from_path(target);
    let location = path
        .parent()
        .and_then(|p| p.to_str())
        .filter(|s| !s.is_empty())
        .unwrap_or(target)
        .to_string();

    let target_w = to_wide(target);
    let mut data: WIN32_FILE_ATTRIBUTE_DATA = unsafe { std::mem::zeroed() };
    let ok = unsafe {
        GetFileAttributesExW(
            target_w.as_ptr(),
            GetFileExInfoStandard,
            &mut data as *mut WIN32_FILE_ATTRIBUTE_DATA as *mut c_void,
        )
    };

    if ok == 0 {
        let is_dir = kind == ShortcutKind::Folder;
        return FileMeta {
            name,
            file_type: file_type_label(target, is_dir),
            location,
            size_bytes: 0,
            size_text: "-".to_string(),
            modified_text: "文件不存在".to_string(),
            is_dir,
        };
    }

    let is_dir = (data.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY) != 0;
    let size_bytes = if is_dir {
        0
    } else {
        ((data.nFileSizeHigh as u64) << 32) | (data.nFileSizeLow as u64)
    };
    let size_text = if is_dir {
        "-".to_string()
    } else {
        format_size(size_bytes)
    };
    let modified_text = filetime_to_string(data.ftLastWriteTime);

    FileMeta {
        name,
        file_type: file_type_label(target, is_dir),
        location,
        size_bytes,
        size_text,
        modified_text,
        is_dir,
    }
}

// ============================================================================
// Icon extraction
// ============================================================================

/// RAII guard for a thread-local COM Single-Threaded Apartment (STA).
///
/// Pooled icon worker threads construct one `ComGuard::init_sta()` before entering their loop so
/// shell link (`.lnk`) resolution reuses the same STA apartment across jobs.
pub struct ComGuard(bool);

impl ComGuard {
    /// Initializes COM in STA mode (`COINIT_APARTMENTTHREADED`) for the current thread.
    pub fn init_sta() -> Self {
        let hr = unsafe { CoInitializeEx(null(), COINIT_APARTMENTTHREADED as u32) };
        // S_OK (0) or S_FALSE (1) require matching CoUninitialize; RPC_E_CHANGED_MODE does not.
        Self(hr == 0 || hr == 1)
    }
}

impl Drop for ComGuard {
    fn drop(&mut self) {
        if self.0 {
            unsafe {
                CoUninitialize();
            }
        }
    }
}

/// Extracts a shell icon (`HICON` as `isize`) on a thread that already holds a [`ComGuard`] STA
/// apartment. Caller owns the returned handle and should release it with [`destroy_hicon`].
pub fn extract_icon_hicon_in_sta(_com: &ComGuard, target: &str, large: bool) -> Option<isize> {
    let target_w = to_wide(target);
    let size_flag = if large {
        SHGFI_LARGEICON
    } else {
        SHGFI_SMALLICON
    };
    let flags = SHGFI_ICON | size_flag;

    let mut info: SHFILEINFOW = unsafe { std::mem::zeroed() };
    let res = unsafe {
        SHGetFileInfoW(
            target_w.as_ptr(),
            0,
            &mut info,
            std::mem::size_of::<SHFILEINFOW>() as u32,
            flags,
        )
    };

    if res != 0 && !info.hIcon.is_null() {
        return Some(info.hIcon as isize);
    }

    // Fallback using file attributes (works for missing paths / URLs / extensions).
    let mut fallback_info: SHFILEINFOW = unsafe { std::mem::zeroed() };
    let fallback_flags = flags | SHGFI_USEFILEATTRIBUTES;
    let res_fb = unsafe {
        SHGetFileInfoW(
            target_w.as_ptr(),
            FILE_ATTRIBUTE_NORMAL,
            &mut fallback_info,
            std::mem::size_of::<SHFILEINFOW>() as u32,
            fallback_flags,
        )
    };
    if res_fb != 0 && !fallback_info.hIcon.is_null() {
        Some(fallback_info.hIcon as isize)
    } else {
        None
    }
}

/// Extracts a shell icon (`HICON` as `isize`) for a target file, folder, or URL.
/// Caller owns the returned handle and should release it with `destroy_hicon`.
pub fn extract_icon_hicon(target: &str, large: bool) -> Option<isize> {
    // Worker threads calling SHGetFileInfoW on .lnk files need COM initialized (STA)
    // so shell link handlers can resolve target executable icons instead of returning
    // the generic blank document icon.
    let com = ComGuard::init_sta();
    extract_icon_hicon_in_sta(&com, target, large)
}

/// Destroys an `HICON` returned by `extract_icon_hicon`.
pub fn destroy_hicon(hicon: isize) {
    if hicon != 0 {
        unsafe {
            DestroyIcon(hicon as HICON);
        }
    }
}

// ============================================================================
// File & folder picker dialogs
// ============================================================================

/// Opens a Win32 file picker dialog (`GetOpenFileNameW`).
/// When `exe_filter` is true, defaults to executable files (`*.exe;*.lnk;*.bat;*.cmd`).
pub fn pick_file_dialog(hwnd: isize, exe_filter: bool) -> Option<String> {
    let filter_str = if exe_filter {
        "可执行文件 (*.exe;*.lnk;*.bat;*.cmd)\0*.exe;*.lnk;*.bat;*.cmd\0所有文件 (*.*)\0*.*\0\0"
    } else {
        "所有文件 (*.*)\0*.*\0\0"
    };
    let filter_w: Vec<u16> = filter_str.encode_utf16().collect();
    let mut file_buf = vec![0u16; MAX_PATH as usize * 2];

    unsafe {
        let mut ofn: OPENFILENAMEW = std::mem::zeroed();
        ofn.lStructSize = std::mem::size_of::<OPENFILENAMEW>() as u32;
        ofn.hwndOwner = hwnd as HWND;
        ofn.lpstrFilter = filter_w.as_ptr();
        ofn.lpstrFile = file_buf.as_mut_ptr();
        ofn.nMaxFile = file_buf.len() as u32;
        ofn.Flags = OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR;

        if GetOpenFileNameW(&mut ofn) != 0 {
            let selected = from_wide(&file_buf);
            if !selected.is_empty() {
                return Some(selected);
            }
        }
    }
    None
}

/// Opens a Win32 folder picker dialog (`SHBrowseForFolderW`).
pub fn pick_folder_dialog(hwnd: isize) -> Option<String> {
    let title_w = to_wide("选择文件夹");
    unsafe {
        let mut bi: BROWSEINFOW = std::mem::zeroed();
        bi.hwndOwner = hwnd as HWND;
        bi.lpszTitle = title_w.as_ptr();
        bi.ulFlags = BIF_RETURNONLYFSDIRS | BIF_NEWDIALOGSTYLE;

        let pidl = SHBrowseForFolderW(&bi);
        if pidl.is_null() {
            return None;
        }

        let mut path_buf = vec![0u16; MAX_PATH as usize * 2];
        let ok = SHGetPathFromIDListW(pidl, path_buf.as_mut_ptr());
        CoTaskMemFree(pidl as *const c_void);

        if ok != 0 {
            let selected = from_wide(&path_buf);
            if !selected.is_empty() {
                return Some(selected);
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn unique_temp_path(stem: &str, ext: &str) -> std::path::PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let name = if ext.is_empty() {
            format!("launcher_win_shell_{stem}_{nanos}")
        } else {
            format!("launcher_win_shell_{stem}_{nanos}.{ext}")
        };
        std::env::temp_dir().join(name)
    }

    #[test]
    fn get_file_meta_url_file_dir_and_missing() {
        let url_meta = get_file_meta("https://github.com", ShortcutKind::Url);
        assert_eq!(url_meta.file_type, "网址");
        assert_eq!(url_meta.location, "https://github.com");
        assert_eq!(url_meta.size_bytes, 0);
        assert!(!url_meta.is_dir);

        let file_path = unique_temp_path("meta", "txt");
        let content = b"hello launcher metadata";
        fs::write(&file_path, content).unwrap();
        let file_meta = get_file_meta(file_path.to_str().unwrap(), ShortcutKind::File);
        assert!(!file_meta.is_dir);
        assert_eq!(file_meta.file_type, "TXT文件");
        assert_eq!(file_meta.size_bytes, content.len() as u64);
        assert_eq!(file_meta.size_text, format_size(content.len() as u64));
        assert!(!file_meta.modified_text.is_empty());
        assert_ne!(file_meta.modified_text, "文件不存在");
        let _ = fs::remove_file(&file_path);

        let dir_path = unique_temp_path("dir", "");
        fs::create_dir_all(&dir_path).unwrap();
        let dir_meta = get_file_meta(dir_path.to_str().unwrap(), ShortcutKind::Folder);
        assert!(dir_meta.is_dir);
        assert_eq!(dir_meta.file_type, "文件夹");
        assert_eq!(dir_meta.size_bytes, 0);
        assert_eq!(dir_meta.size_text, "-");
        assert!(!dir_meta.modified_text.is_empty());
        let _ = fs::remove_dir(&dir_path);

        let missing = unique_temp_path("does_not_exist", "exe");
        let missing_meta = get_file_meta(missing.to_str().unwrap(), ShortcutKind::App);
        assert_eq!(missing_meta.file_type, "EXE文件");
        assert_eq!(missing_meta.modified_text, "文件不存在");
        assert_eq!(missing_meta.size_text, "-");
    }
}

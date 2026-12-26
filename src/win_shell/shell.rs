//! Shell execution actions, file metadata preview, icon extraction, and picker dialogs.

use std::ffi::c_void;
use std::path::Path;
use std::ptr::null;

use crate::model::{FileMeta, ShortcutKind, is_uwp_target};

use windows_sys::Win32::Foundation::{FILETIME, HWND, MAX_PATH};
#[cfg(windows)]
use windows_sys::Win32::Foundation::{SIZE, SYSTEMTIME};
#[cfg(windows)]
use windows_sys::Win32::Graphics::Gdi::{BITMAP, CreateBitmap, DeleteObject, GetObjectW, HBITMAP};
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
    SHELLEXECUTEINFOW, SHFILEINFOW, SHGFI_ICON, SHGFI_LARGEICON, SHGFI_SMALLICON,
    SHGFI_USEFILEATTRIBUTES, SHGetFileInfoW, SHGetPathFromIDListW, SHOpenFolderAndSelectItems,
    SHOpenWithDialog, ShellExecuteExW, ShellExecuteW,
};
#[cfg(windows)]
use windows_sys::Win32::UI::Shell::{SHCreateItemFromParsingName, SIIGBF, SIIGBF_ICONONLY};
#[cfg(windows)]
use windows_sys::Win32::UI::WindowsAndMessaging::{CreateIconIndirect, ICONINFO};
use windows_sys::Win32::UI::WindowsAndMessaging::{DestroyIcon, HICON, SW_SHOWNORMAL};
#[cfg(windows)]
use windows_sys::core::{GUID, HRESULT};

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

fn resolve_open_command(target: &str) -> (&str, Option<&str>) {
    if is_uwp_target(target) {
        ("explorer.exe", Some(target.trim()))
    } else {
        (target, None)
    }
}

/// Opens a file, folder, URL, or packaged UWP (`shell:AppsFolder\<AUMID>`) target with its default
/// handler. UWP targets are routed through `explorer.exe` so packaged apps launch reliably even
/// when `rs-launcher` runs elevated.
/// Returns `true` when `ShellExecuteW` reports success (`> 32`).
pub fn open_target(target: &str) -> bool {
    let (file, params) = resolve_open_command(target);
    shell_execute(0, "open", file, params, None, SW_SHOWNORMAL) > 32
}

/// Opens the Windows "Open with" dialog for the target file using `SHOpenWithDialog`
/// (avoiding `rundll32.exe` command-line interpolation).
/// Returns `true` when `SHOpenWithDialog` succeeds (`HRESULT >= 0`).
pub fn open_with(target: &str) -> bool {
    let _com = ComGuard::init_sta();
    let target_w = to_wide(target);
    let info = OPENASINFO {
        pcszFile: target_w.as_ptr(),
        pcszClass: null(),
        oaifInFlags: OAIF_ALLOW_REGISTRATION | OAIF_EXEC,
    };
    unsafe { SHOpenWithDialog(std::ptr::null_mut(), &info) >= 0 }
}

/// Launches the target with elevated privileges via UAC prompt.
/// Returns `true` when `ShellExecuteW` reports success (`> 32`).
pub fn run_as_admin(target: &str) -> bool {
    shell_execute(0, "runas", target, None, None, SW_SHOWNORMAL) > 32
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum RevealAction {
    OpenDir(String),
    SelectFile(String),
    None,
}

fn resolve_reveal_action(target: &str) -> RevealAction {
    let p = Path::new(target);
    if p.is_dir() {
        RevealAction::OpenDir(target.to_string())
    } else if p.exists() {
        RevealAction::SelectFile(target.to_string())
    } else if let Some(parent) = p.parent().and_then(|d| d.to_str()) {
        if !parent.is_empty() && Path::new(parent).exists() {
            RevealAction::OpenDir(parent.to_string())
        } else {
            RevealAction::None
        }
    } else {
        RevealAction::None
    }
}

/// Reveals the target in File Explorer (`SHOpenFolderAndSelectItems` for files, direct folder
/// open for directories) without raw command-line string interpolation.
/// Returns `true` when the target or its parent directory exists and Explorer launches successfully.
pub fn reveal_in_explorer(target: &str) -> bool {
    match resolve_reveal_action(target) {
        RevealAction::OpenDir(dir) => {
            shell_execute(0, "open", &dir, None, None, SW_SHOWNORMAL) > 32
        }
        RevealAction::SelectFile(file) => {
            let _com = ComGuard::init_sta();
            let target_w = to_wide(&file);
            unsafe {
                let pidl = ILCreateFromPathW(target_w.as_ptr());
                if pidl.is_null() {
                    return false;
                }
                let hr = SHOpenFolderAndSelectItems(pidl, 0, null(), 0);
                ILFree(pidl);
                hr >= 0
            }
        }
        RevealAction::None => false,
    }
}

/// Opens the Windows Properties dialog for the target.
/// Returns `true` when `ShellExecuteExW` reports success (non-zero).
pub fn show_properties(hwnd: isize, target: &str) -> bool {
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
        ShellExecuteExW(&mut info) != 0
    }
}

// ============================================================================
// File metadata preview
// ============================================================================

#[cfg(windows)]
#[link(name = "kernel32")]
unsafe extern "system" {
    fn FileTimeToSystemTime(lp_file_time: *const FILETIME, lp_system_time: *mut SYSTEMTIME) -> i32;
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

fn combine_file_size(high: u32, low: u32) -> u64 {
    ((high as u64) << 32) | (low as u64)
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

    if is_uwp_target(target) {
        return FileMeta {
            name: display_name_from_path(target),
            file_type: "Windows 应用".to_string(),
            location: "Windows 应用".to_string(),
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
        combine_file_size(data.nFileSizeHigh, data.nFileSizeLow)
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

#[cfg(windows)]
const IID_ISHELLITEMIMAGEFACTORY: GUID = GUID::from_u128(0xbcc18b79_ba16_442f_80c4_8a59c30c463b);

#[cfg(windows)]
#[repr(C)]
struct IShellItemImageFactoryVtbl {
    query_interface: unsafe extern "system" fn(
        this: *mut c_void,
        riid: *const GUID,
        ppv: *mut *mut c_void,
    ) -> HRESULT,
    add_ref: unsafe extern "system" fn(this: *mut c_void) -> u32,
    release: unsafe extern "system" fn(this: *mut c_void) -> u32,
    get_image: unsafe extern "system" fn(
        this: *mut c_void,
        size: SIZE,
        flags: SIIGBF,
        phbm: *mut HBITMAP,
    ) -> HRESULT,
}

#[cfg(windows)]
struct ImageFactoryGuard(*mut c_void);

#[cfg(windows)]
impl Drop for ImageFactoryGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                let vtbl = *(self.0 as *const *const IShellItemImageFactoryVtbl);
                ((*vtbl).release)(self.0);
            }
        }
    }
}

#[cfg(windows)]
struct HBitmapGuard(HBITMAP);

#[cfg(windows)]
impl Drop for HBitmapGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                DeleteObject(self.0 as _);
            }
        }
    }
}

#[cfg(windows)]
fn extract_uwp_icon_hicon_in_sta(target: &str, large: bool) -> Option<isize> {
    let target_w = to_wide(target);
    let mut factory_ptr: *mut c_void = std::ptr::null_mut();
    let hr = unsafe {
        SHCreateItemFromParsingName(
            target_w.as_ptr(),
            std::ptr::null_mut(),
            &IID_ISHELLITEMIMAGEFACTORY,
            &mut factory_ptr,
        )
    };
    if hr < 0 || factory_ptr.is_null() {
        return None;
    }
    let factory = ImageFactoryGuard(factory_ptr);

    let px = if large { 64 } else { 32 };
    let size = SIZE { cx: px, cy: px };
    let mut hbm: HBITMAP = std::ptr::null_mut();
    unsafe {
        let vtbl = *(factory.0 as *const *const IShellItemImageFactoryVtbl);
        let hr_icon = ((*vtbl).get_image)(factory.0, size, SIIGBF_ICONONLY, &mut hbm);
        if hr_icon < 0 || hbm.is_null() {
            let hr_fit = ((*vtbl).get_image)(factory.0, size, 0, &mut hbm);
            if hr_fit < 0 || hbm.is_null() {
                return None;
            }
        }
    }
    let hbm_guard = HBitmapGuard(hbm);

    unsafe {
        let mut bm: BITMAP = std::mem::zeroed();
        if GetObjectW(
            hbm_guard.0 as _,
            std::mem::size_of::<BITMAP>() as i32,
            &mut bm as *mut _ as *mut _,
        ) == 0
            || bm.bmWidth <= 0
            || bm.bmHeight <= 0
            || bm.bmWidth > 512
            || bm.bmHeight > 512
        {
            return None;
        }

        let w = bm.bmWidth as usize;
        let h = bm.bmHeight as usize;
        let mask_len = w.div_ceil(16) * 2 * h;
        let mask_bits = vec![0u8; mask_len];
        let mask_bmp = CreateBitmap(
            bm.bmWidth,
            bm.bmHeight,
            1,
            1,
            mask_bits.as_ptr() as *const _,
        );
        if mask_bmp.is_null() {
            return None;
        }
        let mask_guard = HBitmapGuard(mask_bmp);

        let info = ICONINFO {
            fIcon: 1,
            xHotspot: 0,
            yHotspot: 0,
            hbmMask: mask_guard.0,
            hbmColor: hbm_guard.0,
        };
        let hicon = CreateIconIndirect(&info);
        if hicon.is_null() {
            None
        } else {
            Some(hicon as isize)
        }
    }
}

#[cfg(not(windows))]
fn extract_uwp_icon_hicon_in_sta(_target: &str, _large: bool) -> Option<isize> {
    None
}

/// Extracts a shell icon (`HICON` as `isize`) on a thread that already holds a [`ComGuard`] STA
/// apartment. Caller owns the returned handle and should release it with [`destroy_hicon`].
pub fn extract_icon_hicon_in_sta(_com: &ComGuard, target: &str, large: bool) -> Option<isize> {
    if is_uwp_target(target) {
        return extract_uwp_icon_hicon_in_sta(target.trim(), large);
    }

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

fn file_dialog_filter_utf16(exe_filter: bool) -> Vec<u16> {
    let filter_str = if exe_filter {
        "可执行文件 (*.exe;*.lnk;*.bat;*.cmd)\0*.exe;*.lnk;*.bat;*.cmd\0所有文件 (*.*)\0*.*\0\0"
    } else {
        "所有文件 (*.*)\0*.*\0\0"
    };
    filter_str.encode_utf16().collect()
}

/// Opens a Win32 file picker dialog (`GetOpenFileNameW`).
/// When `exe_filter` is true, defaults to executable files (`*.exe;*.lnk;*.bat;*.cmd`).
pub fn pick_file_dialog(hwnd: isize, exe_filter: bool) -> Option<String> {
    let filter_w = file_dialog_filter_utf16(exe_filter);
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

        // Path without parent falls back to target for `location`, and missing Folder sets `is_dir`.
        let bare = "rs_launcher_missing_without_parent.txt";
        let bare_meta = get_file_meta(bare, ShortcutKind::File);
        assert_eq!(bare_meta.location, bare);
        assert_eq!(bare_meta.modified_text, "文件不存在");
        assert!(!bare_meta.is_dir);

        let missing_dir = unique_temp_path("missing_dir", "");
        let missing_dir_meta = get_file_meta(missing_dir.to_str().unwrap(), ShortcutKind::Folder);
        assert!(missing_dir_meta.is_dir);
        assert_eq!(missing_dir_meta.file_type, "文件夹");
        assert_eq!(missing_dir_meta.modified_text, "文件不存在");
        assert_eq!(missing_dir_meta.size_text, "-");
    }

    #[test]
    fn combine_file_size_combines_high_and_low_words() {
        assert_eq!(combine_file_size(0, 0), 0);
        assert_eq!(combine_file_size(0, u32::MAX), u32::MAX as u64);
        assert_eq!(combine_file_size(1, 0), 1u64 << 32);
        assert_eq!(combine_file_size(2, 512), (2u64 << 32) + 512);
        assert_eq!(combine_file_size(u32::MAX, u32::MAX), u64::MAX);
    }

    #[test]
    fn resolve_reveal_action_covers_all_four_branches() {
        let root_dir = unique_temp_path("reveal_root", "");
        fs::create_dir_all(&root_dir).unwrap();
        let root_str = root_dir.to_str().unwrap();

        // 1. Existing directory -> OpenDir(target)
        assert_eq!(
            resolve_reveal_action(root_str),
            RevealAction::OpenDir(root_str.to_string())
        );

        // 2. Existing file -> SelectFile(target)
        let existing_file = root_dir.join("sample.txt");
        fs::write(&existing_file, b"ok").unwrap();
        let file_str = existing_file.to_str().unwrap();
        assert_eq!(
            resolve_reveal_action(file_str),
            RevealAction::SelectFile(file_str.to_string())
        );

        // 3. Missing file with existing parent -> OpenDir(parent)
        let missing_in_root = root_dir.join("missing_child.txt");
        assert_eq!(
            resolve_reveal_action(missing_in_root.to_str().unwrap()),
            RevealAction::OpenDir(root_str.to_string())
        );

        // 4. Missing file with missing parent -> None
        let missing_nested = root_dir.join("no_such_subdir").join("missing.txt");
        assert_eq!(
            resolve_reveal_action(missing_nested.to_str().unwrap()),
            RevealAction::None
        );
        assert_eq!(resolve_reveal_action(""), RevealAction::None);

        let _ = fs::remove_file(&existing_file);
        let _ = fs::remove_dir(&root_dir);
    }

    #[test]
    fn file_dialog_filter_utf16_double_nul_and_pairs() {
        let exe_filter = file_dialog_filter_utf16(true);
        assert!(exe_filter.len() >= 2);
        assert_eq!(&exe_filter[exe_filter.len() - 2..], &[0, 0]);
        let exe_parts: Vec<String> = exe_filter[..exe_filter.len() - 2]
            .split(|&u| u == 0)
            .map(String::from_utf16_lossy)
            .collect();
        assert_eq!(
            exe_parts,
            vec![
                "可执行文件 (*.exe;*.lnk;*.bat;*.cmd)",
                "*.exe;*.lnk;*.bat;*.cmd",
                "所有文件 (*.*)",
                "*.*",
            ]
        );

        let all_filter = file_dialog_filter_utf16(false);
        assert!(all_filter.len() >= 2);
        assert_eq!(&all_filter[all_filter.len() - 2..], &[0, 0]);
        let all_parts: Vec<String> = all_filter[..all_filter.len() - 2]
            .split(|&u| u == 0)
            .map(String::from_utf16_lossy)
            .collect();
        assert_eq!(all_parts, vec!["所有文件 (*.*)", "*.*"]);
    }

    #[test]
    fn resolve_open_command_routes_uwp_through_explorer() {
        let uwp = r"shell:AppsFolder\Microsoft.WindowsTerminal_8wekyb3d8bbwe!App";
        assert_eq!(resolve_open_command(uwp), ("explorer.exe", Some(uwp)));
        assert_eq!(
            resolve_open_command(&format!("  {uwp}  ")),
            ("explorer.exe", Some(uwp))
        );
        assert_eq!(
            resolve_open_command(r"C:\Windows\notepad.exe"),
            (r"C:\Windows\notepad.exe", None)
        );
        assert_eq!(
            resolve_open_command("https://github.com"),
            ("https://github.com", None)
        );
    }

    #[test]
    fn get_file_meta_returns_windows_app_metadata_for_uwp_targets() {
        let uwp = r"shell:AppsFolder\Microsoft.WindowsCalculator_8wekyb3d8bbwe!App";
        let meta = get_file_meta(uwp, ShortcutKind::App);
        assert_eq!(meta.file_type, "Windows 应用");
        assert_eq!(meta.location, "Windows 应用");
        assert_eq!(meta.size_bytes, 0);
        assert_eq!(meta.size_text, "-");
        assert_eq!(meta.modified_text, "-");
        assert!(!meta.is_dir);
    }
}

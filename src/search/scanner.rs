//! Installed application discovery across Start Menu, Desktop, user-configured custom folders
//! (skipping directory reparse points/junctions), Windows Shell `FOLDERID_AppsFolder` packaged
//! UWP/MSIX apps, and optional depth-0 `PATH` directory scanning.

use std::collections::HashSet;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};

#[cfg(any(windows, test))]
use crate::model::APPS_FOLDER_PREFIX;
use crate::model::{
    AppScanSource, AppSettings, ResultSource, SearchResult, ShortcutKind, normalize_target_key,
};

use super::ranking::{is_junk_path, is_launchable_ext, strip_app_ext};

/// Maximum directory recursion depth when scanning Start Menu, Desktop, and custom folders.
const MAX_SCAN_DEPTH: usize = 5;

/// Configuration controlling which application discovery sources [`scan_installed_apps`] inspects.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppScanConfig {
    pub scan_start_menu: bool,
    pub scan_desktop: bool,
    pub scan_uwp_apps: bool,
    pub scan_path_env: bool,
    pub custom_dirs: Vec<PathBuf>,
}

impl Default for AppScanConfig {
    fn default() -> Self {
        Self {
            scan_start_menu: true,
            scan_desktop: true,
            scan_uwp_apps: true,
            scan_path_env: false,
            custom_dirs: Vec::new(),
        }
    }
}

impl AppScanConfig {
    /// Builds an [`AppScanConfig`] from persisted [`AppSettings`] and custom [`AppScanSource`] rows.
    pub fn from_settings(settings: &AppSettings, sources: &[AppScanSource]) -> Self {
        Self {
            scan_start_menu: settings.scan_start_menu,
            scan_desktop: settings.scan_desktop,
            scan_uwp_apps: settings.scan_uwp_apps,
            scan_path_env: settings.scan_path_env,
            custom_dirs: sources
                .iter()
                .filter(|s| s.enabled)
                .map(|s| PathBuf::from(&s.path))
                .collect(),
        }
    }
}

/// Start Menu program directories scanned when `scan_start_menu` is enabled.
pub fn start_menu_scan_dirs() -> Vec<PathBuf> {
    [
        env::var_os("ProgramData")
            .map(|p| PathBuf::from(p).join(r"Microsoft\Windows\Start Menu\Programs")),
        env::var_os("APPDATA")
            .map(|p| PathBuf::from(p).join(r"Microsoft\Windows\Start Menu\Programs")),
    ]
    .into_iter()
    .flatten()
    .collect()
}

/// Desktop directories scanned when `scan_desktop` is enabled.
pub fn desktop_scan_dirs() -> Vec<PathBuf> {
    [
        env::var_os("PUBLIC").map(|p| PathBuf::from(p).join("Desktop")),
        env::var_os("USERPROFILE").map(|p| PathBuf::from(p).join("Desktop")),
    ]
    .into_iter()
    .flatten()
    .collect()
}

/// Directories extracted from the `PATH` environment variable via [`std::env::split_paths`].
pub fn path_env_scan_dirs() -> Vec<PathBuf> {
    env::var_os("PATH")
        .map(|val| {
            env::split_paths(&val)
                .filter(|p| !p.as_os_str().is_empty())
                .collect()
        })
        .unwrap_or_default()
}

/// Default directories scanned for installed applications (no admin rights required).
pub fn default_app_scan_dirs() -> Vec<PathBuf> {
    let mut dirs = start_menu_scan_dirs();
    dirs.extend(desktop_scan_dirs());
    dirs
}

/// Scans enabled built-in folders (Start Menu, Desktop), custom folders, (on Windows) packaged
/// UWP/MSIX apps in `FOLDERID_AppsFolder`, and shallow depth-0 `PATH` directories according to
/// `config`, deduplicating across all sources.
pub fn scan_installed_apps(config: &AppScanConfig) -> Vec<SearchResult> {
    let start_menu = if config.scan_start_menu {
        start_menu_scan_dirs()
    } else {
        Vec::new()
    };
    let desktop = if config.scan_desktop {
        desktop_scan_dirs()
    } else {
        Vec::new()
    };
    let path_dirs = if config.scan_path_env {
        path_env_scan_dirs()
    } else {
        Vec::new()
    };
    #[cfg(windows)]
    let uwp_entries = if config.scan_uwp_apps {
        enumerate_uwp_apps()
    } else {
        Vec::new()
    };
    #[cfg(not(windows))]
    let uwp_entries: Vec<(String, String)> = Vec::new();

    scan_installed_apps_with_sources(config, &start_menu, &desktop, &path_dirs, uwp_entries)
}

fn scan_installed_apps_with_sources(
    config: &AppScanConfig,
    start_menu_dirs: &[PathBuf],
    desktop_dirs: &[PathBuf],
    path_dirs: &[PathBuf],
    uwp_entries: Vec<(String, String)>,
) -> Vec<SearchResult> {
    let mut results = Vec::new();
    let mut seen_targets = HashSet::new();
    let mut seen_names = HashSet::new();

    if config.scan_start_menu {
        scan_dirs_into(
            start_menu_dirs,
            MAX_SCAN_DEPTH,
            &mut seen_targets,
            &mut seen_names,
            &mut results,
        );
    }
    if config.scan_desktop {
        scan_dirs_into(
            desktop_dirs,
            MAX_SCAN_DEPTH,
            &mut seen_targets,
            &mut seen_names,
            &mut results,
        );
    }
    if !config.custom_dirs.is_empty() {
        scan_dirs_into(
            &config.custom_dirs,
            MAX_SCAN_DEPTH,
            &mut seen_targets,
            &mut seen_names,
            &mut results,
        );
    }

    if config.scan_uwp_apps && !uwp_entries.is_empty() {
        #[cfg(any(windows, test))]
        merge_uwp_apps(
            uwp_entries,
            &mut seen_targets,
            &mut seen_names,
            &mut results,
        );
        #[cfg(not(any(windows, test)))]
        let _ = uwp_entries;
    }

    if config.scan_path_env {
        let mut seen_path_dirs = HashSet::new();
        for dir in path_dirs {
            let key = normalize_target_key(&dir.to_string_lossy());
            if key.is_empty() || !seen_path_dirs.insert(key) {
                continue;
            }
            if dir.is_dir() {
                scan_dir_with_max_depth(
                    dir,
                    0,
                    0,
                    &mut seen_targets,
                    &mut seen_names,
                    &mut results,
                );
            }
        }
    }

    results
}

/// Returns `true` for Windows directory symlinks and NTFS junctions (`FILE_ATTRIBUTE_REPARSE_POINT`).
#[cfg(windows)]
fn is_reparse_point_dir(meta: &fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    const FILE_ATTRIBUTE_DIRECTORY: u32 = 0x0010;
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
    let attrs = meta.file_attributes();
    (attrs & FILE_ATTRIBUTE_DIRECTORY) != 0 && (attrs & FILE_ATTRIBUTE_REPARSE_POINT) != 0
}

#[cfg(not(windows))]
fn is_reparse_point_dir(meta: &fs::Metadata) -> bool {
    meta.file_type().is_symlink()
}

/// Scans the given directories recursively for launchable files (`.lnk`, `.url`, `.exe`, `.bat`, `.cmd`).
///
/// Deduplicates by lowercase target path and lowercase display name, keeping the first occurrence.
pub fn scan_dirs_for_apps(dirs: &[PathBuf]) -> Vec<SearchResult> {
    let mut results = Vec::new();
    let mut seen_targets = HashSet::new();
    let mut seen_names = HashSet::new();

    scan_dirs_into(
        dirs,
        MAX_SCAN_DEPTH,
        &mut seen_targets,
        &mut seen_names,
        &mut results,
    );
    results
}

fn scan_dirs_into(
    dirs: &[PathBuf],
    max_depth: usize,
    seen_targets: &mut HashSet<String>,
    seen_names: &mut HashSet<String>,
    results: &mut Vec<SearchResult>,
) {
    for dir in dirs {
        if dir.is_dir() {
            scan_dir_with_max_depth(dir, 0, max_depth, seen_targets, seen_names, results);
        }
    }
}

/// Formats `(display_name, aumid)` pairs from `FOLDERID_AppsFolder` into `SearchResult` rows,
/// deduplicating against already-discovered Win32 entries by target key and lowercase display name.
#[cfg(any(windows, test))]
fn merge_uwp_apps(
    entries: Vec<(String, String)>,
    seen_targets: &mut HashSet<String>,
    seen_names: &mut HashSet<String>,
    out: &mut Vec<SearchResult>,
) {
    let start_len = out.len();

    for (raw_name, raw_aumid) in entries {
        let display_name = raw_name.trim().to_string();
        let aumid = raw_aumid.trim();
        if display_name.is_empty() || aumid.is_empty() {
            continue;
        }
        let target = format!("{APPS_FOLDER_PREFIX}{aumid}");
        let target_key = normalize_target_key(&target);
        let name_key = display_name.to_lowercase();
        if seen_targets.contains(&target_key) || seen_names.contains(&name_key) {
            continue;
        }
        seen_targets.insert(target_key);
        seen_names.insert(name_key);
        out.push(SearchResult {
            id: None,
            name: display_name,
            target,
            kind: ShortcutKind::App,
            source: ResultSource::InstalledApp,
            score: 0,
            use_count: 0,
        });
    }

    out[start_len..].sort_by(|a, b| {
        a.name
            .to_lowercase()
            .cmp(&b.name.to_lowercase())
            .then_with(|| a.target.cmp(&b.target))
    });
}

#[cfg(windows)]
mod uwp_com {
    use std::ffi::c_void;
    use std::ptr::null_mut;

    use windows_sys::Win32::Foundation::{PROPERTYKEY, S_OK};
    use windows_sys::Win32::System::Com::CoTaskMemFree;
    use windows_sys::Win32::UI::Shell::{
        BHID_EnumItems, FOLDERID_AppsFolder, KF_FLAG_DEFAULT, SHGetKnownFolderItem, SIGDN,
        SIGDN_NORMALDISPLAY,
    };
    use windows_sys::core::{GUID, HRESULT};

    use crate::win_shell::ComGuard;

    const IID_ISHELLITEM: GUID = GUID::from_u128(0x43826d1e_e718_42ee_bc55_a1e261c37bfe);
    const IID_ISHELLITEM2: GUID = GUID::from_u128(0x7e9fb0d3_919f_4307_ab2e_9b1860310c93);
    const IID_IENUMSHELLITEMS: GUID = GUID::from_u128(0x70629033_e363_4a28_a567_0db78006e6d7);

    const APP_USER_MODEL_FMTID: GUID = GUID::from_u128(0x9f4c2855_9f79_4b39_a8d0_e1d42de1d5f3);
    const PKEY_APP_USER_MODEL_ID: PROPERTYKEY = PROPERTYKEY {
        fmtid: APP_USER_MODEL_FMTID,
        pid: 5,
    };
    const PKEY_APP_USER_MODEL_PACKAGE_FAMILY_NAME: PROPERTYKEY = PROPERTYKEY {
        fmtid: APP_USER_MODEL_FMTID,
        pid: 17,
    };

    #[repr(C)]
    struct IUnknownVtbl {
        query_interface: unsafe extern "system" fn(
            this: *mut c_void,
            riid: *const GUID,
            ppv: *mut *mut c_void,
        ) -> HRESULT,
        add_ref: unsafe extern "system" fn(this: *mut c_void) -> u32,
        release: unsafe extern "system" fn(this: *mut c_void) -> u32,
    }

    #[repr(C)]
    struct IShellItemVtbl {
        unknown: IUnknownVtbl,
        bind_to_handler: unsafe extern "system" fn(
            this: *mut c_void,
            pbc: *mut c_void,
            bhid: *const GUID,
            riid: *const GUID,
            ppv: *mut *mut c_void,
        ) -> HRESULT,
        get_parent: unsafe extern "system" fn(this: *mut c_void, ppsi: *mut *mut c_void) -> HRESULT,
        get_display_name: unsafe extern "system" fn(
            this: *mut c_void,
            sigdn_name: SIGDN,
            ppsz_name: *mut *mut u16,
        ) -> HRESULT,
        get_attributes: unsafe extern "system" fn(
            this: *mut c_void,
            sfgao_mask: u32,
            psfgao_attribs: *mut u32,
        ) -> HRESULT,
        compare: unsafe extern "system" fn(
            this: *mut c_void,
            psi: *mut c_void,
            hint: u32,
            pi_order: *mut i32,
        ) -> HRESULT,
    }

    #[repr(C)]
    struct IShellItem2Vtbl {
        shell_item: IShellItemVtbl,
        get_property_store: *const c_void,
        get_property_store_with_create_object: *const c_void,
        get_property_store_for_keys: *const c_void,
        get_property_description_list: *const c_void,
        update: *const c_void,
        get_property: *const c_void,
        get_clsid: *const c_void,
        get_file_time: *const c_void,
        get_int32: *const c_void,
        get_string: unsafe extern "system" fn(
            this: *mut c_void,
            key: *const PROPERTYKEY,
            ppsz: *mut *mut u16,
        ) -> HRESULT,
    }

    #[repr(C)]
    struct IEnumShellItemsVtbl {
        unknown: IUnknownVtbl,
        next: unsafe extern "system" fn(
            this: *mut c_void,
            celt: u32,
            rgelt: *mut *mut c_void,
            pcelt_fetched: *mut u32,
        ) -> HRESULT,
        skip: unsafe extern "system" fn(this: *mut c_void, celt: u32) -> HRESULT,
        reset: unsafe extern "system" fn(this: *mut c_void) -> HRESULT,
        clone: unsafe extern "system" fn(this: *mut c_void, ppenum: *mut *mut c_void) -> HRESULT,
    }

    struct ComPtr(*mut c_void);

    impl ComPtr {
        unsafe fn query_interface(&self, riid: &GUID) -> Option<Self> {
            if self.0.is_null() {
                return None;
            }
            let vtbl = unsafe { *(self.0 as *const *const IUnknownVtbl) };
            let mut out: *mut c_void = null_mut();
            let hr = unsafe { ((*vtbl).query_interface)(self.0, riid, &mut out) };
            if hr >= 0 && !out.is_null() {
                Some(Self(out))
            } else {
                None
            }
        }
    }

    impl Drop for ComPtr {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    let vtbl = *(self.0 as *const *const IUnknownVtbl);
                    ((*vtbl).release)(self.0);
                }
            }
        }
    }

    unsafe fn read_and_free_cotaskmem_wstr(ptr: *mut u16) -> String {
        if ptr.is_null() {
            return String::new();
        }
        let mut len = 0usize;
        while unsafe { *ptr.add(len) } != 0 {
            len += 1;
        }
        let slice = unsafe { std::slice::from_raw_parts(ptr, len) };
        let text = String::from_utf16_lossy(slice);
        unsafe {
            CoTaskMemFree(ptr as *const c_void);
        }
        text
    }

    unsafe fn get_shell_item2_string(item2: &ComPtr, key: &PROPERTYKEY) -> Option<String> {
        let vtbl = unsafe { *(item2.0 as *const *const IShellItem2Vtbl) };
        let mut raw: *mut u16 = null_mut();
        let hr = unsafe { ((*vtbl).get_string)(item2.0, key, &mut raw) };
        if hr < 0 || raw.is_null() {
            return None;
        }
        let s = unsafe { read_and_free_cotaskmem_wstr(raw) };
        let trimmed = s.trim();
        if trimmed.is_empty() {
            None
        } else {
            Some(trimmed.to_string())
        }
    }

    unsafe fn get_shell_item_display_name(item: &ComPtr) -> Option<String> {
        let vtbl = unsafe { *(item.0 as *const *const IShellItemVtbl) };
        let mut raw: *mut u16 = null_mut();
        let hr = unsafe { ((*vtbl).get_display_name)(item.0, SIGDN_NORMALDISPLAY, &mut raw) };
        if hr < 0 || raw.is_null() {
            return None;
        }
        let s = unsafe { read_and_free_cotaskmem_wstr(raw) };
        let trimmed = s.trim();
        if trimmed.is_empty() {
            None
        } else {
            Some(trimmed.to_string())
        }
    }

    /// Enumerates packaged UWP/MSIX apps from `FOLDERID_AppsFolder` inside a COM STA apartment.
    pub(super) fn enumerate_uwp_apps() -> Vec<(String, String)> {
        let _com = ComGuard::init_sta();
        let mut results = Vec::new();

        let mut folder_ptr: *mut c_void = null_mut();
        let hr = unsafe {
            SHGetKnownFolderItem(
                &FOLDERID_AppsFolder,
                KF_FLAG_DEFAULT,
                null_mut(),
                &IID_ISHELLITEM,
                &mut folder_ptr,
            )
        };
        if hr < 0 || folder_ptr.is_null() {
            return results;
        }
        let folder = ComPtr(folder_ptr);

        let mut enum_ptr: *mut c_void = null_mut();
        let hr_enum = unsafe {
            let vtbl = *(folder.0 as *const *const IShellItemVtbl);
            ((*vtbl).bind_to_handler)(
                folder.0,
                null_mut(),
                &BHID_EnumItems,
                &IID_IENUMSHELLITEMS,
                &mut enum_ptr,
            )
        };
        if hr_enum < 0 || enum_ptr.is_null() {
            return results;
        }
        let enumerator = ComPtr(enum_ptr);

        loop {
            let mut item_ptr: *mut c_void = null_mut();
            let mut fetched: u32 = 0;
            let hr_next = unsafe {
                let vtbl = *(enumerator.0 as *const *const IEnumShellItemsVtbl);
                ((*vtbl).next)(enumerator.0, 1, &mut item_ptr, &mut fetched)
            };
            if hr_next != S_OK || fetched == 0 || item_ptr.is_null() {
                break;
            }
            let item = ComPtr(item_ptr);

            let Some(item2) = (unsafe { item.query_interface(&IID_ISHELLITEM2) }) else {
                continue;
            };
            // Only keep packaged UWP/MSIX apps (which carry a PackageFamilyName); classic Win32
            // Start Menu entries are already scanned from the filesystem directories.
            if unsafe { get_shell_item2_string(&item2, &PKEY_APP_USER_MODEL_PACKAGE_FAMILY_NAME) }
                .is_none()
            {
                continue;
            }
            let Some(aumid) = (unsafe { get_shell_item2_string(&item2, &PKEY_APP_USER_MODEL_ID) })
            else {
                continue;
            };
            let Some(name) = (unsafe { get_shell_item_display_name(&item) }) else {
                continue;
            };
            results.push((name, aumid));
        }

        results
    }
}

#[cfg(windows)]
use uwp_com::enumerate_uwp_apps;

fn scan_dir_with_max_depth(
    dir: &Path,
    depth: usize,
    max_depth: usize,
    seen_targets: &mut HashSet<String>,
    seen_names: &mut HashSet<String>,
    out: &mut Vec<SearchResult>,
) {
    if depth > max_depth {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    paths.sort();

    for path in paths {
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if is_reparse_point_dir(&meta) {
            continue;
        }
        if meta.is_dir() {
            if depth < max_depth {
                scan_dir_with_max_depth(&path, depth + 1, max_depth, seen_targets, seen_names, out);
            }
            continue;
        }
        let Some(file_name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if !is_launchable_ext(file_name) {
            continue;
        }
        let path_str = path.to_string_lossy().into_owned();
        if is_junk_path(&path_str) {
            continue;
        }
        let target_key = normalize_target_key(&path_str);
        let display_name = strip_app_ext(file_name).trim().to_string();
        if display_name.is_empty() {
            continue;
        }
        let name_key = display_name.to_lowercase();
        if seen_targets.contains(&target_key) || seen_names.contains(&name_key) {
            continue;
        }
        let kind = if file_name
            .as_bytes()
            .last_chunk::<4>()
            .is_some_and(|e| e.eq_ignore_ascii_case(b".url"))
        {
            ShortcutKind::Url
        } else {
            ShortcutKind::App
        };
        seen_targets.insert(target_key);
        seen_names.insert(name_key);
        out.push(SearchResult {
            id: None,
            name: display_name,
            target: path_str,
            kind,
            source: ResultSource::InstalledApp,
            score: 0,
            use_count: 0,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn scan_dirs_for_apps_filters_and_deduplicates() {
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = env::temp_dir().join(format!("launcher_search_test_{unique}"));
        let dir1 = root.join("start_menu");
        let dir2 = root.join("desktop");
        fs::create_dir_all(dir1.join("sub")).unwrap();
        fs::create_dir_all(&dir2).unwrap();

        fs::write(dir1.join("Alpha.lnk"), b"").unwrap();
        fs::write(dir1.join("sub").join("Beta.url"), b"").unwrap();
        fs::write(dir1.join("readme.txt"), b"").unwrap();
        fs::write(dir2.join("alpha.lnk"), b"").unwrap();
        fs::write(dir2.join("Gamma.exe"), b"").unwrap();

        let apps = scan_dirs_for_apps(&[dir1, dir2]);
        let names: Vec<&str> = apps.iter().map(|a| a.name.as_str()).collect();
        assert_eq!(names, vec!["Alpha", "Beta", "Gamma"]);
        assert_eq!(apps[1].kind, ShortcutKind::Url);
        assert_eq!(apps[2].kind, ShortcutKind::App);

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn merge_uwp_apps_formats_targets_deduplicates_and_matches_search() {
        let mut seen_targets = HashSet::new();
        let mut seen_names = HashSet::new();
        let mut out = Vec::new();

        // Pre-existing Win32 Start Menu entry.
        let win32_target = r"C:\ProgramData\Microsoft\Windows\Start Menu\Programs\Notepad.lnk";
        seen_targets.insert(normalize_target_key(win32_target));
        seen_names.insert("notepad".to_string());
        out.push(SearchResult {
            id: None,
            name: "Notepad".to_string(),
            target: win32_target.to_string(),
            kind: ShortcutKind::App,
            source: ResultSource::InstalledApp,
            score: 0,
            use_count: 0,
        });

        let uwp_entries = vec![
            (
                "Windows Terminal".to_string(),
                "Microsoft.WindowsTerminal_8wekyb3d8bbwe!App".to_string(),
            ),
            (
                "计算器".to_string(),
                "Microsoft.WindowsCalculator_8wekyb3d8bbwe!App".to_string(),
            ),
            // Duplicate name against Win32 entry should be skipped.
            (
                "notepad".to_string(),
                "Microsoft.WindowsNotepad_8wekyb3d8bbwe!App".to_string(),
            ),
            // Duplicate AUMID with different casing should be skipped.
            (
                "Terminal Dup".to_string(),
                "microsoft.windowsterminal_8wekyb3d8bbwe!app".to_string(),
            ),
            // Empty name or AUMID should be skipped.
            ("   ".to_string(), "Empty.Name!App".to_string()),
            ("Empty Aumid".to_string(), "   ".to_string()),
        ];

        merge_uwp_apps(uwp_entries, &mut seen_targets, &mut seen_names, &mut out);

        assert_eq!(out.len(), 3);
        let wt = out
            .iter()
            .find(|r| r.name == "Windows Terminal")
            .expect("Windows Terminal included");
        assert_eq!(
            wt.target,
            r"shell:AppsFolder\Microsoft.WindowsTerminal_8wekyb3d8bbwe!App"
        );
        assert_eq!(wt.kind, ShortcutKind::App);
        assert_eq!(wt.source, ResultSource::InstalledApp);

        let calc = out
            .iter()
            .find(|r| r.name == "计算器")
            .expect("Calculator included");
        assert_eq!(
            calc.target,
            r"shell:AppsFolder\Microsoft.WindowsCalculator_8wekyb3d8bbwe!App"
        );

        // Verify English, Chinese, and pinyin initials all match via search_instant.
        let (en_hits, _) = crate::search::search_instant("terminal", &[], &[], &out, &[], 10);
        assert!(en_hits.iter().any(|r| r.target == wt.target));

        let (zh_hits, _) = crate::search::search_instant("计算器", &[], &[], &out, &[], 10);
        assert!(zh_hits.iter().any(|r| r.target == calc.target));

        let (py_hits, _) = crate::search::search_instant("jsq", &[], &[], &out, &[], 10);
        assert!(py_hits.iter().any(|r| r.target == calc.target));
    }

    #[test]
    fn app_scan_config_respects_toggles_custom_dirs_depth0_path_and_dedup_precedence() {
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = env::temp_dir().join(format!("launcher_scan_cfg_test_{unique}"));
        let start_menu = root.join("start_menu");
        let desktop = root.join("desktop");
        let custom_enabled = root.join("custom_enabled");
        let custom_disabled = root.join("custom_disabled");
        let path_dir = root.join("path_bin");

        fs::create_dir_all(&start_menu).unwrap();
        fs::create_dir_all(&desktop).unwrap();
        fs::create_dir_all(custom_enabled.join("nested")).unwrap();
        fs::create_dir_all(&custom_disabled).unwrap();
        fs::create_dir_all(path_dir.join("sub")).unwrap();

        fs::write(start_menu.join("SharedApp.lnk"), b"").unwrap();
        fs::write(start_menu.join("StartOnly.lnk"), b"").unwrap();
        fs::write(desktop.join("DesktopOnly.lnk"), b"").unwrap();
        fs::write(custom_enabled.join("PortableTool.exe"), b"").unwrap();
        fs::write(custom_enabled.join("nested").join("NestedBat.bat"), b"").unwrap();
        fs::write(custom_disabled.join("DisabledApp.exe"), b"").unwrap();
        fs::write(path_dir.join("rg.exe"), b"").unwrap();
        fs::write(path_dir.join("SharedApp.exe"), b"").unwrap();
        fs::write(path_dir.join("sub").join("DeepPathTool.exe"), b"").unwrap();
        fs::write(path_dir.join("notes.txt"), b"").unwrap();

        let settings = AppSettings {
            scan_start_menu: true,
            scan_desktop: false,
            scan_uwp_apps: true,
            scan_path_env: true,
            ..AppSettings::default()
        };
        let sources = vec![
            AppScanSource {
                id: 1,
                path: custom_enabled.to_string_lossy().into_owned(),
                enabled: true,
                sort_order: 0,
            },
            AppScanSource {
                id: 2,
                path: custom_disabled.to_string_lossy().into_owned(),
                enabled: false,
                sort_order: 1,
            },
        ];
        let cfg = AppScanConfig::from_settings(&settings, &sources);
        assert_eq!(cfg.custom_dirs, vec![custom_enabled.clone()]);

        let uwp = vec![
            (
                "Terminal".to_string(),
                "Microsoft.WindowsTerminal_8wekyb3d8bbwe!App".to_string(),
            ),
            ("SharedApp".to_string(), "Dup.SharedApp!App".to_string()),
        ];

        let apps = scan_installed_apps_with_sources(
            &cfg,
            std::slice::from_ref(&start_menu),
            std::slice::from_ref(&desktop),
            &[path_dir.clone(), path_dir.clone()],
            uwp,
        );
        let names: Vec<&str> = apps.iter().map(|a| a.name.as_str()).collect();

        // Start Menu, enabled custom folder (including nested), UWP, and depth-0 PATH included.
        assert!(names.contains(&"SharedApp"));
        assert!(names.contains(&"StartOnly"));
        assert!(names.contains(&"PortableTool"));
        assert!(names.contains(&"NestedBat"));
        assert!(names.contains(&"Terminal"));
        assert!(names.contains(&"rg"));

        // Disabled Desktop, disabled custom folder, and depth-1 PATH subdirectory excluded.
        assert!(!names.contains(&"DesktopOnly"));
        assert!(!names.contains(&"DisabledApp"));
        assert!(!names.contains(&"DeepPathTool"));
        assert!(!names.contains(&"notes"));

        // Start Menu takes deduplication precedence over UWP and PATH for "SharedApp".
        let shared = apps.iter().find(|a| a.name == "SharedApp").unwrap();
        assert!(
            shared.target.ends_with("SharedApp.lnk"),
            "expected Start Menu entry to win deduplication, got {}",
            shared.target
        );

        // Disabling PATH and UWP excludes them cleanly.
        let cfg_off = AppScanConfig {
            scan_start_menu: false,
            scan_desktop: true,
            scan_uwp_apps: false,
            scan_path_env: false,
            custom_dirs: Vec::new(),
        };
        let apps_off = scan_installed_apps_with_sources(
            &cfg_off,
            &[start_menu],
            &[desktop],
            &[path_dir],
            vec![(
                "Terminal".to_string(),
                "Microsoft.WindowsTerminal!App".to_string(),
            )],
        );
        let names_off: Vec<&str> = apps_off.iter().map(|a| a.name.as_str()).collect();
        assert_eq!(names_off, vec!["DesktopOnly"]);

        let _ = fs::remove_dir_all(&root);
    }
}

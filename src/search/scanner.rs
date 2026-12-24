use std::collections::HashSet;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use crate::model::{ResultSource, SearchResult, ShortcutKind, normalize_target_key};

use super::ranking::{is_junk_path, is_launchable_ext, strip_app_ext};

/// Maximum directory recursion depth when scanning Start Menu / Desktop.
const MAX_SCAN_DEPTH: usize = 5;

/// Default directories scanned for installed applications (no admin rights required).
pub fn default_app_scan_dirs() -> Vec<PathBuf> {
    let candidates = [
        env::var_os("ProgramData").map(|p| PathBuf::from(p).join(r"Microsoft\Windows\Start Menu\Programs")),
        env::var_os("APPDATA").map(|p| PathBuf::from(p).join(r"Microsoft\Windows\Start Menu\Programs")),
        env::var_os("PUBLIC").map(|p| PathBuf::from(p).join("Desktop")),
        env::var_os("USERPROFILE").map(|p| PathBuf::from(p).join("Desktop")),
    ];
    candidates.into_iter().flatten().collect()
}

/// Scans Start Menu and Desktop folders for launchable files and deduplicates them.
pub fn scan_installed_apps() -> Vec<SearchResult> {
    let dirs = default_app_scan_dirs();
    scan_dirs_for_apps(&dirs)
}

/// Scans the given directories recursively for launchable files (`.lnk`, `.url`, `.exe`, `.bat`, `.cmd`).
///
/// Deduplicates by lowercase target path and lowercase display name, keeping the first occurrence.
pub fn scan_dirs_for_apps(dirs: &[PathBuf]) -> Vec<SearchResult> {
    let mut results = Vec::new();
    let mut seen_targets = HashSet::new();
    let mut seen_names = HashSet::new();

    for dir in dirs {
        if dir.is_dir() {
            scan_dir_recursive(dir, 0, &mut seen_targets, &mut seen_names, &mut results);
        }
    }
    results
}

fn scan_dir_recursive(
    dir: &Path,
    depth: usize,
    seen_targets: &mut HashSet<String>,
    seen_names: &mut HashSet<String>,
    out: &mut Vec<SearchResult>,
) {
    if depth > MAX_SCAN_DEPTH {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    paths.sort();

    for path in paths {
        if path.is_dir() {
            scan_dir_recursive(&path, depth + 1, seen_targets, seen_names, out);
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
}

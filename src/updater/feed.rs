//! Update feed client reading `update.json` from the latest GitHub Release.

use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

#[cfg(windows)]
use std::os::windows::process::CommandExt;

use super::types::{UpdateInfo, current_version, is_newer_version};
use super::verify::{RELEASE_SIGNING_PUBLIC_KEY, verify_manifest_signature};
#[cfg(windows)]
use crate::win_shell::format::CREATE_NO_WINDOW;

pub const MANIFEST_URL: &str =
    "https://github.com/ID-VerNe/rs-launcher/releases/latest/download/update.json";

/// Official GitHub hosts permitted for release asset downloads and release pages.
const ALLOWED_RELEASE_HOSTS: &[&str] = &[
    "github.com",
    "objects.githubusercontent.com",
    "release-assets.githubusercontent.com",
    "github-releases.githubusercontent.com",
];

const FALLBACK_CURL_PATH: &str = r"C:\Windows\System32\curl.exe";

/// Resolves `%SystemRoot%\System32\curl.exe` (falling back to `C:\Windows\System32\curl.exe`)
/// to prevent `PATH` / CWD binary hijacking when spawning `curl.exe`.
pub fn system_curl_path() -> PathBuf {
    let root = std::env::var_os("SystemRoot");
    system_curl_path_from(root.as_deref())
}

pub(crate) fn system_curl_path_from(system_root: Option<&OsStr>) -> PathBuf {
    match system_root {
        Some(root) if !root.is_empty() => PathBuf::from(root).join("System32").join("curl.exe"),
        _ => PathBuf::from(FALLBACK_CURL_PATH),
    }
}

/// Error returned by [`curl_download_to_file`], distinguishing spawn failures
/// from non-zero `curl.exe` exit statuses.
#[derive(Debug)]
pub(crate) enum CurlDownloadError {
    Spawn(std::io::Error),
    NonZeroStatus,
}

fn build_curl_download_command(
    url: &str,
    dest: &Path,
    max_time_secs: u64,
    user_agent: &str,
) -> Command {
    let max_time = max_time_secs.to_string();
    let mut cmd = Command::new(system_curl_path());
    cmd.args([
        "-fsSL",
        "--proto",
        "=https",
        "--proto-redir",
        "=https",
        "--max-time",
        &max_time,
        "-A",
        user_agent,
    ])
    .arg("-o")
    .arg(dest)
    .args(["--", url]);
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);
    cmd
}

fn run_curl_command(mut cmd: Command) -> Result<(), CurlDownloadError> {
    let status = cmd.status().map_err(CurlDownloadError::Spawn)?;
    if status.success() {
        Ok(())
    } else {
        Err(CurlDownloadError::NonZeroStatus)
    }
}

/// Downloads an HTTPS `url` to `dest` via system `curl.exe` with hardened flags
/// (`--proto =https --proto-redir =https --`) and `CREATE_NO_WINDOW` on Windows.
pub(crate) fn curl_download_to_file(
    url: &str,
    dest: &Path,
    max_time_secs: u64,
    user_agent: &str,
) -> Result<(), CurlDownloadError> {
    run_curl_command(build_curl_download_command(
        url,
        dest,
        max_time_secs,
        user_agent,
    ))
}

/// Validates that `url` uses `https://`, contains no userinfo or control characters,
/// uses the default HTTPS port, and targets an official GitHub release host.
pub fn is_allowed_release_url(url: &str) -> bool {
    if url.bytes().any(|b| b <= 0x20 || b == 0x7f) {
        return false;
    }
    let Some(rest) = url.strip_prefix("https://") else {
        return false;
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    if authority.is_empty() || authority.contains('@') {
        return false;
    }
    let host_raw = match authority.split_once(':') {
        Some((h, "443")) => h,
        Some(_) => return false,
        None => authority,
    };
    if host_raw.is_empty()
        || host_raw.starts_with('.')
        || host_raw.ends_with('.')
        || host_raw.contains("..")
    {
        return false;
    }
    let host = host_raw.to_ascii_lowercase();
    if !host
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'.')
    {
        return false;
    }
    ALLOWED_RELEASE_HOSTS.iter().any(|&allowed| {
        host == allowed
            || host
                .strip_suffix(allowed)
                .is_some_and(|prefix| prefix.ends_with('.'))
    })
}

static MANIFEST_TMP_SEQ: AtomicU64 = AtomicU64::new(0);

/// Finds the value slice starting immediately after `:` for a top-level `key` inside a JSON object.
fn find_top_level_value<'a>(json: &'a str, key: &str) -> Option<&'a str> {
    let bytes = json.as_bytes();
    let mut i = 0usize;
    // Skip leading whitespace.
    while i < bytes.len() && bytes[i].is_ascii_whitespace() {
        i += 1;
    }
    if i >= bytes.len() || bytes[i] != b'{' {
        return None;
    }
    i += 1;
    let mut depth = 1usize;
    let mut in_str = false;
    let mut escape = false;

    while i < bytes.len() {
        let b = bytes[i];
        if in_str {
            if escape {
                escape = false;
            } else if b == b'\\' {
                escape = true;
            } else if b == b'"' {
                in_str = false;
            }
            i += 1;
            continue;
        }
        match b {
            b'"' => {
                if depth == 1 {
                    // Candidate key at object top level.
                    let key_start = i + 1;
                    let mut j = key_start;
                    let mut esc = false;
                    while j < bytes.len() {
                        let c = bytes[j];
                        if esc {
                            esc = false;
                        } else if c == b'\\' {
                            esc = true;
                        } else if c == b'"' {
                            break;
                        }
                        j += 1;
                    }
                    if j >= bytes.len() {
                        return None;
                    }
                    let raw_key = &json[key_start..j];
                    let mut k = j + 1;
                    while k < bytes.len() && bytes[k].is_ascii_whitespace() {
                        k += 1;
                    }
                    if k < bytes.len() && bytes[k] == b':' {
                        if raw_key == key {
                            return Some(json[k + 1..].trim_start());
                        }
                        i = k + 1;
                        continue;
                    }
                    i = j + 1;
                    continue;
                }
                in_str = true;
            }
            b'{' | b'[' => depth += 1,
            b'}' | b']' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return None;
                }
            }
            _ => {}
        }
        i += 1;
    }
    None
}

fn parse_hex4(chars: &mut std::str::Chars<'_>) -> Option<u16> {
    let mut val: u16 = 0;
    for _ in 0..4 {
        let c = chars.next()?;
        let d = c.to_digit(16)? as u16;
        val = (val << 4) | d;
    }
    Some(val)
}

/// Minimal top-level JSON string extractor (handles standard escapes and `\uXXXX` incl. surrogates).
pub(crate) fn extract_json_str(json: &str, key: &str) -> Option<String> {
    let after_quote = find_top_level_value(json, key)?.strip_prefix('"')?;
    let mut out = String::new();
    let mut chars = after_quote.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => match chars.next()? {
                '"' => out.push('"'),
                '\\' => out.push('\\'),
                '/' => out.push('/'),
                'b' => out.push('\x08'),
                'f' => out.push('\x0c'),
                'n' => out.push('\n'),
                'r' => out.push('\r'),
                't' => out.push('\t'),
                'u' => {
                    let code = parse_hex4(&mut chars)?;
                    if (0xD800..=0xDBFF).contains(&code) {
                        if chars.next()? != '\\' || chars.next()? != 'u' {
                            return None;
                        }
                        let low = parse_hex4(&mut chars)?;
                        let ch = char::decode_utf16([code, low]).next()?.ok()?;
                        out.push(ch);
                    } else {
                        out.push(char::from_u32(code as u32)?);
                    }
                }
                other => out.push(other),
            },
            '"' => return Some(out),
            other => out.push(other),
        }
    }
    None
}

pub(crate) fn extract_json_u64(json: &str, key: &str) -> Option<u64> {
    let after_colon = find_top_level_value(json, key)?;
    let digits: String = after_colon
        .chars()
        .take_while(|c| c.is_ascii_digit())
        .collect();
    digits.parse().ok()
}

fn extract_object_slice<'a>(json: &'a str, key: &str) -> Option<&'a str> {
    let slice = find_top_level_value(json, key)?;
    if !slice.starts_with('{') {
        return None;
    }
    let mut depth = 0usize;
    let mut in_str = false;
    let mut escape = false;
    for (i, b) in slice.bytes().enumerate() {
        if in_str {
            if escape {
                escape = false;
            } else if b == b'\\' {
                escape = true;
            } else if b == b'"' {
                in_str = false;
            }
            continue;
        }
        match b {
            b'"' => in_str = true,
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(&slice[..=i]);
                }
            }
            _ => {}
        }
    }
    None
}

/// Sanitizes an installer filename so it can never escape the `updates/` folder.
pub fn sanitize_asset_name(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.contains(['/', '\\', ':', '*', '?', '"', '<', '>', '|'])
        || trimmed.contains("..")
        || !trimmed.to_ascii_lowercase().ends_with(".exe")
    {
        return None;
    }
    Some(trimmed.to_string())
}

/// Parses an `update.json` manifest string into `UpdateInfo`, enforcing
/// `RELEASE_SIGNING_PUBLIC_KEY` verification when a pinned public key is configured.
pub fn parse_manifest(json: &str) -> Option<UpdateInfo> {
    parse_manifest_with_key(json, RELEASE_SIGNING_PUBLIC_KEY.as_ref())
}

/// Parses an `update.json` manifest string into `UpdateInfo`, optionally requiring a valid
/// Ed25519 signature verified against `public_key`.
pub fn parse_manifest_with_key(json: &str, public_key: Option<&[u8; 32]>) -> Option<UpdateInfo> {
    let version = extract_json_str(json, "version")?;
    let html_url = extract_json_str(json, "html_url").unwrap_or_default();
    if !html_url.is_empty() && !is_allowed_release_url(&html_url) {
        return None;
    }
    let notes = extract_json_str(json, "notes").unwrap_or_default();
    let installer_obj = extract_object_slice(json, "installer")?;
    let raw_name = extract_json_str(installer_obj, "name")?;
    let installer_name = sanitize_asset_name(&raw_name)?;
    let installer_url = extract_json_str(installer_obj, "url")?;
    if !is_allowed_release_url(&installer_url) {
        return None;
    }
    let installer_sha256 = extract_json_str(installer_obj, "sha256")
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()))?;

    if let Some(pk) = public_key {
        let signed_obj = extract_object_slice(json, "signed")?;
        let signed_sums = extract_json_str(signed_obj, "sums")?;
        let signed_sig = extract_json_str(signed_obj, "sig")?;
        verify_manifest_signature(
            &version,
            &installer_name,
            &installer_sha256,
            &signed_sums,
            &signed_sig,
            pk,
        )
        .ok()?;
    }

    Some(UpdateInfo {
        version,
        html_url,
        installer_name,
        installer_url,
        installer_sha256: Some(installer_sha256),
        notes,
    })
}

fn fetch_manifest_json(url: &str) -> Result<String, String> {
    if !is_allowed_release_url(url) {
        return Err("更新清单 URL 不在允许的域名白名单内".to_string());
    }
    let seq = MANIFEST_TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp = std::env::temp_dir().join(format!(
        "rs_launcher_manifest_{}_{}.json",
        std::process::id(),
        seq
    ));
    let content = match curl_download_to_file(url, &tmp, 12, "rs-launcher-updater") {
        Ok(()) => fs::read_to_string(&tmp).map_err(|e| format!("读取更新清单失败: {e}")),
        Err(CurlDownloadError::Spawn(e)) => return Err(format!("无法启动 curl: {e}")),
        Err(CurlDownloadError::NonZeroStatus) => Err("无法获取更新信息".to_string()),
    };
    let _ = fs::remove_file(&tmp);
    content
}

/// Checks GitHub Releases for a newer version than `current_version()`.
pub fn check_for_updates() -> Result<Option<UpdateInfo>, String> {
    let body = fetch_manifest_json(MANIFEST_URL)?;
    let info = parse_manifest(&body).ok_or_else(|| "更新清单格式无效".to_string())?;
    if is_newer_version(&info.version, current_version()) {
        Ok(Some(info))
    } else {
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r###"{
      "schema": 1,
      "version": "2026.1224.102500",
      "tag": "v2026.1224.102500",
      "html_url": "https://github.com/ID-VerNe/rs-launcher/releases/tag/v2026.1224.102500",
      "notes": "## Changes\n\n- feat: updater",
      "installer": {
        "name": "rs-launcher-setup-2026.1224.102500.exe",
        "size": 4123456,
        "sha256": "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
        "url": "https://github.com/ID-VerNe/rs-launcher/releases/download/v2026.1224.102500/rs-launcher-setup-2026.1224.102500.exe"
      }
    }"###;

    #[test]
    fn parse_manifest_extracts_all_fields() {
        let info = parse_manifest_with_key(SAMPLE, None).unwrap();
        assert_eq!(info.version, "2026.1224.102500");
        assert_eq!(
            info.installer_name,
            "rs-launcher-setup-2026.1224.102500.exe"
        );
        assert!(info.installer_sha256.is_some());
        assert!(info.notes.contains("updater"));
    }

    #[test]
    fn parse_manifest_rejects_unsigned_by_default() {
        assert!(RELEASE_SIGNING_PUBLIC_KEY.is_some());
        assert!(parse_manifest(SAMPLE).is_none());
    }

    #[test]
    fn sanitize_asset_name_rejects_traversal() {
        assert!(sanitize_asset_name("../evil.exe").is_none());
        assert!(sanitize_asset_name(r"a\b.exe").is_none());
        assert!(sanitize_asset_name("readme.txt").is_none());
        assert_eq!(
            sanitize_asset_name("rs-launcher-setup-1.0.exe").as_deref(),
            Some("rs-launcher-setup-1.0.exe")
        );
    }

    #[test]
    fn parse_manifest_requires_valid_sha256() {
        let missing = SAMPLE.replace(
            r#""sha256": "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef","#,
            "",
        );
        assert!(parse_manifest_with_key(&missing, None).is_none());

        let short = SAMPLE.replace(
            "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
            "deadbeef",
        );
        assert!(parse_manifest_with_key(&short, None).is_none());
    }

    #[test]
    fn extract_json_str_ignores_nested_and_decodes_unicode() {
        let json = r#"{"notes":"decoy \"version\": \"99.0.0\" \u4e2d\u0026\uD83D\uDE00","version":"1.2.3"}"#;
        assert_eq!(extract_json_str(json, "version").as_deref(), Some("1.2.3"));
        let notes = extract_json_str(json, "notes").unwrap();
        assert!(notes.contains("中&😀"));
    }

    #[test]
    fn release_url_allowlist_enforces_https_and_exact_hosts() {
        assert!(is_allowed_release_url(
            "https://github.com/ID-VerNe/rs-launcher/releases/download/v1/setup.exe"
        ));
        assert!(is_allowed_release_url(
            "https://objects.githubusercontent.com/github-production-release-asset/foo"
        ));
        assert!(is_allowed_release_url(
            "https://release-assets.githubusercontent.com/path/to/setup.exe"
        ));
        assert!(is_allowed_release_url(
            "https://github-releases.githubusercontent.com/path/to/setup.exe"
        ));
        assert!(is_allowed_release_url(
            "https://sub.github.com:443/ID-VerNe/rs-launcher"
        ));

        // Reject non-HTTPS, spoofed hosts, userinfo, non-443 ports, and whitespace.
        assert!(!is_allowed_release_url("http://github.com/a/b"));
        assert!(!is_allowed_release_url("https://evilgithub.com/a/b"));
        assert!(!is_allowed_release_url("https://github.com.evil.com/a/b"));
        assert!(!is_allowed_release_url("https://github.com@evil.com/a/b"));
        assert!(!is_allowed_release_url("https://user:pass@github.com/a/b"));
        assert!(!is_allowed_release_url("https://github.com:8443/a/b"));
        assert!(!is_allowed_release_url("https://evil.com/setup.exe"));
        assert!(!is_allowed_release_url("https://github.com/a b"));
    }

    #[test]
    fn parse_manifest_rejects_untrusted_installer_and_html_urls() {
        let bad_installer = SAMPLE.replace(
            "https://github.com/ID-VerNe/rs-launcher/releases/download/",
            "https://evilgithub.com/ID-VerNe/rs-launcher/releases/download/",
        );
        assert!(parse_manifest_with_key(&bad_installer, None).is_none());

        let bad_html = SAMPLE.replace(
            "https://github.com/ID-VerNe/rs-launcher/releases/tag/",
            "https://evil.example.com/releases/tag/",
        );
        assert!(parse_manifest_with_key(&bad_html, None).is_none());
    }

    #[test]
    fn system_curl_path_resolves_system_root_or_fallback() {
        let custom = system_curl_path_from(Some(OsStr::new(r"D:\Win")));
        assert_eq!(
            custom,
            PathBuf::from(r"D:\Win").join("System32").join("curl.exe")
        );

        let fallback_none = system_curl_path_from(None);
        assert_eq!(fallback_none, PathBuf::from(FALLBACK_CURL_PATH));

        let fallback_empty = system_curl_path_from(Some(OsStr::new("")));
        assert_eq!(fallback_empty, PathBuf::from(FALLBACK_CURL_PATH));
    }

    #[test]
    fn build_curl_download_command_sets_hardened_args_in_order() {
        let dest = Path::new("/tmp/rs_launcher_test_out.bin");
        let url = "https://github.com/ID-VerNe/rs-launcher/releases/latest/download/update.json";
        let cmd = build_curl_download_command(url, dest, 12, "rs-launcher-updater");

        assert_eq!(cmd.get_program(), system_curl_path().as_os_str());
        let args: Vec<&OsStr> = cmd.get_args().collect();
        assert_eq!(
            args,
            vec![
                OsStr::new("-fsSL"),
                OsStr::new("--proto"),
                OsStr::new("=https"),
                OsStr::new("--proto-redir"),
                OsStr::new("=https"),
                OsStr::new("--max-time"),
                OsStr::new("12"),
                OsStr::new("-A"),
                OsStr::new("rs-launcher-updater"),
                OsStr::new("-o"),
                dest.as_os_str(),
                OsStr::new("--"),
                OsStr::new(url),
            ]
        );
    }

    #[test]
    fn run_curl_command_distinguishes_spawn_failure_and_exit_status() {
        let missing = std::env::temp_dir().join(format!(
            "rs_launcher_nonexistent_curl_{}",
            std::process::id()
        ));
        let spawn_err = run_curl_command(Command::new(&missing));
        assert!(matches!(spawn_err, Err(CurlDownloadError::Spawn(_))));

        #[cfg(windows)]
        let (ok_cmd, fail_cmd) = {
            let mut ok = Command::new("cmd");
            ok.args(["/C", "exit", "0"]);
            let mut fail = Command::new("cmd");
            fail.args(["/C", "exit", "1"]);
            (ok, fail)
        };
        #[cfg(not(windows))]
        let (ok_cmd, fail_cmd) = {
            let mut ok = Command::new("sh");
            ok.args(["-c", "exit 0"]);
            let mut fail = Command::new("sh");
            fail.args(["-c", "exit 1"]);
            (ok, fail)
        };

        assert!(run_curl_command(ok_cmd).is_ok());
        assert!(matches!(
            run_curl_command(fail_cmd),
            Err(CurlDownloadError::NonZeroStatus)
        ));
    }

    #[test]
    fn parse_manifest_with_key_requires_signed_block() {
        let dummy_key = [0u8; 32];
        assert!(parse_manifest_with_key(SAMPLE, Some(&dummy_key)).is_none());
    }

    #[test]
    fn parse_manifest_with_key_verifies_ed25519_and_sums_binding() {
        // RFC 8032 test vector 1 public key; signature generated with scripts/generate_update_manifest.py format.
        let pk: [u8; 32] = [
            0xd7, 0x5a, 0x98, 0x01, 0x82, 0xb1, 0x0a, 0xb7, 0xd5, 0x4b, 0xfe, 0xd3, 0xc9, 0x64,
            0x07, 0x3a, 0x0e, 0xe1, 0x72, 0xf3, 0xda, 0xa6, 0x23, 0x25, 0xaf, 0x02, 0x1a, 0x68,
            0xf7, 0x07, 0x51, 0x1a,
        ];
        let signed_manifest = r###"{
          "schema": 1,
          "version": "2026.1224.102500",
          "tag": "v2026.1224.102500",
          "html_url": "https://github.com/ID-VerNe/rs-launcher/releases/tag/v2026.1224.102500",
          "notes": "## Changes\n\n- feat: updater",
          "installer": {
            "name": "rs-launcher-setup-2026.1224.102500.exe",
            "size": 4123456,
            "sha256": "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
            "url": "https://github.com/ID-VerNe/rs-launcher/releases/download/v2026.1224.102500/rs-launcher-setup-2026.1224.102500.exe"
          },
          "signed": {
            "sums": "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef  rs-launcher-setup-2026.1224.102500.exe\n",
            "sig": "BpT/M/vCTKFeTOsnysRnL96xQGC34boNm/nKuak+7EzPQCy1Su8uF9/EOVEDgsaWA/G6gQfcsY9SIcoRuzmpBg=="
          }
        }"###;

        // Valid signed manifest succeeds.
        let info = parse_manifest_with_key(signed_manifest, Some(&pk)).unwrap();
        assert_eq!(info.version, "2026.1224.102500");

        // Tampering with version breaks signature verification.
        let bad_version = signed_manifest.replace(
            r#""version": "2026.1224.102500""#,
            r#""version": "2026.1224.102501""#,
        );
        assert!(parse_manifest_with_key(&bad_version, Some(&pk)).is_none());

        // Swapping installer.sha256 while keeping the signed block untouched fails binding check.
        let swapped_sha = signed_manifest.replacen(
            "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
            "fedcba9876543210fedcba9876543210fedcba9876543210fedcba9876543210",
            1,
        );
        assert!(parse_manifest_with_key(&swapped_sha, Some(&pk)).is_none());

        // Corrupting signature fails verification.
        let bad_sig = signed_manifest.replace("BpT/M/vCTKFe", "ApT/M/vCTKFe");
        assert!(parse_manifest_with_key(&bad_sig, Some(&pk)).is_none());

        // Manifest signed with a non-matching key is rejected by default parse_manifest.
        assert!(parse_manifest(signed_manifest).is_none());
    }
}

//! Installer download, SHA-256 verification, and atomic staging into `updates/`.

use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;

#[cfg(windows)]
use std::os::windows::process::CommandExt;

use sha2::{Digest, Sha256};

use super::feed::{is_allowed_release_url, sanitize_asset_name, system_curl_path};
use super::state::{cleanup_old_downloads, updates_dir};
use super::types::UpdateInfo;
#[cfg(windows)]
use crate::win_shell::format::CREATE_NO_WINDOW;
use crate::win_shell::format::move_file_replace;

/// Computes lowercase hex SHA-256 digest of a file.
pub fn sha256_file(path: &Path) -> Result<String, String> {
    let mut file = File::open(path).map_err(|e| format!("打开文件失败: {e}"))?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = file
            .read(&mut buf)
            .map_err(|e| format!("读取文件失败: {e}"))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(format!("{:x}", hasher.finalize()))
}

/// Downloads `info.installer_url` to `%LOCALAPPDATA%\rs-launcher\updates\`, verifies SHA-256
/// when present in the manifest, and atomically renames `.part` to the final `.exe`.
pub fn download_and_verify(info: &UpdateInfo) -> Result<PathBuf, String> {
    let installer_name = sanitize_asset_name(&info.installer_name)
        .ok_or_else(|| "无效的安装包文件名".to_string())?;
    if !is_allowed_release_url(&info.installer_url) {
        return Err("安装包下载地址不在允许的域名白名单内".to_string());
    }
    let expected = info
        .installer_sha256
        .as_deref()
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()))
        .ok_or_else(|| "更新清单缺少有效的 SHA-256 校验值，已取消安装".to_string())?;

    let dir = updates_dir();
    fs::create_dir_all(&dir).map_err(|e| format!("创建更新目录失败: {e}"))?;
    let final_path = dir.join(&installer_name);
    let part_path = dir.join(format!("{installer_name}.part"));

    let _ = fs::remove_file(&part_path);
    let mut cmd = Command::new(system_curl_path());
    cmd.args([
        "-fsSL",
        "--proto",
        "=https",
        "--proto-redir",
        "=https",
        "--max-time",
        "180",
        "-A",
        "rs-launcher-updater",
        "-o",
        &part_path.to_string_lossy(),
        "--",
        &info.installer_url,
    ]);
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);
    let ok = cmd
        .status()
        .map_err(|e| format!("启动下载失败: {e}"))?
        .success();
    if !ok {
        let _ = fs::remove_file(&part_path);
        return Err("下载安装包失败".to_string());
    }

    let actual = sha256_file(&part_path)?;
    if actual != expected {
        let _ = fs::remove_file(&part_path);
        return Err("SHA-256 校验失败，已删除损坏文件".to_string());
    }

    move_file_replace(&part_path, &final_path).map_err(|e| {
        let _ = fs::remove_file(&part_path);
        format!("保存安装包失败: {e}")
    })?;
    cleanup_old_downloads(&dir, Some(&installer_name));
    Ok(final_path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha256_file_matches_known_digest() {
        let p =
            std::env::temp_dir().join(format!("rs_launcher_sha_test_{}.bin", std::process::id()));
        fs::write(&p, b"abc").unwrap();
        let digest = sha256_file(&p).unwrap();
        let _ = fs::remove_file(&p);
        assert_eq!(
            digest,
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn download_and_verify_rejects_traversal_and_untrusted_url() {
        let valid_sha = "0".repeat(64);
        let traversal = UpdateInfo {
            version: "1.0.0".to_string(),
            html_url: "https://github.com/ID-VerNe/rs-launcher/releases/tag/v1.0.0".to_string(),
            installer_name: r"..\evil.exe".to_string(),
            installer_url:
                "https://github.com/ID-VerNe/rs-launcher/releases/download/v1.0.0/setup.exe"
                    .to_string(),
            installer_sha256: Some(valid_sha.clone()),
            notes: String::new(),
        };
        assert!(download_and_verify(&traversal).is_err());

        let bad_url = UpdateInfo {
            version: "1.0.0".to_string(),
            html_url: "https://github.com/ID-VerNe/rs-launcher/releases/tag/v1.0.0".to_string(),
            installer_name: "rs-launcher-setup-1.0.0.exe".to_string(),
            installer_url: "https://evilgithub.com/setup.exe".to_string(),
            installer_sha256: Some(valid_sha),
            notes: String::new(),
        };
        assert!(download_and_verify(&bad_url).is_err());
    }
}

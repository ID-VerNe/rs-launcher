//! Installer download, SHA-256 verification, and atomic staging into `updates/`.

use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;

#[cfg(windows)]
use std::os::windows::process::CommandExt;

use sha2::{Digest, Sha256};

use super::state::{cleanup_old_downloads, updates_dir};
use super::types::UpdateInfo;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Computes lowercase hex SHA-256 digest of a file.
pub fn sha256_file(path: &Path) -> Result<String, String> {
    let mut file = File::open(path).map_err(|e| format!("打开文件失败: {e}"))?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = file.read(&mut buf).map_err(|e| format!("读取文件失败: {e}"))?;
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
    let dir = updates_dir();
    fs::create_dir_all(&dir).map_err(|e| format!("创建更新目录失败: {e}"))?;
    let final_path = dir.join(&info.installer_name);
    let part_path = dir.join(format!("{}.part", info.installer_name));

    let _ = fs::remove_file(&part_path);
    let mut cmd = Command::new("curl.exe");
    cmd.args([
        "-fsSL",
        "--max-time",
        "180",
        "-A",
        "rs-launcher-updater",
        "-o",
        &part_path.to_string_lossy(),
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

    if let Some(expected) = &info.installer_sha256 {
        let actual = sha256_file(&part_path)?;
        if actual != *expected {
            let _ = fs::remove_file(&part_path);
            return Err("SHA-256 校验失败，已删除损坏文件".to_string());
        }
    }

    if final_path.exists() {
        let _ = fs::remove_file(&final_path);
    }
    fs::rename(&part_path, &final_path).map_err(|e| format!("保存安装包失败: {e}"))?;
    cleanup_old_downloads(&dir, Some(&info.installer_name));
    Ok(final_path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha256_file_matches_known_digest() {
        let p = std::env::temp_dir().join(format!("rs_launcher_sha_test_{}.bin", std::process::id()));
        fs::write(&p, b"abc").unwrap();
        let digest = sha256_file(&p).unwrap();
        let _ = fs::remove_file(&p);
        assert_eq!(
            digest,
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }
}

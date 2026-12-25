//! Lightweight disk-backed icon cache (`%LOCALAPPDATA%\rs-launcher\icon_cache`).
//!
//! Stores extracted 32-bit BGRA `HICON` bitmaps so subsequent launches render real icons on
//! frame 0 without waiting for `SHGetFileInfoW` / COM shell link resolution.

#![allow(unsafe_op_in_unsafe_fn)]

use std::fs;
use std::mem::{size_of, zeroed};
use std::path::{Path, PathBuf};
use std::ptr::null_mut;

use windows_sys::Win32::Graphics::Gdi::{
    BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, CreateBitmap, CreateCompatibleDC, DIB_RGB_COLORS,
    DeleteDC, DeleteObject, GetDIBits, GetObjectW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateIconIndirect, GetIconInfo, HICON, ICONINFO,
};

const MAGIC: &[u8; 4] = b"IC32";
const HEADER_LEN: usize = 12;

/// Default icon cache directory under `%LOCALAPPDATA%\rs-launcher\icon_cache`.
pub fn default_cache_dir() -> PathBuf {
    crate::db::default_data_dir().join("icon_cache")
}

/// Deterministic 64-bit FNV-1a hash of normalized target path and icon size tier.
pub fn cache_key(target: &str, large: bool) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    let prime: u64 = 0x0000_0100_0000_01b3;
    for b in crate::model::normalize_target_key(target).bytes() {
        hash ^= b as u64;
        hash = hash.wrapping_mul(prime);
    }
    hash ^= u8::from(large) as u64;
    hash = hash.wrapping_mul(prime);
    format!("{hash:016x}")
}

fn cache_file(dir: &Path, target: &str, large: bool) -> PathBuf {
    dir.join(format!("{}.ic32", cache_key(target, large)))
}

/// Serializes `(width, height, bgra_bytes)` into the `IC32` binary format.
pub fn encode_ic32(width: u32, height: u32, bgra: &[u8]) -> Option<Vec<u8>> {
    let expected = (width as usize)
        .checked_mul(height as usize)?
        .checked_mul(4)?;
    if width == 0 || height == 0 || bgra.len() != expected {
        return None;
    }
    let mut out = Vec::with_capacity(HEADER_LEN + expected);
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&width.to_le_bytes());
    out.extend_from_slice(&height.to_le_bytes());
    out.extend_from_slice(bgra);
    Some(out)
}

/// Parses an `IC32` binary blob into `(width, height, bgra_slice)`.
pub fn decode_ic32(buf: &[u8]) -> Option<(u32, u32, &[u8])> {
    if buf.len() < HEADER_LEN || &buf[..4] != MAGIC {
        return None;
    }
    let w = u32::from_le_bytes(buf[4..8].try_into().ok()?);
    let h = u32::from_le_bytes(buf[8..12].try_into().ok()?);
    if w == 0 || h == 0 || w > 512 || h > 512 {
        return None;
    }
    let expected = (w as usize).checked_mul(h as usize)?.checked_mul(4)?;
    if buf.len() != HEADER_LEN + expected {
        return None;
    }
    Some((w, h, &buf[HEADER_LEN..]))
}

/// Loads a cached `HICON` from disk if present and valid.
pub fn load_hicon(dir: &Path, target: &str, large: bool) -> Option<isize> {
    let bytes = fs::read(cache_file(dir, target, large)).ok()?;
    let (w, h, bgra) = decode_ic32(&bytes)?;
    unsafe {
        let color_bmp = CreateBitmap(w as i32, h as i32, 1, 32, bgra.as_ptr() as *const _);
        if color_bmp.is_null() {
            return None;
        }
        let mask_len = (w as usize).div_ceil(16) * 2 * h as usize;
        let mask_bits = vec![0u8; mask_len];
        let mask_bmp = CreateBitmap(w as i32, h as i32, 1, 1, mask_bits.as_ptr() as *const _);
        if mask_bmp.is_null() {
            DeleteObject(color_bmp as _);
            return None;
        }
        let info = ICONINFO {
            fIcon: 1,
            xHotspot: 0,
            yHotspot: 0,
            hbmMask: mask_bmp,
            hbmColor: color_bmp,
        };
        let hicon = CreateIconIndirect(&info);
        DeleteObject(color_bmp as _);
        DeleteObject(mask_bmp as _);
        if hicon.is_null() {
            None
        } else {
            Some(hicon as isize)
        }
    }
}

/// Saves an `HICON`'s 32-bit BGRA bitmap to the disk cache.
pub fn save_hicon(dir: &Path, target: &str, large: bool, hicon: isize) -> bool {
    if hicon == 0 {
        return false;
    }
    unsafe {
        let mut ii: ICONINFO = zeroed();
        if GetIconInfo(hicon as HICON, &mut ii) == 0 {
            return false;
        }
        let color_bmp = ii.hbmColor;
        let mask_bmp = ii.hbmMask;
        let mut saved = false;

        if !color_bmp.is_null() {
            let mut bm: BITMAP = zeroed();
            if GetObjectW(
                color_bmp as _,
                size_of::<BITMAP>() as i32,
                &mut bm as *mut _ as *mut _,
            ) != 0
                && bm.bmWidth > 0
                && bm.bmHeight > 0
                && bm.bmWidth <= 512
                && bm.bmHeight <= 512
            {
                let w = bm.bmWidth as u32;
                let h = bm.bmHeight as u32;
                let mut bi: BITMAPINFO = zeroed();
                bi.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
                bi.bmiHeader.biWidth = bm.bmWidth;
                bi.bmiHeader.biHeight = -bm.bmHeight; // top-down
                bi.bmiHeader.biPlanes = 1;
                bi.bmiHeader.biBitCount = 32;
                bi.bmiHeader.biCompression = BI_RGB;

                let mut bgra = vec![0u8; (w * h * 4) as usize];
                let dc = CreateCompatibleDC(null_mut());
                if !dc.is_null() {
                    let lines = GetDIBits(
                        dc,
                        color_bmp,
                        0,
                        h,
                        bgra.as_mut_ptr() as *mut _,
                        &mut bi,
                        DIB_RGB_COLORS,
                    );
                    DeleteDC(dc);
                    if lines > 0 {
                        // Skip legacy mask-only icons (e.g. some folder icons) whose 32-bit BGRA
                        // alpha channel is all zero; otherwise rebuilding with a blank mask draws
                        // them as a solid white rectangle.
                        let has_alpha = bgra.as_chunks::<4>().0.iter().any(|px| px[3] != 0);
                        if has_alpha && let Some(blob) = encode_ic32(w, h, &bgra) {
                            saved = crate::win_shell::format::write_atomic(
                                &cache_file(dir, target, large),
                                &blob,
                            )
                            .is_ok();
                        }
                    }
                }
            }
        }

        if !color_bmp.is_null() {
            DeleteObject(color_bmp as _);
        }
        if !mask_bmp.is_null() {
            DeleteObject(mask_bmp as _);
        }
        saved
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cache_key_is_case_insensitive_and_separates_sizes() {
        let k1 = cache_key(r"C:\Program Files\App.exe", true);
        let k2 = cache_key(r"c:\program files\app.exe", true);
        let k3 = cache_key(r"c:\program files\app.exe", false);
        assert_eq!(k1, k2);
        assert_ne!(k1, k3);
        assert_eq!(k1.len(), 16);

        let uwp1 = cache_key(
            r"shell:AppsFolder\Microsoft.WindowsTerminal_8wekyb3d8bbwe!App",
            true,
        );
        let uwp2 = cache_key(
            r"  SHELL:APPSFOLDER/microsoft.windowsterminal_8wekyb3d8bbwe!app\  ",
            true,
        );
        let uwp_small = cache_key(
            r"shell:AppsFolder\Microsoft.WindowsTerminal_8wekyb3d8bbwe!App",
            false,
        );
        assert_eq!(uwp1, uwp2);
        assert_ne!(uwp1, uwp_small);
    }

    #[test]
    fn encode_decode_ic32_roundtrip_and_rejects_corrupt() {
        let pixels = vec![0x11u8, 0x22, 0x33, 0xFF, 0x44, 0x55, 0x66, 0x80];
        let blob = encode_ic32(2, 1, &pixels).unwrap();
        let (w, h, decoded) = decode_ic32(&blob).unwrap();
        assert_eq!((w, h), (2, 1));
        assert_eq!(decoded, pixels.as_slice());

        assert!(encode_ic32(0, 1, &[]).is_none());
        assert!(encode_ic32(2, 1, &[1, 2, 3]).is_none());
        assert!(decode_ic32(b"BAD!").is_none());
        assert!(decode_ic32(&blob[..blob.len() - 1]).is_none());
    }
}

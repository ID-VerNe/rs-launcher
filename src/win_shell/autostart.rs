//! Autostart management under `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`.

use std::ptr::null_mut;

use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS, GetLastError};
use windows_sys::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_READ, KEY_SET_VALUE, REG_SZ, RegCloseKey, RegDeleteValueW,
    RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
};

use super::format::to_wide;

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";

struct RegKeyGuard(HKEY);

impl Drop for RegKeyGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                RegCloseKey(self.0);
            }
        }
    }
}

fn open_run_key(access: u32) -> Result<RegKeyGuard, u32> {
    let subkey_w = to_wide(RUN_KEY);
    let mut hkey: HKEY = null_mut();
    let status =
        unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, subkey_w.as_ptr(), 0, access, &mut hkey) };
    if status == ERROR_SUCCESS {
        Ok(RegKeyGuard(hkey))
    } else {
        Err(status)
    }
}

fn is_valid_reg_sz(status: u32, data_type: u32, data_len: u32) -> bool {
    status == ERROR_SUCCESS && data_type == REG_SZ && data_len > 2
}

fn format_autostart_command(exe_path: &str) -> String {
    if exe_path.starts_with('"') {
        exe_path.to_string()
    } else {
        format!("\"{exe_path}\"")
    }
}

/// Checks whether an autostart entry exists for `app_name` in `HKCU\...\Run`.
pub fn is_autostart_enabled(app_name: &str) -> bool {
    let Ok(guard) = open_run_key(KEY_READ) else {
        return false;
    };
    let name_w = to_wide(app_name);
    let mut data_type: u32 = 0;
    let mut data_len: u32 = 0;
    let status = unsafe {
        RegQueryValueExW(
            guard.0,
            name_w.as_ptr(),
            null_mut(),
            &mut data_type,
            null_mut(),
            &mut data_len,
        )
    };
    is_valid_reg_sz(status, data_type, data_len)
}

/// Enables or disables autostart for `app_name` in `HKCU\...\Run`.
pub fn set_autostart(app_name: &str, exe_path: &str, enable: bool) -> Result<(), String> {
    let guard = open_run_key(KEY_SET_VALUE)
        .map_err(|code| format!("无法打开开机自启配置（错误码 {code}）"))?;
    let name_w = to_wide(app_name);

    if enable {
        let cmd = format_autostart_command(exe_path);
        let cmd_w = to_wide(&cmd);
        let byte_len = (cmd_w.len() * 2) as u32;
        let status = unsafe {
            RegSetValueExW(
                guard.0,
                name_w.as_ptr(),
                0,
                REG_SZ,
                cmd_w.as_ptr() as *const u8,
                byte_len,
            )
        };
        if status == ERROR_SUCCESS {
            Ok(())
        } else {
            let last = unsafe { GetLastError() };
            Err(format!("无法写入开机自启（错误码 {status}/{last}）"))
        }
    } else {
        let status = unsafe { RegDeleteValueW(guard.0, name_w.as_ptr()) };
        if status == ERROR_SUCCESS || status == ERROR_FILE_NOT_FOUND {
            Ok(())
        } else {
            Err(format!("无法移除开机自启（错误码 {status}）"))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_autostart_command_quotes_unquoted_and_preserves_quoted() {
        assert_eq!(
            format_autostart_command(r"C:\Apps\launcher.exe"),
            r#""C:\Apps\launcher.exe""#
        );
        assert_eq!(
            format_autostart_command(r"C:\Program Files\rs-launcher\launcher.exe"),
            r#""C:\Program Files\rs-launcher\launcher.exe""#
        );
        assert_eq!(
            format_autostart_command(r#""C:\Program Files\rs-launcher\launcher.exe""#),
            r#""C:\Program Files\rs-launcher\launcher.exe""#
        );
        assert_eq!(
            format_autostart_command(r#""C:\Program Files\rs-launcher\launcher.exe" --silent"#),
            r#""C:\Program Files\rs-launcher\launcher.exe" --silent"#
        );
    }

    #[test]
    fn is_valid_reg_sz_checks_status_type_and_length_boundary() {
        assert!(!is_valid_reg_sz(ERROR_SUCCESS, REG_SZ, 0));
        assert!(!is_valid_reg_sz(ERROR_SUCCESS, REG_SZ, 1));
        assert!(!is_valid_reg_sz(ERROR_SUCCESS, REG_SZ, 2));
        assert!(is_valid_reg_sz(ERROR_SUCCESS, REG_SZ, 3));
        assert!(is_valid_reg_sz(ERROR_SUCCESS, REG_SZ, 4));
        assert!(is_valid_reg_sz(ERROR_SUCCESS, REG_SZ, 64));

        assert!(!is_valid_reg_sz(ERROR_FILE_NOT_FOUND, REG_SZ, 64));
        assert!(!is_valid_reg_sz(ERROR_SUCCESS, REG_SZ + 1, 64));
    }
}

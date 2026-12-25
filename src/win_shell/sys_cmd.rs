//! Native Win32 system command execution (power, session, and Recycle Bin actions).
//!
//! All calls are intended to run on a background worker thread so the UI thread and
//! `WH_KEYBOARD_LL` hook never block.

/// Executes a built-in `sys:` command using native Win32 APIs (no `cmd.exe` window).
#[cfg(windows)]
pub fn execute_sys_command(target: &str) -> Result<(), String> {
    use std::ptr::{null, null_mut};

    use windows_sys::Win32::System::Power::{
        IsPwrHibernateAllowed, IsPwrSuspendAllowed, SetSuspendState,
    };
    use windows_sys::Win32::System::Shutdown::{
        EWX_LOGOFF, EWX_POWEROFF, EWX_REBOOT, EWX_SHUTDOWN, ExitWindowsEx, LockWorkStation,
        SHTDN_REASON_MAJOR_OTHER,
    };
    use windows_sys::Win32::UI::Shell::{
        SHERB_NOCONFIRMATION, SHERB_NOPROGRESSUI, SHERB_NOSOUND, SHEmptyRecycleBinW,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    const E_UNEXPECTED: i32 = -2147418113; // 0x8000FFFF (returned when Recycle Bin is already empty)

    match target {
        "sys:lock" => {
            if unsafe { LockWorkStation() } != 0 {
                Ok(())
            } else {
                Err("锁屏失败".to_string())
            }
        }
        "sys:sleep" => {
            if !unsafe { IsPwrSuspendAllowed() } {
                return Err("当前系统不支持或已禁用睡眠".to_string());
            }
            if unsafe { SetSuspendState(false, false, false) } {
                Ok(())
            } else {
                Err("进入睡眠失败".to_string())
            }
        }
        "sys:hibernate" => {
            if !unsafe { IsPwrHibernateAllowed() } {
                return Err("当前系统未启用休眠功能".to_string());
            }
            if unsafe { SetSuspendState(true, false, false) } {
                Ok(())
            } else {
                Err("进入休眠失败".to_string())
            }
        }
        "sys:restart" => {
            enable_shutdown_privilege()?;
            if unsafe { ExitWindowsEx(EWX_REBOOT, SHTDN_REASON_MAJOR_OTHER) } != 0 {
                Ok(())
            } else {
                Err("重启失败".to_string())
            }
        }
        "sys:shutdown" => {
            enable_shutdown_privilege()?;
            if unsafe { ExitWindowsEx(EWX_SHUTDOWN | EWX_POWEROFF, SHTDN_REASON_MAJOR_OTHER) } != 0
            {
                Ok(())
            } else {
                Err("关机失败".to_string())
            }
        }
        "sys:signout" => {
            if unsafe { ExitWindowsEx(EWX_LOGOFF, SHTDN_REASON_MAJOR_OTHER) } != 0 {
                Ok(())
            } else {
                Err("注销失败".to_string())
            }
        }
        "sys:recycle-open" => {
            let res = super::shell::shell_execute(
                0,
                "open",
                "shell:RecycleBinFolder",
                None,
                None,
                SW_SHOWNORMAL,
            );
            if res > 32 {
                Ok(())
            } else {
                Err("打开回收站失败".to_string())
            }
        }
        "sys:recycle-empty" => {
            let hr = unsafe {
                SHEmptyRecycleBinW(
                    null_mut(),
                    null(),
                    SHERB_NOCONFIRMATION | SHERB_NOPROGRESSUI | SHERB_NOSOUND,
                )
            };
            if hr == 0 || hr == E_UNEXPECTED {
                Ok(())
            } else {
                Err("清空回收站失败".to_string())
            }
        }
        _ => Err("未知的系统命令".to_string()),
    }
}

#[cfg(windows)]
fn enable_shutdown_privilege() -> Result<(), String> {
    use std::mem::zeroed;
    use std::ptr::{null, null_mut};

    use windows_sys::Win32::Foundation::{
        CloseHandle, ERROR_NOT_ALL_ASSIGNED, GetLastError, HANDLE, LUID,
    };
    use windows_sys::Win32::Security::{
        AdjustTokenPrivileges, LUID_AND_ATTRIBUTES, LookupPrivilegeValueW, SE_PRIVILEGE_ENABLED,
        SE_SHUTDOWN_NAME, TOKEN_ADJUST_PRIVILEGES, TOKEN_PRIVILEGES, TOKEN_QUERY,
    };
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

    struct HandleGuard(HANDLE);
    impl Drop for HandleGuard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    CloseHandle(self.0);
                }
            }
        }
    }

    let mut token: HANDLE = null_mut();
    let opened = unsafe {
        OpenProcessToken(
            GetCurrentProcess(),
            TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY,
            &mut token,
        )
    };
    if opened == 0 {
        return Err("无法打开进程令牌以获取关机权限".to_string());
    }
    let _guard = HandleGuard(token);

    let mut luid: LUID = unsafe { zeroed() };
    if unsafe { LookupPrivilegeValueW(null(), SE_SHUTDOWN_NAME, &mut luid) } == 0 {
        return Err("无法查询 SE_SHUTDOWN_NAME 权限".to_string());
    }

    let tp = TOKEN_PRIVILEGES {
        PrivilegeCount: 1,
        Privileges: [LUID_AND_ATTRIBUTES {
            Luid: luid,
            Attributes: SE_PRIVILEGE_ENABLED,
        }],
    };
    if unsafe { AdjustTokenPrivileges(token, 0, &tp, 0, null_mut(), null_mut()) } == 0 {
        return Err("获取关机权限失败".to_string());
    }
    if unsafe { GetLastError() } == ERROR_NOT_ALL_ASSIGNED {
        return Err("当前进程未获得关机权限（SE_SHUTDOWN_NAME）".to_string());
    }
    Ok(())
}

#[cfg(not(windows))]
pub fn execute_sys_command(_target: &str) -> Result<(), String> {
    Err("仅支持 Windows 系统".to_string())
}

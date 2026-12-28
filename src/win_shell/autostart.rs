//! Autostart management via Windows Task Scheduler.
//!
//! `launcher.exe` carries a `requireAdministrator` manifest. Windows silently refuses to
//! start an elevated executable from `HKCU\...\Run` at logon (Explorer's `CreateProcess`
//! fails with `ERROR_ELEVATION_REQUIRED` / 740 and UAC cannot prompt during logon), so
//! autostart is registered as a Task Scheduler logon task with `RunLevel=HighestAvailable`
//! instead. The Task Scheduler service performs the elevation without a UAC prompt.
//!
//! Task definitions are written as UTF-16LE XML and registered through
//! `%SystemRoot%\System32\schtasks.exe` (`/Create /XML ... /F`), pinned to an absolute
//! path so `PATH` cannot hijack the lookup. The legacy `HKCU\...\Run` value written by
//! pre-Task-Scheduler releases is removed whenever autostart is toggled or registered.

use std::ffi::OsStr;
use std::fs;
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

use windows_sys::Win32::Foundation::ERROR_SUCCESS;
use windows_sys::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE, RegCloseKey, RegDeleteValueW, RegOpenKeyExW,
};

use super::format::{CREATE_NO_WINDOW, to_wide};

const LEGACY_RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const SCHTASKS_FALLBACK_PATH: &str = r"C:\Windows\System32\schtasks.exe";

static TASK_XML_SEQ: AtomicU64 = AtomicU64::new(0);

/// Resolves `%SystemRoot%\System32\schtasks.exe` (falling back to
/// `C:\Windows\System32\schtasks.exe`) to prevent `PATH` / CWD binary hijacking.
fn system_schtasks_path() -> PathBuf {
    system_schtasks_path_from(std::env::var_os("SystemRoot").as_deref())
}

fn system_schtasks_path_from(system_root: Option<&OsStr>) -> PathBuf {
    match system_root {
        Some(root) if !root.is_empty() => PathBuf::from(root).join("System32").join("schtasks.exe"),
        _ => PathBuf::from(SCHTASKS_FALLBACK_PATH),
    }
}

fn schtasks_output(args: &[&OsStr]) -> std::io::Result<std::process::Output> {
    let mut cmd = Command::new(system_schtasks_path());
    cmd.args(args).creation_flags(CREATE_NO_WINDOW).output()
}

fn task_exists(app_name: &str) -> bool {
    schtasks_output(&[
        OsStr::new("/Query"),
        OsStr::new("/TN"),
        OsStr::new(app_name),
    ])
    .map(|out| out.status.success())
    .unwrap_or(false)
}

/// Checks whether the autostart logon task for `app_name` exists.
pub fn is_autostart_enabled(app_name: &str) -> bool {
    task_exists(app_name)
}

/// Registers or removes the logon Task Scheduler autostart task for `app_name`.
///
/// `exe_path` is the path of the executable to launch (surrounding quotes are stripped).
/// The legacy `HKCU\...\Run` value is always cleared once the task operation succeeds.
pub fn set_autostart(app_name: &str, exe_path: &str, enable: bool) -> Result<(), String> {
    if enable {
        create_or_update_task(app_name, exe_path)?;
    } else {
        delete_task(app_name)?;
    }
    // Pre-Task-Scheduler releases wrote a `requireAdministrator` entry to HKCU\...\Run,
    // which Windows never starts at logon. Remove it so the two mechanisms cannot diverge.
    remove_legacy_run_value(app_name);
    Ok(())
}

fn create_or_update_task(app_name: &str, exe_path: &str) -> Result<(), String> {
    let exe_path = normalize_exe_path(exe_path);
    if exe_path.is_empty() {
        return Err("无法确定程序路径".to_string());
    }
    let user_id = current_user_id()?;
    let xml = build_task_xml(app_name, exe_path, &user_id);
    let xml_path = temp_task_xml_path();
    fs::write(&xml_path, encode_task_xml(&xml))
        .map_err(|e| format!("写入临时自启任务配置失败：{e}"))?;
    let result = schtasks_output(&[
        OsStr::new("/Create"),
        OsStr::new("/TN"),
        OsStr::new(app_name),
        OsStr::new("/XML"),
        xml_path.as_os_str(),
        OsStr::new("/F"),
    ]);
    let _ = fs::remove_file(&xml_path);
    match result {
        Ok(out) if out.status.success() => Ok(()),
        Ok(out) => Err(format!(
            "无法创建开机自启任务（错误码 {}）",
            out.status.code().unwrap_or(-1)
        )),
        Err(e) => Err(format!("无法运行任务计划程序命令：{e}")),
    }
}

fn delete_task(app_name: &str) -> Result<(), String> {
    match schtasks_output(&[
        OsStr::new("/Query"),
        OsStr::new("/TN"),
        OsStr::new(app_name),
    ]) {
        Ok(out) if out.status.success() => {}
        Ok(_) => return Ok(()),
        Err(e) => return Err(format!("无法运行任务计划程序命令：{e}")),
    }
    let out = schtasks_output(&[
        OsStr::new("/Delete"),
        OsStr::new("/TN"),
        OsStr::new(app_name),
        OsStr::new("/F"),
    ])
    .map_err(|e| format!("无法运行任务计划程序命令：{e}"))?;
    if out.status.success() {
        Ok(())
    } else {
        Err(format!(
            "无法删除开机自启任务（错误码 {}）",
            out.status.code().unwrap_or(-1)
        ))
    }
}

fn remove_legacy_run_value(app_name: &str) {
    let subkey_w = to_wide(LEGACY_RUN_KEY);
    let mut hkey: HKEY = std::ptr::null_mut();
    let opened = unsafe {
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            subkey_w.as_ptr(),
            0,
            KEY_SET_VALUE,
            &mut hkey,
        )
    };
    if opened != ERROR_SUCCESS {
        return;
    }
    let name_w = to_wide(app_name);
    unsafe {
        RegDeleteValueW(hkey, name_w.as_ptr());
        RegCloseKey(hkey);
    }
}

fn temp_task_xml_path() -> PathBuf {
    let seq = TASK_XML_SEQ.fetch_add(1, Ordering::Relaxed);
    std::env::temp_dir().join(format!(
        "rs-launcher-autostart-{}-{seq}.xml",
        std::process::id()
    ))
}

fn normalize_exe_path(exe_path: &str) -> &str {
    let trimmed = exe_path.trim();
    if trimmed.len() >= 2 && trimmed.starts_with('"') && trimmed.ends_with('"') {
        &trimmed[1..trimmed.len() - 1]
    } else {
        trimmed
    }
}

fn current_user_id() -> Result<String, String> {
    let user = std::env::var("USERNAME").map_err(|_| "无法读取当前用户名".to_string())?;
    if user.is_empty() {
        return Err("无法读取当前用户名".to_string());
    }
    match std::env::var("USERDOMAIN") {
        Ok(domain) if !domain.is_empty() => Ok(format!("{domain}\\{user}")),
        _ => Ok(user),
    }
}

fn xml_escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(ch),
        }
    }
    out
}

/// Builds the Task Scheduler 1.2 XML definition:
/// - logon trigger pinned to `user_id`
/// - principal runs as `user_id` with an interactive token and `HighestAvailable`
///   (satisfies the `requireAdministrator` manifest without a UAC prompt)
/// - battery restrictions disabled so laptop users still get the task on battery
/// - no execution time limit (`PT0S`) so the long-running launcher is never killed
fn build_task_xml(app_name: &str, exe_path: &str, user_id: &str) -> String {
    let description = xml_escape(&format!("{app_name} autostart at logon (elevated)"));
    let user = xml_escape(user_id);
    let exe = xml_escape(exe_path);
    format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo>
    <Description>{description}</Description>
  </RegistrationInfo>
  <Triggers>
    <LogonTrigger>
      <Enabled>true</Enabled>
      <UserId>{user}</UserId>
    </LogonTrigger>
  </Triggers>
  <Principals>
    <Principal id="Author">
      <UserId>{user}</UserId>
      <LogonType>InteractiveToken</LogonType>
      <RunLevel>HighestAvailable</RunLevel>
    </Principal>
  </Principals>
  <Settings>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <AllowHardTerminate>true</AllowHardTerminate>
    <StartWhenAvailable>false</StartWhenAvailable>
    <RunOnlyIfNetworkAvailable>false</RunOnlyIfNetworkAvailable>
    <IdleSettings>
      <StopOnIdleEnd>false</StopOnIdleEnd>
      <RestartOnIdle>false</RestartOnIdle>
    </IdleSettings>
    <AllowStartOnDemand>true</AllowStartOnDemand>
    <Enabled>true</Enabled>
    <Hidden>false</Hidden>
    <RunOnlyIfIdle>false</RunOnlyIfIdle>
    <WakeToRun>false</WakeToRun>
    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>
    <Priority>7</Priority>
  </Settings>
  <Actions Context="Author">
    <Exec>
      <Command>{exe}</Command>
    </Exec>
  </Actions>
</Task>
"#
    )
}

fn encode_task_xml(xml: &str) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(2 + xml.len() * 2);
    bytes.extend_from_slice(&[0xFF, 0xFE]);
    for unit in xml.encode_utf16() {
        bytes.extend_from_slice(&unit.to_le_bytes());
    }
    bytes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn schtasks_path_uses_system_root_with_fallback() {
        assert_eq!(
            system_schtasks_path_from(Some(OsStr::new(r"D:\Win"))),
            PathBuf::from(r"D:\Win\System32\schtasks.exe")
        );
        assert_eq!(
            system_schtasks_path_from(None),
            PathBuf::from(SCHTASKS_FALLBACK_PATH)
        );
        assert_eq!(
            system_schtasks_path_from(Some(OsStr::new(""))),
            PathBuf::from(SCHTASKS_FALLBACK_PATH)
        );
    }

    #[test]
    fn normalize_exe_path_trims_quotes_and_whitespace() {
        assert_eq!(
            normalize_exe_path(r"C:\Apps\launcher.exe"),
            r"C:\Apps\launcher.exe"
        );
        assert_eq!(
            normalize_exe_path(r#"  "C:\Program Files\rs-launcher\launcher.exe"  "#),
            r"C:\Program Files\rs-launcher\launcher.exe"
        );
        assert_eq!(
            normalize_exe_path(r#""C:\Apps\launcher.exe"#),
            r#""C:\Apps\launcher.exe"#
        );
        assert_eq!(normalize_exe_path("   "), "");
    }

    #[test]
    fn xml_escape_escapes_markup_chars() {
        assert_eq!(
            xml_escape(r#"A&B <c> "d" 'e'"#),
            "A&amp;B &lt;c&gt; &quot;d&quot; &apos;e&apos;"
        );
        assert_eq!(xml_escape(r"C:\Apps\launcher.exe"), r"C:\Apps\launcher.exe");
    }

    #[test]
    fn build_task_xml_is_logon_elevated_and_battery_safe() {
        let xml = build_task_xml(
            "rs-launcher",
            r"C:\Program Files\rs & co\launcher.exe",
            r"PC\Alice",
        );
        assert!(xml.contains("<LogonTrigger>"));
        assert_eq!(xml.matches("<UserId>PC\\Alice</UserId>").count(), 2);
        assert!(xml.contains("<LogonType>InteractiveToken</LogonType>"));
        assert!(xml.contains("<RunLevel>HighestAvailable</RunLevel>"));
        assert!(xml.contains("<DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>"));
        assert!(xml.contains("<StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>"));
        assert!(xml.contains("<ExecutionTimeLimit>PT0S</ExecutionTimeLimit>"));
        assert!(
            xml.contains(r"<Command>C:\Program Files\rs &amp; co\launcher.exe</Command>"),
            "exe path must be XML-escaped and unquoted"
        );
        assert!(!xml.contains("<Arguments>"));
    }

    #[test]
    fn encode_task_xml_writes_utf16_le_with_bom() {
        let bytes = encode_task_xml("<a>");
        assert_eq!(&bytes[..2], &[0xFF, 0xFE]);
        assert_eq!(&bytes[2..], &[0x3C, 0x00, 0x61, 0x00, 0x3E, 0x00]);
    }
}

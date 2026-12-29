//! Win32 shell integration, clipboard, formatting, dialogs, icons, metadata, autostart,
//! built-in system commands, and top-level open window enumeration/switching.

pub mod autostart;
pub mod clipboard;
pub mod format;
pub mod shell;
pub mod sys_cmd;
pub mod windows;

pub use autostart::{is_autostart_enabled, set_autostart};
pub use clipboard::{copy_files_to_clipboard, copy_text_to_clipboard, read_text_from_clipboard};
pub use format::{
    CREATE_NO_WINDOW, display_name_from_path, file_type_label, format_size, format_systemtime,
    from_wide, move_file_replace, normalize_url, to_wide, unix_now, write_atomic,
};
pub use shell::{
    ComGuard, destroy_hicon, extract_icon_hicon, extract_icon_hicon_in_sta, get_file_meta,
    open_target, open_with, pick_file_dialog, pick_folder_dialog, reveal_in_explorer, run_as_admin,
    shell_execute, show_properties,
};
pub use sys_cmd::execute_sys_command;
pub use windows::{activate_window, close_window, enumerate_open_windows};

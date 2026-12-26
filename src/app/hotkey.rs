//! Global hotkey registration (`Alt+Space` and custom modifier+key combos) and `WH_KEYBOARD_LL`
//! double-tap `Ctrl` hook.

#![allow(unsafe_op_in_unsafe_fn)]

use std::cell::RefCell;
use std::ptr::null_mut;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::time::{Duration, Instant};

use launcher::model::{HOTKEY_MOD_MASK, HotkeyMode};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    MOD_ALT, MOD_NOREPEAT, RegisterHotKey, UnregisterHotKey, VK_CONTROL, VK_LCONTROL, VK_RCONTROL,
    VK_SPACE,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, HHOOK, KBDLLHOOKSTRUCT, PostMessageW, SetWindowsHookExW, UnhookWindowsHookEx,
    WH_KEYBOARD_LL, WM_KEYDOWN, WM_KEYUP, WM_SYSKEYDOWN, WM_SYSKEYUP,
};

use crate::{App, HOTKEY_ALT_SPACE_ID, WM_TOGGLE_SHOW};

const DOUBLE_CTRL_MS: u64 = 380;

static HOOK_HWND: AtomicIsize = AtomicIsize::new(0);
static DOUBLE_CTRL_ENABLED: AtomicBool = AtomicBool::new(false);
static HOTKEY_SUSPENDED: AtomicBool = AtomicBool::new(false);

/// Pure state machine for detecting a clean double-tap of `Ctrl` within [`DOUBLE_CTRL_MS`].
#[derive(Debug, Default, Clone)]
struct DoubleCtrlDetector {
    ctrl_down: bool,
    other_key_while_ctrl: bool,
    last_tap: Option<Instant>,
}

impl DoubleCtrlDetector {
    fn reset(&mut self) {
        self.ctrl_down = false;
        self.other_key_while_ctrl = false;
        self.last_tap = None;
    }

    /// Processes a low-level keyboard event and returns `true` when a clean double-Ctrl
    /// tap completes within [`DOUBLE_CTRL_MS`].
    fn on_key(&mut self, is_ctrl: bool, is_down: bool, is_up: bool, now: Instant) -> bool {
        if is_ctrl {
            if is_down {
                if !self.ctrl_down {
                    self.ctrl_down = true;
                    self.other_key_while_ctrl = false;
                }
                false
            } else if is_up {
                let was_combo = self.other_key_while_ctrl;
                self.ctrl_down = false;
                self.other_key_while_ctrl = false;
                if was_combo {
                    self.last_tap = None;
                    false
                } else if let Some(prev) = self.last_tap {
                    if now.saturating_duration_since(prev) <= Duration::from_millis(DOUBLE_CTRL_MS)
                    {
                        self.last_tap = None;
                        true
                    } else {
                        self.last_tap = Some(now);
                        false
                    }
                } else {
                    self.last_tap = Some(now);
                    false
                }
            } else {
                false
            }
        } else if is_down {
            if self.ctrl_down {
                self.other_key_while_ctrl = true;
            }
            // Any non-Ctrl key press breaks a pending first Ctrl tap.
            self.last_tap = None;
            false
        } else {
            false
        }
    }
}

thread_local! {
    static DETECTOR: RefCell<DoubleCtrlDetector> = RefCell::new(DoubleCtrlDetector::default());
}

unsafe fn uninstall_keyboard_hook() {
    let hook = App::with(|app| {
        let h = app.hook;
        app.hook = null_mut();
        h
    })
    .unwrap_or(null_mut());
    if !hook.is_null() {
        UnhookWindowsHookEx(hook);
    }
}

pub fn is_hotkey_suspended() -> bool {
    HOTKEY_SUSPENDED.load(Ordering::Relaxed)
}

/// Temporarily pauses the active global hotkey while Settings is capturing a new shortcut,
/// so pressing the current shortcut does not toggle/hide the window.
pub unsafe fn suspend_hotkey(hwnd: HWND) {
    UnregisterHotKey(hwnd, HOTKEY_ALT_SPACE_ID);
    DOUBLE_CTRL_ENABLED.store(false, Ordering::Relaxed);
    HOTKEY_SUSPENDED.store(true, Ordering::Relaxed);
    DETECTOR.with(|cell| cell.borrow_mut().reset());
}

fn conflict_toast_for(mode: HotkeyMode) -> String {
    match mode {
        HotkeyMode::DoubleCtrl => "双击 Ctrl 键盘钩子安装失败".to_string(),
        other => format!("全局热键 {} 注册失败，可能已被其他程序占用", other.label()),
    }
}

unsafe fn register_hotkey_mode(hwnd: HWND, mode: HotkeyMode) -> bool {
    UnregisterHotKey(hwnd, HOTKEY_ALT_SPACE_ID);
    DETECTOR.with(|cell| cell.borrow_mut().reset());
    match mode {
        HotkeyMode::AltSpace => {
            DOUBLE_CTRL_ENABLED.store(false, Ordering::Relaxed);
            uninstall_keyboard_hook();
            RegisterHotKey(
                hwnd,
                HOTKEY_ALT_SPACE_ID,
                MOD_ALT | MOD_NOREPEAT,
                VK_SPACE as u32,
            ) != 0
        }
        HotkeyMode::Custom { modifiers, vk } => {
            DOUBLE_CTRL_ENABLED.store(false, Ordering::Relaxed);
            uninstall_keyboard_hook();
            RegisterHotKey(
                hwnd,
                HOTKEY_ALT_SPACE_ID,
                (modifiers & HOTKEY_MOD_MASK) | MOD_NOREPEAT,
                vk,
            ) != 0
        }
        HotkeyMode::DoubleCtrl => {
            let already_installed = App::with(|app| !app.hook.is_null()).unwrap_or(false);
            if !already_installed {
                let hook = install_keyboard_hook(hwnd);
                if hook.is_null() {
                    DOUBLE_CTRL_ENABLED.store(false, Ordering::Relaxed);
                    return false;
                }
                App::with(|app| {
                    app.hook = hook;
                });
            }
            HOOK_HWND.store(hwnd as isize, Ordering::Relaxed);
            DOUBLE_CTRL_ENABLED.store(true, Ordering::Relaxed);
            true
        }
    }
}

pub unsafe fn apply_hotkey_setting(hwnd: HWND) {
    HOTKEY_SUSPENDED.store(false, Ordering::Relaxed);
    let (mode, prev) = App::with(|app| (app.ui.settings.hotkey, app.active_hotkey))
        .unwrap_or((HotkeyMode::AltSpace, None));
    if register_hotkey_mode(hwnd, mode) {
        App::with(|app| {
            app.active_hotkey = Some(mode);
        });
        return;
    }

    let toast = conflict_toast_for(mode);
    if let Some(prev_mode) = prev.filter(|&p| p != mode) {
        let restored = register_hotkey_mode(hwnd, prev_mode);
        App::with(|app| {
            app.ui.settings.hotkey = prev_mode;
            let _ = app.db.save_settings(&app.ui.settings);
            app.active_hotkey = restored.then_some(prev_mode);
            app.show_toast_for(toast, 3000);
        });
    } else {
        App::with(|app| {
            app.active_hotkey = None;
            app.show_toast_for(toast, 3000);
        });
    }
}

pub unsafe fn install_keyboard_hook(hwnd: HWND) -> HHOOK {
    HOOK_HWND.store(hwnd as isize, Ordering::Relaxed);
    SetWindowsHookExW(
        WH_KEYBOARD_LL,
        Some(ll_keyboard_proc),
        GetModuleHandleW(std::ptr::null()),
        0,
    )
}

/// Classifies a low-level keyboard hook event into `(is_ctrl, is_down, is_up)`.
fn classify_ll_key_event(vk: u16, msg: u32) -> (bool, bool, bool) {
    let is_ctrl = vk == VK_LCONTROL || vk == VK_RCONTROL || vk == VK_CONTROL;
    let is_down = msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN;
    let is_up = msg == WM_KEYUP || msg == WM_SYSKEYUP;
    (is_ctrl, is_down, is_up)
}

unsafe extern "system" fn ll_keyboard_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code >= 0 && DOUBLE_CTRL_ENABLED.load(Ordering::Relaxed) {
        let kb = *(lparam as *const KBDLLHOOKSTRUCT);
        let (is_ctrl, is_down, is_up) = classify_ll_key_event(kb.vkCode as u16, wparam as u32);
        let trigger = DETECTOR.with(|cell| {
            cell.borrow_mut()
                .on_key(is_ctrl, is_down, is_up, Instant::now())
        });
        if trigger {
            let hw = HOOK_HWND.load(Ordering::Relaxed) as HWND;
            if !hw.is_null() {
                PostMessageW(hw, WM_TOGGLE_SHOW, 0, 0);
            }
        }
    }
    CallNextHookEx(null_mut(), code, wparam, lparam)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normal_typing_does_not_swallow_first_ctrl_tap() {
        let mut det = DoubleCtrlDetector::default();
        let t0 = Instant::now();
        // Type normal keys before tapping Ctrl.
        assert!(!det.on_key(false, true, false, t0));
        assert!(!det.on_key(false, false, true, t0 + Duration::from_millis(10)));
        assert!(!det.on_key(false, true, false, t0 + Duration::from_millis(20)));
        assert!(!det.on_key(false, false, true, t0 + Duration::from_millis(30)));

        // First Ctrl tap should be recorded cleanly (not swallowed).
        assert!(!det.on_key(true, true, false, t0 + Duration::from_millis(100)));
        assert!(!det.on_key(true, false, true, t0 + Duration::from_millis(130)));

        // Second Ctrl tap within DOUBLE_CTRL_MS triggers immediately (2 taps total).
        assert!(!det.on_key(true, true, false, t0 + Duration::from_millis(200)));
        assert!(det.on_key(true, false, true, t0 + Duration::from_millis(240)));

        // A 3rd tap immediately after should start a fresh pair, not double-trigger.
        assert!(!det.on_key(true, true, false, t0 + Duration::from_millis(280)));
        assert!(!det.on_key(true, false, true, t0 + Duration::from_millis(310)));
    }

    #[test]
    fn ctrl_combo_and_key_repeat_do_not_trigger() {
        let mut det = DoubleCtrlDetector::default();
        let t0 = Instant::now();
        // Hold Ctrl, press C, repeat Ctrl keydown while held, release C, release Ctrl.
        assert!(!det.on_key(true, true, false, t0));
        assert!(!det.on_key(false, true, false, t0 + Duration::from_millis(20)));
        assert!(!det.on_key(true, true, false, t0 + Duration::from_millis(40)));
        assert!(!det.on_key(false, false, true, t0 + Duration::from_millis(60)));
        assert!(!det.on_key(true, false, true, t0 + Duration::from_millis(80)));

        // Immediately following single Ctrl tap must NOT trigger with the earlier Ctrl+C.
        assert!(!det.on_key(true, true, false, t0 + Duration::from_millis(120)));
        assert!(!det.on_key(true, false, true, t0 + Duration::from_millis(150)));

        // Next clean Ctrl tap completes the double-tap.
        assert!(!det.on_key(true, true, false, t0 + Duration::from_millis(220)));
        assert!(det.on_key(true, false, true, t0 + Duration::from_millis(250)));
    }

    #[test]
    fn intervening_key_or_timeout_breaks_double_ctrl() {
        let mut det = DoubleCtrlDetector::default();
        let t0 = Instant::now();
        // Tap Ctrl #1, then press 'a', then tap Ctrl #2 within 380ms -> must NOT trigger.
        assert!(!det.on_key(true, true, false, t0));
        assert!(!det.on_key(true, false, true, t0 + Duration::from_millis(20)));
        assert!(!det.on_key(false, true, false, t0 + Duration::from_millis(50)));
        assert!(!det.on_key(false, false, true, t0 + Duration::from_millis(60)));
        assert!(!det.on_key(true, true, false, t0 + Duration::from_millis(100)));
        assert!(!det.on_key(true, false, true, t0 + Duration::from_millis(120)));

        // Wait longer than DOUBLE_CTRL_MS -> next tap does not trigger, becomes new first tap.
        let t_late = t0 + Duration::from_millis(120 + DOUBLE_CTRL_MS + 50);
        assert!(!det.on_key(true, true, false, t_late));
        assert!(!det.on_key(true, false, true, t_late + Duration::from_millis(20)));

        // Tap within DOUBLE_CTRL_MS of t_late triggers.
        assert!(!det.on_key(true, true, false, t_late + Duration::from_millis(120)));
        assert!(det.on_key(true, false, true, t_late + Duration::from_millis(150)));
    }

    #[test]
    fn double_ctrl_exact_threshold_boundary() {
        let mut det = DoubleCtrlDetector::default();
        let t0 = Instant::now();

        // Exact DOUBLE_CTRL_MS (380ms) between keyups triggers.
        assert!(!det.on_key(true, true, false, t0));
        let first_up = t0 + Duration::from_millis(20);
        assert!(!det.on_key(true, false, true, first_up));
        assert!(!det.on_key(
            true,
            true,
            false,
            first_up + Duration::from_millis(DOUBLE_CTRL_MS - 10)
        ));
        assert!(det.on_key(
            true,
            false,
            true,
            first_up + Duration::from_millis(DOUBLE_CTRL_MS)
        ));

        // 381ms between keyups does NOT trigger and instead becomes the new first tap.
        let t1 = first_up + Duration::from_millis(1000);
        assert!(!det.on_key(true, true, false, t1));
        let up1 = t1 + Duration::from_millis(20);
        assert!(!det.on_key(true, false, true, up1));
        assert!(!det.on_key(
            true,
            true,
            false,
            up1 + Duration::from_millis(DOUBLE_CTRL_MS)
        ));
        let up2 = up1 + Duration::from_millis(DOUBLE_CTRL_MS + 1);
        assert!(!det.on_key(true, false, true, up2));

        // A tap within DOUBLE_CTRL_MS of up2 triggers.
        assert!(!det.on_key(true, true, false, up2 + Duration::from_millis(50)));
        assert!(det.on_key(true, false, true, up2 + Duration::from_millis(80)));
    }

    #[test]
    fn isolated_ctrl_keyup_without_prior_keydown() {
        let mut det = DoubleCtrlDetector::default();
        let t0 = Instant::now();
        // Isolated keyup records first tap without panicking or triggering.
        assert!(!det.on_key(true, false, true, t0));
        // Second tap within DOUBLE_CTRL_MS triggers.
        assert!(!det.on_key(true, true, false, t0 + Duration::from_millis(100)));
        assert!(det.on_key(true, false, true, t0 + Duration::from_millis(130)));
    }

    #[test]
    fn reset_clears_pending_tap_and_combo_state() {
        let mut det = DoubleCtrlDetector::default();
        let t0 = Instant::now();

        // Record a first tap, then reset -> next tap must not trigger.
        assert!(!det.on_key(true, true, false, t0));
        assert!(!det.on_key(true, false, true, t0 + Duration::from_millis(20)));
        det.reset();
        assert!(!det.on_key(true, true, false, t0 + Duration::from_millis(80)));
        assert!(!det.on_key(true, false, true, t0 + Duration::from_millis(100)));

        // Enter an in-progress Ctrl+other combo, then reset -> subsequent clean double-tap works.
        assert!(!det.on_key(true, true, false, t0 + Duration::from_millis(200)));
        assert!(!det.on_key(false, true, false, t0 + Duration::from_millis(210)));
        det.reset();
        assert!(!det.on_key(true, true, false, t0 + Duration::from_millis(220)));
        assert!(!det.on_key(true, false, true, t0 + Duration::from_millis(240)));
        assert!(!det.on_key(true, true, false, t0 + Duration::from_millis(260)));
        assert!(det.on_key(true, false, true, t0 + Duration::from_millis(280)));
    }

    #[test]
    fn classify_ll_key_event_identifies_ctrl_and_message_types() {
        for vk in [VK_LCONTROL, VK_RCONTROL, VK_CONTROL] {
            assert_eq!(classify_ll_key_event(vk, WM_KEYDOWN), (true, true, false));
            assert_eq!(
                classify_ll_key_event(vk, WM_SYSKEYDOWN),
                (true, true, false)
            );
            assert_eq!(classify_ll_key_event(vk, WM_KEYUP), (true, false, true));
            assert_eq!(classify_ll_key_event(vk, WM_SYSKEYUP), (true, false, true));
            assert_eq!(classify_ll_key_event(vk, 0), (true, false, false));
        }

        assert_eq!(
            classify_ll_key_event(VK_SPACE, WM_KEYDOWN),
            (false, true, false)
        );
        assert_eq!(
            classify_ll_key_event(b'A' as u16, WM_KEYUP),
            (false, false, true)
        );
        assert_eq!(classify_ll_key_event(b'A' as u16, 0), (false, false, false));
    }

    #[test]
    fn conflict_toast_formats_active_hotkey_label_and_mod_bits_match_win32() {
        use launcher::model::{
            HOTKEY_MOD_ALT, HOTKEY_MOD_CONTROL, HOTKEY_MOD_SHIFT, HOTKEY_MOD_WIN,
        };
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::{MOD_CONTROL, MOD_SHIFT, MOD_WIN};

        assert_eq!(HOTKEY_MOD_ALT, MOD_ALT);
        assert_eq!(HOTKEY_MOD_CONTROL, MOD_CONTROL);
        assert_eq!(HOTKEY_MOD_SHIFT, MOD_SHIFT);
        assert_eq!(HOTKEY_MOD_WIN, MOD_WIN);

        assert_eq!(
            conflict_toast_for(HotkeyMode::AltSpace),
            "全局热键 Alt + Space 注册失败，可能已被其他程序占用"
        );
        assert_eq!(
            conflict_toast_for(HotkeyMode::Custom {
                modifiers: HOTKEY_MOD_CONTROL | HOTKEY_MOD_SHIFT,
                vk: b'K' as u32,
            }),
            "全局热键 Ctrl + Shift + K 注册失败，可能已被其他程序占用"
        );
        assert_eq!(
            conflict_toast_for(HotkeyMode::DoubleCtrl),
            "双击 Ctrl 键盘钩子安装失败"
        );
    }
}

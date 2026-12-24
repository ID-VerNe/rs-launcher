//! Global hotkey registration (`Alt+Space`) and `WH_KEYBOARD_LL` double-tap `Ctrl` hook.

#![allow(unsafe_op_in_unsafe_fn)]

use std::cell::RefCell;
use std::ptr::null_mut;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::time::{Duration, Instant};

use launcher::model::HotkeyMode;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    MOD_ALT, MOD_NOREPEAT, RegisterHotKey, UnregisterHotKey, VK_CONTROL, VK_LCONTROL, VK_RCONTROL,
    VK_SPACE,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, HHOOK, KBDLLHOOKSTRUCT, PostMessageW, SetWindowsHookExW, WH_KEYBOARD_LL,
    WM_KEYDOWN, WM_KEYUP, WM_SYSKEYDOWN, WM_SYSKEYUP,
};

use crate::{App, HOTKEY_ALT_SPACE_ID, WM_TOGGLE_SHOW};

const DOUBLE_CTRL_MS: u64 = 380;

static HOOK_HWND: AtomicIsize = AtomicIsize::new(0);
static DOUBLE_CTRL_ENABLED: AtomicBool = AtomicBool::new(false);

thread_local! {
    static LAST_CTRL_TAP: RefCell<(Option<Instant>, bool)> = const { RefCell::new((None, false)) };
}

pub unsafe fn apply_hotkey_setting(hwnd: HWND) {
    let mode = App::with(|app| app.ui.settings.hotkey).unwrap_or(HotkeyMode::AltSpace);
    UnregisterHotKey(hwnd, HOTKEY_ALT_SPACE_ID);
    match mode {
        HotkeyMode::AltSpace => {
            DOUBLE_CTRL_ENABLED.store(false, Ordering::Relaxed);
            RegisterHotKey(
                hwnd,
                HOTKEY_ALT_SPACE_ID,
                MOD_ALT | MOD_NOREPEAT,
                VK_SPACE as u32,
            );
        }
        HotkeyMode::DoubleCtrl => {
            DOUBLE_CTRL_ENABLED.store(true, Ordering::Relaxed);
        }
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

unsafe extern "system" fn ll_keyboard_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code >= 0 && DOUBLE_CTRL_ENABLED.load(Ordering::Relaxed) {
        let kb = *(lparam as *const KBDLLHOOKSTRUCT);
        let vk = kb.vkCode as u16;
        let is_ctrl = vk == VK_LCONTROL || vk == VK_RCONTROL || vk == VK_CONTROL;
        let msg = wparam as u32;
        if is_ctrl {
            if msg == WM_KEYUP || msg == WM_SYSKEYUP {
                let mut trigger = false;
                LAST_CTRL_TAP.with(|cell| {
                    let mut st = cell.borrow_mut();
                    if st.1 {
                        // A non-Ctrl key occurred while holding Ctrl: ignore combo
                        st.0 = None;
                        st.1 = false;
                    } else if let Some(prev) = st.0 {
                        if prev.elapsed() <= Duration::from_millis(DOUBLE_CTRL_MS) {
                            st.0 = None;
                            trigger = true;
                        } else {
                            st.0 = Some(Instant::now());
                        }
                    } else {
                        st.0 = Some(Instant::now());
                    }
                });
                if trigger {
                    let hw = HOOK_HWND.load(Ordering::Relaxed) as HWND;
                    if !hw.is_null() {
                        PostMessageW(hw, WM_TOGGLE_SHOW, 0, 0);
                    }
                }
            }
        } else if msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN {
            LAST_CTRL_TAP.with(|cell| {
                cell.borrow_mut().1 = true;
            });
        }
    }
    CallNextHookEx(null_mut(), code, wparam, lparam)
}

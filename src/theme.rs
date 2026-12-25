//! Light / Dark / System color palettes for the launcher UI.
//!
//! Pure RGB tuples so layout/state code and tests never need Win32 handles.
//! `System` reads `HKCU\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize\AppsUseLightTheme`.

use crate::model::ThemeMode;

pub type Rgb = (u8, u8, u8);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Palette {
    pub is_dark: bool,
    /// Outer rounded card background.
    pub bg: Rgb,
    /// Subtle outer window border.
    pub border: Rgb,
    /// Rounded search input box background (slightly darker than `bg` in Light).
    pub input_bg: Rgb,
    /// Divider lines between sections.
    pub divider: Rgb,
    /// Grid tile selection / hover fill (`#CFE4F7` in Light).
    pub grid_sel: Rgb,
    /// Grid tile selection subtle outline.
    pub grid_sel_border: Rgb,
    /// Search list selected row fill.
    pub list_sel: Rgb,
    /// Subtle surface hover fill for large targets that sit directly on `bg` (grid tiles,
    /// action rows, add tile, back button, drag source).
    pub hover: Rgb,
    /// Hover fill for compact neutral controls sitting on `panel_bg` / `input_bg` (inactive
    /// buttons, tabs, recent-search chips, clear button, gear). Must stay visibly distinct from
    /// `panel_bg` in both themes.
    pub control_hover: Rgb,
    /// Hover fill for quick action buttons drawn on top of a selected list row (`list_sel`).
    pub row_btn_hover: Rgb,
    /// Primary vibrant blue accent (active tab underline/pill, primary buttons, caret).
    pub accent: Rgb,
    /// Hover shade for primary accent buttons.
    pub accent_hover: Rgb,
    /// Text drawn on top of `accent`.
    pub accent_text: Rgb,
    /// Green badge fill for already-added software tiles.
    pub success: Rgb,
    /// Destructive / warning text (e.g. remove shortcut).
    pub danger: Rgb,
    /// Primary text color.
    pub text: Rgb,
    /// Secondary / subtitle / path text color.
    pub dim: Rgb,
    /// Placeholder / hint / disabled text color.
    pub faint: Rgb,
    /// Dashed outline color for the `+ 添加` tile and drag placeholders.
    pub dashed: Rgb,
    /// Secondary panel background (e.g. ActionPanel right preview pane).
    pub panel_bg: Rgb,
    /// Text input / form field background inside AddView.
    pub field_bg: Rgb,
    /// Text input border color.
    pub field_border: Rgb,
    /// Outline for neutral (non-primary) buttons, tabs and chips so they read as controls
    /// against `panel_bg`.
    pub btn_border: Rgb,
    /// Scrollbar thumb fill (>= 3:1 against `bg`).
    pub scrollbar: Rgb,
    /// Quick action button icon color inside selected list row.
    pub icon_muted: Rgb,
    /// Status badge dot when Everything IPC is offline.
    pub warning: Rgb,
}

impl Palette {
    pub const LIGHT: Self = Self {
        is_dark: false,
        bg: (244, 245, 247),
        border: (218, 222, 228),
        input_bg: (230, 233, 238),
        divider: (224, 227, 232),
        grid_sel: (207, 228, 247), // #CFE4F7
        grid_sel_border: (168, 206, 240),
        list_sel: (207, 228, 247), // #CFE4F7
        hover: (226, 231, 238),
        control_hover: (216, 222, 231),
        row_btn_hover: (238, 244, 251),
        accent: (29, 100, 224), // #1D64E0 (WCAG AA >= 4.5:1 w/ white)
        accent_hover: (22, 82, 192),
        accent_text: (255, 255, 255),
        success: (21, 128, 61), // #15803D (WCAG AA >= 4.5:1 w/ white)
        danger: (185, 28, 28),
        text: (28, 31, 36),
        dim: (82, 90, 102),
        faint: (96, 104, 116),
        dashed: (134, 142, 155), // >= 3:1 on bg for the add-tile outline
        panel_bg: (236, 238, 242),
        field_bg: (255, 255, 255),
        field_border: (162, 170, 182),
        btn_border: (168, 175, 187),
        scrollbar: (132, 140, 153), // >= 3:1 on bg
        icon_muted: (110, 118, 130),
        warning: (161, 80, 7),
    };

    pub const DARK: Self = Self {
        is_dark: true,
        bg: (30, 32, 36),
        border: (56, 60, 68),
        input_bg: (42, 45, 52),
        divider: (52, 56, 64),
        grid_sel: (44, 74, 108),
        grid_sel_border: (72, 118, 170),
        list_sel: (44, 74, 108),
        hover: (48, 52, 60),
        control_hover: (54, 60, 70),
        row_btn_hover: (63, 98, 138),
        accent: (37, 108, 235),
        accent_hover: (29, 92, 212),
        accent_text: (255, 255, 255),
        success: (22, 128, 68),
        danger: (248, 113, 113),
        text: (238, 240, 244),
        dim: (182, 190, 202),
        faint: (156, 164, 178),
        dashed: (108, 115, 128),
        panel_bg: (38, 41, 47),
        field_bg: (24, 26, 30),
        field_border: (100, 107, 120),
        btn_border: (92, 99, 112),
        scrollbar: (106, 113, 126),
        icon_muted: (180, 186, 197),
        warning: (168, 85, 10),
    };

    #[inline]
    pub const fn to_colorref(c: Rgb) -> u32 {
        c.0 as u32 | ((c.1 as u32) << 8) | ((c.2 as u32) << 16)
    }

    #[inline]
    pub const fn to_argb(c: Rgb, alpha: u8) -> u32 {
        ((alpha as u32) << 24) | ((c.0 as u32) << 16) | ((c.1 as u32) << 8) | (c.2 as u32)
    }
}

/// Resolves a `ThemeMode` into a concrete `Palette`.
pub fn resolve(mode: ThemeMode) -> Palette {
    match mode {
        ThemeMode::Light => Palette::LIGHT,
        ThemeMode::Dark => Palette::DARK,
        ThemeMode::System => {
            if system_uses_light_theme() {
                Palette::LIGHT
            } else {
                Palette::DARK
            }
        }
    }
}

/// Reads `HKCU\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize\AppsUseLightTheme`.
/// Defaults to `true` (Light) if the key or value cannot be read.
pub fn system_uses_light_theme() -> bool {
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::Registry::{
            HKEY, HKEY_CURRENT_USER, REG_DWORD, RRF_RT_REG_DWORD, RegGetValueW,
        };
        let subkey = crate::win_shell::to_wide(
            r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize",
        );
        let value_name = crate::win_shell::to_wide("AppsUseLightTheme");
        let mut data: u32 = 1;
        let mut size: u32 = std::mem::size_of::<u32>() as u32;
        let mut reg_type: u32 = 0;
        let status = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER as HKEY,
                subkey.as_ptr(),
                value_name.as_ptr(),
                RRF_RT_REG_DWORD,
                &mut reg_type,
                &mut data as *mut u32 as *mut _,
                &mut size,
            )
        };
        if status == 0 && reg_type == REG_DWORD {
            data != 0
        } else {
            true
        }
    }
    #[cfg(not(windows))]
    {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explicit_modes_return_expected_palettes() {
        let light = resolve(ThemeMode::Light);
        let dark = resolve(ThemeMode::Dark);
        assert!(!light.is_dark);
        assert!(dark.is_dark);
        assert_eq!(light.grid_sel, (207, 228, 247));
        assert_eq!(light.success, (21, 128, 61));
        assert_ne!(light.bg, dark.bg);
        assert_ne!(light.text, dark.text);
    }

    #[test]
    fn system_mode_returns_valid_palette() {
        let p = resolve(ThemeMode::System);
        assert!(p == Palette::LIGHT || p == Palette::DARK);
    }

    #[test]
    fn color_packing_matches_win32_formats() {
        let c = (0x12, 0x34, 0x56);
        assert_eq!(Palette::to_colorref(c), 0x0056_3412);
        assert_eq!(Palette::to_argb(c, 0xFF), 0xFF12_3456);
        assert_eq!(Palette::to_argb(c, 0x80), 0x8012_3456);
    }

    #[test]
    fn light_and_dark_meet_wcag_aa_contrast() {
        fn srgb_linear(c: u8) -> f32 {
            let v = c as f32 / 255.0;
            if v <= 0.03928 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        }
        fn rel_lum(c: Rgb) -> f32 {
            0.2126 * srgb_linear(c.0) + 0.7152 * srgb_linear(c.1) + 0.0722 * srgb_linear(c.2)
        }
        fn contrast(a: Rgb, b: Rgb) -> f32 {
            let la = rel_lum(a);
            let lb = rel_lum(b);
            (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
        }

        for p in [Palette::LIGHT, Palette::DARK] {
            // WCAG AA text contrast (>= 4.5:1) for every text/surface combination the views use.
            for (name, fg, bg) in [
                ("text on bg", p.text, p.bg),
                ("text on panel_bg", p.text, p.panel_bg),
                ("text on list_sel", p.text, p.list_sel),
                ("text on hover", p.text, p.hover),
                ("text on control_hover", p.text, p.control_hover),
                ("text on row_btn_hover", p.text, p.row_btn_hover),
                ("text on field_bg", p.text, p.field_bg),
                ("dim on bg", p.dim, p.bg),
                ("dim on panel_bg", p.dim, p.panel_bg),
                ("dim on list_sel", p.dim, p.list_sel),
                ("dim on hover", p.dim, p.hover),
                ("dim on control_hover", p.dim, p.control_hover),
                ("dim on field_bg", p.dim, p.field_bg),
                ("faint on bg", p.faint, p.bg),
                ("faint on panel_bg", p.faint, p.panel_bg),
                ("faint on input_bg", p.faint, p.input_bg),
                ("faint on field_bg", p.faint, p.field_bg),
                ("faint on hover", p.faint, p.hover),
                ("accent_text on accent", p.accent_text, p.accent),
                ("accent_text on accent_hover", p.accent_text, p.accent_hover),
                ("accent_text on success", p.accent_text, p.success),
                ("accent_text on warning", p.accent_text, p.warning),
                ("danger on bg", p.danger, p.bg),
                ("danger on panel_bg", p.danger, p.panel_bg),
            ] {
                let ratio = contrast(fg, bg);
                assert!(
                    ratio >= 4.5,
                    "is_dark={}: {name} contrast {ratio:.2} < 4.5",
                    p.is_dark
                );
            }

            // WCAG 1.4.11 non-text contrast (>= 3:1) for icons, scrollbar and the add-tile outline.
            for (name, fg, bg) in [
                ("icon_muted on list_sel", p.icon_muted, p.list_sel),
                ("icon_muted on row_btn_hover", p.icon_muted, p.row_btn_hover),
                ("icon_muted on hover", p.icon_muted, p.hover),
                ("scrollbar on bg", p.scrollbar, p.bg),
                ("dashed on bg", p.dashed, p.bg),
            ] {
                let ratio = contrast(fg, bg);
                assert!(
                    ratio >= 3.0,
                    "is_dark={}: {name} contrast {ratio:.2} < 3.0",
                    p.is_dark
                );
            }
            // Dashed drag/add outlines also render over `hover` (drag source) and `panel_bg`.
            assert!(
                contrast(p.dashed, p.hover) >= 2.5,
                "is_dark={}: dashed on hover",
                p.is_dark
            );
            assert!(
                contrast(p.dashed, p.panel_bg) >= 2.8,
                "is_dark={}: dashed on panel",
                p.is_dark
            );

            // Hover / outline steps must be perceptibly distinct from their resting surfaces.
            assert!(
                contrast(p.hover, p.bg) >= 1.12,
                "is_dark={}: hover vs bg",
                p.is_dark
            );
            assert!(
                contrast(p.control_hover, p.panel_bg) >= 1.15,
                "is_dark={}: control_hover vs panel_bg",
                p.is_dark
            );
            assert!(
                contrast(p.control_hover, p.input_bg) >= 1.05,
                "is_dark={}: control_hover vs input_bg",
                p.is_dark
            );
            assert!(
                contrast(p.row_btn_hover, p.list_sel) >= 1.15,
                "is_dark={}: row_btn_hover vs list_sel",
                p.is_dark
            );
            assert!(
                contrast(p.btn_border, p.panel_bg) >= 1.85,
                "is_dark={}: btn_border vs panel_bg",
                p.is_dark
            );
            assert!(
                contrast(p.btn_border, p.control_hover) >= 1.55,
                "is_dark={}: btn_border vs control_hover",
                p.is_dark
            );
            assert!(
                contrast(p.field_border, p.field_bg) >= 2.3,
                "is_dark={}: field_border vs field_bg",
                p.is_dark
            );
        }
        assert!(rel_lum(Palette::LIGHT.input_bg) < rel_lum(Palette::LIGHT.bg));
    }
}

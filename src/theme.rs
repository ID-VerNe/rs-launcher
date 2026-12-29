//! Light / Dark / System / Windows High Contrast color palettes for the launcher UI.
//!
//! Pure RGB tuples so layout/state code and tests never need Win32 handles.
//! `System` reads `HKCU\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize\AppsUseLightTheme`,
//! and active Windows High Contrast (`SPI_GETHIGHCONTRAST` / `HCF_HIGHCONTRASTON`) overrides
//! explicit Light/Dark choices using live `GetSysColor` values.

use crate::model::ThemeMode;

pub type Rgb = (u8, u8, u8);

/// Computes WCAG 2.2 relative luminance for an 8-bit sRGB color.
pub fn relative_luminance(c: Rgb) -> f32 {
    fn srgb_linear(v: u8) -> f32 {
        let s = v as f32 / 255.0;
        if s <= 0.03928 {
            s / 12.92
        } else {
            ((s + 0.055) / 1.055).powf(2.4)
        }
    }
    0.2126 * srgb_linear(c.0) + 0.7152 * srgb_linear(c.1) + 0.0722 * srgb_linear(c.2)
}

/// Computes the WCAG 2.2 contrast ratio between two sRGB colors (`1.0..=21.0`).
pub fn contrast_ratio(a: Rgb, b: Rgb) -> f32 {
    let la = relative_luminance(a);
    let lb = relative_luminance(b);
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}

fn best_bw_on(bg: Rgb) -> Rgb {
    if contrast_ratio((255, 255, 255), bg) >= contrast_ratio((0, 0, 0), bg) {
        (255, 255, 255)
    } else {
        (0, 0, 0)
    }
}

/// Raw system color tuple sampled from Windows `GetSysColor` for High Contrast themes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HighContrastColors {
    pub window: Rgb,
    pub window_text: Rgb,
    pub highlight: Rgb,
    pub highlight_text: Rgb,
    pub gray_text: Rgb,
    pub btn_face: Rgb,
    pub btn_text: Rgb,
    pub hotlight: Rgb,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Palette {
    pub is_dark: bool,
    /// `true` when resolved from an active Windows High Contrast theme.
    pub is_high_contrast: bool,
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
    /// Grid tile selection outline (>= 3:1 against `bg` and `grid_sel`).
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
    /// Primary vibrant blue accent (active tab underline/pill, primary buttons, caret, focus ring).
    pub accent: Rgb,
    /// Hover shade for primary accent buttons.
    pub accent_hover: Rgb,
    /// Text drawn on top of `accent`.
    pub accent_text: Rgb,
    /// Green badge fill for already-added software tiles.
    pub success: Rgb,
    /// Destructive / warning text (e.g. remove shortcut, confirmation subtitle).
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
    /// Text input border color (>= 3:1 against `field_bg` and `input_bg`).
    pub field_border: Rgb,
    /// Outline for neutral (non-primary) buttons, tabs and chips (>= 3:1 against `panel_bg`
    /// and `control_hover`).
    pub btn_border: Rgb,
    /// Scrollbar thumb fill (>= 3:1 against `bg`).
    pub scrollbar: Rgb,
    /// Quick action button icon color inside selected list row.
    pub icon_muted: Rgb,
    /// Status badge dot / fill when Everything IPC is offline or running in temporary mode.
    pub warning: Rgb,
}

impl Palette {
    pub const LIGHT: Self = Self {
        is_dark: false,
        is_high_contrast: false,
        bg: (244, 245, 247),
        border: (130, 137, 148),
        input_bg: (232, 235, 240),
        divider: (210, 214, 222),
        grid_sel: (207, 228, 247), // #CFE4F7
        grid_sel_border: (36, 98, 184),
        list_sel: (207, 228, 247), // #CFE4F7
        hover: (224, 229, 237),
        control_hover: (214, 220, 230),
        row_btn_hover: (236, 243, 250),
        accent: (24, 88, 204), // >= 4.5:1 with white AND on bg/panel_bg
        accent_hover: (18, 70, 172),
        accent_text: (255, 255, 255),
        success: (21, 128, 61), // #15803D (WCAG AA >= 4.5:1 w/ white)
        danger: (175, 22, 22),  // >= 4.5:1 on bg, panel_bg, and list_sel
        text: (24, 27, 32),
        dim: (66, 73, 84),
        faint: (74, 82, 94),
        dashed: (102, 110, 122), // >= 3:1 on bg, hover, and panel_bg
        panel_bg: (236, 238, 242),
        field_bg: (255, 255, 255),
        field_border: (116, 124, 136), // >= 3:1 on field_bg and input_bg
        btn_border: (110, 118, 130),   // >= 3:1 on panel_bg and control_hover
        scrollbar: (118, 126, 138),    // >= 3:1 on bg
        icon_muted: (76, 84, 96),      // >= 3:1 on list_sel, row_btn_hover, hover
        warning: (154, 74, 6),
    };

    pub const DARK: Self = Self {
        is_dark: true,
        is_high_contrast: false,
        bg: (24, 26, 30),
        border: (106, 114, 126),
        input_bg: (36, 39, 46),
        divider: (64, 70, 80),
        grid_sel: (34, 58, 86),
        grid_sel_border: (120, 176, 240),
        list_sel: (34, 58, 86),
        hover: (40, 44, 52),
        control_hover: (48, 54, 64),
        row_btn_hover: (52, 82, 116),
        accent: (96, 165, 250), // >= 4.5:1 on bg/panel_bg AND with dark accent_text
        accent_hover: (125, 185, 255),
        accent_text: (15, 20, 28),
        success: (74, 222, 128),
        danger: (252, 148, 148), // >= 4.5:1 on bg, panel_bg, and list_sel
        text: (240, 242, 246),
        dim: (194, 202, 214),
        faint: (176, 186, 200), // >= 4.5:1 on bg, panel_bg, input_bg, field_bg, hover, list_sel
        dashed: (134, 142, 156), // >= 3:1 on bg, hover, and panel_bg
        panel_bg: (32, 35, 41),
        field_bg: (20, 22, 26),
        field_border: (126, 134, 148), // >= 3:1 on field_bg and input_bg
        btn_border: (134, 142, 156),   // >= 3:1 on panel_bg and control_hover
        scrollbar: (120, 128, 142),    // >= 3:1 on bg
        icon_muted: (188, 196, 208),   // >= 3:1 on list_sel, row_btn_hover, hover
        warning: (250, 192, 60),
    };

    /// Builds a High Contrast `Palette` from injected Windows system colors with deterministic
    /// WCAG contrast fallbacks when custom user themes provide low-contrast `COLOR_HOTLIGHT`
    /// or `COLOR_GRAYTEXT` values.
    pub fn from_high_contrast_colors(c: HighContrastColors) -> Self {
        let bg = c.window;
        let is_dark = relative_luminance(bg) < 0.5;
        let text = if contrast_ratio(c.window_text, bg) >= 4.5 {
            c.window_text
        } else {
            best_bw_on(bg)
        };
        let panel_bg = if contrast_ratio(text, c.btn_face) >= 4.5 {
            c.btn_face
        } else {
            bg
        };
        let dim = if contrast_ratio(c.btn_text, bg) >= 4.5
            && contrast_ratio(c.btn_text, panel_bg) >= 4.5
        {
            c.btn_text
        } else {
            text
        };
        let accent = if contrast_ratio(c.highlight, bg) >= 3.0
            && contrast_ratio(c.highlight, panel_bg) >= 3.0
        {
            c.highlight
        } else if contrast_ratio(c.hotlight, bg) >= 3.0
            && contrast_ratio(c.hotlight, panel_bg) >= 3.0
        {
            c.hotlight
        } else {
            text
        };
        let accent_text = if contrast_ratio(c.highlight_text, accent) >= 4.5 {
            c.highlight_text
        } else if contrast_ratio(bg, accent) >= 4.5 {
            bg
        } else {
            best_bw_on(accent)
        };
        let accent_hover = if contrast_ratio(c.hotlight, bg) >= 3.0
            && contrast_ratio(accent_text, c.hotlight) >= 4.5
        {
            c.hotlight
        } else {
            accent
        };
        let faint = if contrast_ratio(c.gray_text, bg) >= 4.5
            && contrast_ratio(c.gray_text, panel_bg) >= 4.5
        {
            c.gray_text
        } else {
            dim
        };
        let danger = if contrast_ratio(c.hotlight, bg) >= 4.5
            && contrast_ratio(c.hotlight, panel_bg) >= 4.5
        {
            c.hotlight
        } else {
            text
        };
        // Keep selection surface compatible with `text`/`dim`/`faint` while highlighting with a
        // strong `accent` border so selected items remain legible in every Contrast Theme.
        let sel_bg = panel_bg;
        let border = if contrast_ratio(text, bg) >= 3.0 && contrast_ratio(text, panel_bg) >= 3.0 {
            text
        } else {
            best_bw_on(bg)
        };

        Self {
            is_dark,
            is_high_contrast: true,
            bg,
            border,
            input_bg: bg,
            divider: border,
            grid_sel: sel_bg,
            grid_sel_border: accent,
            list_sel: sel_bg,
            hover: panel_bg,
            control_hover: panel_bg,
            row_btn_hover: bg,
            accent,
            accent_hover,
            accent_text,
            success: accent,
            danger,
            text,
            dim,
            faint,
            dashed: border,
            panel_bg,
            field_bg: bg,
            field_border: border,
            btn_border: border,
            scrollbar: border,
            icon_muted: text,
            warning: accent,
        }
    }

    /// Queries live Windows High Contrast system colors via `GetSysColor`.
    pub fn from_high_contrast() -> Self {
        #[cfg(windows)]
        {
            use windows_sys::Win32::Graphics::Gdi::{
                COLOR_BTNFACE, COLOR_BTNTEXT, COLOR_GRAYTEXT, COLOR_HIGHLIGHT, COLOR_HIGHLIGHTTEXT,
                COLOR_HOTLIGHT, COLOR_WINDOW, COLOR_WINDOWTEXT, GetSysColor,
            };
            fn unpack(colorref: u32) -> Rgb {
                (
                    (colorref & 0xFF) as u8,
                    ((colorref >> 8) & 0xFF) as u8,
                    ((colorref >> 16) & 0xFF) as u8,
                )
            }
            let colors = unsafe {
                HighContrastColors {
                    window: unpack(GetSysColor(COLOR_WINDOW)),
                    window_text: unpack(GetSysColor(COLOR_WINDOWTEXT)),
                    highlight: unpack(GetSysColor(COLOR_HIGHLIGHT)),
                    highlight_text: unpack(GetSysColor(COLOR_HIGHLIGHTTEXT)),
                    gray_text: unpack(GetSysColor(COLOR_GRAYTEXT)),
                    btn_face: unpack(GetSysColor(COLOR_BTNFACE)),
                    btn_text: unpack(GetSysColor(COLOR_BTNTEXT)),
                    hotlight: unpack(GetSysColor(COLOR_HOTLIGHT)),
                }
            };
            Self::from_high_contrast_colors(colors)
        }
        #[cfg(not(windows))]
        {
            Self::from_high_contrast_colors(HighContrastColors {
                window: (0, 0, 0),
                window_text: (255, 255, 255),
                highlight: (142, 227, 240),
                highlight_text: (0, 0, 0),
                gray_text: (166, 166, 166),
                btn_face: (0, 0, 0),
                btn_text: (255, 255, 255),
                hotlight: (255, 255, 0),
            })
        }
    }

    #[inline]
    pub const fn to_colorref(c: Rgb) -> u32 {
        c.0 as u32 | ((c.1 as u32) << 8) | ((c.2 as u32) << 16)
    }

    #[inline]
    pub const fn to_argb(c: Rgb, alpha: u8) -> u32 {
        ((alpha as u32) << 24) | ((c.0 as u32) << 16) | ((c.1 as u32) << 8) | (c.2 as u32)
    }
}

/// Returns `true` when Windows High Contrast mode (`HCF_HIGHCONTRASTON`) is enabled.
pub fn system_high_contrast_enabled() -> bool {
    #[cfg(windows)]
    {
        use std::mem::{size_of, zeroed};
        use windows_sys::Win32::UI::Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW};
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            SPI_GETHIGHCONTRAST, SystemParametersInfoW,
        };
        let mut hc: HIGHCONTRASTW = unsafe { zeroed() };
        hc.cbSize = size_of::<HIGHCONTRASTW>() as u32;
        let ok = unsafe {
            SystemParametersInfoW(
                SPI_GETHIGHCONTRAST,
                hc.cbSize,
                &mut hc as *mut HIGHCONTRASTW as *mut _,
                0,
            )
        };
        ok != 0 && (hc.dwFlags & HCF_HIGHCONTRASTON) != 0
    }
    #[cfg(not(windows))]
    {
        false
    }
}

/// Resolves a `ThemeMode` into a concrete `Palette`.
///
/// Active Windows High Contrast overrides explicit `Light` and `Dark` selections so low-vision
/// users always receive their chosen system contrast theme.
pub fn resolve(mode: ThemeMode) -> Palette {
    if system_high_contrast_enabled() {
        return Palette::from_high_contrast();
    }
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
        if !system_high_contrast_enabled() {
            assert!(!light.is_dark);
            assert!(!light.is_high_contrast);
            assert!(dark.is_dark);
            assert!(!dark.is_high_contrast);
            assert_eq!(light.grid_sel, (207, 228, 247));
            assert_eq!(light.success, (21, 128, 61));
            assert_ne!(light.bg, dark.bg);
            assert_ne!(light.text, dark.text);
        }
    }

    #[test]
    fn system_mode_returns_valid_palette() {
        let p = resolve(ThemeMode::System);
        assert!(p == Palette::LIGHT || p == Palette::DARK || p.is_high_contrast);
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
        for p in [Palette::LIGHT, Palette::DARK] {
            // WCAG 2.2 SC 1.4.3 text contrast (>= 4.5:1) for every active text/surface pair.
            for (name, fg, bg) in [
                ("text on bg", p.text, p.bg),
                ("text on panel_bg", p.text, p.panel_bg),
                ("text on list_sel", p.text, p.list_sel),
                ("text on grid_sel", p.text, p.grid_sel),
                ("text on hover", p.text, p.hover),
                ("text on control_hover", p.text, p.control_hover),
                ("text on row_btn_hover", p.text, p.row_btn_hover),
                ("text on field_bg", p.text, p.field_bg),
                ("text on input_bg", p.text, p.input_bg),
                ("dim on bg", p.dim, p.bg),
                ("dim on panel_bg", p.dim, p.panel_bg),
                ("dim on list_sel", p.dim, p.list_sel),
                ("dim on grid_sel", p.dim, p.grid_sel),
                ("dim on hover", p.dim, p.hover),
                ("dim on control_hover", p.dim, p.control_hover),
                ("dim on field_bg", p.dim, p.field_bg),
                ("faint on bg", p.faint, p.bg),
                ("faint on panel_bg", p.faint, p.panel_bg),
                ("faint on input_bg", p.faint, p.input_bg),
                ("faint on field_bg", p.faint, p.field_bg),
                ("faint on hover", p.faint, p.hover),
                ("faint on list_sel", p.faint, p.list_sel),
                ("accent_text on accent", p.accent_text, p.accent),
                ("accent_text on accent_hover", p.accent_text, p.accent_hover),
                ("accent_text on success", p.accent_text, p.success),
                ("accent_text on warning", p.accent_text, p.warning),
                ("accent on bg", p.accent, p.bg),
                ("accent on panel_bg", p.accent, p.panel_bg),
                ("danger on bg", p.danger, p.bg),
                ("danger on panel_bg", p.danger, p.panel_bg),
                ("danger on list_sel", p.danger, p.list_sel),
            ] {
                let ratio = contrast_ratio(fg, bg);
                assert!(
                    ratio >= 4.5,
                    "is_dark={}: {name} contrast {ratio:.2} < 4.5",
                    p.is_dark
                );
            }

            // WCAG 2.2 SC 1.4.11 non-text contrast (>= 3.0:1) for every border, icon, scrollbar,
            // and selection boundary.
            for (name, fg, bg) in [
                ("icon_muted on list_sel", p.icon_muted, p.list_sel),
                ("icon_muted on row_btn_hover", p.icon_muted, p.row_btn_hover),
                ("icon_muted on hover", p.icon_muted, p.hover),
                ("scrollbar on bg", p.scrollbar, p.bg),
                ("dashed on bg", p.dashed, p.bg),
                ("dashed on hover", p.dashed, p.hover),
                ("dashed on panel_bg", p.dashed, p.panel_bg),
                ("btn_border on panel_bg", p.btn_border, p.panel_bg),
                ("btn_border on control_hover", p.btn_border, p.control_hover),
                ("field_border on field_bg", p.field_border, p.field_bg),
                ("field_border on input_bg", p.field_border, p.input_bg),
                ("field_border on panel_bg", p.field_border, p.panel_bg),
                ("grid_sel_border on bg", p.grid_sel_border, p.bg),
                ("grid_sel_border on grid_sel", p.grid_sel_border, p.grid_sel),
                ("grid_sel_border on list_sel", p.grid_sel_border, p.list_sel),
            ] {
                let ratio = contrast_ratio(fg, bg);
                assert!(
                    ratio >= 3.0,
                    "is_dark={}: {name} contrast {ratio:.2} < 3.0",
                    p.is_dark
                );
            }

            // Hover steps must remain perceptibly distinct from their resting surfaces.
            assert!(
                contrast_ratio(p.hover, p.bg) >= 1.12,
                "is_dark={}: hover vs bg",
                p.is_dark
            );
            assert!(
                contrast_ratio(p.control_hover, p.panel_bg) >= 1.15,
                "is_dark={}: control_hover vs panel_bg",
                p.is_dark
            );
            assert!(
                contrast_ratio(p.control_hover, p.input_bg) >= 1.05,
                "is_dark={}: control_hover vs input_bg",
                p.is_dark
            );
            assert!(
                contrast_ratio(p.row_btn_hover, p.list_sel) >= 1.15,
                "is_dark={}: row_btn_hover vs list_sel",
                p.is_dark
            );
        }
        assert!(
            relative_luminance(Palette::LIGHT.input_bg) < relative_luminance(Palette::LIGHT.bg)
        );
    }

    #[test]
    fn high_contrast_palette_handles_dark_light_and_low_contrast_fallbacks() {
        // Windows Aquatic-like dark Contrast Theme.
        let dark_hc = Palette::from_high_contrast_colors(HighContrastColors {
            window: (32, 32, 32),
            window_text: (255, 255, 255),
            highlight: (142, 227, 240),
            highlight_text: (38, 59, 80),
            gray_text: (166, 166, 166),
            btn_face: (32, 32, 32),
            btn_text: (255, 255, 255),
            hotlight: (117, 233, 252),
        });
        assert!(dark_hc.is_dark);
        assert!(dark_hc.is_high_contrast);
        assert!(contrast_ratio(dark_hc.text, dark_hc.bg) >= 4.5);
        assert!(contrast_ratio(dark_hc.faint, dark_hc.bg) >= 4.5);
        assert!(contrast_ratio(dark_hc.accent_text, dark_hc.accent) >= 4.5);
        assert!(contrast_ratio(dark_hc.danger, dark_hc.bg) >= 4.5);
        assert!(contrast_ratio(dark_hc.btn_border, dark_hc.panel_bg) >= 3.0);
        assert!(contrast_ratio(dark_hc.grid_sel_border, dark_hc.bg) >= 3.0);

        // Windows Desert-like light Contrast Theme.
        let light_hc = Palette::from_high_contrast_colors(HighContrastColors {
            window: (255, 250, 239),
            window_text: (61, 61, 61),
            highlight: (144, 57, 9),
            highlight_text: (255, 245, 227),
            gray_text: (103, 103, 103),
            btn_face: (255, 250, 239),
            btn_text: (32, 32, 32),
            hotlight: (28, 94, 117),
        });
        assert!(!light_hc.is_dark);
        assert!(light_hc.is_high_contrast);
        assert!(contrast_ratio(light_hc.text, light_hc.bg) >= 4.5);
        assert!(contrast_ratio(light_hc.faint, light_hc.bg) >= 4.5);
        assert!(contrast_ratio(light_hc.accent_text, light_hc.accent) >= 4.5);
        assert!(contrast_ratio(light_hc.danger, light_hc.bg) >= 4.5);
        assert!(contrast_ratio(light_hc.btn_border, light_hc.panel_bg) >= 3.0);

        // Adversarial custom theme with low-contrast hotlight/gray_text must fall back safely.
        let fallback_hc = Palette::from_high_contrast_colors(HighContrastColors {
            window: (0, 0, 0),
            window_text: (255, 255, 255),
            highlight: (12, 12, 12),
            highlight_text: (20, 20, 20),
            gray_text: (30, 30, 30),
            btn_face: (10, 10, 10),
            btn_text: (25, 25, 25),
            hotlight: (18, 18, 18),
        });
        assert!(fallback_hc.is_high_contrast);
        assert!(contrast_ratio(fallback_hc.text, fallback_hc.bg) >= 4.5);
        assert!(contrast_ratio(fallback_hc.dim, fallback_hc.bg) >= 4.5);
        assert!(contrast_ratio(fallback_hc.faint, fallback_hc.bg) >= 4.5);
        assert!(contrast_ratio(fallback_hc.accent, fallback_hc.bg) >= 3.0);
        assert!(contrast_ratio(fallback_hc.accent_text, fallback_hc.accent) >= 4.5);
        assert!(contrast_ratio(fallback_hc.danger, fallback_hc.bg) >= 4.5);
    }
}

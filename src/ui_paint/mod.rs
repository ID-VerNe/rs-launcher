//! Pure `windows-sys` GDI/GDI+ double-buffered renderer for all 5 launcher views.
//!
//! Anti-aliased rounded shapes are drawn via GDI+, ClearType text via GDI, and shell icons
//! via `DrawIconEx`. All geometry constants and corner radii come from `crate::ui_state`.

#![allow(unsafe_op_in_unsafe_fn)]

mod primitives;
mod views;

use std::collections::HashMap;
use std::ptr::null_mut;

use windows_sys::Win32::Foundation::RECT;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::Graphics::GdiPlus::{
    GdipCreateFromHDC, GdipDeleteGraphics, GdipSetSmoothingMode, GpGraphics, SmoothingModeAntiAlias,
};

use crate::theme::Palette;
use crate::ui_state::{Rect, UiState, ViewMode};

pub use primitives::{
    F_COUNT, F_ICON, F_ICON_LARGE, F_INPUT, F_NAME, F_SMALL, F_SUB, F_TITLE, Fonts, create_fonts,
    destroy_fonts,
};

pub struct PaintCtx<'a> {
    pub state: &'a UiState,
    pub pal: &'a Palette,
    pub scale: f32,
    pub fonts: &'a Fonts,
    pub icons_large: &'a HashMap<String, isize>,
    pub icons_small: &'a HashMap<String, isize>,
}

impl<'a> PaintCtx<'a> {
    #[inline]
    pub(crate) fn px(&self, v: i32) -> i32 {
        (v as f32 * self.scale).round() as i32
    }

    #[inline]
    pub(crate) fn pf(&self, v: i32) -> f32 {
        v as f32 * self.scale
    }

    #[inline]
    pub(crate) fn rect(&self, r: Rect) -> RECT {
        RECT {
            left: self.px(r.left),
            top: self.px(r.top),
            right: self.px(r.right),
            bottom: self.px(r.bottom),
        }
    }

    #[inline]
    pub(crate) fn hovered(&self, r: Rect) -> bool {
        self.state.hover_pos.is_some_and(|(x, y)| r.contains(x, y))
    }

    pub(crate) fn icon_for(&self, target: &str, large: bool) -> isize {
        let key = crate::favicon::favicon_cache_target(target)
            .unwrap_or_else(|| crate::model::normalize_target_key(target));
        let map = if large {
            self.icons_large
        } else {
            self.icons_small
        };
        map.get(&key)
            .copied()
            .or_else(|| {
                // Share decoded favicons across small/large icon maps.
                let other = if large {
                    self.icons_small
                } else {
                    self.icons_large
                };
                crate::favicon::favicon_cache_target(target)?;
                other.get(&key).copied()
            })
            .unwrap_or(0)
    }
}

/// Double-buffered entry point called from `WM_PAINT`.
///
/// # Safety
/// `dc` must be a valid Win32 device context handle and `ctx.fonts` / icon handles must remain
/// valid for the duration of the call.
pub unsafe fn paint_window(dc: HDC, w: i32, h: i32, ctx: &PaintCtx<'_>) {
    if w <= 0 || h <= 0 {
        return;
    }
    let mem = CreateCompatibleDC(dc);
    if mem.is_null() {
        return;
    }
    let bmp = CreateCompatibleBitmap(dc, w, h);
    if bmp.is_null() {
        DeleteDC(mem);
        return;
    }
    let old = SelectObject(mem, bmp);

    draw_scene(mem, w, h, ctx);

    BitBlt(dc, 0, 0, w, h, mem, 0, 0, SRCCOPY);
    SelectObject(mem, old);
    DeleteObject(bmp);
    DeleteDC(mem);
}

unsafe fn draw_scene(dc: HDC, w: i32, h: i32, ctx: &PaintCtx<'_>) {
    SetBkMode(dc, TRANSPARENT as i32);
    primitives::fill_rect_gdi(dc, 0, 0, w, h, ctx.pal.bg);

    let mut g: *mut GpGraphics = null_mut();
    if GdipCreateFromHDC(dc, &mut g) != 0 || g.is_null() {
        return;
    }
    GdipSetSmoothingMode(g, SmoothingModeAntiAlias);
    let _fonts_guard = primitives::ActiveFontsGuard::enter(ctx.fonts);

    match ctx.state.view {
        ViewMode::Grid => views::grid::draw(dc, g, ctx),
        ViewMode::SearchList => views::search_list::draw(dc, g, ctx),
        ViewMode::ActionPanel => views::action_panel::draw(dc, g, ctx),
        ViewMode::AddView(tab) => views::add_view::draw(dc, g, ctx, tab),
        ViewMode::Settings => views::settings::draw(dc, g, ctx),
        ViewMode::EditShortcut => views::edit_shortcut::draw(dc, g, ctx),
        ViewMode::WebEngines => views::web_engines::draw(dc, g, ctx),
        ViewMode::AppSources => views::app_sources::draw(dc, g, ctx),
    }

    if let Some(toast) = &ctx.state.status_toast {
        primitives::draw_toast(dc, g, ctx, toast);
    }

    GdipDeleteGraphics(g);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::favicon::favicon_cache_target;
    use crate::model::normalize_target_key;

    fn make_ctx<'a>(
        state: &'a UiState,
        scale: f32,
        fonts: &'a Fonts,
        icons_large: &'a HashMap<String, isize>,
        icons_small: &'a HashMap<String, isize>,
    ) -> PaintCtx<'a> {
        PaintCtx {
            state,
            pal: &Palette::LIGHT,
            scale,
            fonts,
            icons_large,
            icons_small,
        }
    }

    #[test]
    fn paint_ctx_dpi_px_pf_and_rect_rounding() {
        let state = UiState::default();
        let fonts = Fonts::from_handles([0; F_COUNT]);
        let empty = HashMap::new();

        let ctx_100 = make_ctx(&state, 1.0, &fonts, &empty, &empty);
        assert_eq!(ctx_100.px(10), 10);
        assert!((ctx_100.pf(10) - 10.0).abs() < 1e-6);
        let r100 = ctx_100.rect(Rect::new(1, 2, 3, 4));
        assert_eq!((r100.left, r100.top, r100.right, r100.bottom), (1, 2, 3, 4));

        let ctx_125 = make_ctx(&state, 1.25, &fonts, &empty, &empty);
        assert_eq!(ctx_125.px(1), 1);
        assert_eq!(ctx_125.px(2), 3);
        assert_eq!(ctx_125.px(3), 4);
        assert!((ctx_125.pf(3) - 3.75).abs() < 1e-6);
        let r125 = ctx_125.rect(Rect::new(2, 3, 10, 14));
        assert_eq!(
            (r125.left, r125.top, r125.right, r125.bottom),
            (3, 4, 13, 18)
        );

        let ctx_150 = make_ctx(&state, 1.5, &fonts, &empty, &empty);
        assert_eq!(ctx_150.px(1), 2);
        assert_eq!(ctx_150.px(3), 5);
        assert!((ctx_150.pf(3) - 4.5).abs() < 1e-6);
    }

    #[test]
    fn paint_ctx_hovered_checks_half_open_rect_bounds() {
        let mut state = UiState::default();
        let fonts = Fonts::from_handles([0; F_COUNT]);
        let empty = HashMap::new();
        let r = Rect::new(10, 20, 30, 40);

        state.hover_pos = None;
        assert!(!make_ctx(&state, 1.0, &fonts, &empty, &empty).hovered(r));

        state.hover_pos = Some((10, 20));
        assert!(make_ctx(&state, 1.0, &fonts, &empty, &empty).hovered(r));

        state.hover_pos = Some((29, 39));
        assert!(make_ctx(&state, 1.0, &fonts, &empty, &empty).hovered(r));

        state.hover_pos = Some((30, 25));
        assert!(!make_ctx(&state, 1.0, &fonts, &empty, &empty).hovered(r));

        state.hover_pos = Some((15, 40));
        assert!(!make_ctx(&state, 1.0, &fonts, &empty, &empty).hovered(r));
    }

    #[test]
    fn paint_ctx_icon_for_isolates_paths_and_shares_http_favicons() {
        let state = UiState::default();
        let fonts = Fonts::from_handles([0; F_COUNT]);
        let mut icons_large = HashMap::new();
        let mut icons_small = HashMap::new();

        let large_only_path = r"C:\Apps\LargeOnly.exe";
        let small_only_path = r"C:\Apps\SmallOnly.exe";
        icons_large.insert(normalize_target_key(large_only_path), 1001);
        icons_small.insert(normalize_target_key(small_only_path), 2002);

        let gh_url = "https://github.com/ID-VerNe/rs-launcher";
        let gh_key = favicon_cache_target(gh_url).unwrap();
        icons_large.insert(gh_key, 3003);

        let baidu_url = "http://www.baidu.com/s?wd=rust";
        let baidu_key = favicon_cache_target(baidu_url).unwrap();
        icons_small.insert(baidu_key, 4004);

        let ctx = make_ctx(&state, 1.0, &fonts, &icons_large, &icons_small);

        // Normal paths stay isolated to their respective size map.
        assert_eq!(ctx.icon_for(large_only_path, true), 1001);
        assert_eq!(ctx.icon_for(large_only_path, false), 0);
        assert_eq!(ctx.icon_for(small_only_path, false), 2002);
        assert_eq!(ctx.icon_for(small_only_path, true), 0);
        assert_eq!(ctx.icon_for(r"C:\Apps\Missing.exe", true), 0);

        // HTTP/HTTPS favicons share decoded handles across large and small maps.
        assert_eq!(ctx.icon_for(gh_url, true), 3003);
        assert_eq!(ctx.icon_for(gh_url, false), 3003);
        assert_eq!(ctx.icon_for(baidu_url, false), 4004);
        assert_eq!(ctx.icon_for(baidu_url, true), 4004);
    }

    #[cfg(windows)]
    #[test]
    fn paint_window_returns_safely_on_zero_and_negative_dimensions() {
        let state = UiState::default();
        let fonts = Fonts::from_handles([0; F_COUNT]);
        let empty = HashMap::new();
        let ctx = make_ctx(&state, 1.0, &fonts, &empty, &empty);

        unsafe {
            paint_window(null_mut(), 0, 0, &ctx);
            paint_window(null_mut(), -10, 100, &ctx);
            paint_window(null_mut(), 100, -10, &ctx);
            paint_window(null_mut(), -1, -1, &ctx);
        }
    }
}

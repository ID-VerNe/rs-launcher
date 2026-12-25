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
        let map = if large { self.icons_large } else { self.icons_small };
        map.get(&key).copied().or_else(|| {
            // Share decoded favicons across small/large icon maps.
            let other = if large { self.icons_small } else { self.icons_large };
            crate::favicon::favicon_cache_target(target)?;
            other.get(&key).copied()
        }).unwrap_or(0)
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
    }

    if let Some(toast) = &ctx.state.status_toast {
        primitives::draw_toast(dc, g, ctx, toast);
    }

    GdipDeleteGraphics(g);
}

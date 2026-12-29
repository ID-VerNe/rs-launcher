//! Shared GDI/GDI+ drawing primitives, font lifecycle, and reusable UI chrome.

#![allow(unsafe_op_in_unsafe_fn)]

use std::cell::Cell;
use std::ops::Index;
use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::{RECT, SIZE};
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::Graphics::GdiPlus::{
    DashStyleDash, FillModeAlternate, GdipAddPathArc, GdipClosePathFigure, GdipCreatePath,
    GdipCreatePen1, GdipCreateSolidFill, GdipDeleteBrush, GdipDeletePath, GdipDeletePen,
    GdipDrawPath, GdipFillEllipse, GdipFillPath, GdipSetPenDashStyle, GpBrush, GpGraphics, GpPath,
    GpPen, GpSolidFill, UnitPixel,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{DI_NORMAL, DrawIconEx};

use crate::model::ShortcutKind;
use crate::theme::{Palette, Rgb};
use crate::ui_state::{
    self, BACK_BTN_RECT, FocusRegion, RADIUS_BADGE, RADIUS_ITEM, Rect, SEARCH_RADIUS, ViewMode,
};

use super::PaintCtx;

pub const F_TITLE: usize = 0;
pub const F_INPUT: usize = 1;
pub const F_NAME: usize = 2;
pub const F_SUB: usize = 3;
pub const F_SMALL: usize = 4;
pub const F_ICON: usize = 5;
/// Larger MDL2 size (24 logical px) for the grid's `+ 添加` tile, whose plus must carry the
/// same optical weight as the neighbouring 28–34px app icons.
pub const F_ICON_LARGE: usize = 6;
pub const F_COUNT: usize = 7;

/// Owned set of DPI-scaled GDI font handles plus their per-instance optical-centring cache.
///
/// Storing the optical-shift cache on `Fonts` guarantees it is automatically cleared on
/// `destroy_fonts` / DPI changes, avoiding stale metrics on `HFONT` handle reuse and unbounded
/// global growth.
pub struct Fonts {
    handles: [isize; F_COUNT],
    optical_dy: [Cell<Option<i32>>; F_COUNT],
}

impl Index<usize> for Fonts {
    type Output = isize;

    #[inline]
    fn index(&self, idx: usize) -> &Self::Output {
        &self.handles[idx]
    }
}

impl Fonts {
    #[cfg(test)]
    pub(crate) fn from_handles(handles: [isize; F_COUNT]) -> Self {
        Self {
            handles,
            optical_dy: [const { Cell::new(None) }; F_COUNT],
        }
    }

    pub(crate) fn clear_optical_cache(&mut self) {
        for dy in &mut self.optical_dy {
            dy.set(None);
        }
    }

    pub(crate) fn optical_dy_with(&self, font: isize, measure: impl FnOnce() -> i32) -> i32 {
        if let Some(idx) = self.handles.iter().position(|&h| h == font && h != 0) {
            if let Some(dy) = self.optical_dy[idx].get() {
                return dy;
            }
            let dy = measure();
            self.optical_dy[idx].set(Some(dy));
            return dy;
        }
        measure()
    }

    unsafe fn optical_dy_for(&self, dc: HDC, font: isize) -> i32 {
        self.optical_dy_with(font, || measure_optical_center_dy(dc, font))
    }
}

thread_local! {
    static ACTIVE_FONTS: Cell<*const Fonts> = const { Cell::new(null()) };
}

/// Scoped guard that binds `ctx.fonts` for the duration of a `WM_PAINT` `draw_scene` call so
/// `draw_text` resolves optical metrics from the active `Fonts` instance.
pub(crate) struct ActiveFontsGuard {
    prev: *const Fonts,
}

impl ActiveFontsGuard {
    pub(crate) fn enter(fonts: &Fonts) -> Self {
        let prev = ACTIVE_FONTS.with(|slot| {
            let old = slot.get();
            slot.set(fonts as *const Fonts);
            old
        });
        Self { prev }
    }
}

impl Drop for ActiveFontsGuard {
    fn drop(&mut self) {
        ACTIVE_FONTS.with(|slot| slot.set(self.prev));
    }
}

/// Creates the ClearType UI fonts scaled to the monitor DPI factor.
///
/// Sizes are logical pixels (em height at 100% DPI, scaled by `scale`), not typographic
/// points. Smallest body/caption size is 11 logical px; `F_SUB` is 12, `F_NAME` 13,
/// `F_INPUT` 15, `F_TITLE` 16. `F_ICON` is Segoe MDL2 Assets glyphs.
///
/// # Safety
/// Caller must eventually release the returned GDI font handles via `destroy_fonts`.
pub unsafe fn create_fonts(scale: f32) -> Fonts {
    let mk = |size_px: i32, weight: i32, face: &str| -> isize {
        let h = -((size_px as f32 * scale).round() as i32);
        let wface = crate::win_shell::to_wide(face);
        CreateFontW(
            h,
            0,
            0,
            0,
            weight,
            0,
            0,
            0,
            DEFAULT_CHARSET as u32,
            OUT_DEFAULT_PRECIS as u32,
            CLIP_DEFAULT_PRECIS as u32,
            CLEARTYPE_QUALITY as u32,
            DEFAULT_PITCH as u32,
            wface.as_ptr(),
        ) as isize
    };
    let ui = "Microsoft YaHei UI";
    Fonts {
        handles: [
            mk(16, FW_SEMIBOLD as i32, ui),                // F_TITLE
            mk(15, FW_NORMAL as i32, ui),                  // F_INPUT
            mk(13, FW_MEDIUM as i32, ui),                  // F_NAME
            mk(12, FW_NORMAL as i32, ui),                  // F_SUB
            mk(11, FW_NORMAL as i32, ui),                  // F_SMALL
            mk(15, FW_NORMAL as i32, "Segoe MDL2 Assets"), // F_ICON
            mk(24, FW_NORMAL as i32, "Segoe MDL2 Assets"), // F_ICON_LARGE
        ],
        optical_dy: [const { Cell::new(None) }; F_COUNT],
    }
}

/// Destroys all non-zero GDI font handles in `fonts`, zeroes the handles, and clears the cached
/// optical-centring metrics.
///
/// # Safety
/// Every non-zero handle in `fonts` must be a valid GDI font handle owned by the caller.
pub unsafe fn destroy_fonts(fonts: &mut Fonts) {
    for f in &mut fonts.handles {
        if *f != 0 {
            DeleteObject(*f as _);
            *f = 0;
        }
    }
    fonts.clear_optical_cache();
}

pub(crate) const fn centered_square_rect(outer: Rect, top_offset: i32, size: i32) -> Rect {
    let left = outer.left + (outer.width() - size) / 2;
    let top = outer.top + top_offset;
    Rect::new(left, top, left + size, top + size)
}

pub(crate) fn resolve_icon_src<'a>(
    ctx: &PaintCtx<'_>,
    icon_path: Option<&'a str>,
    fallback: &'a str,
) -> &'a str {
    icon_path
        .filter(|p| !p.trim().is_empty() && ctx.icon_for(p, true) != 0)
        .unwrap_or(fallback)
}

pub(crate) unsafe fn fill_rect_gdi(dc: HDC, l: i32, t: i32, r: i32, b: i32, c: Rgb) {
    let br = CreateSolidBrush(Palette::to_colorref(c));
    if !br.is_null() {
        FillRect(
            dc,
            &RECT {
                left: l,
                top: t,
                right: r,
                bottom: b,
            },
            br,
        );
        DeleteObject(br);
    }
}

fn clamp_round_radius(w: f32, h: f32, r: f32) -> f32 {
    let max_r = (w.min(h) / 2.0).max(0.5);
    r.clamp(0.5, max_r)
}

unsafe fn make_round_path(x: f32, y: f32, w: f32, h: f32, r: f32) -> *mut GpPath {
    let r = clamp_round_radius(w, h, r);
    let d = r * 2.0;
    let mut path: *mut GpPath = null_mut();
    if GdipCreatePath(FillModeAlternate, &mut path) != 0 || path.is_null() {
        return null_mut();
    }
    GdipAddPathArc(path, x, y, d, d, 180.0, 90.0);
    GdipAddPathArc(path, x + w - d, y, d, d, 270.0, 90.0);
    GdipAddPathArc(path, x + w - d, y + h - d, d, d, 0.0, 90.0);
    GdipAddPathArc(path, x, y + h - d, d, d, 90.0, 90.0);
    GdipClosePathFigure(path);
    path
}

pub(crate) unsafe fn fill_round(
    g: *mut GpGraphics,
    ctx: &PaintCtx<'_>,
    r: Rect,
    radius: i32,
    c: Rgb,
) {
    let path = make_round_path(
        ctx.pf(r.left),
        ctx.pf(r.top),
        ctx.pf(r.width()),
        ctx.pf(r.height()),
        ctx.pf(radius),
    );
    if path.is_null() {
        return;
    }
    let mut brush: *mut GpSolidFill = null_mut();
    if GdipCreateSolidFill(Palette::to_argb(c, 255), &mut brush) == 0 && !brush.is_null() {
        GdipFillPath(g, brush as *mut GpBrush, path);
        GdipDeleteBrush(brush as *mut GpBrush);
    }
    GdipDeletePath(path);
}

pub(crate) unsafe fn stroke_round(
    g: *mut GpGraphics,
    ctx: &PaintCtx<'_>,
    r: Rect,
    radius: i32,
    c: Rgb,
    width: f32,
    dashed: bool,
) {
    let path = make_round_path(
        ctx.pf(r.left) + 0.5,
        ctx.pf(r.top) + 0.5,
        ctx.pf(r.width()) - 1.0,
        ctx.pf(r.height()) - 1.0,
        ctx.pf(radius),
    );
    if path.is_null() {
        return;
    }
    let mut pen: *mut GpPen = null_mut();
    if GdipCreatePen1(
        Palette::to_argb(c, 255),
        width * ctx.scale,
        UnitPixel,
        &mut pen,
    ) == 0
        && !pen.is_null()
    {
        if dashed {
            GdipSetPenDashStyle(pen, DashStyleDash);
        }
        GdipDrawPath(g, pen, path);
        GdipDeletePen(pen);
    }
    GdipDeletePath(path);
}

/// Draws a keyboard-only (`:focus-visible`) rounded focus ring in `ctx.pal.accent`.
pub(crate) unsafe fn draw_focus_ring(g: *mut GpGraphics, ctx: &PaintCtx<'_>, r: Rect, radius: i32) {
    if !ctx.state.keyboard_focus_visible {
        return;
    }
    stroke_round(g, ctx, r, radius, ctx.pal.accent, 1.6, false);
}

pub(crate) unsafe fn fill_circle(g: *mut GpGraphics, x: f32, y: f32, d: f32, c: Rgb) {
    let mut brush: *mut GpSolidFill = null_mut();
    if GdipCreateSolidFill(Palette::to_argb(c, 255), &mut brush) == 0 && !brush.is_null() {
        GdipFillEllipse(g, brush as *mut GpBrush, x, y, d, d);
        GdipDeleteBrush(brush as *mut GpBrush);
    }
}

/// Computes the vertical optical nudge (physical px, upward when positive) that moves the ink of
/// a single-line, `DT_VCENTER`-centred reference glyph onto the rect's geometric centre.
///
/// `DrawText` centres the full `tmHeight` (ascent + descent) line box, not the ink: the baseline
/// ends up `tmAscent - tmHeight/2` below the rect centre, and the glyph's ink centre sits
/// `origin_y - bb_h/2` above the baseline (glyph origin is measured up from the baseline).
fn optical_shift_from_metrics(
    tm_ascent: i32,
    tm_height: i32,
    glyph_origin_y: i32,
    glyph_bb_h: u32,
) -> i32 {
    if tm_height <= 0 || glyph_bb_h == 0 {
        return 0;
    }
    let baseline_below_center = tm_ascent as f32 - tm_height as f32 / 2.0;
    let ink_center_below_baseline = glyph_bb_h as f32 / 2.0 - glyph_origin_y as f32;
    (baseline_below_center + ink_center_below_baseline).round() as i32
}

/// Measures the optical shift for `font` on the current DC, caching the result inside the active
/// `Fonts` instance so it is cleared automatically on `destroy_fonts` / DPI changes.
///
/// Only the YaHei UI text face is adjusted: GDI's `DT_VCENTER` centres its line box slightly
/// below the CJK/mixed ink body, so every label, button caption, chip and subtitle renders
/// ~0.4–0.8 logical px low (measured on screenshots at 125% DPI). MDL2 icon glyphs are drawn
/// centred in their own em box and must stay untouched.
unsafe fn optical_center_dy(dc: HDC, font: isize) -> i32 {
    let active = ACTIVE_FONTS.with(|slot| slot.get());
    if !active.is_null() {
        return (*active).optical_dy_for(dc, font);
    }
    measure_optical_center_dy(dc, font)
}

unsafe fn measure_optical_center_dy(dc: HDC, font: isize) -> i32 {
    let old = SelectObject(dc, font as _);
    let mut face = [0u16; 64];
    let face_len = GetTextFaceW(dc, face.len() as i32, face.as_mut_ptr());
    let is_ui_face = face_len > 1
        && String::from_utf16_lossy(&face[..(face_len as usize - 1)]) == "Microsoft YaHei UI";
    let mut tm: TEXTMETRICW = std::mem::zeroed();
    let tm_ok = GetTextMetricsW(dc, &mut tm) != 0;
    // Reference glyph U+4E2D: CJK labels dominate every caption and share this ink band.
    let mut gm: GLYPHMETRICS = std::mem::zeroed();
    let mat = MAT2 {
        eM11: FIXED { fract: 0, value: 1 },
        eM12: FIXED { fract: 0, value: 0 },
        eM21: FIXED { fract: 0, value: 0 },
        eM22: FIXED { fract: 0, value: 1 },
    };
    let gm_ok = GetGlyphOutlineW(dc, 0x4E2D, GGO_METRICS, &mut gm, 0, null_mut(), &mat) != u32::MAX;
    SelectObject(dc, old);
    if !is_ui_face || !tm_ok || !gm_ok {
        return 0;
    }
    optical_shift_from_metrics(
        tm.tmAscent,
        tm.tmHeight,
        gm.gmptGlyphOrigin.y,
        gm.gmBlackBoxY,
    )
}

pub(crate) unsafe fn draw_text(dc: HDC, font: isize, c: Rgb, mut r: RECT, text: &str, flags: u32) {
    if text.is_empty() {
        return;
    }
    // Optically centre single-line text: shift the rect up by the font's measured ink-centre
    // offset so `DT_VCENTER` lands the glyph body on the geometric centre (Apple #4/#5/#7).
    if flags & DT_VCENTER != 0 && flags & DT_SINGLELINE != 0 {
        let dy = optical_center_dy(dc, font);
        if dy != 0 {
            r.top -= dy;
            r.bottom -= dy;
        }
    }
    let w: Vec<u16> = text.encode_utf16().collect();
    let old = SelectObject(dc, font as _);
    SetTextColor(dc, Palette::to_colorref(c));
    DrawTextW(dc, w.as_ptr(), w.len() as i32, &mut r, flags | DT_NOPREFIX);
    SelectObject(dc, old);
}

pub(crate) unsafe fn text_width(dc: HDC, font: isize, text: &str) -> i32 {
    if text.is_empty() {
        return 0;
    }
    let w: Vec<u16> = text.encode_utf16().collect();
    let old = SelectObject(dc, font as _);
    let mut sz = SIZE { cx: 0, cy: 0 };
    GetTextExtentPoint32W(dc, w.as_ptr(), w.len() as i32, &mut sz);
    SelectObject(dc, old);
    sz.cx
}

fn host_matches(host: &str, domain: &str) -> bool {
    host == domain
        || (host.len() > domain.len()
            && host.ends_with(domain)
            && host.as_bytes()[host.len() - domain.len() - 1] == b'.')
}

fn parse_url_parts(target: &str) -> Option<(String, &str, &str)> {
    let trimmed = target.trim();
    let rest = if trimmed.len() >= 8 && trimmed[..8].eq_ignore_ascii_case("https://") {
        &trimmed[8..]
    } else if trimmed.len() >= 7 && trimmed[..7].eq_ignore_ascii_case("http://") {
        &trimmed[7..]
    } else {
        return None;
    };
    let auth_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..auth_end];
    if authority.is_empty() {
        return None;
    }
    let host_port = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
    let host = if host_port.starts_with('[') {
        host_port.split(']').next()?.trim_start_matches('[')
    } else {
        host_port.split(':').next().unwrap_or("")
    };
    if host.is_empty() {
        return None;
    }
    let tail = &rest[auth_end..];
    let tail_no_frag = tail.split('#').next().unwrap_or("");
    let (path, query) = tail_no_frag.split_once('?').unwrap_or((tail_no_frag, ""));
    Some((host.to_ascii_lowercase(), path, query))
}

fn has_query_param(query: &str, key: &str, val: &str) -> bool {
    query.split('&').any(|pair| {
        pair.split_once('=')
            .is_some_and(|(k, v)| k.eq_ignore_ascii_case(key) && v.eq_ignore_ascii_case(val))
    })
}

const BADGE_FG_LIGHT: Rgb = (255, 255, 255);

fn badge_colors(pal: &Palette, bg: Rgb) -> (Rgb, Rgb) {
    if pal.is_high_contrast {
        (pal.accent, pal.accent_text)
    } else {
        (bg, BADGE_FG_LIGHT)
    }
}

fn url_badge_spec(target: &str) -> (Rgb, &'static str, bool) {
    let Some((host, path, query)) = parse_url_parts(target) else {
        return ((37, 99, 235), "\u{E774}", true);
    };
    if host_matches(&host, "google.com")
        && path.eq_ignore_ascii_case("/search")
        && has_query_param(query, "udm", "50")
    {
        ((79, 70, 229), "AI", false)
    } else if host_matches(&host, "google.com") {
        ((26, 115, 232), "G", false)
    } else if host_matches(&host, "fanyi.baidu.com") {
        ((29, 78, 216), "译", false)
    } else if host_matches(&host, "baidu.com") {
        ((41, 50, 225), "百", false)
    } else if host_matches(&host, "github.com") {
        ((36, 41, 47), "GH", false)
    } else {
        ((37, 99, 235), "\u{E774}", true)
    }
}

fn virtual_badge_spec(target: &str) -> Option<(&'static str, Rgb)> {
    if target.starts_with("ms-settings:") {
        Some(("\u{E713}", (29, 78, 216)))
    } else if target.starts_with("calc:") {
        Some(("\u{E8EF}", (4, 120, 87)))
    } else if target.starts_with("cmd:") {
        Some(("\u{E756}", (51, 65, 85)))
    } else if target.starts_with("sys:") {
        Some(match target {
            "sys:lock" => ("\u{E72E}", (29, 78, 216)),
            "sys:sleep" => ("\u{E708}", (67, 56, 202)),
            "sys:hibernate" => ("\u{E823}", (109, 40, 217)),
            "sys:restart" => ("\u{E777}", (180, 83, 9)),
            "sys:shutdown" => ("\u{E7E8}", (185, 28, 28)),
            "sys:signout" => ("\u{F3B1}", (194, 65, 12)),
            "sys:recycle-open" => ("\u{E74D}", (4, 120, 87)),
            "sys:recycle-empty" => ("\u{E74D}", (185, 28, 28)),
            _ => ("\u{E7E8}", (51, 65, 85)),
        })
    } else if target.starts_with("win:") {
        Some(("\u{E737}", (29, 78, 216)))
    } else {
        None
    }
}

fn fallback_kind_badge_colors(pal: &Palette, kind: ShortcutKind) -> (Rgb, Rgb) {
    match kind {
        ShortcutKind::App => (pal.accent, pal.accent_text),
        ShortcutKind::Url => badge_colors(pal, (37, 99, 235)),
        ShortcutKind::Folder => badge_colors(pal, (180, 83, 9)),
        ShortcutKind::File => badge_colors(pal, (71, 85, 105)),
    }
}

unsafe fn draw_url_badge(dc: HDC, g: *mut GpGraphics, ctx: &PaintCtx<'_>, r: Rect, target: &str) {
    let (raw_bg, label, is_glyph) = url_badge_spec(target);
    let (bg, fg) = badge_colors(ctx.pal, raw_bg);
    fill_round(g, ctx, r, RADIUS_BADGE, bg);
    let font = if is_glyph {
        ctx.fonts[F_ICON]
    } else if label.len() > 1 {
        ctx.fonts[F_SMALL]
    } else {
        ctx.fonts[F_NAME]
    };
    draw_text(
        dc,
        font,
        fg,
        ctx.rect(r),
        label,
        DT_CENTER | DT_VCENTER | DT_SINGLELINE,
    );
}

/// Draws a cached shell icon for `target`, a branded URL badge for web links, or a rounded
/// initial badge fallback when missing.
pub(crate) unsafe fn draw_item_icon(
    dc: HDC,
    g: *mut GpGraphics,
    ctx: &PaintCtx<'_>,
    r: Rect,
    target: &str,
    kind: ShortcutKind,
    name: &str,
    large: bool,
) {
    if let Some((glyph, raw_bg)) = virtual_badge_spec(target) {
        let (bg, fg) = badge_colors(ctx.pal, raw_bg);
        fill_round(g, ctx, r, RADIUS_BADGE, bg);
        draw_text(
            dc,
            ctx.fonts[F_ICON],
            fg,
            ctx.rect(r),
            glyph,
            DT_CENTER | DT_VCENTER | DT_SINGLELINE,
        );
        return;
    }

    let hicon = ctx.icon_for(target, large);
    if hicon != 0 {
        DrawIconEx(
            dc,
            ctx.px(r.left),
            ctx.px(r.top),
            hicon as _,
            ctx.px(r.width()),
            ctx.px(r.height()),
            0,
            null_mut(),
            DI_NORMAL,
        );
        return;
    }
    let lower = target.to_ascii_lowercase();
    if kind == ShortcutKind::Url || lower.starts_with("http://") || lower.starts_with("https://") {
        draw_url_badge(dc, g, ctx, r, target);
        return;
    }
    let (bg, fg) = fallback_kind_badge_colors(ctx.pal, kind);
    fill_round(g, ctx, r, RADIUS_BADGE, bg);
    let ch = name
        .chars()
        .next()
        .map(|c| c.to_uppercase().to_string())
        .unwrap_or_else(|| "?".to_string());
    draw_text(
        dc,
        ctx.fonts[F_NAME],
        fg,
        ctx.rect(r),
        &ch,
        DT_CENTER | DT_VCENTER | DT_SINGLELINE,
    );
}

/// Draws a vertical text caret centered inside `rc` at `x_px`.
pub(crate) unsafe fn draw_caret(
    dc: HDC,
    ctx: &PaintCtx<'_>,
    rc: RECT,
    x_px: i32,
    height_logical: i32,
) {
    let ch = ctx.px(height_logical);
    let cy = (rc.top + rc.bottom - ch) / 2;
    let cw = ctx.px(2).max(2);
    fill_rect_gdi(dc, x_px, cy, x_px + cw, cy + ch, ctx.pal.accent);
}

/// Resolves `(fill, foreground, border)` for a button-like control.
///
/// States are mutually exclusive in priority order: disabled → primary → selected (active
/// tab / chosen option, accent-filled) → neutral. Neutral controls sit on `panel_bg`, so
/// their hover fill is `control_hover` and their outline is `btn_border` (the card `border`
/// is too close to `panel_bg` to read as a control edge).
fn button_colors(
    pal: &Palette,
    primary: bool,
    active: bool,
    enabled: bool,
    hovered: bool,
) -> (Rgb, Rgb, Option<Rgb>) {
    if !enabled {
        (pal.panel_bg, pal.faint, Some(pal.border))
    } else if primary {
        (
            if hovered {
                pal.accent_hover
            } else {
                pal.accent
            },
            pal.accent_text,
            None,
        )
    } else if active {
        (pal.accent, pal.accent_text, None)
    } else {
        (
            if hovered {
                pal.control_hover
            } else {
                pal.panel_bg
            },
            pal.text,
            Some(pal.btn_border),
        )
    }
}

pub(crate) unsafe fn draw_button(
    dc: HDC,
    g: *mut GpGraphics,
    ctx: &PaintCtx<'_>,
    r: Rect,
    label: &str,
    primary: bool,
    active: bool,
) {
    draw_button_ex(dc, g, ctx, r, label, primary, active, true);
}

/// Like `draw_button`, with an explicit `enabled` flag. A disabled control keeps the neutral
/// fill, shows `faint` text for the label and never reacts to hover.
pub(crate) unsafe fn draw_button_ex(
    dc: HDC,
    g: *mut GpGraphics,
    ctx: &PaintCtx<'_>,
    r: Rect,
    label: &str,
    primary: bool,
    active: bool,
    enabled: bool,
) {
    let hovered = enabled && ctx.hovered(r);
    let (bg, fg, border) = button_colors(ctx.pal, primary, active, enabled, hovered);
    fill_round(g, ctx, r, RADIUS_ITEM, bg);
    if let Some(bc) = border {
        stroke_round(g, ctx, r, RADIUS_ITEM, bc, 1.0, false);
    }
    draw_text(
        dc,
        ctx.fonts[F_NAME],
        fg,
        ctx.rect(r),
        label,
        DT_CENTER | DT_VCENTER | DT_SINGLELINE,
    );
}

/// Compact neutral button carrying a Segoe MDL2 Assets glyph (used by the grid-size
/// stepper). `enabled = false` renders the disabled style (faint glyph, card outline, no
/// hover feedback) and must mirror the hit-test boundary in `ui_state`.
pub(crate) unsafe fn draw_glyph_button(
    dc: HDC,
    g: *mut GpGraphics,
    ctx: &PaintCtx<'_>,
    r: Rect,
    glyph: &str,
    enabled: bool,
) {
    let hovered = enabled && ctx.hovered(r);
    let (bg, fg, border) = button_colors(ctx.pal, false, false, enabled, hovered);
    fill_round(g, ctx, r, RADIUS_ITEM, bg);
    if let Some(bc) = border {
        stroke_round(g, ctx, r, RADIUS_ITEM, bc, 1.0, false);
    }
    draw_text(
        dc,
        ctx.fonts[F_ICON],
        fg,
        ctx.rect(r),
        glyph,
        DT_CENTER | DT_VCENTER | DT_SINGLELINE,
    );
}

pub(crate) unsafe fn draw_search_bar(dc: HDC, g: *mut GpGraphics, ctx: &PaintCtx<'_>) {
    let (win_w, _) = ctx.state.window_size();
    let bar = ui_state::search_bar_rect_w(win_w);
    fill_round(g, ctx, bar, SEARCH_RADIUS, ctx.pal.input_bg);

    let glyph_r = Rect::new(bar.left + 12, bar.top, bar.left + 40, bar.bottom);
    draw_text(
        dc,
        ctx.fonts[F_ICON],
        ctx.pal.dim,
        ctx.rect(glyph_r),
        "\u{E721}",
        DT_CENTER | DT_VCENTER | DT_SINGLELINE,
    );

    // The clear (×) button only appears while a search query is active.
    let show_clear = !ctx.state.query.is_empty() && ctx.state.view == ViewMode::SearchList;
    let text_r = Rect::new(
        bar.left + 42,
        bar.top,
        bar.right - if show_clear { 48 } else { 14 },
        bar.bottom,
    );
    let rc = ctx.rect(text_r);
    if ctx.state.query.is_empty() {
        draw_text(
            dc,
            ctx.fonts[F_INPUT],
            ctx.pal.faint,
            rc,
            "搜索应用、文件，输入网址、算式或 > 命令，? 在线搜索",
            DT_LEFT | DT_VCENTER | DT_SINGLELINE,
        );
        if ctx.state.caret_visible
            && matches!(ctx.state.view, ViewMode::Grid | ViewMode::SearchList)
        {
            draw_caret(dc, ctx, rc, rc.left, 22);
        }
    } else {
        draw_editable_text(
            dc,
            ctx,
            ctx.fonts[F_INPUT],
            rc,
            &ctx.state.query,
            &ctx.state.query_edit,
            ctx.state.view == ViewMode::SearchList,
            22,
        );
    }

    if show_clear {
        let clear_r = ui_state::search_clear_btn_rect_for(win_w);
        if ctx.hovered(clear_r) {
            fill_round(g, ctx, clear_r, RADIUS_ITEM, ctx.pal.control_hover);
        }
        draw_text(
            dc,
            ctx.fonts[F_ICON],
            ctx.pal.dim,
            ctx.rect(clear_r),
            "\u{E711}",
            DT_CENTER | DT_VCENTER | DT_SINGLELINE,
        );
    }
}

/// Renders single-line editable text with an optional selection highlight and positioned caret.
pub(crate) unsafe fn draw_editable_text(
    dc: HDC,
    ctx: &PaintCtx<'_>,
    font: isize,
    rc: RECT,
    text: &str,
    edit: &ui_state::TextEdit,
    focused: bool,
    caret_h: i32,
) {
    let char_len = text.chars().count();
    let char_to_byte = |ci: usize| {
        text.char_indices()
            .nth(ci)
            .map(|(i, _)| i)
            .unwrap_or(text.len())
    };

    if focused && let Some((start, end)) = edit.selection_range(char_len) {
        let x0 = (rc.left + text_width(dc, font, &text[..char_to_byte(start)]))
            .min(rc.right - ctx.px(2));
        let x1 =
            (rc.left + text_width(dc, font, &text[..char_to_byte(end)])).min(rc.right - ctx.px(2));
        let sel_h = ctx.px(caret_h + 4);
        let sy = (rc.top + rc.bottom - sel_h) / 2;
        if x1 > x0 {
            fill_rect_gdi(dc, x0, sy, x1, sy + sel_h, ctx.pal.grid_sel);
        }
    }

    draw_text(
        dc,
        font,
        ctx.pal.text,
        rc,
        text,
        DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
    );

    if focused && ctx.state.caret_visible {
        let prefix = edit.prefix_to_cursor(text);
        let cx = (rc.left + text_width(dc, font, prefix)).min(rc.right - ctx.px(4));
        draw_caret(dc, ctx, rc, cx, caret_h);
    }
}

pub(crate) unsafe fn draw_footer(
    dc: HDC,
    g: *mut GpGraphics,
    ctx: &PaintCtx<'_>,
    hint: &str,
    show_gear: bool,
) {
    let (win_w, win_h) = ctx.state.window_size();
    let content_bottom = win_h - ui_state::FOOTER_H;
    let div_y = ctx.px(content_bottom);
    fill_rect_gdi(
        dc,
        ctx.px(ui_state::OUTER_PAD),
        div_y,
        ctx.px(win_w - ui_state::OUTER_PAD),
        div_y + ctx.px(1).max(1),
        ctx.pal.divider,
    );
    // Persistent 「新版本」 chip on the grid footer while an update awaits action, so the
    // update stays visible between toasts. SearchList/Settings footers stay chip-free.
    let chip = if show_gear && ctx.state.view == ViewMode::Grid && ctx.state.update_pending() {
        Some(ui_state::update_chip_rect_for_size(win_w, win_h))
    } else {
        None
    };
    let temp_badge = if ctx.state.storage_temporary {
        Some(ui_state::temp_storage_badge_rect_for_size(
            win_w,
            win_h,
            show_gear,
            chip.is_some(),
        ))
    } else {
        None
    };
    let hint_right = ui_state::footer_hint_right_for_size(
        win_w,
        win_h,
        show_gear,
        chip.is_some(),
        temp_badge.is_some(),
    );
    let hint_r = Rect::new(
        ui_state::OUTER_PAD,
        content_bottom + 2,
        hint_right,
        win_h - 2,
    );
    draw_text(
        dc,
        ctx.fonts[F_SMALL],
        ctx.pal.faint,
        ctx.rect(hint_r),
        hint,
        DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
    );

    if show_gear {
        let gear_r = ui_state::gear_btn_rect_for_size(win_w, win_h);
        if ctx.hovered(gear_r) {
            fill_round(g, ctx, gear_r, RADIUS_ITEM, ctx.pal.control_hover);
        }
        draw_text(
            dc,
            ctx.fonts[F_ICON],
            ctx.pal.dim,
            ctx.rect(gear_r),
            "\u{E713}",
            DT_CENTER | DT_VCENTER | DT_SINGLELINE,
        );
        if ctx.state.focus_visible_on(FocusRegion::GridGear)
            || ctx.state.focus_visible_on(FocusRegion::SearchListGear)
        {
            draw_focus_ring(g, ctx, gear_r, RADIUS_ITEM);
        }
    }

    if let Some(c) = chip {
        draw_button(dc, g, ctx, c, "新版本", true, false);
        if ctx.state.focus_visible_on(FocusRegion::GridUpdateChip) {
            draw_focus_ring(g, ctx, c.inset(-2, -2), RADIUS_ITEM + 2);
        }
    }

    if let Some(b) = temp_badge {
        fill_round(g, ctx, b, RADIUS_BADGE, ctx.pal.warning);
        draw_text(
            dc,
            ctx.fonts[F_SMALL],
            ctx.pal.accent_text,
            ctx.rect(b),
            "临时模式",
            DT_CENTER | DT_VCENTER | DT_SINGLELINE,
        );
    }
}

fn scrollbar_thumb_rect(
    track_top: i32,
    track_bottom: i32,
    right_x: i32,
    scroll_row: usize,
    visible_rows: usize,
    total_rows: usize,
) -> Option<Rect> {
    if total_rows <= visible_rows || track_bottom <= track_top {
        return None;
    }
    let track_h = track_bottom - track_top;
    let thumb_h = ((track_h as f32 * visible_rows as f32 / total_rows as f32).round() as i32)
        .max(24)
        .min(track_h);
    let max_scroll = (total_rows - visible_rows).max(1);
    let thumb_y = track_top
        + ((track_h - thumb_h) as f32 * scroll_row as f32 / max_scroll as f32).round() as i32;
    // 6px-wide pill thumb in `scrollbar` (>= 3:1 against `bg`) so it stays visible on both themes.
    Some(Rect::new(
        right_x - 8,
        thumb_y,
        right_x - 2,
        thumb_y + thumb_h,
    ))
}

pub(crate) unsafe fn draw_scrollbar(
    g: *mut GpGraphics,
    ctx: &PaintCtx<'_>,
    track_top: i32,
    track_bottom: i32,
    right_x: i32,
    scroll_row: usize,
    visible_rows: usize,
    total_rows: usize,
) {
    let Some(bar) = scrollbar_thumb_rect(
        track_top,
        track_bottom,
        right_x,
        scroll_row,
        visible_rows,
        total_rows,
    ) else {
        return;
    };
    fill_round(g, ctx, bar, 3, ctx.pal.scrollbar);
}

pub(crate) unsafe fn draw_back_button(dc: HDC, g: *mut GpGraphics, ctx: &PaintCtx<'_>) {
    let bg = if ctx.hovered(BACK_BTN_RECT) {
        ctx.pal.hover
    } else {
        ctx.pal.bg
    };
    fill_round(g, ctx, BACK_BTN_RECT, RADIUS_ITEM, bg);
    draw_text(
        dc,
        ctx.fonts[F_NAME],
        ctx.pal.text,
        ctx.rect(BACK_BTN_RECT),
        "< 返回",
        DT_CENTER | DT_VCENTER | DT_SINGLELINE,
    );
}

fn clamp_toast_width(text_width_px: i32, scale: f32, win_w: i32) -> i32 {
    let raw_w = (text_width_px as f32 / scale).ceil() as i32 + 28;
    raw_w.clamp(0, (win_w - 24).max(0))
}

pub(crate) unsafe fn draw_toast(dc: HDC, g: *mut GpGraphics, ctx: &PaintCtx<'_>, msg: &str) {
    let (win_w, win_h) = ctx.state.window_size();
    // Clamp so long messages (e.g. updater errors) stay inside the window; the text then
    // ellipsizes instead of being clipped off-screen.
    let w = clamp_toast_width(text_width(dc, ctx.fonts[F_SMALL], msg), ctx.scale, win_w);
    let r = Rect::new((win_w - w) / 2, win_h - 46, (win_w + w) / 2, win_h - 18);
    fill_round(g, ctx, r, RADIUS_ITEM, ctx.pal.text);
    draw_text(
        dc,
        ctx.fonts[F_SMALL],
        ctx.pal.bg,
        ctx.rect(r.inset(12, 0)),
        msg,
        DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
    );
}

#[cfg(test)]
mod tests {
    use super::{host_matches, optical_shift_from_metrics, url_badge_spec};

    #[test]
    fn host_matches_enforces_domain_boundaries() {
        assert!(host_matches("google.com", "google.com"));
        assert!(host_matches("www.google.com", "google.com"));
        assert!(host_matches("sub.a.google.com", "google.com"));
        assert!(!host_matches("notgoogle.com", "google.com"));
        assert!(!host_matches("evil-google.com", "google.com"));
        assert!(!host_matches("google.com.evil.org", "google.com"));
    }

    #[test]
    fn url_badge_spec_matches_exact_hosts_and_rejects_substrings() {
        assert_eq!(
            url_badge_spec("https://www.google.com/search?q=rust&udm=50").1,
            "AI"
        );
        assert_eq!(url_badge_spec("https://google.com/maps").1, "G");
        assert_eq!(url_badge_spec("https://fanyi.baidu.com/#en/zh/hi").1, "译");
        assert_eq!(url_badge_spec("https://www.baidu.com/s?wd=test").1, "百");
        assert_eq!(
            url_badge_spec("https://github.com/ID-VerNe/rs-launcher").1,
            "GH"
        );

        // Spoofed hostnames and query-string mentions must fall back to the generic globe glyph.
        let generic = "\u{E774}";
        assert_eq!(
            url_badge_spec("https://evil.com/?q=google.com/search&udm=50").1,
            generic
        );
        assert_eq!(
            url_badge_spec("https://notgoogle.com/search?udm=50").1,
            generic
        );
        assert_eq!(url_badge_spec("https://mygithub.com/repo").1, generic);
        assert_eq!(url_badge_spec("https://evil-baidu.com/").1, generic);
        assert_eq!(url_badge_spec("https://fakefanyi.baidu.com/").1, "百");
    }

    #[test]
    fn optical_shift_matches_measured_yahei_ui_metrics_at_125pct() {
        // TEXTMETRICW + GGO_METRICS(U+4E2D) queried from Microsoft YaHei UI at 125% DPI.
        // (tmAscent, tmHeight, glyphOriginY, glyphBlackBoxY) -> expected physical-px shift.
        let cases = [
            (21, 27, 16, 18u32, 1), // F_TITLE 16px -> +0.50 px -> 1
            (20, 25, 16, 18, 1),    // F_INPUT 15px -> +0.50 px -> 1
            (17, 21, 13, 15, 1),    // F_NAME 13px -> +1.00 px -> 1
            (16, 20, 12, 13, 1),    // F_SUB 12px -> +0.50 px -> 1
            (16, 20, 11, 12, 1),    // F_SMALL 11px -> +1.00 px -> 1
        ];
        for (ascent, height, origin_y, bb_h, want) in cases {
            assert_eq!(
                optical_shift_from_metrics(ascent, height, origin_y, bb_h),
                want,
                "metrics ({ascent},{height},{origin_y},{bb_h})"
            );
        }
    }

    #[test]
    fn optical_shift_is_zero_for_degenerate_metrics() {
        assert_eq!(optical_shift_from_metrics(0, 0, 0, 10), 0);
        assert_eq!(optical_shift_from_metrics(10, 10, 5, 0), 0);
    }

    #[test]
    fn optical_shift_can_be_negative_when_ink_sits_high() {
        // Ink body far above the line-box centre must nudge the other way (down).
        assert_eq!(optical_shift_from_metrics(4, 16, 12, 12), -10);
    }

    #[test]
    fn fonts_optical_dy_with_caches_hits_skips_unknown_or_zero_and_clears() {
        use super::{F_COUNT, Fonts};

        let mut fonts = Fonts::from_handles([101, 202, 0, 0, 0, 0, 0]);
        let mut calls = 0;

        // First call measures and caches; second call hits cache without calling `measure`.
        let dy1 = fonts.optical_dy_with(101, || {
            calls += 1;
            2
        });
        let dy2 = fonts.optical_dy_with(101, || {
            calls += 1;
            99
        });
        assert_eq!(dy1, 2);
        assert_eq!(dy2, 2);
        assert_eq!(calls, 1);

        // Distinct font slot caches independently.
        let other = fonts.optical_dy_with(202, || {
            calls += 1;
            -1
        });
        assert_eq!(other, -1);
        assert_eq!(calls, 2);

        // Unknown handle is never cached.
        let u1 = fonts.optical_dy_with(999, || {
            calls += 1;
            3
        });
        let u2 = fonts.optical_dy_with(999, || {
            calls += 1;
            4
        });
        assert_eq!((u1, u2), (3, 4));
        assert_eq!(calls, 4);

        // Zero handle is never cached even though `handles` contains 0 slots.
        let z1 = fonts.optical_dy_with(0, || {
            calls += 1;
            5
        });
        let z2 = fonts.optical_dy_with(0, || {
            calls += 1;
            6
        });
        assert_eq!((z1, z2), (5, 6));
        assert_eq!(calls, 6);

        // Clearing cache forces re-measurement so reused HFONT handles never read stale offsets.
        fonts.clear_optical_cache();
        let refreshed = fonts.optical_dy_with(101, || {
            calls += 1;
            7
        });
        assert_eq!(refreshed, 7);
        assert_eq!(calls, 7);

        // `destroy_fonts` on all-zero handles clears cached entries safely without calling GDI.
        let mut zero_fonts = Fonts::from_handles([0; F_COUNT]);
        unsafe {
            super::destroy_fonts(&mut zero_fonts);
        }
        assert_eq!(zero_fonts[0], 0);
    }

    #[test]
    fn active_fonts_guard_restores_nested_pointers() {
        use super::{ACTIVE_FONTS, ActiveFontsGuard, F_COUNT, Fonts};

        let fonts_a = Fonts::from_handles([1; F_COUNT]);
        let fonts_b = Fonts::from_handles([2; F_COUNT]);
        let ptr_a = &fonts_a as *const Fonts;
        let ptr_b = &fonts_b as *const Fonts;

        assert!(ACTIVE_FONTS.with(|slot| slot.get()).is_null());
        {
            let _outer = ActiveFontsGuard::enter(&fonts_a);
            assert_eq!(ACTIVE_FONTS.with(|slot| slot.get()), ptr_a);
            {
                let _inner = ActiveFontsGuard::enter(&fonts_b);
                assert_eq!(ACTIVE_FONTS.with(|slot| slot.get()), ptr_b);
            }
            assert_eq!(ACTIVE_FONTS.with(|slot| slot.get()), ptr_a);
        }
        assert!(ACTIVE_FONTS.with(|slot| slot.get()).is_null());
    }

    #[test]
    fn button_colors_respects_priority_and_hover() {
        use super::button_colors;
        use crate::theme::Palette;

        for pal in [&Palette::LIGHT, &Palette::DARK] {
            // Disabled overrides primary, active, and hover.
            assert_eq!(
                button_colors(pal, true, true, false, true),
                (pal.panel_bg, pal.faint, Some(pal.border))
            );
            assert_eq!(
                button_colors(pal, false, false, false, false),
                (pal.panel_bg, pal.faint, Some(pal.border))
            );

            // Primary overrides active and reacts to hover.
            assert_eq!(
                button_colors(pal, true, true, true, false),
                (pal.accent, pal.accent_text, None)
            );
            assert_eq!(
                button_colors(pal, true, false, true, true),
                (pal.accent_hover, pal.accent_text, None)
            );

            // Active uses accent fill without hover change.
            assert_eq!(
                button_colors(pal, false, true, true, false),
                (pal.accent, pal.accent_text, None)
            );
            assert_eq!(
                button_colors(pal, false, true, true, true),
                (pal.accent, pal.accent_text, None)
            );

            // Neutral reacts to hover with control_hover and btn_border.
            assert_eq!(
                button_colors(pal, false, false, true, false),
                (pal.panel_bg, pal.text, Some(pal.btn_border))
            );
            assert_eq!(
                button_colors(pal, false, false, true, true),
                (pal.control_hover, pal.text, Some(pal.btn_border))
            );
        }
    }

    #[test]
    fn centered_square_rect_centers_horizontally_with_top_offset() {
        use super::centered_square_rect;
        use crate::ui_state::Rect;

        let r = centered_square_rect(Rect::new(10, 20, 110, 100), 8, 32);
        assert_eq!(r, Rect::new(44, 28, 76, 60));
        assert_eq!(r.width(), 32);
        assert_eq!(r.height(), 32);

        let odd = centered_square_rect(Rect::new(0, 0, 51, 50), 5, 20);
        assert_eq!(odd, Rect::new(15, 5, 35, 25));
    }

    #[test]
    fn resolve_icon_src_prefers_cached_custom_icon_else_fallback() {
        use super::{F_COUNT, Fonts, resolve_icon_src};
        use crate::model::normalize_target_key;
        use crate::theme::Palette;
        use crate::ui_paint::PaintCtx;
        use crate::ui_state::UiState;
        use std::collections::HashMap;

        let state = UiState::default();
        let fonts = Fonts::from_handles([0; F_COUNT]);
        let mut icons_large = HashMap::new();
        icons_large.insert(normalize_target_key(r"C:\icons\custom.ico"), 42);
        icons_large.insert(normalize_target_key(r"C:\icons\zero.ico"), 0);
        let icons_small = HashMap::new();

        let ctx = PaintCtx {
            state: &state,
            pal: &Palette::LIGHT,
            scale: 1.0,
            fonts: &fonts,
            icons_large: &icons_large,
            icons_small: &icons_small,
        };

        let fallback = r"C:\Apps\tool.exe";
        assert_eq!(resolve_icon_src(&ctx, None, fallback), fallback);
        assert_eq!(resolve_icon_src(&ctx, Some("   "), fallback), fallback);
        assert_eq!(
            resolve_icon_src(&ctx, Some(r"C:\icons\missing.ico"), fallback),
            fallback
        );
        assert_eq!(
            resolve_icon_src(&ctx, Some(r"C:\icons\zero.ico"), fallback),
            fallback
        );
        assert_eq!(
            resolve_icon_src(&ctx, Some(r"C:\icons\custom.ico"), fallback),
            r"C:\icons\custom.ico"
        );
    }

    #[test]
    fn scrollbar_thumb_rect_handles_bounds_and_clamping() {
        use super::scrollbar_thumb_rect;
        use crate::ui_state::Rect;

        // No scrollbar when all rows fit or track is degenerate.
        assert_eq!(scrollbar_thumb_rect(10, 210, 700, 0, 6, 6), None);
        assert_eq!(scrollbar_thumb_rect(10, 210, 700, 0, 6, 3), None);
        assert_eq!(scrollbar_thumb_rect(100, 100, 700, 0, 6, 20), None);
        assert_eq!(scrollbar_thumb_rect(120, 100, 700, 0, 6, 20), None);

        // Top and bottom scroll positions align with track_top and track_bottom.
        let top = scrollbar_thumb_rect(20, 220, 700, 0, 5, 20).unwrap();
        assert_eq!(top, Rect::new(692, 20, 698, 70));
        assert_eq!(top.width(), 6);

        let bottom = scrollbar_thumb_rect(20, 220, 700, 15, 5, 20).unwrap();
        assert_eq!(bottom, Rect::new(692, 170, 698, 220));

        // Huge list clamps thumb height to minimum 24px.
        let min_thumb = scrollbar_thumb_rect(0, 200, 700, 0, 5, 5000).unwrap();
        assert_eq!(min_thumb.height(), 24);

        // Very short track clamps thumb height to track_h.
        let tiny_track = scrollbar_thumb_rect(10, 26, 700, 0, 5, 50).unwrap();
        assert_eq!(tiny_track, Rect::new(692, 10, 698, 26));
    }

    #[test]
    fn clamp_toast_width_scales_and_clamps_to_window() {
        use super::clamp_toast_width;

        assert_eq!(clamp_toast_width(100, 1.0, 720), 128);
        assert_eq!(clamp_toast_width(100, 1.25, 720), 108);
        assert_eq!(clamp_toast_width(0, 1.0, 720), 28);
        // Oversized toast clamps to win_w - 24.
        assert_eq!(clamp_toast_width(2000, 1.0, 720), 696);
        // Degenerate narrow window clamps safely to 0 without panicking.
        assert_eq!(clamp_toast_width(100, 1.0, 20), 0);
    }

    #[test]
    fn clamp_round_radius_respects_min_and_half_extent() {
        use super::clamp_round_radius;

        assert!((clamp_round_radius(100.0, 40.0, 8.0) - 8.0).abs() < 1e-6);
        assert!((clamp_round_radius(100.0, 20.0, 30.0) - 10.0).abs() < 1e-6);
        assert!((clamp_round_radius(100.0, 40.0, 0.0) - 0.5).abs() < 1e-6);
        assert!((clamp_round_radius(100.0, 40.0, -5.0) - 0.5).abs() < 1e-6);
        assert!((clamp_round_radius(0.0, 0.0, 10.0) - 0.5).abs() < 1e-6);
    }

    #[test]
    fn badges_meet_wcag_aa_contrast_and_high_contrast_overrides_decorative_fills() {
        use super::{badge_colors, fallback_kind_badge_colors, url_badge_spec, virtual_badge_spec};
        use crate::model::ShortcutKind;
        use crate::theme::{HighContrastColors, Palette, contrast_ratio};

        let hc = Palette::from_high_contrast_colors(HighContrastColors {
            window: (0, 0, 0),
            window_text: (255, 255, 255),
            highlight: (26, 235, 255),
            highlight_text: (0, 0, 0),
            gray_text: (63, 242, 63),
            btn_face: (0, 0, 0),
            btn_text: (255, 255, 255),
            hotlight: (255, 255, 0),
        });

        let url_samples = [
            "https://www.google.com/search?q=rust&udm=50",
            "https://google.com/maps",
            "https://fanyi.baidu.com/#en/zh/hi",
            "https://www.baidu.com/s?wd=test",
            "https://github.com/ID-VerNe/rs-launcher",
            "https://example.com/",
        ];
        let virtual_samples = [
            "ms-settings:display",
            "calc:42",
            "cmd:dir",
            "sys:lock",
            "sys:sleep",
            "sys:hibernate",
            "sys:restart",
            "sys:shutdown",
            "sys:signout",
            "sys:recycle-open",
            "sys:recycle-empty",
            "sys:other",
            "win:123",
        ];

        for pal in [&Palette::LIGHT, &Palette::DARK, &hc] {
            for url in url_samples {
                let (raw_bg, _, is_glyph) = url_badge_spec(url);
                let (bg, fg) = badge_colors(pal, raw_bg);
                let min = if is_glyph { 3.0 } else { 4.5 };
                let ratio = contrast_ratio(fg, bg);
                assert!(ratio >= min, "url badge {url}: {ratio:.2} < {min}");
                if pal.is_high_contrast {
                    assert_eq!((bg, fg), (pal.accent, pal.accent_text));
                }
            }
            for target in virtual_samples {
                let (_, raw_bg) = virtual_badge_spec(target).unwrap();
                let (bg, fg) = badge_colors(pal, raw_bg);
                let ratio = contrast_ratio(fg, bg);
                assert!(ratio >= 4.5, "virtual badge {target}: {ratio:.2} < 4.5");
                if pal.is_high_contrast {
                    assert_eq!((bg, fg), (pal.accent, pal.accent_text));
                }
            }
            for kind in [
                ShortcutKind::App,
                ShortcutKind::Url,
                ShortcutKind::Folder,
                ShortcutKind::File,
            ] {
                let (bg, fg) = fallback_kind_badge_colors(pal, kind);
                let ratio = contrast_ratio(fg, bg);
                assert!(ratio >= 4.5, "fallback badge {kind:?}: {ratio:.2} < 4.5");
                if pal.is_high_contrast {
                    assert_eq!((bg, fg), (pal.accent, pal.accent_text));
                }
            }
        }
    }
}

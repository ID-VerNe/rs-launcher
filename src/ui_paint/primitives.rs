//! Shared GDI/GDI+ drawing primitives, font lifecycle, and reusable UI chrome.

#![allow(unsafe_op_in_unsafe_fn)]

use std::ptr::null_mut;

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
    self, BACK_BTN_RECT, RADIUS_BADGE, RADIUS_ITEM, Rect, SEARCH_RADIUS, ViewMode,
};

use super::PaintCtx;

pub const F_TITLE: usize = 0;
pub const F_INPUT: usize = 1;
pub const F_NAME: usize = 2;
pub const F_SUB: usize = 3;
pub const F_SMALL: usize = 4;
pub const F_ICON: usize = 5;
pub const F_COUNT: usize = 6;

/// Creates the ClearType UI fonts scaled to the monitor DPI factor.
///
/// Sizes are logical pixels (em height at 100% DPI, scaled by `scale`), not typographic
/// points. Smallest body/caption size is 11 logical px; `F_SUB` is 12, `F_NAME` 13,
/// `F_INPUT` 15, `F_TITLE` 16. `F_ICON` is Segoe MDL2 Assets glyphs.
///
/// # Safety
/// Caller must eventually release the returned GDI font handles via `destroy_fonts`.
pub unsafe fn create_fonts(scale: f32) -> [isize; F_COUNT] {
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
    [
        mk(16, FW_SEMIBOLD as i32, ui), // F_TITLE
        mk(15, FW_NORMAL as i32, ui),   // F_INPUT
        mk(13, FW_MEDIUM as i32, ui),   // F_NAME
        mk(12, FW_NORMAL as i32, ui),   // F_SUB
        mk(11, FW_NORMAL as i32, ui),   // F_SMALL
        mk(15, FW_NORMAL as i32, "Segoe MDL2 Assets"), // F_ICON
    ]
}

/// Destroys all non-zero GDI font handles in `fonts` and zeroes the array.
///
/// # Safety
/// Every non-zero handle in `fonts` must be a valid GDI font handle owned by the caller.
pub unsafe fn destroy_fonts(fonts: &mut [isize; F_COUNT]) {
    for f in fonts.iter_mut() {
        if *f != 0 {
            DeleteObject(*f as _);
            *f = 0;
        }
    }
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
    FillRect(dc, &RECT { left: l, top: t, right: r, bottom: b }, br);
    DeleteObject(br);
}

unsafe fn make_round_path(x: f32, y: f32, w: f32, h: f32, r: f32) -> *mut GpPath {
    let max_r = (w.min(h) / 2.0).max(0.5);
    let r = r.clamp(0.5, max_r);
    let d = r * 2.0;
    let mut path: *mut GpPath = null_mut();
    GdipCreatePath(FillModeAlternate, &mut path);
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
    let mut brush: *mut GpSolidFill = null_mut();
    GdipCreateSolidFill(Palette::to_argb(c, 255), &mut brush);
    GdipFillPath(g, brush as *mut GpBrush, path);
    GdipDeleteBrush(brush as *mut GpBrush);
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
    let mut pen: *mut GpPen = null_mut();
    GdipCreatePen1(
        Palette::to_argb(c, 255),
        width * ctx.scale,
        UnitPixel,
        &mut pen,
    );
    if dashed {
        GdipSetPenDashStyle(pen, DashStyleDash);
    }
    GdipDrawPath(g, pen, path);
    GdipDeletePen(pen);
    GdipDeletePath(path);
}

pub(crate) unsafe fn fill_circle(g: *mut GpGraphics, x: f32, y: f32, d: f32, c: Rgb) {
    let mut brush: *mut GpSolidFill = null_mut();
    GdipCreateSolidFill(Palette::to_argb(c, 255), &mut brush);
    GdipFillEllipse(g, brush as *mut GpBrush, x, y, d, d);
    GdipDeleteBrush(brush as *mut GpBrush);
}

pub(crate) unsafe fn draw_text(dc: HDC, font: isize, c: Rgb, mut r: RECT, text: &str, flags: u32) {
    if text.is_empty() {
        return;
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

unsafe fn draw_url_badge(
    dc: HDC,
    g: *mut GpGraphics,
    ctx: &PaintCtx<'_>,
    r: Rect,
    target: &str,
) {
    let lower = target.to_ascii_lowercase();
    let (bg, label, is_glyph) = if lower.contains("google.com/search") && lower.contains("udm=50") {
        ((91, 92, 230), "AI", false)
    } else if lower.contains("google.com") {
        ((66, 133, 244), "G", false)
    } else if lower.contains("fanyi.baidu.com") {
        ((31, 111, 235), "译", false)
    } else if lower.contains("baidu.com") {
        ((41, 50, 225), "百", false)
    } else if lower.contains("github.com") {
        ((36, 41, 47), "GH", false)
    } else {
        ((37, 99, 235), "\u{E774}", true)
    };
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
        ctx.pal.accent_text,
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
    let virtual_badge = if target.starts_with("ms-settings:") {
        Some(("\u{E713}", (59, 130, 246)))
    } else if target.starts_with("calc:") {
        Some(("\u{E8EF}", (16, 185, 129)))
    } else if target.starts_with("cmd:") {
        Some(("\u{E756}", (51, 65, 85)))
    } else {
        None
    };
    if let Some((glyph, bg)) = virtual_badge {
        fill_round(g, ctx, r, RADIUS_BADGE, bg);
        draw_text(
            dc,
            ctx.fonts[F_ICON],
            ctx.pal.accent_text,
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
    let bg = match kind {
        ShortcutKind::Url => (59, 130, 246),
        ShortcutKind::Folder => (245, 158, 11),
        ShortcutKind::File => (100, 116, 139),
        ShortcutKind::App => ctx.pal.accent,
    };
    fill_round(g, ctx, r, RADIUS_BADGE, bg);
    let ch = name
        .chars()
        .next()
        .map(|c| c.to_uppercase().to_string())
        .unwrap_or_else(|| "?".to_string());
    draw_text(
        dc,
        ctx.fonts[F_NAME],
        ctx.pal.accent_text,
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
            if hovered { pal.accent_hover } else { pal.accent },
            pal.accent_text,
            None,
        )
    } else if active {
        (pal.accent, pal.accent_text, None)
    } else {
        (
            if hovered { pal.control_hover } else { pal.panel_bg },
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
    let bar = Rect::new(
        ui_state::OUTER_PAD,
        ui_state::SEARCH_Y,
        win_w - ui_state::OUTER_PAD,
        ui_state::SEARCH_Y + ui_state::SEARCH_H,
    );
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

    if focused {
        if let Some((start, end)) = edit.selection_range(char_len) {
            let x0 = (rc.left + text_width(dc, font, &text[..char_to_byte(start)]))
                .min(rc.right - ctx.px(2));
            let x1 = (rc.left + text_width(dc, font, &text[..char_to_byte(end)]))
                .min(rc.right - ctx.px(2));
            let sel_h = ctx.px(caret_h + 4);
            let sy = (rc.top + rc.bottom - sel_h) / 2;
            if x1 > x0 {
                fill_rect_gdi(dc, x0, sy, x1, sy + sel_h, ctx.pal.grid_sel);
            }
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
    let hint_right = match chip {
        Some(c) => c.left - 8,
        None if show_gear => ui_state::gear_btn_rect_for_size(win_w, win_h).left - 12,
        None => win_w - ui_state::OUTER_PAD,
    };
    let hint_r = Rect::new(ui_state::OUTER_PAD, content_bottom + 2, hint_right, win_h - 2);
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
    }

    if let Some(c) = chip {
        draw_button(dc, g, ctx, c, "新版本", true, false);
    }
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
    if total_rows <= visible_rows || track_bottom <= track_top {
        return;
    }
    let track_h = track_bottom - track_top;
    let thumb_h = ((track_h as f32 * visible_rows as f32 / total_rows as f32).round() as i32)
        .max(24)
        .min(track_h);
    let max_scroll = (total_rows - visible_rows).max(1);
    let thumb_y = track_top
        + ((track_h - thumb_h) as f32 * scroll_row as f32 / max_scroll as f32).round() as i32;
    // 6px-wide pill thumb in `scrollbar` (>= 3:1 against `bg`) so it stays visible on both themes.
    let bar = Rect::new(right_x - 8, thumb_y, right_x - 2, thumb_y + thumb_h);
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

pub(crate) unsafe fn draw_toast(dc: HDC, g: *mut GpGraphics, ctx: &PaintCtx<'_>, msg: &str) {
    let (win_w, win_h) = ctx.state.window_size();
    let raw_w = (text_width(dc, ctx.fonts[F_SMALL], msg) as f32 / ctx.scale).ceil() as i32 + 28;
    // Clamp so long messages (e.g. updater errors) stay inside the window; the text then
    // ellipsizes instead of being clipped off-screen.
    let w = raw_w.clamp(0, win_w - 24);
    let r = Rect::new(
        (win_w - w) / 2,
        win_h - 46,
        (win_w + w) / 2,
        win_h - 18,
    );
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

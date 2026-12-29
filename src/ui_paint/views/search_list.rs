//! Search results list view renderer with selected-row quick action icons.

#![allow(unsafe_op_in_unsafe_fn)]

use windows_sys::Win32::Graphics::Gdi::{
    DT_CENTER, DT_END_ELLIPSIS, DT_LEFT, DT_RIGHT, DT_SINGLELINE, DT_VCENTER, HDC,
};
use windows_sys::Win32::Graphics::GdiPlus::GpGraphics;

use crate::ui_paint::PaintCtx;
use crate::ui_paint::primitives::{
    F_ICON, F_NAME, F_SMALL, draw_focus_ring, draw_footer, draw_item_icon, draw_scrollbar,
    draw_search_bar, draw_text, fill_round, stroke_round,
};
use crate::ui_state::{self, FocusRegion, RADIUS_ITEM, Rect, concentric_radius};

pub(crate) unsafe fn draw(dc: HDC, g: *mut GpGraphics, ctx: &PaintCtx<'_>) {
    draw_search_bar(dc, g, ctx);

    let (win_w, win_h) = ctx.state.window_size();
    if ctx.state.results.is_empty() {
        draw_empty_state(dc, g, ctx, win_w, win_h);
        draw_footer(dc, g, ctx, "Esc 返回", true);
        return;
    }

    let list_vis = ctx.state.list_visible_rows();
    for vr in 0..list_vis {
        let idx = ctx.state.list_scroll + vr;
        if idx >= ctx.state.results.len() {
            break;
        }
        draw_row(dc, g, ctx, vr, idx, win_w);
    }

    draw_scrollbar(
        g,
        ctx,
        ui_state::LIST_ORIGIN_Y + 4,
        win_h - ui_state::FOOTER_H - 8,
        win_w - 4,
        ctx.state.list_scroll,
        list_vis,
        ctx.state.results.len(),
    );

    let hint = ui_state::search_list_footer_hint(ctx.state);
    draw_footer(dc, g, ctx, &hint, true);

    if ctx.state.search_pending {
        // Subtle progress cue on the right side of the footer while the full-disk phase is
        // still on its way (results shown so far are the instant local batch).
        let pending_right = if ctx.state.storage_temporary {
            ui_state::temp_storage_badge_rect_for_size(win_w, win_h, true, false).left - 8
        } else {
            ui_state::gear_btn_rect_for_size(win_w, win_h).left - 12
        };
        let pending_r = Rect::new(
            win_w / 2,
            win_h - ui_state::FOOTER_H + 2,
            pending_right,
            win_h - 2,
        );
        draw_text(
            dc,
            ctx.fonts[F_SMALL],
            ctx.pal.faint,
            ctx.rect(pending_r),
            "正在搜索更多结果…",
            DT_RIGHT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
        );
    }
}

/// Empty SearchList: a title + guidance line, followed by clickable recent-search chips.
unsafe fn draw_empty_state(
    dc: HDC,
    g: *mut GpGraphics,
    ctx: &PaintCtx<'_>,
    win_w: i32,
    win_h: i32,
) {
    let copy = ui_state::search_empty_copy(ctx.state);
    let empty = ui_state::search_empty_layout(win_h);
    let title_r = Rect::new(
        ui_state::OUTER_PAD,
        empty.title_y,
        win_w - ui_state::OUTER_PAD,
        empty.title_y + 28,
    );
    draw_text(
        dc,
        ctx.fonts[F_NAME],
        ctx.pal.dim,
        ctx.rect(title_r),
        &copy.title,
        DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
    );
    if !copy.subtitle.is_empty() {
        let sub_r = Rect::new(
            ui_state::OUTER_PAD,
            empty.subtitle_y,
            win_w - ui_state::OUTER_PAD,
            empty.subtitle_y + 24,
        );
        draw_text(
            dc,
            ctx.fonts[F_SMALL],
            ctx.pal.faint,
            ctx.rect(sub_r),
            &copy.subtitle,
            DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
        );
    }
    if !ctx.state.recent_chips_visible() {
        return;
    }
    let label_r = Rect::new(
        ui_state::OUTER_PAD,
        empty.recent_label_y,
        win_w - ui_state::OUTER_PAD,
        empty.recent_label_y + 22,
    );
    draw_text(
        dc,
        ctx.fonts[F_SMALL],
        ctx.pal.faint,
        ctx.rect(label_r),
        "最近搜索 · 点击回填",
        DT_CENTER | DT_VCENTER | DT_SINGLELINE,
    );
    let recents = ctx.state.visible_recent_searches();
    let n = recents.len();
    for (i, query) in recents.iter().enumerate() {
        let r = ui_state::recent_chip_rect(i, n, win_w, win_h);
        let hovered = ctx.hovered(r);
        fill_round(
            g,
            ctx,
            r,
            RADIUS_ITEM,
            if hovered {
                ctx.pal.control_hover
            } else {
                ctx.pal.panel_bg
            },
        );
        if ctx
            .state
            .focus_visible_on(FocusRegion::SearchListRecentChip(i))
        {
            draw_focus_ring(g, ctx, r, RADIUS_ITEM);
        } else {
            stroke_round(g, ctx, r, RADIUS_ITEM, ctx.pal.btn_border, 1.0, false);
        }
        draw_text(
            dc,
            ctx.fonts[F_SMALL],
            ctx.pal.dim,
            ctx.rect(r.inset(10, 0)),
            query,
            DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
        );
    }
}

unsafe fn draw_row(
    dc: HDC,
    g: *mut GpGraphics,
    ctx: &PaintCtx<'_>,
    vr: usize,
    idx: usize,
    win_w: i32,
) {
    let r = &ctx.state.results[idx];
    let row = ui_state::list_row_rect_w(vr, win_w);
    let is_sel = idx == ctx.state.list_sel;
    let is_confirming = is_sel && ctx.state.is_confirming_target(&r.target);

    if is_sel {
        fill_round(g, ctx, row, RADIUS_ITEM, ctx.pal.list_sel);
        let bar_r = Rect::new(row.left + 3, row.top + 14, row.left + 6, row.bottom - 14);
        fill_round(
            g,
            ctx,
            bar_r,
            2,
            if is_confirming {
                ctx.pal.danger
            } else {
                ctx.pal.accent
            },
        );
    } else if ctx.hovered(row) {
        fill_round(g, ctx, row, RADIUS_ITEM, ctx.pal.hover);
    }

    let icon_sz = 28;
    let icon_r = Rect::new(
        row.left + 14,
        row.top + (row.height() - icon_sz) / 2,
        row.left + 14 + icon_sz,
        row.top + (row.height() + icon_sz) / 2,
    );
    let icon_target = ctx.state.result_icon_target(r);
    draw_item_icon(dc, g, ctx, icon_r, icon_target, r.kind, &r.name, false);

    let show_pin = ui_state::result_can_pin(r);
    let show_reveal = ui_state::result_can_reveal(r);
    let show_close = ui_state::result_can_close_window(r);
    let has_quick = is_sel && (show_pin || show_reveal || show_close);
    let show_hotkey = !is_sel && vr < ctx.state.quick_launch_limit();
    let text_right = if has_quick {
        row.right - 84
    } else if show_hotkey {
        row.right - 60
    } else {
        row.right - 16
    };
    // Ink of the two-line block (title + path) is balanced against the 52px row: with the
    // 22px / 18px boxes starting at 6 / 28 the block sat 10–12px from the top and only 8–9px
    // from the bottom, so both boxes move up 1px (5 / 27, bottom inset 7).
    let title_r = Rect::new(row.left + 54, row.top + 5, text_right, row.top + 27);
    let path_r = Rect::new(row.left + 54, row.top + 27, text_right, row.bottom - 7);
    draw_text(
        dc,
        ctx.fonts[F_NAME],
        ctx.pal.text,
        ctx.rect(title_r),
        &r.name,
        DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
    );
    let subtitle = ui_state::result_row_subtitle(ctx.state, r, is_sel);
    draw_text(
        dc,
        ctx.fonts[F_SMALL],
        if is_confirming {
            ctx.pal.danger
        } else {
            ctx.pal.dim
        },
        ctx.rect(path_r),
        &subtitle,
        DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
    );

    if is_sel {
        let (pin_r, reveal_r) = ui_state::list_quick_btn_rects_w(vr, win_w);
        let pinned = ctx.state.is_target_pinned(&r.target);
        // E840 = tilted pushpin (clearer at 15px than the horizontal E718), E8B7 = folder
        // (reads as "reveal in folder" next to the file badge; E838 looked like a copy icon),
        // E711 = ChromeClose (quick close for selected open-window rows).
        let buttons = [
            (show_pin, pin_r, "\u{E840}", pinned),
            (show_reveal, reveal_r, "\u{E8B7}", false),
            (show_close, reveal_r, "\u{E711}", false),
        ];
        for (show, br, glyph, active) in buttons {
            if !show {
                continue;
            }
            if ctx.hovered(br) || active {
                fill_round(
                    g,
                    ctx,
                    br,
                    concentric_radius(RADIUS_ITEM, 2),
                    if active {
                        ctx.pal.accent
                    } else {
                        ctx.pal.row_btn_hover
                    },
                );
            }
            draw_text(
                dc,
                ctx.fonts[F_ICON],
                if active {
                    ctx.pal.accent_text
                } else {
                    ctx.pal.icon_muted
                },
                ctx.rect(br),
                glyph,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE,
            );
            if br == pin_r && ctx.state.focus_visible_on(FocusRegion::SearchListPinBtn) {
                draw_focus_ring(
                    g,
                    ctx,
                    br.inset(-2, -2),
                    concentric_radius(RADIUS_ITEM, 2) + 2,
                );
            }
        }
    } else if show_hotkey {
        let label = format!("Alt+{}", vr + 1);
        let badge_r = Rect::new(row.right - 54, row.top, row.right - 14, row.bottom);
        draw_text(
            dc,
            ctx.fonts[F_SMALL],
            ctx.pal.faint,
            ctx.rect(badge_r),
            &label,
            DT_RIGHT | DT_VCENTER | DT_SINGLELINE,
        );
    }
}

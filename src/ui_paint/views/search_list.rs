//! Search results list view renderer with selected-row quick action icons.

#![allow(unsafe_op_in_unsafe_fn)]

use windows_sys::Win32::Graphics::Gdi::{
    DT_CENTER, DT_END_ELLIPSIS, DT_LEFT, DT_RIGHT, DT_SINGLELINE, DT_VCENTER, HDC,
};
use windows_sys::Win32::Graphics::GdiPlus::GpGraphics;

use crate::ui_paint::PaintCtx;
use crate::ui_paint::primitives::{
    F_ICON, F_NAME, F_SMALL, draw_footer, draw_item_icon, draw_scrollbar, draw_search_bar,
    draw_text, fill_round,
};
use crate::ui_state::{self, RADIUS_ITEM, Rect, concentric_radius};

pub(crate) unsafe fn draw(dc: HDC, g: *mut GpGraphics, ctx: &PaintCtx<'_>) {
    draw_search_bar(dc, g, ctx);

    let (win_w, win_h) = ctx.state.window_size();
    if ctx.state.results.is_empty() {
        let empty_r = Rect::new(
            ui_state::OUTER_PAD,
            ui_state::CONTENT_Y + 40,
            win_w - ui_state::OUTER_PAD,
            ui_state::CONTENT_Y + 120,
        );
        let msg = if ctx.state.search_pending {
            // Phase 2 (Everything) is still in flight: show progress instead of flashing a
            // premature "no matches" message for a query that is about to get hits.
            "正在搜索…"
        } else if ctx.state.everything_running {
            "无匹配的本地结果，请换个关键词试试"
        } else {
            "无匹配结果（Everything 未运行，仅搜索快捷方式与已安装应用）"
        };
        draw_text(
            dc,
            ctx.fonts[F_NAME],
            ctx.pal.dim,
            ctx.rect(empty_r),
            msg,
            DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
        );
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

    draw_footer(
        dc,
        g,
        ctx,
        "↑↓ 选择   ↵ 打开   Tab 更多操作   Esc 返回",
        true,
    );

    if ctx.state.search_pending {
        // Subtle progress cue on the right side of the footer while the full-disk phase is
        // still on its way (results shown so far are the instant local batch).
        let gear_left = ui_state::gear_btn_rect_for_size(win_w, win_h).left;
        let pending_r = Rect::new(
            win_w / 2,
            win_h - ui_state::FOOTER_H + 2,
            gear_left - 12,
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

    if is_sel {
        fill_round(g, ctx, row, RADIUS_ITEM, ctx.pal.list_sel);
        let bar_r = Rect::new(row.left + 3, row.top + 14, row.left + 6, row.bottom - 14);
        fill_round(g, ctx, bar_r, 2, ctx.pal.accent);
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
    draw_item_icon(dc, g, ctx, icon_r, &r.target, r.kind, &r.name, false);

    let text_right = if is_sel { row.right - 84 } else { row.right - 16 };
    let title_r = Rect::new(row.left + 54, row.top + 6, text_right, row.top + 28);
    let path_r = Rect::new(row.left + 54, row.top + 28, text_right, row.bottom - 6);
    draw_text(
        dc,
        ctx.fonts[F_NAME],
        ctx.pal.text,
        ctx.rect(title_r),
        &r.name,
        DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
    );
    draw_text(
        dc,
        ctx.fonts[F_SMALL],
        ctx.pal.dim,
        ctx.rect(path_r),
        &r.target,
        DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
    );

    if is_sel {
        let (pin_r, reveal_r) = ui_state::list_quick_btn_rects_w(vr, win_w);
        let pinned = ctx.state.is_target_pinned(&r.target);
        for (br, glyph, active) in [(pin_r, "\u{E718}", pinned), (reveal_r, "\u{E838}", false)] {
            if ctx.hovered(br) || active {
                fill_round(
                    g,
                    ctx,
                    br,
                    concentric_radius(RADIUS_ITEM, 2),
                    if active { ctx.pal.accent } else { ctx.pal.hover },
                );
            }
            draw_text(
                dc,
                ctx.fonts[F_ICON],
                if active { ctx.pal.accent_text } else { ctx.pal.icon_muted },
                ctx.rect(br),
                glyph,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE,
            );
        }
    }
}

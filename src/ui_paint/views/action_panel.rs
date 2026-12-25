//! Dual-pane ActionPanel renderer (8 actions left, file metadata preview right).

#![allow(unsafe_op_in_unsafe_fn)]

use windows_sys::Win32::Graphics::Gdi::{
    DT_CENTER, DT_END_ELLIPSIS, DT_LEFT, DT_SINGLELINE, DT_VCENTER, HDC,
};
use windows_sys::Win32::Graphics::GdiPlus::GpGraphics;

use crate::ui_paint::PaintCtx;
use crate::ui_paint::primitives::{
    F_NAME, F_SUB, F_TITLE, centered_square_rect, draw_footer, draw_item_icon, draw_search_bar,
    draw_text, fill_rect_gdi, fill_round, resolve_icon_src, stroke_round,
};
use crate::ui_state::{self, ActionItem, RADIUS_ITEM, RADIUS_PANEL, Rect};

pub(crate) unsafe fn draw(dc: HDC, g: *mut GpGraphics, ctx: &PaintCtx<'_>) {
    draw_search_bar(dc, g, ctx);

    for (i, item) in ActionItem::ALL.iter().enumerate() {
        let row = ui_state::action_row_rect(i);
        let is_sel = i == ctx.state.action_sel;
        if is_sel {
            fill_round(g, ctx, row, RADIUS_ITEM, ctx.pal.accent);
        } else if ctx.hovered(row) {
            fill_round(g, ctx, row, RADIUS_ITEM, ctx.pal.hover);
        }
        let text_r = Rect::new(row.left + 14, row.top, row.right - 12, row.bottom);
        draw_text(
            dc,
            ctx.fonts[F_NAME],
            if is_sel {
                ctx.pal.accent_text
            } else {
                ctx.pal.text
            },
            ctx.rect(text_r),
            item.label(),
            DT_LEFT | DT_VCENTER | DT_SINGLELINE,
        );
    }

    draw_preview_pane(dc, g, ctx);
    draw_footer(dc, g, ctx, "↑↓ 选择   ↵ 执行   Esc 返回", false);
}

unsafe fn draw_preview_pane(dc: HDC, g: *mut GpGraphics, ctx: &PaintCtx<'_>) {
    let (win_w, win_h) = ctx.state.window_size();
    let preview = ui_state::action_preview_rect_sz(win_w, win_h);
    fill_round(g, ctx, preview, RADIUS_PANEL, ctx.pal.panel_bg);
    stroke_round(g, ctx, preview, RADIUS_PANEL, ctx.pal.border, 1.0, false);

    let Some(target) = &ctx.state.action_target else {
        return;
    };

    let icon_r = centered_square_rect(preview, 28, 64);
    let shortcut_icon_path = ctx
        .state
        .shortcuts
        .iter()
        .find(|s| {
            crate::model::normalize_target_key(&s.target)
                == crate::model::normalize_target_key(&target.target)
        })
        .and_then(|s| s.icon_path.as_deref());
    let icon_src = resolve_icon_src(ctx, shortcut_icon_path, &target.target);
    draw_item_icon(
        dc,
        g,
        ctx,
        icon_r,
        icon_src,
        target.kind,
        &target.name,
        true,
    );

    // Vertical rhythm tuned so proximity reads correctly: the title belongs with the icon
    // (~20px ink gap instead of 33px) and sits closer to the divider (~20px) than the old
    // 106 / 146 / 162 offsets allowed; metadata follows at 148 with a 32px row stride.
    let name_r = Rect::new(
        preview.left + 18,
        preview.top + 94,
        preview.right - 18,
        preview.top + 122,
    );
    draw_text(
        dc,
        ctx.fonts[F_TITLE],
        ctx.pal.text,
        ctx.rect(name_r),
        &target.name,
        DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
    );

    let div_y = ctx.px(preview.top + 134);
    fill_rect_gdi(
        dc,
        ctx.px(preview.left + 20),
        div_y,
        ctx.px(preview.right - 20),
        div_y + ctx.px(1).max(1),
        ctx.pal.divider,
    );

    let meta_rows: Vec<(&str, String)> = if let Some(m) = &ctx.state.action_meta {
        vec![
            ("类型", m.file_type.clone()),
            ("位置", m.location.clone()),
            ("大小", m.size_text.clone()),
            ("修改时间", m.modified_text.clone()),
        ]
    } else {
        vec![
            ("位置", target.target.clone()),
            ("状态", "正在读取信息...".to_string()),
        ]
    };

    for (i, (k, v)) in meta_rows.iter().enumerate() {
        let y = preview.top + 148 + i as i32 * 32;
        let kr = Rect::new(preview.left + 20, y, preview.left + 90, y + 26);
        let vr = Rect::new(preview.left + 94, y, preview.right - 18, y + 26);
        draw_text(
            dc,
            ctx.fonts[F_SUB],
            ctx.pal.dim,
            ctx.rect(kr),
            k,
            DT_LEFT | DT_VCENTER | DT_SINGLELINE,
        );
        draw_text(
            dc,
            ctx.fonts[F_SUB],
            ctx.pal.text,
            ctx.rect(vr),
            v,
            DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
        );
    }
}

//! Grid view renderer (custom rows x cols + pinned bottom-right `+ 添加` tile).

#![allow(unsafe_op_in_unsafe_fn)]

use std::collections::HashMap;

use windows_sys::Win32::Graphics::Gdi::{
    DT_CENTER, DT_END_ELLIPSIS, DT_SINGLELINE, DT_VCENTER, HDC,
};
use windows_sys::Win32::Graphics::GdiPlus::GpGraphics;

use crate::ui_paint::PaintCtx;
use crate::ui_paint::primitives::{
    F_ICON_LARGE, F_SUB, centered_square_rect, draw_focus_ring, draw_footer, draw_item_icon,
    draw_scrollbar, draw_search_bar, draw_text, fill_round, resolve_icon_src, stroke_round,
};
use crate::ui_state::{self, GRID_PAD, RADIUS_ITEM, Rect};

pub(crate) unsafe fn draw(dc: HDC, g: *mut GpGraphics, ctx: &PaintCtx<'_>) {
    draw_search_bar(dc, g, ctx);

    let cols = ctx.state.grid_cols();
    let vis_rows = ctx.state.grid_rows();
    // Pre-index resolved positions for O(1) cell lookup during rendering.
    let pos_map: HashMap<(usize, usize), usize> = ctx
        .state
        .resolve_grid_positions()
        .into_iter()
        .map(|(idx, r, c)| ((r, c), idx))
        .collect();

    for vr in 0..vis_rows {
        for col in 0..cols {
            let cell = ui_state::grid_cell_rect(vr, col).inset(GRID_PAD, GRID_PAD);
            let is_hover = ctx.hovered(cell);
            if ctx.state.is_add_tile_cell(vr, col) {
                draw_add_tile(dc, g, ctx, cell, is_hover);
                continue;
            }
            let abs_row = ctx.state.grid_scroll_row + vr;
            let is_drop_cell =
                ctx.state.drag_src.is_some() && ctx.state.drag_drop_cell == Some((abs_row, col));

            let Some(&idx) = pos_map.get(&(abs_row, col)) else {
                if is_drop_cell {
                    fill_round(g, ctx, cell, RADIUS_ITEM, ctx.pal.grid_sel);
                    stroke_round(g, ctx, cell, RADIUS_ITEM, ctx.pal.accent, 1.8, true);
                }
                continue;
            };
            draw_shortcut_tile(dc, g, ctx, cell, idx, is_hover, is_drop_cell);
        }
    }

    let (win_w, win_h) = ctx.state.window_size();
    draw_scrollbar(
        g,
        ctx,
        ui_state::GRID_ORIGIN_Y + 4,
        win_h - ui_state::FOOTER_H - 8,
        win_w - 4,
        ctx.state.grid_scroll_row,
        vis_rows,
        ctx.state.grid_total_rows(),
    );

    let hint = ui_state::grid_footer_hint(ctx.state);
    draw_footer(dc, g, ctx, &hint, true);
}

unsafe fn draw_add_tile(
    dc: HDC,
    g: *mut GpGraphics,
    ctx: &PaintCtx<'_>,
    cell: Rect,
    is_hover: bool,
) {
    if ctx.state.is_grid_add_tile_focused() {
        fill_round(g, ctx, cell, RADIUS_ITEM, ctx.pal.grid_sel);
        draw_focus_ring(g, ctx, cell, RADIUS_ITEM);
    } else {
        if is_hover {
            fill_round(g, ctx, cell, RADIUS_ITEM, ctx.pal.hover);
        }
        stroke_round(g, ctx, cell, RADIUS_ITEM, ctx.pal.dashed, 1.2, true);
    }
    // Share the shortcut tiles' icon box (top+8, 34px tall) so the plus and the labels line up
    // across the row. The 24px MDL2 "Add" ink is ~27x24px and carries the same optical weight
    // as the neighbouring 28px app icons; the 15px glyph looked undersized next to them.
    let plus_r = Rect::new(cell.left, cell.top + 8, cell.right, cell.top + 42);
    draw_text(
        dc,
        ctx.fonts[F_ICON_LARGE],
        ctx.pal.dim,
        ctx.rect(plus_r),
        "\u{E710}",
        DT_CENTER | DT_VCENTER | DT_SINGLELINE,
    );
    let label_r = Rect::new(
        cell.left + 4,
        cell.top + 46,
        cell.right - 4,
        cell.bottom - 4,
    );
    draw_text(
        dc,
        ctx.fonts[F_SUB],
        ctx.pal.dim,
        ctx.rect(label_r),
        "添加",
        DT_CENTER | DT_VCENTER | DT_SINGLELINE,
    );
}

unsafe fn draw_shortcut_tile(
    dc: HDC,
    g: *mut GpGraphics,
    ctx: &PaintCtx<'_>,
    cell: Rect,
    idx: usize,
    is_hover: bool,
    is_drop_cell: bool,
) {
    let s = &ctx.state.shortcuts[idx];
    let is_sel = idx == ctx.state.grid_sel;
    let is_drag_src = ctx.state.drag_src == Some(idx);

    if is_drop_cell && !is_drag_src {
        fill_round(g, ctx, cell, RADIUS_ITEM, ctx.pal.grid_sel);
        stroke_round(g, ctx, cell, RADIUS_ITEM, ctx.pal.accent, 1.8, true);
    } else if is_drag_src {
        fill_round(g, ctx, cell, RADIUS_ITEM, ctx.pal.hover);
        stroke_round(g, ctx, cell, RADIUS_ITEM, ctx.pal.dashed, 1.2, true);
    } else if is_sel {
        fill_round(g, ctx, cell, RADIUS_ITEM, ctx.pal.grid_sel);
        stroke_round(
            g,
            ctx,
            cell,
            RADIUS_ITEM,
            ctx.pal.grid_sel_border,
            1.0,
            false,
        );
        if ctx.state.is_grid_shortcut_focused(idx) {
            draw_focus_ring(g, ctx, cell, RADIUS_ITEM);
        }
    } else if is_hover {
        fill_round(g, ctx, cell, RADIUS_ITEM, ctx.pal.hover);
    }

    let icon_r = centered_square_rect(cell, 8, 34);
    let icon_src = resolve_icon_src(ctx, s.icon_path.as_deref(), &s.target);
    draw_item_icon(dc, g, ctx, icon_r, icon_src, s.kind, &s.name, true);

    let label_r = Rect::new(
        cell.left + 4,
        cell.top + 46,
        cell.right - 4,
        cell.bottom - 4,
    );
    draw_text(
        dc,
        ctx.fonts[F_SUB],
        if is_drag_src {
            ctx.pal.faint
        } else {
            ctx.pal.text
        },
        ctx.rect(label_r),
        &s.name,
        DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
    );
}

//! AddView renderer (`< 返回` + Software / Url / Files tabs).

#![allow(unsafe_op_in_unsafe_fn)]

use windows_sys::Win32::Graphics::Gdi::{
    DT_CENTER, DT_END_ELLIPSIS, DT_LEFT, DT_RIGHT, DT_SINGLELINE, DT_VCENTER, HDC,
};
use windows_sys::Win32::Graphics::GdiPlus::GpGraphics;

use crate::model::{SearchResult, ShortcutKind};
use crate::ui_paint::PaintCtx;
use crate::ui_paint::primitives::{
    F_NAME, F_SMALL, F_SUB, centered_square_rect, draw_back_button, draw_button, draw_caret,
    draw_editable_text, draw_footer, draw_item_icon, draw_scrollbar, draw_text, fill_circle,
    fill_rect_gdi, fill_round, stroke_round,
};
use crate::ui_state::{
    self, AddTab, FilesBtn, GRID_PAD, PICK_FILE_BTN, PICK_FOLDER_BTN, RADIUS_ITEM, Rect,
    URL_SUBMIT_BTN, UrlField,
};

pub(crate) unsafe fn draw(dc: HDC, g: *mut GpGraphics, ctx: &PaintCtx<'_>, active_tab: AddTab) {
    draw_back_button(dc, g, ctx);

    for tab in AddTab::ALL {
        draw_button(
            dc,
            g,
            ctx,
            ui_state::add_tab_rect(tab),
            tab.label(),
            false,
            tab == active_tab,
        );
    }

    let (win_w, _) = ctx.state.window_size();
    let div_y = ctx.px(ui_state::SUB_HEADER_Y + ui_state::SUB_HEADER_H + 6);
    fill_rect_gdi(
        dc,
        ctx.px(ui_state::OUTER_PAD),
        div_y,
        ctx.px(win_w - ui_state::OUTER_PAD),
        div_y + ctx.px(1).max(1),
        ctx.pal.divider,
    );

    match active_tab {
        AddTab::Software => draw_software_tab(dc, g, ctx),
        AddTab::Url => draw_url_tab(dc, g, ctx),
        AddTab::Files => draw_files_tab(dc, g, ctx),
    }

    draw_footer(
        dc,
        g,
        ctx,
        ui_state::add_view_footer_hint(active_tab, !ctx.state.add_sw_filter.is_empty()),
        false,
    );
}

unsafe fn draw_software_tab(dc: HDC, g: *mut GpGraphics, ctx: &PaintCtx<'_>) {
    let (win_w, win_h) = ctx.state.window_size();
    let filter_r = ui_state::add_sw_filter_rect_w(win_w);
    draw_input_field(
        dc,
        g,
        ctx,
        filter_r,
        &ctx.state.add_sw_filter,
        &ctx.state.add_sw_filter_edit,
        "输入软件名称筛选...",
        true,
    );

    let portable_btn = ui_state::add_portable_btn_h(win_h);
    let grid_bottom = portable_btn.top - 6;
    let filtered = ctx.state.filtered_installed_apps();

    if ctx.state.installed_apps_loading && ctx.state.installed_apps.is_empty() {
        let r = Rect::new(
            ui_state::OUTER_PAD,
            ui_state::ADD_SW_ORIGIN_Y,
            win_w - ui_state::OUTER_PAD,
            grid_bottom,
        );
        draw_text(
            dc,
            ctx.fonts[F_NAME],
            ctx.pal.dim,
            ctx.rect(r),
            "正在扫描已安装软件...",
            DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
        );
    } else if ctx.state.installed_apps.is_empty() {
        let r = Rect::new(
            ui_state::OUTER_PAD,
            ui_state::ADD_SW_ORIGIN_Y,
            win_w - ui_state::OUTER_PAD,
            grid_bottom,
        );
        draw_text(
            dc,
            ctx.fonts[F_NAME],
            ctx.pal.dim,
            ctx.rect(r),
            "未扫描到软件，可手动添加可执行文件",
            DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
        );
    } else if filtered.is_empty() {
        let r = Rect::new(
            ui_state::OUTER_PAD,
            ui_state::ADD_SW_ORIGIN_Y,
            win_w - ui_state::OUTER_PAD,
            grid_bottom,
        );
        let msg = format!("未找到匹配「{}」的软件", ctx.state.add_sw_filter.trim());
        draw_text(
            dc,
            ctx.fonts[F_NAME],
            ctx.pal.dim,
            ctx.rect(r),
            &msg,
            DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
        );
    } else {
        draw_software_grid(dc, g, ctx, &filtered);
    }

    let cols = ctx.state.grid_cols();
    let vis_rows = ctx.state.add_sw_visible_rows();
    let total_sw_rows = filtered.len().div_ceil(cols);
    draw_scrollbar(
        g,
        ctx,
        ui_state::ADD_SW_ORIGIN_Y + 4,
        grid_bottom,
        win_w - 4,
        ctx.state.add_sw_scroll_row,
        vis_rows,
        total_sw_rows,
    );

    draw_button(dc, g, ctx, portable_btn, "+ 添加本地软件", false, false);
}

unsafe fn draw_software_grid(
    dc: HDC,
    g: *mut GpGraphics,
    ctx: &PaintCtx<'_>,
    apps: &[&SearchResult],
) {
    let cols = ctx.state.grid_cols();
    let vis_rows = ctx.state.add_sw_visible_rows();
    for vr in 0..vis_rows {
        for col in 0..cols {
            let idx = (ctx.state.add_sw_scroll_row + vr) * cols + col;
            if idx >= apps.len() {
                break;
            }
            let app = apps[idx];
            let cell = ui_state::add_sw_cell_rect(vr, col).inset(GRID_PAD, GRID_PAD);
            if idx == ctx.state.add_sw_sel {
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
            } else if ctx.hovered(cell) {
                fill_round(g, ctx, cell, RADIUS_ITEM, ctx.pal.hover);
            }

            let icon_r = centered_square_rect(cell, 8, 34);
            draw_item_icon(
                dc,
                g,
                ctx,
                icon_r,
                &app.target,
                ShortcutKind::App,
                &app.name,
                true,
            );

            if ctx.state.is_target_pinned(&app.target) {
                fill_circle(
                    g,
                    ctx.pf(cell.right - 24),
                    ctx.pf(cell.top + 6),
                    ctx.pf(18),
                    ctx.pal.success,
                );
                let badge_rc =
                    Rect::new(cell.right - 24, cell.top + 6, cell.right - 6, cell.top + 24);
                draw_text(
                    dc,
                    ctx.fonts[F_SMALL],
                    ctx.pal.accent_text,
                    ctx.rect(badge_rc),
                    "✓",
                    DT_CENTER | DT_VCENTER | DT_SINGLELINE,
                );
            }

            let label_r = Rect::new(
                cell.left + 4,
                cell.top + 46,
                cell.right - 4,
                cell.bottom - 4,
            );
            draw_text(
                dc,
                ctx.fonts[F_SUB],
                ctx.pal.text,
                ctx.rect(label_r),
                &app.name,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
            );
        }
    }
}

pub(super) unsafe fn draw_input_field(
    dc: HDC,
    g: *mut GpGraphics,
    ctx: &PaintCtx<'_>,
    r: Rect,
    value: &str,
    edit: &ui_state::TextEdit,
    placeholder: &str,
    focused: bool,
) {
    fill_round(g, ctx, r, RADIUS_ITEM, ctx.pal.field_bg);
    stroke_round(
        g,
        ctx,
        r,
        RADIUS_ITEM,
        if focused {
            ctx.pal.accent
        } else {
            ctx.pal.field_border
        },
        if focused { 1.6 } else { 1.0 },
        false,
    );
    let rc = ctx.rect(r.inset(12, 0));
    if value.is_empty() {
        draw_text(
            dc,
            ctx.fonts[F_NAME],
            ctx.pal.faint,
            rc,
            placeholder,
            DT_LEFT | DT_VCENTER | DT_SINGLELINE,
        );
        if focused && ctx.state.caret_visible {
            draw_caret(dc, ctx, rc, rc.left, 18);
        }
    } else {
        draw_editable_text(dc, ctx, ctx.fonts[F_NAME], rc, value, edit, focused, 18);
    }
}

unsafe fn draw_url_tab(dc: HDC, g: *mut GpGraphics, ctx: &PaintCtx<'_>) {
    let (win_w, _) = ctx.state.window_size();
    let title_input = ui_state::url_title_input_w(win_w);
    let value_input = ui_state::url_value_input_w(win_w);
    let lbl_title = Rect::new(32, title_input.top, 102, title_input.bottom);
    let lbl_url = Rect::new(32, value_input.top, 102, value_input.bottom);
    draw_text(
        dc,
        ctx.fonts[F_NAME],
        ctx.pal.text,
        ctx.rect(lbl_title),
        "名称",
        DT_RIGHT | DT_VCENTER | DT_SINGLELINE,
    );
    draw_text(
        dc,
        ctx.fonts[F_NAME],
        ctx.pal.text,
        ctx.rect(lbl_url),
        "网址",
        DT_RIGHT | DT_VCENTER | DT_SINGLELINE,
    );

    draw_input_field(
        dc,
        g,
        ctx,
        title_input,
        &ctx.state.url_title,
        &ctx.state.url_title_edit,
        "可选，留空默认使用域名",
        ctx.state.url_focus == UrlField::Title,
    );
    draw_input_field(
        dc,
        g,
        ctx,
        value_input,
        &ctx.state.url_value,
        &ctx.state.url_value_edit,
        "例如 https://github.com 或 github.com",
        ctx.state.url_focus == UrlField::Url,
    );

    if let Some(err) = &ctx.state.url_error {
        let err_r = Rect::new(
            value_input.left,
            value_input.bottom + 8,
            value_input.right,
            value_input.bottom + 32,
        );
        draw_text(
            dc,
            ctx.fonts[F_SUB],
            ctx.pal.danger,
            ctx.rect(err_r),
            err,
            DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
        );
    }

    draw_button(dc, g, ctx, URL_SUBMIT_BTN, "添加", true, false);
}

unsafe fn draw_files_tab(dc: HDC, g: *mut GpGraphics, ctx: &PaintCtx<'_>) {
    draw_button(
        dc,
        g,
        ctx,
        PICK_FILE_BTN,
        "选择文件",
        ctx.state.files_focus == FilesBtn::File,
        false,
    );
    draw_button(
        dc,
        g,
        ctx,
        PICK_FOLDER_BTN,
        "选择文件夹",
        ctx.state.files_focus == FilesBtn::Folder,
        false,
    );

    let (win_w, _) = ctx.state.window_size();
    let hint_r = Rect::new(112, 206, win_w - ui_state::URL_FORM_PAD_R, 260);
    draw_text(
        dc,
        ctx.fonts[F_SUB],
        ctx.pal.dim,
        ctx.rect(hint_r),
        "也可直接拖入主界面网格添加",
        DT_LEFT | DT_VCENTER | DT_SINGLELINE,
    );
}

//! App Sources manager subview (`ViewMode::AppSources`).
//!
//! Displays built-in application scan sources (Start Menu, Desktop, UWP, PATH) followed by
//! user-configured custom folders, with toggle pills, a bottom action bar, and header buttons
//! to add a folder or trigger a manual rescan.

#![allow(unsafe_op_in_unsafe_fn)]

use std::path::Path;

use windows_sys::Win32::Graphics::Gdi::{
    DT_CENTER, DT_END_ELLIPSIS, DT_LEFT, DT_SINGLELINE, DT_VCENTER, HDC,
};
use windows_sys::Win32::Graphics::GdiPlus::GpGraphics;

use crate::ui_paint::PaintCtx;
use crate::ui_paint::primitives::{
    F_NAME, F_SMALL, F_SUB, F_TITLE, draw_back_button, draw_button, draw_button_ex,
    draw_focus_ring, draw_footer, draw_scrollbar, draw_text, fill_round, stroke_round,
};
use crate::ui_state::{
    self, AppSourceAction, BuiltinAppSource, FocusRegion, RADIUS_BADGE, RADIUS_ITEM, RADIUS_PANEL,
    Rect,
};

pub(crate) unsafe fn draw(dc: HDC, g: *mut GpGraphics, ctx: &PaintCtx<'_>) {
    draw_back_button(dc, g, ctx);

    let (win_w, win_h) = ctx.state.window_size();
    let title_r = Rect::new(
        ui_state::ADD_TAB_START_X,
        ui_state::SUB_HEADER_Y,
        340,
        ui_state::SUB_HEADER_Y + ui_state::SUB_HEADER_H,
    );
    draw_text(
        dc,
        ctx.fonts[F_TITLE],
        ctx.pal.text,
        ctx.rect(title_r),
        "应用索引源",
        DT_LEFT | DT_VCENTER | DT_SINGLELINE,
    );

    let loading = ctx.state.installed_apps_loading;
    let rescan_r = ui_state::app_sources_rescan_btn_rect_w(win_w);
    draw_button_ex(
        dc,
        g,
        ctx,
        rescan_r,
        if loading {
            "扫描中…"
        } else {
            "立即扫描"
        },
        false,
        false,
        !loading,
    );
    if !loading && ctx.state.focus_visible_on(FocusRegion::AppSourcesRescanBtn) {
        draw_focus_ring(g, ctx, rescan_r.inset(-2, -2), RADIUS_ITEM + 2);
    }
    let add_r = ui_state::app_sources_add_btn_rect_w(win_w);
    draw_button(dc, g, ctx, add_r, "+ 添加文件夹", true, false);
    if ctx.state.focus_visible_on(FocusRegion::AppSourcesAddBtn) {
        draw_focus_ring(g, ctx, add_r.inset(-2, -2), RADIUS_ITEM + 2);
    }

    let vis_rows = ctx.state.app_source_visible_rows();
    let total = ctx.state.app_source_row_count();

    for vr in 0..vis_rows {
        let idx = ctx.state.app_source_scroll + vr;
        if idx >= total {
            break;
        }
        let row_r = ui_state::app_source_row_rect_w(vr, win_w);
        let selected = idx == ctx.state.app_source_sel;
        let bg = if selected {
            ctx.pal.list_sel
        } else if ctx.hovered(row_r) {
            ctx.pal.hover
        } else {
            ctx.pal.panel_bg
        };
        let border = if selected {
            ctx.pal.grid_sel_border
        } else {
            ctx.pal.border
        };
        fill_round(g, ctx, row_r, RADIUS_PANEL, bg);
        stroke_round(g, ctx, row_r, RADIUS_PANEL, border, 1.0, false);
        if selected && ctx.state.focus_visible_on(FocusRegion::Primary) {
            draw_focus_ring(g, ctx, row_r, RADIUS_PANEL);
        }

        let (badge, title, subtitle, enabled) =
            if let Some(builtin) = BuiltinAppSource::from_row(idx) {
                (
                    builtin.badge(),
                    builtin.title(),
                    builtin.subtitle(),
                    ctx.state.builtin_app_source_enabled(builtin),
                )
            } else {
                let src = &ctx.state.app_scan_sources[idx - BuiltinAppSource::COUNT];
                let folder_name = Path::new(&src.path)
                    .file_name()
                    .and_then(|s| s.to_str())
                    .filter(|s| !s.is_empty())
                    .unwrap_or(&src.path);
                ("自定义", folder_name, src.path.as_str(), src.enabled)
            };

        // Category badge on the left
        let badge_r = Rect::new(
            row_r.left + 12,
            row_r.top + 11,
            row_r.left + 72,
            row_r.bottom - 11,
        );
        let badge_fg = if enabled { ctx.pal.text } else { ctx.pal.faint };
        fill_round(g, ctx, badge_r, RADIUS_BADGE, ctx.pal.input_bg);
        stroke_round(
            g,
            ctx,
            badge_r,
            RADIUS_BADGE,
            ctx.pal.btn_border,
            1.0,
            false,
        );
        draw_text(
            dc,
            ctx.fonts[F_SUB],
            badge_fg,
            ctx.rect(badge_r),
            badge,
            DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
        );

        // Toggle pill on the right
        let toggle_r = ui_state::app_source_row_toggle_rect_w(vr, win_w);
        let toggle_label = if enabled { "已启用" } else { "已停用" };
        draw_button_ex(dc, g, ctx, toggle_r, toggle_label, false, enabled, true);

        // Title and subtitle / path
        let text_left = badge_r.right + 12;
        let text_right = (toggle_r.left - 12).max(text_left + 40);
        let row_title_r = Rect::new(text_left, row_r.top + 5, text_right, row_r.top + 25);
        let row_sub_r = Rect::new(text_left, row_r.top + 24, text_right, row_r.bottom - 5);
        let title_color = if enabled { ctx.pal.text } else { ctx.pal.faint };
        draw_text(
            dc,
            ctx.fonts[F_NAME],
            title_color,
            ctx.rect(row_title_r),
            title,
            DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
        );
        draw_text(
            dc,
            ctx.fonts[F_SMALL],
            ctx.pal.dim,
            ctx.rect(row_sub_r),
            subtitle,
            DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
        );
    }

    draw_scrollbar(
        g,
        ctx,
        ui_state::APP_SOURCE_LIST_Y0,
        win_h - ui_state::FOOTER_H - ui_state::APP_SOURCE_ACTION_BAR_H - 12,
        win_w - 4,
        ctx.state.app_source_scroll,
        vis_rows,
        total,
    );

    // Selected-source action bar above the footer
    let selected_enabled = ctx.state.app_source_row_enabled(ctx.state.app_source_sel);
    for action in AppSourceAction::ALL {
        let r = ui_state::app_source_action_btn_rect_w(action, win_w, win_h);
        let enabled = ctx.state.app_source_action_enabled(action);
        let label = match action {
            AppSourceAction::ToggleEnabled => {
                if selected_enabled {
                    "停用"
                } else {
                    "启用"
                }
            }
            AppSourceAction::Remove => "删除",
        };
        draw_button_ex(dc, g, ctx, r, label, false, false, enabled);
        if ctx
            .state
            .focus_visible_on(FocusRegion::AppSourcesAction(action))
        {
            draw_focus_ring(g, ctx, r.inset(-2, -2), RADIUS_ITEM + 2);
        }
    }

    let footer = ui_state::app_sources_footer_hint(ctx.state);
    draw_footer(dc, g, ctx, &footer, false);
}

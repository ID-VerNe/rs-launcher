//! Settings view renderer (12 rows: hotkey, theme, autostart, grid size, confirm system commands,
//! Everything status, admin privileges, software updates, web search engines, command shell,
//! keep command shell open, and app scan sources).

#![allow(unsafe_op_in_unsafe_fn)]

use windows_sys::Win32::Graphics::Gdi::{
    DT_CENTER, DT_END_ELLIPSIS, DT_LEFT, DT_RIGHT, DT_SINGLELINE, DT_VCENTER, HDC,
};
use windows_sys::Win32::Graphics::GdiPlus::GpGraphics;

use crate::everything_mgr::EverythingStatus;
use crate::model::{CommandShell, HotkeyMode, ThemeMode};
use crate::ui_paint::PaintCtx;
use crate::ui_paint::primitives::{
    F_NAME, F_SMALL, F_TITLE, draw_back_button, draw_button, draw_button_ex, draw_focus_ring,
    draw_footer, draw_glyph_button, draw_scrollbar, draw_text, fill_circle, fill_round,
    stroke_round,
};
use crate::ui_state::{self, RADIUS_ITEM, RADIUS_PANEL, Rect};

/// Segoe MDL2 Assets: `Remove` (minus) and `Add` (plus) used by the grid-size stepper.
const GLYPH_MINUS: &str = "\u{E738}";
const GLYPH_PLUS: &str = "\u{E710}";

pub(crate) unsafe fn draw(dc: HDC, g: *mut GpGraphics, ctx: &PaintCtx<'_>) {
    draw_back_button(dc, g, ctx);
    let title_r = Rect::new(
        ui_state::ADD_TAB_START_X,
        ui_state::SUB_HEADER_Y,
        300,
        ui_state::SUB_HEADER_Y + ui_state::SUB_HEADER_H,
    );
    draw_text(
        dc,
        ctx.fonts[F_TITLE],
        ctx.pal.text,
        ctx.rect(title_r),
        "设置",
        DT_LEFT | DT_VCENTER | DT_SINGLELINE,
    );

    let (win_w, win_h) = ctx.state.window_size();
    let scroll = ctx.state.settings_scroll;
    let vis = ctx.state.settings_visible_rows();
    let dy = -(scroll as i32) * (ui_state::SETTINGS_ROW_H + ui_state::SETTINGS_ROW_GAP);
    let row_vis = |r: usize| r >= scroll && r < scroll + vis;
    let shift = |r: Rect| ui_state::offset_rect_y(r, dy);

    let row_card = |row_idx: usize, title: &str, subtitle: &str, text_right: i32, sub_color| {
        let r = shift(ui_state::settings_row_rect_w(row_idx, win_w));
        let focused = ctx.state.settings_row_focused(row_idx);
        fill_round(g, ctx, r, RADIUS_PANEL, ctx.pal.panel_bg);
        stroke_round(g, ctx, r, RADIUS_PANEL, ctx.pal.border, 1.0, false);
        if focused {
            draw_focus_ring(g, ctx, r, RADIUS_PANEL);
        }
        let right = text_right.max(r.left + 16);
        let tr = Rect::new(r.left + 16, r.top + 3, right, r.top + 20);
        let sr = Rect::new(r.left + 16, r.top + 20, right, r.bottom - 3);
        draw_text(
            dc,
            ctx.fonts[F_NAME],
            ctx.pal.text,
            ctx.rect(tr),
            title,
            DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
        );
        draw_text(
            dc,
            ctx.fonts[F_SMALL],
            sub_color,
            ctx.rect(sr),
            subtitle,
            DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
        );
    };
    let draw_toggle = |tg: Rect, on: bool| {
        fill_round(
            g,
            ctx,
            tg,
            tg.height() / 2,
            if on {
                ctx.pal.accent
            } else {
                ctx.pal.field_border
            },
        );
        let knob_d = tg.height() - 6;
        let knob_x = if on {
            ctx.pf(tg.right - knob_d - 3)
        } else {
            ctx.pf(tg.left + 3)
        };
        fill_circle(
            g,
            knob_x,
            ctx.pf(tg.top + 3),
            ctx.pf(knob_d),
            ctx.pal.accent_text,
        );
    };

    if row_vis(0) {
        let hk_right = shift(ui_state::settings_hotkey_btn_rect_w(
            HotkeyMode::AltSpace,
            win_w,
        ))
        .left
            - 12;
        let hk_sub = if ctx.state.hotkey_recording {
            "请按下组合键（含修饰键），Esc 取消"
        } else {
            "随时显示或隐藏窗口"
        };
        row_card(0, "呼出快捷键", hk_sub, hk_right, ctx.pal.dim);
        for mode in [HotkeyMode::AltSpace, HotkeyMode::DoubleCtrl] {
            let label = mode.label();
            draw_button(
                dc,
                g,
                ctx,
                shift(ui_state::settings_hotkey_btn_rect_w(mode, win_w)),
                &label,
                false,
                !ctx.state.hotkey_recording && ctx.state.settings.hotkey == mode,
            );
        }
        let is_custom = matches!(ctx.state.settings.hotkey, HotkeyMode::Custom { .. });
        let custom_label = if ctx.state.hotkey_recording {
            std::borrow::Cow::Borrowed("请按快捷键...")
        } else if is_custom {
            ctx.state.settings.hotkey.label()
        } else {
            std::borrow::Cow::Borrowed("自定义")
        };
        let custom_rect = shift(ui_state::settings_hotkey_custom_btn_rect_w(win_w));
        draw_button(
            dc,
            g,
            ctx,
            custom_rect,
            &custom_label,
            ctx.state.hotkey_recording,
            !ctx.state.hotkey_recording && is_custom,
        );
        if ctx.state.settings_row_focused(0) {
            let sub_r = if ctx.state.settings_hotkey_custom_focused
                || ctx.state.hotkey_recording
                || is_custom
            {
                custom_rect
            } else {
                shift(ui_state::settings_hotkey_btn_rect_w(
                    ctx.state.settings.hotkey,
                    win_w,
                ))
            };
            draw_focus_ring(g, ctx, sub_r.inset(-2, -2), RADIUS_ITEM + 2);
        }
    }

    if row_vis(1) {
        let theme_right =
            shift(ui_state::settings_theme_btn_rect_w(ThemeMode::Light, win_w)).left - 12;
        row_card(
            1,
            "界面主题",
            "浅色、深色或自动匹配系统外观",
            theme_right,
            ctx.pal.dim,
        );
        for mode in [ThemeMode::Light, ThemeMode::Dark, ThemeMode::System] {
            draw_button(
                dc,
                g,
                ctx,
                shift(ui_state::settings_theme_btn_rect_w(mode, win_w)),
                mode.label(),
                false,
                ctx.state.settings.theme == mode,
            );
        }
    }

    if row_vis(2) {
        let tg = shift(ui_state::settings_autostart_toggle_rect_w(win_w));
        row_card(
            2,
            "开机自启动",
            "登录后自动在后台运行",
            tg.left - 12,
            ctx.pal.dim,
        );
        let on = ctx.state.settings.autostart;
        fill_round(
            g,
            ctx,
            tg,
            tg.height() / 2,
            if on {
                ctx.pal.accent
            } else {
                ctx.pal.field_border
            },
        );
        let knob_x = if on {
            ctx.pf(tg.right - 25)
        } else {
            ctx.pf(tg.left + 3)
        };
        fill_circle(
            g,
            knob_x,
            ctx.pf(tg.top + 3),
            ctx.pf(22),
            ctx.pal.accent_text,
        );
    }

    if row_vis(3) {
        let (cols_minus, _, _) = ui_state::settings_grid_stepper_rects_w(false, win_w);
        row_card(
            3,
            "网格面板尺寸",
            "列 × 行，扩充时保留左上角位置",
            cols_minus.left - 30,
            ctx.pal.dim,
        );
        let draw_stepper =
            |is_rows: bool, label: &str, value: usize, min_v: usize, max_v: usize| {
                let (minus_r, val_r, plus_r) =
                    ui_state::settings_grid_stepper_rects_w(is_rows, win_w);
                let (minus_r, val_r, plus_r) = (shift(minus_r), shift(val_r), shift(plus_r));
                let lbl_r = Rect::new(
                    minus_r.left - 24,
                    minus_r.top,
                    minus_r.left - 4,
                    minus_r.bottom,
                );
                let axis_focused = ctx.state.settings_row_focused(3)
                    && ctx.state.settings_grid_axis_rows == is_rows;
                let lbl_color = if axis_focused {
                    ctx.pal.accent
                } else {
                    ctx.pal.dim
                };
                draw_text(
                    dc,
                    ctx.fonts[F_SMALL],
                    lbl_color,
                    ctx.rect(lbl_r),
                    label,
                    DT_RIGHT | DT_VCENTER | DT_SINGLELINE,
                );
                draw_glyph_button(dc, g, ctx, minus_r, GLYPH_MINUS, value > min_v);
                draw_text(
                    dc,
                    ctx.fonts[F_NAME],
                    ctx.pal.text,
                    ctx.rect(val_r),
                    &value.to_string(),
                    DT_CENTER | DT_VCENTER | DT_SINGLELINE,
                );
                draw_glyph_button(dc, g, ctx, plus_r, GLYPH_PLUS, value < max_v);
            };
        draw_stepper(
            false,
            "列",
            ctx.state.grid_cols(),
            crate::model::MIN_GRID_COLS,
            crate::model::MAX_GRID_COLS,
        );
        draw_stepper(
            true,
            "行",
            ctx.state.grid_rows(),
            crate::model::MIN_GRID_ROWS,
            crate::model::MAX_GRID_ROWS,
        );
    }

    if row_vis(4) {
        let confirm_tg = shift(ui_state::settings_confirm_sys_toggle_rect_w(win_w));
        row_card(
            4,
            "系统命令二次确认",
            "关机、重启、注销和清空回收站前按两次 Enter 确认",
            confirm_tg.left - 12,
            ctx.pal.dim,
        );
        draw_toggle(confirm_tg, ctx.state.settings.confirm_sys_commands);
    }

    if row_vis(5) {
        let ev_sub = ui_state::everything_settings_subtitle(&ctx.state.everything_status);
        let ev_sub_color = if matches!(
            ctx.state.everything_status,
            EverythingStatus::StartFailed { .. }
        ) {
            ctx.pal.danger
        } else {
            ctx.pal.dim
        };
        if let Some(btn_label) =
            ui_state::everything_settings_button_label(&ctx.state.everything_status)
        {
            let btn_r = shift(ui_state::settings_everything_btn_rect_w(win_w));
            row_card(
                5,
                "Everything 搜索加速",
                &ev_sub,
                btn_r.left - 12,
                ev_sub_color,
            );
            let enabled = !matches!(ctx.state.everything_status, EverythingStatus::Starting(_));
            draw_button_ex(dc, g, ctx, btn_r, btn_label, enabled, false, enabled);
        } else {
            let badge_r = shift(ui_state::settings_status_badge_rect_w(5, win_w));
            row_card(
                5,
                "Everything 搜索加速",
                &ev_sub,
                badge_r.left - 12,
                ev_sub_color,
            );
            fill_round(g, ctx, badge_r, RADIUS_ITEM, ctx.pal.success);
            draw_text(
                dc,
                ctx.fonts[F_SMALL],
                ctx.pal.accent_text,
                ctx.rect(badge_r),
                "已连接",
                DT_CENTER | DT_VCENTER | DT_SINGLELINE,
            );
        }
    }

    if row_vis(6) {
        let admin_sub = if ctx.state.is_admin {
            "当前已提权，支持全软件热键与置顶显示"
        } else {
            "未提权，部分管理员窗口内热键可能失效"
        };
        let admin_ctrl_r = shift(if ctx.state.is_admin {
            ui_state::settings_status_badge_rect_w(6, win_w)
        } else {
            ui_state::settings_admin_btn_rect_w(win_w)
        });
        row_card(
            6,
            "管理员权限",
            admin_sub,
            admin_ctrl_r.left - 12,
            ctx.pal.dim,
        );
        if ctx.state.is_admin {
            fill_round(g, ctx, admin_ctrl_r, RADIUS_ITEM, ctx.pal.success);
            draw_text(
                dc,
                ctx.fonts[F_SMALL],
                ctx.pal.accent_text,
                ctx.rect(admin_ctrl_r),
                "管理员",
                DT_CENTER | DT_VCENTER | DT_SINGLELINE,
            );
        } else {
            draw_button(dc, g, ctx, admin_ctrl_r, "以管理员重启", true, false);
        }
    }

    if row_vis(7) {
        let upd_sub = ctx
            .state
            .update_status
            .subtitle(crate::updater::current_version());
        let upd_btn_r = shift(ui_state::settings_update_btn_rect_w(win_w));
        let upd_color = if matches!(
            ctx.state.update_status,
            crate::updater::UpdateStatus::Failed(_)
        ) {
            ctx.pal.danger
        } else {
            ctx.pal.dim
        };
        row_card(7, "软件更新", &upd_sub, upd_btn_r.left - 12, upd_color);
        let is_primary = matches!(
            ctx.state.update_status,
            crate::updater::UpdateStatus::Available(_) | crate::updater::UpdateStatus::Ready { .. }
        );
        draw_button_ex(
            dc,
            g,
            ctx,
            upd_btn_r,
            ctx.state.update_status.button_label(),
            is_primary,
            false,
            !ctx.state.update_status.is_busy(),
        );
    }

    if row_vis(8) {
        let default_label = ctx
            .state
            .web_engines
            .iter()
            .find(|e| e.enabled && e.is_default)
            .map(|e| e.label.as_str())
            .unwrap_or("未设置");
        let enabled_count = ctx.state.web_engines.iter().filter(|e| e.enabled).count();
        let web_sub = format!("默认：{default_label} · 已启用 {enabled_count} 个");
        let web_default_btn_r = shift(ui_state::settings_web_engine_default_btn_rect_w(win_w));
        let web_btn_r = shift(ui_state::settings_web_engines_btn_rect_w(win_w));
        row_card(
            8,
            "网页搜索引擎",
            &web_sub,
            web_default_btn_r.left - 12,
            ctx.pal.dim,
        );
        draw_button_ex(
            dc,
            g,
            ctx,
            web_default_btn_r,
            default_label,
            false,
            false,
            enabled_count > 1,
        );
        draw_button(dc, g, ctx, web_btn_r, "管理", false, false);
    }

    if row_vis(9) {
        let shell_right = shift(ui_state::settings_command_shell_btn_rect_w(
            CommandShell::Cmd,
            win_w,
        ))
        .left
            - 12;
        row_card(
            9,
            "命令模式终端",
            "输入 > 或 $ 执行命令时使用的终端",
            shell_right,
            ctx.pal.dim,
        );
        for shell in [
            CommandShell::Cmd,
            CommandShell::PowerShell,
            CommandShell::WindowsTerminal,
        ] {
            draw_button(
                dc,
                g,
                ctx,
                shift(ui_state::settings_command_shell_btn_rect_w(shell, win_w)),
                shell.label(),
                false,
                ctx.state.settings.command_shell == shell,
            );
        }
    }

    if row_vis(10) {
        let keep_tg = shift(ui_state::settings_keep_cmd_shell_open_toggle_rect_w(win_w));
        row_card(
            10,
            "命令执行后保持窗口",
            "执行完 > / $ 命令后不自动关闭终端窗口",
            keep_tg.left - 12,
            ctx.pal.dim,
        );
        draw_toggle(keep_tg, ctx.state.settings.keep_cmd_shell_open);
    }

    if row_vis(11) {
        let app_src_sub = ui_state::app_sources_settings_subtitle(
            &ctx.state.settings,
            &ctx.state.app_scan_sources,
        );
        let app_src_btn_r = shift(ui_state::settings_app_sources_btn_rect_w(win_w));
        row_card(
            11,
            "应用索引源",
            &app_src_sub,
            app_src_btn_r.left - 12,
            ctx.pal.dim,
        );
        draw_button(dc, g, ctx, app_src_btn_r, "管理", false, false);
    }

    draw_scrollbar(
        g,
        ctx,
        ui_state::SETTINGS_ROW_Y0,
        win_h - ui_state::FOOTER_H - 4,
        win_w - 4,
        scroll,
        vis,
        ui_state::SETTINGS_ROW_COUNT,
    );

    draw_footer(dc, g, ctx, ui_state::settings_footer_hint(), false);
}

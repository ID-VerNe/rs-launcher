//! Web Search Engines manager subview (`ViewMode::WebEngines`).
//!
//! Renders either the scrollable engine list with bottom action bar or the inline
//! add/edit form using the same `TextEdit` and GDI+ button primitives as `add_view.rs`.

#![allow(unsafe_op_in_unsafe_fn)]

use windows_sys::Win32::Graphics::Gdi::{
    DT_CENTER, DT_END_ELLIPSIS, DT_LEFT, DT_RIGHT, DT_SINGLELINE, DT_VCENTER, HDC,
};
use windows_sys::Win32::Graphics::GdiPlus::GpGraphics;

use crate::ui_paint::PaintCtx;
use crate::ui_paint::primitives::{
    F_NAME, F_SMALL, F_SUB, F_TITLE, draw_back_button, draw_button, draw_button_ex, draw_caret,
    draw_editable_text, draw_focus_ring, draw_footer, draw_scrollbar, draw_text, fill_rect_gdi,
    fill_round, stroke_round,
};
use crate::ui_state::{
    self, FocusRegion, RADIUS_BADGE, RADIUS_ITEM, RADIUS_PANEL, Rect, WebEngineAction,
    WebEngineField, WebEngineForm,
};

pub(crate) unsafe fn draw(dc: HDC, g: *mut GpGraphics, ctx: &PaintCtx<'_>) {
    draw_back_button(dc, g, ctx);

    let (win_w, _) = ctx.state.window_size();
    let title = match &ctx.state.web_engine_form {
        Some(form) if form.editing_id.is_some() => "编辑搜索引擎",
        Some(_) => "添加搜索引擎",
        None => "网页搜索引擎",
    };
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
        title,
        DT_LEFT | DT_VCENTER | DT_SINGLELINE,
    );

    if let Some(form) = &ctx.state.web_engine_form {
        let div_y = ctx.px(ui_state::SUB_HEADER_Y + ui_state::SUB_HEADER_H + 6);
        fill_rect_gdi(
            dc,
            ctx.px(ui_state::OUTER_PAD),
            div_y,
            ctx.px(win_w - ui_state::OUTER_PAD),
            div_y + ctx.px(1).max(1),
            ctx.pal.divider,
        );
        draw_form(dc, g, ctx, form);
    } else {
        let confirming_reset = ctx.state.is_confirming_web_engine_reset();
        let reset_r = ui_state::web_engine_reset_btn_rect_w(win_w);
        draw_button(
            dc,
            g,
            ctx,
            reset_r,
            if confirming_reset {
                "确认恢复"
            } else {
                "恢复默认"
            },
            confirming_reset,
            false,
        );
        if ctx.state.focus_visible_on(FocusRegion::WebEnginesResetBtn) {
            draw_focus_ring(g, ctx, reset_r.inset(-2, -2), RADIUS_ITEM + 2);
        }
        let add_r = ui_state::web_engine_add_btn_rect_w(win_w);
        draw_button(dc, g, ctx, add_r, "+ 添加", true, false);
        if ctx.state.focus_visible_on(FocusRegion::WebEnginesAddBtn) {
            draw_focus_ring(g, ctx, add_r.inset(-2, -2), RADIUS_ITEM + 2);
        }
        draw_list(dc, g, ctx);
    }
}

unsafe fn draw_list(dc: HDC, g: *mut GpGraphics, ctx: &PaintCtx<'_>) {
    let (win_w, win_h) = ctx.state.window_size();
    let vis_rows = ctx.state.web_engine_visible_rows();
    let total = ctx.state.web_engines.len();

    for vr in 0..vis_rows {
        let idx = ctx.state.web_engine_scroll + vr;
        if idx >= total {
            break;
        }
        let eng = &ctx.state.web_engines[idx];
        let row_r = ui_state::web_engine_row_rect_w(vr, win_w);
        let selected = idx == ctx.state.web_engine_sel;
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

        // Keyword badge on the left
        let kw_text = if eng.keyword.is_empty() {
            "?".to_string()
        } else {
            format!("?{}", eng.keyword)
        };
        let badge_r = Rect::new(
            row_r.left + 12,
            row_r.top + 11,
            row_r.left + 72,
            row_r.bottom - 11,
        );
        let badge_bg = if eng.is_default {
            ctx.pal.accent
        } else {
            ctx.pal.input_bg
        };
        let badge_fg = if eng.is_default {
            ctx.pal.accent_text
        } else if eng.enabled {
            ctx.pal.text
        } else {
            ctx.pal.faint
        };
        fill_round(g, ctx, badge_r, RADIUS_BADGE, badge_bg);
        if !eng.is_default {
            stroke_round(
                g,
                ctx,
                badge_r,
                RADIUS_BADGE,
                ctx.pal.btn_border,
                1.0,
                false,
            );
        }
        draw_text(
            dc,
            ctx.fonts[F_SUB],
            badge_fg,
            ctx.rect(badge_r),
            &kw_text,
            DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
        );

        // Toggle pill on the right
        let toggle_r = ui_state::web_engine_row_toggle_rect_w(vr, win_w);
        let toggle_label = if eng.is_default {
            "默认"
        } else if eng.enabled {
            "已启用"
        } else {
            "已停用"
        };
        if eng.is_default {
            fill_round(g, ctx, toggle_r, RADIUS_BADGE, ctx.pal.success);
            draw_text(
                dc,
                ctx.fonts[F_SMALL],
                ctx.pal.accent_text,
                ctx.rect(toggle_r),
                toggle_label,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE,
            );
        } else {
            draw_button_ex(dc, g, ctx, toggle_r, toggle_label, false, eng.enabled, true);
        }

        // Engine label and URL template
        let text_left = badge_r.right + 12;
        let text_right = (toggle_r.left - 12).max(text_left + 40);
        let title_r = Rect::new(text_left, row_r.top + 5, text_right, row_r.top + 25);
        let sub_r = Rect::new(text_left, row_r.top + 24, text_right, row_r.bottom - 5);
        let title_color = if eng.enabled {
            ctx.pal.text
        } else {
            ctx.pal.faint
        };
        draw_text(
            dc,
            ctx.fonts[F_NAME],
            title_color,
            ctx.rect(title_r),
            &eng.label,
            DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
        );
        draw_text(
            dc,
            ctx.fonts[F_SMALL],
            ctx.pal.dim,
            ctx.rect(sub_r),
            &eng.url_template,
            DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
        );
    }

    draw_scrollbar(
        g,
        ctx,
        ui_state::WEB_ENGINE_LIST_Y0,
        win_h - ui_state::FOOTER_H - ui_state::WEB_ENGINE_ACTION_BAR_H - 12,
        win_w - 4,
        ctx.state.web_engine_scroll,
        vis_rows,
        total,
    );

    // Selected-engine action bar above the footer
    let selected_enabled = ctx
        .state
        .web_engines
        .get(ctx.state.web_engine_sel)
        .is_some_and(|e| e.enabled);
    for action in WebEngineAction::ALL {
        let r = ui_state::web_engine_action_btn_rect_w(action, win_w, win_h);
        let enabled = ctx.state.web_engine_action_enabled(action);
        let confirming_delete = action == WebEngineAction::Delete
            && ctx.state.is_selected_web_engine_confirming_delete();
        let label = match action {
            WebEngineAction::SetDefault => "设为默认",
            WebEngineAction::ToggleEnabled => {
                if selected_enabled {
                    "停用"
                } else {
                    "启用"
                }
            }
            WebEngineAction::Edit => "编辑",
            WebEngineAction::MoveUp => "上移",
            WebEngineAction::MoveDown => "下移",
            WebEngineAction::Delete => {
                if confirming_delete {
                    "确认删除"
                } else {
                    "删除"
                }
            }
        };
        draw_button_ex(dc, g, ctx, r, label, confirming_delete, false, enabled);
        if ctx
            .state
            .focus_visible_on(FocusRegion::WebEnginesAction(action))
        {
            draw_focus_ring(g, ctx, r.inset(-2, -2), RADIUS_ITEM + 2);
        }
    }

    let footer = ui_state::web_engine_footer_hint(ctx.state);
    draw_footer(dc, g, ctx, &footer, false);
}

struct InputFieldSpec<'a> {
    rect: Rect,
    value: &'a str,
    edit: &'a ui_state::TextEdit,
    placeholder: &'a str,
    focused: bool,
}

unsafe fn draw_input_field(
    dc: HDC,
    g: *mut GpGraphics,
    ctx: &PaintCtx<'_>,
    spec: &InputFieldSpec<'_>,
) {
    let r = spec.rect;
    fill_round(g, ctx, r, RADIUS_ITEM, ctx.pal.input_bg);
    stroke_round(
        g,
        ctx,
        r,
        RADIUS_ITEM,
        if spec.focused {
            ctx.pal.accent
        } else {
            ctx.pal.field_border
        },
        if spec.focused { 1.6 } else { 1.0 },
        false,
    );
    let rc = ctx.rect(r.inset(12, 0));
    if spec.value.is_empty() {
        draw_text(
            dc,
            ctx.fonts[F_NAME],
            ctx.pal.faint,
            rc,
            spec.placeholder,
            DT_LEFT | DT_VCENTER | DT_SINGLELINE,
        );
        if spec.focused && ctx.state.caret_visible {
            draw_caret(dc, ctx, rc, rc.left, 18);
        }
    } else {
        draw_editable_text(
            dc,
            ctx,
            ctx.fonts[F_NAME],
            rc,
            spec.value,
            spec.edit,
            spec.focused,
            18,
        );
    }
}

unsafe fn draw_form(dc: HDC, g: *mut GpGraphics, ctx: &PaintCtx<'_>, form: &WebEngineForm) {
    let (win_w, _) = ctx.state.window_size();
    let fields = [
        (
            WebEngineField::Label,
            "名称",
            form.label.as_str(),
            &form.label_edit,
            "例如 Stack Overflow",
        ),
        (
            WebEngineField::Keyword,
            "关键词",
            form.keyword.as_str(),
            &form.keyword_edit,
            "例如 so（留空仅作默认引擎）",
        ),
        (
            WebEngineField::UrlTemplate,
            "搜索 URL",
            form.url_template.as_str(),
            &form.url_template_edit,
            "例如 https://stackoverflow.com/search?q={q}",
        ),
        (
            WebEngineField::HomeUrl,
            "主页 URL",
            form.home_url.as_str(),
            &form.home_url_edit,
            "可选，留空自动提取域名主页",
        ),
    ];

    for (field, caption, value, edit, placeholder) in fields {
        let r = ui_state::web_engine_field_rect_w(field, win_w);
        let lbl_r = Rect::new(20, r.top, 102, r.bottom);
        draw_text(
            dc,
            ctx.fonts[F_NAME],
            ctx.pal.text,
            ctx.rect(lbl_r),
            caption,
            DT_RIGHT | DT_VCENTER | DT_SINGLELINE,
        );
        draw_input_field(
            dc,
            g,
            ctx,
            &InputFieldSpec {
                rect: r,
                value,
                edit,
                placeholder,
                focused: form.focus == field,
            },
        );
    }

    if let Some(err) = &form.error {
        let last_r = ui_state::web_engine_field_rect_w(WebEngineField::HomeUrl, win_w);
        let err_r = Rect::new(
            last_r.left,
            last_r.bottom + 8,
            last_r.right,
            last_r.bottom + 32,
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

    draw_button(
        dc,
        g,
        ctx,
        ui_state::web_engine_save_btn_rect(),
        "保存",
        true,
        false,
    );
    draw_button(
        dc,
        g,
        ctx,
        ui_state::web_engine_cancel_btn_rect(),
        "取消",
        false,
        false,
    );

    draw_footer(dc, g, ctx, "Tab 切换输入框   ↵ 保存   Esc 取消", false);
}

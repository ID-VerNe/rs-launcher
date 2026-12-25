//! EditShortcut view renderer (`< 返回` + Name/Target form + Save/Cancel buttons + footer).

#![allow(unsafe_op_in_unsafe_fn)]

use windows_sys::Win32::Graphics::Gdi::{
    DT_END_ELLIPSIS, DT_LEFT, DT_RIGHT, DT_SINGLELINE, DT_VCENTER, HDC,
};
use windows_sys::Win32::Graphics::GdiPlus::GpGraphics;

use crate::model::ShortcutKind;
use crate::ui_paint::PaintCtx;
use crate::ui_paint::primitives::{
    F_NAME, F_SUB, F_TITLE, draw_back_button, draw_button, draw_footer, draw_text, fill_rect_gdi,
};
use crate::ui_state::{self, EDIT_CANCEL_BTN, EditField, Rect, URL_SUBMIT_BTN};

use super::add_view::draw_input_field;

pub(crate) unsafe fn draw(dc: HDC, g: *mut GpGraphics, ctx: &PaintCtx<'_>) {
    draw_back_button(dc, g, ctx);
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
        "编辑快捷方式",
        DT_LEFT | DT_VCENTER | DT_SINGLELINE,
    );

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

    let name_input = ui_state::url_title_input_w(win_w);
    let target_input = ui_state::url_value_input_w(win_w);
    let lbl_name = Rect::new(32, name_input.top, 102, name_input.bottom);
    let lbl_target = Rect::new(32, target_input.top, 102, target_input.bottom);
    let target_label = if ctx.state.edit_shortcut_kind == ShortcutKind::Url {
        "网址"
    } else {
        "目标"
    };
    let target_placeholder = if ctx.state.edit_shortcut_kind == ShortcutKind::Url {
        "例如 https://github.com 或 github.com"
    } else {
        "输入文件路径、文件夹或网址"
    };

    draw_text(
        dc,
        ctx.fonts[F_NAME],
        ctx.pal.text,
        ctx.rect(lbl_name),
        "名称",
        DT_RIGHT | DT_VCENTER | DT_SINGLELINE,
    );
    draw_text(
        dc,
        ctx.fonts[F_NAME],
        ctx.pal.text,
        ctx.rect(lbl_target),
        target_label,
        DT_RIGHT | DT_VCENTER | DT_SINGLELINE,
    );

    draw_input_field(
        dc,
        g,
        ctx,
        name_input,
        &ctx.state.edit_name,
        &ctx.state.edit_name_edit,
        "输入显示名称",
        ctx.state.edit_focus == EditField::Name,
    );
    draw_input_field(
        dc,
        g,
        ctx,
        target_input,
        &ctx.state.edit_target,
        &ctx.state.edit_target_edit,
        target_placeholder,
        ctx.state.edit_focus == EditField::Target,
    );

    if let Some(err) = &ctx.state.edit_error {
        let err_r = Rect::new(
            target_input.left,
            target_input.bottom + 8,
            target_input.right,
            target_input.bottom + 32,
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

    draw_button(dc, g, ctx, URL_SUBMIT_BTN, "保存", true, false);
    draw_button(dc, g, ctx, EDIT_CANCEL_BTN, "取消", false, false);

    draw_footer(dc, g, ctx, ui_state::edit_shortcut_footer_hint(), false);
}

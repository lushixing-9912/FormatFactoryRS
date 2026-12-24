//! 模态对话框：输出配置、应用设置、任务日志、关于与确认框。
//!
//! 交互原则：
//!   · 输出配置弹窗：双栏分组卡片（输出格式与编码 / 画质与尺寸 / 音频 / 字幕 / 高级），
//!     分段选择器带滑动药丸，画质用可悬停上浮的卡片，自定义宽高/帧率内联在标题行；
//!   · 一眼看清当前状态：选中的芯片/卡片有浅蓝底 + 蓝描边，底栏实时显示配置摘要；
//!   · 就地反馈：不可选项直接置灰并给出悬停原因；不合法组合就地红字提示，不关窗不丢输入；
//!   · 统一外壳：白底圆角弹窗 + 细描边 + 头部模式徽标 + 右侧主按钮 + 「恢复默认 / 设为默认」在左。

use crate::app::{ConfirmAction, ConfirmState, FormatFactoryApp, OptionsState, OptionsTarget};
use crate::model::*;
use crate::presets;
use crate::theme;
use crate::util::*;
use eframe::egui::{
    self, pos2, vec2, Align, Align2, Color32, CornerRadius, CursorIcon, DragValue, Frame, Id, Label,
    Layout, Margin, Rect, Response, ScrollArea, Sense, Stroke, StrokeKind, TextEdit, Ui,
};
use std::path::Path;

const OPT_LABEL_W: f32 = 84.0;
const OPT_LABEL_GAP: f32 = 8.0;
const SETTINGS_W: f32 = 720.0;
const OPTIONS_W: f32 = 900.0;

#[derive(Clone, Copy, PartialEq, Eq)]
enum OptAction {
    None,
    Cancel,
    Ok,
    SetDefault,
}

enum PresetAction {
    None,
    Apply(Preset),
    Save,
    Delete,
    Import,
    Export,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SettingsAction {
    None,
    Cancel,
    Save,
    Rehw,
    EditDefaults(Mode),
    OpenConfigDir,
    OpenLogDir,
    FactoryReset,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum BtnKind {
    Primary,
    Normal,
    Soft,
    Danger,
    DangerSoft,
}

pub fn draw_modals(app: &mut FormatFactoryApp, ctx: &egui::Context) {
    app.show_settings_modal(ctx);
    app.show_options_modal(ctx);
    app.show_log_modal(ctx);
    app.show_about_modal(ctx);
    if let Some((msg, err)) = app.archive.show(ctx) {
        app.status = msg;
        app.status_error = err;
    }
    app.show_confirm_modal(ctx);
}

// ───────────────────────────── 通用绘制小工具 ─────────────────────────────

pub(crate) fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let m = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgb(m(a.r(), b.r()), m(a.g(), b.g()), m(a.b(), b.b()))
}

pub(crate) fn text_width(ui: &Ui, text: &str, font: egui::FontId) -> f32 {
    ui.ctx()
        .fonts_mut(|f| f.layout_no_wrap(text.to_string(), font, Color32::WHITE).size().x)
}

/// 弹窗外壳：白底 + 1px 浅描边 + 8px 圆角 + 轻阴影（Fluent 的弹窗层级），零外边距。
pub(crate) fn dialog_frame() -> Frame {
    let mist = theme::is_mist();
    Frame::new()
        .fill(theme::surface())
        .stroke(Stroke::new(
            if mist { 1.25 } else { 1.0 },
            if mist { theme::accent_edge() } else { theme::border() },
        ))
        .corner_radius(CornerRadius::same(theme::r_win()))
        .inner_margin(Margin::same(0))
        .shadow(egui::epaint::Shadow {
            offset: [0, if mist { 14 } else { 10 }],
            blur: if mist { 42 } else { 30 },
            spread: 0,
            color: Color32::from_black_alpha(if mist { 52 } else { 38 }),
        })
}

/// 弹窗标题：粗体标题（可选右侧蓝色小徽标），不再用旧版蓝色条。
pub(crate) fn dialog_header(ui: &mut Ui, width: f32, title: &str, badge: Option<&str>) {
    Frame::new()
        .fill(theme::surface())
        .inner_margin(Margin { left: 18, right: 18, top: 14, bottom: 8 })
        .show(ui, |ui| {
            ui.set_width(width - 2.0 - 36.0);
            ui.horizontal(|ui| {
                ui.label(theme::rich(title, theme::bold(15.5), theme::text()));
                if let Some(b) = badge {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(theme::rich(b, theme::medium(10.8), theme::accent()));
                    });
                }
            });
        });
}

/// 弹窗内容区：左右 16 内边距。
pub(crate) fn modal_body<R>(ui: &mut Ui, width: f32, pad_v: i8, add: impl FnOnce(&mut Ui) -> R) -> R {
    Frame::new()
        .fill(theme::white())
        .inner_margin(Margin::symmetric(16, pad_v))
        .show(ui, |ui| {
            ui.set_width(width - 2.0 - 32.0);
            add(ui)
        })
        .inner
}

/// 弹窗底栏：顶部 1px 分隔线 + 淡蓝灰底。
pub(crate) fn modal_footer(ui: &mut Ui, width: f32, add: impl FnOnce(&mut Ui)) {
    hairline(ui);
    Frame::new()
        .fill(theme::surface_2())
        .inner_margin(Margin::symmetric(16, 9))
        .show(ui, |ui| {
            ui.set_width(width - 2.0 - 32.0);
            add(ui)
        });
}

fn hairline(ui: &mut Ui) {
    let w = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(vec2(w, 1.0), Sense::hover());
    ui.painter().rect_filled(rect, CornerRadius::ZERO, theme::border());
}

/// 自绘按钮：悬停轻浮 + 靛蓝光晕 + 柔和投影，按下回弹微缩，点击扩散波纹（和主窗口按钮同一套手感）。
pub(crate) fn dialog_btn(ui: &mut Ui, text: &str, kind: BtnKind, enabled: bool, width: f32) -> Response {
    let h = 30.0;
    let (rect, resp) = ui.allocate_exact_size(
        vec2(width, h),
        if enabled { Sense::click() } else { Sense::hover() },
    );
    let hovered = enabled && resp.hovered();
    let th = if enabled { ui.ctx().animate_bool_with_time(resp.id.with("h"), hovered, 0.12) } else { 0.0 };
    let pressed = enabled && resp.is_pointer_button_down_on();
    let tp = if enabled { ui.ctx().animate_bool_with_time(resp.id.with("p"), pressed, 0.055) } else { 0.0 };

    let (base, hov, press, fg) = match kind {
        BtnKind::Primary => (theme::ink(), theme::ink_hover(), theme::ink_press(), theme::on_ink()),
        BtnKind::Danger => (
            theme::danger_btn(),
            theme::danger_btn_hover(),
            theme::danger_btn_press(),
            theme::on_danger(),
        ),
        BtnKind::DangerSoft => (
            theme::danger_soft(),
            theme::mix(theme::danger_soft(), theme::danger(), 0.08),
            theme::mix(theme::danger_soft(), theme::danger(), 0.16),
            theme::danger(),
        ),
        BtnKind::Soft => (
            theme::accent_soft(),
            theme::mix(theme::accent_soft(), theme::accent_soft_hover(), th),
            theme::mix(theme::accent_soft_hover(), theme::accent_edge(), 0.5),
            theme::accent_press(),
        ),
        BtnKind::Normal => (theme::btn_face(), theme::accent_soft_hover(), theme::accent_soft_hover(), theme::text()),
    };
    let bg = if !enabled {
        theme::disabled_bg()
    } else if pressed {
        press
    } else {
        mix(base, hov, th)
    };
    let fg = if enabled {
        if kind == BtnKind::Normal { mix(theme::text(), theme::accent_press(), th) } else { fg }
    } else {
        theme::disabled_fg()
    };
    let outline = if !enabled {
        theme::disabled_bg()
    } else if pressed {
        bg
    } else if kind == BtnKind::Normal {
        mix(theme::border(), theme::accent(), th.max(tp))
    } else if kind == BtnKind::Soft {
        mix(theme::accent_edge(), theme::accent(), th.max(tp) * 0.8)
    } else if kind == BtnKind::DangerSoft {
        mix(theme::danger_edge(), theme::danger(), th.max(tp) * 0.75)
    } else {
        bg
    };
    let glow_col = match kind {
        BtnKind::Danger | BtnKind::DangerSoft => theme::danger(),
        BtnKind::Primary => theme::accent_hover(),
        _ => theme::accent(),
    };

    let lift = -1.8 * th * (1.0 - tp) + 0.9 * tp;
    let scale = 1.0 - 0.055 * tp;
    let anim = Rect::from_center_size(rect.center() + vec2(0.0, lift), rect.size() * scale);
    let p = ui.painter();
    let rc = theme::r_ctrl();
    let label_font = theme::regular(12.0);
    let fitted = theme::ellipsize(ui, text, &label_font, (width - 12.0).max(12.0));
    let was_trunc = fitted != text;
    let r = Rect::from_min_size(anim.min, vec2(anim.width() - 1.0, anim.height() - 1.0));
    if enabled {
        theme::glow(p, r, rc, glow_col, th * (1.0 - 0.55 * tp) * 0.95);
    }
    let sh = if enabled { th * (1.0 - tp) } else { 0.0 };
    if sh > 0.02 {
        p.rect_filled(
            Rect::from_min_size(r.min + vec2(0.0, 2.6), r.size()).expand2(vec2(0.0, 1.2)),
            CornerRadius::same(rc + 1),
            Color32::from_black_alpha((22.0 * sh).round() as u8),
        );
    }
    p.rect_filled(r, CornerRadius::same(rc), bg);
    p.rect_stroke(
        r,
        CornerRadius::same(rc),
        Stroke::new(1.0 + 0.3 * th, outline),
        StrokeKind::Inside,
    );
    p.text(r.center(), Align2::CENTER_CENTER, &fitted, label_font, fg);
    let resp = if enabled {
        let pulse_col = match kind {
            BtnKind::Primary => theme::accent_hover(),
            _ => glow_col,
        };
        theme::click_pulse(ui, resp.id, r, resp.clicked(), pulse_col);
        resp.on_hover_cursor(CursorIcon::PointingHand)
    } else {
        resp
    };
    if was_trunc {
        resp.on_hover_text(text)
    } else {
        resp
    }
}

fn primary_btn(ui: &mut Ui, text: &str) -> Response {
    dialog_btn(ui, text, BtnKind::Primary, true, 88.0)
}

fn secondary_btn(ui: &mut Ui, text: &str) -> Response {
    dialog_btn(ui, text, BtnKind::Normal, true, 76.0)
}

fn soft_btn(ui: &mut Ui, text: &str) -> Response {
    dialog_btn(ui, text, BtnKind::Soft, true, 88.0)
}

fn danger_btn(ui: &mut Ui, text: &str) -> Response {
    dialog_btn(ui, text, BtnKind::Danger, true, 96.0)
}

/// 单选芯片：圆点 + 文字。悬停淡靛底 + 光晕上浮；选中时浅靛底 + 靛蓝加粗描边 + 圆点弹性放大 + 文字加粗。
fn radio_chip(ui: &mut Ui, id_key: &str, selected: bool, text: &str, enabled: bool, tip: &str) -> Response {
    let _ = id_key;
    let font = theme::medium(12.0);
    let tw = text_width(ui, text, font.clone());
    let w = tw + 28.0;
    let (rect, resp) = ui.allocate_exact_size(
        vec2(w, 25.0),
        if enabled { Sense::click() } else { Sense::hover() },
    );
    let hovered = enabled && resp.hovered();
    let th = if enabled { ui.ctx().animate_bool_with_time(resp.id.with("h"), hovered, 0.12) } else { 0.0 };
    let ts = ui.ctx().animate_bool_with_time(resp.id.with("s"), selected, 0.22);
    let tp = if enabled {
        ui.ctx().animate_bool_with_time(resp.id.with("p"), resp.is_pointer_button_down_on(), 0.055)
    } else {
        0.0
    };
    let pop = theme::pop(ts);
    let lift = -1.2 * th * (1.0 - tp) + 0.6 * tp - 0.4 * pop;
    let scale = 1.0 + 0.022 * pop - 0.055 * tp;
    let anim = Rect::from_center_size(rect.center() + vec2(0.0, lift), rect.size() * scale);
    let p = ui.painter();
    let r = Rect::from_min_size(anim.min, vec2(anim.width() - 1.0, anim.height() - 1.0));
    if enabled {
        theme::glow(p, r, 6, theme::accent(), (0.26 * th * (1.0 - ts) + 0.85 * ts) * (1.0 - 0.45 * tp));
    }
    let fill = if !enabled {
        theme::surface()
    } else {
        theme::mix(theme::mix(theme::surface(), theme::accent_soft(), 0.92 * th), theme::accent_soft_hover(), ts)
    };
    let edge = if !enabled {
        theme::mix(theme::surface(), theme::border(), 0.55)
    } else {
        theme::mix(theme::mix(theme::surface(), theme::accent_edge(), th), theme::accent(), ts)
    };
    let chip_r = if theme::is_mist() { 12 } else { 6 };
    p.rect_filled(r, CornerRadius::same(chip_r), fill);
    p.rect_stroke(
        r,
        CornerRadius::same(chip_r),
        Stroke::new(1.0 + 0.55 * ts, edge),
        StrokeKind::Inside,
    );
    let c = pos2(r.left() + 10.0, r.center().y);
    let ring = if !enabled {
        theme::border_strong()
    } else {
        theme::mix(theme::mix(theme::text_3(), theme::accent_hover(), th), theme::accent(), ts)
    };
    p.circle_stroke(c, 5.4, Stroke::new(1.4 + 0.45 * ts, ring));
    if ts > 0.02 {
        let dot_r = 3.0 * (0.55 + 0.45 * ts) + 0.9 * pop;
        p.circle_filled(c, dot_r + 1.0, theme::accent_soft());
        p.circle_filled(c, dot_r, theme::accent());
    }
    let col = if !enabled {
        theme::text_gray()
    } else {
        theme::mix(theme::text(), theme::accent_press(), ts)
    };
    let fnt = if ts > 0.35 { theme::medium(12.0) } else { theme::regular(12.0) };
    p.text(
        pos2(r.left() + 21.0 + 1.0 * th, r.center().y),
        Align2::LEFT_CENTER,
        text,
        fnt,
        col,
    );
    if enabled {
        theme::click_pulse(ui, resp.id, r, resp.clicked(), theme::accent());
    }
    if !enabled {
        if !tip.is_empty() {
            return resp.on_hover_text(tip);
        }
        return resp;
    }
    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    if tip.is_empty() {
        resp
    } else {
        resp.on_hover_text(tip)
    }
}

/// 快捷芯片（并行数 / 分辨率 / 帧率预设）：悬停上浮光晕；选中变为实心靛蓝 + 白字 + 弹性放大。
fn chip_btn(ui: &mut Ui, text: &str, active: bool, enabled: bool) -> Response {
    let font = theme::regular(11.5);
    let tw = text_width(ui, text, font.clone());
    let w = (tw + 18.0).max(40.0);
    let (rect, resp) = ui.allocate_exact_size(
        vec2(w, 25.0),
        if enabled { Sense::click() } else { Sense::hover() },
    );
    let hovered = enabled && resp.hovered();
    let th = if enabled { ui.ctx().animate_bool_with_time(resp.id.with("h"), hovered, 0.12) } else { 0.0 };
    let ts = ui.ctx().animate_bool_with_time(resp.id.with("a"), active, 0.22);
    let tp = if enabled {
        ui.ctx().animate_bool_with_time(resp.id.with("p"), resp.is_pointer_button_down_on(), 0.055)
    } else {
        0.0
    };
    let pop = theme::pop(ts);
    let lift = -1.3 * th * (1.0 - tp) + 0.6 * tp - 0.4 * pop;
    let scale = 1.0 + 0.03 * pop - 0.06 * tp;
    let anim = Rect::from_center_size(rect.center() + vec2(0.0, lift), rect.size() * scale);
    let p = ui.painter();
    let r = Rect::from_min_size(anim.min, vec2(anim.width() - 1.0, anim.height() - 1.0));
    if enabled {
        theme::glow(p, r, theme::r_ctrl(), theme::accent(), (0.28 * th * (1.0 - ts) + 0.9 * ts) * (1.0 - 0.45 * tp));
    }
    let (bg, fg, outline) = if !enabled {
        (theme::disabled_bg(), theme::disabled_fg(), theme::disabled_bg())
    } else {
        let hover_bg = theme::mix(theme::btn_face(), theme::accent_soft(), th);
        let bg = theme::mix(hover_bg, theme::accent(), ts);
        let fg = theme::mix(theme::mix(theme::text(), theme::accent_press(), th), theme::on_accent(), ts);
        let edge = theme::mix(theme::mix(theme::border(), theme::accent(), th), theme::accent_press(), ts);
        (bg, fg, edge)
    };
    if enabled && ts * (1.0 - tp) > 0.02 {
        p.rect_filled(
            Rect::from_min_size(r.min + vec2(0.0, 2.2), r.size()).expand2(vec2(0.0, 1.0)),
            CornerRadius::same(theme::r_ctrl() + 1),
            Color32::from_black_alpha((24.0 * ts * (1.0 - tp)).round() as u8),
        );
    }
    p.rect_filled(r, CornerRadius::same(theme::r_ctrl()), bg);
    p.rect_stroke(
        r,
        CornerRadius::same(theme::r_ctrl()),
        Stroke::new(1.0 + 0.45 * ts, outline),
        StrokeKind::Inside,
    );
    let fnt = if ts > 0.35 { theme::medium(11.5) } else { font };
    p.text(r.center(), Align2::CENTER_CENTER, text, fnt, fg);
    if enabled {
        theme::click_pulse(ui, resp.id, r, resp.clicked(), theme::accent());
        resp.on_hover_cursor(CursorIcon::PointingHand)
    } else {
        resp
    }
}

/// 自绘复选框：悬停靛蓝光晕；选中时靛蓝底 + 光晕 + 白色对勾逐笔画出（两段线随动画生长），按下微缩回弹。
pub(crate) fn check_box(ui: &mut Ui, checked: &mut bool, text: &str) -> Response {
    let font = theme::regular(12.0);
    let tw = text_width(ui, text, font.clone());
    let w = 16.0 + 8.0 + tw;
    let (rect, mut resp) = ui.allocate_exact_size(vec2(w, 26.0), Sense::click());
    let hovered = resp.hovered();
    let th = ui.ctx().animate_bool_with_time(resp.id.with("h"), hovered, 0.12);
    let tc = ui.ctx().animate_bool_with_time(resp.id.with("c"), *checked, 0.22);
    let tp = ui.ctx().animate_bool_with_time(resp.id.with("p"), resp.is_pointer_button_down_on(), 0.055);
    let pop = theme::pop(tc);
    let clicked = resp.clicked();
    if clicked {
        *checked = !*checked;
        resp.mark_changed();
    }
    let p = ui.painter();
    let c = pos2(rect.left() + 8.5 + 1.2 * th, rect.center().y);
    let bs = 16.0 * (1.0 + 0.08 * pop - 0.12 * tp);
    let br = Rect::from_center_size(c, vec2(bs, bs));
    theme::glow(p, br, 4, theme::accent(), (0.26 * th * (1.0 - tc) + 0.95 * tc) * (1.0 - 0.4 * tp));
    let bg = theme::mix(theme::mix(theme::surface(), theme::accent_soft(), th), theme::accent(), tc);
    let edge = theme::mix(theme::mix(theme::border_strong(), theme::accent(), th), theme::accent_press(), tc);
    p.rect_filled(br, CornerRadius::same(4), bg);
    p.rect_stroke(br, CornerRadius::same(4), Stroke::new(1.0 + 0.35 * tc, edge), StrokeKind::Inside);
    if tc > 0.02 {
        let white = theme::tint(theme::on_accent(), (255.0 * tc.clamp(0.0, 1.0)).round() as u8);
        theme::check_mark(p, c, 15.0, white, tc);
    }
    p.text(
        pos2(rect.left() + 24.0 + 1.4 * th, rect.center().y),
        Align2::LEFT_CENTER,
        text,
        font,
        theme::mix(theme::text(), theme::accent_press(), tc),
    );
    theme::click_pulse(ui, resp.id, rect, clicked, theme::accent());
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

/// 选项行：左侧固定宽标签列 + 右侧控件区。
fn opt_row<R>(ui: &mut Ui, label: &str, add: impl FnOnce(&mut Ui) -> R) -> R {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = OPT_LABEL_GAP;
        ui.add_sized(
            [OPT_LABEL_W, 24.0],
            Label::new(theme::rich(label, theme::regular(12.0), theme::text())),
        );
        add(ui)
    })
    .inner
}

/// 与控件列左对齐的一行辅助内容（提示文字 / 小按钮等）。
fn indented<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        ui.add_space(OPT_LABEL_W + OPT_LABEL_GAP - 2.0);
        add(ui)
    })
    .inner
}

/// 顶部信息条：左侧来源说明（过长省略，悬停看全），右侧模式徽标。
/// 纯自绘固定 26px 高，避免嵌套布局在 Modal 里被撑高。
pub(crate) fn info_strip(ui: &mut Ui, left: &str, right: &str) {
    let w = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(vec2(w, 24.0), Sense::hover());
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(8), theme::card_bg());
    p.rect_stroke(rect, CornerRadius::same(8), Stroke::new(1.0, theme::card_border()), StrokeKind::Inside);
    let rfont = theme::medium(10.6);
    let rw = if right.is_empty() { 0.0 } else { text_width(ui, right, rfont.clone()) + 10.0 };
    if !right.is_empty() {
        p.text(
            pos2(rect.right() - 11.0, rect.center().y),
            Align2::RIGHT_CENTER,
            right,
            rfont,
            theme::accent(),
        );
    }
    let budget = (rect.width() - rw - 24.0).max(40.0);
    let mut used = 0.0f32;
    let mut out = String::new();
    let chars: Vec<char> = left.chars().collect();
    for (i, ch) in chars.iter().enumerate() {
        let cw = if ch.is_ascii() { 5.9 } else { 11.0 };
        if used + cw > budget && i + 1 < chars.len() {
            out.push('…');
            break;
        }
        out.push(*ch);
        used += cw;
    }
    p.text(
        pos2(rect.left() + 11.0, rect.center().y),
        Align2::LEFT_CENTER,
        &out,
        theme::regular(10.8),
        theme::text_dim(),
    );
    if out != left {
        let _ = resp.on_hover_text(left);
    }
}

/// 说明 / 警告框：仅在有内容时出现。
pub(crate) fn note_box(ui: &mut Ui, lines: &[(String, Color32)]) {
    if lines.is_empty() {
        return;
    }
    ui.add_space(2.0);
    let w = ui.available_width();
    Frame::new()
        .fill(theme::surface_2())
        .stroke(Stroke::new(1.0, theme::divider()))
        .corner_radius(CornerRadius::same(6))
        .inner_margin(Margin::symmetric(8, 4))
        .show(ui, |ui| {
            ui.set_width(w - 18.0);
            ui.spacing_mut().item_spacing.y = 2.0;
            for (t, c) in lines {
                ui.add(Label::new(theme::rich(t, theme::regular(11.0), *c)).wrap());
            }
        });
}

/// 错误框（校验失败 / 保存失败），红底红字。
pub(crate) fn error_box(ui: &mut Ui, msg: &str) {
    let w = ui.available_width();
    Frame::new()
        .fill(theme::danger_soft())
        .stroke(Stroke::new(1.0, theme::danger_edge()))
        .corner_radius(CornerRadius::same(6))
        .inner_margin(Margin::symmetric(8, 5))
        .show(ui, |ui| {
            ui.set_width(w - 18.0);
            ui.add(Label::new(theme::rich(msg, theme::regular(11.5), theme::red())).wrap());
        });
}

/// 分组小标题：靛蓝短竖条 + 深色粗体字（蓝色只做记号，不整段染蓝）。
pub(crate) fn group_heading(ui: &mut Ui, text: &str) {
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(vec2(3.0, 12.0), Sense::hover());
        ui.painter().rect_filled(rect, CornerRadius::same(1), theme::accent());
        ui.label(theme::rich(text, theme::bold(12.5), theme::text()));
    });
}

/// 设置页的主题预览卡片：卡片本身用目标配色绘制迷你界面，悬停上浮发光、选中描边+对勾徽标+弹性回弹。
fn theme_card(ui: &mut Ui, t: theme::AppTheme, selected: bool, width: f32, height: f32) -> Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(width, height), Sense::click());
    let ctx = ui.ctx().clone();
    let hovered = resp.hovered();
    let th = ctx.animate_bool_with_time(resp.id.with("h"), hovered, 0.14);
    let pressed = resp.is_pointer_button_down_on();
    let tp = ctx.animate_bool_with_time(resp.id.with("p"), pressed, 0.055);
    let ts = ctx.animate_bool_with_time(resp.id.with("s"), selected, 0.20);
    let pop = theme::pop(ts);
    let lift = -2.4 * th * (1.0 - tp) + 1.2 * tp - 1.3 * pop;
    let scale = 1.0 + 0.018 * th * (1.0 - tp) - 0.035 * tp + 0.022 * pop;
    let anim = Rect::from_center_size(rect.center() + vec2(0.0, lift), rect.size() * scale);
    let pal = t.palette();
    let active_accent = theme::accent();
    let p = ui.painter();

    // 迷你界面预览：直接预览目标主题的实际观感；松雾青画成它独有的「深松顶栏 + 青雾圆角卡片」。
    let card_r = if t == theme::AppTheme::Mist { 13 } else { 10 };
    theme::glow(p, anim, card_r, pal.accent, 0.18 * th * (1.0 - tp) + 0.55 * ts);
    let shadow = (0.7 * th + ts) * (1.0 - 0.45 * tp);
    if shadow > 0.02 {
        p.rect_filled(
            anim.translate(vec2(0.0, 2.6)).expand2(vec2(0.0, 0.8)),
            CornerRadius::same(card_r),
            Color32::from_black_alpha((30.0 * shadow).round() as u8),
        );
    }
    p.rect_filled(anim, CornerRadius::same(card_r), pal.bg);
    let edge = if selected { pal.accent } else { theme::mix(pal.border, pal.accent, 0.75 * th) };
    p.rect_stroke(
        anim,
        CornerRadius::same(card_r),
        Stroke::new(1.0 + 0.95 * ts, edge),
        StrokeKind::Inside,
    );

    let pv = Rect::from_min_size(anim.min + vec2(8.0, 8.0), vec2(anim.width() - 16.0, 42.0));
    let pv_r = if t == theme::AppTheme::Mist { 7 } else { 6 };
    p.rect_filled(pv, CornerRadius::same(pv_r), if t == theme::AppTheme::Mist { pal.bg } else { pal.surface });
    p.rect_stroke(pv, CornerRadius::same(pv_r), Stroke::new(1.0, pal.border), StrokeKind::Inside);
    if t == theme::AppTheme::Mist {
        // 深松绿顶栏
        let band = Rect::from_min_size(pv.min + vec2(1.0, 1.0), vec2(pv.width() - 2.0, 11.0));
        p.rect_filled(band, CornerRadius::same(5), pal.ink);
        p.circle_filled(pos2(band.left() + 7.0, band.center().y), 2.4, pal.accent_hover);
        for i in 0..3 {
            let c = if i == 2 { pal.accent_hover } else { theme::mix(pal.ink, pal.surface, 0.55) };
            p.circle_filled(pos2(band.right() - 7.0 - i as f32 * 6.5, band.center().y), 1.7, c);
        }
        // 青雾圆团 + 雾线
        p.circle_filled(pos2(pv.left() + pv.width() * 0.16, pv.bottom() - 5.0), 12.0, theme::tint(pal.accent, 34));
        p.circle_filled(pos2(pv.right() - pv.width() * 0.12, pv.bottom() - 13.0), 9.0, theme::tint(pal.accent_hover, 40));
        // 悬浮磨砂卡片 + 青色主按钮
        let mc = Rect::from_center_size(pos2(pv.center().x + 2.0, pv.center().y + 6.0), vec2(pv.width() * 0.60, 22.0));
        p.rect_filled(mc.translate(vec2(0.0, 1.6)), CornerRadius::same(7), Color32::from_black_alpha(16));
        p.rect_filled(mc, CornerRadius::same(7), theme::mix(pal.surface, pal.accent_soft, 0.35));
        p.rect_stroke(mc, CornerRadius::same(7), Stroke::new(0.9, pal.accent_edge), StrokeKind::Inside);
        p.rect_filled(Rect::from_min_size(mc.min + vec2(8.0, 5.5), vec2(mc.width() * 0.46, 3.2)), CornerRadius::same(2), pal.ink);
        p.rect_filled(Rect::from_min_size(mc.min + vec2(8.0, 11.0), vec2(mc.width() * 0.62, 2.3)), CornerRadius::same(2), pal.text_2);
        p.rect_filled(Rect::from_min_size(mc.min + vec2(8.0, 14.5), vec2(mc.width() * 0.34, 4.2)), CornerRadius::same(2), pal.accent);
    } else {
        let side_w = (pv.width() * 0.27).max(26.0);
        let side = Rect::from_min_max(pv.min + vec2(1.0, 1.0), pos2(pv.left() + side_w, pv.bottom() - 1.0));
        p.rect_filled(side, CornerRadius::same(4), pal.surface_2);
        p.line_segment(
            [pos2(side.right(), side.top() + 1.0), pos2(side.right(), side.bottom() - 1.0)],
            Stroke::new(1.0, pal.divider),
        );
        let sx = side.left() + 6.0;
        let sw = (side.width() - 12.0).max(6.0);
        p.rect_filled(Rect::from_min_size(pos2(sx, side.top() + 8.5), vec2(sw * 0.58, 3.2)), CornerRadius::same(2), pal.accent);
        p.rect_filled(Rect::from_min_size(pos2(sx, side.top() + 15.0), vec2(sw * 0.72, 2.6)), CornerRadius::same(2), pal.text_3);
        p.rect_filled(Rect::from_min_size(pos2(sx, side.top() + 21.0), vec2(sw * 0.46, 2.6)), CornerRadius::same(2), pal.text_3);

        let cx0 = side.right() + 7.0;
        let cw = (pv.right() - 7.0 - cx0).max(20.0);
        p.rect_filled(Rect::from_min_size(pos2(cx0, pv.top() + 8.0), vec2(cw * 0.42, 4.0)), CornerRadius::same(2), pal.ink);
        p.rect_filled(Rect::from_min_size(pos2(cx0, pv.top() + 15.5), vec2(cw * 0.68, 2.8)), CornerRadius::same(2), pal.text_3);
        p.rect_filled(Rect::from_min_size(pos2(cx0, pv.top() + 20.5), vec2(cw * 0.54, 2.8)), CornerRadius::same(2), pal.text_3);
        let by = pv.bottom() - 12.0;
        p.rect_filled(Rect::from_min_size(pos2(cx0, by), vec2(cw * 0.30, 6.0)), CornerRadius::same(3), pal.btn_face);
        p.rect_stroke(
            Rect::from_min_size(pos2(cx0, by), vec2(cw * 0.30, 6.0)),
            CornerRadius::same(3),
            Stroke::new(0.8, pal.border),
            StrokeKind::Inside,
        );
        p.rect_filled(Rect::from_min_size(pos2(cx0 + cw * 0.36, by), vec2(cw * 0.36, 6.0)), CornerRadius::same(3), pal.accent);
    }

    // 选中时预览右上角弹出对勾徽标
    if ts > 0.02 {
        let bc = pos2(pv.right() - 9.0, pv.top() + 9.0);
        let br = 7.0 * (0.45 + 0.55 * ts) + 1.2 * pop;
        p.circle_filled(bc, br + 1.5, pal.surface);
        p.circle_filled(bc, br, pal.accent);
        let tick = theme::tint(pal.on_accent, (255.0 * ts.clamp(0.0, 1.0)).round() as u8);
        theme::check_mark(p, bc, 11.0, tick, ts);
    }

    // 底部：单选圆点 + 主题名 + 一句话说明
    let label_y = pv.bottom() + 13.0;
    let radio_c = pos2(anim.left() + 15.0, label_y);
    let ring = if selected { pal.accent } else { theme::mix(pal.border_strong, pal.accent, th) };
    p.circle_filled(radio_c, 6.6, if selected { pal.accent } else { pal.surface });
    p.circle_stroke(radio_c, 6.6, Stroke::new(1.2, ring));
    if ts > 0.02 {
        let dot = theme::tint(pal.on_accent, (255.0 * ts.clamp(0.0, 1.0)).round() as u8);
        p.circle_filled(radio_c, 2.8 * (0.45 + 0.55 * ts), dot);
    }
    p.text(pos2(anim.left() + 26.0, label_y), Align2::LEFT_CENTER, t.label(), theme::bold(12.2), pal.text);
    p.text(
        pos2(anim.left() + 26.0, label_y + 13.0),
        Align2::LEFT_CENTER,
        t.subtitle(),
        theme::regular(10.2),
        pal.text_2,
    );
    theme::click_pulse(ui, resp.id, rect, resp.clicked(), active_accent);
    resp
}

/// 设置弹窗取消 / 关闭时的主题回滚。
fn revert_preview_theme(app: &FormatFactoryApp, ctx: &egui::Context) {
    let orig = theme::AppTheme::from_key(&app.config.theme);
    if theme::active_theme() != orig {
        theme::apply_theme(ctx, orig);
        ctx.request_repaint();
    }
}

// ───────────────────────────── 确认框 ─────────────────────────────

impl FormatFactoryApp {
    pub(crate) fn show_confirm_modal(&mut self, ctx: &egui::Context) {
        let Some(cf) = self.confirm.take() else { return };
        let mut choice: Option<bool> = None;
        let w = 440.0f32;
        let resp = egui::Modal::new(Id::new("ff_confirm")).frame(dialog_frame()).show(ctx, |ui| {
            ui.set_width(w - 2.0);
            dialog_header(ui, w, &cf.title, None);
            modal_body(ui, w, 14, |ui| {
                ui.add(Label::new(theme::rich(&cf.body, theme::regular(12.0), theme::text())).wrap());
            });
            modal_footer(ui, w, |ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    let confirm_label = match cf.action {
                        ConfirmAction::Exit => "退出",
                        ConfirmAction::StopAll => "停止转换",
                        ConfirmAction::DeleteSelected => "删除",
                        ConfirmAction::ClearAll => "清空",
                        ConfirmAction::FactoryReset => "恢复出厂设置",
                        ConfirmAction::StartAnyway => "仍然开始",
                    };
                    if dialog_btn(ui, confirm_label, BtnKind::Danger, true, 96.0).clicked() {
                        choice = Some(true);
                    }
                    if secondary_btn(ui, "取消").clicked() {
                        choice = Some(false);
                    }
                });
            });
        });
        match choice {
            Some(true) => self.apply_confirm(ctx, cf.action),
            Some(false) => {}
            None => {
                if !resp.should_close() {
                    self.confirm = Some(cf);
                }
            }
        }
    }

    // ───────────────────────────── 关于 ─────────────────────────────

    pub(crate) fn show_about_modal(&mut self, ctx: &egui::Context) {
        if !self.about_open {
            return;
        }
        let mut close = false;
        let w = 560.0f32;
        let resp = egui::Modal::new(Id::new("ff_about")).frame(dialog_frame()).show(ctx, |ui| {
            ui.set_width(w - 2.0);
            dialog_header(ui, w, "关于本程序", None);
            modal_body(ui, w, 12, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 10.0;
                    let (chip, _) = ui.allocate_exact_size(vec2(36.0, 36.0), Sense::hover());
                    ui.painter().rect_filled(chip, CornerRadius::same(8), theme::ink());
                    ui.painter().text(chip.center(), Align2::CENTER_CENTER, "FF", theme::logo(13.5), theme::on_ink());
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 2.0;
                        ui.horizontal(|ui| {
                            ui.label(theme::rich("格式工厂 · Rust 版", theme::bold(16.5), theme::text()));
                            Frame::new()
                                .fill(theme::surface_2())
                                .stroke(Stroke::new(1.0, theme::border()))
                                .corner_radius(CornerRadius::same(8))
                                .inner_margin(Margin::symmetric(7, 1))
                                .show(ui, |ui| {
                                    ui.label(theme::rich("版本 1.0", theme::medium(10.3), theme::text_2()));
                                });
                        });
                        ui.label(theme::rich(
                            "本地音视频 / 图片批量转换工具 · 原生 Rust + egui 实现",
                            theme::regular(11.3),
                            theme::text_2(),
                        ));
                    });
                });
                ui.add_space(6.0);
                Frame::new()
                    .fill(theme::surface_2())
                    .stroke(Stroke::new(1.0, theme::divider()))
                    .corner_radius(CornerRadius::same(6))
                    .inner_margin(Margin::symmetric(12, 9))
                    .show(ui, |ui| {
                        ui.set_width(w - 2.0 - 32.0 - 24.0);
                        ui.spacing_mut().item_spacing.y = 5.0;
                        for line in [
                            "视频：MP4 / MKV / MOV / AVI / WebM / FLV / GIF 动图，H.264 / H.265 / AV1，自动检测 NVENC / AMF / QSV / MF 并回退 CPU",
                            "画面：变速、旋转翻转、裁切、HDR 转 SDR、批量缩放；V 3 秒试转预览 + 开始前预检",
                            "音频：MP3 / AAC / FLAC / WAV / OGG / WMA 提取与批量转换，截取、无损切割、响度标准化、淡入淡出、多音轨分别导出",
                            "图片：JPG / PNG / WebP / BMP / TIFF 批量缩放、压画质、旋转翻转、320px 缩略图",
                            "字幕：保留软字幕、烧录（字体/字号/位置/描边/时间偏移），并可把视频内的字幕轨提取为 SRT",
                            "队列：多任务并行、暂停/继续、重试、复制、上下移、搜索筛选、退出自动保存恢复、重名策略与命名模板",
                            "配置：常用预设保存/导入导出、默认视频参数、输出目录、并行数、完成后动作、窗口尺寸自动保存",
                            "快捷键：Ctrl+O 添加文件 · Ctrl+A 全选 · Delete 删除所选 · Esc 取消选择 · Enter 开始转换",
                        ] {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 8.0;
                                let (dot, _) = ui.allocate_exact_size(vec2(8.0, 16.0), Sense::hover());
                                ui.painter().circle_filled(pos2(dot.center().x, dot.center().y), 2.2, theme::accent());
                                ui.add(Label::new(theme::rich(line, theme::regular(11.8), theme::text_2())).wrap());
                            });
                        }
                    });
                ui.add_space(8.0);
                ui.add(
                    Label::new(theme::rich(
                        "逻辑依据原版程序的字节码备份还原；仅调用本机 ffmpeg / ffprobe，不联网、不收费。",
                        theme::regular(11.0),
                        theme::text_3(),
                    ))
                    .wrap(),
                );
            });
            modal_footer(ui, w, |ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if primary_btn(ui, "关闭").clicked() {
                        close = true;
                    }
                });
            });
        });
        if close || resp.should_close() {
            self.about_open = false;
        }
    }

    // ───────────────────────────── 任务日志 ─────────────────────────────

    pub(crate) fn show_log_modal(&mut self, ctx: &egui::Context) {
        let Some(uid) = self.log_uid else { return };
        let info = self.tasks.iter().find(|t| t.uid == uid).map(|t| {
            (
                t.name(),
                t.src.clone(),
                t.dst.clone(),
                t.state,
                t.error.clone(),
                t.log.clone(),
                t.out_size,
            )
        });
        let Some((name, src, dst, state, error, lines, out_size)) = info else {
            self.log_uid = None;
            return;
        };
        let all_text = lines.join("\n");
        let mut do_copy = false;
        let mut do_close = false;
        let mut open_dir = false;
        let w = 780.0f32;
        let log_max_h = (ctx.content_rect().height() - 300.0).clamp(200.0, 440.0);
        let resp = egui::Modal::new(Id::new("ff_log_modal")).frame(dialog_frame()).show(ctx, |ui| {
            ui.set_width(w - 2.0);
            dialog_header(ui, w, "任务日志", None);
            modal_body(ui, w, 8, |ui| {
                ui.horizontal(|ui| {
                    ui.add(Label::new(theme::rich(&name, theme::bold(14.5), theme::text())).truncate())
                        .on_hover_text(&name);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let (bg, fg) = match state {
                            TaskState::Done => (theme::success_soft(), theme::success()),
                            TaskState::Failed => (theme::danger_soft(), theme::danger()),
                            TaskState::Running => (theme::accent_soft(), theme::accent_press()),
                            TaskState::Probing => (theme::warn_soft(), theme::warn()),
                            _ => (theme::surface_2(), theme::text_2()),
                        };
                        Frame::new()
                            .fill(bg)
                            .corner_radius(CornerRadius::same(9))
                            .inner_margin(Margin::symmetric(8, 2))
                            .show(ui, |ui| {
                                ui.label(theme::rich(state.label(), theme::medium(10.8), fg));
                            });
                    });
                });
                ui.add(
                    Label::new(theme::rich(
                        format!("源：{}", src.to_string_lossy()),
                        theme::regular(11.0),
                        theme::text_dim(),
                    ))
                    .truncate(),
                )
                .on_hover_text(src.to_string_lossy().to_string());
                ui.add(
                    Label::new(theme::rich(
                        format!("输出：{}（{}）", dst.to_string_lossy(), fmt_size(out_size)),
                        theme::regular(11.0),
                        theme::text_dim(),
                    ))
                    .truncate(),
                )
                .on_hover_text(dst.to_string_lossy().to_string());
                if !error.is_empty() {
                    ui.add(
                        Label::new(theme::rich(format!("错误：{error}"), theme::regular(11.5), theme::red())).wrap(),
                    );
                }
                ui.add_space(6.0);
                let inner_w = ui.available_width();
                Frame::new()
                    .fill(theme::surface_2())
                    .stroke(Stroke::new(1.0, theme::divider()))
                    .corner_radius(CornerRadius::same(6))
                    .inner_margin(Margin::symmetric(8, 6))
                    .show(ui, |ui| {
                        ui.set_width(inner_w - 18.0);
                        ui.style_mut().interaction.selectable_labels = true;
                        ScrollArea::vertical()
                            .id_salt("ff_log_scroll")
                            .max_height(log_max_h)
                            .auto_shrink([false, false])
                            .stick_to_bottom(true)
                            .show(ui, |ui| {
                                if lines.is_empty() {
                                    ui.label(theme::rich(
                                        "暂无日志（任务还没开始或刚加入队列）",
                                        theme::mono(11.3),
                                        theme::text_gray(),
                                    ));
                                }
                                for line in &lines {
                                    let color = if line.contains("[ERROR]") {
                                        theme::red()
                                    } else if line.contains("[WARN]") {
                                        theme::orange()
                                    } else if line.contains("[FFMPEG]") {
                                        theme::text_2()
                                    } else {
                                        theme::text()
                                    };
                                    ui.add(Label::new(theme::rich(line, theme::mono(11.3), color)).wrap());
                                }
                            });
                    });
            });
            modal_footer(ui, w, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    if secondary_btn(ui, "复制全部").clicked() {
                        do_copy = true;
                    }
                    if dialog_btn(ui, "打开日志目录", BtnKind::Normal, true, 92.0).clicked() {
                        open_dir = true;
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if primary_btn(ui, "关闭").clicked() {
                            do_close = true;
                        }
                    });
                });
            });
        });
        if do_copy {
            ctx.copy_text(all_text);
            self.set_status("已复制日志内容到剪贴板", false);
        }
        if open_dir {
            self.open_log_dir();
        }
        if do_close || resp.should_close() {
            self.log_uid = None;
        }
    }

    // ───────────────────────────── 输出配置 ─────────────────────────────

    pub(crate) fn show_options_modal(&mut self, ctx: &egui::Context) {
        let Some(mut st) = self.options.take() else { return };
        // 模态框打开期间 poll_messages 不消费 preview_rx，这里主动收取试转结果
        while let Ok(res) = self.preview_rx.try_recv() {
            st.preview_busy = false;
            match res {
                Ok(p) => {
                    st.preview_ok = true;
                    st.preview_status = format!(
                        "试转完成：{}（已保存到「试转预览」文件夹）",
                        p.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default()
                    );
                    st.preview_path = Some(p);
                }
                Err(e) => {
                    st.preview_ok = false;
                    st.preview_status = format!("试转失败：{e}");
                    st.preview_path = None;
                }
            }
        }
        if st.mode == Mode::Video {
            let cont = container_by_key(&st.opts.container);
            if !cont.v_encoders.contains(&st.opts.video_encoder.as_str()) {
                st.opts.video_encoder = cont.v_encoders[0].to_string();
            }
            if st.opts.subtitle_mode == "copy" && !matches!(st.opts.container.as_str(), "mkv" | "webm" | "mp4" | "mov") {
                st.opts.subtitle_mode = "none".into();
            }
        }
        let hw_caps = self.hw_caps.clone();
        let hw_probing = self.hw_probing;
        let hw_error = self.hw_error.clone();
        let mut action = OptAction::None;
        let mut preset_action = PresetAction::None;
        let mut want_preview = false;
        let mut preset_items: Vec<Preset> = presets::builtin_presets()
            .into_iter()
            .filter(|p| p.mode == st.mode)
            .collect();
        let builtin_w = preset_items.len();
        preset_items.extend(self.config.presets.iter().filter(|p| p.mode == st.mode).cloned());
        let user_preset_names: Vec<String> = self.config.presets.iter().map(|p| p.name.clone()).collect();
        let w = OPTIONS_W;
        let preview_extra = if st.preview_status.is_empty() { 0.0 } else { 34.0 };
        let max_scroll = (ctx.content_rect().height() - 318.0 - preview_extra).clamp(170.0, 520.0);
        let subtitle = match &st.target {
            OptionsTarget::Defaults => format!("新建{}任务的默认参数 · 不会改动已有任务", st.mode.label()),
            OptionsTarget::Tasks(ids) if ids.len() > 1 => {
                format!("批量修改选中的 {} 个{}任务 · 不影响默认配置", ids.len(), st.mode.label())
            }
            OptionsTarget::Tasks(_) => "仅修改此任务的输出参数 · 不影响默认配置".to_string(),
        };

        let resp = egui::Modal::new(Id::new("ff_options_modal")).frame(dialog_frame()).show(ctx, |ui| {
            ui.set_width(w - 2.0);
            options_header(ui, w, &st.title, &subtitle, st.mode);
            hairline(ui);
            modal_body(ui, w, 8, |ui| {
                // ── 预设栏：内置 + 自定义，一键套用 / 保存 / 删除 / 导入导出
                Frame::new()
                    .fill(theme::surface_2())
                    .stroke(Stroke::new(1.0, theme::border()))
                    .corner_radius(CornerRadius::same(7))
                    .inner_margin(Margin::symmetric(10, 6))
                    .show(ui, |ui| {
                        let inner_w = ui.available_width();
                        ui.set_width(inner_w);
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 5.0;
                            ui.label(theme::rich("预设", theme::medium(11.2), theme::text_2()));
                            let sel_label = if st.preset_name.trim().is_empty() {
                                "选择预设…".to_string()
                            } else {
                                st.preset_name.clone()
                            };
                            let preset_opts: Vec<SelectOption> = preset_items
                                .iter()
                                .enumerate()
                                .map(|(i, p)| {
                                    let label = if i < builtin_w {
                                        format!("{}（内置）", p.name)
                                    } else {
                                        p.name.clone()
                                    };
                                    let mut o = SelectOption::new(label, st.preset_name == p.name);
                                    if i == builtin_w && builtin_w > 0 {
                                        o = o.divider();
                                    }
                                    o
                                })
                                .collect();
                            if let Some(idx) = select_box(
                                ui,
                                ("ff_preset_combo", st.mode.as_str()),
                                &sel_label,
                                206.0,
                                380.0,
                                &preset_opts,
                            ) {
                                preset_action = PresetAction::Apply(preset_items[idx].clone());
                            }
                            ui.add(
                                TextEdit::singleline(&mut st.preset_save_name)
                                    .desired_width(126.0)
                                    .hint_text("另存为预设名称…"),
                            );
                            if dialog_btn(ui, "保存", BtnKind::Soft, !st.preset_save_name.trim().is_empty(), 46.0)
                                .on_hover_text("把当前配置按右侧名称保存为自定义预设（同名覆盖）")
                                .clicked()
                            {
                                preset_action = PresetAction::Save;
                            }
                            let can_del = user_preset_names.iter().any(|n| n == st.preset_name.trim());
                            if dialog_btn(ui, "删除", BtnKind::DangerSoft, can_del, 46.0)
                                .on_hover_text("删除这个自定义预设")
                                .clicked()
                            {
                                preset_action = PresetAction::Delete;
                            }
                            if dialog_btn(ui, "导入", BtnKind::Normal, true, 46.0)
                                .on_hover_text("从 JSON 文件导入预设")
                                .clicked()
                            {
                                preset_action = PresetAction::Import;
                            }
                            if dialog_btn(ui, "导出", BtnKind::Normal, true, 46.0)
                                .on_hover_text("把自定义预设导出为 JSON 文件")
                                .clicked()
                            {
                                preset_action = PresetAction::Export;
                            }
                        });
                        if !st.preset_msg.is_empty() {
                            ui.add_space(2.0);
                            let col = if st.preset_msg_ok { theme::success() } else { theme::danger() };
                            ui.add(Label::new(theme::rich(&st.preset_msg, theme::regular(10.6), col)).wrap());
                        }
                    });
                ui.add_space(6.0);
                // 默认配置没有来源文件，头部副标题已经说明清楚，不再重复放来源条
                if !matches!(&st.target, OptionsTarget::Defaults) {
                    let (left, right) = match (&st.media, st.mode) {
                        (Some(m), Mode::Video) => (
                            format!("{}  ·  {}", st.source_hint, media_line(m)),
                            format!("{} 音轨 · {} 字幕轨", m.audios().len(), m.subtitles().len()),
                        ),
                        _ => (st.source_hint.clone(), String::new()),
                    };
                    info_strip(ui, &left, &right);
                    ui.add_space(6.0);
                }
                ScrollArea::vertical()
                    .id_salt("ff_opt_scroll")
                    .max_height(max_scroll)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        if !matches!(&st.target, OptionsTarget::Defaults) {
                            if let Some(m) = st.media.clone() {
                                media_info_panel(ui, &m);
                                ui.add_space(6.0);
                            }
                        }
                        match st.mode {
                            Mode::Video => render_video_options(ui, &mut st, &hw_caps, hw_probing, &hw_error),
                            Mode::Audio => render_audio_options(ui, &mut st),
                            Mode::Image => render_image_options(ui, &mut st),
                            Mode::Subtitle => {}
                        }
                    });
                ui.add_space(6.0);
                if !st.preview_status.is_empty() {
                    ui.horizontal(|ui| {
                        if st.preview_busy {
                            ui.add(egui::Spinner::new().size(12.0));
                        }
                        let col = if st.preview_ok { theme::success() } else { theme::danger() };
                        ui.add(Label::new(theme::rich(&st.preview_status, theme::regular(10.8), col)).truncate());
                        if let Some(p) = st.preview_path.clone() {
                            if p.exists() && dialog_btn(ui, "打开预览", BtnKind::Normal, true, 70.0).clicked() {
                                let target = p.parent().map(|x| x.to_path_buf()).unwrap_or(p.clone());
                                open_in_explorer(&target);
                            }
                        }
                    });
                    ui.add_space(4.0);
                }
                output_dir_bar(ui, &mut st.output_dir);
                if !st.error.is_empty() {
                    ui.add_space(6.0);
                    error_box(ui, &st.error);
                }
            });
            modal_footer(ui, w, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    if secondary_btn(ui, "恢复默认")
                        .on_hover_text("把本页选项恢复为程序内置默认值（点「确定」后才生效）")
                        .clicked()
                    {
                        st.opts = EncodeOptions::default();
                        st.audio_fmt = "mp3".into();
                        st.image_fmt = "jpg".into();
                        st.scale_manual = false;
                        st.fps_manual = false;
                        st.error.clear();
                    }
                    if soft_btn(ui, "设为默认")
                        .on_hover_text("把当前设置保存为新建任务的默认参数（不会关闭本窗口）")
                        .clicked()
                    {
                        action = OptAction::SetDefault;
                    }
                    if soft_btn(ui, "试转 3 秒")
                        .on_hover_text("用当前设置试转前 3 秒，验证效果；结果保存到「试转预览」文件夹（仅单个源文件任务可用）")
                        .clicked()
                    {
                        want_preview = true;
                    }
                    ui.add_space(8.0);
                    let summary = options_summary(&st);
                    ui.allocate_ui_with_layout(vec2(310.0, 24.0), Layout::left_to_right(Align::Center), |ui| {
                        ui.add(Label::new(theme::rich(summary, theme::regular(10.5), theme::text_3())).truncate());
                    });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        let ok_label = match st.target {
                            OptionsTarget::Defaults => "保存默认",
                            OptionsTarget::Tasks(_) => "确定",
                        };
                        if primary_btn(ui, ok_label).clicked() {
                            action = OptAction::Ok;
                        }
                        if secondary_btn(ui, "取消").clicked() {
                            action = OptAction::Cancel;
                        }
                    });
                });
            });
        });

        if want_preview {
            self.launch_preview(&mut st);
        }
        let mut keep_open = false;
        match preset_action {
            PresetAction::None => {}
            PresetAction::Apply(p) => {
                st.opts = p.options.clone();
                st.audio_fmt = p.audio_fmt.clone();
                st.image_fmt = p.image_fmt.clone();
                if st.mode == Mode::Video {
                    let (sm, fm) = crate::app::manual_flags(&st.opts);
                    st.scale_manual = sm;
                    st.fps_manual = fm;
                }
                st.preset_name = p.name.clone();
                st.preset_save_name.clear();
                st.preset_msg = format!("已应用预设「{}」，点「确定 / 保存默认」后生效", p.name);
                st.preset_msg_ok = true;
                st.error.clear();
                keep_open = true;
            }
            PresetAction::Save => {
                let name = st.preset_save_name.trim().to_string();
                let preset = Preset {
                    name: name.clone(),
                    mode: st.mode,
                    options: st.opts.clone(),
                    audio_fmt: st.audio_fmt.clone(),
                    image_fmt: st.image_fmt.clone(),
                };
                match self.save_user_preset(&name, preset) {
                    Ok(()) => {
                        st.preset_name = name.clone();
                        st.preset_save_name.clear();
                        st.preset_msg = format!("已保存自定义预设「{name}」");
                        st.preset_msg_ok = true;
                    }
                    Err(e) => {
                        st.preset_msg = e;
                        st.preset_msg_ok = false;
                    }
                }
                keep_open = true;
            }
            PresetAction::Delete => {
                let name = st.preset_name.trim().to_string();
                match self.delete_user_preset(&name) {
                    Ok(()) => {
                        st.preset_name.clear();
                        st.preset_save_name.clear();
                        st.preset_msg = format!("已删除预设「{name}」");
                        st.preset_msg_ok = true;
                    }
                    Err(e) => {
                        st.preset_msg = e;
                        st.preset_msg_ok = false;
                    }
                }
                keep_open = true;
            }
            PresetAction::Import => {
                if let Some(f) = rfd::FileDialog::new()
                    .set_title("导入预设")
                    .add_filter("预设文件", &["json"])
                    .pick_file()
                {
                    match self.import_presets_from(&f) {
                        Ok(n) => {
                            st.preset_msg = format!("已导入 {n} 个预设");
                            st.preset_msg_ok = true;
                        }
                        Err(e) => {
                            st.preset_msg = e;
                            st.preset_msg_ok = false;
                        }
                    }
                }
                keep_open = true;
            }
            PresetAction::Export => {
                let default_name = format!("格式工厂预设_{}.json", st.mode.label());
                if let Some(f) = rfd::FileDialog::new()
                    .set_title("导出预设")
                    .add_filter("JSON", &["json"])
                    .set_file_name(&default_name)
                    .save_file()
                {
                    match self.export_presets_to(&f) {
                        Ok(n) => {
                            st.preset_msg = format!("已导出 {n} 个自定义预设到 {}", f.to_string_lossy());
                            st.preset_msg_ok = true;
                        }
                        Err(e) => {
                            st.preset_msg = e;
                            st.preset_msg_ok = false;
                        }
                    }
                }
                keep_open = true;
            }
        }
        if keep_open {
            if !resp.should_close() {
                self.options = Some(st);
                ctx.request_repaint();
                return;
            }
        }
        match action {
            OptAction::Ok => {
                if st.mode == Mode::Video {
                    let cont = container_by_key(&st.opts.container);
                    if !cont.v_encoders.contains(&st.opts.video_encoder.as_str()) {
                        st.error = "当前视频格式不支持所选编码器，请调整后再确定".into();
                        self.options = Some(st);
                        return;
                    }
                    if st.opts.scale_mode == "custom" && (st.opts.width < 16 || st.opts.height < 16) {
                        st.error = "自定义分辨率宽高不能小于 16 像素".into();
                        self.options = Some(st);
                        return;
                    }
                    if st.opts.fps_mode == "custom" && (st.opts.fps <= 0.0 || st.opts.fps > 240.0) {
                        st.error = "自定义帧率需在 1–240 之间".into();
                        self.options = Some(st);
                        return;
                    }
                }
                let out = st.output_dir.trim().to_string();
                if !out.is_empty() {
                    if let Err(e) = std::fs::create_dir_all(&out) {
                        st.error = format!("输出目录无法创建：{out}（{e}）");
                        self.options = Some(st);
                        return;
                    }
                }
                self.apply_options(st);
            }
            OptAction::Cancel => {
                self.options = None;
            }
            OptAction::SetDefault => {
                self.set_options_as_default(&st);
                self.options = Some(st);
            }
            OptAction::None => {
                if resp.should_close() {
                    self.options = None;
                } else {
                    self.options = Some(st);
                }
            }
        }
    }

    // ───────────────────────────── 设置 ─────────────────────────────

    pub(crate) fn show_settings_modal(&mut self, ctx: &egui::Context) {
        let Some(mut st) = self.settings.take() else { return };
        let hw_caps = self.hw_caps.clone();
        let hw_probing = self.hw_probing;
        let hw_error = self.hw_error.clone();
        let resolved_ffmpeg = self.engine.as_ref().map(|e| e.ffmpeg.to_string_lossy().to_string());
        let paths = self.paths.clone();
        let config_dir = paths.config_dir.to_string_lossy().to_string();
        let log_dir = paths.log_dir.to_string_lossy().to_string();
        let config_file = paths.config_file.to_string_lossy().to_string();
        let backup_file = paths.backup_file().to_string_lossy().to_string();
        let mut action = SettingsAction::None;
        let w = SETTINGS_W;
        // 滚动区高度随窗口自适应：默认 1150×740 时整页无需滚动即可看全
        let settings_max_h = (ctx.content_rect().height() - 160.0).clamp(300.0, 600.0);

        let resp = egui::Modal::new(Id::new("ff_settings_modal")).frame(dialog_frame()).show(ctx, |ui| {
            ui.set_width(w - 2.0);
            settings_header(ui, w);
            modal_body(ui, w, 8, |ui| {
                ScrollArea::vertical()
                    .id_salt("ff_settings_scroll")
                    .max_height(settings_max_h)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                        ui.add_space(1.0);

                        settings_section(ui, "外观主题", "点击卡片即时预览", |ui| {
                            opt_row(ui, "界面配色", |ui| {
                                let gap = 9.0;
                                let card_w = ((ui.available_width() - gap * 2.0) / 3.0).max(150.0);
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = gap;
                                    for t in theme::AppTheme::ALL {
                                        let selected = st.cfg.theme == t.key();
                                        if theme_card(ui, t, selected, card_w, 88.0).clicked() {
                                            st.cfg.theme = t.key().to_string();
                                            theme::apply_theme(ui.ctx(), t);
                                            ui.ctx().request_repaint();
                                        }
                                    }
                                });
                            });
                            indented(ui, |ui| {
                                ui.label(theme::rich(
                                    "点击卡片即时预览；保存设置后生效，取消会恢复原配色。顶栏三色圆点可随时快速切换。",
                                    theme::regular(10.6),
                                    theme::text_gray(),
                                ));
                            });
                        });

                        settings_section(ui, "常规", "界面与输出行为", |ui| {
                            opt_row(ui, "输出目录", |ui| {
                            let btn_w = 64.0;
                            let te_w = (ui.available_width() - btn_w * 2.0 - 12.0).max(140.0);
                            ui.add(
                                TextEdit::singleline(&mut st.cfg.output_dir)
                                    .desired_width(te_w)
                                    .hint_text("默认：程序目录下的 FFOutput"),
                            );
                            if dialog_btn(ui, "浏览…", BtnKind::Normal, true, btn_w).clicked() {
                                let mut dlg = rfd::FileDialog::new().set_title("选择输出目录");
                                let cur = st.cfg.output_dir.trim();
                                if !cur.is_empty() {
                                    dlg = dlg.set_directory(cur);
                                }
                                if let Some(dir) = dlg.pick_folder() {
                                    st.cfg.output_dir = dir.to_string_lossy().to_string();
                                }
                            }
                            if dialog_btn(ui, "打开", BtnKind::Normal, true, btn_w).clicked() {
                                let d = st.cfg.output_dir.trim();
                                if !d.is_empty() {
                                    let _ = std::fs::create_dir_all(d);
                                    open_in_explorer(Path::new(d));
                                }
                            }
                        });
                        opt_row(ui, "并行任务数", |ui| {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 4.0;
                                for n in [1usize, 2, 3, 4, 6, 8] {
                                    if chip_btn(ui, &n.to_string(), st.cfg.max_parallel == n, true).clicked() {
                                        st.cfg.max_parallel = n;
                                    }
                                }
                                ui.add_space(4.0);
                                ui.label(theme::rich("同时转换的任务数量（1–8）", theme::regular(10.8), theme::text_gray()));
                            });
                        });
                        opt_row(ui, "完成后动作", |ui| {
                            ui.horizontal_wrapped(|ui| {
                                ui.spacing_mut().item_spacing = vec2(4.0, 2.0);
                                let cur = st.cfg.after_action.clone();
                                for (key, label) in [
                                    ("none", "不执行其他操作"),
                                    ("open_dir", "打开输出目录"),
                                    ("shutdown", "60 秒后自动关机"),
                                ] {
                                    if radio_chip(ui, &format!("after_{key}"), cur == key, label, true, "").clicked() {
                                        st.cfg.after_action = key.to_string();
                                    }
                                }
                            });
                        });
                        indented(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 22.0;
                                check_box(ui, &mut st.cfg.auto_open, "转换完成后自动打开输出目录");
                                check_box(ui, &mut st.cfg.keep_structure, "保留输入文件夹的目录结构");
                            });
                        });
                        opt_row(ui, "窗口尺寸", |ui| {
                            ui.add_sized(
                                [74.0, 24.0],
                                DragValue::new(&mut st.cfg.window_size[0]).range(900.0..=3840.0).speed(1.0).fixed_decimals(0),
                            );
                            ui.label(theme::rich("×", theme::regular(11.5), theme::text_dim()));
                            ui.add_sized(
                                [74.0, 24.0],
                                DragValue::new(&mut st.cfg.window_size[1]).range(560.0..=2160.0).speed(1.0).fixed_decimals(0),
                            );
                            ui.label(theme::rich("px · 保存后立即应用", theme::regular(10.8), theme::text_gray()));
                        });
                        });

                        settings_section(ui, "重名与命名", "输出文件命名规则", |ui| {
                            opt_row(ui, "重名策略", |ui| {
                            ui.horizontal_wrapped(|ui| {
                                ui.spacing_mut().item_spacing = vec2(4.0, 2.0);
                                let cur = st.cfg.conflict_mode.clone();
                                for (key, label, tip) in [
                                    ("rename", "自动编号", "输出文件重名时自动追加 _1、_2…（推荐）"),
                                    ("overwrite", "直接覆盖", "直接覆盖已存在的同名文件（不可恢复，谨慎使用）"),
                                    ("skip", "跳过已存在", "目标文件已存在时跳过该任务，不覆盖"),
                                    ("timestamp", "加时间戳", "输出文件名后追加 _日期_时间，永不冲突"),
                                ] {
                                    if radio_chip(ui, &format!("conflict_{key}"), cur == key, label, true, tip).clicked() {
                                        st.cfg.conflict_mode = key.to_string();
                                    }
                                }
                            });
                        });
                        opt_row(ui, "命名模板", |ui| {
                            ui.vertical(|ui| {
                                ui.add(
                                    TextEdit::singleline(&mut st.cfg.naming_template)
                                        .desired_width(280.0)
                                        .hint_text("{name}"),
                                );
                                let sample = render_stem(
                                    &st.cfg.naming_template,
                                    Path::new("示例视频.mp4"),
                                    Mode::Video,
                                    &st.cfg.defaults.video,
                                    &st.cfg.audio_fmt,
                                    &st.cfg.image_fmt,
                                );
                                ui.label(theme::rich(
                                    format!(
                                        "预览：{}.mp4 　可用变量：{{name}} {{ext}} {{container}} {{codec}} {{resolution}} {{mode}} {{date}} {{time}}",
                                        sample
                                    ),
                                    theme::regular(10.4),
                                    theme::text_gray(),
                                ));
                            });
                        });
                        });

                        settings_section(ui, "ffmpeg 与硬件编码", "自动查找或手动指定", |ui| {
                            opt_row(ui, "ffmpeg 路径", |ui| {
                            let btn_w = 72.0;
                            let te_w = (ui.available_width() - btn_w - 6.0).max(160.0);
                            ui.add(
                                TextEdit::singleline(&mut st.cfg.ffmpeg)
                                    .desired_width(te_w)
                                    .hint_text("留空则自动查找"),
                            );
                            if dialog_btn(ui, "浏览…", BtnKind::Normal, true, btn_w).clicked() {
                                if let Some(f) = rfd::FileDialog::new()
                                    .set_title("选择 ffmpeg 可执行文件")
                                    .pick_file()
                                {
                                    st.cfg.ffmpeg = f.to_string_lossy().to_string();
                                }
                            }
                        });
                        indented(ui, |ui| {
                            let (text, color) = match &resolved_ffmpeg {
                                Some(p) => (format!("当前生效：{p}"), theme::text_dim()),
                                None => (
                                    "当前未找到可用的 ffmpeg：请指定路径，或把 ffmpeg 放到 程序\\引擎\\ 目录".to_string(),
                                    theme::red(),
                                ),
                            };
                            ui.add(Label::new(theme::rich(text, theme::regular(11.0), color)).truncate())
                                .on_hover_text(text_hover(&resolved_ffmpeg));
                        });
                        indented(ui, |ui| {
                            let (text, color) = if hw_probing {
                                ("硬件编码器检测中…".to_string(), theme::text_gray())
                            } else if !hw_error.is_empty() {
                                (format!("检测失败：{hw_error}"), theme::red())
                            } else if hw_caps.total() == 0 {
                                ("未检测到可用硬件编码器，将使用 CPU 软件编码".to_string(), theme::text_gray())
                            } else {
                                (
                                    format!(
                                        "NVENC: {} 项 · AMF: {} 项 · QSV: {} 项 · MF: {} 项",
                                        hw_caps.nvenc.len(),
                                        hw_caps.amf.len(),
                                        hw_caps.qsv.len(),
                                        hw_caps.mf.len()
                                    ),
                                    theme::green(),
                                )
                            };
                            ui.label(theme::rich(text, theme::regular(11.2), color));
                            if dialog_btn(ui, "重新检测", BtnKind::Normal, true, 80.0).clicked() {
                                action = SettingsAction::Rehw;
                            }
                        });
                        });

                        settings_section(ui, "默认输出配置", "新建任务套用的默认参数", |ui| {
                            ui.label(theme::rich(
                                "新建任务会套用对应类型的默认参数；已有任务不受影响。",
                                theme::regular(10.8),
                                theme::text_gray(),
                            ));
                        let default_rows = [
                            (Mode::Video, "视频", video_summary(&st.cfg.defaults.video)),
                            (Mode::Audio, "音频", audio_summary(&st.cfg.audio_fmt, &st.cfg.defaults.audio)),
                            (Mode::Image, "图片", image_summary(&st.cfg.image_fmt, &st.cfg.defaults.image)),
                        ];
                        for (mode, label, summary) in default_rows {
                            Frame::new()
                                .fill(theme::surface())
                                .stroke(Stroke::new(1.0, theme::card_border()))
                                .corner_radius(CornerRadius::same(theme::r_card().min(12)))
                                .inner_margin(Margin::symmetric(10, 7))
                                .show(ui, |ui| {
                                    let inner_w = ui.available_width();
                                    ui.set_width(inner_w);
                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing.x = 8.0;
                                        let (br, _) = ui.allocate_exact_size(vec2(44.0, 22.0), Sense::hover());
                                        let bp = ui.painter();
                                        bp.rect_filled(br, CornerRadius::same(6), theme::accent_soft());
                                        bp.rect_stroke(
                                            br,
                                            CornerRadius::same(6),
                                            Stroke::new(1.0, theme::accent_edge()),
                                            StrokeKind::Inside,
                                        );
                                        bp.text(
                                            br.center(),
                                            Align2::CENTER_CENTER,
                                            label,
                                            theme::medium(10.8),
                                            theme::accent_press(),
                                        );
                                        let btn_w = 64.0;
                                        let text_w = (ui.available_width() - btn_w - 8.0).max(120.0);
                                        ui.allocate_ui_with_layout(
                                            vec2(text_w, 24.0),
                                            Layout::left_to_right(Align::Center),
                                            |ui| {
                                                ui.add(
                                                    Label::new(theme::rich(&summary, theme::regular(11.0), theme::text_2()))
                                                        .truncate(),
                                                )
                                                .on_hover_text(&summary);
                                            },
                                        );
                                        // 把「修改…」固定到行最右端，三行按钮纵向对齐，视觉更整齐
                                        let space = (ui.available_width() - btn_w).max(0.0);
                                        ui.add_space(space);
                                        if dialog_btn(ui, "修改…", BtnKind::Normal, true, btn_w)
                                            .on_hover_text(format!("打开默认{}输出配置", label))
                                            .clicked()
                                        {
                                            action = SettingsAction::EditDefaults(mode);
                                        }
                                    });
                                });
                            ui.add_space(3.0);
                        }
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            if soft_btn(ui, "恢复内置默认").clicked() {
                                st.cfg.restore_defaults(&paths);
                                st.error.clear();
                            }
                            ui.label(theme::rich(
                                "会重置视频 / 音频 / 图片三类默认参数；不改自定义预设",
                                theme::regular(10.4),
                                theme::text_3(),
                            ));
                        });
                        ui.add_space(4.0);
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = vec2(6.0, 4.0);
                            ui.label(theme::rich(
                                format!("自定义预设：{} 个（在输出配置弹窗顶部选用 / 保存）", st.cfg.presets.len()),
                                theme::regular(11.0),
                                theme::text_dim(),
                            ));
                            if dialog_btn(ui, "导入预设…", BtnKind::Normal, true, 84.0).clicked() {
                                if let Some(f) = rfd::FileDialog::new()
                                    .set_title("导入预设")
                                    .add_filter("预设文件", &["json"])
                                    .pick_file()
                                {
                                    match merge_presets_file(&mut st.cfg.presets, &f) {
                                        Ok(n) => st.notice = format!("已从文件合并 {n} 个预设（点「保存设置」后生效）"),
                                        Err(e) => st.error = e,
                                    }
                                }
                            }
                            if dialog_btn(ui, "导出预设…", BtnKind::Normal, !st.cfg.presets.is_empty(), 84.0).clicked() {
                                if let Some(f) = rfd::FileDialog::new()
                                    .set_title("导出预设")
                                    .add_filter("JSON", &["json"])
                                    .set_file_name("格式工厂预设.json")
                                    .save_file()
                                {
                                    match serde_json::to_string_pretty(&st.cfg.presets) {
                                        Ok(data) => match std::fs::write(&f, data) {
                                            Ok(()) => {
                                                st.notice = format!("已导出 {} 个预设到 {}", st.cfg.presets.len(), f.to_string_lossy())
                                            }
                                            Err(e) => st.error = format!("写入预设文件失败：{e}"),
                                        },
                                        Err(e) => st.error = format!("生成预设文件失败：{e}"),
                                    }
                                }
                            }
                            if dialog_btn(ui, "清空预设", BtnKind::DangerSoft, !st.cfg.presets.is_empty(), 76.0).clicked() {
                                st.cfg.presets.clear();
                                st.notice = "已清空自定义预设（点「保存设置」后生效）".into();
                            }
                        });
                        if !st.notice.is_empty() {
                            ui.label(theme::rich(&st.notice, theme::regular(10.8), theme::accent_press()));
                        }
                        });

                        settings_section(ui, "配置与日志", "JSON 配置与日志位置", |ui| {
                            ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            if dialog_btn(ui, "打开配置目录", BtnKind::Normal, true, 92.0)
                                .on_hover_text(format!("配置目录：{config_dir}"))
                                .clicked()
                            {
                                action = SettingsAction::OpenConfigDir;
                            }
                            if dialog_btn(ui, "打开日志目录", BtnKind::Normal, true, 92.0)
                                .on_hover_text(format!("日志目录：{log_dir}"))
                                .clicked()
                            {
                                action = SettingsAction::OpenLogDir;
                            }
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if dialog_btn(ui, "恢复出厂设置…", BtnKind::DangerSoft, true, 108.0).clicked() {
                                    action = SettingsAction::FactoryReset;
                                }
                            });
                        });
                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            ui.label(theme::rich("配置文件", theme::medium(11.0), theme::text_2()));
                            let copy_w = 72.0;
                            let path_w = (ui.available_width() - copy_w - 10.0).max(120.0);
                            ui.allocate_ui_with_layout(vec2(path_w, 22.0), Layout::left_to_right(Align::Center), |ui| {
                                ui.add(
                                    Label::new(theme::rich(&config_file, theme::regular(10.6), theme::text_2()))
                                        .truncate(),
                                )
                                .on_hover_text(format!(
                                    "配置文件：{config_file}\n上一版备份：{backup_file}\n主配置损坏时会自动读取备份，并把坏文件改名为 .broken.json 留档。"
                                ));
                            });
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if dialog_btn(ui, "复制路径", BtnKind::Normal, true, copy_w).clicked() {
                                    ui.ctx().copy_text(config_file.clone());
                                    st.notice = "配置路径已复制到剪贴板".into();
                                }
                            });
                        });
                        ui.label(theme::rich(
                            format!("自动保留上一版备份：{backup_file}"),
                            theme::regular(10.3),
                            theme::text_3(),
                        ));
                        });
                    });
                if !st.error.is_empty() {
                    ui.add_space(6.0);
                    error_box(ui, &st.error);
                }
            });
            modal_footer(ui, w, |ui| {
                ui.horizontal(|ui| {
                    ui.label(theme::rich(
                        "修改后点「保存设置」生效；取消不会改动任何配置。",
                        theme::regular(10.8),
                        theme::text_gray(),
                    ));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        if dialog_btn(ui, "保存设置", BtnKind::Primary, true, 92.0).clicked() {
                            action = SettingsAction::Save;
                        }
                        if secondary_btn(ui, "取消").clicked() {
                            action = SettingsAction::Cancel;
                        }
                    });
                });
            });
        });

        match action {
            SettingsAction::None => {
                if resp.should_close() {
                    revert_preview_theme(self, ctx);
                    self.settings = None;
                } else {
                    self.settings = Some(st);
                }
            }
            SettingsAction::Cancel => {
                revert_preview_theme(self, ctx);
                self.settings = None;
            }
            SettingsAction::Save => {
                let ff = st.cfg.ffmpeg.trim();
                if !ff.is_empty() && !Path::new(ff).is_file() {
                    st.error = format!("ffmpeg 路径不存在：{ff}（也可以留空让程序自动查找）");
                    self.settings = Some(st);
                    return;
                }
                if st.cfg.output_dir.trim().is_empty() {
                    st.cfg.output_dir = self.paths.default_output_dir.to_string_lossy().to_string();
                }
                self.settings = None;
                self.apply_settings(ctx, st);
            }
            SettingsAction::Rehw => {
                self.settings = Some(st);
                self.spawn_hw_probe();
            }
            SettingsAction::EditDefaults(mode) => {
                self.settings = Some(st);
                self.open_options_defaults(mode);
            }
            SettingsAction::OpenConfigDir => {
                self.settings = Some(st);
                let _ = std::fs::create_dir_all(&self.paths.config_dir);
                open_in_explorer(&self.paths.config_dir);
            }
            SettingsAction::OpenLogDir => {
                self.settings = Some(st);
                self.open_log_dir();
            }
            SettingsAction::FactoryReset => {
                self.settings = Some(st);
                self.confirm = Some(ConfirmState {
                    action: ConfirmAction::FactoryReset,
                    title: "恢复出厂设置".into(),
                    body: "将把配置恢复为默认值（输出目录、并行数、默认视频参数、ffmpeg 路径等都会重置），不会删除已有文件。确定继续吗？".into(),
                });
            }
        }
    }
}

fn text_hover(resolved: &Option<String>) -> String {
    match resolved {
        Some(p) => format!("当前生效的 ffmpeg：{p}"),
        None => "还没有找到可用的 ffmpeg".into(),
    }
}

fn media_line(m: &MediaInfo) -> String {
    let vdesc = m
        .main_video()
        .map(|v| format!("{} {}×{} {:.0}fps", v.codec.to_ascii_uppercase(), v.width, v.height, v.fps))
        .unwrap_or_else(|| "无视频流".into());
    format!("{vdesc} · {}", fmt_size(m.size))
}

fn state_color_ui(state: TaskState) -> Color32 {
    match state {
        TaskState::Wait | TaskState::Paused => theme::text_secondary(),
        TaskState::Probing => theme::warn(),
        TaskState::Running => theme::accent(),
        TaskState::Done => theme::success(),
        TaskState::Failed => theme::danger(),
        TaskState::Canceled | TaskState::Skipped => theme::text_gray(),
    }
}

// ───────────────────────────── 输出配置弹窗：新版控件 ─────────────────────────────


/// 输出配置分组卡片：浅暖底 + 1px 细描边 + 10px 圆角，标题带靛蓝短竖条。
fn option_card(ui: &mut Ui, title: &str, hint: &str, add: impl FnOnce(&mut Ui)) {
    Frame::new()
        .fill(if theme::is_mist() {
            theme::card_bg()
        } else {
            theme::card_bg()
        })
        .stroke(Stroke::new(
            1.0,
            if theme::is_mist() { theme::accent_edge() } else { theme::card_border() },
        ))
        .corner_radius(CornerRadius::same(theme::r_card()))
        .inner_margin(Margin { left: 13, right: 13, top: 7, bottom: 8 })
        .show(ui, |ui| {
            let inner_w = ui.available_width();
            ui.set_width(inner_w);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 5.0;
                let (r, _) = ui.allocate_exact_size(vec2(3.0, 11.0), Sense::hover());
                ui.painter().rect_filled(r, CornerRadius::same(1), theme::accent());
                ui.label(theme::rich(title, theme::bold(12.3), theme::text()));
                if !hint.is_empty() {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(theme::rich(hint, theme::regular(10.3), theme::text_3()));
                    });
                }
            });
            ui.add_space(6.0);
            ui.spacing_mut().item_spacing = vec2(6.0, 5.0);
            add(ui);
        });
}

pub(crate) fn field_caption(ui: &mut Ui, text: &str) {
    ui.label(theme::rich(text, theme::medium(10.4), theme::text_3()));
}

// ───────────────────────────── 统一自适应下拉选择器 ─────────────────────────────

#[derive(Clone)]
struct SelectOption {
    label: String,
    selected: bool,
    divider_before: bool,
}

impl SelectOption {
    fn new(label: impl Into<String>, selected: bool) -> Self {
        Self { label: label.into(), selected, divider_before: false }
    }
    fn divider(mut self) -> Self {
        self.divider_before = true;
        self
    }
}

fn select_popup_frame() -> Frame {
    let dark = theme::active_theme().is_dark();
    Frame::new()
        .fill(theme::surface())
        .stroke(Stroke::new(1.0, theme::mix(theme::border(), theme::accent_edge(), 0.75)))
        .corner_radius(CornerRadius::same(if theme::is_mist() { 13 } else { 9 }))
        .inner_margin(Margin::same(5))
        .shadow(egui::epaint::Shadow {
            offset: [0, 8],
            blur: if theme::is_mist() { 26 } else { 20 },
            spread: 0,
            color: Color32::from_black_alpha(if dark { 92 } else if theme::is_mist() { 46 } else { 34 }),
        })
}

/// 下拉触发框：悬停上浮 + 主色描边 + 光晕，展开时箭头旋转 180°、底色变浅青，点击有波纹。
/// 选中文本按像素宽度自动省略（悬停提示完整值），不会冲出边框。
fn select_trigger(
    ui: &mut Ui,
    id_salt: impl std::hash::Hash + std::fmt::Debug,
    selected_text: &str,
    width: f32,
    height: f32,
) -> (Response, Id, bool, bool) {
    let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
    let id = ui.make_persistent_id(("ff_select_trigger", id_salt));
    let resp = ui.interact(rect, id, Sense::click());
    let ctx = ui.ctx().clone();
    let popup_id = id.with("popup");
    let was_open = egui::Popup::is_id_open(&ctx, popup_id);
    let open = if resp.clicked() { !was_open } else { was_open };
    let th = ctx.animate_bool_with_time(id.with("h"), resp.hovered() && !open, 0.13);
    let to = ctx.animate_bool_with_time(id.with("o"), open, 0.18);
    let tp = ctx.animate_bool_with_time(id.with("p"), resp.is_pointer_button_down_on(), 0.05);
    let pop = theme::pop(tp.max(to));

    let lift = -0.9 * th * (1.0 - tp) + 0.9 * tp + 0.5 * to;
    let r = rect.translate(vec2(0.0, lift));
    let radius = CornerRadius::same(theme::r_ctrl());
    let p = ui.painter();
    if th > 0.01 || to > 0.01 {
        theme::glow(p, r, 7, theme::accent(), 0.20 * th + 0.16 * to);
    }
    let fill = theme::mix(theme::btn_face(), theme::surface_hover(), th.max(to * 0.7));
    let fill = theme::mix(fill, theme::accent_soft_hover(), 0.62 * tp + 0.36 * to);
    p.rect_filled(r, radius, fill);
    let edge = theme::mix(theme::border(), theme::accent(), (0.72 * th).max(0.95 * to));
    p.rect_stroke(r, radius, Stroke::new(1.0 + 0.65 * to, edge), StrokeKind::Inside);
    // 左侧选中强调条：展开时从 0 长出来
    if to > 0.02 {
        let bar = Rect::from_center_size(
            pos2(r.left() + 1.6, r.center().y),
            vec2(2.6, (r.height() - 10.0) * (0.5 + 0.5 * to)),
        );
        p.rect_filled(bar, CornerRadius::same(2), theme::tint(theme::accent(), (255.0 * to) as u8));
    }

    let font = if open || th > 0.4 { theme::medium(11.8) } else { theme::regular(11.8) };
    let max_text_w = (r.width() - 11.0 - 24.0).max(12.0);
    let fitted = theme::ellipsize(ui, selected_text, &font, max_text_w);
    p.text(
        pos2(r.left() + 11.0, r.center().y + 0.4 * tp),
        Align2::LEFT_CENTER,
        &fitted,
        font,
        theme::mix(theme::text(), theme::accent_press(), 0.82 * to.max(0.35 * th)),
    );

    // 箭头：收起朝下，展开平滑旋转 180° 朝上，悬停轻微弹一下
    let cx = r.right() - 13.0;
    let cy = r.center().y + 0.5 * tp;
    let ang = to * std::f32::consts::PI;
    let (sa, ca) = ang.sin_cos();
    let sc = 0.92 + 0.12 * pop;
    let pts = [(-4.2f32, -2.0f32), (0.0, 2.3), (4.2, -2.0)];
    let rot: Vec<egui::Pos2> = pts
        .iter()
        .map(|(x, y)| {
            let x = x * sc;
            let y = y * sc;
            pos2(cx + x * ca - y * sa, cy + x * sa + y * ca)
        })
        .collect();
    let chev_col = theme::mix(theme::text_3(), theme::accent(), 0.85 * to.max(0.6 * th));
    p.line_segment([rot[0], rot[1]], Stroke::new(1.55, chev_col));
    p.line_segment([rot[1], rot[2]], Stroke::new(1.55, chev_col));

    theme::click_pulse(ui, id.with("pulse"), rect, resp.clicked(), theme::accent());
    let truncated = fitted != selected_text;
    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    let resp = if truncated { resp.on_hover_text(selected_text.to_string()) } else { resp };
    (resp, popup_id, open, was_open)
}

fn select_trigger_width(ui: &Ui, options: &[SelectOption], min_w: f32, max_w: f32) -> f32 {
    let font = theme::medium(11.8);
    let widest = options
        .iter()
        .map(|o| text_width(ui, &o.label, font.clone()) + 22.0 + 24.0 + 20.0)
        .fold(min_w, f32::max);
    let screen_max = (ui.ctx().content_rect().width() - 32.0).max(200.0);
    widest.min(max_w).min(screen_max).max(min_w.min(screen_max))
}

/// 普通下拉框：弹层宽度按最长选项自动撑开（上限 `popup_max_w`），不会再出现文字越框。
fn select_box(
    ui: &mut Ui,
    id_salt: impl std::hash::Hash + Copy + std::fmt::Debug,
    selected_text: &str,
    width: f32,
    popup_max_w: f32,
    options: &[SelectOption],
) -> Option<usize> {
    let (resp, popup_id, _, _) = select_trigger(ui, id_salt, selected_text, width, 28.0);
    let popup_w = select_trigger_width(ui, options, width.max(160.0), popup_max_w);
    let mut chosen = None;
    egui::Popup::menu(&resp)
        .id(popup_id)
        .width(popup_w)
        .gap(4.0)
        .frame(select_popup_frame())
        .show(|ui| {
            ui.set_min_width(popup_w - 12.0);
            ui.set_max_width(popup_w - 12.0);
            ui.spacing_mut().item_spacing = vec2(0.0, 2.0);
            if options.is_empty() {
                ui.label(theme::rich("暂无可选项", theme::regular(11.0), theme::text_3()));
            }
            for (i, o) in options.iter().enumerate() {
                if o.divider_before && i > 0 {
                    ui.add_space(2.0);
                    let _ = ui.add(egui::Separator::default().spacing(2.0));
                    ui.add_space(1.0);
                }
                if theme::menu_option(ui, o.selected, o.label.clone()).clicked() {
                    chosen = Some(i);
                    ui.close();
                }
            }
        });
    chosen
}

/// 字幕字体选择器：可搜索全部已安装字体，列表滚动，弹层固定宽 318px，条目超长自动省略+悬停提示。
fn font_select(
    ui: &mut Ui,
    id_salt: impl std::hash::Hash + Copy + std::fmt::Debug,
    selected: &str,
    width: f32,
    fonts: &[String],
) -> Option<String> {
    let (resp, popup_id, now_open, was_open) = select_trigger(ui, id_salt, selected, width, 28.0);
    let popup_w = 318.0f32.min((ui.ctx().content_rect().width() - 32.0).max(220.0));
    let q_id = popup_id.with("search");
    let just_opened = now_open && !was_open;
    let mut chosen = None;
    egui::Popup::menu(&resp)
        .id(popup_id)
        .width(popup_w)
        .gap(4.0)
        .frame(select_popup_frame())
        .show(|ui| {
            ui.set_min_width(popup_w - 12.0);
            ui.set_max_width(popup_w - 12.0);
            ui.spacing_mut().item_spacing = vec2(0.0, 3.0);
            let mut q = ui.ctx().data(|d| d.get_temp::<String>(q_id).unwrap_or_default());
            let te = ui.add(
                TextEdit::singleline(&mut q)
                    .desired_width(f32::INFINITY)
                    .hint_text("搜索字体（中文 / English）"),
            );
            if just_opened {
                te.request_focus();
            }
            ui.ctx().data_mut(|d| d.insert_temp(q_id, q.clone()));
            let query = q.trim().to_lowercase();
            let mut list: Vec<&String> = fonts
                .iter()
                .filter(|f| query.is_empty() || f.to_lowercase().contains(&query))
                .collect();
            // 回车直接选中当前筛选结果的第一项（搜索后最常用的操作）
            if te.has_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                if let Some(first) = list.first() {
                    chosen = Some((*first).clone());
                    ui.close();
                }
            }
            let count_txt = if query.is_empty() {
                format!("已安装字体 {} 款 · 输入可快速筛选", list.len())
            } else {
                format!("匹配 {} 款字体 · 回车选第一项", list.len())
            };
            ui.label(theme::rich(count_txt, theme::regular(10.3), theme::text_3()));
            ui.add_space(1.0);
            ScrollArea::vertical()
                .id_salt(popup_id.with("scroll"))
                .max_height(242.0)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.spacing_mut().item_spacing = vec2(0.0, 2.0);
                    if list.is_empty() {
                        ui.add_space(8.0);
                        ui.label(theme::rich("没有匹配的字体，换个关键词试试", theme::regular(11.0), theme::text_3()));
                        ui.add_space(8.0);
                    }
                    for f in list.drain(..) {
                        let is_sel = f == selected;
                        if theme::menu_option(ui, is_sel, f.clone()).clicked() {
                            chosen = Some(f.clone());
                            ui.close();
                        }
                    }
                });
        });
    chosen
}

/// 分段选择器：实心靛蓝滑块 + 柔和投影/光晕，切换时滑块带缓动滑到新位置，选中项变白字加粗；
/// 悬停未选项会浮起浅靛底并高亮文字，点击有波纹。
/// items: (文案, 是否可用, 悬停提示)。返回被点击的序号。
pub(crate) fn segmented(ui: &mut Ui, salt: &str, items: &[(&str, bool, &str)], selected: usize, width: f32) -> Option<usize> {
    if items.is_empty() {
        return None;
    }
    let font = theme::regular(11.5);
    let widths: Vec<f32> = items
        .iter()
        .map(|(t, _, _)| (text_width(ui, t, font.clone()) + 22.0).max(44.0))
        .collect();
    let total: f32 = widths.iter().sum();
    let scale = if total > 0.0 { width / total } else { 1.0 };
    let widths: Vec<f32> = widths.iter().map(|w| w * scale).collect();
    let h = 30.0;
    let (rect, _) = ui.allocate_exact_size(vec2(width, h), Sense::hover());
    let id = ui.scope_id().with(("opt_seg", salt));
    let p = ui.painter().clone();
    p.rect_filled(rect, CornerRadius::same(9), theme::seg_track());
    p.rect_stroke(
        rect,
        CornerRadius::same(9),
        Stroke::new(1.0, theme::mix(theme::seg_track(), theme::border(), 0.75)),
        StrokeKind::Inside,
    );

    let mut x0 = rect.left();
    let mut rects = Vec::with_capacity(items.len());
    let mut target_cx = rect.center().x;
    let mut target_w = (width - 6.0).max(20.0);
    for (i, w) in widths.iter().enumerate() {
        let r = Rect::from_min_size(pos2(x0, rect.top()), vec2(*w, h));
        if i == selected {
            target_cx = r.center().x;
            target_w = (*w - 6.0).max(20.0);
        }
        rects.push(r);
        x0 += *w;
    }
    let cx = ui.ctx().animate_value_with_time(id.with("cx"), target_cx, 0.24);
    let pw = ui.ctx().animate_value_with_time(id.with("cw"), target_w, 0.24);

    let mut clicked = None;
    let mut hovs: Vec<f32> = Vec::with_capacity(items.len());
    for (i, (_, enabled, tip)) in items.iter().enumerate() {
        let r = rects[i];
        let resp = ui.interact(r, id.with(("i", i)), if *enabled { Sense::click() } else { Sense::hover() });
        let resp = if *enabled { resp.on_hover_cursor(CursorIcon::PointingHand) } else { resp };
        let hov = ui
            .ctx()
            .animate_bool_with_time(id.with(("h", i)), resp.hovered() && i != selected && *enabled, 0.12);
        hovs.push(hov);
        if hov > 0.01 {
            let hl = r.shrink2(vec2(3.0, 3.0));
            p.rect_filled(hl, CornerRadius::same(7), theme::mix(theme::seg_track(), theme::accent_soft(), hov * 0.95));
            p.rect_stroke(
                hl,
                CornerRadius::same(7),
                Stroke::new(1.0, theme::tint(theme::accent_edge(), (210.0 * hov).round() as u8)),
                StrokeKind::Inside,
            );
        }
        if *enabled && resp.clicked() {
            clicked = Some(i);
        }
        if !tip.is_empty() {
            let _ = resp.on_hover_text(*tip);
        }
    }
    // 滑动药丸：实心靛蓝 + 外发光 + 底部投影 + 顶部高光
    let pill = Rect::from_center_size(pos2(cx, rect.center().y), vec2(pw, h - 6.0));
    theme::glow(&p, pill, 7, theme::accent(), 0.75);
    p.rect_filled(pill.translate(vec2(0.0, 1.8)).expand(0.4), CornerRadius::same(7), Color32::from_black_alpha(38));
    p.rect_filled(pill, CornerRadius::same(7), theme::accent());
    p.rect_stroke(pill, CornerRadius::same(7), Stroke::new(1.0, theme::accent_press()), StrokeKind::Inside);
    let sheen = Rect::from_min_max(
        pos2(pill.left() + 8.0, pill.top() + 1.6),
        pos2(pill.right() - 8.0, pill.top() + 2.6),
    );
    p.rect_filled(sheen, CornerRadius::same(1), Color32::from_white_alpha(40));
    for (i, (label, enabled, _)) in items.iter().enumerate() {
        let sel = i == selected;
        let color = if !*enabled {
            theme::text_3()
        } else if sel {
            theme::on_accent()
        } else {
            theme::mix(theme::text_2(), theme::accent_press(), hovs[i])
        };
        let f = if sel { theme::medium(11.5) } else { font.clone() };
        p.text(rects[i].center(), Align2::CENTER_CENTER, *label, f, color);
    }
    for (i, r) in rects.iter().enumerate() {
        theme::click_pulse(ui, id.with(("pulse", i)), *r, clicked == Some(i), theme::accent());
    }
    clicked
}

/// 画质卡片：悬停上浮 + 靛蓝光晕 + 投影；选中转浅靛底 + 1.8px 靛蓝描边 + 外发光，
/// 右上角弹出靛蓝圆形对勾（逐笔画出），按下微缩回弹，点击有波纹。
fn quality_tile(ui: &mut Ui, salt: &str, title: &str, sub: &str, selected: bool, width: f32) -> Response {
    let h = 46.0;
    let (rect, resp) = ui.allocate_exact_size(vec2(width, h), Sense::click());
    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    let id = ui.scope_id().with(("opt_q", salt));
    let ts = ui.ctx().animate_bool_with_time(id.with("s"), selected, 0.24);
    let th = ui.ctx().animate_bool_with_time(id.with("h"), resp.hovered(), 0.12);
    let tp = ui.ctx().animate_bool_with_time(id.with("p"), resp.is_pointer_button_down_on(), 0.06);
    let pop = theme::pop(ts);
    let lift = -2.4 * th * (1.0 - tp) - 0.7 * pop + 0.7 * tp;
    let scale = 1.0 + 0.02 * pop - 0.035 * tp;
    let r = Rect::from_center_size(rect.center() + vec2(0.0, lift), rect.size() * scale);
    let p = ui.painter();
    theme::glow(p, r, 9, theme::accent(), (0.28 * th * (1.0 - ts) + 0.95 * ts) * (1.0 - 0.4 * tp));
    let sh = (th * (1.0 - tp)).max(ts * 0.55 * (1.0 - tp));
    if sh > 0.02 {
        let a = (26.0 * sh) as u8;
        p.rect_filled(r.translate(vec2(0.0, 2.8)).expand(0.5), CornerRadius::same(9), Color32::from_black_alpha(a));
    }
    let mut fill = theme::mix(theme::surface(), theme::accent_soft(), 0.65 * th);
    fill = theme::mix(fill, theme::accent_soft_hover(), ts);
    let mut sc = theme::mix(theme::border(), theme::accent_edge(), 0.95 * th);
    sc = theme::mix(sc, theme::accent(), ts);
    p.rect_filled(r, CornerRadius::same(9), fill);
    p.rect_stroke(r, CornerRadius::same(9), Stroke::new(1.0 + 0.85 * ts, sc), StrokeKind::Inside);
    if ts > 0.01 {
        let bc = pos2(r.right() - 13.0, r.top() + 13.0);
        let br = 7.4 * (0.45 + 0.55 * ts) + 1.6 * pop;
        p.circle_filled(bc, br + 1.6, theme::surface());
        p.circle_filled(bc, br, theme::accent());
        p.circle_stroke(bc, br, Stroke::new(1.0, theme::accent_press()));
        let white = theme::tint(theme::on_accent(), (255.0 * ts.clamp(0.0, 1.0)).round() as u8);
        theme::check_mark(p, bc, 12.0, white, ts);
    }
    let tc = theme::mix(theme::text(), theme::accent_press(), 0.45 * th);
    let tc = theme::mix(tc, theme::accent_press(), ts);
    let sub_c = theme::mix(theme::text_3(), theme::text_2(), ts);
    p.text(pos2(r.left() + 11.0, r.top() + 16.0), Align2::LEFT_CENTER, title, theme::bold(12.2), tc);
    p.text(pos2(r.left() + 11.0, r.top() + 32.0), Align2::LEFT_CENTER, sub, theme::regular(9.6), sub_c);
    theme::click_pulse(ui, id.with("pulse"), r, resp.clicked(), theme::accent());
    resp
}

/// 输出配置弹窗头部：模式色图标块 + 标题 + 副标题 + 右侧模式徽标。
/// 设置弹窗专用头部：与任务/输出配置弹窗同款的图标方块 + 标题 + 副标题 + 右侧胶囊。
fn settings_header(ui: &mut Ui, width: f32) {
    let pill_label = "应用配置";
    Frame::new()
        .fill(theme::surface())
        .inner_margin(Margin { left: 18, right: 18, top: 10, bottom: 9 })
        .show(ui, |ui| {
            ui.set_width(width - 2.0 - 36.0);
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(vec2(32.0, 32.0), Sense::hover());
                let p = ui.painter();
                p.rect_filled(r, CornerRadius::same(9), theme::accent_soft());
                let c = r.center();
                for (i, kx) in [-3.4f32, 3.0, -1.2].iter().enumerate() {
                    let y = c.y - 7.0 + i as f32 * 7.0;
                    p.line_segment(
                        [pos2(c.x - 7.5, y), pos2(c.x + 7.5, y)],
                        Stroke::new(1.4, theme::accent()),
                    );
                    let knob = pos2(c.x + *kx, y);
                    p.circle_filled(knob, 2.3, theme::accent());
                    p.circle_filled(knob, 0.95, theme::surface());
                }
                ui.add_space(8.0);
                let pill_w = text_width(ui, pill_label, theme::medium(10.6)) + 28.0;
                let text_w = (ui.available_width() - pill_w - 10.0).max(80.0);
                ui.allocate_ui_with_layout(vec2(text_w, 34.0), Layout::top_down(Align::Min), |ui| {
                    ui.spacing_mut().item_spacing.y = 1.0;
                    ui.add(Label::new(theme::rich("设置", theme::bold(15.2), theme::text())).truncate());
                    ui.add(
                        Label::new(theme::rich(
                            "外观、默认输出与转换引擎",
                            theme::regular(10.6),
                            theme::text_3(),
                        ))
                        .truncate(),
                    );
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let (pr, _) = ui.allocate_exact_size(vec2(pill_w, 22.0), Sense::hover());
                    let p = ui.painter();
                    p.rect_filled(pr, CornerRadius::same(11), theme::accent_soft());
                    p.circle_filled(pos2(pr.left() + 11.0, pr.center().y), 2.5, theme::accent());
                    p.text(
                        pos2(pr.left() + 17.0, pr.center().y),
                        Align2::LEFT_CENTER,
                        pill_label,
                        theme::medium(10.6),
                        theme::accent(),
                    );
                });
            });
        });
}

/// 设置弹窗的分组卡片：柔和底色 + 细描边 + 圆角，顶部是靛蓝短竖条标题与右侧提示。
fn settings_section<R>(ui: &mut Ui, title: &str, hint: &str, add: impl FnOnce(&mut Ui) -> R) -> R {
    let inner = Frame::new()
        .fill(theme::card_bg())
        .stroke(Stroke::new(1.0, theme::card_border()))
        .corner_radius(CornerRadius::same(12))
        .inner_margin(Margin::symmetric(13, 10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                let (rect, _) = ui.allocate_exact_size(vec2(3.0, 12.0), Sense::hover());
                ui.painter().rect_filled(rect, CornerRadius::same(1), theme::accent());
                ui.label(theme::rich(title, theme::bold(12.5), theme::text()));
                if !hint.is_empty() {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.add(
                            Label::new(theme::rich(hint, theme::regular(10.2), theme::text_3()))
                                .truncate(),
                        );
                    });
                }
            });
            ui.add_space(4.0);
            add(ui)
        })
        .inner;
    ui.add_space(9.0);
    inner
}

fn options_header(ui: &mut Ui, width: f32, title: &str, subtitle: &str, mode: Mode) {
    let (mc, msoft) = match mode {
        Mode::Video => (theme::accent(), theme::accent_soft()),
        Mode::Audio => (theme::success(), theme::success_soft()),
        Mode::Image => (theme::warn(), theme::warn_soft()),
        Mode::Subtitle => (theme::text_secondary(), theme::surface_2()),
    };
    let mode_label = format!("{}模式", mode.label());
    Frame::new()
        .fill(theme::surface())
        .inner_margin(Margin { left: 18, right: 18, top: 9, bottom: 8 })
        .show(ui, |ui| {
            ui.set_width(width - 2.0 - 36.0);
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(vec2(32.0, 32.0), Sense::hover());
                let p = ui.painter();
                p.rect_filled(r, CornerRadius::same(9), msoft);
                let c = r.center();
                for (i, kx) in [-3.4f32, 3.0, -1.2].iter().enumerate() {
                    let y = c.y - 7.0 + i as f32 * 7.0;
                    p.line_segment([pos2(c.x - 7.5, y), pos2(c.x + 7.5, y)], Stroke::new(1.4, mc));
                    let knob = pos2(c.x + *kx, y);
                    p.circle_filled(knob, 2.3, mc);
                    p.circle_filled(knob, 0.95, theme::surface());
                }
                ui.add_space(8.0);
                let pill_w = text_width(ui, &mode_label, theme::medium(10.6)) + 28.0;
                let text_w = (ui.available_width() - pill_w - 10.0).max(80.0);
                ui.allocate_ui_with_layout(vec2(text_w, 34.0), Layout::top_down(Align::Min), |ui| {
                    ui.spacing_mut().item_spacing.y = 1.0;
                    ui.add(Label::new(theme::rich(title, theme::bold(15.2), theme::text())).truncate());
                    ui.add(Label::new(theme::rich(subtitle, theme::regular(10.6), theme::text_3())).truncate());
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let (pr, _) = ui.allocate_exact_size(vec2(pill_w, 22.0), Sense::hover());
                    let p = ui.painter();
                    p.rect_filled(pr, CornerRadius::same(11), msoft);
                    p.circle_filled(pos2(pr.left() + 11.0, pr.center().y), 2.5, mc);
                    p.text(
                        pos2(pr.left() + 17.0, pr.center().y),
                        Align2::LEFT_CENTER,
                        &mode_label,
                        theme::medium(10.6),
                        mc,
                    );
                });
            });
        });
}

/// 底栏的实时配置摘要。
fn options_summary(st: &OptionsState) -> String {
    match st.mode {
        Mode::Subtitle => "提取字幕为 SRT".into(),
        Mode::Video => {
            let o = &st.opts;
            let cont = container_by_key(&o.container);
            let enc = encoder_by_key(&o.video_encoder);
            let cont_s = cont.label.split_whitespace().next().unwrap_or(cont.label);
            let enc_s = enc.label.split_whitespace().next().unwrap_or(enc.label);
            let accel = match o.force_family.as_str() {
                "" => "自动加速",
                "cpu" => "CPU 编码",
                "nvenc" => "NVENC",
                "amf" => "AMF",
                "qsv" => "QSV",
                "mf" => "Media Foundation",
                _ => "自动加速",
            };
            let q = match o.quality.as_str() {
                "low" => "低画质",
                "high" => "高画质",
                "best" => "最高画质",
                _ => "中画质",
            };
            let res = if o.scale_mode == "custom" {
                format!("{}×{}", o.width, o.height)
            } else {
                "原尺寸".to_string()
            };
            let fps = if o.fps_mode == "custom" {
                format!("{:.3} fps", o.fps)
            } else {
                "原帧率".to_string()
            };
            format!("{cont_s} · {enc_s} · {accel} · {q} · {res} · {fps}")
        }
        Mode::Audio => audio_summary(&st.audio_fmt, &st.opts),
        Mode::Image => image_summary(&st.image_fmt, &st.opts),
    }
}

/// 固定在底部的「输出到」条：小文件夹图标 + 路径输入框 + 浏览…
fn output_dir_bar(ui: &mut Ui, dir: &mut String) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        let (r, _) = ui.allocate_exact_size(vec2(26.0, 26.0), Sense::hover());
        let p = ui.painter();
        p.rect_filled(r, CornerRadius::same(7), theme::accent_soft());
        let c = r.center();
        let body = Rect::from_center_size(pos2(c.x, c.y + 1.2), vec2(12.0, 8.2));
        p.rect_stroke(body, CornerRadius::same(2), Stroke::new(1.4, theme::accent()), StrokeKind::Inside);
        p.line_segment([pos2(c.x - 5.6, c.y - 3.4), pos2(c.x - 1.8, c.y - 3.4)], Stroke::new(1.4, theme::accent()));
        p.line_segment([pos2(c.x - 5.6, c.y - 3.4), pos2(c.x - 5.6, c.y - 2.0)], Stroke::new(1.4, theme::accent()));
        ui.label(theme::rich("输出到", theme::medium(11.5), theme::text_2()));
        let btn_w = 72.0;
        let te_w = (ui.available_width() - btn_w - 8.0).max(160.0);
        ui.add(TextEdit::singleline(dir).desired_width(te_w).hint_text("留空则保持当前输出文件夹"));
        if dialog_btn(ui, "浏览…", BtnKind::Normal, true, btn_w).clicked() {
            let mut dlg = rfd::FileDialog::new().set_title("选择输出目录");
            let cur = dir.trim();
            if !cur.is_empty() {
                dlg = dlg.set_directory(cur);
            }
            if let Some(d) = dlg.pick_folder() {
                *dir = d.to_string_lossy().to_string();
            }
        }
    });
}

// ───────────────────────────── 输出配置：视频 ─────────────────────────────

fn media_info_panel(ui: &mut Ui, m: &MediaInfo) {
    let id = ui.make_persistent_id("ff_media_info");
    let mut cs = egui::collapsing_header::CollapsingState::load_with_default_open(ui.ctx(), id, false);
    let w = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(vec2(w, 27.0), Sense::click());
    let click = resp.clicked();
    if click {
        cs.toggle(ui);
    }
    let open = cs.is_open();
    cs.store(ui.ctx());

    let th = ui.ctx().animate_bool_with_time(resp.id.with("h"), resp.hovered(), 0.12);
    let to = ui.ctx().animate_bool_with_time(resp.id.with("o"), open, 0.22);
    let tp = ui.ctx().animate_bool_with_time(resp.id.with("p"), resp.is_pointer_button_down_on(), 0.055);
    let pop = theme::pop(to);
    let p = ui.painter();
    let r = rect.shrink2(vec2(1.0, 1.0));
    if th > 0.01 || open {
        theme::glow(p, r, 6, theme::accent(), 0.25 * th);
    }
    if th > 0.01 || to > 0.01 {
        let fill = theme::mix(theme::surface(), theme::accent_soft(), (0.7 * th).max(0.55 * to));
        p.rect_filled(r, CornerRadius::same(6), fill);
        p.rect_stroke(
            r,
            CornerRadius::same(6),
            Stroke::new(1.0, theme::mix(theme::border(), theme::accent_edge(), th.max(to * 0.85))),
            StrokeKind::Inside,
        );
    }
    // 旋转三角箭头：展开时从“向右”平滑转到“向下”，并轻微弹一下
    let c = pos2(r.left() + 13.0, r.center().y + 0.7 * tp);
    let ang = to * std::f32::consts::FRAC_PI_2;
    let (sa, ca) = ang.sin_cos();
    let sc = 0.92 + 0.12 * pop;
    let tri: Vec<egui::Pos2> = [(4.6f32, 0.0f32), (-3.4, -4.8), (-3.4, 4.8)]
        .iter()
        .map(|(x, y)| {
            let x = x * sc;
            let y = y * sc;
            pos2(c.x + x * ca - y * sa, c.y + x * sa + y * ca)
        })
        .collect();
    let arrow_col = if !ui.is_enabled() {
        theme::text_3()
    } else {
        theme::mix(theme::text_2(), theme::accent_press(), th.max(to * 0.85))
    };
    p.add(egui::Shape::convex_polygon(tri, arrow_col, Stroke::NONE));
    let label = if open { "媒体信息（点击收起）" } else { "媒体信息（点击展开）" };
    p.text(
        pos2(r.left() + 25.0 + 1.2 * th, r.center().y),
        Align2::LEFT_CENTER,
        label,
        theme::medium(11.0),
        if !ui.is_enabled() { theme::text_3() } else { theme::mix(theme::text_2(), theme::accent_press(), th.max(to * 0.75)) },
    );
    theme::click_pulse(ui, resp.id, r, click, theme::accent());
    let _ = resp.on_hover_cursor(CursorIcon::PointingHand);

    if open {
        let mut rows: Vec<String> = Vec::new();
        let dur = if m.duration > 0.0 {
            let total = m.duration;
            let h = (total / 3600.0).floor() as u64;
            let mi = ((total % 3600.0) / 60.0).floor() as u64;
            let sec = total % 60.0;
            if h > 0 {
                format!("{h}:{mi:02}:{sec:05.2}")
            } else {
                format!("{mi:02}:{sec:05.2}")
            }
        } else {
            "未知".into()
        };
        let br = if m.bit_rate > 0 {
            format!("{:.0} kb/s", m.bit_rate as f64 / 1000.0)
        } else {
            "—".into()
        };
        rows.push(format!(
            "容器：{} ｜ 时长：{} ｜ 大小：{} ｜ 总码率：{}",
            m.format_name.split(',').next().unwrap_or("—"),
            dur,
            fmt_size(m.size),
            br
        ));
        for (i, v) in m.videos().iter().enumerate() {
            let mut d = format!(
                "视频 {}：{} ｜ {}×{} ｜ {:.2} fps ｜ {}bit",
                i + 1,
                v.codec.to_ascii_uppercase(),
                v.width,
                v.height,
                v.fps,
                if v.bits == 0 { 8 } else { v.bits }
            );
            if v.bit_rate > 0 {
                d.push_str(&format!(" ｜ {:.0} kb/s", v.bit_rate as f64 / 1000.0));
            }
            if !v.profile.is_empty() {
                d.push_str(&format!(" ｜ profile {}", v.profile));
            }
            let hdr = m.href_note();
            if !hdr.is_empty() {
                d.push_str(&format!(" ｜ {hdr}"));
            }
            rows.push(d);
        }
        for (i, a) in m.audios().iter().enumerate() {
            rows.push(format!("音频 {}：{}", i + 1, describe_track(a, i)));
        }
        for (i, sub) in m.subtitles().iter().enumerate() {
            rows.push(format!("字幕 {}：{}", i + 1, describe_track(sub, i)));
        }
        if m.audios().is_empty() {
            rows.push("音频：无".into());
        }
        if m.subtitles().is_empty() {
            rows.push("字幕：无".into());
        }
        ui.add_space(2.0);
        Frame::new()
            .fill(theme::surface_2())
            .stroke(Stroke::new(1.0, theme::mix(theme::border(), theme::accent_edge(), 0.45)))
            .corner_radius(CornerRadius::same(8))
            .inner_margin(Margin::symmetric(12, 8))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.spacing_mut().item_spacing.y = 3.0;
                for row in rows {
                    ui.add(Label::new(theme::rich(row, theme::mono(10.6), theme::text_2())).wrap());
                }
            });
        ui.add_space(4.0);
    }
}

fn merge_presets_file(target: &mut Vec<Preset>, path: &Path) -> Result<usize, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("读取预设文件失败：{e}"))?;
    let value: serde_json::Value = serde_json::from_str(&text).map_err(|e| format!("预设文件不是有效的 JSON：{e}"))?;
    let arr = value
        .get("presets")
        .and_then(|v| v.as_array())
        .or_else(|| value.as_array())
        .ok_or_else(|| "预设文件格式不正确（应包含预设数组）".to_string())?;
    let mut count = 0usize;
    for item in arr {
        let mut p: Preset = serde_json::from_value(item.clone()).map_err(|e| format!("预设条目解析失败：{e}"))?;
        p.name = p.name.trim().to_string();
        if p.name.is_empty() {
            continue;
        }
        if let Some(old) = target.iter_mut().find(|x| x.name == p.name) {
            *old = p;
        } else {
            target.push(p);
        }
        count += 1;
    }
    if count == 0 {
        return Err("预设文件里没有可导入的预设".into());
    }
    Ok(count)
}

fn render_video_options(ui: &mut Ui, st: &mut OptionsState, hw_caps: &HwCaps, hw_probing: bool, hw_error: &str) {
    let media = st.media.clone();
    let col_w = ((ui.available_width() - 12.0) / 2.0).floor();
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing = vec2(0.0, 0.0);

        // ══════════ 左列：格式 + 画质与尺寸 ══════════
        ui.vertical(|ui| {
            ui.set_width(col_w);
            ui.spacing_mut().item_spacing = vec2(6.0, 0.0);

            option_card(ui, "输出格式与编码", "", |ui| {
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = 10.0;
                    ui.vertical(|ui| {
                        field_caption(ui, "输出格式");
                        ui.add_space(3.0);
                        let cur = container_by_key(&st.opts.container);
                        let cur_label = format!("{} ({})", cur.label, cur.ext);
                        let cont_w = 132.0;
                        let cont_opts: Vec<SelectOption> = CONTAINERS
                            .iter()
                            .map(|c| SelectOption::new(format!("{} ({})", c.label, c.ext), st.opts.container == c.key))
                            .collect();
                        if let Some(idx) = select_box(ui, "ff_opt_container", &cur_label, cont_w, 280.0, &cont_opts) {
                            st.opts.container = CONTAINERS[idx].key.to_string();
                            let cont = container_by_key(&st.opts.container);
                            if !cont.v_encoders.contains(&st.opts.video_encoder.as_str()) {
                                st.opts.video_encoder = cont.v_encoders[0].to_string();
                            }
                            // 新容器不支持软字幕时，把「保留软字幕」回退为不处理
                            if st.opts.subtitle_mode == "copy"
                                && !matches!(st.opts.container.as_str(), "mkv" | "webm" | "mp4" | "mov")
                            {
                                st.opts.subtitle_mode = "none".into();
                            }
                        }
                    });
                    ui.vertical(|ui| {
                        field_caption(ui, "视频编码器");
                        ui.add_space(3.0);
                        let cont = container_by_key(&st.opts.container);
                        let enc_opts: Vec<SelectOption> = cont
                            .v_encoders
                            .iter()
                            .map(|key| SelectOption::new(encoder_by_key(key).label, st.opts.video_encoder == *key))
                            .collect();
                        let enc_w = (col_w - 26.0 - 132.0 - 10.0).max(150.0);
                        if let Some(idx) = select_box(
                            ui,
                            "ff_opt_encoder",
                            encoder_by_key(&st.opts.video_encoder).label,
                            enc_w,
                            440.0,
                            &enc_opts,
                        ) {
                            st.opts.video_encoder = cont.v_encoders[idx].to_string();
                        }
                    });
                });

                ui.add_space(7.0);
                field_caption(ui, "加速方式");
                ui.add_space(3.0);
                let families: Vec<(&'static str, &'static str)> =
                    [("nvenc", "NVIDIA NVENC"), ("amf", "AMD AMF"), ("qsv", "Intel QSV"), ("mf", "Media Foundation")]
                        .into_iter()
                        .filter(|(k, _)| !hw_caps.get(k).is_empty() || st.opts.force_family == *k)
                        .collect();
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(5.0, 3.0);
                    let mut fam = st.opts.force_family.clone();
                    if radio_chip(ui, "accel_auto", fam.is_empty(), "自动（推荐）", true, "优先用硬件编码，检测不到时自动回退 CPU")
                        .clicked()
                    {
                        fam.clear();
                    }
                    for (key, label) in &families {
                        let avail = !hw_caps.get(key).is_empty();
                        let tip = if avail {
                            ""
                        } else {
                            "未检测到这一类硬件编码器，运行时将回退 CPU"
                        };
                        if radio_chip(ui, &format!("accel_{key}"), fam == *key, label, avail, tip).clicked() {
                            fam = (*key).to_string();
                        }
                    }
                    if radio_chip(ui, "accel_cpu", fam == "cpu", "仅 CPU（软件编码）", true, "不用硬件加速，兼容性最好但速度慢").clicked() {
                        fam = "cpu".into();
                    }
                    st.opts.force_family = fam;
                });
                ui.add_space(5.0);
                let (text, color) = if hw_probing {
                    ("正在检测硬件编码器…".to_string(), theme::text_3())
                } else if !hw_error.is_empty() {
                    ("硬件检测失败，将使用 CPU 软件编码".to_string(), theme::warn())
                } else if hw_caps.total() == 0 {
                    ("未检测到硬件编码器，将使用 CPU 软件编码".to_string(), theme::text_3())
                } else {
                    let mut parts = Vec::new();
                    for (name, list) in [
                        ("NVIDIA NVENC", &hw_caps.nvenc),
                        ("AMD AMF", &hw_caps.amf),
                        ("Intel QSV", &hw_caps.qsv),
                        ("Media Foundation", &hw_caps.mf),
                    ] {
                        if !list.is_empty() {
                            parts.push(format!("{name}: {}", list.join(", ")));
                        }
                    }
                    (format!("检测到可用硬件编码器 — {}", parts.join("  |  ")), theme::text_3())
                };
                ui.add(Label::new(theme::rich(text, theme::regular(10.2), color)).wrap());
            });

            ui.add_space(6.0);

            option_card(ui, "画质与尺寸", "", |ui| {
                field_caption(ui, "画质");
                ui.add_space(3.0);
                let gap = 7.0;
                let tw = ((ui.available_width() - gap * 3.0) / 4.0).floor();
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = gap;
                    for (key, title, sub) in [
                        ("low", "低", "体积小"),
                        ("medium", "中", "推荐 · 均衡"),
                        ("high", "高", "画质优先"),
                        ("best", "最高", "接近无损"),
                    ] {
                        if quality_tile(ui, key, title, sub, st.opts.quality == key, tw).clicked() {
                            st.opts.quality = key.to_string();
                        }
                    }
                });

                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    field_caption(ui, "分辨率");
                    if st.opts.scale_mode == "custom" && st.scale_manual {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.spacing_mut().item_spacing.x = 5.0;
                            let mut w = st.opts.width;
                            let mut h = st.opts.height;
                            ui.label(theme::rich("像素", theme::regular(10.3), theme::text_3()));
                            if ui
                                .add_sized([70.0, 22.0], DragValue::new(&mut h).range(16..=7680).speed(1.0).fixed_decimals(0))
                                .changed()
                            {
                                st.opts.height = h.max(16);
                            }
                            ui.label(theme::rich("×", theme::regular(11.2), theme::text_2()));
                            if ui
                                .add_sized([70.0, 22.0], DragValue::new(&mut w).range(16..=7680).speed(1.0).fixed_decimals(0))
                                .changed()
                            {
                                st.opts.width = w.max(16);
                            }
                            ui.label(theme::rich("宽", theme::regular(10.3), theme::text_3()));
                        });
                    }
                });
                ui.add_space(3.0);
                let scale_items: [(&str, bool, &str); 5] = [
                    ("保持原尺寸", true, "保持源视频分辨率，不缩放"),
                    ("1080p", true, "缩放到 1920 × 1080"),
                    ("720p", true, "缩放到 1280 × 720"),
                    ("480p", true, "缩放到 854 × 480"),
                    ("自定义", true, "手动输入宽高"),
                ];
                let sel_scale = if st.opts.scale_mode != "custom" {
                    0
                } else if st.scale_manual {
                    4
                } else {
                    match (st.opts.width, st.opts.height) {
                        (1920, 1080) => 1,
                        (1280, 720) => 2,
                        (854, 480) => 3,
                        _ => 4,
                    }
                };
                if let Some(i) = segmented(ui, "scale", &scale_items, sel_scale, ui.available_width()) {
                    match i {
                        0 => {
                            st.opts.scale_mode = "keep".into();
                            st.opts.width = 0;
                            st.opts.height = 0;
                            st.scale_manual = false;
                        }
                        1..=3 => {
                            let (pw, ph) = [(1920u32, 1080u32), (1280, 720), (854, 480)][i - 1];
                            st.opts.scale_mode = "custom".into();
                            st.opts.width = pw;
                            st.opts.height = ph;
                            st.scale_manual = false;
                        }
                        _ => {
                            st.opts.scale_mode = "custom".into();
                            st.scale_manual = true;
                            if st.opts.width < 16 || st.opts.height < 16 {
                                st.opts.width = 1920;
                                st.opts.height = 1080;
                            }
                        }
                    }
                }
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    field_caption(ui, "帧率");
                    if st.opts.fps_mode == "custom" && st.fps_manual {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.spacing_mut().item_spacing.x = 5.0;
                            let mut fps = st.opts.fps;
                            ui.label(theme::rich("fps", theme::regular(10.3), theme::text_3()));
                            if ui
                                .add_sized([74.0, 22.0], DragValue::new(&mut fps).range(1.0..=240.0).speed(0.01).max_decimals(3))
                                .changed()
                            {
                                st.opts.fps = fps.clamp(1.0, 240.0);
                            }
                        });
                    }
                });
                ui.add_space(3.0);
                let fps_items: [(&str, bool, &str); 6] = [
                    ("保持原帧率", true, "保持源视频帧率"),
                    ("23.976", true, "电影常用帧率"),
                    ("25", true, "PAL 常用帧率"),
                    ("30", true, "网络视频常用帧率"),
                    ("60", true, "高帧率"),
                    ("自定义", true, "手动输入帧率"),
                ];
                let sel_fps = if st.opts.fps_mode != "custom" {
                    0
                } else if st.fps_manual {
                    5
                } else {
                    let f = st.opts.fps;
                    if (f - 23.976).abs() < 0.02 {
                        1
                    } else if (f - 25.0).abs() < 0.02 {
                        2
                    } else if (f - 30.0).abs() < 0.02 {
                        3
                    } else if (f - 60.0).abs() < 0.02 {
                        4
                    } else {
                        5
                    }
                };
                if let Some(i) = segmented(ui, "fps", &fps_items, sel_fps, ui.available_width()) {
                    match i {
                        0 => {
                            st.opts.fps_mode = "keep".into();
                            st.opts.fps = 0.0;
                            st.fps_manual = false;
                        }
                        1..=4 => {
                            st.opts.fps_mode = "custom".into();
                            st.opts.fps = [23.976f64, 25.0, 30.0, 60.0][i - 1];
                            st.fps_manual = false;
                        }
                        _ => {
                            st.opts.fps_mode = "custom".into();
                            st.fps_manual = true;
                            if st.opts.fps <= 0.0 {
                                st.opts.fps = 30.0;
                            }
                        }
                    }
                }
            });

            ui.add_space(6.0);

            option_card(ui, "变速与画面", "", |ui| {
                field_caption(ui, "播放速度（画面与音频同步变速）");
                ui.add_space(3.0);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(5.0, 3.0);
                    for (v, label) in [(0.5f64, "0.5×"), (0.75, "0.75×"), (1.0, "1×"), (1.5, "1.5×"), (2.0, "2×")] {
                        if radio_chip(ui, &format!("spd_{v}"), (st.opts.speed - v).abs() < 0.001, label, true, "").clicked() {
                            st.opts.speed = v;
                        }
                    }
                    ui.add_sized(
                        [68.0, 24.0],
                        DragValue::new(&mut st.opts.speed).range(0.1..=8.0).speed(0.05).max_decimals(2).suffix("×"),
                    );
                });
                ui.add_space(7.0);
                field_caption(ui, "旋转与翻转");
                ui.add_space(3.0);
                let rot_items: [(&str, bool, &str); 4] =
                    [("不旋转", true, ""), ("顺时针 90°", true, ""), ("旋转 180°", true, ""), ("逆时针 90°", true, "")];
                let rot_sel = match st.opts.rotate.as_str() {
                    "90" => 1,
                    "180" => 2,
                    "270" => 3,
                    _ => 0,
                };
                if let Some(i) = segmented(ui, "v_rot", &rot_items, rot_sel, ui.available_width()) {
                    st.opts.rotate = ["none", "90", "180", "270"][i].into();
                }
                let flip_items: [(&str, bool, &str); 3] = [("不翻转", true, ""), ("水平翻转", true, ""), ("垂直翻转", true, "")];
                let flip_sel = match st.opts.flip.as_str() {
                    "h" => 1,
                    "v" => 2,
                    _ => 0,
                };
                if let Some(i) = segmented(ui, "v_flip", &flip_items, flip_sel, ui.available_width()) {
                    st.opts.flip = ["none", "h", "v"][i].into();
                }
                ui.add_space(7.0);
                field_caption(ui, "画面裁切（宽 / 高填 0 表示不裁切）");
                ui.add_space(3.0);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(4.0, 3.0);
                    ui.label(theme::rich("宽", theme::regular(10.6), theme::text_3()));
                    ui.add_sized([58.0, 22.0], DragValue::new(&mut st.opts.crop_w).range(0..=7680).speed(1.0));
                    ui.label(theme::rich("高", theme::regular(10.6), theme::text_3()));
                    ui.add_sized([58.0, 22.0], DragValue::new(&mut st.opts.crop_h).range(0..=7680).speed(1.0));
                    ui.label(theme::rich("X", theme::regular(10.6), theme::text_3()));
                    ui.add_sized([54.0, 22.0], DragValue::new(&mut st.opts.crop_x).range(0..=7680).speed(1.0));
                    ui.label(theme::rich("Y", theme::regular(10.6), theme::text_3()));
                    ui.add_sized([54.0, 22.0], DragValue::new(&mut st.opts.crop_y).range(0..=7680).speed(1.0));
                });
                ui.add_space(6.0);
                check_box(ui, &mut st.opts.hdr_to_sdr, "HDR 转 SDR（bt2020 → bt709 色调映射，仅 HDR 源生效）");
            });
        });

        ui.add_space(12.0);

        // ══════════ 右列：音频 + 字幕 + 高级 ══════════
        ui.vertical(|ui| {
            ui.set_width(col_w);
            ui.spacing_mut().item_spacing = vec2(6.0, 0.0);

            option_card(ui, "音频", "", |ui| {
                let cur = st.opts.audio_mode.clone();
                let mode_idx = match cur.as_str() {
                    "copy" => 1,
                    "none" => 2,
                    _ => 0,
                };
                let items: [(&str, bool, &str); 3] = [
                    ("重新编码", true, "转换成兼容性最好的 AAC（可选其它编码）"),
                    ("直接复制", true, "原样保留音轨，不重新编码，最快"),
                    ("无音频", true, "输出静音视频"),
                ];
                if let Some(i) = segmented(ui, "audio_mode", &items, mode_idx, ui.available_width()) {
                    st.opts.audio_mode = ["encode", "copy", "none"][i].into();
                }
                if st.opts.audio_mode == "encode" {
                    ui.add_space(7.0);
                    let lossless = matches!(st.opts.audio_codec.as_str(), "flac" | "pcm_s16le");
                    ui.horizontal_top(|ui| {
                        ui.spacing_mut().item_spacing.x = 10.0;
                        ui.vertical(|ui| {
                            field_caption(ui, "音频编码");
                            ui.add_space(3.0);
                            let audio_codecs = [
                                ("aac", "AAC（推荐）"),
                                ("mp3", "MP3"),
                                ("flac", "FLAC（无损）"),
                                ("pcm_s16le", "WAV / PCM 16-bit"),
                                ("libvorbis", "OGG Vorbis"),
                                ("wmav2", "WMA"),
                            ];
                            let codec_opts: Vec<SelectOption> = audio_codecs
                                .iter()
                                .map(|(key, label)| SelectOption::new(*label, st.opts.audio_codec == *key))
                                .collect();
                            if let Some(idx) = select_box(
                                ui,
                                "ff_opt_audio_codec",
                                audio_codec_label(&st.opts.audio_codec),
                                152.0,
                                250.0,
                                &codec_opts,
                            ) {
                                st.opts.audio_codec = audio_codecs[idx].0.to_string();
                            }
                        });
                        ui.vertical(|ui| {
                            field_caption(ui, "码率");
                            ui.add_space(3.0);
                            if lossless {
                                ui.label(theme::rich("无损编码，无需码率", theme::regular(11.0), theme::text_3()));
                            } else {
                                let cur_br = if st.opts.audio_bitrate.is_empty() {
                                    "自动".to_string()
                                } else {
                                    st.opts.audio_bitrate.clone()
                                };
                                const BRS: [&str; 6] = ["64k", "96k", "128k", "192k", "256k", "320k"];
                                let mut br_opts = vec![SelectOption::new("自动", st.opts.audio_bitrate.is_empty())];
                                for b in BRS {
                                    br_opts.push(SelectOption::new(b, st.opts.audio_bitrate == b));
                                }
                                if let Some(idx) = select_box(ui, "ff_opt_audio_bitrate", &cur_br, 88.0, 150.0, &br_opts) {
                                    st.opts.audio_bitrate = if idx == 0 { String::new() } else { BRS[idx - 1].to_string() };
                                }
                            }
                        });
                    });
                    ui.add_space(7.0);
                    field_caption(ui, "音量");
                    ui.add_space(3.0);
                    let vol_sel = match st.opts.volume_mode.as_str() {
                        "normalize" => 1,
                        "boost" => 2,
                        _ => 0,
                    };
                    let vol_items: [(&str, bool, &str); 3] = [
                        ("保持原音量", true, ""),
                        ("响度标准化", true, "EBU R128 -16 LUFS，适合各平台统一响度"),
                        ("手动增益", true, "按 dB 放大或衰减"),
                    ];
                    if let Some(i) = segmented(ui, "v_vol", &vol_items, vol_sel, ui.available_width()) {
                        st.opts.volume_mode = ["keep", "normalize", "boost"][i].into();
                    }
                    if st.opts.volume_mode == "boost" {
                        ui.add_space(3.0);
                        ui.horizontal(|ui| {
                            ui.label(theme::rich("增益", theme::regular(10.6), theme::text_3()));
                            ui.add_sized(
                                [72.0, 22.0],
                                DragValue::new(&mut st.opts.volume_db).range(-30.0..=30.0).speed(0.5).max_decimals(1).suffix(" dB"),
                            );
                            ui.label(theme::rich("正数放大，负数衰减", theme::regular(10.3), theme::text_3()));
                        });
                    }
                    ui.add_space(5.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = vec2(5.0, 2.0);
                        ui.label(theme::rich("淡入", theme::regular(10.6), theme::text_3()));
                        ui.add_sized([58.0, 22.0], DragValue::new(&mut st.opts.audio_fade_in).range(0.0..=60.0).speed(0.1).max_decimals(1).suffix(" s"));
                        ui.label(theme::rich("淡出", theme::regular(10.6), theme::text_3()));
                        ui.add_sized([58.0, 22.0], DragValue::new(&mut st.opts.audio_fade_out).range(0.0..=60.0).speed(0.1).max_decimals(1).suffix(" s"));
                        ui.label(theme::rich("0 = 不处理", theme::regular(10.3), theme::text_3()));
                    });
                } else if st.opts.audio_mode == "copy" {
                    ui.add_space(5.0);
                    ui.add(
                        Label::new(theme::rich(
                            "直接复制最快，但要求源音轨与目标格式兼容；不兼容时请改选「重新编码」。",
                            theme::regular(10.3),
                            theme::text_3(),
                        ))
                        .wrap(),
                    );
                }
                if st.opts.audio_mode != "none" {
                    ui.add_space(6.0);
                    let no_tracks = matches!(media.as_ref(), Some(m) if m.audios().is_empty());
                    if no_tracks {
                        ui.add(
                            Label::new(theme::rich("未检测到音轨（输出将没有声音）", theme::regular(11.0), theme::warn())).wrap(),
                        );
                    } else {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 8.0;
                            ui.label(theme::rich("音轨", theme::regular(11.2), theme::text_2()));
                            audio_track_combo(ui, &mut st.opts.audio_index, media.as_ref(), 362.0);
                        });
                    }
                }
            });

            ui.add_space(6.0);

            option_card(ui, "字幕", "", |ui| {
                let soft_ok = matches!(st.opts.container.as_str(), "mkv" | "webm" | "mp4" | "mov");
                let cur = st.opts.subtitle_mode.clone();
                let mode_idx = match cur.as_str() {
                    "copy" => 1,
                    "burn" => 2,
                    _ => 0,
                };
                let copy_tip = if soft_ok {
                    "把字幕轨原样封装进输出文件（不重新编码画面，可随时开关）"
                } else {
                    "当前视频格式不支持软字幕（仅 MP4 / MKV / MOV / WebM 支持）"
                };
                let items: [(&str, bool, &str); 3] = [
                    ("不处理", true, "不读取、不输出字幕"),
                    ("保留软字幕", soft_ok, copy_tip),
                    ("烧录进画面", true, "把文本字幕永久压进画面（只支持 SRT / ASS / VTT 等文本字幕）"),
                ];
                if let Some(i) = segmented(ui, "sub_mode", &items, mode_idx, ui.available_width()) {
                    st.opts.subtitle_mode = ["none", "copy", "burn"][i].into();
                }
                if st.opts.subtitle_mode != "none" {
                    ui.add_space(6.0);
                    let no_subs = matches!(media.as_ref(), Some(m) if m.subtitles().is_empty());
                    if no_subs {
                        ui.add(
                            Label::new(theme::rich("未检测到字幕轨（该任务将跳过字幕处理）", theme::regular(11.0), theme::warn())).wrap(),
                        );
                    } else {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 8.0;
                            ui.label(theme::rich("字幕轨", theme::regular(11.2), theme::text_2()));
                            subtitle_track_combo(ui, &mut st.opts.subtitle_index, media.as_ref(), 352.0);
                        });
                    }
                    let (text, color) = if st.opts.subtitle_mode == "burn" {
                        match burn_subtitle_warning(media.as_ref(), st.opts.subtitle_index) {
                            Some(w) => (w.to_string(), theme::warn()),
                            None => (
                                "把字幕永久压进画面（只支持 SRT / ASS / VTT 等文本字幕，速度比软字幕慢）。".to_string(),
                                theme::text_3(),
                            ),
                        }
                    } else {
                        ("字幕轨会原样封装进输出文件，不重新编码画面。".to_string(), theme::text_3())
                    };
                    ui.add_space(5.0);
                    ui.add(Label::new(theme::rich(text, theme::regular(10.3), color)).wrap());
                    if st.opts.subtitle_mode == "burn" {
                        ui.add_space(7.0);
                        field_caption(ui, "烧录样式");
                        ui.add_space(3.0);
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = vec2(5.0, 3.0);
                            ui.label(theme::rich("字体", theme::regular(10.6), theme::text_3()));
                            let installed_fonts = crate::fonts::installed_families_ref();
                            if let Some(f) = font_select(ui, "ff_sub_font", &st.opts.sub_font_name, 158.0, installed_fonts) {
                                st.opts.sub_font_name = f;
                            }
                            ui.label(theme::rich("字号", theme::regular(10.6), theme::text_3()));
                            ui.add_sized([48.0, 22.0], DragValue::new(&mut st.opts.sub_font_size).range(6..=120).speed(1.0));
                            ui.label(theme::rich("位置", theme::regular(10.6), theme::text_3()));
                            let pos_opts: Vec<SelectOption> = [("bottom", "底部"), ("middle", "居中"), ("top", "顶部")]
                                .iter()
                                .map(|(k, l)| SelectOption::new(*l, st.opts.sub_align == *k))
                                .collect();
                            let pos_label = match st.opts.sub_align.as_str() {
                                "top" => "顶部",
                                "middle" => "居中",
                                _ => "底部",
                            };
                            if let Some(idx) = select_box(ui, "ff_sub_align", pos_label, 66.0, 130.0, &pos_opts) {
                                st.opts.sub_align = ["bottom", "middle", "top"][idx].to_string();
                            }
                        });
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = vec2(5.0, 3.0);
                            ui.label(theme::rich("描边", theme::regular(10.6), theme::text_3()));
                            ui.add_sized([50.0, 22.0], DragValue::new(&mut st.opts.sub_outline).range(0.0..=8.0).speed(0.1).max_decimals(2));
                            ui.label(theme::rich("阴影", theme::regular(10.6), theme::text_3()));
                            ui.add_sized([50.0, 22.0], DragValue::new(&mut st.opts.sub_shadow).range(0.0..=8.0).speed(0.1).max_decimals(1));
                            ui.label(theme::rich("下边距", theme::regular(10.6), theme::text_3()));
                            ui.add_sized([54.0, 22.0], DragValue::new(&mut st.opts.sub_margin_v).range(0..=600).speed(1.0).suffix(" px"));
                            ui.label(theme::rich("时间偏移", theme::regular(10.6), theme::text_3()));
                            ui.add_sized([76.0, 22.0], DragValue::new(&mut st.opts.sub_delay_ms).range(-60000..=60000).speed(10.0).suffix(" ms"));
                        });
                        ui.label(theme::rich(
                            "时间偏移：正数让字幕延后出现，负数提前（例如音画差 200ms 就填 200）。",
                            theme::regular(10.2),
                            theme::text_3(),
                        ));
                    }
                }
            });

            ui.add_space(6.0);

            option_card(ui, "高级", "", |ui| {
                check_box(ui, &mut st.opts.strip_metadata, "清除元数据（标题 / 作者 / 章节等）");
                ui.add_space(5.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 5.0;
                    ui.label(theme::rich("裁剪", theme::regular(11.2), theme::text_2()));
                    ui.label(theme::rich("开始", theme::regular(10.6), theme::text_3()));
                    ui.add_sized(
                        [64.0, 24.0],
                        DragValue::new(&mut st.opts.start_time).range(0.0..=864000.0).speed(0.1).max_decimals(2).suffix(" s"),
                    );
                    ui.label(theme::rich("时长", theme::regular(10.6), theme::text_3()));
                    ui.add_sized(
                        [64.0, 24.0],
                        DragValue::new(&mut st.opts.duration).range(0.0..=864000.0).speed(0.1).max_decimals(2).suffix(" s"),
                    );
                    ui.label(theme::rich("0 = 不裁剪", theme::regular(10.3), theme::text_3()));
                });
            });
        });
    });
}

fn burn_subtitle_warning(media: Option<&MediaInfo>, index: usize) -> Option<&'static str> {
    let m = media?;
    let tracks = m.subtitles();
    let s = tracks.get(index)?;
    let c = s.codec.to_ascii_lowercase();
    if c.contains("pgs") || c.contains("dvd_subtitle") || c.contains("dvb_subtitle") || c.contains("xsub") {
        Some("所选字幕轨是图形字幕（PGS / VobSub），无法烧录；请改选文本字幕轨，或改用「保留软字幕」。")
    } else {
        None
    }
}

// ───────────────────────────── 输出配置：音频 ─────────────────────────────

fn render_audio_options(ui: &mut Ui, st: &mut OptionsState) {
    option_card(ui, "输出格式", "", |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
            for f in AUDIO_FORMATS {
                if radio_chip(ui, f.key, st.audio_fmt == f.key, f.label, true, "").clicked() {
                    st.audio_fmt = f.key.to_string();
                }
            }
        });
        let def = audio_by_key(&st.audio_fmt);
        if def.default_bitrate.is_empty() {
            st.opts.audio_bitrate.clear();
        } else if st.opts.audio_bitrate.is_empty() {
            st.opts.audio_bitrate = def.default_bitrate.to_string();
        }
        ui.add_space(9.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            field_caption(ui, "编码器");
            ui.label(theme::rich(def.codec, theme::mono(11.6), theme::text()));
            ui.label(theme::rich(
                if def.default_bitrate.is_empty() { "无损格式" } else { "有损格式，可选码率" },
                theme::regular(10.3),
                theme::text_3(),
            ));
        });
    });

    let def = audio_by_key(&st.audio_fmt);
    if !def.default_bitrate.is_empty() {
        ui.add_space(10.0);
        option_card(ui, "码率", "越大音质越好、体积越大", |ui| {
            const BRS: [&str; 6] = ["64k", "96k", "128k", "192k", "256k", "320k"];
            let sel = BRS.iter().position(|b| *b == st.opts.audio_bitrate).unwrap_or(2);
            let items: Vec<(&str, bool, &str)> = BRS.iter().map(|b| (*b, true, "")).collect();
            if let Some(i) = segmented(ui, "audio_br", &items, sel, ui.available_width()) {
                st.opts.audio_bitrate = BRS[i].to_string();
            }
        });
    }

    ui.add_space(10.0);
    option_card(ui, "截取与音量", "", |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(5.0, 3.0);
            ui.label(theme::rich("开始", theme::regular(10.6), theme::text_3()));
            ui.add_sized(
                [62.0, 22.0],
                DragValue::new(&mut st.opts.start_time).range(0.0..=864000.0).speed(0.1).max_decimals(2).suffix(" s"),
            );
            ui.label(theme::rich("时长", theme::regular(10.6), theme::text_3()));
            ui.add_sized(
                [62.0, 22.0],
                DragValue::new(&mut st.opts.duration).range(0.0..=864000.0).speed(0.1).max_decimals(2).suffix(" s"),
            );
            ui.label(theme::rich("时长 0 = 到结尾", theme::regular(10.3), theme::text_3()));
        });
        ui.add_space(7.0);
        field_caption(ui, "音量");
        ui.add_space(3.0);
        let vol_sel = match st.opts.volume_mode.as_str() {
            "normalize" => 1,
            "boost" => 2,
            _ => 0,
        };
        let vol_items: [(&str, bool, &str); 3] = [
            ("保持原音量", true, ""),
            ("响度标准化", true, "EBU R128 -16 LUFS"),
            ("手动增益", true, "按 dB 放大或衰减"),
        ];
        if let Some(i) = segmented(ui, "a_vol", &vol_items, vol_sel, ui.available_width()) {
            st.opts.volume_mode = ["keep", "normalize", "boost"][i].into();
        }
        if st.opts.volume_mode == "boost" {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.label(theme::rich("增益", theme::regular(10.6), theme::text_3()));
                ui.add_sized(
                    [72.0, 22.0],
                    DragValue::new(&mut st.opts.volume_db).range(-30.0..=30.0).speed(0.5).max_decimals(1).suffix(" dB"),
                );
            });
        }
        ui.add_space(5.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(5.0, 2.0);
            ui.label(theme::rich("淡入", theme::regular(10.6), theme::text_3()));
            ui.add_sized([58.0, 22.0], DragValue::new(&mut st.opts.audio_fade_in).range(0.0..=60.0).speed(0.1).max_decimals(1).suffix(" s"));
            ui.label(theme::rich("淡出", theme::regular(10.6), theme::text_3()));
            ui.add_sized([58.0, 22.0], DragValue::new(&mut st.opts.audio_fade_out).range(0.0..=60.0).speed(0.1).max_decimals(1).suffix(" s"));
            ui.label(theme::rich("0 = 不处理", theme::regular(10.3), theme::text_3()));
        });
    });

    ui.add_space(10.0);
    let media_snapshot = st.media.clone();
    option_card(ui, "音轨与无损", "", |ui| {
        check_box(ui, &mut st.opts.audio_lossless, "无损切割（直接复制音频流，不重新编码）");
        ui.label(theme::rich(
            "最快且不损音质；要求源音轨与输出格式兼容（例如 MP3 → MP3、FLAC → FLAC、WAV → WAV）。",
            theme::regular(10.2),
            theme::text_3(),
        ));
        ui.add_space(6.0);
        check_box(ui, &mut st.opts.audio_all_tracks, "多音轨视频：每条音轨分别导出为一个文件");
        let n_audio = media_snapshot.as_ref().map(|m| m.audios().len()).unwrap_or(0);
        if n_audio > 1 {
            ui.add_space(6.0);
            if st.opts.audio_all_tracks {
                ui.label(theme::rich(
                    format!("检测到 {n_audio} 条音轨，将分别输出为「原名_音轨1」「原名_音轨2」…"),
                    theme::regular(10.4),
                    theme::text_2(),
                ));
            } else {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    ui.label(theme::rich(format!("主音轨（共 {n_audio} 条）"), theme::regular(11.0), theme::text_2()));
                    audio_track_combo(ui, &mut st.opts.audio_index, media_snapshot.as_ref(), 300.0);
                });
            }
        }
    });

    ui.add_space(8.0);
    note_box(
        ui,
        &[(
            "音频模式会提取视频中的音频流并转换成目标格式（视频画面会被去掉）。纯音频文件同样适用；默认使用第一条音轨，可按需截取片段、调整音量或加淡入淡出。"
                .to_string(),
            theme::text_3(),
        )],
    );
}

// ───────────────────────────── 输出配置：图片 ─────────────────────────────

fn render_image_options(ui: &mut Ui, st: &mut OptionsState) {
    option_card(ui, "输出格式", "", |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
            for f in IMAGE_FORMATS {
                if radio_chip(ui, f.key, st.image_fmt == f.key, f.label, true, "").clicked() {
                    st.image_fmt = f.key.to_string();
                }
            }
        });
    });

    let def = image_by_key(&st.image_fmt);
    ui.add_space(10.0);
    option_card(ui, "画质", "越高越清晰，体积也越大", |ui| {
        let has_q = def.quality_arg.is_some();
        if has_q {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(5.0, 3.0);
                for (v, label) in [(0u32, "默认"), (60, "60"), (75, "75"), (85, "85"), (95, "95")] {
                    if radio_chip(ui, &format!("iq_{v}"), st.opts.image_quality == v, label, true, "").clicked() {
                        st.opts.image_quality = v;
                    }
                }
                ui.add_sized([64.0, 24.0], DragValue::new(&mut st.opts.image_quality).range(0..=100).speed(1.0));
                ui.label(theme::rich("0 = 默认", theme::regular(10.2), theme::text_3()));
            });
        } else {
            let text = if def.extra_args.is_empty() {
                "该格式为无损编码，使用默认参数".to_string()
            } else {
                def.extra_args.join(" ")
            };
            ui.label(theme::rich(text, theme::mono(11.0), theme::text_2()));
        }
    });

    ui.add_space(10.0);
    option_card(ui, "尺寸与画面", "", |ui| {
        field_caption(ui, "缩放（宽 / 高填 0 表示该边按原比例；两边都 0 = 保持原尺寸）");
        ui.add_space(3.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(5.0, 3.0);
            ui.label(theme::rich("宽", theme::regular(10.6), theme::text_3()));
            ui.add_sized([62.0, 22.0], DragValue::new(&mut st.opts.image_width).range(0..=16384).speed(1.0));
            ui.label(theme::rich("高", theme::regular(10.6), theme::text_3()));
            ui.add_sized([62.0, 22.0], DragValue::new(&mut st.opts.image_height).range(0..=16384).speed(1.0));
            if dialog_btn(ui, "保持原尺寸", BtnKind::Normal, st.opts.image_width > 0 || st.opts.image_height > 0, 78.0)
                .clicked()
            {
                st.opts.image_width = 0;
                st.opts.image_height = 0;
            }
        });
        ui.add_space(7.0);
        field_caption(ui, "旋转与翻转");
        ui.add_space(3.0);
        let rot_items: [(&str, bool, &str); 4] =
            [("不旋转", true, ""), ("顺时针 90°", true, ""), ("旋转 180°", true, ""), ("逆时针 90°", true, "")];
        let rot_sel = match st.opts.image_rotate.as_str() {
            "90" => 1,
            "180" => 2,
            "270" => 3,
            _ => 0,
        };
        if let Some(i) = segmented(ui, "img_rot", &rot_items, rot_sel, ui.available_width()) {
            st.opts.image_rotate = ["none", "90", "180", "270"][i].into();
        }
        let flip_items: [(&str, bool, &str); 3] = [("不翻转", true, ""), ("水平翻转", true, ""), ("垂直翻转", true, "")];
        let flip_sel = match st.opts.image_flip.as_str() {
            "h" => 1,
            "v" => 2,
            _ => 0,
        };
        if let Some(i) = segmented(ui, "img_flip", &flip_items, flip_sel, ui.available_width()) {
            st.opts.image_flip = ["none", "h", "v"][i].into();
        }
        ui.add_space(7.0);
        check_box(ui, &mut st.opts.image_thumb, "生成缩略图（长边 320px，文件名自动加 _thumb，优先于上面的宽高）");
    });

    ui.add_space(8.0);
    note_box(
        ui,
        &[(
            "图片转换默认保持原始像素尺寸；可按需缩放、旋转翻转、压画质或生成 320px 缩略图。目标格式不支持透明通道时会自动转为不透明背景。"
                .to_string(),
            theme::text_3(),
        )],
    );
}

// ───────────────────────────── 音轨 / 字幕轨下拉 ─────────────────────────────

fn audio_track_combo(ui: &mut Ui, index: &mut usize, media: Option<&MediaInfo>, width: f32) {
    match media {
        Some(m) => {
            let tracks: Vec<&StreamInfo> = m.audios();
            if *index >= tracks.len() {
                *index = 0;
            }
            let labels: Vec<String> = tracks.iter().enumerate().map(|(i, s)| describe_track(s, i)).collect();
            let sel = *index;
            let selected_text = labels.get(sel).cloned().unwrap_or_default();
            let opts: Vec<SelectOption> = labels.iter().enumerate().map(|(i, l)| SelectOption::new(l, i == sel)).collect();
            if let Some(i) = select_box(ui, "ff_opt_audio_track", &selected_text, width, 460.0, &opts) {
                *index = i;
            }
        }
        None => {
            let sel = *index;
            let selected_text = format!("音轨 #{}（越界自动回退第一条）", sel + 1);
            let opts: Vec<SelectOption> = (0..8).map(|i| SelectOption::new(format!("音轨 #{}", i + 1), sel == i)).collect();
            if let Some(i) = select_box(ui, "ff_opt_audio_track_num", &selected_text, width, 240.0, &opts) {
                *index = i;
            }
        }
    }
}

fn subtitle_track_combo(ui: &mut Ui, index: &mut usize, media: Option<&MediaInfo>, width: f32) {
    match media {
        Some(m) => {
            let tracks: Vec<&StreamInfo> = m.subtitles();
            if *index >= tracks.len() {
                *index = 0;
            }
            let labels: Vec<String> = tracks
                .iter()
                .enumerate()
                .map(|(i, s)| describe_track(s, i))
                .collect();
            let sel = *index;
            let selected_text = labels.get(sel).cloned().unwrap_or_default();
            let opts: Vec<SelectOption> = labels.iter().enumerate().map(|(i, l)| SelectOption::new(l, i == sel)).collect();
            if let Some(i) = select_box(ui, "ff_opt_sub_track", &selected_text, width, 460.0, &opts) {
                *index = i;
            }
        }
        None => {
            let sel = *index;
            let selected_text = format!("字幕轨 #{}", sel + 1);
            let opts: Vec<SelectOption> = (0..8).map(|i| SelectOption::new(format!("字幕轨 #{}", i + 1), sel == i)).collect();
            if let Some(i) = select_box(ui, "ff_opt_sub_track_num", &selected_text, width, 220.0, &opts) {
                *index = i;
            }
        }
    }
}

// ───────────────────────────── 文案辅助 ─────────────────────────────

fn family_label(key: &str) -> &'static str {
    match key {
        "" => "自动（推荐）",
        "cpu" => "仅 CPU（软件编码）",
        "nvenc" => "NVIDIA NVENC",
        "amf" => "AMD AMF",
        "qsv" => "Intel QSV",
        "mf" => "Media Foundation",
        _ => "自动（推荐）",
    }
}

fn audio_mode_label(key: &str) -> &'static str {
    match key {
        "copy" => "直接复制",
        "none" => "无音频",
        _ => "重新编码",
    }
}

fn audio_codec_label(key: &str) -> &'static str {
    match key {
        "aac" => "AAC（推荐）",
        "mp3" => "MP3",
        "flac" => "FLAC（无损）",
        "pcm_s16le" => "WAV / PCM 16-bit",
        "libvorbis" => "OGG Vorbis",
        "wmav2" => "WMA",
        _ => "AAC（推荐）",
    }
}

fn quality_chip_label(key: &str) -> &'static str {
    match key {
        "low" => "低（体积小）",
        "high" => "高（画质优先）",
        "best" => "最高（接近无损）",
        _ => "中（推荐）",
    }
}

fn video_summary(o: &EncodeOptions) -> String {
    let mut s = format!(
        "{} / {} / {} / {} / 音频 {}",
        container_by_key(&o.container).label,
        o.video_encoder.to_ascii_uppercase(),
        quality_chip_label(&o.quality),
        family_label(&o.force_family),
        audio_mode_label(&o.audio_mode)
    );
    if o.scale_mode == "custom" {
        s.push_str(&format!(" / {}×{}", o.width, o.height));
    }
    if o.fps_mode == "custom" && o.fps > 0.0 {
        s.push_str(&format!(" / {:.3} fps", o.fps));
    }
    s
}

fn audio_summary(fmt_key: &str, o: &EncodeOptions) -> String {
    let def = audio_by_key(fmt_key);
    let mut parts = vec![def.label.to_string()];
    if def.default_bitrate.is_empty() || o.audio_lossless {
        parts.push("无损".into());
    } else if o.audio_bitrate.is_empty() {
        parts.push("自动码率".into());
    } else {
        parts.push(o.audio_bitrate.clone());
    }
    parts.push(match o.volume_mode.as_str() {
        "normalize" => "响度标准化".into(),
        "boost" => format!("增益 {:+.1} dB", o.volume_db),
        _ => "保持原音量".into(),
    });
    if o.start_time > 0.0 || o.duration > 0.0 {
        parts.push(format!("截取 {:.1}s+{:.1}s", o.start_time, o.duration));
    }
    if o.audio_fade_in > 0.0 || o.audio_fade_out > 0.0 {
        parts.push("含淡入淡出".into());
    }
    if o.audio_all_tracks {
        parts.push("多音轨分别导出".into());
    }
    parts.join(" · ")
}

fn image_summary(fmt_key: &str, o: &EncodeOptions) -> String {
    let def = image_by_key(fmt_key);
    let mut parts = vec![def.label.to_string()];
    if def.quality_arg.is_some() {
        if o.image_quality == 0 {
            parts.push(format!("默认画质 {}", def.default_quality));
        } else {
            parts.push(format!("画质 {}", o.image_quality));
        }
    } else {
        parts.push("无损 / 默认参数".into());
    }
    let size = if o.image_thumb {
        "缩略图 320px".to_string()
    } else if o.image_width > 0 || o.image_height > 0 {
        let w = if o.image_width > 0 { o.image_width.to_string() } else { "自动".into() };
        let h = if o.image_height > 0 { o.image_height.to_string() } else { "自动".into() };
        format!("{w}×{h}")
    } else {
        "保持原尺寸".to_string()
    };
    parts.push(size);
    if o.image_rotate != "none" && !o.image_rotate.is_empty() {
        parts.push(format!("旋转 {}°", o.image_rotate));
    }
    if o.image_flip != "none" && !o.image_flip.is_empty() {
        parts.push(if o.image_flip == "h" { "水平翻转".into() } else { "垂直翻转".into() });
    }
    parts.join(" · ")
}
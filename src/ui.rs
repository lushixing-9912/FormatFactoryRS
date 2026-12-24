//! 主界面绘制：现代轻量桌面风（参照 Fluent 2 / Windows 11 几何规范 / Linear 的降噪与微反馈）。
//!
//! 布局：
//!   · 顶栏（48）：Logo 方块 + 标题 + 右侧「添加文件夹 / ＋添加文件」主操作 + 设置 / 关于图标；
//!   · 主区：空列表时是居中拖放卡片（图标 + 说明 + 添加入口）；有任务时是任务列表卡片
//!     （表头 → 行 hover / 选中态 → 选中后浮出的上下文操作条）；
//!   · 底部操作栏（60）：开始 / 停止主按钮、总进度与统计、右侧可点击的输出目录芯片 + 更改；
//!   · 最底状态条（26）：状态信息 + 硬件加速信息。
//!   · 快捷键：Enter 开始、Delete 删除所选、Ctrl+A 全选、Esc 取消选择、Ctrl+O 添加文件、Ctrl+, 设置。

use crate::app::FormatFactoryApp;
use crate::model::*;
use crate::theme;
use crate::util::*;
use eframe::egui::{
    self, pos2, vec2, Align, Align2, Color32, CornerRadius, CursorIcon, Frame, Id, Layout, Margin, Painter, Pos2,
    Rect, Response, ScrollArea, Sense, Shape, Stroke, StrokeKind, Ui,
};
use std::collections::HashSet;
use std::path::PathBuf;

#[derive(Clone, Copy, PartialEq, Eq)]
enum BtnKind {
    Primary,
    Secondary,
    Soft,
    Ghost,
    DangerSoft,
}

#[derive(Clone, Copy)]
enum BtnIcon {
    Play,
    Stop,
    Plus,
    Folder,
    OpenFolder,
    Gear,
    Question,
    Archive,
}

#[derive(Clone, Copy)]
enum RowAction {
    Options,
    Log,
    Retry,
    OpenOut,
    Delete,
    PauseToggle,
    Duplicate,
    MoveUp,
    MoveDown,
    ExtractSub(usize),
}

struct RowSnapshot {
    uid: u64,
    name: String,
    out_name: String,
    mode: Mode,
    state: TaskState,
    paused: bool,
    percent: f32,
    eta: Option<f64>,
    src_size: u64,
    dst: PathBuf,
    error: String,
    note: String,
    elapsed: f64,
    sub_tracks: Vec<String>,
    preflight_note: String,
}

pub fn draw_main(app: &mut FormatFactoryApp, ui: &mut Ui) {
    let ctx = ui.ctx().clone();
    handle_window_edges(&ctx);
    handle_shortcuts(app, &ctx);
    draw_header(app, ui);
    draw_status_strip(app, ui);
    draw_bottom_bar(app, ui);
    draw_center(app, ui);
    draw_window_border(&ctx);
    draw_overlay(&ctx);
}

// ───────────────────────────── 无边框窗口：边缘缩放 / 自绘窗口按钮 ─────────────────────────────

/// 无边框窗口四周 5px 内：切换缩放光标，按下即交给系统进行拖拽缩放。
fn handle_window_edges(ctx: &egui::Context) {
    if ctx.input(|i| i.viewport().maximized.unwrap_or(false)) {
        return;
    }
    let rect = ctx.content_rect();
    let Some(pos) = ctx.input(|i| i.pointer.hover_pos()) else { return };
    let z = 5.0;
    let left = pos.x <= rect.left() + z;
    let right = pos.x >= rect.right() - z;
    let top = pos.y <= rect.top() + z;
    let bottom = pos.y >= rect.bottom() - z;
    if !(left || right || top || bottom) {
        return;
    }
    use egui::{CursorIcon as CI, ResizeDirection as RD};
    let (dir, cursor) = match (left, right, top, bottom) {
        (true, _, true, _) => (RD::NorthWest, CI::ResizeNwSe),
        (_, true, true, _) => (RD::NorthEast, CI::ResizeNeSw),
        (true, _, _, true) => (RD::SouthWest, CI::ResizeNeSw),
        (_, true, _, true) => (RD::SouthEast, CI::ResizeNwSe),
        (true, _, _, _) => (RD::West, CI::ResizeHorizontal),
        (_, true, _, _) => (RD::East, CI::ResizeHorizontal),
        (_, _, true, _) => (RD::North, CI::ResizeVertical),
        _ => (RD::South, CI::ResizeVertical),
    };
    ctx.set_cursor_icon(cursor);
    if ctx.input(|i| i.pointer.any_pressed()) {
        ctx.send_viewport_cmd(egui::ViewportCommand::BeginResize(dir));
    }
}

/// 无边框且未最大化时，沿窗口内缘画 1px 细边，避免白底窗口和浅色背景糊成一片。
fn draw_window_border(ctx: &egui::Context) {
    if ctx.input(|i| i.viewport().maximized.unwrap_or(false)) {
        return;
    }
    let rect = ctx.content_rect();
    let p = ctx.layer_painter(egui::LayerId::new(egui::Order::Middle, Id::new("ff_window_border")));
    p.rect_stroke(rect, CornerRadius::ZERO, Stroke::new(1.0, theme::border_strong()), StrokeKind::Inside);
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum WinIcon {
    Min,
    Max,
    Restore,
    Close,
}

/// 自绘窗口控制按钮：平时透明，悬停淡底 + 图标变深/变亮，关闭按钮悬停渐变成危险红；按下微缩；
/// 图标也有微动效：最小化横线收短、最大化方框轻弹、关闭 X 旋转 90°。
fn win_button(ui: &mut Ui, kind: WinIcon, on_dark: bool) -> Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(42.0, 30.0), Sense::click());
    let hovered = resp.hovered();
    let pressed = resp.is_pointer_button_down_on();
    let th = ui.ctx().animate_bool_with_time(resp.id.with("h"), hovered, 0.10);
    let tp = ui.ctx().animate_bool_with_time(resp.id.with("p"), pressed, 0.05);
    let is_close = kind == WinIcon::Close;
    let r = rect.shrink2(vec2(1.0, 0.0));
    let base = if on_dark { theme::ink() } else { theme::surface() };
    let bg = if is_close {
        if pressed {
            theme::danger_btn_press()
        } else {
            theme::mix(base, theme::danger_btn(), th)
        }
    } else if pressed {
        if on_dark {
            theme::mix(theme::ink(), theme::accent_hover(), 0.45)
        } else {
            theme::mix(theme::surface(), theme::border_strong(), 1.0)
        }
    } else if on_dark {
        theme::mix(base, Color32::from_white_alpha(46), th)
    } else {
        theme::mix(theme::surface(), theme::surface_hover(), th)
    };
    let glow_col = if is_close { theme::danger_btn() } else if on_dark { theme::accent_hover() } else { theme::accent() };
    theme::glow(ui.painter(), r, 6, glow_col, th.max(tp) * 0.9);
    let p = ui.painter();
    if th > 0.01 || pressed {
        p.rect_filled(r, CornerRadius::same(theme::r_ctrl()), bg);
    }
    let fg = if is_close {
        theme::mix(if on_dark { theme::on_ink() } else { theme::text_2() }, theme::on_danger(), th)
    } else if on_dark {
        theme::mix(Color32::from_white_alpha(205), Color32::WHITE, th)
    } else {
        theme::mix(theme::text_2(), theme::ink(), th)
    };
    let c = r.center();
    let bounce = (th * std::f32::consts::FRAC_PI_2).sin();
    let s = (1.0 - 0.12 * tp) * (1.0 + 0.07 * bounce);
    let st = Stroke::new(1.5, fg);
    match kind {
        WinIcon::Min => {
            let half = 4.2 - 0.9 * bounce;
            let y = c.y + 3.6 * bounce;
            p.line_segment([pos2(c.x - half * s, y), pos2(c.x + half * s, y)], st);
        }
        WinIcon::Max => {
            let hr = Rect::from_center_size(c, vec2(9.6 * s, 9.6 * s));
            p.rect_stroke(hr, CornerRadius::same(1 + (bounce * 1.5) as u8), Stroke::new(1.3, fg), StrokeKind::Inside);
        }
        WinIcon::Restore => {
            let fr = Rect::from_min_size(
                pos2(c.x - 4.8 * s, c.y - 2.6 * s + 0.5 * bounce),
                vec2(7.4 * s, 7.4 * s),
            );
            p.rect_stroke(fr, CornerRadius::same(1), Stroke::new(1.3, fg), StrokeKind::Inside);
            let (x0, y0, x1, y1) = (c.x - 2.4 * s, c.y - 4.8 * s, c.x + 4.8 * s, c.y + 2.4 * s);
            p.add(Shape::line(
                vec![pos2(x0, fr.top()), pos2(x0, y0), pos2(x1, y0), pos2(x1, y1), pos2(fr.right(), y1)],
                Stroke::new(1.3, fg),
            ));
        }
        WinIcon::Close => {
            let ang = th * std::f32::consts::FRAC_PI_2;
            let (sa, ca) = ang.sin_cos();
            let arm = 4.6 * s;
            for (dx, dy) in [(1.0f32, 1.0f32), (1.0, -1.0)] {
                let (x, y) = (arm * dx, arm * dy);
                let rx = x * ca - y * sa;
                let ry = x * sa + y * ca;
                p.line_segment([pos2(c.x - rx, c.y - ry), pos2(c.x + rx, c.y + ry)], st);
            }
        }
    }
    theme::click_pulse(ui, resp.id, r, resp.clicked(), glow_col);
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

// ───────────────────────────── 基础绘制工具 ─────────────────────────────

fn text_w(ui: &Ui, text: &str, font: egui::FontId) -> f32 {
    ui.ctx()
        .fonts_mut(|f| f.layout_no_wrap(text.to_string(), font, Color32::WHITE).size().x)
}

fn fade(c: Color32, t: f32) -> Color32 {
    theme::tint(c, (t.clamp(0.0, 1.0) * 255.0).round() as u8)
}

/// 统一风格按钮：悬停轻浮 + 投影 + 渐变，按下回弹微缩，松手弹回；禁用置灰；手型光标。
fn button(
    ui: &mut Ui,
    label: &str,
    icon: Option<BtnIcon>,
    kind: BtnKind,
    enabled: bool,
    width: Option<f32>,
    height: f32,
) -> Response {
    button_impl(ui, label, icon, kind, enabled, width, height, false)
}

/// 深色顶栏（松雾青主题）上的按钮：浅色文字 / 半透明悬停底 / 薄荷白主按钮。
fn button_on_dark(
    ui: &mut Ui,
    label: &str,
    icon: Option<BtnIcon>,
    kind: BtnKind,
    enabled: bool,
    width: Option<f32>,
    height: f32,
) -> Response {
    button_impl(ui, label, icon, kind, enabled, width, height, true)
}

fn button_impl(
    ui: &mut Ui,
    label: &str,
    icon: Option<BtnIcon>,
    kind: BtnKind,
    enabled: bool,
    width: Option<f32>,
    height: f32,
    on_dark: bool,
) -> Response {
    let font = theme::regular(12.0);
    let tw = if label.is_empty() { 0.0 } else { text_w(ui, label, font.clone()) };
    let iw = match (icon, label.is_empty()) {
        (Some(_), true) => 12.0,
        (Some(_), false) => 12.0 + 5.0,
        (None, _) => 0.0,
    };
    let w = width.unwrap_or((tw + iw + 26.0).max(height).max(34.0));
    let (rect, resp) = ui.allocate_exact_size(
        vec2(w, height),
        if enabled { Sense::click() } else { Sense::hover() },
    );
    let hovered = enabled && resp.hovered();
    let th = if enabled { ui.ctx().animate_bool_with_time(resp.id.with("h"), hovered, 0.12) } else { 0.0 };
    let pressed = enabled && resp.is_pointer_button_down_on();
    let tp = if enabled { ui.ctx().animate_bool_with_time(resp.id.with("p"), pressed, 0.055) } else { 0.0 };

    // 灵动感：鼠标移上去轻浮 2px + 靛蓝光晕 + 柔和投影；按下下沉并微缩，松手回弹 + 点击波纹
    let lift = -2.0 * th * (1.0 - tp) + 1.1 * tp;
    let scale = 1.0 - 0.055 * tp;
    let anim = Rect::from_center_size(rect.center() + vec2(0.0, lift), rect.size() * scale);

    let (bg, fg, outline): (Color32, Color32, Option<Color32>) = if !enabled {
        if on_dark {
            (
                Color32::from_white_alpha(10),
                Color32::from_white_alpha(96),
                None,
            )
        } else {
            (theme::disabled_bg(), theme::disabled_fg(), None)
        }
    } else if on_dark {
        match kind {
            BtnKind::Primary => {
                let bg = if pressed {
                    theme::mix(theme::on_ink(), theme::accent_soft_hover(), 0.55)
                } else {
                    theme::mix(theme::on_ink(), theme::accent_soft_hover(), 0.8 * th)
                };
                (bg, theme::ink(), Some(theme::mix(theme::on_ink(), theme::accent_edge(), th)))
            }
            BtnKind::Secondary => {
                let a = (20.0 + 26.0 * th - 8.0 * tp).clamp(0.0, 255.0).round() as u8;
                (
                    Color32::from_white_alpha(a),
                    theme::on_ink(),
                    Some(Color32::from_white_alpha((62.0 + 58.0 * th) as u8)),
                )
            }
            BtnKind::Ghost => {
                let a = ((14.0 * th + 24.0 * tp).clamp(0.0, 255.0)).round() as u8;
                (Color32::from_white_alpha(a), theme::on_ink(), None)
            }
            BtnKind::Soft => {
                let bg = if pressed { theme::accent_soft_hover() } else { theme::mix(theme::accent_soft(), theme::accent_soft_hover(), th) };
                (bg, theme::accent_press(), Some(theme::accent_edge()))
            }
            BtnKind::DangerSoft => {
                let base = theme::danger_soft();
                (base, theme::danger(), Some(theme::danger_edge()))
            }
        }
    } else {
        match kind {
            BtnKind::Primary => {
                let bg = if pressed { theme::ink_press() } else { theme::mix(theme::ink(), theme::ink_hover(), th) };
                (bg, theme::on_ink(), None)
            }
            BtnKind::Secondary => {
                let bg = if pressed { theme::mix(theme::accent_soft_hover(), theme::surface_hover(), 0.4) } else { theme::mix(theme::surface(), theme::accent_soft_hover(), th * 0.85) };
                let edge = theme::mix(theme::border(), theme::accent(), th.max(tp));
                (bg, theme::mix(theme::text(), theme::accent_press(), th), Some(edge))
            }
            BtnKind::Soft => {
                let bg = if pressed { theme::mix(theme::accent_soft_hover(), theme::accent_edge(), 0.5) } else { theme::mix(theme::accent_soft(), theme::accent_soft_hover(), th) };
                let edge = theme::mix(theme::accent_edge(), theme::accent(), th * 0.75);
                (bg, theme::accent_press(), Some(edge))
            }
            BtnKind::Ghost => {
                let bg = if pressed { theme::accent_soft_hover() } else { theme::mix(theme::accent_soft(), theme::accent_soft_hover(), th) };
                let a = (255.0 * th.max(tp)).round() as u8;
                (theme::tint(bg, a), theme::mix(theme::text_2(), theme::accent_press(), th), None)
            }
            BtnKind::DangerSoft => {
                let base = theme::danger_soft();
                let hov = theme::mix(base, theme::danger(), 0.08);
                let bg = if pressed { theme::mix(base, theme::danger(), 0.16) } else { theme::mix(base, hov, th) };
                (bg, theme::danger(), Some(theme::mix(theme::danger_edge(), theme::danger(), th * 0.7)))
            }
        }
    };
    let glow_col = if on_dark {
        match kind {
            BtnKind::Primary => theme::accent_hover(),
            _ => Color32::from_white_alpha(170),
        }
    } else {
        match kind {
            BtnKind::DangerSoft => theme::danger(),
            BtnKind::Primary => theme::accent_hover(),
            _ => theme::accent(),
        }
    };
    let radius = CornerRadius::same(theme::r_ctrl());

    let p = ui.painter();
    let r = Rect::from_min_size(anim.min, vec2(anim.width() - 1.0, anim.height() - 1.0));
    if enabled {
        // 选中/悬停外发光：让“鼠标到了它身上”一眼可见
        let g = th * (1.0 - 0.55 * tp);
        theme::glow(p, r, theme::r_ctrl(), glow_col, g * if on_dark { 0.72 } else { 0.95 });
    }
    // 悬停投影：两层低透明度圆角块叠出软阴影；按下的瞬间阴影收掉，形成“按下去”的落差
    let sh = if enabled && !matches!(kind, BtnKind::Ghost) { th * (1.0 - tp) } else { 0.0 };
    if sh > 0.02 && !on_dark {
        let c1 = Color32::from_black_alpha((24.0 * sh).round() as u8);
        let c2 = Color32::from_black_alpha((10.0 * sh).round() as u8);
        p.rect_filled(
            Rect::from_min_size(r.min + vec2(0.0, 2.0), r.size()).expand2(vec2(0.0, 1.2)),
            CornerRadius::same(theme::r_ctrl() + 1),
            c1,
        );
        p.rect_filled(
            Rect::from_min_size(r.min + vec2(0.0, 4.0), r.size()).expand(1.5),
            CornerRadius::same(theme::r_ctrl() + 2),
            c2,
        );
    }
    if bg.a() > 0 {
        p.rect_filled(r, radius, bg);
    }
    if let Some(edge) = outline {
        let ew = if pressed { 1.5 } else { 1.0 + 0.35 * th };
        p.rect_stroke(r, radius, Stroke::new(ew, edge), StrokeKind::Inside);
    }
    let content_w = tw + iw;
    let x0 = r.center().x - content_w / 2.0;
    let cy = r.center().y;
    if let Some(ic) = icon {
        let cx = if label.is_empty() { r.center().x } else { x0 + 6.0 };
        draw_icon_animated(p, ic, pos2(cx, cy), fg, th, tp);
    }
    let label_truncated = if !label.is_empty() {
        let max_lw = (r.width() - 16.0 - iw).max(8.0);
        let shown = if enabled || !label.is_empty() {
            theme::ellipsize(ui, label, &font, max_lw)
        } else {
            label.to_string()
        };
        let was_trunc = shown != label;
        p.text(pos2(x0 + iw, cy), Align2::LEFT_CENTER, &shown, font, fg);
        was_trunc
    } else {
        false
    };
    let resp = if enabled {
        let pulse_col = if on_dark && !matches!(kind, BtnKind::Primary) {
            Color32::from_white_alpha(180)
        } else if matches!(kind, BtnKind::Primary) {
            theme::accent_hover()
        } else {
            glow_col
        };
        theme::click_pulse(ui, resp.id, r, resp.clicked(), pulse_col);
        resp.on_hover_cursor(CursorIcon::PointingHand)
    } else {
        resp
    };
    if label_truncated {
        resp.on_hover_text(label)
    } else {
        resp
    }
}

/// 所有按钮图标统一走这里：悬停/按下时有不同的小动作，不再是“死图标”。
fn draw_icon_animated(p: &Painter, icon: BtnIcon, c: Pos2, color: Color32, th: f32, tp: f32) {
    let bounce = (th * std::f32::consts::FRAC_PI_2).sin();
    match icon {
        BtnIcon::Play => {
            let dx = 1.7 * bounce * (1.0 - 0.5 * tp);
            let sc = 1.0 + 0.10 * bounce - 0.10 * tp;
            let cc = pos2(c.x + dx, c.y);
            p.add(Shape::convex_polygon(
                vec![
                    pos2(cc.x - 3.8 * sc, cc.y - 5.0 * sc),
                    pos2(cc.x + 4.6 * sc, cc.y),
                    pos2(cc.x - 3.8 * sc, cc.y + 5.0 * sc),
                ],
                color,
                Stroke::NONE,
            ));
        }
        BtnIcon::Stop => {
            let sc = 1.0 + 0.14 * bounce - 0.15 * tp;
            p.rect_filled(
                Rect::from_center_size(c, vec2(8.0 * sc, 8.0 * sc)),
                CornerRadius::same(2),
                color,
            );
        }
        BtnIcon::Plus => draw_plus_rot(p, c, color, th * std::f32::consts::FRAC_PI_2),
        BtnIcon::Folder => draw_folder_anim(p, c, color, th, tp, false),
        BtnIcon::OpenFolder => draw_folder_anim(p, c, color, th, tp, true),
        BtnIcon::Gear => draw_gear_rot(
            p,
            c,
            color,
            th * std::f32::consts::FRAC_PI_3,
            th,
            tp,
        ),
        BtnIcon::Question => {
            let dy = -2.1 * bounce * (1.0 - 0.4 * tp);
            let sc = 1.0 + 0.12 * bounce;
            p.text(
                pos2(c.x, c.y + dy),
                Align2::CENTER_CENTER,
                "?",
                theme::bold(13.0 * sc),
                color,
            );
        }
        BtnIcon::Archive => {
            let lid_dy = -1.5 * bounce;
            let body_dy = 0.5 * bounce;
            let st = Stroke::new(1.5, color);
            let r = Rect::from_center_size(pos2(c.x, c.y + body_dy), vec2(10.5, 8.4));
            p.rect_stroke(r, CornerRadius::same(2), st, StrokeKind::Inside);
            // 箱盖/拉链线悬停时向上弹开一点，像在“解锁”
            p.line_segment(
                [pos2(c.x - 4.8, c.y - 4.4 + lid_dy), pos2(c.x + 4.8, c.y - 4.4 + lid_dy)],
                Stroke::new(1.6, color),
            );
            p.line_segment([pos2(c.x, c.y - 1.2), pos2(c.x, c.y + 3.2 + 0.4 * bounce)], Stroke::new(1.2, color));
            p.line_segment([pos2(c.x - 1.7, c.y + 1.0), pos2(c.x + 1.7, c.y + 1.0)], Stroke::new(1.1, color));
        }
    }
}

fn draw_icon(p: &Painter, icon: BtnIcon, c: Pos2, color: Color32) {
    match icon {
        BtnIcon::Play => {
            p.add(Shape::convex_polygon(
                vec![pos2(c.x - 3.8, c.y - 5.0), pos2(c.x + 4.6, c.y), pos2(c.x - 3.8, c.y + 5.0)],
                color,
                Stroke::NONE,
            ));
        }
        BtnIcon::Stop => {
            p.rect_filled(Rect::from_center_size(c, vec2(8.0, 8.0)), CornerRadius::same(1), color);
        }
        BtnIcon::Plus => {
            let st = Stroke::new(1.8, color);
            p.line_segment([pos2(c.x - 5.0, c.y), pos2(c.x + 5.0, c.y)], st);
            p.line_segment([pos2(c.x, c.y - 5.0), pos2(c.x, c.y + 5.0)], st);
        }
        BtnIcon::Folder => draw_folder(p, c, color, false),
        BtnIcon::OpenFolder => draw_folder(p, c, color, true),
        BtnIcon::Gear => {
            let st = Stroke::new(1.6, color);
            for i in 0..8 {
                let a = (i as f32) * std::f32::consts::FRAC_PI_4 + std::f32::consts::FRAC_PI_8;
                let (s, co) = a.sin_cos();
                p.line_segment([pos2(c.x + co * 3.9, c.y + s * 3.9), pos2(c.x + co * 5.6, c.y + s * 5.6)], st);
            }
            p.circle_stroke(c, 4.0, Stroke::new(1.5, color));
            p.circle_filled(c, 1.2, color);
        }
        BtnIcon::Question => {
            p.text(c, Align2::CENTER_CENTER, "?", theme::bold(13.0), color);
        }
        BtnIcon::Archive => {
            let st = Stroke::new(1.5, color);
            let r = Rect::from_center_size(c, vec2(10.5, 9.0));
            p.rect_stroke(r, CornerRadius::same(1), st, StrokeKind::Inside);
            p.line_segment([pos2(c.x, c.y - 4.5), pos2(c.x, c.y + 4.5)], Stroke::new(1.2, color));
            p.line_segment([pos2(c.x - 1.8, c.y - 1.8), pos2(c.x + 1.8, c.y - 1.8)], Stroke::new(1.1, color));
            p.line_segment([pos2(c.x - 1.8, c.y + 1.5), pos2(c.x + 1.8, c.y + 1.5)], Stroke::new(1.1, color));
        }
    }
}

/// 齿轮（可绕中心旋转并带弹性缩放，悬停时轻轻转 60°）。
fn draw_gear_rot(p: &Painter, c: Pos2, color: Color32, angle: f32, th: f32, tp: f32) {
    let bounce = (th * std::f32::consts::FRAC_PI_2).sin();
    let sc = 1.0 + 0.14 * bounce - 0.14 * tp;
    let cc = pos2(c.x, c.y - 0.8 * bounce + 0.6 * tp);
    let st = Stroke::new(1.6, color);
    for i in 0..8 {
        let a = (i as f32) * std::f32::consts::FRAC_PI_4 + std::f32::consts::FRAC_PI_8 + angle;
        let (s, co) = a.sin_cos();
        p.line_segment([pos2(cc.x + co * 3.9 * sc, cc.y + s * 3.9 * sc), pos2(cc.x + co * 5.6 * sc, cc.y + s * 5.6 * sc)], st);
    }
    p.circle_stroke(cc, 4.0 * sc, Stroke::new(1.5, color));
    p.circle_filled(cc, 1.2 * sc, color);
}

/// 文件夹悬停动画：整体轻抬 + 弹性放大，文件夹前片平滑打开并露出一张小纸片。
fn draw_folder_anim(p: &Painter, c: Pos2, color: Color32, th: f32, tp: f32, open_base: bool) {
    let bounce = (th * std::f32::consts::FRAC_PI_2).sin();
    let t = if open_base { 1.0 } else { (0.28 + 0.72 * bounce) * th.max(0.0).min(1.0) };
    let open = if open_base { (0.35 + 0.65 * bounce) * (0.55 + 0.45 * th) } else { t };
    let sc = 1.0 + 0.10 * bounce - 0.10 * tp;
    let cc = pos2(c.x, c.y - 1.25 * bounce + 0.9 * tp);
    let st = Stroke::new(1.3, color);
    // 悬停时从文件夹里探出的小纸片
    if open > 0.08 {
        let sheet = Rect::from_center_size(
            pos2(cc.x, cc.y - (1.2 + 2.6 * open)),
            vec2(6.6 * sc, 6.0 * sc),
        );
        p.rect_filled(sheet, CornerRadius::same(1), theme::tint(theme::surface(), 210));
        p.rect_stroke(sheet, CornerRadius::same(1), Stroke::new(1.0, color), StrokeKind::Inside);
        let ly = sheet.top() + 2.1 * sc;
        p.line_segment(
            [pos2(sheet.left() + 1.5 * sc, ly), pos2(sheet.right() - 1.5 * sc, ly)],
            Stroke::new(0.9, color),
        );
    }
    let closed: [Pos2; 8] = [
        pos2(-6.5, 5.5),
        pos2(-6.5, -5.0),
        pos2(-2.5, -5.0),
        pos2(-1.0, -3.2),
        pos2(3.8, -3.2),
        pos2(4.4, -3.2),
        pos2(6.5, -3.2),
        pos2(6.5, 5.5),
    ];
    let opened: [Pos2; 8] = [
        pos2(-6.5, 5.5),
        pos2(-7.1, -4.5),
        pos2(-3.0, -4.5),
        pos2(-1.0, -2.7),
        pos2(3.9, -2.7),
        pos2(4.6, -0.5),
        pos2(7.2, -0.5),
        pos2(6.3, 5.5),
    ];
    let pts: Vec<Pos2> = closed
        .iter()
        .zip(opened.iter())
        .map(|(a, b)| {
            let x = a.x + (b.x - a.x) * open;
            let y = a.y + (b.y - a.y) * open;
            pos2(cc.x + x * sc, cc.y + y * sc)
        })
        .collect();
    p.add(Shape::closed_line(pts, st));
    if open > 0.35 {
        p.line_segment(
            [
                pos2(cc.x - 5.9 * sc, cc.y - 1.2 * sc),
                pos2(cc.x + 5.2 * sc, cc.y - 1.2 * sc),
            ],
            Stroke::new(1.15, color),
        );
    }
}

/// 两段互相垂直的线绕中心旋转：转 90° 后仍是同一个“＋”，但过程有动感。
fn draw_plus_rot(p: &Painter, c: Pos2, color: Color32, angle: f32) {
    let st = Stroke::new(1.8, color);
    for k in 0..2 {
        let a = angle + (k as f32) * std::f32::consts::FRAC_PI_2;
        let (s, co) = a.sin_cos();
        p.line_segment([pos2(c.x - co * 5.0, c.y - s * 5.0), pos2(c.x + co * 5.0, c.y + s * 5.0)], st);
    }
}

fn draw_folder(p: &Painter, c: Pos2, color: Color32, open: bool) {
    let st = Stroke::new(1.25, color);
    let pts = if open {
        vec![
            pos2(c.x - 6.5, c.y + 5.5),
            pos2(c.x - 6.5, c.y - 5.0),
            pos2(c.x - 2.5, c.y - 5.0),
            pos2(c.x - 1.0, c.y - 3.2),
            pos2(c.x + 4.5, c.y - 3.2),
            pos2(c.x + 4.5, c.y - 0.5),
            pos2(c.x + 6.5, c.y - 0.5),
            pos2(c.x + 6.5, c.y + 5.5),
        ]
    } else {
        vec![
            pos2(c.x - 6.5, c.y + 5.5),
            pos2(c.x - 6.5, c.y - 5.0),
            pos2(c.x - 2.5, c.y - 5.0),
            pos2(c.x - 1.0, c.y - 3.2),
            pos2(c.x + 6.5, c.y - 3.2),
            pos2(c.x + 6.5, c.y + 5.5),
        ]
    };
    p.add(Shape::closed_line(pts, st));
    if open {
        p.line_segment([pos2(c.x - 6.0, c.y - 1.5), pos2(c.x + 5.0, c.y - 1.5)], st);
    }
}

fn draw_mode_glyph(p: &Painter, mode: Mode, c: Pos2, color: Color32) {
    match mode {
        Mode::Video => {
            p.add(Shape::convex_polygon(
                vec![pos2(c.x - 3.0, c.y - 4.4), pos2(c.x + 4.6, c.y), pos2(c.x - 3.0, c.y + 4.4)],
                color,
                Stroke::NONE,
            ));
        }
        Mode::Audio => {
            p.circle_filled(pos2(c.x - 3.0, c.y + 3.6), 2.5, color);
            p.line_segment([pos2(c.x - 0.7, c.y + 3.2), pos2(c.x - 0.7, c.y - 4.8)], Stroke::new(1.5, color));
            p.add(Shape::convex_polygon(
                vec![pos2(c.x - 0.7, c.y - 4.8), pos2(c.x + 3.8, c.y - 3.0), pos2(c.x + 3.8, c.y + 0.2)],
                color,
                Stroke::NONE,
            ));
        }
        Mode::Image => {
            let r = Rect::from_center_size(c, vec2(11.0, 10.0));
            p.rect_stroke(r, CornerRadius::same(1), Stroke::new(1.4, color), StrokeKind::Inside);
            p.circle_filled(pos2(c.x - 2.2, c.y - 1.6), 1.4, color);
        }
        Mode::Subtitle => {
            let r = Rect::from_center_size(c, vec2(11.0, 8.0));
            p.rect_stroke(r, CornerRadius::same(2), Stroke::new(1.3, color), StrokeKind::Inside);
            p.line_segment([pos2(c.x - 3.2, c.y - 1.2), pos2(c.x + 3.2, c.y - 1.2)], Stroke::new(1.3, color));
            p.line_segment([pos2(c.x - 3.2, c.y + 1.6), pos2(c.x + 1.2, c.y + 1.6)], Stroke::new(1.3, color));
        }
    }
}

fn mode_colors(mode: Mode) -> (Color32, Color32) {
    match mode {
        Mode::Video => (theme::accent_soft(), theme::accent()),
        Mode::Audio => (theme::success_soft(), theme::success()),
        Mode::Image => (theme::warn_soft(), theme::warn()),
        Mode::Subtitle => (theme::surface_2(), theme::text_2()),
    }
}

// ───────────────────────────── 快捷键 ─────────────────────────────

fn handle_shortcuts(app: &mut FormatFactoryApp, ctx: &egui::Context) {
    let modal_open = app.options.is_some()
        || app.settings.is_some()
        || app.log_uid.is_some()
        || app.about_open
        || app.confirm.is_some();
    if modal_open || ctx.memory(|m| m.focused().is_some()) {
        return;
    }
    let (del, enter, esc, select_all, open, comma) = ctx.input(|i| {
        (
            i.key_pressed(egui::Key::Delete),
            i.key_pressed(egui::Key::Enter),
            i.key_pressed(egui::Key::Escape),
            i.modifiers.ctrl && i.key_pressed(egui::Key::A),
            i.modifiers.ctrl && i.key_pressed(egui::Key::O),
            i.modifiers.ctrl && i.key_pressed(egui::Key::Comma),
        )
    });
    if open {
        app.add_file_dialog();
        return;
    }
    if comma {
        app.open_settings();
        return;
    }
    if select_all && !app.tasks.is_empty() {
        app.selected = app.tasks.iter().map(|t| t.uid).collect();
    }
    if del && !app.selected.is_empty() {
        app.request_delete();
    }
    if esc && !app.selected.is_empty() {
        app.selected.clear();
    }
    if enter {
        let (_, wait, _, _, _, _, _) = app.counts();
        if wait > 0 && app.engine.is_some() && !app.hw_probing {
            app.start_clicked();
        }
    }
}

// ───────────────────────────── 顶栏 ─────────────────────────────

/// 顶栏快捷配色圆点：悬停放大发光、选中外圈高亮、点击扩散波纹并立即整窗换肤。
fn theme_dot(ui: &mut Ui, t: theme::AppTheme, selected: bool, on_dark: bool) -> Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::click());
    let ctx = ui.ctx().clone();
    let hovered = resp.hovered();
    let th = ctx.animate_bool_with_time(resp.id.with("h"), hovered, 0.12);
    let pressed = resp.is_pointer_button_down_on();
    let tp = ctx.animate_bool_with_time(resp.id.with("p"), pressed, 0.055);
    let ts = ctx.animate_bool_with_time(resp.id.with("s"), selected, 0.20);
    let pop = theme::pop(ts);
    let pal = t.palette();
    let c = rect.center() + vec2(0.0, -1.5 * th * (1.0 - tp) + 0.9 * tp - 0.8 * pop);
    let scale = 1.0 + 0.10 * th * (1.0 - tp) - 0.08 * tp + 0.08 * pop;
    let rr = 8.2 * scale;
    let p = ui.painter();
    let glow_col = if on_dark { theme::accent_hover() } else { pal.accent };
    theme::glow(p, Rect::from_center_size(c, vec2(17.0, 17.0)), 8, glow_col, (0.26 * th + 0.48 * ts) * if on_dark { 0.9 } else { 1.0 });
    if selected || ts > 0.01 {
        let ring_col = if on_dark { Color32::WHITE } else { pal.accent };
        p.circle_stroke(c, rr + 1.7 + 0.5 * pop, Stroke::new(1.5, ring_col));
    }
    p.circle_filled(c, rr, pal.bg);
    let border_base = if on_dark {
        Color32::from_white_alpha(165)
    } else {
        pal.border_strong
    };
    p.circle_stroke(c, rr, Stroke::new(1.1, theme::mix(border_base, if on_dark { Color32::WHITE } else { pal.accent }, 0.65 * th + 0.35 * ts)));
    p.circle_filled(c, (rr * 0.46).max(2.4), pal.accent);
    theme::click_pulse(ui, resp.id, rect, resp.clicked(), glow_col);
    resp
}

fn draw_header(app: &mut FormatFactoryApp, root: &mut Ui) {
    let ctx = root.ctx().clone();
    let maximized = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
    let mist = theme::is_mist();
    let header_h = if mist { 56.0 } else { 48.0 };
    let hbg = if mist { theme::ink() } else { theme::surface() };
    let hfg = if mist { theme::on_ink() } else { theme::text() };
    let hdim = if mist { theme::tint(theme::on_ink(), 178) } else { theme::text_3() };
    let hline = if mist { theme::tint(theme::on_ink(), 46) } else { theme::divider() };
    egui::Panel::top("ff_header")
        .exact_size(header_h)
        .frame(Frame::new().fill(hbg))
        .show(root, |ui| {
            let rect = ui.max_rect();
            let p = ui.painter().clone();
            if mist {
                // 松雾青专属顶栏：深松绿底 + 雾光晕 + 底部薄荷色细带
                p.rect_filled(rect, CornerRadius::ZERO, theme::ink());
                p.circle_filled(pos2(rect.right() - 300.0, rect.top() + 76.0), 122.0, Color32::from_white_alpha(7));
                p.circle_filled(pos2(rect.right() - 190.0, rect.top() + 108.0), 82.0, Color32::from_white_alpha(5));
                p.circle_filled(pos2(rect.left() + 520.0, rect.top() - 24.0), 86.0, Color32::from_white_alpha(5));
                p.rect_filled(
                    Rect::from_min_max(pos2(rect.left(), rect.bottom() - 3.0), rect.max),
                    CornerRadius::ZERO,
                    theme::accent(),
                );
                p.line_segment(
                    [pos2(rect.left(), rect.bottom() - 3.0), pos2(rect.right(), rect.bottom() - 3.0)],
                    Stroke::new(1.0, theme::accent_hover()),
                );
            } else {
                p.rect_filled(rect, CornerRadius::ZERO, theme::surface());
                p.line_segment([rect.left_bottom(), rect.right_bottom()], Stroke::new(1.0, theme::divider()));
            }

            let pad_y = (header_h - 30.0) * 0.5;
            // 最右：窗口控制区（最小化 / 最大化还原 / 关闭）——无系统标题栏后，这里就是标题栏本体
            let win_w = 3.0 * 42.0 + 2.0;
            let win_area = Rect::from_min_max(
                pos2(rect.right() - win_w - 6.0, rect.top() + pad_y),
                pos2(rect.right() - 4.0, rect.bottom() - pad_y),
            );
            let act_right = win_area.left() - 6.0;

            // 应用操作区：添加文件（主）、添加文件夹、设置、关于（图标）
            let area = Rect::from_min_max(
                pos2(act_right - 460.0, rect.top() + pad_y),
                pos2(act_right, rect.bottom() - pad_y),
            );
            ui.scope_builder(
                egui::UiBuilder::new()
                    .id_salt("ff_header_btns")
                    .max_rect(area)
                    .layout(Layout::right_to_left(Align::Center)),
                |ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    let add_file_resp = if mist {
                        button_on_dark(ui, "添加文件", Some(BtnIcon::Plus), BtnKind::Primary, true, Some(106.0), 30.0)
                    } else {
                        button(ui, "添加文件", Some(BtnIcon::Plus), BtnKind::Primary, true, Some(104.0), 30.0)
                    };
                    if add_file_resp.on_hover_text("添加要转换的文件（Ctrl+O）").clicked() {
                        app.add_file_dialog();
                    }
                    let add_folder_resp = if mist {
                        button_on_dark(ui, "添加文件夹", Some(BtnIcon::Folder), BtnKind::Secondary, true, Some(114.0), 30.0)
                    } else {
                        button(ui, "添加文件夹", Some(BtnIcon::Folder), BtnKind::Secondary, true, Some(112.0), 30.0)
                    };
                    if add_folder_resp.on_hover_text("把整个文件夹里的媒体文件都加进来").clicked() {
                        app.add_folder_dialog();
                    }
                    ui.add_space(4.0);
                    let gear_resp = if mist {
                        button_on_dark(ui, "", Some(BtnIcon::Gear), BtnKind::Ghost, true, Some(30.0), 30.0)
                    } else {
                        button(ui, "", Some(BtnIcon::Gear), BtnKind::Ghost, true, Some(30.0), 30.0)
                    };
                    if gear_resp.on_hover_text("设置（Ctrl+,）").clicked() {
                        app.open_settings();
                    }
                    let about_resp = if mist {
                        button_on_dark(ui, "", Some(BtnIcon::Question), BtnKind::Ghost, true, Some(30.0), 30.0)
                    } else {
                        button(ui, "", Some(BtnIcon::Question), BtnKind::Ghost, true, Some(30.0), 30.0)
                    };
                    if about_resp.on_hover_text("关于本程序").clicked() {
                        app.about_open = true;
                    }
                    let arch_resp = if mist {
                        button_on_dark(ui, "压缩 / 解压", Some(BtnIcon::Archive), BtnKind::Secondary, true, Some(114.0), 30.0)
                    } else {
                        button(ui, "压缩 / 解压", Some(BtnIcon::Archive), BtnKind::Secondary, true, Some(112.0), 30.0)
                    };
                    if arch_resp
                        .on_hover_text("内置压缩 / 解压：ZIP · 7Z · RAR · TAR 系列，免广告、无外部依赖")
                        .clicked()
                    {
                        app.archive.open();
                    }
                },
            );

            ui.scope_builder(
                egui::UiBuilder::new()
                    .id_salt("ff_win_btns")
                    .max_rect(win_area)
                    .layout(Layout::right_to_left(Align::Center)),
                |ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    if win_button(ui, WinIcon::Close, mist).on_hover_text("关闭").clicked() {
                        ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                    let max_kind = if maximized { WinIcon::Restore } else { WinIcon::Max };
                    if win_button(ui, max_kind, mist)
                        .on_hover_text(if maximized { "还原" } else { "最大化" })
                        .clicked()
                    {
                        ui.ctx().send_viewport_cmd(egui::ViewportCommand::Maximized(!maximized));
                    }
                    if win_button(ui, WinIcon::Min, mist).on_hover_text("最小化").clicked() {
                        ui.ctx().send_viewport_cmd(egui::ViewportCommand::Minimized(true));
                    }
                },
            );

            // Logo 方块 + 标题 + 版本小标
            let logo = Rect::from_min_size(pos2(rect.left() + 14.0, rect.center().y - 13.0), vec2(26.0, 26.0));
            if mist {
                theme::glow(&p, logo, 14, theme::accent_hover(), 0.35);
                p.rect_filled(logo, CornerRadius::same(11), theme::on_ink());
                p.rect_stroke(
                    logo,
                    CornerRadius::same(11),
                    Stroke::new(1.2, Color32::from_white_alpha(140)),
                    StrokeKind::Inside,
                );
                p.text(logo.center(), Align2::CENTER_CENTER, "FF", theme::logo(11.0), theme::ink());
            } else {
                p.rect_filled(logo, CornerRadius::same(6), theme::ink());
                p.text(logo.center(), Align2::CENTER_CENTER, "FF", theme::logo(11.0), theme::on_ink());
            }
            let tx = logo.right() + 10.0;
            let title_font = if mist { theme::bold(15.6) } else { theme::bold(15.0) };
            p.text(pos2(tx, rect.center().y), Align2::LEFT_CENTER, "格式工厂", title_font.clone(), hfg);
            let title_w = text_w(ui, "格式工厂", title_font);
            let bx = tx + title_w + 10.0;
            p.line_segment(
                [pos2(bx, rect.center().y - 6.0), pos2(bx, rect.center().y + 6.0)],
                Stroke::new(1.0, if mist { hline } else { theme::border_strong() }),
            );
            let sub_font = theme::medium(10.2);
            let sub_col = if mist { theme::mix(theme::on_ink(), theme::accent_hover(), 0.45) } else { theme::text_3() };
            p.text(pos2(bx + 8.0, rect.center().y), Align2::LEFT_CENTER, "Rust 版", sub_font.clone(), sub_col);
            let ver_w = text_w(ui, "Rust 版", sub_font);
            if mist {
                // 松雾青的小芽徽记：一个细小的叶片，增加主题辨识度
                let lx = bx + 8.0 + ver_w + 9.0;
                let ly = rect.center().y - 1.0;
                p.add(Shape::line(
                    vec![pos2(lx, ly + 3.5), pos2(lx + 4.2, ly - 3.2), pos2(lx + 8.2, ly + 1.2)],
                    Stroke::new(1.3, theme::accent_hover()),
                ));
                p.circle_filled(pos2(lx + 4.2, ly - 3.2), 1.5, theme::accent_hover());
            }

            // 外观快捷切换：三色圆点（悬停/选中/点击均有动效），点击立即整窗换肤并写回配置
            let dlab = "外观";
            let dlab_w = text_w(ui, dlab, theme::regular(10.2));
            let dots_left = bx + 8.0 + ver_w + 14.0 + dlab_w + 7.0 + if mist { 12.0 } else { 0.0 };
            p.text(pos2(dots_left - dlab_w - 7.0, rect.center().y), Align2::LEFT_CENTER, dlab, theme::regular(10.2), hdim);
            let dot_gap = 4.0;
            let dots_w = 3.0 * 18.0 + 2.0 * dot_gap + 2.0;
            let dots_rect = Rect::from_min_max(
                pos2(dots_left, rect.top() + 18.0),
                pos2(dots_left + dots_w, rect.bottom() - 18.0),
            );
            ui.scope_builder(
                egui::UiBuilder::new()
                    .id_salt("ff_theme_dots")
                    .max_rect(dots_rect)
                    .layout(Layout::left_to_right(Align::Center)),
                |ui| {
                    ui.spacing_mut().item_spacing.x = dot_gap;
                    for t in theme::AppTheme::ALL {
                        let selected = theme::active_theme() == t;
                        let resp = theme_dot(ui, t, selected, mist)
                            .on_hover_text(format!("切换到「{}」主题 · {}", t.label(), t.subtitle()));
                        if resp.clicked() && theme::active_theme() != t {
                            theme::apply_theme(&ctx, t);
                            app.config.theme = t.key().to_string();
                            match app.config.save(&app.paths) {
                                Ok(()) => app.set_status(format!("外观已切换为「{}」", t.label()), false),
                                Err(e) => app.set_status(e, true),
                            }
                            ctx.request_repaint();
                        }
                    }
                },
            );

            // 顶栏空白处按住拖动窗口；双击最大化 / 还原（Windows 标题栏的常规习惯）
            let drag_areas = [
                Rect::from_min_max(rect.min, pos2(dots_left - 6.0, rect.bottom())),
                Rect::from_min_max(pos2(dots_left + dots_w + 6.0, rect.top()), pos2(area.left() - 8.0, rect.bottom())),
            ];
            for (i, drag_rect) in drag_areas.into_iter().enumerate() {
                let drag = ui.interact(drag_rect, Id::new(("ff_title_drag", i)), Sense::click_and_drag());
                if drag.drag_started_by(egui::PointerButton::Primary) {
                    if maximized {
                        ui.ctx().send_viewport_cmd(egui::ViewportCommand::Maximized(false));
                    }
                    ui.ctx().send_viewport_cmd(egui::ViewportCommand::StartDrag);
                }
                if drag.double_clicked() {
                    ui.ctx().send_viewport_cmd(egui::ViewportCommand::Maximized(!maximized));
                }
            }
        });
}

fn hw_status_text(app: &FormatFactoryApp) -> (String, Color32) {
    if app.hw_probing {
        return ("正在检测硬件加速能力（约几秒）…".into(), theme::text_3());
    }
    if app.engine.is_none() {
        return ("加速：无（未找到 ffmpeg）".into(), theme::danger());
    }
    if !app.hw_error.is_empty() {
        return ("加速：检测失败（将用 CPU）".into(), theme::warn());
    }
    let caps = &app.hw_caps;
    if caps.total() == 0 {
        return ("加速：无（将用 CPU）".into(), theme::warn());
    }
    let mut names = Vec::new();
    if !caps.nvenc.is_empty() {
        names.push("NVENC");
    }
    if !caps.amf.is_empty() {
        names.push("AMF");
    }
    if !caps.qsv.is_empty() {
        names.push("QSV");
    }
    if !caps.mf.is_empty() {
        names.push("MF");
    }
    (format!("硬件加速：{}（{} 项）", names.join(" / "), caps.total()), theme::success())
}

// ───────────────────────────── 中部：空态 / 任务列表 ─────────────────────────────

fn draw_mist_backdrop(ui: &Ui) {
    let rect = ui.max_rect();
    let p = ui.painter().clone();
    // 青雾底：底部层叠的浅青色雾团与细雾线，让松雾青与纸白在版式氛围上明显区分。
    let w = rect.width();
    let h = rect.height();
    p.circle_filled(pos2(rect.left() + w * 0.16, rect.bottom() + 105.0), 235.0, theme::tint(theme::accent(), 18));
    p.circle_filled(pos2(rect.right() - w * 0.10, rect.bottom() + 150.0), 300.0, theme::tint(theme::accent(), 14));
    p.circle_filled(pos2(rect.center().x + 60.0, rect.bottom() + 190.0), 270.0, theme::tint(theme::accent(), 11));
    p.circle_filled(pos2(rect.right() - 90.0, rect.top() + 28.0), 150.0, theme::tint(theme::accent(), 10));
    p.circle_filled(pos2(rect.left() + 84.0, rect.top() + 54.0), 96.0, theme::tint(theme::accent(), 8));
    for i in 0..3 {
        let y = rect.bottom() - 98.0 + i as f32 * 24.0;
        let x0 = rect.left() + 18.0 + i as f32 * 36.0;
        let x1 = rect.right() - 28.0 - i as f32 * 22.0;
        p.line_segment(
            [pos2(x0, y), pos2(x1, y)],
            Stroke::new(1.0, theme::tint(theme::accent(), 18 - i as u8 * 4)),
        );
    }
    // 右下角两竿淡竹影，强化“松雾青”的东方清爽气质，不影响前景可读性
    let bx = rect.right() - 46.0;
    for (dx, top, alpha) in [(0.0f32, 90.0f32, 20u8), (-22.0, 150.0, 14), (18.0, 130.0, 12)] {
        let x = bx + dx;
        p.line_segment(
            [pos2(x, rect.bottom()), pos2(x + 6.0, h - top)],
            Stroke::new(2.0, theme::tint(theme::accent(), alpha)),
        );
        for k in 0..3 {
            let y = rect.bottom() - 70.0 - k as f32 * 58.0 - top * 0.15;
            let s = if k % 2 == 0 { 1.0 } else { -1.0 };
            p.line_segment(
                [pos2(x + 2.0 + k as f32 * 1.6, y), pos2(x + 2.0 + k as f32 * 1.6 + 18.0 * s, y - 11.0)],
                Stroke::new(1.4, theme::tint(theme::accent(), alpha + 6)),
            );
        }
    }
}

fn draw_center(app: &mut FormatFactoryApp, root: &mut Ui) {
    egui::CentralPanel::default()
        .frame(Frame::new().fill(theme::bg()).inner_margin(Margin { left: 14, right: 14, top: 12, bottom: 8 }))
        .show(root, |ui| {
            if theme::is_mist() {
                draw_mist_backdrop(ui);
            }
            if app.tasks.is_empty() {
                draw_empty_state(app, ui);
            } else {
                draw_task_table(app, ui);
            }
        });
}

/// 空列表：居中拖放卡片（图标 + 引导文案 + 添加入口 + 分类格式清单）。
/// 所有文字都按卡片内宽排版：说明按宽度自动换行并居中，格式清单拆成多行，绝不越出卡片。
fn draw_empty_state(app: &mut FormatFactoryApp, ui: &mut Ui) {
    let area = ui.available_rect_before_wrap();
    let _ = ui.allocate_exact_size(area.size(), Sense::hover());
    let mist = theme::is_mist();
    let card_w = if mist {
        (area.width() - 16.0).clamp(440.0, 610.0)
    } else {
        (area.width() - 16.0).clamp(430.0, 560.0)
    };
    let card_h = if mist {
        (area.height() - 12.0).clamp(330.0, 376.0)
    } else {
        (area.height() - 12.0).clamp(300.0, 340.0)
    };
    let card = Rect::from_center_size(area.center(), vec2(card_w, card_h));
    let radius = if mist { 24 } else { 12 };
    let p = ui.painter().clone();
    if mist {
        // 松雾青空态：更圆润的磨砂卡片 + 柔和青雾投影 + 顶部主题徽标
        theme::glow(&p, card, 28, theme::accent(), 0.20);
        p.rect_filled(
            card.translate(vec2(0.0, 7.0)).expand2(vec2(3.0, 2.0)),
            CornerRadius::same(29),
            Color32::from_black_alpha(13),
        );
        p.rect_filled(card, CornerRadius::same(radius), theme::mix(theme::surface(), theme::accent_soft(), 0.22));
        p.rect_stroke(
            card,
            CornerRadius::same(radius),
            Stroke::new(1.25, theme::accent_edge()),
            StrokeKind::Inside,
        );
        // 卡片内角雾团与细线装饰
        p.circle_filled(pos2(card.right() - 42.0, card.top() + 42.0), 48.0, theme::tint(theme::accent(), 22));
        p.circle_filled(pos2(card.left() + 34.0, card.bottom() - 36.0), 36.0, theme::tint(theme::accent(), 16));
        p.line_segment(
            [pos2(card.left() + 26.0, card.bottom() - 20.0), pos2(card.right() - 30.0, card.bottom() - 20.0)],
            Stroke::new(1.0, theme::tint(theme::accent(), 38)),
        );
        let badge_text = "松雾青 · 清透工作台";
        let bf = theme::medium(10.3);
        let bw = text_w(ui, badge_text, bf.clone()) + 24.0;
        let badge = Rect::from_center_size(pos2(card.center().x, card.top() + 28.0), vec2(bw, 22.0));
        theme::glow(&p, badge, 12, theme::accent_hover(), 0.35);
        p.rect_filled(badge, CornerRadius::same(11), theme::accent());
        p.text(badge.center(), Align2::CENTER_CENTER, badge_text, bf, theme::on_accent());
    } else {
        p.rect_filled(card, CornerRadius::same(radius), theme::surface());
        p.rect_stroke(card, CornerRadius::same(radius), Stroke::new(1.0, theme::border()), StrokeKind::Inside);
    }

    let cx = card.center().x;
    let top = card.top();
    let (icon_y, icon_r, title_y, sub_y, btn_y, fmt_y0) = if mist {
        (top + 100.0, 33.0, top + 166.0, top + 186.0, top + 226.0, top + 300.0)
    } else {
        (top + 76.0, 28.0, top + 132.0, top + 150.0, top + 184.0, top + 246.0)
    };
    // 图标：浅青圆底 + 细环 + 上传箭头；鼠标移到图标上时轻轻放大、抬高，并出现扩散光环
    let ic = pos2(cx, icon_y);
    let icon_resp = ui.interact(Rect::from_center_size(ic, vec2(86.0, 86.0)), Id::new("ff_empty_icon"), Sense::hover());
    let ti = ui.ctx().animate_bool_with_time(icon_resp.id.with("h"), icon_resp.hovered(), 0.15);
    let c = pos2(cx, ic.y - 2.4 * ti);
    let ir = icon_r + 2.8 * ti;
    if ti > 0.01 {
        p.circle_stroke(c, ir + 6.0 + 4.0 * ti, Stroke::new(1.2, theme::tint(theme::accent(), (90.0 * ti) as u8)));
    }
    if mist {
        theme::glow(&p, Rect::from_center_size(c, vec2(ir * 2.0, ir * 2.0)), 20, theme::accent(), 0.26 * ti + 0.12);
    }
    p.circle_filled(c, ir, theme::mix(theme::accent_soft(), theme::accent_soft_hover(), ti));
    p.circle_stroke(c, ir, Stroke::new(if mist { 1.4 } else { 1.0 }, theme::mix(theme::accent_edge(), theme::accent(), ti)));
    // 上传箭头悬停时向上弹一下
    let up = 2.2 * ti;
    let st = Stroke::new(if mist { 2.2 } else { 2.1 }, theme::accent());
    p.line_segment([pos2(c.x, c.y + 8.0 - up * 0.4), pos2(c.x, c.y - 9.0 - up)], st);
    p.line_segment([pos2(c.x - 6.5, c.y - 2.5 - up), pos2(c.x, c.y - 9.0 - up)], st);
    p.line_segment([pos2(c.x + 6.5, c.y - 2.5 - up), pos2(c.x, c.y - 9.0 - up)], st);
    p.line_segment([pos2(c.x - 11.0, c.y + 5.0), pos2(c.x - 11.0, c.y + 11.0)], st);
    p.line_segment([pos2(c.x - 11.0, c.y + 11.0), pos2(c.x + 11.0, c.y + 11.0)], st);
    p.line_segment([pos2(c.x + 11.0, c.y + 11.0), pos2(c.x + 11.0, c.y + 5.0)], st);

    p.text(
        pos2(cx, title_y),
        Align2::CENTER_CENTER,
        if mist { "把文件拖到这里，开始转换" } else { "把文件拖到这里" },
        theme::bold(if mist { 17.5 } else { 16.5 }),
        theme::text(),
    );

    // 副标题：限制在卡片内宽内排版并居中（窄窗口时自动换行，不会顶出卡片）
    let sub_text = "或点击下方按钮添加 · 支持视频 / 音频 / 图片，可一次拖入多个文件或文件夹";
    let sub = ui
        .ctx()
        .fonts_mut(|f| f.layout(sub_text.to_string(), theme::regular(11.5), theme::text_2(), card_w - 56.0));
    let sub_size = sub.size();
    p.galley(pos2(cx - sub_size.x / 2.0, sub_y), sub, theme::text_2());

    let btn_w = if mist { 140.0 } else { 132.0 };
    let btn_area = Rect::from_min_size(pos2(cx - (btn_w * 2.0 + 10.0) / 2.0, btn_y), vec2(btn_w * 2.0 + 10.0, 36.0));
    ui.scope_builder(
        egui::UiBuilder::new()
            .id_salt("ff_empty_btns")
            .max_rect(btn_area)
            .layout(Layout::left_to_right(Align::Center)),
        |ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            if button(ui, "添加文件", Some(BtnIcon::Plus), BtnKind::Primary, true, Some(btn_w), 34.0).clicked() {
                app.add_file_dialog();
            }
            if button(ui, "添加文件夹", Some(BtnIcon::Folder), BtnKind::Secondary, true, Some(btn_w), 34.0).clicked() {
                app.add_folder_dialog();
            }
        },
    );

    // 支持格式：分三行居中，每行都远小于卡片最小内宽
    let fmt_lines = [
        "视频  MP4 · MKV · MOV · AVI · WebM · FLV",
        "音频  MP3 · AAC · FLAC · WAV · OGG · WMA",
        "图片  JPG · PNG · WebP · BMP · TIFF",
    ];
    for (i, line) in fmt_lines.iter().enumerate() {
        if mist && i == 2 {
            // 带一点松雾青底纹的小胶囊，让底部信息区有层次而不是三行散字
            let fw = text_w(ui, line, theme::regular(10.4)) + 22.0;
            let fr = Rect::from_center_size(pos2(cx, fmt_y0 + i as f32 * 18.0), vec2(fw, 16.0));
            p.rect_filled(fr, CornerRadius::same(8), theme::tint(theme::accent_soft(), 150));
        }
        p.text(
            pos2(cx, fmt_y0 + i as f32 * 18.0),
            Align2::CENTER_CENTER,
            *line,
            theme::regular(10.4),
            if mist { theme::accent_press() } else { theme::text_3() },
        );
    }
}

const COL_STATE: f32 = 84.0;
const COL_PROGRESS: f32 = 136.0;
const COL_SIZE: f32 = 78.0;
const COL_LEFT: f32 = 68.0;
const ROW_H: f32 = 48.0;
const HEAD_H: f32 = 30.0;

struct Cols {
    name: f32,
    state: f32,
    progress: f32,
    size: f32,
    left: f32,
    note: f32,
}

fn columns_for(avail: f32) -> Cols {
    let fixed = COL_STATE + COL_PROGRESS + COL_SIZE + COL_LEFT;
    let stretch = (avail - fixed).max(220.0);
    let name = (stretch * 0.48).floor();
    let note = stretch - name;
    Cols { name, state: COL_STATE, progress: COL_PROGRESS, size: COL_SIZE, left: COL_LEFT, note }
}

fn state_color(state: TaskState) -> Color32 {
    match state {
        TaskState::Done => theme::success(),
        TaskState::Failed => theme::danger(),
        TaskState::Canceled | TaskState::Skipped => theme::text_3(),
        TaskState::Running => theme::accent(),
        TaskState::Probing => theme::warn(),
        TaskState::Wait | TaskState::Paused => theme::text_2(),
    }
}

fn progress_text(r: &RowSnapshot) -> String {
    match r.state {
        TaskState::Done => "100%".into(),
        TaskState::Wait | TaskState::Probing | TaskState::Paused | TaskState::Skipped => "—".into(),
        _ => {
            if r.percent > 0.0 {
                format!("{:.0}%", r.percent.clamp(0.0, 100.0))
            } else {
                "—".into()
            }
        }
    }
}

fn progress_frac(r: &RowSnapshot) -> Option<f32> {
    match r.state {
        TaskState::Done => Some(1.0),
        TaskState::Wait | TaskState::Probing | TaskState::Paused | TaskState::Skipped => None,
        _ => {
            if r.percent > 0.0 {
                Some((r.percent / 100.0).clamp(0.0, 1.0))
            } else if r.state == TaskState::Running {
                Some(0.0)
            } else {
                None
            }
        }
    }
}

fn left_text(r: &RowSnapshot) -> String {
    if r.paused {
        return "已暂停".into();
    }
    match r.state {
        TaskState::Running => match r.eta {
            Some(e) => fmt_secs(e),
            None => "—".into(),
        },
        TaskState::Done => {
            if r.elapsed > 0.0 {
                fmt_secs(r.elapsed)
            } else {
                "—".into()
            }
        }
        _ => "—".into(),
    }
}

fn note_text(r: &RowSnapshot) -> String {
    match r.state {
        TaskState::Failed => r.error.clone(),
        TaskState::Done | TaskState::Skipped => r.note.clone(),
        TaskState::Wait => r.preflight_note.clone(),
        _ => String::new(),
    }
}

fn style_menu(ui: &mut Ui) {
    let v = ui.visuals_mut();
    v.widgets.inactive.weak_bg_fill = Color32::TRANSPARENT;
    v.widgets.inactive.bg_fill = Color32::TRANSPARENT;
    v.widgets.inactive.bg_stroke = Stroke::NONE;
    v.widgets.hovered.weak_bg_fill = theme::surface_hover();
    v.widgets.hovered.bg_fill = theme::surface_hover();
    v.widgets.hovered.bg_stroke = Stroke::NONE;
    v.widgets.active.weak_bg_fill = theme::accent_soft();
    v.widgets.active.bg_fill = theme::accent_soft();
    v.widgets.active.bg_stroke = Stroke::NONE;
}

fn filter_chip(ui: &mut Ui, label: &str, active: bool, count: usize) -> bool {
    let text = format!("{label} {count}");
    let font = theme::regular(11.0);
    let tw = text_w(ui, &text, font.clone());
    let (rect, resp) = ui.allocate_exact_size(vec2(tw + 20.0, 24.0), Sense::click());
    let th = ui.ctx().animate_bool_with_time(resp.id.with("h"), resp.hovered(), 0.12);
    let ts = ui.ctx().animate_bool_with_time(resp.id.with("s"), active, 0.22);
    let tp = ui.ctx().animate_bool_with_time(resp.id.with("p"), resp.is_pointer_button_down_on(), 0.055);
    let pop = theme::pop(ts);
    let lift = -1.2 * th * (1.0 - tp) + 0.6 * tp - 0.3 * pop;
    let scale = 1.0 + 0.035 * pop - 0.06 * tp;
    let r = Rect::from_center_size(rect.center() + vec2(0.0, lift), rect.size() * scale);
    let p = ui.painter();
    theme::glow(p, r, 12, theme::accent(), (0.28 * th * (1.0 - ts) + 0.95 * ts) * (1.0 - 0.4 * tp));
    if ts * (1.0 - tp) > 0.02 {
        p.rect_filled(
            Rect::from_min_size(r.min + vec2(0.0, 2.4), r.size()).expand2(vec2(0.0, 1.0)),
            CornerRadius::same(12),
            Color32::from_black_alpha((28.0 * ts * (1.0 - tp)).round() as u8),
        );
    }
    let bg = theme::mix(theme::mix(theme::surface_2(), theme::accent_soft(), th), theme::accent(), ts);
    let stroke = theme::mix(theme::mix(theme::border(), theme::accent(), th), theme::accent_press(), ts);
    let fg = theme::mix(theme::mix(theme::text_2(), theme::accent_press(), th), theme::on_accent(), ts);
    p.rect_filled(r, CornerRadius::same(12), bg);
    p.rect_stroke(
        r,
        CornerRadius::same(12),
        Stroke::new(1.0 + 0.5 * ts, stroke),
        StrokeKind::Inside,
    );
    if ts > 0.05 {
        // 顶部细高光，让选中的实心胶囊有轻微立体感
        let sheen = Rect::from_min_max(pos2(r.left() + 8.0, r.top() + 1.5), pos2(r.right() - 8.0, r.top() + 2.5));
        p.rect_filled(sheen, CornerRadius::same(1), Color32::from_white_alpha((34.0 * ts).round() as u8));
    }
    let f = if ts > 0.35 { theme::medium(11.0) } else { font };
    p.text(r.center(), Align2::CENTER_CENTER, text, f, fg);
    let clicked = resp.clicked();
    theme::click_pulse(ui, resp.id, r, clicked, theme::accent());
    let _ = resp.on_hover_cursor(CursorIcon::PointingHand);
    clicked
}

fn draw_task_table(app: &mut FormatFactoryApp, ui: &mut Ui) {
    let (total, wait, busy, done, failed, canceled, skipped) = app.counts();
    let sel = app.selected.len();

    // ── 标题行：任务列表 + 数量胶囊 + 右侧统计
    let (hrect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::hover());
    let p = ui.painter().clone();
    p.text(pos2(hrect.left() + 2.0, hrect.center().y), Align2::LEFT_CENTER, "任务列表", theme::bold(13.8), theme::text());
    let title_w = text_w(ui, "任务列表", theme::bold(13.8));
    let pill_text = format!("共 {total} 项");
    let pw = text_w(ui, &pill_text, theme::medium(10.8)) + 16.0;
    let pill = Rect::from_min_size(pos2(hrect.left() + 2.0 + title_w + 8.0, hrect.center().y - 9.0), vec2(pw, 18.0));
    p.rect_filled(pill, CornerRadius::same(9), theme::surface_2());
    p.rect_stroke(pill, CornerRadius::same(9), Stroke::new(1.0, theme::border()), StrokeKind::Inside);
    p.text(pill.center(), Align2::CENTER_CENTER, &pill_text, theme::medium(10.8), theme::text_2());
    let mut parts = Vec::new();
    if wait > 0 {
        parts.push(format!("等待 {wait}"));
    }
    if busy > 0 {
        parts.push(format!("进行中 {busy}"));
    }
    if done > 0 {
        parts.push(format!("已完成 {done}"));
    }
    if failed > 0 {
        parts.push(format!("失败 {failed}"));
    }
    if canceled > 0 {
        parts.push(format!("已取消 {canceled}"));
    }
    if skipped > 0 {
        parts.push(format!("已跳过 {skipped}"));
    }
    if parts.is_empty() {
        parts.push("准备就绪".to_string());
    }
    p.text(
        pos2(hrect.right() - 2.0, hrect.center().y),
        Align2::RIGHT_CENTER,
        parts.join("  ·  "),
        theme::regular(11.0),
        theme::text_2(),
    );
    ui.add_space(2.0);

    // ── 搜索 + 状态筛选栏
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        Frame::new()
            .fill(theme::surface_2())
            .stroke(Stroke::new(1.0, theme::border()))
            .corner_radius(CornerRadius::same(6))
            .inner_margin(Margin::symmetric(8, 3))
            .show(ui, |ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut app.search_query)
                        .frame(Frame::new())
                        .desired_width(175.0)
                        .hint_text(theme::rich("搜索文件名 / 输出名…", theme::regular(11.0), theme::text_3())),
                );
            });
        let counts = [
            ("all", "全部", total),
            ("wait", "等待", wait),
            ("busy", "进行中", busy),
            ("failed", "失败", failed),
            ("done", "完成", done),
        ];
        for (key, label, count) in counts {
            if filter_chip(ui, label, app.task_filter == key, count) {
                app.task_filter = key.to_string();
            }
        }
        if !app.search_query.trim().is_empty() || app.task_filter != "all" {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if button(ui, "清除筛选", None, BtnKind::Ghost, true, Some(68.0), 22.0).clicked() {
                    app.search_query.clear();
                    app.task_filter = "all".into();
                }
            });
        }
    });
    ui.add_space(4.0);

    // ── 选中后的上下文操作条（平时不出现，不抢注意力）
    if sel > 0 {
        let selected_uids = app.selected_uids();
        let modes: HashSet<Mode> = app
            .tasks
            .iter()
            .filter(|t| selected_uids.contains(&t.uid))
            .map(|t| t.mode)
            .collect();
        let any_retryable = app
            .tasks
            .iter()
            .any(|t| selected_uids.contains(&t.uid) && matches!(t.state, TaskState::Failed | TaskState::Canceled | TaskState::Skipped));
        let single_task = if sel == 1 {
            app.tasks.iter().find(|t| selected_uids.contains(&t.uid))
        } else {
            None
        };
        let single_subtitle = single_task.map(|t| t.mode == Mode::Subtitle).unwrap_or(false);
        let pause_enabled = single_task
            .map(|t| matches!(t.state, TaskState::Running | TaskState::Wait | TaskState::Paused))
            .unwrap_or(false);
        let pause_label = match single_task {
            Some(t) if t.paused || t.state == TaskState::Paused => "继续",
            _ => "暂停",
        };
        let mut do_batch = false;
        let mut do_single = false;
        let mut do_retry = false;
        let mut do_delete = false;
        let mut do_unselect = false;
        let mut do_pause = false;
        let mut do_duplicate = false;
        let mut do_up = false;
        let mut do_down = false;
        Frame::new()
            .fill(theme::accent_soft())
            .stroke(Stroke::new(1.0, theme::accent_edge()))
            .corner_radius(CornerRadius::same(6))
            .inner_margin(Margin::symmetric(10, 5))
            .show(ui, |ui| {
                let w = ui.available_width();
                ui.set_width(w);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 5.0;
                    ui.spacing_mut().item_spacing.y = 4.0;
                    ui.add_space(2.0);
                    let sel_text = format!("已选 {sel} 项");
                    let sel_tw = text_w(ui, &sel_text, theme::medium(11.2));
                    let (b_r, _) = ui.allocate_exact_size(vec2(sel_tw + 24.0, 24.0), Sense::hover());
                    let bp = ui.painter();
                    theme::glow(bp, b_r.shrink2(vec2(1.0, 1.0)), 11, theme::accent(), 0.55);
                    bp.rect_filled(b_r, CornerRadius::same(12), theme::accent());
                    bp.rect_stroke(b_r, CornerRadius::same(12), Stroke::new(1.0, theme::accent_press()), StrokeKind::Inside);
                    bp.circle_filled(pos2(b_r.left() + 10.0, b_r.center().y), 2.5, theme::on_accent());
                    bp.text(
                        pos2(b_r.left() + 16.0, b_r.center().y),
                        Align2::LEFT_CENTER,
                        &sel_text,
                        theme::medium(11.2),
                        theme::on_accent(),
                    );
                    if button(ui, "批量设置", None, BtnKind::Soft, modes.len() == 1 && !modes.contains(&Mode::Subtitle), Some(72.0), 25.0)
                        .on_hover_text("统一修改选中任务的输出参数")
                        .clicked()
                    {
                        do_batch = true;
                    }
                    if button(ui, "任务设置", None, BtnKind::Soft, sel == 1 && !single_subtitle, Some(72.0), 25.0)
                        .on_hover_text("修改这个任务的输出参数（双击任务同效）")
                        .clicked()
                    {
                        do_single = true;
                    }
                    if button(ui, pause_label, None, BtnKind::Soft, pause_enabled, Some(54.0), 25.0)
                        .on_hover_text("暂停/继续运行中的任务，或暂停等待中的任务")
                        .clicked()
                    {
                        do_pause = true;
                    }
                    if button(ui, "重试", None, BtnKind::Soft, any_retryable, Some(52.0), 25.0)
                        .on_hover_text("重新转换选中的失败 / 已取消 / 已跳过任务")
                        .clicked()
                    {
                        do_retry = true;
                    }
                    if button(ui, "复制", None, BtnKind::Soft, true, Some(52.0), 25.0)
                        .on_hover_text("复制选中任务（副本排在队尾）")
                        .clicked()
                    {
                        do_duplicate = true;
                    }
                    if button(ui, "上移", None, BtnKind::Soft, true, Some(52.0), 25.0)
                        .on_hover_text("把选中任务上移一位")
                        .clicked()
                    {
                        do_up = true;
                    }
                    if button(ui, "下移", None, BtnKind::Soft, true, Some(52.0), 25.0)
                        .on_hover_text("把选中任务下移一位")
                        .clicked()
                    {
                        do_down = true;
                    }
                    if button(ui, "删除", None, BtnKind::DangerSoft, true, Some(52.0), 25.0)
                        .on_hover_text("删除选中的任务（Delete）")
                        .clicked()
                    {
                        do_delete = true;
                    }
                    if button(ui, "取消选择", None, BtnKind::Ghost, true, Some(68.0), 25.0)
                        .on_hover_text("取消选择（Esc）")
                        .clicked()
                    {
                        do_unselect = true;
                    }
                });
            });
        ui.add_space(6.0);
        if do_batch && !selected_uids.is_empty() {
            if modes.len() != 1 || modes.contains(&Mode::Subtitle) {
                app.set_status("批量设置只支持同类型的视频 / 音频 / 图片任务", true);
            } else if let Some(mode) = modes.iter().next().copied() {
                let title = format!("批量设置（{} 个{}任务）", selected_uids.len(), mode.label());
                app.open_options_for_tasks(&selected_uids, title);
            }
        }
        if do_single {
            if let Some(t) = app.tasks.iter().find(|t| t.uid == selected_uids[0]) {
                if t.mode == Mode::Subtitle {
                    app.set_status("字幕提取任务无需设置；如需换字幕轨，请在视频任务上重新提取", false);
                } else {
                    let title = format!("任务设置 — {}", t.name());
                    app.open_options_for_tasks(&selected_uids, title);
                }
            }
        }
        if do_pause && sel == 1 {
            app.toggle_pause_task(selected_uids[0]);
        }
        if do_retry {
            app.retry_action();
        }
        if do_duplicate {
            app.duplicate_selected();
        }
        if do_up {
            app.move_selected(-1);
        }
        if do_down {
            app.move_selected(1);
        }
        if do_delete {
            app.request_delete();
        }
        if do_unselect {
            app.selected.clear();
        }
    }

    // ── 列表卡片
    let card_h = ui.available_height().max(150.0);
    Frame::new()
        .fill(if theme::is_mist() {
            theme::mix(theme::surface(), theme::accent_soft(), 0.10)
        } else {
            theme::surface()
        })
        .stroke(Stroke::new(
            1.0,
            if theme::is_mist() { theme::accent_edge() } else { theme::border() },
        ))
        .corner_radius(CornerRadius::same(theme::r_card()))
        .inner_margin(Margin::symmetric(6, 4))
        .show(ui, |ui| {
            ui.set_min_height(card_h - 10.0);
            let avail_w = ui.available_width();
            let cols = columns_for(avail_w);

            // 表头：弱化的小字 + 底部分隔线，不再用整条蓝底
            let (hrect, _) = ui.allocate_exact_size(vec2(avail_w, HEAD_H), Sense::hover());
            let p = ui.painter().clone();
            let hy = hrect.center().y;
            let mut hx = hrect.left();
            let hfont = theme::medium(10.8);
            p.text(pos2(hx + 8.0, hy), Align2::LEFT_CENTER, "文件", hfont.clone(), theme::text_3());
            hx += cols.name;
            p.text(pos2(hx + 4.0, hy), Align2::LEFT_CENTER, "状态", hfont.clone(), theme::text_3());
            hx += cols.state;
            p.text(pos2(hx + 2.0, hy), Align2::LEFT_CENTER, "进度", hfont.clone(), theme::text_3());
            hx += cols.progress;
            p.text(pos2(hx + cols.size - 8.0, hy), Align2::RIGHT_CENTER, "大小", hfont.clone(), theme::text_3());
            hx += cols.size;
            p.text(pos2(hx + cols.left / 2.0, hy), Align2::CENTER_CENTER, "剩余", hfont.clone(), theme::text_3());
            hx += cols.left;
            p.text(pos2(hx + 8.0, hy), Align2::LEFT_CENTER, "说明", hfont, theme::text_3());
            p.line_segment(
                [pos2(hrect.left() + 4.0, hrect.bottom() - 0.5), pos2(hrect.right() - 4.0, hrect.bottom() - 0.5)],
                Stroke::new(1.0, theme::divider()),
            );

            let query = app.search_query.trim().to_lowercase();
            let filter = app.task_filter.clone();
            let rows: Vec<RowSnapshot> = app
                .tasks
                .iter()
                .filter(|t| {
                    let ok_state = match filter.as_str() {
                        "wait" => matches!(t.state, TaskState::Wait | TaskState::Paused),
                        "busy" => t.state.is_busy(),
                        "failed" => t.state == TaskState::Failed,
                        "done" => matches!(t.state, TaskState::Done | TaskState::Skipped),
                        _ => true,
                    };
                    if !ok_state {
                        return false;
                    }
                    if query.is_empty() {
                        return true;
                    }
                    let name = t.name().to_lowercase();
                    let out = t.out_name().to_lowercase();
                    let dst = t.dst.to_string_lossy().to_lowercase();
                    name.contains(&query) || out.contains(&query) || dst.contains(&query)
                })
                .map(|t| RowSnapshot {
                    uid: t.uid,
                    name: t.name(),
                    out_name: t.out_name(),
                    mode: t.mode,
                    state: t.state,
                    paused: t.paused,
                    percent: t.percent,
                    eta: t.eta,
                    src_size: t
                        .media
                        .as_ref()
                        .map(|m| m.size)
                        .filter(|&s| s > 0)
                        .unwrap_or_else(|| std::fs::metadata(&t.src).map(|m| m.len()).unwrap_or(0)),
                    dst: t.dst.clone(),
                    error: t.error.clone(),
                    note: t.encoder_note.clone(),
                    elapsed: t.elapsed(),
                    sub_tracks: t
                        .media
                        .as_ref()
                        .map(|m| {
                            m.subtitles()
                                .iter()
                                .enumerate()
                                .map(|(i, s)| {
                                    let mut label = format!("字幕 #{} · {}", i + 1, s.codec);
                                    if !s.language.is_empty() {
                                        label.push_str(&format!(" ({})", s.language));
                                    }
                                    if !s.title.is_empty() {
                                        label.push_str(&format!(" · {}", s.title));
                                    }
                                    label
                                })
                                .collect()
                        })
                        .unwrap_or_default(),
                    preflight_note: app
                        .preflight
                        .get(&t.uid)
                        .map(|rep| {
                            if !rep.blocking.is_empty() {
                                format!("预检：{} 项问题", rep.blocking.len())
                            } else if !rep.warnings.is_empty() {
                                format!("预检：{}", rep.warnings[0])
                            } else {
                                String::new()
                            }
                        })
                        .unwrap_or_default(),
                })
                .collect();
            let shown = rows.len();
            if shown != total || !query.is_empty() {
                let info = if shown != total {
                    format!("显示 {shown} / {total} 项")
                } else {
                    format!("匹配 {shown} 项")
                };
                let (frect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 18.0), Sense::hover());
                ui.painter().text(
                    pos2(frect.left() + 8.0, frect.center().y),
                    Align2::LEFT_CENTER,
                    info,
                    theme::regular(10.5),
                    theme::text_3(),
                );
            }

            let mut events: Vec<(RowAction, u64)> = Vec::new();
            let mut click_select: Option<(u64, bool)> = None;
            let mut double_click: Option<u64> = None;

            ScrollArea::vertical()
                .id_salt("ff_task_scroll")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    let row_w = ui.available_width();
                    let cols = columns_for(row_w);
                    let max_name_chars = ((cols.name - 46.0) / 11.6).max(6.0) as usize;
                    let max_note_chars = ((cols.note - 16.0) / 11.2).max(6.0) as usize;
                    for r in rows.iter() {
                        let selected = app.selected.contains(&r.uid);
                        let (rect, resp) = ui.allocate_exact_size(vec2(row_w, ROW_H), Sense::click());
                        let hovered = resp.hovered();
                        // 悬停/选中统一缓动：外发光 + 背景渐变 + 左侧指示条弹性伸长 + 图标角标对勾弹出
                        let t_hov = ui.ctx().animate_bool_with_time(Id::new(("ff_row_h", r.uid)), hovered, 0.14);
                        let t_sel = ui.ctx().animate_bool_with_time(Id::new(("ff_row_s", r.uid)), selected, 0.24);
                        let t_press = ui.ctx().animate_bool_with_time(Id::new(("ff_row_p", r.uid)), resp.is_pointer_button_down_on(), 0.06);
                        let pop = theme::pop(t_sel);
                        let p = ui.painter();
                        let rsel = Rect::from_min_size(rect.min + vec2(2.0, 1.5), vec2(rect.width() - 4.0, rect.height() - 3.0));
                        if t_sel > 0.004 {
                            theme::glow(
                                p,
                                rsel,
                                7,
                                theme::accent(),
                                (0.95 * t_sel + 0.22 * t_hov * (1.0 - t_sel)) * (1.0 - 0.45 * t_press),
                            );
                        }
                        let row_r = if t_sel > 0.004 {
                            Rect::from_center_size(
                                rsel.center() + vec2(0.0, -0.7 * pop + 0.7 * t_press),
                                rsel.size() * (1.0 + 0.006 * pop - 0.008 * t_press),
                            )
                        } else {
                            rsel
                        };
                        if t_hov > 0.004 || t_sel > 0.004 {
                            let base_bg = theme::mix(theme::surface(), theme::mix(theme::surface_hover(), theme::accent_soft(), 0.28 * t_hov), t_hov);
                            let sel_bg = theme::mix(theme::accent_soft(), theme::accent_soft_hover(), 0.55);
                            let bg = theme::mix(base_bg, sel_bg, t_sel);
                            p.rect_filled(row_r, CornerRadius::same(theme::r_row()), bg);
                            let edge = if t_sel > 0.004 {
                                theme::mix(theme::mix(bg, theme::accent_edge(), 0.9 * t_hov * (1.0 - t_sel)), theme::accent(), 0.62 * t_sel)
                            } else {
                                theme::accent_edge()
                            };
                            let ew = 1.0 + 0.75 * t_sel;
                            let ea = if t_sel > 0.004 { 1.0 } else { t_hov * 0.75 };
                            p.rect_stroke(
                                row_r,
                                CornerRadius::same(theme::r_row()),
                                Stroke::new(ew, theme::tint(edge, (255.0 * ea).round() as u8)),
                                StrokeKind::Inside,
                            );
                        }
                        let bar_h = ((rsel.height() - 14.0) * (0.50 * t_hov + 0.50 * t_sel) * (1.0 + 0.10 * pop)).max(0.0);
                        if bar_h > 0.6 {
                            let bw = 3.0 + 1.6 * t_sel;
                            let bar = Rect::from_center_size(
                                pos2(rsel.left() + 3.0, rsel.center().y),
                                vec2(bw, bar_h.min(rsel.height() - 8.0)),
                            );
                            if t_sel > 0.05 {
                                p.rect_filled(bar.expand2(vec2(1.6, 1.0)), CornerRadius::same(4), theme::tint(theme::accent(), (42.0 * t_sel).round() as u8));
                            }
                            p.rect_filled(
                                bar,
                                CornerRadius::same(3),
                                theme::mix(theme::mix(theme::border_strong(), theme::accent_hover(), t_hov), theme::accent(), t_sel),
                            );
                        }

                        let cy = rect.center().y + 0.8 * t_press;
                        let mut x = rect.left();
                        // 鼠标移上来 / 选中时文件列向右轻滑，形成“抓住这一行”的手感
                        let nudge = 1.8 * t_hov + 2.6 * t_sel;

                        // 文件：类型图标 + 名称 + 输出文件名 + 选中角标
                        let (m_bg, m_fg) = mode_colors(r.mode);
                        let tile_sz = 22.0 + 1.2 * t_hov + 1.8 * t_sel + 0.6 * pop;
                        let tile = Rect::from_center_size(pos2(x + 21.0 + nudge, cy), vec2(tile_sz, tile_sz));
                        p.rect_filled(tile, CornerRadius::same(5), m_bg);
                        draw_mode_glyph(p, r.mode, tile.center(), m_fg);
                        if t_sel > 0.01 {
                            let bc = pos2(tile.right() - 1.0, tile.bottom() - 1.0);
                            let br = 6.4 * (0.45 + 0.55 * t_sel) + 1.3 * pop;
                            p.circle_filled(bc, br + 1.4, theme::surface());
                            p.circle_filled(bc, br, theme::accent());
                            let white = theme::tint(theme::on_accent(), (255.0 * t_sel.clamp(0.0, 1.0)).round() as u8);
                            theme::check_mark(p, bc, 9.6, white, t_sel);
                        }
                        let name_col = if matches!(r.state, TaskState::Canceled | TaskState::Skipped) {
                            theme::text_3()
                        } else {
                            theme::mix(theme::text(), theme::accent_press(), 0.62 * t_sel)
                        };
                        let name_font = if t_sel > 0.45 { theme::medium(12.0) } else { theme::regular(12.0) };
                        p.text(
                            pos2(x + 40.0 + nudge, cy - 7.0),
                            Align2::LEFT_CENTER,
                            truncate_chars(&r.name, max_name_chars),
                            name_font,
                            name_col,
                        );
                        p.text(
                            pos2(x + 40.0 + nudge, cy + 9.0),
                            Align2::LEFT_CENTER,
                            truncate_chars(&format!("→ {}", r.out_name), max_name_chars),
                            theme::regular(10.3),
                            theme::mix(theme::text_3(), theme::accent(), 0.45 * t_sel),
                        );
                        x += cols.name;

                        // 状态：圆点 + 文字（等待/取消/暂停为空心点；转换中 / 探测中带呼吸脉冲）
                        let sc = if r.paused { theme::warn() } else { state_color(r.state) };
                        let dot = pos2(x + 10.0, cy);
                        if r.paused || matches!(r.state, TaskState::Wait | TaskState::Paused | TaskState::Canceled | TaskState::Skipped) {
                            p.circle_stroke(dot, 3.0, Stroke::new(1.4, sc));
                        } else if matches!(r.state, TaskState::Running | TaskState::Probing) {
                            let time = ui.ctx().input(|i| i.time) as f32;
                            let ph = (time * 2.2).sin() * 0.5 + 0.5;
                            p.circle_filled(dot, 3.1 + 0.5 * ph, sc);
                            let ring_a = ((1.0 - ph) * 110.0).round() as u8;
                            p.circle_stroke(dot, 3.8 + 4.2 * ph, Stroke::new(1.2, theme::tint(sc, ring_a)));
                        } else {
                            p.circle_filled(dot, 3.3, sc);
                        }
                        let state_label = if r.paused { "已暂停" } else { r.state.label() };
                        p.text(
                            pos2(x + 19.0, cy),
                            Align2::LEFT_CENTER,
                            state_label,
                            theme::regular(11.5),
                            if r.paused {
                                theme::warn()
                            } else if r.state == TaskState::Wait {
                                theme::text_2()
                            } else {
                                sc
                            },
                        );
                        x += cols.state;

                        // 进度：圆角细进度条 + 百分比（填充宽度平滑过渡，不再一截一截跳）
                        let bar = Rect::from_min_size(pos2(x + 2.0, cy - 3.0), vec2(84.0, 6.0));
                        p.rect_filled(bar, CornerRadius::same(3), theme::track());
                        if let Some(f) = progress_frac(r) {
                            let smooth = ui.ctx().animate_value_with_time(Id::new(("ff_pbar", r.uid)), f, 0.28);
                            if smooth > 0.004 {
                                let fw = (bar.width() * smooth).clamp(6.0, bar.width());
                                let fill = Rect::from_min_size(bar.min, vec2(fw, bar.height()));
                                let fc = if r.paused {
                                    theme::warn()
                                } else {
                                    match r.state {
                                        TaskState::Done => theme::success(),
                                        TaskState::Failed => theme::danger(),
                                        _ => theme::accent(),
                                    }
                                };
                                p.rect_filled(fill, CornerRadius::same(3), fc);
                            }
                        }
                        p.text(
                            pos2(x + 92.0, cy),
                            Align2::LEFT_CENTER,
                            progress_text(r),
                            theme::regular(11.0),
                            theme::text_2(),
                        );
                        x += cols.progress;

                        // 大小
                        let size_text = if r.src_size > 0 { fmt_size(r.src_size) } else { "—".to_string() };
                        p.text(
                            pos2(x + cols.size - 8.0, cy),
                            Align2::RIGHT_CENTER,
                            size_text,
                            theme::regular(11.0),
                            theme::text_2(),
                        );
                        x += cols.size;

                        // 剩余
                        p.text(
                            pos2(x + cols.left / 2.0, cy),
                            Align2::CENTER_CENTER,
                            left_text(r),
                            theme::regular(11.0),
                            theme::text_2(),
                        );
                        x += cols.left;

                        // 说明
                        let note = note_text(r);
                        if !note.is_empty() {
                            let note_col = if r.state == TaskState::Failed {
                                theme::danger()
                            } else if r.state == TaskState::Wait && !r.preflight_note.is_empty() {
                                theme::warn()
                            } else {
                                theme::text_2()
                            };
                            let note_font = if r.state == TaskState::Failed { theme::regular(11.0) } else { theme::regular(11.0) };
                            p.text(
                                pos2(x + 8.0, cy),
                                Align2::LEFT_CENTER,
                                truncate_chars(&note, max_note_chars),
                                note_font,
                                note_col,
                            );
                        }

                        let row_clicked = resp.clicked();
                        theme::click_pulse(ui, Id::new(("ff_row_pulse", r.uid)), row_r, row_clicked, theme::accent());
                        let hover = if r.error.is_empty() {
                            let mut s = format!("{}\n输出：{}\n双击打开设置 · 右键更多操作", r.name, r.dst.to_string_lossy());
                            if r.paused {
                                s.push_str("\n状态：已暂停");
                            }
                            s
                        } else {
                            format!("{}\n输出：{}\n错误：{}\n右键可查看日志", r.name, r.dst.to_string_lossy(), r.error)
                        };
                        let resp = resp.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(hover);
                        if resp.clicked() {
                            let multi = ui.ctx().input(|i| i.modifiers.ctrl || i.modifiers.command || i.modifiers.shift);
                            click_select = Some((r.uid, multi));
                        }
                        if resp.double_clicked() {
                            double_click = Some(r.uid);
                        }
                        let uid = r.uid;
                        let row_mode = r.mode;
                        let row_state = r.state;
                        let row_paused = r.paused;
                        let sub_tracks = r.sub_tracks.clone();
                        resp.context_menu(|ui| {
                            style_menu(ui);
                            ui.set_min_width(170.0);
                            if row_mode != Mode::Subtitle && theme::menu_action(ui, "任务设置").clicked() {
                                events.push((RowAction::Options, uid));
                                ui.close();
                            }
                            if matches!(row_state, TaskState::Running | TaskState::Wait | TaskState::Paused) {
                                let label = if row_paused || row_state == TaskState::Paused { "继续任务" } else { "暂停任务" };
                                if theme::menu_action(ui, label).clicked() {
                                    events.push((RowAction::PauseToggle, uid));
                                    ui.close();
                                }
                            }
                            if theme::menu_action(ui, "查看日志").clicked() {
                                events.push((RowAction::Log, uid));
                                ui.close();
                            }
                            if theme::menu_action(ui, "重试").clicked() {
                                events.push((RowAction::Retry, uid));
                                ui.close();
                            }
                            if theme::menu_action(ui, "复制任务").clicked() {
                                events.push((RowAction::Duplicate, uid));
                                ui.close();
                            }
                            if theme::menu_action(ui, "上移").clicked() {
                                events.push((RowAction::MoveUp, uid));
                                ui.close();
                            }
                            if theme::menu_action(ui, "下移").clicked() {
                                events.push((RowAction::MoveDown, uid));
                                ui.close();
                            }
                            if row_mode == Mode::Video {
                                ui.separator();
                                if sub_tracks.is_empty() {
                                    if theme::menu_action(ui, "提取字幕为 SRT").clicked() {
                                        events.push((RowAction::ExtractSub(0), uid));
                                        ui.close();
                                    }
                                } else {
                                    ui.menu_button("提取字幕为 SRT…", |ui| {
                                        style_menu(ui);
                                        for (i, label) in sub_tracks.iter().enumerate() {
                                            if theme::menu_action(ui, label.as_str()).clicked() {
                                                events.push((RowAction::ExtractSub(i), uid));
                                                ui.close();
                                            }
                                        }
                                    });
                                }
                            }
                            ui.separator();
                            if theme::menu_action(ui, "打开输出位置").clicked() {
                                events.push((RowAction::OpenOut, uid));
                                ui.close();
                            }
                            if theme::menu_action_danger(ui, "删除").clicked() {
                                events.push((RowAction::Delete, uid));
                                ui.close();
                            }
                        });
                    }
                });

            if let Some((uid, multi)) = click_select {
                if multi {
                    if !app.selected.remove(&uid) {
                        app.selected.insert(uid);
                    }
                } else {
                    app.selected.clear();
                    app.selected.insert(uid);
                }
            }
            if let Some(uid) = double_click {
                if let Some(t) = app.tasks.iter().find(|t| t.uid == uid) {
                    if t.state == TaskState::Done || t.state == TaskState::Skipped {
                        let target = t.dst.parent().map(|p| p.to_path_buf()).unwrap_or_else(|| t.dst.clone());
                        open_in_explorer(&target);
                    } else if t.state.is_busy() {
                        app.set_status("任务正在转换中，完成或停止后才能修改设置", false);
                    } else if t.mode == Mode::Subtitle {
                        app.set_status("字幕提取任务无需设置；如需换字幕轨，请在视频任务上重新提取", false);
                    } else {
                        let title = format!("任务设置 — {}", t.name());
                        app.open_options_for_tasks(&[uid], title);
                    }
                }
            }
            for (act, uid) in events {
                match act {
                    RowAction::Options => {
                        if let Some(t) = app.tasks.iter().find(|t| t.uid == uid) {
                            if t.state.is_busy() {
                                app.set_status("任务正在转换中，完成或停止后才能修改设置", false);
                            } else if t.mode == Mode::Subtitle {
                                app.set_status("字幕提取任务无需设置；如需换字幕轨，请在视频任务上重新提取", false);
                            } else {
                                let title = format!("任务设置 — {}", t.name());
                                app.open_options_for_tasks(&[uid], title);
                            }
                        }
                    }
                    RowAction::Log => {
                        app.log_uid = Some(uid);
                    }
                    RowAction::Retry => {
                        app.selected.clear();
                        app.selected.insert(uid);
                        app.retry_action();
                    }
                    RowAction::OpenOut => {
                        if let Some(t) = app.tasks.iter().find(|t| t.uid == uid) {
                            if t.dst.exists() {
                                let target = t.dst.parent().map(|p| p.to_path_buf()).unwrap_or_else(|| t.dst.clone());
                                open_in_explorer(&target);
                            } else {
                                app.open_output_dir();
                            }
                        }
                    }
                    RowAction::Delete => {
                        app.selected.clear();
                        app.selected.insert(uid);
                        app.request_delete();
                    }
                    RowAction::PauseToggle => {
                        app.toggle_pause_task(uid);
                    }
                    RowAction::Duplicate => {
                        app.selected.clear();
                        app.selected.insert(uid);
                        app.duplicate_selected();
                    }
                    RowAction::MoveUp => {
                        app.selected.clear();
                        app.selected.insert(uid);
                        app.move_selected(-1);
                    }
                    RowAction::MoveDown => {
                        app.selected.clear();
                        app.selected.insert(uid);
                        app.move_selected(1);
                    }
                    RowAction::ExtractSub(track_idx) => {
                        app.add_subtitle_extract_task(uid, track_idx);
                    }
                }
            }
        });
}

// ───────────────────────────── 底部操作栏 + 状态条 ─────────────────────────────

fn draw_bottom_bar(app: &mut FormatFactoryApp, root: &mut Ui) {
    egui::Panel::bottom("ff_bottom")
        .exact_size(60.0)
        .frame(Frame::new().fill(theme::surface()))
        .show(root, |ui| {
            let full = ui.max_rect();
            let p = ui.painter().clone();
            let mist = theme::is_mist();
            p.rect_filled(full, CornerRadius::ZERO, theme::surface());
            p.line_segment(
                [full.left_top(), full.right_top()],
                Stroke::new(if mist { 1.5 } else { 1.0 }, if mist { theme::accent_edge() } else { theme::divider() }),
            );

            let (total, wait, busy, done, failed, _canceled, _skipped) = app.counts();
            let start_enabled = wait > 0 && app.engine.is_some() && !app.hw_probing;

            // 右侧：输出目录芯片 + 更改…
            let right_w = 320.0;
            let right_area = Rect::from_min_max(
                pos2(full.right() - right_w - 12.0, full.top() + 14.0),
                pos2(full.right() - 12.0, full.bottom() - 14.0),
            );
            let out_path = app.config.output_path(&app.paths);
            let out_full = out_path.to_string_lossy().to_string();
            let out_short = short_dir(&out_full);
            ui.scope_builder(
                egui::UiBuilder::new()
                    .id_salt("ff_bottom_dir")
                    .max_rect(right_area)
                    .layout(Layout::right_to_left(Align::Center)),
                |ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    if button(ui, "更改…", None, BtnKind::Secondary, true, Some(64.0), 30.0)
                        .on_hover_text("选择新的输出目录（立即保存；等待中的任务会改到新目录）")
                        .clicked()
                    {
                        app.change_output_dir();
                    }
                    let chip_w = 238.0;
                    let (rect, resp) = ui.allocate_exact_size(vec2(chip_w, 30.0), Sense::click());
                    let t = ui.ctx().animate_bool_with_time(resp.id.with("h"), resp.hovered(), 0.12);
                    let tp = ui.ctx().animate_bool_with_time(resp.id.with("p"), resp.is_pointer_button_down_on(), 0.05);
                    let lift = -1.4 * t * (1.0 - tp) + 0.8 * tp;
                    let r = Rect::from_center_size(rect.center() + vec2(0.0, lift), rect.size() * (1.0 - 0.03 * tp));
                    let p = ui.painter();
                    theme::glow(p, r, theme::r_ctrl(), theme::accent(), t * (1.0 - 0.5 * tp));
                    if t > 0.02 {
                        let a = (20.0 * t * (1.0 - tp)).round() as u8;
                        p.rect_filled(
                            Rect::from_min_size(r.min + vec2(0.0, 2.2), r.size()).expand2(vec2(0.0, 1.0)),
                            CornerRadius::same(theme::r_ctrl() + 1),
                            Color32::from_black_alpha(a),
                        );
                    }
                    p.rect_filled(r, CornerRadius::same(theme::r_ctrl()), theme::mix(theme::surface_2(), theme::accent_soft(), t));
                    p.rect_stroke(
                        r,
                        CornerRadius::same(theme::r_ctrl()),
                        Stroke::new(1.0 + 0.3 * t, theme::mix(theme::border(), theme::accent(), t)),
                        StrokeKind::Inside,
                    );
                    draw_icon_animated(
                        p,
                        BtnIcon::OpenFolder,
                        pos2(r.left() + 15.0 + 2.0 * t, r.center().y),
                        theme::mix(theme::accent(), theme::blue_dark(), t),
                        t,
                        tp,
                    );
                    p.text(
                        pos2(r.left() + 30.0 + 2.0 * t, r.center().y),
                        Align2::LEFT_CENTER,
                        truncate_chars(&out_short, 22),
                        theme::regular(11.3),
                        theme::mix(theme::text_2(), theme::text(), t),
                    );
                    let chip_id = resp.id;
                    let chip_clicked = resp
                        .on_hover_cursor(CursorIcon::PointingHand)
                        .on_hover_text(format!("输出目录：{out_full}\n点击打开"))
                        .clicked();
                    theme::click_pulse(ui, chip_id, r, chip_clicked, theme::accent());
                    if chip_clicked {
                        app.open_output_dir();
                    }
                },
            );

            // 左侧：开始 / 停止 + 总进度
            let left_area = Rect::from_min_max(
                pos2(full.left() + 14.0, full.top() + 12.0),
                pos2(full.right() - right_w - 24.0, full.bottom() - 12.0),
            );
            ui.scope_builder(
                egui::UiBuilder::new()
                    .id_salt("ff_bottom_left")
                    .max_rect(left_area)
                    .layout(Layout::left_to_right(Align::Center)),
                |ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    if button(ui, "开始转换", Some(BtnIcon::Play), BtnKind::Primary, start_enabled, Some(118.0), 36.0)
                        .on_hover_text("开始转换（Enter）")
                        .clicked()
                    {
                        app.start_clicked();
                    }
                    if button(ui, "停止", Some(BtnIcon::Stop), BtnKind::Secondary, busy > 0, Some(84.0), 36.0)
                        .on_hover_text("中止正在进行的转换")
                        .clicked()
                    {
                        app.stop_clicked();
                    }
                    ui.add_space(8.0);
                    let (srect, _) = ui.allocate_exact_size(vec2(1.0, 24.0), Sense::hover());
                    ui.painter().rect_filled(srect, CornerRadius::ZERO, theme::divider());
                    ui.add_space(8.0);

                    let pct = app.overall_percent();
                    let pct_txt = if total > 0 { format!("{pct:.0}%") } else { "—".into() };
                    let stats = if total > 0 {
                        format!("等待 {wait} · 进行中 {busy} · 完成 {done} · 失败 {failed}")
                    } else {
                        "还没有任务".to_string()
                    };
                    let pct_font = theme::medium(12.5);
                    let stats_font = theme::regular(11.0);
                    let pct_w = text_w(ui, &pct_txt, pct_font.clone());
                    let rem = ui.available_width();
                    // 窄窗口时自动压缩进度条并把统计文字截断，绝不和右侧输出目录重叠
                    let stats_budget = (rem * 0.52).clamp(64.0, 240.0);
                    let stats_max = ((stats_budget / 7.6).floor() as usize).max(4);
                    let track_w = (rem - pct_w - stats_budget - 28.0).clamp(44.0, 190.0);
                    let (trect, _) = ui.allocate_exact_size(vec2(track_w, 8.0), Sense::hover());
                    let track = Rect::from_center_size(trect.center(), vec2(track_w, 8.0));
                    ui.painter().rect_filled(track, CornerRadius::same(4), theme::track());
                    let f = (pct / 100.0).clamp(0.0, 1.0);
                    // 总进度平滑过渡（任务完成时慢慢推满再变绿）
                    let smooth = ui.ctx().animate_value_with_time(Id::new("ff_total_pbar"), f, 0.30);
                    if total > 0 && smooth > 0.004 {
                        let fw = (track.width() * smooth).clamp(6.0, track.width());
                        let fill = Rect::from_min_size(track.min, vec2(fw, track.height()));
                        let fc = if f >= 0.999 { theme::success() } else { theme::accent() };
                        ui.painter().rect_filled(fill, CornerRadius::same(4), fc);
                    }
                    ui.label(theme::rich(pct_txt, pct_font, theme::text()));
                    ui.label(theme::rich(truncate_chars(&stats, stats_max), stats_font, theme::text_2()));
                },
            );
        });
}

fn draw_status_strip(app: &mut FormatFactoryApp, root: &mut Ui) {
    egui::Panel::bottom("ff_statusbar")
        .exact_size(26.0)
        .frame(Frame::new().fill(theme::surface_2()))
        .show(root, |ui| {
            let full = ui.max_rect();
            let p = ui.painter().clone();
            p.rect_filled(full, CornerRadius::ZERO, theme::surface_2());
            p.line_segment([full.left_top(), full.right_top()], Stroke::new(1.0, theme::divider()));
            let cy = full.center().y;
            let (_, _, busy, _, _, _, _) = app.counts();

            // 左：状态圆点 + 状态文案（转换中圆点带呼吸脉冲）
            let status_text = if app.status.is_empty() { "就绪" } else { app.status.as_str() };
            let (dot_c, txt_c) = if app.status_error {
                (theme::danger(), theme::danger())
            } else {
                (theme::success(), theme::text_2())
            };
            if busy > 0 && !app.status_error {
                let time = ui.ctx().input(|i| i.time) as f32;
                let ph = (time * 3.4).sin() * 0.5 + 0.5;
                let ring_a = ((1.0 - ph) * 110.0).round() as u8;
                p.circle_stroke(pos2(full.left() + 16.0, cy), 3.0 + 3.6 * ph, Stroke::new(1.0, theme::tint(dot_c, ring_a)));
            }
            p.circle_filled(pos2(full.left() + 16.0, cy), 3.0, dot_c);
            p.text(
                pos2(full.left() + 26.0, cy),
                Align2::LEFT_CENTER,
                truncate_chars(status_text, 110),
                theme::regular(11.0),
                txt_c,
            );

            // 右：硬件加速信息 + 状态圆点
            let (hw_text, hw_color) = hw_status_text(app);
            let tw = text_w(ui, &hw_text, theme::regular(11.0));
            p.text(pos2(full.right() - 14.0, cy), Align2::RIGHT_CENTER, &hw_text, theme::regular(11.0), hw_color);
            p.circle_filled(pos2(full.right() - 14.0 - tw - 9.0, cy), 3.0, hw_color);
        });
}

// ───────────────────────────── 拖放遮罩 / 工具函数 ─────────────────────────────

fn draw_overlay(ctx: &egui::Context) {
    let hovering = ctx.input(|i| !i.raw.hovered_files.is_empty());
    if !hovering {
        return;
    }
    let rect = ctx.content_rect();
    egui::Area::new(Id::new("ff_drop_overlay"))
        .order(egui::Order::Foreground)
        .fixed_pos(rect.min)
        .show(ctx, |ui| {
            let (r, _) = ui.allocate_exact_size(rect.size(), Sense::hover());
            let p = ui.painter();
            p.rect_filled(r, CornerRadius::ZERO, theme::tint(theme::accent(), 24));
            let inner = r.shrink(22.0);
            p.rect_filled(inner, CornerRadius::same(12), theme::tint(theme::surface(), 244));
            p.rect_stroke(inner, CornerRadius::same(12), Stroke::new(2.0, theme::accent()), StrokeKind::Inside);
            p.text(
                inner.center() - vec2(0.0, 15.0),
                Align2::CENTER_CENTER,
                "松开鼠标添加文件 / 文件夹",
                theme::bold(16.0),
                theme::text(),
            );
            p.text(
                inner.center() + vec2(0.0, 15.0),
                Align2::CENTER_CENTER,
                "支持视频 · 音频 · 图片",
                theme::regular(11.5),
                theme::text_2(),
            );
        });
}

/// 输出目录太长时只留末尾两级，前面用省略号（完整路径在悬停提示里）。
fn short_dir(s: &str) -> String {
    if s.chars().count() <= 30 {
        return s.to_string();
    }
    let parts: Vec<&str> = s.split(['\\', '/']).filter(|p| !p.is_empty()).collect();
    if parts.len() <= 2 {
        return s.to_string();
    }
    let tail = &parts[parts.len() - 2..];
    format!("…\\{}", tail.join("\\"))
}

fn truncate_chars(s: &str, max_chars: usize) -> String {
    let count = s.chars().count();
    if count <= max_chars {
        s.to_string()
    } else {
        let mut out: String = s.chars().take(max_chars.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}
//! 界面主题：「暖纸白 + 墨色主按钮 + 靛蓝点缀」。
//!
//! 设计基准：
//!   · 底色用偏暖的纸白（不是冷蓝灰），白卡片靠暖灰描边分层，避免医院感的蓝灰底；
//!   · 主按钮用近黑墨色（白字），蓝色只保留给进度 / 选中 / 运行中 / 焦点等少量信号；
//!   · 主蓝从高饱和亮蓝换成更沉稳的靛蓝，且只做点缀（10% 面积）；
//!   · 语义色（成功 / 警告 / 危险）同样降饱和偏暖，与暖底统一。
//!
//! 同时保留旧常量名作为别名（BLUE / BORDER / TEXT_DIM …），让尚未改写的引用保持编译且自动换肤。

use eframe::egui::{
    self, pos2, vec2, Align2, Color32, CornerRadius, CursorIcon, FontData, FontDefinitions, FontFamily, FontId, Id,
    Painter, Pos2, Rect, Response, Sense, Shadow, Stroke, StrokeKind, TextStyle, Ui,
};
use std::sync::Arc;

// ── 圆角 token ───────────────────────────────────────────────────────
/// 顶层容器（弹窗 / 卡片）
pub const R_WIN: u8 = 8;
/// 页内控件（按钮 / 输入框 / 列表行）
pub const R_CTRL: u8 = 4;
/// 小标签
pub const R_SM: u8 = 2;

// ── 配色方案（运行时切换：纸白 / 夜幕 / 松雾青）─────────────────────────
// 全部颜色集中在这三套调色板里，界面绘制只读 `theme::xxx()`，切换时整窗即时换肤。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum AppTheme {
    /// 暖纸白 + 墨色主按钮 + 靛蓝点缀（默认，原版配色）
    #[default]
    Paper,
    /// 夜间模式：深墨蓝底 + 亮靛蓝点缀
    Night,
    /// 松雾青：清冷青绿浅色系
    Mist,
}

impl AppTheme {
    pub const ALL: [AppTheme; 3] = [AppTheme::Paper, AppTheme::Night, AppTheme::Mist];

    pub fn key(self) -> &'static str {
        match self {
            AppTheme::Paper => "paper",
            AppTheme::Night => "night",
            AppTheme::Mist => "mist",
        }
    }

    pub fn from_key(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "night" | "dark" => AppTheme::Night,
            "mist" | "teal" | "pine" => AppTheme::Mist,
            _ => AppTheme::Paper,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            AppTheme::Paper => "纸白",
            AppTheme::Night => "夜幕",
            AppTheme::Mist => "松雾青",
        }
    }

    pub fn subtitle(self) -> &'static str {
        match self {
            AppTheme::Paper => "暖纸浅色 · 经典",
            AppTheme::Night => "夜间深色 · 不刺眼",
            AppTheme::Mist => "深松顶栏 · 青雾底",
        }
    }

    pub fn palette(self) -> Palette {
        match self {
            AppTheme::Paper => Palette::PAPER,
            AppTheme::Night => Palette::NIGHT,
            AppTheme::Mist => Palette::MIST,
        }
    }

    pub fn is_dark(self) -> bool {
        matches!(self, AppTheme::Night)
    }
}

const fn hex(v: u32) -> Color32 {
    Color32::from_rgb((v >> 16) as u8, ((v >> 8) & 0xFF) as u8, (v & 0xFF) as u8)
}

#[derive(Clone, Copy)]
pub struct Palette {
    pub bg: Color32,
    pub surface: Color32,
    pub surface_2: Color32,
    pub surface_hover: Color32,
    pub divider: Color32,
    pub border: Color32,
    pub border_strong: Color32,
    pub text: Color32,
    pub text_2: Color32,
    pub text_3: Color32,
    pub ink: Color32,
    pub ink_hover: Color32,
    pub ink_press: Color32,
    pub on_ink: Color32,
    pub on_accent: Color32,
    pub on_danger: Color32,
    pub accent: Color32,
    pub accent_hover: Color32,
    pub accent_press: Color32,
    pub accent_soft: Color32,
    pub accent_soft_hover: Color32,
    pub accent_edge: Color32,
    pub success: Color32,
    pub success_soft: Color32,
    pub warn: Color32,
    pub warn_soft: Color32,
    pub danger: Color32,
    pub danger_soft: Color32,
    pub danger_edge: Color32,
    pub danger_btn: Color32,
    pub danger_btn_hover: Color32,
    pub danger_btn_press: Color32,
    pub btn_face: Color32,
    pub btn_press: Color32,
    pub track: Color32,
    pub disabled_bg: Color32,
    pub disabled_fg: Color32,
    pub card_bg: Color32,
    pub card_border: Color32,
    pub seg_track: Color32,
}

impl Palette {
    pub const PAPER: Self = Self {
        bg: hex(0xF4F3EF),
        surface: hex(0xFFFFFF),
        surface_2: hex(0xFAF9F6),
        surface_hover: hex(0xF1EFEA),
        divider: hex(0xEEECE6),
        border: hex(0xE3E0D9),
        border_strong: hex(0xCEC9BF),
        text: hex(0x1F1E1B),
        text_2: hex(0x5B5852),
        text_3: hex(0x706B63),
        ink: hex(0x1E1D1A),
        ink_hover: hex(0x35332F),
        ink_press: hex(0x0F0F0D),
        on_ink: hex(0xFFFFFF),
        on_accent: hex(0xFFFFFF),
        on_danger: hex(0xFFFFFF),
        accent: hex(0x2B59C3),
        accent_hover: hex(0x3D6AD4),
        accent_press: hex(0x21479E),
        accent_soft: hex(0xEDF1FB),
        accent_soft_hover: hex(0xE0E8F8),
        accent_edge: hex(0xC3D0EF),
        success: hex(0x1C8A5A),
        success_soft: hex(0xE8F4EE),
        warn: hex(0xB06A12),
        warn_soft: hex(0xFAF1E1),
        danger: hex(0xC6412F),
        danger_soft: hex(0xFBEDEA),
        danger_edge: hex(0xF0C8C1),
        danger_btn: hex(0xC6412F),
        danger_btn_hover: hex(0xD65847),
        danger_btn_press: hex(0xA83526),
        btn_face: hex(0xFFFFFF),
        btn_press: hex(0xEFEDE7),
        track: hex(0xE8E5DE),
        disabled_bg: hex(0xF0EEEA),
        disabled_fg: hex(0xACA79F),
        card_bg: hex(0xFAF8F4),
        card_border: hex(0xE9E5DD),
        seg_track: hex(0xECE9E2),
    };

    pub const NIGHT: Self = Self {
        bg: hex(0x0F1115),
        surface: hex(0x181B21),
        surface_2: hex(0x1F232B),
        surface_hover: hex(0x272C36),
        divider: hex(0x262B34),
        border: hex(0x323945),
        border_strong: hex(0x4A5465),
        text: hex(0xECEBE7),
        text_2: hex(0xB3B8C2),
        text_3: hex(0x7F8794),
        ink: hex(0xE9E7E1),
        ink_hover: hex(0xFAF9F5),
        ink_press: hex(0xCFCCC3),
        on_ink: hex(0x15171B),
        on_accent: hex(0x0C111C),
        on_danger: hex(0xFFFFFF),
        accent: hex(0x6B93FF),
        accent_hover: hex(0x85A7FF),
        accent_press: hex(0xA9C2FF),
        accent_soft: hex(0x1B2942),
        accent_soft_hover: hex(0x223552),
        accent_edge: hex(0x334C76),
        success: hex(0x52C98E),
        success_soft: hex(0x142D22),
        warn: hex(0xE6A85C),
        warn_soft: hex(0x342616),
        danger: hex(0xF1766A),
        danger_soft: hex(0x341B1B),
        danger_edge: hex(0x5C2D2B),
        danger_btn: hex(0xC94A3F),
        danger_btn_hover: hex(0xD85A4F),
        danger_btn_press: hex(0xA9372E),
        btn_face: hex(0x1B1F26),
        btn_press: hex(0x2A303A),
        track: hex(0x2D333E),
        disabled_bg: hex(0x22262E),
        disabled_fg: hex(0x626A77),
        card_bg: hex(0x1B1F26),
        card_border: hex(0x2E3540),
        seg_track: hex(0x262C35),
    };

    pub const MIST: Self = Self {
        // 比纸白明显更冷、更绿：青雾底 + 深松顶栏 + 松针绿主色。
        bg: hex(0xDBEBE5),
        surface: hex(0xF8FCFA),
        surface_2: hex(0xEEF7F3),
        surface_hover: hex(0xDCEFE8),
        divider: hex(0xCBDED6),
        border: hex(0xB8D0C6),
        border_strong: hex(0x89A99D),
        text: hex(0x10231F),
        text_2: hex(0x3D534D),
        text_3: hex(0x6E857F),
        ink: hex(0x103A32),
        ink_hover: hex(0x1A5147),
        ink_press: hex(0x08251F),
        on_ink: hex(0xF4FCF9),
        on_accent: hex(0xFFFFFF),
        on_danger: hex(0xFFFFFF),
        accent: hex(0x0B7C70),
        accent_hover: hex(0x129C8D),
        accent_press: hex(0x075C54),
        accent_soft: hex(0xCEECE3),
        accent_soft_hover: hex(0xB8E2D6),
        accent_edge: hex(0x74C2B4),
        success: hex(0x177E54),
        success_soft: hex(0xD9F1E6),
        warn: hex(0xA35E0E),
        warn_soft: hex(0xF8EEDC),
        danger: hex(0xBD4333),
        danger_soft: hex(0xFAEBE7),
        danger_edge: hex(0xEBC2B9),
        danger_btn: hex(0xBD4333),
        danger_btn_hover: hex(0xD15645),
        danger_btn_press: hex(0x993426),
        btn_face: hex(0xFFFFFF),
        btn_press: hex(0xD0E8E0),
        track: hex(0xC7DDD5),
        disabled_bg: hex(0xDCEBE5),
        disabled_fg: hex(0x91A8A0),
        card_bg: hex(0xF1FAF6),
        card_border: hex(0xC6DED4),
        seg_track: hex(0xD2E7DF),
    };
}

thread_local! {
    static ACTIVE_THEME: std::cell::Cell<AppTheme> = const { std::cell::Cell::new(AppTheme::Paper) };
    static ACTIVE_PALETTE: std::cell::Cell<Palette> = const { std::cell::Cell::new(Palette::PAPER) };
}

/// 当前线程正在使用的调色板（界面全部运行在 UI 线程；测试线程各自独立互不干扰）。
pub fn pal() -> Palette {
    ACTIVE_PALETTE.with(|c| c.get())
}

pub fn active_theme() -> AppTheme {
    ACTIVE_THEME.with(|c| c.get())
}

/// 当前是否为「松雾青」主题：该主题使用独立版式（深松顶栏、圆润控件、青雾背景装饰）。
pub fn is_mist() -> bool {
    active_theme() == AppTheme::Mist
}

/// 控件圆角：松雾青用更柔和的 10px，其余主题保持 4px 的利落感。
pub fn r_ctrl() -> u8 {
    if is_mist() { 10 } else { R_CTRL }
}

/// 卡片/弹窗圆角。
pub fn r_card() -> u8 {
    if is_mist() { 16 } else { 10 }
}

/// 顶层窗口圆角。
pub fn r_win() -> u8 {
    if is_mist() { 16 } else { R_WIN }
}

/// 列表行圆角。
pub fn r_row() -> u8 {
    if is_mist() { 11 } else { 8 }
}

/// 按像素宽度把文本截断成「前缀…」；不会超出给定宽度。
pub fn ellipsize(ui: &Ui, text: &str, font: &FontId, max_w: f32) -> String {
    let measure = |s: &str| -> f32 {
        ui.ctx()
            .fonts_mut(|f| f.layout_no_wrap(s.to_string(), font.clone(), Color32::WHITE).size().x)
    };
    if max_w <= 0.0 {
        return String::new();
    }
    if measure(text) <= max_w {
        return text.to_string();
    }
    let chars: Vec<char> = text.chars().collect();
    let mut lo = 0usize;
    let mut hi = chars.len();
    while lo < hi {
        let mid = (lo + hi + 1) / 2;
        let cand = format!("{}…", chars[..mid].iter().collect::<String>());
        if measure(&cand) <= max_w {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    if lo == 0 {
        "…".to_string()
    } else {
        format!("{}…", chars[..lo].iter().collect::<String>())
    }
}

/// 切换调色板；绘制下一帧前需调用 `apply_visuals(ctx)` 让 egui 内置控件样式同步。
pub fn set_theme(t: AppTheme) {
    ACTIVE_THEME.with(|c| c.set(t));
    ACTIVE_PALETTE.with(|c| c.set(t.palette()));
}

macro_rules! palette_colors {
    ($($name:ident => $field:ident),* $(,)?) => {
        $(
            #[inline]
            pub fn $name() -> Color32 { pal().$field }
        )*
    };
}

palette_colors! {
    bg => bg, surface => surface, surface_2 => surface_2, surface_hover => surface_hover,
    divider => divider, border => border, border_strong => border_strong,
    text => text, text_2 => text_2, text_3 => text_3,
    ink => ink, ink_hover => ink_hover, ink_press => ink_press,
    on_ink => on_ink, on_accent => on_accent, on_danger => on_danger,
    accent => accent, accent_hover => accent_hover, accent_press => accent_press,
    accent_soft => accent_soft, accent_soft_hover => accent_soft_hover, accent_edge => accent_edge,
    success => success, success_soft => success_soft, warn => warn, warn_soft => warn_soft,
    danger => danger, danger_soft => danger_soft, danger_edge => danger_edge,
    danger_btn => danger_btn, danger_btn_hover => danger_btn_hover, danger_btn_press => danger_btn_press,
    btn_face => btn_face, btn_press => btn_press, track => track,
    disabled_bg => disabled_bg, disabled_fg => disabled_fg,
    card_bg => card_bg, card_border => card_border, seg_track => seg_track,
}

// 兼容别名（旧 token 名 → 调色板字段）
pub fn white() -> Color32 { surface() }
pub fn blue_dark() -> Color32 { accent_press() }
pub fn text_dim() -> Color32 { text_2() }
pub fn text_gray() -> Color32 { text_3() }
pub fn text_secondary() -> Color32 { text_2() }
pub fn green() -> Color32 { success() }
pub fn red() -> Color32 { danger() }
pub fn orange() -> Color32 { warn() }

// 颜色混合：a → b 按 t 过渡（悬停渐变用）
pub fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let m = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgb(m(a.r(), b.r()), m(a.g(), b.g()), m(a.b(), b.b()))
}

// ── 统一交互反馈动画（悬停 / 按压 / 选中 / 点击波纹）────────────────────
/// 0 → 1 → 0 的弹性峰值：选中瞬间让控件“弹一下”。
pub fn pop(t: f32) -> f32 {
    (t.clamp(0.0, 1.0) * std::f32::consts::PI).sin()
}

/// 柔和外发光：先画两层向外扩散的圆角底，随后主体会把中间盖住，只露出外沿光晕。
pub fn glow(p: &Painter, r: Rect, radius: u8, color: Color32, strength: f32) {
    let s = strength.clamp(0.0, 1.0);
    if s <= 0.01 {
        return;
    }
    p.rect_filled(
        r.expand(4.0),
        CornerRadius::same(radius.saturating_add(4)),
        tint(color, (20.0 * s).round() as u8),
    );
    p.rect_filled(
        r.expand(2.0),
        CornerRadius::same(radius.saturating_add(2)),
        tint(color, (38.0 * s).round() as u8),
    );
}

/// 点击波纹：点击后 0.46s 内从控件边缘向外扩散两圈淡出描边，并持续请求重绘。
/// 状态存在 egui 临时内存里，按控件 Id 隔离。
pub fn click_pulse(ui: &Ui, id: Id, rect: Rect, clicked: bool, color: Color32) {
    let key = id.with("ff_click_t");
    let now = ui.input(|i| i.time);
    if clicked {
        ui.data_mut(|d| d.insert_temp(key, now));
    }
    let Some(t0) = ui.data(|d| d.get_temp::<f64>(key)) else {
        return;
    };
    let elapsed = (now - t0) as f32;
    const DUR: f32 = 0.46;
    if elapsed < 0.0 {
        return;
    }
    if elapsed >= DUR {
        ui.data_mut(|d| d.remove_temp::<f64>(key));
        return;
    }
    let k = elapsed / DUR;
    let ease = 1.0 - (1.0 - k).powi(3);
    let alpha = (1.0 - k).powi(2);
    let grow = 2.0 + 8.0 * ease;
    let radius = (R_CTRL as f32 + 4.0 + 5.0 * ease).round() as u8;
    ui.painter().rect_stroke(
        rect.expand(grow),
        CornerRadius::same(radius),
        Stroke::new(1.2 + 1.8 * alpha, tint(color, (215.0 * alpha).round() as u8)),
        StrokeKind::Middle,
    );
    if k < 0.72 {
        let k2 = k / 0.72;
        ui.painter().rect_stroke(
            rect.expand(1.0 + 4.5 * k2),
            CornerRadius::same((R_CTRL as f32 + 2.0 + 2.0 * k2).round() as u8),
            Stroke::new(1.0, tint(color, (125.0 * (1.0 - k2)).round() as u8)),
            StrokeKind::Middle,
        );
    }
    ui.ctx().request_repaint();
}

/// 逐笔画出对勾：progress 0→1 时先画短边再画长边。
pub fn check_mark(p: &Painter, c: Pos2, size: f32, color: Color32, progress: f32) {
    let t = progress.clamp(0.0, 1.0);
    if t <= 0.01 {
        return;
    }
    let s = size / 16.0;
    let p1 = egui::pos2(c.x - 4.2 * s, c.y + 0.2 * s);
    let p2 = egui::pos2(c.x - 1.2 * s, c.y + 3.2 * s);
    let p3 = egui::pos2(c.x + 4.6 * s, c.y - 3.0 * s);
    let s1 = (t / 0.42).clamp(0.0, 1.0);
    let s2 = ((t - 0.42) / 0.58).clamp(0.0, 1.0);
    let st = Stroke::new((1.9 * s).max(1.2), color);
    if s1 > 0.0 {
        p.line_segment([p1, p1 + (p2 - p1) * s1], st);
    }
    if s2 > 0.0 {
        p.line_segment([p2, p2 + (p3 - p2) * s2], st);
    }
}

/// 菜单行（下拉选项 / 右键菜单共用）：悬停渐变浅靛底 + 左侧指示条 + 文字右滑；
/// 选中项靛蓝指示条 + 逐笔对勾 + 加粗；点击后带扩散波纹。
fn menu_row(ui: &mut Ui, text: &str, selected: bool, check_col: bool, accent: Color32) -> Response {
    let font = regular(11.8);
    let w = ui.available_width().max(96.0);
    let h = 27.0;
    let (rect, resp) = ui.allocate_exact_size(vec2(w, h), Sense::click());
    let hovered = resp.hovered();
    let th = ui.ctx().animate_bool_with_time(resp.id.with("h"), hovered, 0.12);
    let ts = ui.ctx().animate_bool_with_time(resp.id.with("s"), selected, 0.18);
    let tp = ui.ctx().animate_bool_with_time(resp.id.with("p"), resp.is_pointer_button_down_on(), 0.055);
    let lift = -0.6 * th * (1.0 - tp) + 0.4 * tp;
    let scale = 1.0 - 0.015 * tp;
    let r = Rect::from_center_size(rect.center() + vec2(0.0, lift), rect.size() * scale);
    let p = ui.painter();
    let body = r.shrink2(vec2(2.0, 1.0));
    if check_col {
        let shown = th.max(ts);
        if shown > 0.01 {
            let fill = mix(mix(surface(), accent_soft(), th), accent_soft_hover(), ts);
            p.rect_filled(body, CornerRadius::same(6), fill);
            let bar_h = (body.height() - 10.0) * shown;
            let bar = Rect::from_center_size(pos2(body.left() + 3.0, body.center().y), vec2(3.0, bar_h));
            p.rect_filled(bar, CornerRadius::same(2), mix(accent_edge(), accent, ts.max(th * 0.9)));
        }
    } else if th > 0.01 {
        let fill = mix(surface(), accent_soft_hover(), th);
        p.rect_filled(body, CornerRadius::same(6), fill);
        let bar_h = (body.height() - 12.0) * th;
        let bar = Rect::from_center_size(pos2(body.left() + 3.0, body.center().y), vec2(3.0, bar_h));
        p.rect_filled(bar, CornerRadius::same(2), mix(accent_edge(), accent, th));
    }
    let tx = r.left() + if check_col { 24.0 } else { 12.0 } + 1.5 * th;
    if check_col && ts > 0.01 {
        let c = pos2(r.left() + 12.5, r.center().y);
        check_mark(p, c, 12.5, tint(accent, (255.0 * ts.clamp(0.0, 1.0)).round() as u8), ts);
    }
    let col = if !ui.is_enabled() {
        disabled_fg()
    } else if selected {
        mix(pal().text, accent_press(), ts)
    } else {
        mix(text_2(), accent, th)
    };
    let f = if selected { medium(11.8) } else { font };
    let max_text_w = (body.right() - 9.0 - tx).max(20.0);
    let fitted = ellipsize(ui, text, &f, max_text_w);
    let was_truncated = fitted != text;
    p.text(pos2(tx, r.center().y), Align2::LEFT_CENTER, &fitted, f, col);
    let clicked = resp.clicked();
    click_pulse(ui, resp.id, r, clicked, accent);
    let resp = if ui.is_enabled() {
        resp.on_hover_cursor(CursorIcon::PointingHand)
    } else {
        resp
    };
    if was_truncated {
        resp.on_hover_text(text)
    } else {
        resp
    }
}

/// 下拉选项：左侧留出对勾列，选中项高亮并带对勾。
pub fn menu_option(ui: &mut Ui, selected: bool, text: impl Into<String>) -> Response {
    let s = text.into();
    menu_row(ui, &s, selected, true, accent())
}

/// 右键菜单动作项：无对勾列，悬停同样有渐变底 + 左侧指示条 + 波纹。
pub fn menu_action(ui: &mut Ui, text: impl Into<String>) -> Response {
    let s = text.into();
    menu_row(ui, &s, false, false, accent())
}

/// 危险动作菜单项（删除等）：悬停底色/指示条/波纹用警示红。
pub fn menu_action_danger(ui: &mut Ui, text: impl Into<String>) -> Response {
    let s = text.into();
    menu_row(ui, &s, false, false, danger())
}

pub fn regular(size: f32) -> FontId {
    FontId::new(size, FontFamily::Proportional)
}
pub fn medium(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("medium".into()))
}
pub fn bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("bold".into()))
}
pub fn logo(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("logo".into()))
}
pub fn mono(size: f32) -> FontId {
    FontId::new(size, FontFamily::Monospace)
}

pub fn rich(text: impl Into<String>, font: FontId, color: Color32) -> egui::RichText {
    egui::RichText::new(text).font(font).color(color)
}

/// 以指定透明度复用某个颜色（用于悬停高亮、遮罩等）。
pub fn tint(c: Color32, alpha: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), alpha)
}

/// 把颜色按比例往白色提亮（保留给旧代码用）。
pub fn lighten(c: Color32, amount: u8) -> Color32 {
    let f = |v: u8| -> u8 {
        let v = v as u32;
        let a = amount as u32;
        (v + (255 - v) * a / 100).min(255) as u8
    };
    Color32::from_rgb(f(c.r()), f(c.g()), f(c.b()))
}

fn first_font(cands: &[(&str, u32)]) -> Option<FontData> {
    for (path, index) in cands {
        if let Ok(bytes) = std::fs::read(path) {
            return Some(FontData::from_blob(Arc::new(bytes), *index));
        }
    }
    None
}

pub fn install_fonts(ctx: &egui::Context) {
    let noto = "/usr/share/fonts/opentype/noto/";
    let win = "C:\\Windows\\Fonts\\";
    let reg = first_font(&[
        (&format!("{win}msyh.ttc"), 0),
        (&format!("{win}msyh.ttf"), 0),
        (&format!("{win}simhei.ttf"), 0),
        (&format!("{noto}NotoSansCJK-Regular.ttc"), 2),
        ("/usr/share/fonts/truetype/droid/DroidSansFallbackFull.ttf", 0),
    ]);
    let bold_fd = first_font(&[
        (&format!("{win}msyhbd.ttc"), 0),
        (&format!("{win}msyh.ttc"), 0),
        (&format!("{noto}NotoSansCJK-Bold.ttc"), 2),
    ]);
    let logo_fd = first_font(&[(&format!("{win}arialbd.ttf"), 0), (&format!("{win}arial.ttf"), 0)]);
    let mono_fd = first_font(&[
        (&format!("{win}consola.ttf"), 0),
        ("/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf", 0),
    ]);

    let mut fonts = FontDefinitions::default();
    let has_reg = reg.is_some();
    if let Some(fd) = reg {
        fonts.font_data.insert("cjk".into(), Arc::new(fd));
    }
    let has_bold = bold_fd.is_some();
    if let Some(fd) = bold_fd {
        fonts.font_data.insert("cjk_bold".into(), Arc::new(fd));
    }
    let has_logo = logo_fd.is_some();
    if let Some(fd) = logo_fd {
        fonts.font_data.insert("logo_font".into(), Arc::new(fd));
    }
    let has_mono = mono_fd.is_some();
    if let Some(fd) = mono_fd {
        fonts.font_data.insert("mono_custom".into(), Arc::new(fd));
    }
    let default_prop = fonts.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    let prop = fonts.families.entry(FontFamily::Proportional).or_default();
    if has_reg {
        prop.insert(0, "cjk".into());
    }
    let mon = fonts.families.entry(FontFamily::Monospace).or_default();
    if has_mono {
        mon.insert(0, "mono_custom".into());
    }
    if has_reg {
        mon.insert(1, "cjk".into());
    }
    let mut bold_family = Vec::new();
    if has_bold {
        bold_family.push("cjk_bold".into());
    }
    if has_reg {
        bold_family.push("cjk".into());
    }
    bold_family.extend(default_prop.iter().cloned());
    fonts.families.insert(FontFamily::Name("bold".into()), bold_family);
    let mut med_family = Vec::new();
    if has_reg {
        med_family.push("cjk".into());
    }
    if has_bold {
        med_family.push("cjk_bold".into());
    }
    med_family.extend(default_prop.iter().cloned());
    fonts.families.insert(FontFamily::Name("medium".into()), med_family);
    let mut logo_family = Vec::new();
    if has_logo {
        logo_family.push("logo_font".into());
    }
    if has_bold {
        logo_family.push("cjk_bold".into());
    }
    if has_reg {
        logo_family.push("cjk".into());
    }
    logo_family.extend(default_prop.iter().cloned());
    fonts.families.insert(FontFamily::Name("logo".into()), logo_family);
    ctx.set_fonts(fonts);
}

pub fn setup(ctx: &egui::Context) {
    install_fonts(ctx);
    apply_visuals(ctx);
}

/// 按当前调色板重建 egui 内置控件样式（输入框 / 下拉 / 滚动条 / 菜单 / 提示框都会跟着换肤）。
pub fn apply_visuals(ctx: &egui::Context) {
    let p = pal();
    let dark = active_theme().is_dark();
    let mist = active_theme() == AppTheme::Mist;
    let rc = r_ctrl();
    let rw = r_win();
    let mut v = if dark { egui::Visuals::dark() } else { egui::Visuals::light() };
    v.override_text_color = Some(p.text);
    v.panel_fill = p.bg;
    v.window_fill = p.surface;
    v.window_stroke = Stroke::new(1.0, if mist { p.accent_edge } else { p.border });
    v.window_corner_radius = CornerRadius::same(rw);
    v.window_shadow = Shadow {
        offset: [0, if mist { 16 } else { 12 }],
        blur: if mist { 42 } else { 32 },
        spread: 0,
        color: Color32::from_black_alpha(if dark { 96 } else if mist { 46 } else { 40 }),
    };
    v.popup_shadow = Shadow {
        offset: [0, 8],
        blur: if mist { 24 } else { 18 },
        spread: 0,
        color: Color32::from_black_alpha(if dark { 84 } else if mist { 44 } else { 36 }),
    };
    v.menu_corner_radius = CornerRadius::same(if mist { 12 } else { 6 });
    v.extreme_bg_color = p.surface;
    v.text_edit_bg_color = Some(p.surface_2);
    v.faint_bg_color = p.surface_2;
    v.hyperlink_color = p.accent;
    v.warn_fg_color = p.warn;
    v.error_fg_color = p.danger;
    v.selection.bg_fill = p.accent_soft_hover;
    v.selection.stroke = Stroke::new(1.2, p.accent);
    v.widgets.noninteractive.bg_fill = p.surface;
    v.widgets.noninteractive.weak_bg_fill = p.surface;
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, p.divider);
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0, p.text_2);
    v.widgets.noninteractive.corner_radius = CornerRadius::same(rc);
    v.widgets.inactive.bg_fill = p.btn_face;
    v.widgets.inactive.weak_bg_fill = p.btn_face;
    v.widgets.inactive.bg_stroke = Stroke::new(1.0, p.border);
    v.widgets.inactive.fg_stroke = Stroke::new(1.0, p.text);
    v.widgets.inactive.corner_radius = CornerRadius::same(rc);
    v.widgets.hovered.bg_fill = p.surface_hover;
    v.widgets.hovered.weak_bg_fill = p.surface_hover;
    v.widgets.hovered.bg_stroke = Stroke::new(1.0, p.accent_edge);
    v.widgets.hovered.fg_stroke = Stroke::new(1.0, p.text);
    v.widgets.hovered.corner_radius = CornerRadius::same(rc);
    v.widgets.active.bg_fill = p.accent_soft_hover;
    v.widgets.active.weak_bg_fill = p.accent_soft_hover;
    v.widgets.active.bg_stroke = Stroke::new(1.4, p.accent);
    v.widgets.active.fg_stroke = Stroke::new(1.0, p.accent_press);
    v.widgets.active.corner_radius = CornerRadius::same(rc);
    v.widgets.open = v.widgets.active;

    // 同一套调色板同时写入浅色 / 深色两份 style，避免跟随系统主题时内置控件颜色跑偏。
    ctx.set_theme(if dark { egui::ThemePreference::Dark } else { egui::ThemePreference::Light });
    ctx.all_styles_mut(|s| {
        s.visuals = v.clone();
        s.text_styles.insert(TextStyle::Body, regular(12.0));
        s.text_styles.insert(TextStyle::Button, regular(12.0));
        s.text_styles.insert(TextStyle::Small, regular(10.8));
        s.text_styles.insert(TextStyle::Heading, bold(15.5));
        s.text_styles.insert(TextStyle::Monospace, mono(11.3));
        s.spacing.item_spacing = egui::vec2(6.0, 6.0);
        s.spacing.button_padding = egui::vec2(10.0, 5.0);
        s.spacing.interact_size = egui::vec2(32.0, 28.0);
        s.spacing.window_margin = egui::Margin::same(14);
        s.spacing.menu_margin = egui::Margin::same(6);
    });
}

/// 立即切换主题并刷新全部内置控件视觉（设置页预览与顶栏快捷切换共用）。
pub fn apply_theme(ctx: &egui::Context, t: AppTheme) {
    set_theme(t);
    apply_visuals(ctx);
}

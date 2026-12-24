//! 内置「压缩 / 解压」中心：解压文件 / 压缩文件双模式，后台线程执行 + 实时进度 + 可取消。
//! 交互与主界面一致：卡片悬停上浮发光、选中描边对勾、滑动分段、点击波纹，三套主题自动跟随。

use crate::archive::{
    self, ArchiveInfo, CompressFormat, CompressLevel, CompressOptions, CompressSummary, ConflictPolicy,
    ExtractOptions, ExtractSummary, Progress,
};
use crate::dialogs::{self, BtnKind};
use crate::theme;
use crate::util::{fmt_size, open_in_explorer};
use eframe::egui::{
    self, pos2, vec2, Align, Align2, Color32, CornerRadius, CursorIcon, Frame, Id, Label, Layout, Margin,
    Pos2, Rect, Response, RichText, ScrollArea, Sense, Stroke, StrokeKind, TextEdit, Ui,
};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

pub const ARCHIVE_W: f32 = 880.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tab {
    Extract,
    Compress,
}

struct InfoReply {
    key: String,
    res: Result<ArchiveInfo, String>,
}

enum JobDone {
    Extracted {
        dest: PathBuf,
        summary: ExtractSummary,
    },
    Compressed {
        out: PathBuf,
        format: CompressFormat,
        summary: CompressSummary,
    },
}

enum JobMsg {
    Progress(Progress),
    Done(Result<JobDone, String>),
}

struct JobHandle {
    rx: Receiver<JobMsg>,
    cancel: Arc<AtomicBool>,
}

#[derive(Clone)]
struct LastResult {
    tab: Tab,
    title: String,
    lines: Vec<String>,
    warnings: Vec<String>,
    output_dir: PathBuf,
}

pub struct ArchiveUi {
    open: bool,
    tab: Tab,

    // 解压
    ex_path: String,
    ex_dest: String,
    ex_dest_edited: bool,
    ex_password: String,
    ex_show_pw: bool,
    ex_conflict: ConflictPolicy,
    ex_info: Option<ArchiveInfo>,
    ex_info_err: String,
    ex_info_loading: bool,
    ex_info_key: String,
    ex_info_rx: Option<Receiver<InfoReply>>,
    ex_entries_open: bool,

    // 压缩
    co_items: Vec<PathBuf>,
    co_out: String,
    co_out_edited: bool,
    co_format: CompressFormat,
    co_level: CompressLevel,
    co_password: String,
    co_show_pw: bool,
    co_overwrite: bool,

    // 后台任务
    job: Option<JobHandle>,
    progress: Progress,
    busy_label: String,
    error: String,
    result: Option<LastResult>,
    status_note: Option<(String, bool)>,
}

impl Default for ArchiveUi {
    fn default() -> Self {
        Self {
            open: false,
            tab: Tab::Extract,
            ex_path: String::new(),
            ex_dest: String::new(),
            ex_dest_edited: false,
            ex_password: String::new(),
            ex_show_pw: false,
            ex_conflict: ConflictPolicy::Rename,
            ex_info: None,
            ex_info_err: String::new(),
            ex_info_loading: false,
            ex_info_key: String::new(),
            ex_info_rx: None,
            ex_entries_open: false,
            co_items: Vec::new(),
            co_out: String::new(),
            co_out_edited: false,
            co_format: CompressFormat::Zip,
            co_level: CompressLevel::Balanced,
            co_password: String::new(),
            co_show_pw: false,
            co_overwrite: false,
            job: None,
            progress: Progress::default(),
            busy_label: String::new(),
            error: String::new(),
            result: None,
            status_note: None,
        }
    }
}

impl ArchiveUi {
    pub fn open(&mut self) {
        self.open = true;
        self.error.clear();
        self.result = None;
    }

    /// 从命令行 / 外部调用：直接打开解压页并载入压缩包。
    pub fn open_with_archive(&mut self, path: PathBuf) {
        self.open = true;
        self.tab = Tab::Extract;
        self.error.clear();
        self.result = None;
        self.ex_dest_edited = false;
        self.ex_dest.clear();
        self.ex_password.clear();
        self.set_extract_path(path);
    }

    /// 从命令行 / 外部调用：直接打开压缩页并预填要压缩的内容。
    pub fn open_with_compress(&mut self, paths: Vec<PathBuf>) {
        self.open = true;
        self.tab = Tab::Compress;
        self.error.clear();
        self.result = None;
        self.add_compress_items(paths);
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn is_busy(&self) -> bool {
        self.job.is_some()
    }

    /// 每帧由主窗口调用；返回需要写入主窗口状态栏的提示（文本, 是否错误）。
    pub fn show(&mut self, ctx: &egui::Context) -> Option<(String, bool)> {
        if !self.open {
            return self.status_note.take();
        }
        self.poll_info(ctx);
        self.poll_job(ctx);
        self.handle_dropped(ctx);

        let busy = self.job.is_some();
        let mut close = false;
        let w = ARCHIVE_W;
        let max_body_h = (ctx.content_rect().height() - 216.0).clamp(300.0, 600.0);

        let resp = egui::Modal::new(Id::new("ff_archive_modal"))
            .frame(dialogs::dialog_frame())
            .show(ctx, |ui| {
                ui.set_width(w - 2.0);
                dialogs::dialog_header(ui, w, "压缩 / 解压", Some("内置引擎 · 免广告 · 无外部依赖"));
                dialogs::modal_body(ui, w, 10, |ui| {
                    ScrollArea::vertical()
                        .id_salt("ff_archive_scroll")
                        .max_height(max_body_h)
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
                            self.draw_tabs(ui, busy);
                            if busy {
                                self.draw_progress_panel(ui);
                            }
                            if !self.error.is_empty() {
                                dialogs::error_box(ui, &self.error);
                            }
                            if self.result.as_ref().map(|r| r.tab) == Some(self.tab) {
                                self.draw_result_card(ui);
                            }
                            if self.tab == Tab::Extract {
                                self.draw_extract(ui, busy);
                            } else {
                                self.draw_compress(ui, busy);
                            }
                        });
                });
                dialogs::modal_footer(ui, w, |ui| {
                    self.draw_footer(ui, w, busy, &mut close);
                });
            });

        if resp.should_close() && !busy {
            close = true;
        }
        if close && !busy {
            self.open = false;
            self.error.clear();
            self.result = None;
            self.status_note = None;
        }
        self.status_note.take()
    }

    // ───────────────────────────── 后台任务与信息轮询 ─────────────────────────────

    fn poll_info(&mut self, ctx: &egui::Context) {
        let Some(rx) = self.ex_info_rx.take() else {
            return;
        };
        let mut reply: Option<InfoReply> = None;
        let mut disconnected = false;
        loop {
            match rx.try_recv() {
                Ok(r) => reply = Some(r),
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    disconnected = true;
                    break;
                }
            }
        }
        match reply {
            Some(InfoReply { key, res }) => {
                if key == self.ex_info_key {
                    self.ex_info_loading = false;
                    match res {
                        Ok(info) => {
                            self.ex_info = Some(info);
                            self.ex_info_err.clear();
                        }
                        Err(e) => {
                            self.ex_info = None;
                            self.ex_info_err = e;
                        }
                    }
                }
            }
            None => {
                if disconnected {
                    if self.ex_info_loading {
                        self.ex_info_loading = false;
                        if self.ex_info.is_none() {
                            self.ex_info_err = "读取压缩包信息失败".into();
                        }
                    }
                } else {
                    self.ex_info_rx = Some(rx);
                    ctx.request_repaint_after(Duration::from_millis(80));
                }
            }
        }
    }

    fn poll_job(&mut self, ctx: &egui::Context) {
        let mut progress_update: Option<Progress> = None;
        let mut done: Option<Result<JobDone, String>> = None;
        let mut disconnected = false;
        if let Some(handle) = &self.job {
            loop {
                match handle.rx.try_recv() {
                    Ok(JobMsg::Progress(p)) => progress_update = Some(p),
                    Ok(JobMsg::Done(r)) => done = Some(r),
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => {
                        disconnected = true;
                        break;
                    }
                }
            }
        }
        if let Some(p) = progress_update {
            self.progress = p;
        }
        if let Some(res) = done {
            self.job = None;
            self.handle_done(res);
        } else if disconnected {
            self.job = None;
            self.error = "后台任务异常中断，请重试".into();
        } else if self.job.is_some() {
            ctx.request_repaint_after(Duration::from_millis(60));
        }
    }

    fn handle_done(&mut self, res: Result<JobDone, String>) {
        match res {
            Ok(JobDone::Extracted { dest, summary }) => {
                let mut lines = vec![
                    format!("{} 个文件 · {} 个文件夹", summary.files, summary.dirs),
                    format!("解压后共 {}", fmt_size(summary.bytes)),
                    format!("输出位置：{}", dest.display()),
                ];
                if summary.skipped > 0 {
                    lines.push(format!("跳过 {} 个不安全的条目（路径越界、链接或按策略跳过）", summary.skipped));
                }
                let msg = format!("解压完成：{} 个文件，共 {}", summary.files, fmt_size(summary.bytes));
                self.result = Some(LastResult {
                    tab: Tab::Extract,
                    title: "解压完成".into(),
                    lines,
                    warnings: summary.warnings.clone(),
                    output_dir: dest,
                });
                self.error.clear();
                self.status_note = Some((msg, false));
            }
            Ok(JobDone::Compressed { out, format, summary }) => {
                let ratio = if summary.source_bytes > 0 {
                    format!("{:.0}%", (summary.output_bytes as f64 / summary.source_bytes as f64) * 100.0)
                } else {
                    "—".into()
                };
                let lines = vec![
                    format!("{} 个条目（{} 个文件）", summary.entries, summary.files),
                    format!(
                        "原始 {} → {} 压缩包 {}（体积 {}）",
                        fmt_size(summary.source_bytes),
                        format.label(),
                        fmt_size(summary.output_bytes),
                        ratio
                    ),
                    format!("输出文件：{}", out.display()),
                ];
                let msg = format!(
                    "压缩完成：原始 {} → {} {}",
                    fmt_size(summary.source_bytes),
                    format.label(),
                    fmt_size(summary.output_bytes)
                );
                let output_dir = out.parent().map(|p| p.to_path_buf()).unwrap_or_else(|| PathBuf::from("."));
                self.result = Some(LastResult {
                    tab: Tab::Compress,
                    title: "压缩完成".into(),
                    lines,
                    warnings: Vec::new(),
                    output_dir,
                });
                self.error.clear();
                self.status_note = Some((msg, false));
                let _ = summary.skipped_symlinks;
            }
            Err(e) => {
                if e == archive::CANCEL_MSG {
                    self.status_note = Some(("已取消，临时文件已清理".into(), false));
                } else {
                    self.error = e;
                }
            }
        }
    }

    fn handle_dropped(&mut self, ctx: &egui::Context) {
        if self.job.is_some() {
            return;
        }
        let dropped: Vec<PathBuf> = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .map(|f| f.path())
                .filter(|p| !p.as_os_str().is_empty())
                .map(|p| p.to_path_buf())
                .collect()
        });
        if dropped.is_empty() {
            return;
        }
        match self.tab {
            Tab::Extract => {
                if let Some(p) = dropped.into_iter().find(|p| p.is_file()) {
                    self.set_extract_path(p);
                }
            }
            Tab::Compress => {
                self.add_compress_items(dropped);
            }
        }
    }

    fn set_extract_path(&mut self, path: PathBuf) {
        self.ex_path = path.to_string_lossy().to_string();
        self.ex_info = None;
        self.ex_info_err.clear();
        self.ex_entries_open = false;
        if !self.ex_dest_edited || self.ex_dest.trim().is_empty() {
            self.ex_dest = archive::default_extract_dir(&path).to_string_lossy().to_string();
            self.ex_dest_edited = false;
        }
        self.refresh_info();
    }

    fn refresh_info(&mut self) {
        let path_str = self.ex_path.trim().to_string();
        self.ex_info_loading = false;
        self.ex_info_rx = None;
        if path_str.is_empty() {
            self.ex_info = None;
            self.ex_info_err.clear();
            return;
        }
        let path = PathBuf::from(&path_str);
        if !path.is_file() {
            self.ex_info = None;
            self.ex_info_err = "找不到压缩包文件，请重新选择".into();
            return;
        }
        let key = format!("{}|{}", path_str, self.ex_password);
        self.ex_info_key = key.clone();
        self.ex_info = None;
        self.ex_info_err.clear();
        self.ex_info_loading = true;
        let pw = self.ex_password.clone();
        let (tx, rx) = mpsc::channel();
        thread::spawn(move || {
            let res = archive::inspect_archive(&path, &pw);
            let _ = tx.send(InfoReply { key, res });
        });
        self.ex_info_rx = Some(rx);
    }

    fn start_extract(&mut self) {
        self.error.clear();
        self.result = None;
        let path_str = self.ex_path.trim().to_string();
        if path_str.is_empty() {
            self.error = "请先选择要解压的压缩包".into();
            return;
        }
        let archive_path = PathBuf::from(&path_str);
        if !archive_path.is_file() {
            self.error = "找不到所选的压缩包，请重新选择".into();
            return;
        }
        let dest_str = self.ex_dest.trim().to_string();
        if dest_str.is_empty() {
            self.error = "请填写解压输出目录".into();
            return;
        }
        let dest = PathBuf::from(&dest_str);
        if dest.exists() && !dest.is_dir() {
            self.error = "解压输出位置不是文件夹，请重新选择目录".into();
            return;
        }
        let opts = ExtractOptions {
            password: self.ex_password.clone(),
            conflict: self.ex_conflict,
        };
        let (tx, rx) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let c2 = cancel.clone();
        self.progress = Progress::default();
        self.busy_label = "正在解压".into();
        thread::spawn(move || {
            {
                let mut cb = |p: Progress| {
                    let _ = tx.send(JobMsg::Progress(p));
                };
                let res = archive::extract_archive(&archive_path, &dest, &opts, &c2, &mut cb);
                drop(cb);
                let done = res.map(|summary| JobDone::Extracted { dest: dest.clone(), summary });
                let _ = tx.send(JobMsg::Done(done));
            }
        });
        self.job = Some(JobHandle { rx, cancel });
    }

    fn start_compress(&mut self) {
        self.error.clear();
        self.result = None;
        if self.co_items.is_empty() {
            self.error = "请先添加要压缩的文件或文件夹".into();
            return;
        }
        let out_str = self.co_out.trim().to_string();
        if out_str.is_empty() {
            self.error = "请填写输出压缩包路径".into();
            return;
        }
        let out = PathBuf::from(&out_str);
        if out.is_dir() {
            self.error = "输出路径是一个文件夹，请填写完整的压缩包文件名".into();
            return;
        }
        let fmt = self.co_format;
        let opts = CompressOptions {
            format: fmt,
            level: self.co_level,
            password: self.co_password.clone(),
            overwrite: self.co_overwrite,
        };
        let roots: Vec<PathBuf> = self.co_items.clone();
        let (tx, rx) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let c2 = cancel.clone();
        self.progress = Progress::default();
        self.busy_label = format!("正在压缩为 {}", fmt.label());
        thread::spawn(move || {
            {
                let mut cb = |p: Progress| {
                    let _ = tx.send(JobMsg::Progress(p));
                };
                let res = archive::compress_paths(&roots, &out, &opts, &c2, &mut cb);
                drop(cb);
                let done = res.map(|summary| JobDone::Compressed {
                    out: out.clone(),
                    format: fmt,
                    summary,
                });
                let _ = tx.send(JobMsg::Done(done));
            }
        });
        self.job = Some(JobHandle { rx, cancel });
    }

    // ───────────────────────────── 解压页 ─────────────────────────────

    fn draw_tabs(&mut self, ui: &mut Ui, busy: bool) {
        let gap = 8.0;
        let w = ((ui.available_width() - gap) / 2.0).max(200.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            if tab_card(ui, "ex", "解压文件", "把压缩包还原成文件", self.tab == Tab::Extract, !busy, w).clicked() {
                self.tab = Tab::Extract;
                self.error.clear();
            }
            if tab_card(ui, "co", "压缩文件", "把文件 / 文件夹打包压缩", self.tab == Tab::Compress, !busy, w).clicked() {
                self.tab = Tab::Compress;
                self.error.clear();
            }
        });
    }

    fn draw_extract(&mut self, ui: &mut Ui, busy: bool) {
        let full_w = ui.available_width();

        // ① 选择压缩包
        let mut pick = false;
        let has_path = !self.ex_path.trim().is_empty();
        let (title, sub) = if has_path {
            let p = Path::new(self.ex_path.trim());
            let name = p
                .file_name()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_else(|| self.ex_path.clone());
            let parent = p
                .parent()
                .map(|d| d.to_string_lossy().to_string())
                .filter(|d| !d.is_empty())
                .unwrap_or_else(|| "当前目录".into());
            let size = std::fs::metadata(p).map(|m| fmt_size(m.len())).unwrap_or_else(|_| "无法读取".into());
            (name, format!("{} · {}", parent, size))
        } else {
            (
                "还没有选择压缩包".to_string(),
                "支持 ZIP / 7Z / RAR / TAR / TAR.GZ / TAR.BZ2 / TAR.XZ / GZ / BZ2 / XZ，也可直接把压缩包拖到这里".into(),
            )
        };
        Frame::new()
            .fill(theme::surface_2())
            .stroke(Stroke::new(1.0, theme::border()))
            .corner_radius(CornerRadius::same(8))
            .inner_margin(Margin::symmetric(12, 10))
            .show(ui, |ui| {
                ui.set_width(full_w - 24.0);
                ui.horizontal(|ui| {
                    let (chip, _) = ui.allocate_exact_size(vec2(38.0, 38.0), Sense::hover());
                    let p = ui.painter();
                    let fill = if has_path { theme::accent_soft() } else { theme::surface() };
                    let edge = if has_path { theme::accent_edge() } else { theme::border() };
                    p.rect_filled(chip, CornerRadius::same(8), fill);
                    p.rect_stroke(chip, CornerRadius::same(8), Stroke::new(1.0, edge), StrokeKind::Inside);
                    draw_box_icon(p, chip.center(), if has_path { theme::accent() } else { theme::text_3() }, has_path);
                    ui.add_space(4.0);
                    let text_w = (full_w - 24.0 - 38.0 - 6.0 - 108.0 - 12.0).max(180.0);
                    two_line_left(
                        ui,
                        text_w,
                        &title,
                        theme::medium(12.8),
                        theme::text(),
                        &sub,
                        theme::regular(10.3),
                        theme::text_3(),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let label = if has_path { "更换压缩包…" } else { "选择压缩包…" };
                        if dialogs::dialog_btn(ui, label, BtnKind::Soft, !busy, 108.0).clicked() {
                            pick = true;
                        }
                    });
                });
            });
        if pick && !busy {
            if let Some(p) = rfd::FileDialog::new()
                .set_title("选择压缩包")
                .add_filter("压缩包", &["zip", "7z", "rar", "tar", "gz", "tgz", "bz2", "tbz2", "tbz", "xz", "txz"])
                .pick_file()
            {
                self.set_extract_path(p);
            }
        }

        // ② 压缩包信息
        if self.ex_info_loading {
            ui.horizontal(|ui| {
                ui.add(egui::Spinner::new().size(14.0).color(theme::accent()));
                ui.label(theme::rich("正在读取压缩包目录…", theme::regular(11.2), theme::text_2()));
            });
        } else if !self.ex_info_err.is_empty() {
            Frame::new()
                .fill(theme::pal().warn_soft)
                .stroke(Stroke::new(1.0, theme::mix(theme::pal().warn_soft, theme::pal().warn, 0.35)))
                .corner_radius(CornerRadius::same(6))
                .inner_margin(Margin::symmetric(10, 7))
                .show(ui, |ui| {
                    ui.set_width(full_w - 20.0);
                    ui.label(
                        RichText::new(&self.ex_info_err)
                            .font(theme::regular(11.2))
                            .color(theme::pal().warn),
                    );
                });
        } else if self.ex_info.is_some() {
            let open_now = self.ex_entries_open;
            let toggle = Self::draw_archive_info_block(ui, self.ex_info.as_ref().unwrap(), full_w, open_now);
            self.ex_entries_open = toggle;
            let enc_no_pw = self.ex_info.as_ref().map(|i| i.encrypted).unwrap_or(false) && self.ex_password.is_empty();
            if enc_no_pw {
                ui.label(theme::rich(
                    "此压缩包已加密，请在下方「密码」栏输入密码后再解压。",
                    theme::regular(10.8),
                    theme::pal().warn,
                ));
            }
        }

        // ③ 解压选项
        self.draw_extract_options(ui, full_w, busy);

        // ④ 开始解压
        if !busy {
            ui.horizontal(|ui| {
                ui.label(theme::rich(
                    "解压时自动防护路径穿越与符号链接；ZIP / 7Z / RAR 格式支持密码。",
                    theme::regular(10.4),
                    theme::text_3(),
                ));
            });
        }
    }

    fn draw_archive_info_block(ui: &mut Ui, info: &ArchiveInfo, full_w: f32, entries_open: bool) -> bool {
        let border = if info.encrypted {
            theme::mix(theme::border(), theme::pal().warn, 0.35)
        } else {
            theme::accent_edge()
        };
        let mut toggle_entries = false;
        Frame::new()
            .fill(theme::card_bg())
            .stroke(Stroke::new(1.0, border))
            .corner_radius(CornerRadius::same(8))
            .inner_margin(Margin::symmetric(12, 9))
            .show(ui, |ui| {
                ui.set_width(full_w - 24.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    pill_badge(ui, info.kind.label(), theme::on_accent(), theme::accent());
                    if info.listing_supported {
                        pill_badge(
                            ui,
                            &format!("{} 个文件", info.file_count),
                            theme::text_2(),
                            theme::surface(),
                        );
                        if info.dir_count > 0 {
                            pill_badge(ui, &format!("{} 个文件夹", info.dir_count), theme::text_2(), theme::surface());
                        }
                        if info.total_size > 0 {
                            ui.label(theme::rich(
                                &format!("解压后约 {}", fmt_size(info.total_size)),
                                theme::regular(10.8),
                                theme::text_2(),
                            ));
                        }
                    } else {
                        ui.label(theme::rich(
                            &format!("压缩包 {}", fmt_size(info.file_size)),
                            theme::regular(10.8),
                            theme::text_2(),
                        ));
                    }
                    if info.encrypted {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            pill_badge(ui, "已加密", theme::pal().warn, theme::pal().warn_soft);
                        });
                    }
                });
                if info.listing_supported {
                    ui.add_space(2.0);
                    ui.horizontal(|ui| {
                        let label = if entries_open {
                            "收起文件列表"
                        } else if info.entries_truncated {
                            "查看文件列表（仅显示前 3000 项）"
                        } else {
                            "查看文件列表"
                        };
                        if tiny_link(ui, label, theme::accent_press()).clicked() {
                            toggle_entries = true;
                        }
                        if !entries_open && !info.entries.is_empty() {
                            let names: Vec<String> = info
                                .entries
                                .iter()
                                .take(2)
                                .map(|e| e.name.trim_end_matches('/').to_string())
                                .collect();
                            let mut preview = names.join("、");
                            if info.entries.len() > 2 {
                                preview.push_str(&format!(" 等 {} 项", info.entries.len()));
                            }
                            ui.label(theme::rich(
                                &format!("· {}", truncate_chars(&preview, 54)),
                                theme::regular(10.4),
                                theme::text_3(),
                            ));
                        }
                    });
                    if entries_open {
                        ui.add_space(4.0);
                        let list_h = 140.0f32;
                        Frame::new()
                            .fill(theme::surface())
                            .stroke(Stroke::new(1.0, theme::border()))
                            .corner_radius(CornerRadius::same(6))
                            .inner_margin(Margin::symmetric(8, 5))
                            .show(ui, |ui| {
                                ui.set_width(full_w - 24.0 - 16.0);
                                ScrollArea::vertical()
                                    .id_salt("ff_archive_entries")
                                    .max_height(list_h)
                                    .auto_shrink([false, false])
                                    .show(ui, |ui| {
                                        ui.spacing_mut().item_spacing = vec2(6.0, 3.0);
                                        for e in &info.entries {
                                            ui.horizontal(|ui| {
                                                let (ic, _) = ui.allocate_exact_size(vec2(14.0, 16.0), Sense::hover());
                                                draw_entry_icon(
                                                    ui.painter(),
                                                    ic.center(),
                                                    e.is_dir,
                                                    if e.is_dir { theme::pal().warn } else { theme::text_3() },
                                                );
                                                let name_w = (ui.available_width() - 96.0).max(80.0);
                                                ui.allocate_ui_with_layout(
                                                    vec2(name_w, 17.0),
                                                    Layout::left_to_right(Align::Center),
                                                    |ui| {
                                                        ui.set_min_width(name_w);
                                                        ui.set_max_width(name_w);
                                                        ui.add(
                                                            Label::new(
                                                                RichText::new(e.name.trim_end_matches('/'))
                                                                    .font(theme::regular(10.8))
                                                                    .color(if e.is_dir { theme::text_2() } else { theme::text() }),
                                                            )
                                                            .truncate(),
                                                        );
                                                    },
                                                );
                                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                                    if e.encrypted {
                                                        ui.label(theme::rich(
                                                            "加密",
                                                            theme::medium(9.2),
                                                            theme::pal().warn,
                                                        ));
                                                    }
                                                    let sz = if e.is_dir { "文件夹".to_string() } else { fmt_size(e.size) };
                                                    ui.label(theme::rich(&sz, theme::regular(10.0), theme::text_3()));
                                                });
                                            });
                                        }
                                    });
                            });
                    }
                }
                if !info.note.is_empty() {
                    ui.add_space(2.0);
                    ui.label(theme::rich(&info.note, theme::regular(10.4), theme::pal().warn));
                }
            });
        if toggle_entries { !entries_open } else { entries_open }
    }

    fn draw_extract_options(&mut self, ui: &mut Ui, full_w: f32, busy: bool) {
        ui.add_space(2.0);
        // 解压到
        dialogs::field_caption(ui, "解压到");
        let mut pick_dir = false;
        let mut reset_dest = false;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            let field_w = (full_w - 76.0 - 82.0 - 12.0).max(200.0);
            let resp = ui.add_enabled(
                !busy,
                TextEdit::singleline(&mut self.ex_dest)
                    .font(theme::regular(12.0))
                    .desired_width(field_w)
                    .hint_text("选择解压输出文件夹"),
            );
            if resp.changed() {
                self.ex_dest_edited = true;
            }
            if dialogs::dialog_btn(ui, "选择目录…", BtnKind::Normal, !busy, 76.0).clicked() {
                pick_dir = true;
            }
            if dialogs::dialog_btn(ui, "恢复默认", BtnKind::Normal, !busy, 82.0).clicked() {
                reset_dest = true;
            }
        });
        if pick_dir && !busy {
            let start = if self.ex_dest.trim().is_empty() {
                None
            } else {
                let p = PathBuf::from(self.ex_dest.trim());
                if p.is_dir() { Some(p) } else { None }
            };
            let mut dlg = rfd::FileDialog::new().set_title("选择解压输出文件夹");
            if let Some(s) = start {
                dlg = dlg.set_directory(s);
            }
            if let Some(dir) = dlg.pick_folder() {
                self.ex_dest = dir.to_string_lossy().to_string();
                self.ex_dest_edited = true;
            }
        }
        if reset_dest && !busy && !self.ex_path.trim().is_empty() {
            self.ex_dest = archive::default_extract_dir(Path::new(self.ex_path.trim()))
                .to_string_lossy()
                .to_string();
            self.ex_dest_edited = false;
        }

        // 密码 + 读取目录
        dialogs::field_caption(ui, "压缩包密码");
        let mut password_changed = false;
        let mut password_enter = false;
        let mut reload = false;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            let show = self.ex_show_pw;
            let resp = ui.add_enabled(
                !busy,
                TextEdit::singleline(&mut self.ex_password)
                    .font(theme::regular(12.0))
                    .password(!show)
                    .desired_width(360.0)
                    .hint_text("无密码留空（支持 ZIP / 7Z / RAR 加密包）"),
            );
            if resp.changed() {
                password_changed = true;
            }
            if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                password_enter = true;
            }
            if toggle_chip(ui, if show { "隐藏" } else { "显示" }, show, !busy).clicked() {
                self.ex_show_pw = !self.ex_show_pw;
            }
            if dialogs::dialog_btn(ui, "读取目录", BtnKind::Normal, !busy && !self.ex_path.trim().is_empty(), 76.0)
                .on_hover_text("输入密码后重新读取加密压缩包的文件列表")
                .clicked()
            {
                reload = true;
            }
            ui.label(theme::rich("加密包需先输入密码才能读取目录与解压", theme::regular(10.2), theme::text_3()));
        });
        if (password_enter || reload) && !busy {
            self.refresh_info();
        } else if password_changed && !self.ex_password.is_empty() && self.ex_info_err.contains("密码") {
            self.ex_info_err.clear();
        }

        // 重名策略
        dialogs::field_caption(ui, "遇到同名文件");
        let cur = self.ex_conflict;
        let items: Vec<(&str, bool, &str)> = ConflictPolicy::ALL
            .iter()
            .map(|c| (c.label(), true, c.hint()))
            .collect();
        let sel_idx = ConflictPolicy::ALL.iter().position(|c| *c == cur).unwrap_or(0);
        let seg_w = full_w.max(360.0);
        if let Some(i) = seg(ui, "ex_conflict", &items, sel_idx, seg_w) {
            if !busy {
                self.ex_conflict = ConflictPolicy::ALL[i];
            }
        }
        ui.label(theme::rich(
            format!("提示：{}", cur.hint()),
            theme::regular(10.3),
            theme::text_3(),
        ));
    }

    // ───────────────────────────── 压缩页 ─────────────────────────────

    fn draw_compress(&mut self, ui: &mut Ui, busy: bool) {
        let full_w = ui.available_width();

        // ① 要压缩的文件 / 文件夹
        dialogs::field_caption(ui, "要压缩的内容");
        let mut add_files = false;
        let mut add_folder = false;
        let mut clear_all = false;
        let mut remove_idx: Option<usize> = None;
        Frame::new()
            .fill(theme::surface_2())
            .stroke(Stroke::new(1.0, theme::border()))
            .corner_radius(CornerRadius::same(8))
            .inner_margin(Margin::symmetric(12, 9))
            .show(ui, |ui| {
                ui.set_width(full_w - 24.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    if dialogs::dialog_btn(ui, "添加文件", BtnKind::Soft, !busy, 86.0).clicked() {
                        add_files = true;
                    }
                    if dialogs::dialog_btn(ui, "添加文件夹", BtnKind::Normal, !busy, 92.0).clicked() {
                        add_folder = true;
                    }
                    if !self.co_items.is_empty() {
                        if dialogs::dialog_btn(ui, "清空", BtnKind::Normal, !busy, 56.0).clicked() {
                            clear_all = true;
                        }
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.label(theme::rich(
                                &format!("共 {} 个来源", self.co_items.len()),
                                theme::regular(10.6),
                                theme::text_3(),
                            ));
                        });
                    } else {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.label(theme::rich(
                                "或把文件 / 文件夹直接拖到这里",
                                theme::regular(10.6),
                                theme::text_3(),
                            ));
                        });
                    }
                });
                if self.co_items.is_empty() {
                    ui.add_space(2.0);
                    ui.label(theme::rich(
                        "还没有添加内容。添加后会自动生成输出文件名，也可以一次加入多个文件和文件夹。",
                        theme::regular(10.8),
                        theme::text_3(),
                    ));
                } else {
                    ui.add_space(4.0);
                    let max_h = if self.co_items.len() > 3 { 112.0 } else { 108.0 };
                    ScrollArea::vertical()
                        .id_salt("ff_archive_roots")
                        .max_height(max_h)
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            ui.spacing_mut().item_spacing = vec2(6.0, 4.0);
                            for (i, path) in self.co_items.iter().enumerate() {
                                let is_dir = path.is_dir();
                                let name = path
                                    .file_name()
                                    .map(|s| s.to_string_lossy().to_string())
                                    .unwrap_or_else(|| path.to_string_lossy().to_string());
                                let size_txt = if is_dir {
                                    "文件夹".to_string()
                                } else {
                                    std::fs::metadata(path).map(|m| fmt_size(m.len())).unwrap_or_else(|_| "—".into())
                                };
                                let parent = path
                                    .parent()
                                    .map(|p| p.to_string_lossy().to_string())
                                    .unwrap_or_default();
                                Frame::new()
                                    .fill(theme::surface())
                                    .stroke(Stroke::new(1.0, theme::border()))
                                    .corner_radius(CornerRadius::same(6))
                                    .inner_margin(Margin::symmetric(8, 4))
                                    .show(ui, |ui| {
                                        ui.set_width(full_w - 24.0 - 16.0);
                                        ui.horizontal(|ui| {
                                            let (ic, _) = ui.allocate_exact_size(vec2(16.0, 18.0), Sense::hover());
                                            draw_entry_icon(
                                                ui.painter(),
                                                ic.center(),
                                                is_dir,
                                                if is_dir { theme::pal().warn } else { theme::text_2() },
                                            );
                                            ui.add_space(2.0);
                                            let name_w = (full_w - 40.0 - 16.0 - 8.0 - 112.0).max(120.0);
                                            two_line_left(
                                                ui,
                                                name_w,
                                                &name,
                                                theme::medium(11.6),
                                                theme::text(),
                                                &truncate_chars(&parent, 70),
                                                theme::regular(9.6),
                                                theme::text_3(),
                                            );
                                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                                if tiny_link(ui, "移除", theme::text_3()).clicked() && !busy {
                                                    remove_idx = Some(i);
                                                }
                                                ui.label(theme::rich(&size_txt, theme::regular(10.0), theme::text_3()));
                                            });
                                        });
                                    });
                            }
                        });
                }
            });

        if add_files && !busy {
            if let Some(files) = rfd::FileDialog::new().set_title("选择要压缩的文件").pick_files() {
                self.add_compress_items(files);
            }
        }
        if add_folder && !busy {
            if let Some(dir) = rfd::FileDialog::new().set_title("选择要压缩的文件夹").pick_folder() {
                self.add_compress_items(vec![dir]);
            }
        }
        if clear_all && !busy {
            self.co_items.clear();
            if !self.co_out_edited {
                self.co_out.clear();
            }
        }
        if let Some(i) = remove_idx {
            if i < self.co_items.len() {
                self.co_items.remove(i);
                if !self.co_out_edited {
                    self.regen_output();
                }
            }
        }

        // ② 输出压缩包
        dialogs::field_caption(ui, "输出压缩包");
        let mut save_as = false;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            let field_w = (full_w - 96.0 - 6.0).max(220.0);
            let resp = ui.add_enabled(
                !busy,
                TextEdit::singleline(&mut self.co_out)
                    .font(theme::regular(12.0))
                    .desired_width(field_w)
                    .hint_text("选择保存位置与文件名"),
            );
            if resp.changed() {
                self.co_out_edited = true;
            }
            if dialogs::dialog_btn(ui, "另存为…", BtnKind::Normal, !busy, 90.0).clicked() {
                save_as = true;
            }
        });
        if save_as && !busy {
            let mut dlg = rfd::FileDialog::new().set_title("保存压缩包为");
            let fmt = self.co_format;
            let default_name = if self.co_out.trim().is_empty() {
                format!("新建压缩包.{}", fmt.ext())
            } else {
                Path::new(self.co_out.trim())
                    .file_name()
                    .map(|s| s.to_string_lossy().to_string())
                    .unwrap_or_else(|| format!("新建压缩包.{}", fmt.ext()))
            };
            dlg = dlg.set_file_name(default_name);
            if !self.co_out.trim().is_empty() {
                if let Some(parent) = Path::new(self.co_out.trim()).parent() {
                    if parent.is_dir() {
                        dlg = dlg.set_directory(parent);
                    }
                }
            }
            if let Some(path) = dlg.save_file() {
                self.co_out = path.to_string_lossy().to_string();
                self.co_out_edited = true;
            }
        }

        // ③ 压缩格式
        dialogs::field_caption(ui, "压缩格式");
        let gap = 7.0;
        let tile_w = ((full_w - gap * 4.0) / 5.0).max(120.0);
        let mut new_fmt: Option<CompressFormat> = None;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            for fmt in CompressFormat::ALL {
                let (title, sub) = match fmt {
                    CompressFormat::Zip => (fmt.label(), "通用 · 兼容好"),
                    CompressFormat::SevenZ => (fmt.label(), "高压缩 · 强加密"),
                    CompressFormat::TarGz => (fmt.label(), "Linux 常用"),
                    CompressFormat::TarXz => (fmt.label(), "体积更小"),
                    CompressFormat::Tar => (fmt.label(), "仅打包 · 最快"),
                };
                if format_tile(ui, fmt.key(), title, sub, self.co_format == fmt, !busy, tile_w).clicked() {
                    new_fmt = Some(fmt);
                }
            }
        });
        if let Some(f) = new_fmt {
            if f != self.co_format {
                self.co_format = f;
                self.sync_output_for_format();
                if !f.supports_password() {
                    self.co_password.clear();
                }
            }
        }
        ui.label(theme::rich(
            format!(
                "{}。{}",
                self.co_format.hint(),
                if self.co_format.supports_password() {
                    "支持密码保护，密码留空则不加密。"
                } else {
                    "此格式不支持密码加密（需要密码请选 ZIP 或 7Z）。"
                }
            ),
            theme::regular(10.4),
            theme::text_3(),
        ));

        // ④ 压缩强度
        dialogs::field_caption(ui, "压缩强度");
        let items: Vec<(&str, bool, &str)> = vec![
            ("快速", true, "速度优先，适合大文件"),
            ("标准", true, "速度与体积均衡（推荐）"),
            ("极限", true, "体积优先，速度较慢"),
        ];
        let sel_idx = CompressLevel::ALL.iter().position(|l| *l == self.co_level).unwrap_or(1);
        let seg_w = full_w.max(360.0);
        if let Some(i) = seg(ui, "co_level", &items, sel_idx, seg_w) {
            if !busy {
                self.co_level = CompressLevel::ALL[i];
            }
        }
        let lv_hint = match self.co_level {
            CompressLevel::Fast => "快速：压缩速度快，体积略大，适合临时打包。",
            CompressLevel::Balanced => "标准：日常使用推荐，在速度与压缩率之间取得平衡。",
            CompressLevel::Max => "极限：尽可能减小体积，耗时更长，适合归档保存。",
        };
        ui.label(theme::rich(lv_hint, theme::regular(10.3), theme::text_3()));

        // ⑤ 密码 + 覆盖选项
        let supports_pw = self.co_format.supports_password();
        dialogs::field_caption(ui, "压缩密码");
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            let show = self.co_show_pw;
            let hint = if supports_pw {
                "可选 · 留空不加密"
            } else {
                "当前格式不支持密码，请改用 ZIP / 7Z"
            };
            let resp = ui.add_enabled(
                !busy && supports_pw,
                TextEdit::singleline(&mut self.co_password)
                    .font(theme::regular(12.0))
                    .password(!show)
                    .desired_width(360.0)
                    .hint_text(hint),
            );
            let _ = resp;
            if toggle_chip(ui, if show { "隐藏" } else { "显示" }, show, !busy && supports_pw).clicked() {
                self.co_show_pw = !self.co_show_pw;
            }
            if supports_pw {
                let enc = match self.co_format {
                    CompressFormat::Zip => "AES-256 加密文件内容，密码留空则不加密",
                    CompressFormat::SevenZ => "AES-256 同时加密内容与文件名，密码留空则不加密",
                    _ => "",
                };
                ui.label(theme::rich(enc, theme::regular(10.2), theme::text_3()));
            }
        });
        dialogs::check_box(ui, &mut self.co_overwrite, "输出压缩包已存在时覆盖它（默认不会覆盖，而是提示更换文件名）");
        if !supports_pw && !self.co_password.is_empty() {
            self.co_password.clear();
        }
    }

    fn draw_result_card(&mut self, ui: &mut Ui) {
        let Some(res) = self.result.clone() else {
            return;
        };
        let full_w = ui.available_width();
        let mut open_dir = false;
        let mut again = false;
        let border = theme::mix(theme::border(), theme::pal().success, 0.45);
        Frame::new()
            .fill(theme::mix(theme::surface(), theme::pal().success_soft, 0.78))
            .stroke(Stroke::new(1.0, border))
            .corner_radius(CornerRadius::same(8))
            .inner_margin(Margin::symmetric(12, 10))
            .show(ui, |ui| {
                ui.set_width(full_w - 24.0);
                ui.horizontal(|ui| {
                    let (c, _) = ui.allocate_exact_size(vec2(24.0, 24.0), Sense::hover());
                    let p = ui.painter();
                    p.circle_filled(c.center(), 11.0, theme::pal().success);
                    theme::check_mark(p, c.center(), 6.5, theme::pal().on_accent, 1.0);
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 1.0;
                        ui.label(RichText::new(&res.title).font(theme::bold(13.4)).color(theme::pal().success));
                        for line in &res.lines {
                            ui.label(RichText::new(line).font(theme::regular(11.0)).color(theme::text_2()));
                        }
                    });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if dialogs::dialog_btn(ui, "再处理一个", BtnKind::Normal, true, 90.0).clicked() {
                            again = true;
                        }
                        if dialogs::dialog_btn(ui, "打开文件夹", BtnKind::Soft, true, 90.0).clicked() {
                            open_dir = true;
                        }
                    });
                });
                if !res.warnings.is_empty() {
                    ui.add_space(3.0);
                    for w in &res.warnings {
                        ui.label(RichText::new(format!("· {w}")).font(theme::regular(10.4)).color(theme::pal().warn));
                    }
                }
            });
        if open_dir {
            open_in_explorer(&res.output_dir);
        }
        if again {
            self.result = None;
            self.error.clear();
            match res.tab {
                Tab::Extract => {
                    self.ex_path.clear();
                    self.ex_dest.clear();
                    self.ex_dest_edited = false;
                    self.ex_password.clear();
                    self.ex_info = None;
                    self.ex_info_err.clear();
                    self.ex_entries_open = false;
                }
                Tab::Compress => {
                    self.co_items.clear();
                    self.co_out.clear();
                    self.co_out_edited = false;
                    self.co_password.clear();
                }
            }
        }
    }

    // ───────────────────────────── 进度与底栏 ─────────────────────────────

    fn draw_progress_panel(&self, ui: &mut Ui) {
        let full_w = ui.available_width();
        let p = &self.progress;
        let pct = if p.total > 0 {
            ((p.done as f64 / p.total as f64) * 100.0).clamp(0.0, 100.0) as f32
        } else {
            0.0
        };
        let anim = ui.ctx().input(|i| i.time) as f32;
        Frame::new()
            .fill(theme::accent_soft())
            .stroke(Stroke::new(1.0, theme::accent_edge()))
            .corner_radius(CornerRadius::same(8))
            .inner_margin(Margin::symmetric(12, 9))
            .show(ui, |ui| {
                ui.set_width(full_w - 24.0);
                ui.horizontal(|ui| {
                    let (spin, _) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::hover());
                    let c = spin.center();
                    let r = 6.0;
                    let a0 = anim * 5.0;
                    let pnt = ui.painter();
                    for k in 0..3 {
                        let a = a0 + k as f32 * 0.55;
                        pnt.circle_filled(pos2(c.x + a.cos() * r, c.y + a.sin() * r), 1.7, theme::accent());
                    }
                    ui.label(RichText::new(format!("{}…", self.busy_label)).font(theme::medium(11.8)).color(theme::accent_press()));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let pct_txt = if p.total > 0 {
                            format!("{:.0}%", pct)
                        } else {
                            "处理中…".to_string()
                        };
                        ui.label(RichText::new(pct_txt).font(theme::bold(12.0)).color(theme::accent_press()));
                    });
                });
                ui.add_space(4.0);
                let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 8.0), Sense::hover());
                let pnt = ui.painter();
                pnt.rect_filled(rect, CornerRadius::same(4), theme::mix(theme::accent_soft(), theme::border(), 0.55));
                let frac = if p.total > 0 {
                    (p.done as f32 / p.total as f32).clamp(0.0, 1.0)
                } else {
                    0.25
                };
                let mut fill = rect;
                if p.total > 0 {
                    fill.set_width((rect.width() * frac).max(8.0));
                } else {
                    // 不确定进度：滑动小药丸
                    let t = (anim * 0.9).fract();
                    let w = (rect.width() * 0.24).max(30.0);
                    let x = rect.left() + (rect.width() - w) * t;
                    fill = Rect::from_min_size(pos2(x, rect.top()), vec2(w, rect.height()));
                }
                theme::glow(pnt, fill, 4, theme::accent(), 0.55);
                pnt.rect_filled(fill, CornerRadius::same(4), theme::accent());
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    let cur = if p.current.is_empty() { "准备中…".to_string() } else { p.current.clone() };
                    let w = (ui.available_width() - 180.0).max(120.0);
                    ui.add_sized(
                        [w, 16.0],
                        Label::new(RichText::new(cur).font(theme::regular(10.4)).color(theme::text_2())).truncate(),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let stats = if p.total > 0 {
                            format!(
                                "{} / {} · 文件 {}/{}",
                                fmt_size(p.done),
                                fmt_size(p.total),
                                p.files_done,
                                p.files_total
                            )
                        } else if p.done > 0 {
                            format!("已处理 {} · 完成 {} 项", fmt_size(p.done), p.files_done)
                        } else {
                            String::new()
                        };
                        if !stats.is_empty() {
                            ui.label(RichText::new(stats).font(theme::regular(10.0)).color(theme::text_3()));
                        }
                    });
                });
            });
    }

    fn draw_footer(&mut self, ui: &mut Ui, w: f32, busy: bool, close: &mut bool) {
        let inner_w = w - 2.0 - 32.0;
        let note = if busy {
            let p = &self.progress;
            let pct = if p.total > 0 { format!(" {:.0}%", (p.done as f64 / p.total as f64 * 100.0).min(100.0)) } else { String::new() };
            format!("{}…{}（可随时取消，已写入的临时文件会自动清理）", self.busy_label, pct)
        } else if self.tab == Tab::Extract {
            if self.ex_dest.trim().is_empty() {
                "选择压缩包并确认输出目录后开始解压".into()
            } else {
                format!("将解压到：{}", self.ex_dest.trim())
            }
        } else if self.co_items.is_empty() {
            "添加文件或文件夹后即可开始压缩".into()
        } else {
            format!(
                "{} 个来源 → {} · {}",
                self.co_items.len(),
                self.co_format.label(),
                self.co_level.label()
            )
        };
        ui.horizontal(|ui| {
            let left_w = (inner_w - 216.0).max(140.0);
            ui.add_sized(
                [left_w, 26.0],
                Label::new(RichText::new(note).font(theme::regular(10.7)).color(theme::text_2())).truncate(),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                if busy {
                    if dialogs::dialog_btn(ui, "取消任务", BtnKind::DangerSoft, true, 92.0).clicked() {
                        if let Some(h) = &self.job {
                            h.cancel.store(true, Ordering::Relaxed);
                        }
                        self.busy_label = "正在取消".into();
                    }
                    let label = if self.tab == Tab::Extract { "正在解压…" } else { "正在压缩…" };
                    let _ = dialogs::dialog_btn(ui, label, BtnKind::Primary, false, 100.0);
                } else if self.result.as_ref().map(|r| r.tab) == Some(self.tab) {
                    if dialogs::dialog_btn(ui, "完成", BtnKind::Primary, true, 88.0).clicked() {
                        *close = true;
                    }
                } else if self.tab == Tab::Extract {
                    if dialogs::dialog_btn(ui, "开始解压", BtnKind::Primary, true, 104.0).clicked() {
                        self.start_extract();
                    }
                    if dialogs::dialog_btn(ui, "关闭", BtnKind::Normal, true, 72.0).clicked() {
                        *close = true;
                    }
                } else {
                    if dialogs::dialog_btn(ui, "开始压缩", BtnKind::Primary, true, 104.0).clicked() {
                        self.start_compress();
                    }
                    if dialogs::dialog_btn(ui, "关闭", BtnKind::Normal, true, 72.0).clicked() {
                        *close = true;
                    }
                }
            });
        });
    }

    fn add_compress_items(&mut self, paths: Vec<PathBuf>) {
        let mut added = false;
        for p in paths {
            if !p.exists() {
                continue;
            }
            let key = p.to_string_lossy().to_lowercase();
            if self.co_items.iter().any(|x| x.to_string_lossy().to_lowercase() == key) {
                continue;
            }
            self.co_items.push(p);
            added = true;
        }
        if added && !self.co_out_edited {
            self.regen_output();
        }
    }

    fn regen_output(&mut self) {
        if self.co_items.is_empty() {
            if !self.co_out_edited {
                self.co_out.clear();
            }
            return;
        }
        let first = &self.co_items[0];
        let parent = first.parent().map(|p| p.to_path_buf()).unwrap_or_default();
        let raw_base = if self.co_items.len() == 1 {
            if first.is_dir() {
                first.file_name().map(|s| s.to_string_lossy().to_string())
            } else {
                first
                    .file_stem()
                    .map(|s| s.to_string_lossy().to_string())
                    .or_else(|| first.file_name().map(|s| s.to_string_lossy().to_string()))
            }
        } else {
            let b = first
                .file_stem()
                .or_else(|| first.file_name())
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_else(|| "打包".into());
            Some(format!("{}_等{}项", b, self.co_items.len()))
        };
        let raw = raw_base.unwrap_or_else(|| "打包".into());
        let clean = archive::sanitize_component(&raw);
        let base = clean.trim_matches(|c| c == '.' || c == ' ').to_string();
        let base = if base.is_empty() { "打包".to_string() } else { base };
        let filename = format!("{}.{}", base, self.co_format.ext());
        let out = if parent.as_os_str().is_empty() {
            PathBuf::from(filename)
        } else {
            parent.join(filename)
        };
        self.co_out = out.to_string_lossy().to_string();
        self.co_out_edited = false;
    }

    fn sync_output_for_format(&mut self) {
        if self.co_out_edited && !self.co_out.trim().is_empty() {
            self.co_out = replace_archive_ext(self.co_out.trim(), self.co_format.ext());
        } else {
            self.regen_output();
        }
    }
}

fn replace_archive_ext(s: &str, new_ext: &str) -> String {
    let lower = s.to_ascii_lowercase();
    for suf in [".tar.gz", ".tar.bz2", ".tar.xz", ".tgz", ".tbz2", ".tbz", ".txz", ".zip", ".7z", ".rar", ".tar"] {
        if lower.ends_with(suf) && s.len() > suf.len() {
            return format!("{}.{}", &s[..s.len() - suf.len()], new_ext);
        }
    }
    s.to_string()
}

// ───────────────────────────── 自绘小部件 ─────────────────────────────

/// 在水平行中绘制左对齐的两行文本块（标题 + 副标题），超宽自动省略号。
fn two_line_left(
    ui: &mut Ui,
    width: f32,
    title: &str,
    title_font: egui::FontId,
    title_col: Color32,
    sub: &str,
    sub_font: egui::FontId,
    sub_col: Color32,
) {
    ui.allocate_ui_with_layout(vec2(width, 34.0), Layout::top_down(Align::LEFT), |ui| {
        ui.set_min_width(width);
        ui.set_max_width(width);
        ui.spacing_mut().item_spacing.y = 1.5;
        ui.add(Label::new(RichText::new(title).font(title_font).color(title_col)).truncate());
        ui.add(Label::new(RichText::new(sub).font(sub_font).color(sub_col)).truncate());
    });
}

fn truncate_chars(s: &str, max_chars: usize) -> String {
    let n = s.chars().count();
    if n <= max_chars {
        return s.to_string();
    }
    let keep = max_chars.saturating_sub(1);
    let mut out: String = s.chars().take(keep).collect();
    out.push('…');
    out
}

fn pill_badge(ui: &mut Ui, text: &str, fg: Color32, bg: Color32) {
    let font = theme::medium(9.8);
    let tw = dialogs::text_width(ui, text, font.clone());
    let (rect, _) = ui.allocate_exact_size(vec2(tw + 14.0, 18.0), Sense::hover());
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(9), bg);
    p.text(rect.center(), Align2::CENTER_CENTER, text, font, fg);
}

/// 文字链接式小按钮：悬停变主题强调色并出现浅色底 + 轻微右移。
fn tiny_link(ui: &mut Ui, text: &str, color: Color32) -> Response {
    let font = theme::regular(10.6);
    let tw = dialogs::text_width(ui, text, font.clone());
    let (rect, resp) = ui.allocate_exact_size(vec2(tw + 12.0, 20.0), Sense::click());
    let th = ui.ctx().animate_bool_with_time(resp.id.with("h"), resp.hovered(), 0.12);
    let tp = ui.ctx().animate_bool_with_time(resp.id.with("p"), resp.is_pointer_button_down_on(), 0.055);
    let p = ui.painter();
    let r = rect.shrink2(vec2(1.0, 1.0));
    if th > 0.01 {
        p.rect_filled(r, CornerRadius::same(4), theme::mix(theme::surface(), theme::accent_soft(), 0.9 * th));
        theme::glow(p, r, 4, theme::accent(), 0.22 * th * (1.0 - tp));
    }
    let fg = if th > 0.02 {
        theme::mix(color, theme::accent_press(), th)
    } else {
        color
    };
    p.text(
        pos2(r.left() + 6.0 + th, r.center().y),
        Align2::LEFT_CENTER,
        text,
        if th > 0.4 { theme::medium(10.6) } else { font },
        fg,
    );
    theme::click_pulse(ui, resp.id, r, resp.clicked(), theme::accent());
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

/// 小开关片（显示密码 / 隐藏密码）：选中浅强调底 + 强调色描边 + 弹性回弹。
fn toggle_chip(ui: &mut Ui, text: &str, active: bool, enabled: bool) -> Response {
    let font = theme::medium(10.5);
    let tw = dialogs::text_width(ui, text, font.clone());
    let (rect, resp) = ui.allocate_exact_size(vec2(tw + 18.0, 26.0), if enabled { Sense::click() } else { Sense::hover() });
    let hovered = enabled && resp.hovered();
    let th = if enabled { ui.ctx().animate_bool_with_time(resp.id.with("h"), hovered, 0.12) } else { 0.0 };
    let ta = ui.ctx().animate_bool_with_time(resp.id.with("a"), active && enabled, 0.2);
    let tp = if enabled { ui.ctx().animate_bool_with_time(resp.id.with("p"), resp.is_pointer_button_down_on(), 0.055) } else { 0.0 };
    let pop = theme::pop(ta);
    let scale = 1.0 + 0.04 * pop - 0.055 * tp;
    let r = Rect::from_center_size(rect.center() + vec2(0.0, -0.8 * th + 0.5 * tp), rect.size() * scale);
    let p = ui.painter();
    if enabled {
        theme::glow(p, r, 5, theme::accent(), (0.28 * th + 0.55 * ta) * (1.0 - 0.5 * tp));
    }
    let fill = if !enabled {
        theme::disabled_bg()
    } else {
        theme::mix(theme::mix(theme::surface(), theme::accent_soft(), 0.9 * th), theme::accent_soft(), ta)
    };
    let edge = if !enabled {
        theme::disabled_bg()
    } else {
        theme::mix(theme::mix(theme::border(), theme::accent_edge(), th), theme::accent(), ta)
    };
    p.rect_filled(r, CornerRadius::same(6), fill);
    p.rect_stroke(r, CornerRadius::same(6), Stroke::new(1.0 + 0.4 * ta, edge), StrokeKind::Inside);
    let fg = if !enabled {
        theme::disabled_fg()
    } else {
        theme::mix(theme::mix(theme::text_2(), theme::accent_press(), th), theme::accent_press(), ta)
    };
    p.text(r.center(), Align2::CENTER_CENTER, text, font, fg);
    if enabled {
        theme::click_pulse(ui, resp.id, r, resp.clicked(), theme::accent());
        resp.on_hover_cursor(CursorIcon::PointingHand)
    } else {
        resp
    }
}

fn seg(ui: &mut Ui, salt: &str, items: &[(&str, bool, &str)], selected: usize, width: f32) -> Option<usize> {
    dialogs::segmented(ui, salt, items, selected, width)
}

/// 模式切换大卡片：悬停上浮 / 光晕 / 投影，选中浅强调底 + 强调色描边 + 底部指示条 + 右上角对勾徽标。
fn tab_card(ui: &mut Ui, salt: &str, title: &str, sub: &str, selected: bool, enabled: bool, width: f32) -> Response {
    let h = 56.0;
    let (rect, resp) = ui.allocate_exact_size(vec2(width, h), if enabled { Sense::click() } else { Sense::hover() });
    let id = ui.id().with(("ff_arc_tab", salt));
    let hovered = enabled && resp.hovered();
    let th = if enabled { ui.ctx().animate_bool_with_time(id.with("h"), hovered, 0.13) } else { 0.0 };
    let ts = ui.ctx().animate_bool_with_time(id.with("s"), selected, 0.24);
    let tp = if enabled { ui.ctx().animate_bool_with_time(id.with("p"), resp.is_pointer_button_down_on(), 0.055) } else { 0.0 };
    let pop = theme::pop(ts);
    let lift = -1.8 * th * (1.0 - tp) + 0.8 * tp - 0.5 * pop;
    let scale = 1.0 + 0.016 * pop - 0.045 * tp;
    let anim = Rect::from_center_size(rect.center() + vec2(0.0, lift), rect.size() * scale);
    let p = ui.painter();
    let r = Rect::from_min_size(anim.min, vec2(anim.width() - 1.0, anim.height() - 1.0));
    if enabled {
        theme::glow(p, r, 8, theme::accent(), (0.30 * th * (1.0 - ts) + 0.72 * ts) * (1.0 - 0.5 * tp));
    }
    let sh = (th * (1.0 - ts) * (1.0 - tp)).max(0.0);
    if sh > 0.02 {
        p.rect_filled(
            Rect::from_min_size(r.min + vec2(0.0, 2.8), r.size()),
            CornerRadius::same(9),
            Color32::from_black_alpha((20.0 * sh).round() as u8),
        );
    }
    let fill = if !enabled {
        theme::mix(theme::surface_2(), theme::disabled_bg(), 0.5)
    } else {
        theme::mix(theme::mix(theme::surface(), theme::accent_soft(), 0.55 * th), theme::accent_soft(), ts)
    };
    let edge = if !enabled {
        theme::disabled_bg()
    } else {
        theme::mix(theme::mix(theme::border(), theme::accent_edge(), th), theme::accent(), ts)
    };
    p.rect_filled(r, CornerRadius::same(8), fill);
    p.rect_stroke(r, CornerRadius::same(8), Stroke::new(1.0 + 0.65 * ts, edge), StrokeKind::Inside);
    if ts > 0.02 {
        let bar_w = (r.width() * 0.28 * ts).max(14.0);
        let bar = Rect::from_min_size(pos2(r.center().x - bar_w / 2.0, r.bottom() - 3.0), vec2(bar_w, 2.6));
        p.rect_filled(bar, CornerRadius::same(2), theme::accent());
    }
    // 左侧图标块
    let chip = Rect::from_center_size(pos2(r.left() + 29.0, r.center().y - 1.0), vec2(34.0, 34.0));
    let chip_bg = if !enabled {
        theme::disabled_bg()
    } else {
        theme::mix(theme::surface_2(), theme::accent(), ts)
    };
    p.rect_filled(chip, CornerRadius::same(8), chip_bg);
    let icon_c = if ts > 0.55 { theme::on_accent() } else if !enabled { theme::disabled_fg() } else { theme::mix(theme::text_2(), theme::accent_press(), th) };
    draw_tab_glyph(p, chip.center(), salt == "ex", icon_c);
    // 文本
    let tx = r.left() + 53.0;
    let title_col = if !enabled {
        theme::disabled_fg()
    } else {
        theme::mix(theme::text(), theme::accent_press(), ts)
    };
    let tf = if ts > 0.35 { theme::bold(13.2) } else { theme::medium(13.2) };
    p.text(pos2(tx, r.center().y - 8.0), Align2::LEFT_CENTER, title, tf, title_col);
    let sub_col = if !enabled { theme::disabled_fg() } else { theme::mix(theme::text_3(), theme::text_2(), ts) };
    p.text(pos2(tx, r.center().y + 9.0), Align2::LEFT_CENTER, sub, theme::regular(10.3), sub_col);
    // 选中对勾徽标
    if enabled && ts > 0.03 {
        let bc = pos2(r.right() - 18.0, r.center().y - 1.0);
        let pr = 7.6 * (0.6 + 0.4 * ts) + 0.9 * pop;
        p.circle_filled(bc, pr + 2.2, theme::surface());
        p.circle_filled(bc, pr, theme::accent());
        theme::check_mark(p, bc, 4.2, theme::on_accent(), ts);
    }
    if enabled {
        theme::click_pulse(ui, resp.id, r, resp.clicked(), theme::accent());
        resp.on_hover_cursor(CursorIcon::PointingHand)
    } else {
        resp
    }
}

/// 压缩格式卡片：悬停上浮 + 光晕 + 投影，选中浅强调底 + 强调色描边 + 圆形对勾。
fn format_tile(ui: &mut Ui, salt: &str, title: &str, sub: &str, selected: bool, enabled: bool, width: f32) -> Response {
    let h = 58.0;
    let (rect, resp) = ui.allocate_exact_size(vec2(width, h), if enabled { Sense::click() } else { Sense::hover() });
    let id = ui.id().with(("ff_arc_fmt", salt));
    let hovered = enabled && resp.hovered();
    let th = if enabled { ui.ctx().animate_bool_with_time(id.with("h"), hovered, 0.13) } else { 0.0 };
    let ts = ui.ctx().animate_bool_with_time(id.with("s"), selected, 0.22);
    let tp = if enabled { ui.ctx().animate_bool_with_time(id.with("p"), resp.is_pointer_button_down_on(), 0.055) } else { 0.0 };
    let pop = theme::pop(ts);
    let lift = -1.8 * th * (1.0 - tp) + 0.8 * tp - 0.4 * pop;
    let scale = 1.0 + 0.018 * pop - 0.05 * tp;
    let anim = Rect::from_center_size(rect.center() + vec2(0.0, lift), rect.size() * scale);
    let p = ui.painter();
    let r = Rect::from_min_size(anim.min, vec2(anim.width() - 1.0, anim.height() - 1.0));
    if enabled {
        theme::glow(p, r, 7, theme::accent(), (0.28 * th * (1.0 - ts) + 0.80 * ts) * (1.0 - 0.5 * tp));
    }
    let sh = (th * (1.0 - ts) * (1.0 - tp)).max(0.0);
    if sh > 0.02 {
        p.rect_filled(
            Rect::from_min_size(r.min + vec2(0.0, 2.5), r.size()),
            CornerRadius::same(8),
            Color32::from_black_alpha((20.0 * sh).round() as u8),
        );
    }
    let fill = if !enabled {
        theme::mix(theme::surface_2(), theme::disabled_bg(), 0.5)
    } else {
        theme::mix(theme::mix(theme::surface(), theme::accent_soft(), 0.5 * th), theme::accent_soft(), ts)
    };
    let edge = if !enabled {
        theme::disabled_bg()
    } else {
        theme::mix(theme::mix(theme::border(), theme::accent_edge(), th), theme::accent(), ts)
    };
    p.rect_filled(r, CornerRadius::same(8), fill);
    p.rect_stroke(r, CornerRadius::same(8), Stroke::new(1.0 + 0.65 * ts, edge), StrokeKind::Inside);
    let title_col = if !enabled {
        theme::disabled_fg()
    } else {
        theme::mix(theme::text(), theme::accent_press(), ts)
    };
    let tf = if ts > 0.35 { theme::bold(12.6) } else { theme::medium(12.6) };
    p.text(pos2(r.left() + 11.0, r.center().y - 8.0), Align2::LEFT_CENTER, title, tf, title_col);
    let sub_col = if !enabled { theme::disabled_fg() } else { theme::mix(theme::text_3(), theme::text_2(), ts) };
    p.text(pos2(r.left() + 11.0, r.center().y + 9.0), Align2::LEFT_CENTER, sub, theme::regular(9.6), sub_col);
    if enabled && ts > 0.03 {
        let bc = pos2(r.right() - 14.0, r.top() + 15.0);
        let pr = 6.4 * (0.6 + 0.4 * ts) + 0.7 * pop;
        p.circle_filled(bc, pr + 1.8, theme::surface());
        p.circle_filled(bc, pr, theme::accent());
        theme::check_mark(p, bc, 3.5, theme::on_accent(), ts);
    }
    if enabled {
        theme::click_pulse(ui, resp.id, r, resp.clicked(), theme::accent());
        resp.on_hover_cursor(CursorIcon::PointingHand)
    } else {
        resp
    }
}

fn draw_box_icon(p: &egui::Painter, c: Pos2, color: Color32, with_arrow: bool) {
    let st = Stroke::new(1.5, color);
    let r = Rect::from_center_size(c, vec2(18.0, 15.0));
    p.rect_stroke(r, CornerRadius::same(2), st, StrokeKind::Inside);
    p.line_segment([pos2(c.x - 9.0, c.y - 2.5), pos2(c.x + 9.0, c.y - 2.5)], Stroke::new(1.1, color));
    if with_arrow {
        let s = Stroke::new(1.5, color);
        p.line_segment([pos2(c.x, c.y - 1.0), pos2(c.x, c.y + 5.5)], s);
        p.line_segment([pos2(c.x - 3.2, c.y + 2.6), pos2(c.x, c.y + 5.8)], s);
        p.line_segment([pos2(c.x + 3.2, c.y + 2.6), pos2(c.x, c.y + 5.8)], s);
    } else {
        p.line_segment([pos2(c.x, c.y - 1.0), pos2(c.x, c.y + 5.0)], Stroke::new(1.2, color));
        p.line_segment([pos2(c.x - 2.4, c.y - 3.2), pos2(c.x + 2.4, c.y - 3.2)], Stroke::new(1.1, color));
    }
}

fn draw_tab_glyph(p: &egui::Painter, c: Pos2, extract: bool, color: Color32) {
    let st = Stroke::new(1.6, color);
    // 托盘
    p.line_segment([pos2(c.x - 6.0, c.y + 1.0), pos2(c.x - 6.0, c.y + 5.5)], st);
    p.line_segment([pos2(c.x + 6.0, c.y + 1.0), pos2(c.x + 6.0, c.y + 5.5)], st);
    p.line_segment([pos2(c.x - 6.0, c.y + 5.5), pos2(c.x + 6.0, c.y + 5.5)], st);
    if extract {
        // 向下箭头：指向托盘
        p.line_segment([pos2(c.x, c.y - 6.5), pos2(c.x, c.y + 2.0)], st);
        p.line_segment([pos2(c.x - 3.2, c.y - 1.0), pos2(c.x, c.y + 2.2)], st);
        p.line_segment([pos2(c.x + 3.2, c.y - 1.0), pos2(c.x, c.y + 2.2)], st);
    } else {
        // 向上箭头：从托盘提起打包
        p.line_segment([pos2(c.x, c.y + 2.5), pos2(c.x, c.y - 6.0)], st);
        p.line_segment([pos2(c.x - 3.2, c.y - 2.8), pos2(c.x, c.y - 6.0)], st);
        p.line_segment([pos2(c.x + 3.2, c.y - 2.8), pos2(c.x, c.y - 6.0)], st);
    }
}

fn draw_entry_icon(p: &egui::Painter, c: Pos2, is_dir: bool, color: Color32) {
    if is_dir {
        let st = Stroke::new(1.3, color);
        p.rect_stroke(Rect::from_center_size(c, vec2(10.0, 8.0)), CornerRadius::same(1), st, StrokeKind::Inside);
        p.line_segment([pos2(c.x - 5.0, c.y - 4.0), pos2(c.x - 1.0, c.y - 4.0)], st);
        p.line_segment([pos2(c.x - 1.0, c.y - 4.0), pos2(c.x + 0.5, c.y - 2.6)], st);
        p.line_segment([pos2(c.x + 0.5, c.y - 2.6), pos2(c.x + 5.0, c.y - 2.6)], st);
    } else {
        let st = Stroke::new(1.3, color);
        let r = Rect::from_center_size(c, vec2(8.0, 10.0));
        p.rect_stroke(r, CornerRadius::same(1), st, StrokeKind::Inside);
        p.line_segment([pos2(c.x - 2.5, c.y - 1.5), pos2(c.x + 2.5, c.y - 1.5)], Stroke::new(1.0, color));
        p.line_segment([pos2(c.x - 2.5, c.y + 1.5), pos2(c.x + 2.5, c.y + 1.5)], Stroke::new(1.0, color));
    }
}
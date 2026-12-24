//! 应用状态与业务动作：任务入队、调度、配置保存、事件轮询与退出处理。

use crate::archive_ui;
use crate::config::{ensure_dirs, AppConfig, AppPaths};
use crate::dialogs;
use crate::engine::{find_ffmpeg, FfmpegEngine};
use crate::model::*;
use crate::presets;
use crate::queue;
use crate::tasks::{self, FinishInfo, TaskEvent};
use crate::theme;
use crate::ui;
use crate::util::*;
use eframe::egui;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

#[derive(Clone)]
pub(crate) enum OptionsTarget {
    Tasks(Vec<u64>),
    Defaults,
}

pub(crate) struct OptionsState {
    pub title: String,
    pub mode: Mode,
    pub opts: EncodeOptions,
    pub audio_fmt: String,
    pub image_fmt: String,
    pub target: OptionsTarget,
    pub media: Option<MediaInfo>,
    pub source_hint: String,
    /// 「输出到」行：确定时同步到 config.output_dir（留空则保持原输出目录）。
    pub output_dir: String,
    /// 输出配置弹窗内的瞬时状态：分辨率 / 帧率是否选中了「自定义」档。
    pub scale_manual: bool,
    pub fps_manual: bool,
    pub error: String,
    /// 单个任务时用于「试转 3 秒预览」的源文件。
    pub source_path: Option<PathBuf>,
    pub preview_busy: bool,
    pub preview_ok: bool,
    pub preview_status: String,
    pub preview_path: Option<PathBuf>,
    /// 预设栏状态。
    pub preset_name: String,
    /// 预设栏「另存为」输入框：与当前选中的预设名分开，避免在已应用的内置预设名上误改。
    pub preset_save_name: String,
    pub preset_msg: String,
    pub preset_msg_ok: bool,
}

pub(crate) fn manual_flags(o: &EncodeOptions) -> (bool, bool) {
    let scale_manual = o.scale_mode == "custom"
        && !matches!((o.width, o.height), (1920, 1080) | (1280, 720) | (854, 480));
    let fps_manual = o.fps_mode == "custom"
        && ![23.976f64, 25.0, 30.0, 60.0].iter().any(|v| (o.fps - v).abs() < 0.02);
    (scale_manual, fps_manual)
}

pub(crate) struct SettingsState {
    pub cfg: AppConfig,
    pub error: String,
    pub notice: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ConfirmAction {
    StopAll,
    DeleteSelected,
    ClearAll,
    Exit,
    FactoryReset,
    StartAnyway,
}

pub(crate) struct ConfirmState {
    pub action: ConfirmAction,
    pub title: String,
    pub body: String,
}

pub(crate) struct FormatFactoryApp {
    pub(crate) paths: AppPaths,
    pub(crate) config: AppConfig,
    pub(crate) engine: Option<FfmpegEngine>,
    pub(crate) hw_caps: HwCaps,
    pub(crate) hw_probing: bool,
    pub(crate) hw_error: String,

    pub(crate) video_opts: EncodeOptions,
    pub(crate) audio_opts: EncodeOptions,
    pub(crate) image_opts: EncodeOptions,
    pub(crate) audio_fmt: String,
    pub(crate) image_fmt: String,

    pub(crate) tasks: Vec<Task>,
    pub(crate) selected: HashSet<u64>,
    pub(crate) cancel_flags: HashMap<u64, Arc<AtomicBool>>,
    pub(crate) pause_flags: HashMap<u64, Arc<AtomicBool>>,
    pub(crate) preflight: HashMap<u64, PreflightReport>,
    pub(crate) task_tx: Sender<TaskEvent>,
    pub(crate) task_rx: Receiver<TaskEvent>,
    pub(crate) hw_tx: Sender<Result<HwCaps, String>>,
    pub(crate) hw_rx: Receiver<Result<HwCaps, String>>,
    pub(crate) preview_tx: Sender<Result<PathBuf, String>>,
    pub(crate) preview_rx: Receiver<Result<PathBuf, String>>,
    pub(crate) next_uid: u64,
    pub(crate) queue_dirty: bool,
    pub(crate) search_query: String,
    pub(crate) task_filter: String,

    pub(crate) dispatch_active: bool,
    pub(crate) batch_active: bool,

    pub(crate) status: String,
    pub(crate) status_error: bool,

    pub(crate) options: Option<OptionsState>,
    pub(crate) settings: Option<SettingsState>,
    pub(crate) log_uid: Option<u64>,
    pub(crate) about_open: bool,
    pub(crate) archive: archive_ui::ArchiveUi,
    pub(crate) confirm: Option<ConfirmState>,

    pub(crate) last_window_size: [f32; 2],
    pub(crate) last_window_pos: Option<[f32; 2]>,
    window_pos_checked: bool,
    pub(crate) allow_close: bool,
}

impl FormatFactoryApp {
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        paths: AppPaths,
        startup_files: Vec<PathBuf>,
        startup_archive: Option<PathBuf>,
        startup_compress: Vec<PathBuf>,
    ) -> Self {
        let config = AppConfig::load(&paths);
        let engine = find_ffmpeg(&paths, &config).map(FfmpegEngine::new);
        let (task_tx, task_rx) = mpsc::channel();
        let (hw_tx, hw_rx) = mpsc::channel();
        let (preview_tx, preview_rx) = mpsc::channel();
        let video_opts = config.defaults.video.clone();
        let audio_opts = config.defaults.audio.clone();
        let image_opts = config.defaults.image.clone();
        let audio_fmt = config.audio_fmt.clone();
        let image_fmt = config.image_fmt.clone();
        let last_window_size = config.window_size;
        let last_window_pos = config.window_pos;
        let status = if engine.is_some() {
            "就绪 · 把文件拖进窗口，或点右上角「添加文件」".into()
        } else {
            "未找到 ffmpeg：请点右上角「设置」指定 ffmpeg.exe 路径".into()
        };
        let mut app = Self {
            paths,
            config,
            engine,
            hw_caps: HwCaps::default(),
            hw_probing: false,
            hw_error: String::new(),
            video_opts,
            audio_opts,
            image_opts,
            audio_fmt,
            image_fmt,
            tasks: Vec::new(),
            selected: HashSet::new(),
            cancel_flags: HashMap::new(),
            pause_flags: HashMap::new(),
            preflight: HashMap::new(),
            task_tx,
            task_rx,
            hw_tx,
            hw_rx,
            preview_tx,
            preview_rx,
            next_uid: (now_ts() * 1000.0) as u64,
            queue_dirty: false,
            search_query: String::new(),
            task_filter: "all".into(),
            dispatch_active: false,
            batch_active: false,
            status,
            status_error: false,
            options: None,
            settings: None,
            log_uid: None,
            about_open: false,
            archive: archive_ui::ArchiveUi::default(),
            confirm: None,
            last_window_size,
            last_window_pos,
            window_pos_checked: false,
            allow_close: false,
        };
        let _ = cc;
        app.spawn_hw_probe();
        // 恢复上次保存的任务队列（退出时还在跑的任务恢复为等待）。
        let restored = queue::load_queue(&queue::queue_file_path(&app.paths.config_dir));
        if !restored.is_empty() {
            let max_uid = restored.iter().map(|t| t.uid).max().unwrap_or(0);
            app.next_uid = app.next_uid.max(max_uid);
            let n = restored.len();
            let wait_n = restored.iter().filter(|t| t.state == TaskState::Wait || t.state == TaskState::Paused).count();
            app.tasks = restored;
            if startup_files.is_empty() {
                app.set_status(format!("就绪 · 已恢复上次任务队列（共 {n} 个，其中 {wait_n} 个待转换）"), false);
            }
        }
        if !startup_files.is_empty() {
            app.add_paths(&startup_files, None, None);
        }
        if let Some(p) = startup_archive {
            app.archive.open_with_archive(p);
        }
        if !startup_compress.is_empty() {
            app.archive.open_with_compress(startup_compress);
        }
        app
    }

    pub(crate) fn set_status(&mut self, text: impl Into<String>, error: bool) {
        self.status = text.into();
        self.status_error = error;
    }

    pub(crate) fn spawn_hw_probe(&mut self) {
        self.hw_error.clear();
        self.hw_caps = HwCaps::default();
        if let Some(engine) = self.engine.clone() {
            self.hw_probing = true;
            let tx = self.hw_tx.clone();
            thread::spawn(move || {
                let caps = engine.detect_hwaccel();
                let _ = tx.send(Ok(caps));
            });
        } else {
            self.hw_probing = false;
            self.hw_error = "未找到 ffmpeg，无法检测硬件编码器".into();
        }
    }

    pub(crate) fn resolve_engine_from_config(&mut self) {
        self.config.ffmpeg = self.config.ffmpeg.trim().to_string();
        self.engine = find_ffmpeg(&self.paths, &self.config).map(FfmpegEngine::new);
    }

    pub(crate) fn open_settings(&mut self) {
        self.settings = Some(SettingsState {
            cfg: self.config.clone(),
            error: String::new(),
            notice: String::new(),
        });
    }

    pub(crate) fn open_options_defaults(&mut self, mode: Mode) {
        let output_dir = self.config.output_path(&self.paths).to_string_lossy().to_string();
        let mode = match mode {
            Mode::Audio => Mode::Audio,
            Mode::Image => Mode::Image,
            _ => Mode::Video,
        };
        let (title, opts, hint) = match mode {
            Mode::Audio => (
                "默认音频输出配置",
                self.config.defaults.audio.clone(),
                "这里修改的是新建音频任务的默认参数；不会改动已有任务。",
            ),
            Mode::Image => (
                "默认图片输出配置",
                self.config.defaults.image.clone(),
                "这里修改的是新建图片任务的默认参数；不会改动已有任务。",
            ),
            _ => (
                "默认视频输出配置",
                self.config.defaults.video.clone(),
                "这里修改的是新建视频任务的默认参数；不会改动已有任务。",
            ),
        };
        let (scale_manual, fps_manual) = manual_flags(&opts);
        self.options = Some(OptionsState {
            title: title.into(),
            mode,
            opts,
            audio_fmt: self.config.audio_fmt.clone(),
            image_fmt: self.config.image_fmt.clone(),
            target: OptionsTarget::Defaults,
            media: None,
            source_hint: hint.into(),
            output_dir,
            scale_manual,
            fps_manual,
            error: String::new(),
            source_path: None,
            preview_busy: false,
            preview_ok: true,
            preview_status: String::new(),
            preview_path: None,
            preset_name: String::new(),
            preset_save_name: String::new(),
            preset_msg: String::new(),
            preset_msg_ok: true,
        });
    }

    pub(crate) fn open_options_for_tasks(&mut self, uids: &[u64], title: String) {
        let Some(first) = self.tasks.iter().find(|t| t.uid == uids[0]) else { return };
        let mode = first.mode;
        let media = if uids.len() == 1 {
            self.engine.as_ref().and_then(|e| e.probe(&first.src).ok())
        } else {
            None
        };
        let output_dir = self.config.output_path(&self.paths).to_string_lossy().to_string();
        let source_hint = if uids.len() == 1 {
            format!("源文件：{}", first.src.to_string_lossy())
        } else {
            format!("已选 {} 个{}任务；确定后会覆盖它们的输出参数。", uids.len(), mode.label())
        };
        let source_path = if uids.len() == 1 { Some(first.src.clone()) } else { None };
        let opts = first.options.clone();
        let (scale_manual, fps_manual) = manual_flags(&opts);
        self.options = Some(OptionsState {
            title,
            mode,
            opts,
            audio_fmt: first.audio_fmt.clone(),
            image_fmt: first.image_fmt.clone(),
            target: OptionsTarget::Tasks(uids.to_vec()),
            media,
            source_hint,
            output_dir,
            scale_manual,
            fps_manual,
            error: String::new(),
            source_path,
            preview_busy: false,
            preview_ok: true,
            preview_status: String::new(),
            preview_path: None,
            preset_name: String::new(),
            preset_save_name: String::new(),
            preset_msg: String::new(),
            preset_msg_ok: true,
        });
    }

    pub(crate) fn pick_and_add(&mut self, mode: Mode) {
        let exts = extensions_for(mode);
        let files = rfd::FileDialog::new()
            .set_title(format!("选择{}文件", mode.label()))
            .add_filter(format!("{}文件", mode.label()), exts)
            .pick_files();
        if let Some(files) = files {
            let uids = self.add_paths(&files, Some(mode), None);
            if !uids.is_empty() {
                let title = if uids.len() == 1 {
                    format!("{}转换设置", mode.label())
                } else {
                    format!("{}转换设置（{} 个文件）", mode.label(), uids.len())
                };
                self.open_options_for_tasks(&uids, title);
            }
        }
    }

    pub(crate) fn add_file_dialog(&mut self) {
        let all: Vec<&str> = VIDEO_EXTS
            .iter()
            .chain(AUDIO_EXTS.iter())
            .chain(IMAGE_EXTS.iter())
            .copied()
            .collect();
        let files = rfd::FileDialog::new()
            .set_title("选择要添加的文件（可多选）")
            .add_filter("视频文件", VIDEO_EXTS)
            .add_filter("音频文件", AUDIO_EXTS)
            .add_filter("图片文件", IMAGE_EXTS)
            .add_filter("所有支持的媒体文件", all.as_slice())
            .pick_files();
        if let Some(files) = files {
            let modes: Vec<Option<Mode>> = files.iter().map(|p| guess_mode(p)).collect();
            let uids = self.add_paths(&files, None, None);
            if !uids.is_empty() {
                let first = modes.iter().flatten().next().copied();
                let same_kind = first.is_some() && modes.iter().flatten().all(|m| Some(*m) == first);
                if let (Some(mode), true) = (first, same_kind) {
                    let title = if uids.len() == 1 {
                        format!("{}转换设置", mode.label())
                    } else {
                        format!("{}转换设置（{} 个文件）", mode.label(), uids.len())
                    };
                    self.open_options_for_tasks(&uids, title);
                }
            }
        }
    }

    pub(crate) fn add_folder_dialog(&mut self) {
        if let Some(dir) = rfd::FileDialog::new().set_title("选择要批量添加的文件夹").pick_folder() {
            self.add_paths(&[dir], None, None);
        }
    }

    pub(crate) fn add_paths(
        &mut self,
        paths: &[PathBuf],
        mode_override: Option<Mode>,
        src_root: Option<&Path>,
    ) -> Vec<u64> {
        let out_dir = self.config.output_path(&self.paths);
        let keep = self.config.keep_structure;
        let mut new_tasks: Vec<Task> = Vec::new();
        let mut skipped = 0usize;

        for p in paths {
            let entries: Vec<(PathBuf, Mode, Option<PathBuf>)> = if p.is_dir() {
                let root = p.clone();
                scan_supported(p).into_iter().map(|(f, m)| (f, m, Some(root.clone()))).collect()
            } else if p.is_file() {
                let m = mode_override.or_else(|| guess_mode(p));
                match m {
                    Some(m) => vec![(p.clone(), m, src_root.map(|x| x.to_path_buf()))],
                    None => {
                        skipped += 1;
                        Vec::new()
                    }
                }
            } else {
                skipped += 1;
                Vec::new()
            };

            for (file, mode, root) in entries {
                if self.tasks.iter().any(|t| same_path(&t.src, &file))
                    || new_tasks.iter().any(|t| same_path(&t.src, &file))
                {
                    skipped += 1;
                    continue;
                }
                let options = match mode {
                    Mode::Audio => self.audio_opts.clone(),
                    Mode::Image => self.image_opts.clone(),
                    _ => self.video_opts.clone(),
                };
                let audio_fmt = self.audio_fmt.clone();
                let image_fmt = self.image_fmt.clone();
                let dst = plan_output_ex(
                    &file,
                    root.as_deref(),
                    &out_dir,
                    keep,
                    mode,
                    &options,
                    &audio_fmt,
                    &image_fmt,
                    &self.config.naming_template,
                    &self.config.conflict_mode,
                );
                self.next_uid = self.next_uid.saturating_add(1);
                new_tasks.push(Task {
                    uid: self.next_uid,
                    src: file,
                    src_root: root,
                    dst,
                    mode,
                    options,
                    audio_fmt,
                    image_fmt,
                    conflict: self.config.conflict_mode.clone(),
                    paused: false,
                    state: TaskState::Wait,
                    percent: 0.0,
                    speed: String::new(),
                    fps: 0.0,
                    eta: None,
                    out_time: 0.0,
                    total_duration: 0.0,
                    out_size: 0,
                    source_bits: 8,
                    media: None,
                    encoder_note: String::new(),
                    error: String::new(),
                    log: Vec::new(),
                    started_at: None,
                    finished_at: None,
                });
            }
        }
        let uids: Vec<u64> = new_tasks.iter().map(|t| t.uid).collect();
        let n = new_tasks.len();
        self.tasks.extend(new_tasks);
        if n > 0 {
            self.queue_dirty = true;
            let extra = if skipped > 0 { format!("，跳过 {skipped} 个重复/不支持的文件") } else { String::new() };
            self.set_status(format!("已添加 {n} 个任务{extra}"), false);
        } else if skipped > 0 {
            self.set_status(format!("没有可添加的文件（跳过 {skipped} 个重复或不支持的文件）"), true);
        }
        uids
    }

    pub(crate) fn apply_options(&mut self, st: OptionsState) {
        // 「输出到」行：与当前生效的输出目录不同时立即应用（建目录、写配置、重算等待中任务的输出路径）。
        let dir_changed = self.sync_output_dir(&st.output_dir);
        match st.target {
            OptionsTarget::Defaults => {
                match st.mode {
                    Mode::Video => {
                        self.config.defaults.video = st.opts.clone();
                        self.video_opts = st.opts.clone();
                    }
                    Mode::Audio => {
                        self.config.audio_fmt = st.audio_fmt.clone();
                        self.config.defaults.audio = st.opts.clone();
                        self.audio_fmt = st.audio_fmt.clone();
                        self.audio_opts = st.opts.clone();
                    }
                    Mode::Image => {
                        self.config.image_fmt = st.image_fmt.clone();
                        self.config.defaults.image = st.opts.clone();
                        self.image_fmt = st.image_fmt.clone();
                        self.image_opts = st.opts.clone();
                    }
                    Mode::Subtitle => {}
                }
                if let Some(s) = self.settings.as_mut() {
                    match st.mode {
                        Mode::Video => s.cfg.defaults.video = st.opts.clone(),
                        Mode::Audio => {
                            s.cfg.audio_fmt = st.audio_fmt.clone();
                            s.cfg.defaults.audio = st.opts.clone();
                        }
                        Mode::Image => {
                            s.cfg.image_fmt = st.image_fmt.clone();
                            s.cfg.defaults.image = st.opts.clone();
                        }
                        Mode::Subtitle => {}
                    }
                }
                match self.config.save(&self.paths) {
                    Ok(()) => self.set_status("默认输出配置已保存", false),
                    Err(e) => self.set_status(format!("默认配置已应用，但保存失败：{e}"), true),
                }
                if dir_changed {
                    self.recompute_outputs();
                }
            }
            OptionsTarget::Tasks(uids) => {
                let out_dir = self.config.output_path(&self.paths);
                let keep = self.config.keep_structure;
                let template = self.config.naming_template.clone();
                let conflict_mode = self.config.conflict_mode.clone();
                let mut n = 0usize;
                let mut changed_uids: Vec<u64> = Vec::new();
                for t in self.tasks.iter_mut() {
                    if !uids.contains(&t.uid) || t.state.is_busy() {
                        continue;
                    }
                    let changed = t.options != st.opts
                        || t.audio_fmt != st.audio_fmt
                        || t.image_fmt != st.image_fmt;
                    if !changed {
                        n += 1;
                        continue;
                    }
                    t.options = st.opts.clone();
                    t.audio_fmt = st.audio_fmt.clone();
                    t.image_fmt = st.image_fmt.clone();
                    if matches!(t.state, TaskState::Done | TaskState::Failed | TaskState::Canceled | TaskState::Skipped) {
                        t.state = TaskState::Wait;
                    }
                    t.reset_progress();
                    t.log.clear();
                    t.conflict = conflict_mode.clone();
                    t.dst = plan_output_ex(
                        &t.src,
                        t.src_root.as_deref(),
                        &out_dir,
                        keep,
                        t.mode,
                        &t.options,
                        &t.audio_fmt,
                        &t.image_fmt,
                        &template,
                        &conflict_mode,
                    );
                    changed_uids.push(t.uid);
                    n += 1;
                }
                for uid in &changed_uids {
                    self.preflight.remove(uid);
                }
                if n > 0 {
                    self.queue_dirty = true;
                }
                match st.mode {
                    Mode::Video => self.video_opts = st.opts.clone(),
                    Mode::Audio => {
                        self.audio_fmt = st.audio_fmt.clone();
                        self.audio_opts = st.opts.clone();
                    }
                    Mode::Image => {
                        self.image_fmt = st.image_fmt.clone();
                        self.image_opts = st.opts.clone();
                    }
                    Mode::Subtitle => {}
                }
                let mut ok = true;
                if dir_changed {
                    if let Err(e) = self.config.save(&self.paths) {
                        ok = false;
                        self.set_status(format!("已更新 {n} 个任务的输出设置，但保存输出目录失败：{e}"), true);
                    }
                    self.recompute_outputs();
                }
                if ok {
                    self.set_status(format!("已更新 {n} 个任务的输出设置"), false);
                }
            }
        }
    }

    /// 把「输出到」输入框的路径同步为全局输出目录；有变化返回 true。
    fn sync_output_dir(&mut self, dir: &str) -> bool {
        let d = dir.trim();
        if d.is_empty() {
            return false;
        }
        let cur = self.config.output_path(&self.paths);
        if Path::new(d) == cur.as_path() {
            return false;
        }
        let new_path = PathBuf::from(d);
        let _ = std::fs::create_dir_all(&new_path);
        self.config.output_dir = new_path.to_string_lossy().to_string();
        if let Some(s) = self.settings.as_mut() {
            s.cfg.output_dir = self.config.output_dir.clone();
        }
        true
    }

    pub(crate) fn set_options_as_default(&mut self, st: &OptionsState) {
        match st.mode {
            Mode::Video => {
                self.config.defaults.video = st.opts.clone();
                self.video_opts = st.opts.clone();
            }
            Mode::Audio => {
                self.config.audio_fmt = st.audio_fmt.clone();
                self.config.defaults.audio = st.opts.clone();
                self.audio_fmt = st.audio_fmt.clone();
                self.audio_opts = st.opts.clone();
            }
            Mode::Image => {
                self.config.image_fmt = st.image_fmt.clone();
                self.config.defaults.image = st.opts.clone();
                self.image_fmt = st.image_fmt.clone();
                self.image_opts = st.opts.clone();
            }
            Mode::Subtitle => {}
        }
        if let Some(s) = self.settings.as_mut() {
            match st.mode {
                Mode::Video => s.cfg.defaults.video = st.opts.clone(),
                Mode::Audio => {
                    s.cfg.audio_fmt = st.audio_fmt.clone();
                    s.cfg.defaults.audio = st.opts.clone();
                }
                Mode::Image => {
                    s.cfg.image_fmt = st.image_fmt.clone();
                    s.cfg.defaults.image = st.opts.clone();
                }
                Mode::Subtitle => {}
            }
        }
        match self.config.save(&self.paths) {
            Ok(()) => self.set_status("已设为默认并保存到配置", false),
            Err(e) => self.set_status(format!("保存默认配置失败：{e}"), true),
        }
    }

    pub(crate) fn apply_settings(&mut self, ctx: &egui::Context, st: SettingsState) {
        let mut cfg = st.cfg;
        cfg.clamp();
        let out = if cfg.output_dir.trim().is_empty() {
            self.paths.default_output_dir.clone()
        } else {
            PathBuf::from(cfg.output_dir.trim())
        };
        let _ = std::fs::create_dir_all(&out);
        cfg.output_dir = out.to_string_lossy().to_string();
        let old_ffmpeg = self.engine.as_ref().map(|e| e.ffmpeg.clone());
        self.config = cfg;
        theme::set_theme(theme::AppTheme::from_key(&self.config.theme));
        theme::apply_visuals(ctx);
        match self.config.save(&self.paths) {
            Ok(()) => self.set_status("设置已保存", false),
            Err(e) => self.set_status(e, true),
        }
        self.video_opts = self.config.defaults.video.clone();
        self.audio_opts = self.config.defaults.audio.clone();
        self.image_opts = self.config.defaults.image.clone();
        self.audio_fmt = self.config.audio_fmt.clone();
        self.image_fmt = self.config.image_fmt.clone();
        self.resolve_engine_from_config();
        let new_ffmpeg = self.engine.as_ref().map(|e| e.ffmpeg.clone());
        if new_ffmpeg != old_ffmpeg {
            self.spawn_hw_probe();
        }
        self.recompute_outputs();
        let w = self.config.window_size[0];
        let h = self.config.window_size[1];
        ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(egui::vec2(w, h)));
        self.last_window_size = [w, h];
    }

    pub(crate) fn recompute_outputs(&mut self) {
        let out_dir = self.config.output_path(&self.paths);
        let keep = self.config.keep_structure;
        let template = self.config.naming_template.clone();
        let conflict_mode = self.config.conflict_mode.clone();
        for t in self.tasks.iter_mut() {
            if t.state.is_busy() || t.state == TaskState::Done {
                continue;
            }
            t.conflict = conflict_mode.clone();
            t.dst = plan_output_ex(
                &t.src,
                t.src_root.as_deref(),
                &out_dir,
                keep,
                t.mode,
                &t.options,
                &t.audio_fmt,
                &t.image_fmt,
                &template,
                &conflict_mode,
            );
        }
        self.preflight.clear();
        self.queue_dirty = true;
    }

    pub(crate) fn selected_uids(&self) -> Vec<u64> {
        self.tasks
            .iter()
            .filter(|t| self.selected.contains(&t.uid))
            .map(|t| t.uid)
            .collect()
    }

    pub(crate) fn counts(&self) -> (usize, usize, usize, usize, usize, usize, usize) {
        let total = self.tasks.len();
        let mut wait = 0;
        let mut busy = 0;
        let mut done = 0;
        let mut failed = 0;
        let mut canceled = 0;
        let mut skipped = 0;
        for t in &self.tasks {
            match t.state {
                TaskState::Wait | TaskState::Paused => wait += 1,
                TaskState::Probing | TaskState::Running => busy += 1,
                TaskState::Done => done += 1,
                TaskState::Failed => failed += 1,
                TaskState::Canceled => canceled += 1,
                TaskState::Skipped => skipped += 1,
            }
        }
        (total, wait, busy, done, failed, canceled, skipped)
    }

    pub(crate) fn overall_percent(&self) -> f32 {
        if self.tasks.is_empty() {
            return 0.0;
        }
        let sum: f32 = self
            .tasks
            .iter()
            .map(|t| match t.state {
                TaskState::Done | TaskState::Skipped => 100.0,
                TaskState::Failed | TaskState::Canceled | TaskState::Wait | TaskState::Paused => 0.0,
                _ => t.percent.clamp(0.0, 100.0),
            })
            .sum();
        (sum / self.tasks.len() as f32).clamp(0.0, 100.0)
    }

    pub(crate) fn preflight_task(&self, task: &Task) -> PreflightReport {
        if task.mode == Mode::Subtitle {
            return PreflightReport::default();
        }
        let media = if task.media.is_some() {
            task.media.clone()
        } else {
            self.engine.as_ref().and_then(|e| e.probe(&task.src).ok())
        };
        presets::validate_options(
            task.mode,
            &task.options,
            media.as_ref(),
            &task.audio_fmt,
            &task.image_fmt,
            &self.hw_caps,
        )
    }

    pub(crate) fn start_clicked(&mut self) {
        if self.engine.is_none() {
            self.set_status("未找到 ffmpeg，请先在设置里指定 ffmpeg.exe 路径", true);
            return;
        }
        if self.hw_probing {
            self.set_status("正在检测硬件编码器，请稍候再开始…", false);
            return;
        }
        let wait_ids: Vec<u64> = self
            .tasks
            .iter()
            .filter(|t| t.state == TaskState::Wait)
            .map(|t| t.uid)
            .collect();
        if wait_ids.is_empty() {
            let paused_n = self.tasks.iter().filter(|t| t.state == TaskState::Paused).count();
            if paused_n > 0 {
                self.set_status(format!("没有可开始的任务：有 {paused_n} 个任务处于暂停状态，请先点「继续」"), false);
            } else {
                self.set_status("没有等待中的任务（失败或已取消的任务请先点「重试」）", false);
            }
            return;
        }
        // ── 转换前预检：先探测每个等待任务，收集阻断问题与提醒 ──
        let mut blocking_lines: Vec<String> = Vec::new();
        let mut warn_count = 0usize;
        for uid in &wait_ids {
            let Some(task) = self.tasks.iter().find(|t| t.uid == *uid) else { continue };
            let rep = self.preflight_task(task);
            warn_count += rep.warnings.len();
            for e in &rep.blocking {
                blocking_lines.push(format!("• {}：{}", task.name(), e));
            }
            self.preflight.insert(*uid, rep);
        }
        if !blocking_lines.is_empty() {
            let preview = blocking_lines.iter().take(6).cloned().collect::<Vec<_>>().join("\n");
            let more = blocking_lines.len().saturating_sub(6);
            let extra = if more > 0 { format!("\n…另有 {more} 项问题") } else { String::new() };
            self.confirm = Some(ConfirmState {
                action: ConfirmAction::StartAnyway,
                title: "预检发现问题".into(),
                body: format!(
                    "开始前预检发现 {} 项问题：\n{preview}{extra}\n\n可以点「取消」返回修改设置；也可以忽略提示强行开始（有问题的任务可能会失败）。",
                    blocking_lines.len()
                ),
            });
            self.set_status(format!("预检发现 {} 项问题，请查看提示", blocking_lines.len()), true);
            return;
        }
        self.dispatch_active = true;
        self.batch_active = true;
        let extra = if warn_count > 0 { format!("（预检 {} 条提醒）", warn_count) } else { String::new() };
        self.set_status(format!("预检通过，开始转换 {} 个任务{extra}", wait_ids.len()), false);
    }

    pub(crate) fn stop_clicked(&mut self) {
        let (_, _, busy, _, _, _, _) = self.counts();
        if busy == 0 {
            self.set_status("当前没有正在转换的任务", false);
            return;
        }
        self.confirm = Some(ConfirmState {
            action: ConfirmAction::StopAll,
            title: "停止转换".into(),
            body: format!("正在转换 {busy} 个任务，确定要中止吗？未完成的文件会被丢弃。"),
        });
    }

    pub(crate) fn retry_action(&mut self) {
        let mut targets = self.selected_uids();
        if targets.is_empty() {
            targets = self
                .tasks
                .iter()
                .filter(|t| matches!(t.state, TaskState::Failed | TaskState::Canceled | TaskState::Skipped))
                .map(|t| t.uid)
                .collect();
        }
        let out_dir = self.config.output_path(&self.paths);
        let keep = self.config.keep_structure;
        let template = self.config.naming_template.clone();
        let conflict_mode = self.config.conflict_mode.clone();
        let mut n = 0usize;
        for t in self.tasks.iter_mut() {
            if targets.contains(&t.uid)
                && matches!(t.state, TaskState::Failed | TaskState::Canceled | TaskState::Skipped)
            {
                t.state = TaskState::Wait;
                t.reset_progress();
                t.log.clear();
                t.conflict = conflict_mode.clone();
                t.dst = plan_output_ex(
                    &t.src,
                    t.src_root.as_deref(),
                    &out_dir,
                    keep,
                    t.mode,
                    &t.options,
                    &t.audio_fmt,
                    &t.image_fmt,
                    &template,
                    &conflict_mode,
                );
                self.preflight.remove(&t.uid);
                n += 1;
            }
        }
        if n > 0 {
            self.queue_dirty = true;
            self.set_status(format!("已重新加入队列：{n} 个任务"), false);
        } else {
            self.set_status("没有可重试的任务（只对失败/已取消/已跳过的任务有效）", false);
        }
    }

    // ───────────────────────── 队列增强：暂停/继续、复制、排序、字幕提取 ─────────────────────────

    pub(crate) fn toggle_pause_task(&mut self, uid: u64) {
        let mut msg: Option<(String, bool)> = None;
        let mut set_flag: Option<(u64, bool)> = None;
        if let Some(t) = self.tasks.iter_mut().find(|t| t.uid == uid) {
            match t.state {
                TaskState::Running => {
                    t.paused = !t.paused;
                    if t.paused {
                        msg = Some((format!("已暂停：{}", t.name()), false));
                    } else {
                        msg = Some((format!("继续转换：{}", t.name()), false));
                    }
                    set_flag = Some((uid, t.paused));
                }
                TaskState::Wait => {
                    t.state = TaskState::Paused;
                    t.paused = false;
                    msg = Some((format!("已暂停（尚未开始）：{}", t.name()), false));
                }
                TaskState::Paused => {
                    t.state = TaskState::Wait;
                    msg = Some((format!("已恢复等待：{}", t.name()), false));
                }
                _ => {
                    msg = Some(("只有运行中或等待中的任务可以暂停/继续".into(), true));
                }
            }
        }
        if let Some((uid, paused)) = set_flag {
            if let Some(flag) = self.pause_flags.get(&uid) {
                flag.store(paused, Ordering::Relaxed);
            }
        }
        if let Some((text, err)) = msg {
            self.set_status(text, err);
            self.queue_dirty = true;
        }
    }

    pub(crate) fn move_selected(&mut self, delta: isize) {
        if self.selected.is_empty() || delta == 0 {
            return;
        }
        let n = self.tasks.len();
        let mut moved = false;
        if delta < 0 {
            for i in 1..n {
                if self.selected.contains(&self.tasks[i].uid) && !self.selected.contains(&self.tasks[i - 1].uid) {
                    self.tasks.swap(i, i - 1);
                    moved = true;
                }
            }
        } else {
            for i in (0..n.saturating_sub(1)).rev() {
                if self.selected.contains(&self.tasks[i].uid) && !self.selected.contains(&self.tasks[i + 1].uid) {
                    self.tasks.swap(i, i + 1);
                    moved = true;
                }
            }
        }
        if moved {
            self.queue_dirty = true;
            self.set_status(if delta < 0 { "已上移选中的任务" } else { "已下移选中的任务" }, false);
        }
    }

    pub(crate) fn duplicate_selected(&mut self) {
        let selected_order: Vec<u64> = self.tasks.iter().filter(|t| self.selected.contains(&t.uid)).map(|t| t.uid).collect();
        if selected_order.is_empty() {
            self.set_status("请先选中要复制的任务", false);
            return;
        }
        let out_dir = self.config.output_path(&self.paths);
        let keep = self.config.keep_structure;
        let template = self.config.naming_template.clone();
        let conflict_mode = self.config.conflict_mode.clone();
        let originals: Vec<Task> = self.tasks.iter().filter(|t| self.selected.contains(&t.uid)).cloned().collect();
        let mut new_uids = Vec::new();
        for mut t in originals {
            self.next_uid = self.next_uid.saturating_add(1);
            t.uid = self.next_uid;
            t.state = TaskState::Wait;
            t.reset_progress();
            t.log.clear();
            t.conflict = conflict_mode.clone();
            t.dst = plan_output_ex(
                &t.src,
                t.src_root.as_deref(),
                &out_dir,
                keep,
                t.mode,
                &t.options,
                &t.audio_fmt,
                &t.image_fmt,
                &template,
                &conflict_mode,
            );
            new_uids.push(t.uid);
            self.tasks.push(t);
        }
        self.selected = new_uids.iter().copied().collect();
        self.queue_dirty = true;
        self.set_status(format!("已复制 {} 个任务并选中副本", new_uids.len()), false);
    }

    pub(crate) fn add_subtitle_extract_task(&mut self, src_uid: u64, track_idx: usize) {
        let Some(engine) = self.engine.clone() else {
            self.set_status("未找到 ffmpeg，无法提取字幕", true);
            return;
        };
        let Some(src_task) = self.tasks.iter().find(|t| t.uid == src_uid).cloned() else {
            return;
        };
        let media = src_task.media.clone().or_else(|| engine.probe(&src_task.src).ok());
        let sub_count = media.as_ref().map(|m| m.subtitles().len()).unwrap_or(0);
        if sub_count == 0 {
            self.set_status("该文件没有检测到字幕轨，无法提取 SRT", true);
            return;
        }
        let idx = track_idx.min(sub_count - 1);
        let out_dir = self.config.output_path(&self.paths);
        let keep = self.config.keep_structure;
        let mut opts = src_task.options.clone();
        opts.subtitle_index = idx;
        opts.subtitle_mode = "extract".into();
        let audio_fmt = src_task.audio_fmt.clone();
        let image_fmt = src_task.image_fmt.clone();
        let template = self.config.naming_template.clone();
        let conflict_mode = self.config.conflict_mode.clone();
        let mut dst = plan_output_ex(
            &src_task.src,
            src_task.src_root.as_deref(),
            &out_dir,
            keep,
            Mode::Subtitle,
            &opts,
            &audio_fmt,
            &image_fmt,
            &template,
            &conflict_mode,
        );
        // 多个字幕轨时给文件名加轨号，避免彼此覆盖/编号
        if sub_count > 1 {
            let stem = dst.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "subtitle".into());
            let ext = dst.extension().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "srt".into());
            dst.set_file_name(format!("{stem}_字幕{}", idx + 1));
            dst.set_extension(ext);
            if dst.exists() && conflict_mode != "overwrite" {
                dst = unique_path(&dst);
            }
        }
        self.next_uid = self.next_uid.saturating_add(1);
        let mut t = Task {
            uid: self.next_uid,
            src: src_task.src.clone(),
            src_root: src_task.src_root.clone(),
            dst,
            mode: Mode::Subtitle,
            options: opts,
            audio_fmt,
            image_fmt,
            conflict: conflict_mode,
            paused: false,
            state: TaskState::Wait,
            percent: 0.0,
            speed: String::new(),
            fps: 0.0,
            eta: None,
            out_time: 0.0,
            total_duration: 0.0,
            out_size: 0,
            source_bits: 8,
            media: media.clone(),
            encoder_note: String::new(),
            error: String::new(),
            log: Vec::new(),
            started_at: None,
            finished_at: None,
        };
        t.reset_progress();
        let uid = t.uid;
        let name = t.dst.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
        self.tasks.push(t);
        self.selected.clear();
        self.selected.insert(uid);
        self.queue_dirty = true;
        self.set_status(format!("已添加字幕提取任务：{name}（点「开始转换」导出 SRT）"), false);
    }

    pub(crate) fn persist_queue(&mut self) {
        let path = queue::queue_file_path(&self.paths.config_dir);
        if let Err(e) = queue::save_queue(&path, &self.tasks) {
            self.set_status(format!("任务队列保存失败：{e}"), true);
        }
        self.queue_dirty = false;
    }

    pub(crate) fn save_user_preset(&mut self, name: &str, preset: Preset) -> Result<(), String> {
        let name = name.trim();
        if name.is_empty() {
            return Err("请先填写预设名称".into());
        }
        if presets::builtin_presets().iter().any(|p| p.name == name) {
            return Err("该名称与内置预设重名，请换一个名称".into());
        }
        let mut preset = preset;
        preset.name = name.to_string();
        if let Some(old) = self.config.presets.iter_mut().find(|p| p.name == name) {
            *old = preset;
        } else {
            self.config.presets.push(preset);
        }
        self.config.save(&self.paths).map_err(|e| format!("保存预设失败：{e}"))
    }

    pub(crate) fn delete_user_preset(&mut self, name: &str) -> Result<(), String> {
        let name = name.trim();
        let before = self.config.presets.len();
        self.config.presets.retain(|p| p.name != name);
        if self.config.presets.len() == before {
            return Err("没有同名的自定义预设".into());
        }
        self.config.save(&self.paths).map_err(|e| format!("保存预设失败：{e}"))
    }

    pub(crate) fn import_presets_from(&mut self, path: &std::path::Path) -> Result<usize, String> {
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
            if let Some(old) = self.config.presets.iter_mut().find(|x| x.name == p.name) {
                *old = p;
            } else {
                self.config.presets.push(p);
            }
            count += 1;
        }
        if count == 0 {
            return Err("预设文件里没有可导入的预设".into());
        }
        self.config.save(&self.paths).map_err(|e| format!("保存预设失败：{e}"))?;
        Ok(count)
    }

    pub(crate) fn export_presets_to(&mut self, path: &std::path::Path) -> Result<usize, String> {
        let data = serde_json::to_string_pretty(&self.config.presets).map_err(|e| format!("生成预设文件失败：{e}"))?;
        std::fs::write(path, data).map_err(|e| format!("写入预设文件失败：{e}"))?;
        Ok(self.config.presets.len())
    }

    /// 用当前输出配置试转前 3 秒（音频/图片同样适用），结果通过 preview_rx 回到界面。
    pub(crate) fn launch_preview(&mut self, st: &mut OptionsState) {
        if st.preview_busy {
            return;
        }
        if st.mode == Mode::Subtitle {
            st.preview_ok = false;
            st.preview_status = "字幕提取任务不支持试转预览".into();
            return;
        }
        let Some(engine) = self.engine.clone() else {
            st.preview_ok = false;
            st.preview_status = "未找到 ffmpeg，无法试转预览".into();
            return;
        };
        let Some(src) = st.source_path.clone() else {
            st.preview_ok = false;
            st.preview_status = "只有单个源文件的任务可以试转 3 秒预览".into();
            return;
        };
        let out_dir = self.paths.root.join("试转预览");
        let _ = std::fs::create_dir_all(&out_dir);
        let mut opts = st.opts.clone();
        opts.duration = 3.0;
        opts.audio_all_tracks = false;
        let ext = output_ext(st.mode, &opts, &st.audio_fmt, &st.image_fmt);
        let dst = out_dir.join(format!("试转_{}{}", chrono::Local::now().format("%Y%m%d_%H%M%S"), ext));
        let task = Task {
            uid: 0,
            src,
            src_root: None,
            dst,
            mode: st.mode,
            options: opts,
            audio_fmt: st.audio_fmt.clone(),
            image_fmt: st.image_fmt.clone(),
            conflict: "overwrite".into(),
            paused: false,
            state: TaskState::Running,
            percent: 0.0,
            speed: String::new(),
            fps: 0.0,
            eta: None,
            out_time: 0.0,
            total_duration: 0.0,
            out_size: 0,
            source_bits: 8,
            media: None,
            encoder_note: String::new(),
            error: String::new(),
            log: Vec::new(),
            started_at: None,
            finished_at: None,
        };
        let hw = self.hw_caps.clone();
        let log_dir = self.paths.log_dir.clone();
        let ptx = self.preview_tx.clone();
        thread::spawn(move || {
            let (tx, rx) = mpsc::channel();
            tasks::run_task(
                task,
                hw,
                engine,
                log_dir,
                Arc::new(AtomicBool::new(false)),
                Arc::new(AtomicBool::new(false)),
                tx,
            );
            let mut result: Result<PathBuf, String> = Err("试转未完成".into());
            while let Ok(ev) = rx.recv_timeout(Duration::from_secs(180)) {
                if let TaskEvent::Finished { finish, .. } = ev {
                    result = if finish.state == TaskState::Done {
                        Ok(finish.dst)
                    } else if finish.error.is_empty() {
                        Err("试转失败（请检查转换设置）".into())
                    } else {
                        Err(finish.error)
                    };
                    break;
                }
            }
            let _ = ptx.send(result);
        });
        st.preview_busy = true;
        st.preview_ok = true;
        st.preview_status = "正在试转 3 秒预览…".into();
        st.preview_path = None;
    }

    pub(crate) fn request_delete(&mut self) {
        let uids = self.selected_uids();
        if uids.is_empty() {
            self.set_status("请先选中要删除的任务", false);
            return;
        }
        let busy = self
            .tasks
            .iter()
            .any(|t| uids.contains(&t.uid) && t.state.is_busy());
        if busy {
            self.confirm = Some(ConfirmState {
                action: ConfirmAction::DeleteSelected,
                title: "删除任务".into(),
                body: "选中的任务中有正在转换的，删除会中止它并清理未完成文件，确定删除吗？".into(),
            });
        } else {
            self.do_delete_selected();
        }
    }

    pub(crate) fn do_delete_selected(&mut self) {
        let uids = self.selected_uids();
        if uids.is_empty() {
            return;
        }
        for uid in &uids {
            if let Some(flag) = self.cancel_flags.get(uid) {
                flag.store(true, Ordering::Relaxed);
            }
            if let Some(flag) = self.pause_flags.get(uid) {
                flag.store(false, Ordering::Relaxed);
            }
            self.preflight.remove(uid);
            self.pause_flags.remove(uid);
        }
        self.tasks.retain(|t| !uids.contains(&t.uid));
        self.selected.clear();
        self.queue_dirty = true;
        if self.tasks.is_empty() {
            self.dispatch_active = false;
            self.batch_active = false;
        }
        self.set_status(format!("已删除 {} 个任务", uids.len()), false);
    }

    pub(crate) fn request_clear(&mut self) {
        if self.tasks.is_empty() {
            self.set_status("任务列表已经是空的", false);
            return;
        }
        let (_, _, busy, _, _, _, _) = self.counts();
        let extra = if busy > 0 {
            "正在转换的任务会被中止，未完成的文件会被丢弃。"
        } else {
            ""
        };
        self.confirm = Some(ConfirmState {
            action: ConfirmAction::ClearAll,
            title: "清空任务列表".into(),
            body: format!("确定清空全部 {} 个任务吗？{extra}", self.tasks.len()),
        });
    }

    pub(crate) fn do_clear_all(&mut self) {
        for flag in self.cancel_flags.values() {
            flag.store(true, Ordering::Relaxed);
        }
        for flag in self.pause_flags.values() {
            flag.store(false, Ordering::Relaxed);
        }
        self.pause_flags.clear();
        self.preflight.clear();
        let n = self.tasks.len();
        self.tasks.clear();
        self.selected.clear();
        self.dispatch_active = false;
        self.batch_active = false;
        self.queue_dirty = true;
        self.set_status(format!("已清空 {n} 个任务"), false);
    }

    pub(crate) fn apply_confirm(&mut self, ctx: &egui::Context, action: ConfirmAction) {
        match action {
            ConfirmAction::StopAll => {
                self.dispatch_active = false;
                for flag in self.cancel_flags.values() {
                    flag.store(true, Ordering::Relaxed);
                }
                for flag in self.pause_flags.values() {
                    flag.store(false, Ordering::Relaxed);
                }
                self.set_status("正在停止运行中的任务…", false);
            }
            ConfirmAction::StartAnyway => {
                let wait = self.tasks.iter().filter(|t| t.state == TaskState::Wait).count();
                if wait > 0 {
                    self.dispatch_active = true;
                    self.batch_active = true;
                    self.set_status(format!("已忽略预检提示，开始转换 {wait} 个任务"), false);
                }
            }
            ConfirmAction::DeleteSelected => self.do_delete_selected(),
            ConfirmAction::ClearAll => self.do_clear_all(),
            ConfirmAction::Exit => {
                for flag in self.cancel_flags.values() {
                    flag.store(true, Ordering::Relaxed);
                }
                for flag in self.pause_flags.values() {
                    flag.store(false, Ordering::Relaxed);
                }
                self.persist_queue();
                self.allow_close = true;
                self.save_config_with_size(self.last_window_size);
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            ConfirmAction::FactoryReset => {
                let mut cfg = AppConfig::with_paths(&self.paths);
                cfg.ffmpeg = String::new();
                self.config = cfg;
                let _ = self.config.save(&self.paths);
                self.video_opts = self.config.defaults.video.clone();
                self.audio_fmt = self.config.audio_fmt.clone();
                self.image_fmt = self.config.image_fmt.clone();
                self.resolve_engine_from_config();
                self.spawn_hw_probe();
                self.recompute_outputs();
                self.queue_dirty = true;
                self.settings = None;
                self.set_status("已恢复出厂设置", false);
            }
        }
    }

    pub(crate) fn poll_messages(&mut self) {
        while let Ok(res) = self.hw_rx.try_recv() {
            self.hw_probing = false;
            match res {
                Ok(caps) => {
                    self.hw_error.clear();
                    self.hw_caps = caps;
                }
                Err(e) => {
                    self.hw_error = e;
                }
            }
        }
        while let Ok(ev) = self.task_rx.try_recv() {
            match ev {
                TaskEvent::Log { uid, line } => {
                    if let Some(t) = self.tasks.iter_mut().find(|t| t.uid == uid) {
                        t.push_log(line);
                    }
                }
                TaskEvent::Progress { uid, update } => {
                    if let Some(t) = self.tasks.iter_mut().find(|t| t.uid == uid) {
                        if t.state == TaskState::Running || t.state == TaskState::Probing {
                            t.percent = update.percent;
                            t.out_time = update.out_time;
                            t.speed = update.speed;
                            t.fps = update.fps;
                            t.eta = update.eta;
                            t.out_size = update.out_size;
                        }
                    }
                }
                TaskEvent::Finished { uid, finish } => {
                    self.apply_finish(uid, finish);
                    self.cancel_flags.remove(&uid);
                    self.pause_flags.remove(&uid);
                    self.preflight.remove(&uid);
                    self.queue_dirty = true;
                }
            }
        }
        if self.options.is_some() {
            while let Ok(res) = self.preview_rx.try_recv() {
                if let Some(st) = self.options.as_mut() {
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
            }
        }
    }

    fn apply_finish(&mut self, uid: u64, finish: FinishInfo) {
        if let Some(t) = self.tasks.iter_mut().find(|t| t.uid == uid) {
            t.state = finish.state;
            t.paused = false;
            t.error = finish.error;
            if !finish.encoder_note.is_empty() {
                t.encoder_note = finish.encoder_note;
            }
            t.out_size = finish.out_size;
            t.dst = finish.dst;
            t.finished_at = Some(now_ts());
            t.speed.clear();
            t.eta = None;
            match finish.state {
                TaskState::Done => {
                    t.percent = 100.0;
                }
                TaskState::Canceled => {
                    t.percent = t.percent.min(99.0);
                }
                TaskState::Skipped => {
                    t.percent = 0.0;
                }
                _ => {}
            }
        }
    }

    pub(crate) fn scheduler_tick(&mut self) {
        if !self.dispatch_active {
            return;
        }
        if self.engine.is_none() || self.hw_probing {
            return;
        }
        let maxp = self.config.max_parallel.clamp(1, 8);
        loop {
            let busy = self.tasks.iter().filter(|t| t.state.is_busy()).count();
            if busy >= maxp {
                break;
            }
            let Some(idx) = self.tasks.iter().position(|t| t.state == TaskState::Wait) else { break };
            let Some(engine) = self.engine.clone() else { break };
            let mut task = self.tasks[idx].clone();
            task.state = TaskState::Running;
            task.started_at = Some(now_ts());
            task.finished_at = None;
            self.tasks[idx] = task.clone();
            let cancel = Arc::new(AtomicBool::new(false));
            let paused = Arc::new(AtomicBool::new(false));
            self.cancel_flags.insert(task.uid, cancel.clone());
            self.pause_flags.insert(task.uid, paused.clone());
            let log_dir = self.paths.log_dir.clone();
            let tx = self.task_tx.clone();
            let hw = self.hw_caps.clone();
            self.batch_active = true;
            thread::spawn(move || {
                tasks::run_task(task, hw, engine, log_dir, cancel, paused, tx);
            });
        }
        let any_active = self.tasks.iter().any(|t| t.state.is_busy() || t.state == TaskState::Wait);
        if !any_active {
            self.dispatch_active = false;
            if self.batch_active {
                self.batch_active = false;
                self.on_batch_finished();
            }
        }
    }

    fn on_batch_finished(&mut self) {
        let (_, _, _, done, failed, canceled, skipped) = self.counts();
        if done + failed + canceled + skipped > 0 {
            let mut parts: Vec<String> = Vec::new();
            parts.push(format!("成功 {done} 个"));
            if skipped > 0 {
                parts.push(format!("跳过 {skipped} 个"));
            }
            if failed > 0 {
                parts.push(format!("失败 {failed} 个"));
            }
            if canceled > 0 {
                parts.push(format!("取消 {canceled} 个"));
            }
            let summary = format!("处理完成：{}", parts.join("，"));
            self.set_status(summary, failed > 0);
        }
        let out_dir = self.config.output_path(&self.paths);
        let should_open = done > 0 && (self.config.auto_open || self.config.after_action == "open_dir");
        if should_open {
            let _ = std::fs::create_dir_all(&out_dir);
            open_in_explorer(&out_dir);
        }
        if self.config.after_action == "shutdown" && done > 0 && failed == 0 {
            #[cfg(windows)]
            {
                let mut cmd = std::process::Command::new("shutdown");
                crate::engine::configure_hidden(&mut cmd);
                match cmd.args(["/s", "/t", "60"]).spawn() {
                    Ok(_) => self.status.push_str("；系统将在 60 秒后关机（shutdown /a 可取消）"),
                    Err(e) => self.status.push_str(&format!("；关机命令启动失败：{e}")),
                }
            }
            #[cfg(not(windows))]
            {
                self.status.push_str("；当前平台不支持自动关机");
            }
        }
    }

    pub(crate) fn save_config_with_size(&mut self, size: [f32; 2]) {
        self.config.window_size = [size[0].clamp(900.0, 3840.0), size[1].clamp(560.0, 2160.0)];
        self.config.window_pos = self.last_window_pos;
        let _ = self.config.save(&self.paths);
    }

    /// 首次显示后检查保存的窗口位置是否仍在某块可用显示器内；若副屏断开或窗口超出屏幕，
    /// 自动夹回/缩放到可见显示器。只检查一次，之后完全交给用户拖动和系统管理。
    fn restore_window_position(&mut self, ctx: &egui::Context, frame: &eframe::Frame) {
        if self.window_pos_checked {
            return;
        }
        let Some(win) = frame.winit_window() else { return };
        let Some(rect) = ctx.input(|i| i.viewport().outer_rect.or(i.viewport().inner_rect)) else {
            return;
        };
        let monitors: Vec<_> = win.available_monitors().collect();
        if monitors.is_empty() {
            return;
        }
        let ppp = ctx.pixels_per_point().max(0.1);
        let mon_rects: Vec<[f32; 4]> = monitors
            .iter()
            .map(|m| {
                let p = m.position();
                let s = m.size();
                [
                    p.x as f32 / ppp,
                    p.y as f32 / ppp,
                    s.width as f32 / ppp,
                    s.height as f32 / ppp,
                ]
            })
            .collect();
        let cur = [rect.min.x, rect.min.y, rect.width(), rect.height()];
        if let Some(next) = crate::config::normalize_window_rect(cur, &mon_rects) {
            ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(egui::pos2(next[0], next[1])));
            if (next[2] - cur[2]).abs() >= 0.5 || (next[3] - cur[3]).abs() >= 0.5 {
                ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(egui::vec2(next[2], next[3])));
                self.last_window_size = [next[2], next[3]];
            }
            self.last_window_pos = Some([next[0], next[1]]);
            ctx.request_repaint();
        }
        self.window_pos_checked = true;
    }

    pub(crate) fn open_output_dir(&mut self) {
        let dir = self.config.output_path(&self.paths);
        let _ = std::fs::create_dir_all(&dir);
        open_in_explorer(&dir);
    }

    /// 左下角「输出目录」卡片里的「更改…」：选新目录 → 立刻写进配置并重算等待中任务的输出路径。
    pub(crate) fn change_output_dir(&mut self) {
        let cur = self.config.output_path(&self.paths);
        let Some(dir) = rfd::FileDialog::new()
            .set_title("选择输出目录")
            .set_directory(&cur)
            .pick_folder()
        else {
            return;
        };
        let _ = std::fs::create_dir_all(&dir);
        self.config.output_dir = dir.to_string_lossy().to_string();
        if let Some(s) = self.settings.as_mut() {
            s.cfg.output_dir = self.config.output_dir.clone();
        }
        match self.config.save(&self.paths) {
            Ok(()) => self.set_status(format!("输出目录已改为：{}", dir.to_string_lossy()), false),
            Err(e) => self.set_status(e, true),
        }
        self.recompute_outputs();
    }

    pub(crate) fn open_log_dir(&mut self) {
        let _ = std::fs::create_dir_all(&self.paths.log_dir);
        open_in_explorer(&self.paths.log_dir);
    }

    fn handle_close(&mut self, ctx: &egui::Context) {
        let close_requested = ctx.input(|i| i.viewport().close_requested());
        if !close_requested {
            return;
        }
        if self.allow_close {
            self.save_config_with_size(self.last_window_size);
            return;
        }
        let busy = self.tasks.iter().filter(|t| t.state.is_busy()).count();
        if busy > 0 {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            if self.confirm.is_none() {
                self.confirm = Some(ConfirmState {
                    action: ConfirmAction::Exit,
                    title: "退出确认".into(),
                    body: format!("还有 {busy} 个任务正在转换，退出会中止任务并清理未完成文件，确定退出吗？"),
                });
            }
        } else {
            self.save_config_with_size(self.last_window_size);
            if self.queue_dirty {
                self.persist_queue();
            }
        }
    }

    fn set_up_drop(&mut self, ctx: &egui::Context) {
        let dropped = ctx.input(|i| i.raw.dropped_files.clone());
        if dropped.is_empty() {
            return;
        }
        // 压缩 / 解压弹窗打开时，拖入的文件由弹窗接管，不加入转换队列
        if self.archive.is_open() {
            return;
        }
        let mut paths = Vec::new();
        for f in dropped {
            let p = f.path();
            if !p.as_os_str().is_empty() {
                paths.push(p.to_path_buf());
            }
        }
        if !paths.is_empty() {
            self.add_paths(&paths, None, None);
            ctx.request_repaint();
        }
    }
}

fn same_path(a: &Path, b: &Path) -> bool {
    if a == b {
        return true;
    }
    #[cfg(windows)]
    {
        let sa = a.to_string_lossy().to_lowercase();
        let sb = b.to_string_lossy().to_lowercase();
        if sa == sb {
            return true;
        }
    }
    match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(x), Ok(y)) => x == y,
        _ => false,
    }
}

impl eframe::App for FormatFactoryApp {
    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
                let vp = ctx.input(|i| i.viewport().clone());
        let maximized = vp.maximized.unwrap_or(false);
        let minimized = vp.minimized.unwrap_or(false);
        let fullscreen = vp.fullscreen.unwrap_or(false);
        // 最大化/最小化/全屏时不要把整屏尺寸或离屏坐标记成普通窗口状态，
        // 否则下次启动会按最大化尺寸或错误位置开窗。
        if !maximized && !minimized && !fullscreen {
            let size = ctx.content_rect().size();
            self.last_window_size = [size.x, size.y];
            if let Some(rect) = vp.outer_rect.or(vp.inner_rect) {
                if rect.min.x.is_finite() && rect.min.y.is_finite() {
                    self.last_window_pos = Some([rect.min.x, rect.min.y]);
                }
            }
        }
        self.restore_window_position(&ctx, frame);
        self.handle_close(&ctx);
        self.poll_messages();
        self.scheduler_tick();
        self.set_up_drop(&ctx);

        ui::draw_main(self, ui);
        dialogs::draw_modals(self, &ctx);

        let (_, wait, busy, _, _, _, _) = self.counts();
        if self.queue_dirty {
            self.persist_queue();
        }
        if busy > 0 || (wait > 0 && self.dispatch_active) || self.hw_probing {
            // 转换中保持约 30fps，让运行脉冲与进度条平滑过渡
            ctx.request_repaint_after(Duration::from_millis(33));
        } else {
            ctx.request_repaint_after(Duration::from_millis(450));
        }
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        for flag in self.cancel_flags.values() {
            flag.store(true, Ordering::Relaxed);
        }
        for flag in self.pause_flags.values() {
            flag.store(false, Ordering::Relaxed);
        }
        self.persist_queue();
        self.save_config_with_size(self.last_window_size);
    }
}

impl Drop for FormatFactoryApp {
    fn drop(&mut self) {
        for flag in self.cancel_flags.values() {
            flag.store(true, Ordering::Relaxed);
        }
    }
}

pub fn ensure_startup_dirs(paths: &AppPaths) {
    ensure_dirs(paths);
}
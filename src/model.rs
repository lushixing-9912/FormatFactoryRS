//! 数据模型、格式预设与任务结构（尽量与原版字节码中的 presets.pyc 保持一致）。

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Mode {
    Video,
    Audio,
    Image,
    Subtitle,
}

impl Mode {
    pub fn as_str(self) -> &'static str {
        match self {
            Mode::Video => "video",
            Mode::Audio => "audio",
            Mode::Image => "image",
            Mode::Subtitle => "subtitle",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Mode::Video => "视频",
            Mode::Audio => "音频",
            Mode::Image => "图片",
            Mode::Subtitle => "字幕",
        }
    }

    pub fn from_str(s: &str) -> Mode {
        match s {
            "audio" => Mode::Audio,
            "image" => Mode::Image,
            "subtitle" => Mode::Subtitle,
            _ => Mode::Video,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct EncodeOptions {
    pub container: String,
    pub video_encoder: String,
    pub quality: String,
    pub prefer_hw: bool,
    pub force_family: String,
    pub scale_mode: String,
    pub width: u32,
    pub height: u32,
    pub fps_mode: String,
    pub fps: f64,
    pub audio_codec: String,
    pub audio_bitrate: String,
    pub audio_mode: String,
    pub audio_index: usize,
    pub subtitle_mode: String,
    pub subtitle_index: usize,
    pub start_time: f64,
    pub duration: f64,
    pub strip_metadata: bool,
    // ── 画面处理（视频） ──
    pub speed: f64,
    pub rotate: String,
    pub flip: String,
    pub crop_w: u32,
    pub crop_h: u32,
    pub crop_x: u32,
    pub crop_y: u32,
    pub hdr_to_sdr: bool,
    // ── 音频处理（视频/音频） ──
    pub volume_mode: String,
    pub volume_db: f64,
    pub audio_fade_in: f64,
    pub audio_fade_out: f64,
    pub audio_lossless: bool,
    pub audio_all_tracks: bool,
    // ── 字幕样式（烧录） ──
    pub sub_font_name: String,
    pub sub_font_size: u32,
    pub sub_align: String,
    pub sub_outline: f64,
    pub sub_shadow: f64,
    pub sub_margin_v: u32,
    pub sub_delay_ms: i64,
    // ── 图片处理 ──
    pub image_width: u32,
    pub image_height: u32,
    pub image_rotate: String,
    pub image_flip: String,
    pub image_quality: u32,
    pub image_thumb: bool,
}

impl Default for EncodeOptions {
    fn default() -> Self {
        Self {
            container: "mp4".into(),
            video_encoder: "h264".into(),
            quality: "medium".into(),
            prefer_hw: true,
            force_family: String::new(),
            scale_mode: "keep".into(),
            width: 0,
            height: 0,
            fps_mode: "keep".into(),
            fps: 0.0,
            audio_codec: "aac".into(),
            audio_bitrate: "128k".into(),
            audio_mode: "encode".into(),
            audio_index: 0,
            subtitle_mode: "none".into(),
            subtitle_index: 0,
            start_time: 0.0,
            duration: 0.0,
            strip_metadata: false,
            speed: 1.0,
            rotate: "none".into(),
            flip: "none".into(),
            crop_w: 0,
            crop_h: 0,
            crop_x: 0,
            crop_y: 0,
            hdr_to_sdr: false,
            volume_mode: "keep".into(),
            volume_db: 3.0,
            audio_fade_in: 0.0,
            audio_fade_out: 0.0,
            audio_lossless: false,
            audio_all_tracks: false,
            sub_font_name: "Microsoft YaHei".into(),
            sub_font_size: 22,
            sub_align: "bottom".into(),
            sub_outline: 1.5,
            sub_shadow: 0.5,
            sub_margin_v: 20,
            sub_delay_ms: 0,
            image_width: 0,
            image_height: 0,
            image_rotate: "none".into(),
            image_flip: "none".into(),
            image_quality: 0,
            image_thumb: false,
        }
    }
}

#[derive(Clone, Debug)]
pub struct QualityLevel {
    pub key: &'static str,
    pub name: &'static str,
    pub crf: u32,
    pub cq: u32,
    pub preset_cpu: &'static str,
    pub preset_hw: &'static str,
    pub bitrate_mode: &'static str,
    pub bitrate_kbps: u32,
    pub audio_bitrate: &'static str,
}

pub const QUALITY_LEVELS: &[QualityLevel] = &[
    QualityLevel { key: "low", name: "低 (体积小)", crf: 28, cq: 30, preset_cpu: "veryfast", preset_hw: "p1", bitrate_mode: "quality", bitrate_kbps: 0, audio_bitrate: "96k" },
    QualityLevel { key: "medium", name: "中 (推荐)", crf: 23, cq: 25, preset_cpu: "medium", preset_hw: "p4", bitrate_mode: "quality", bitrate_kbps: 0, audio_bitrate: "128k" },
    QualityLevel { key: "high", name: "高 (画质优先)", crf: 18, cq: 21, preset_cpu: "slow", preset_hw: "p6", bitrate_mode: "quality", bitrate_kbps: 0, audio_bitrate: "192k" },
    QualityLevel { key: "best", name: "最高 (接近无损)", crf: 14, cq: 16, preset_cpu: "slower", preset_hw: "p7", bitrate_mode: "quality", bitrate_kbps: 0, audio_bitrate: "256k" },
];

#[derive(Clone, Debug)]
pub struct EncoderSpec {
    pub key: &'static str,
    pub label: &'static str,
    pub cpu_name: &'static str,
    pub family: &'static str,
    pub max_bits: u8,
}

pub const VIDEO_ENCODERS: &[EncoderSpec] = &[
    EncoderSpec { key: "h264", label: "H.264 (AVC) — 兼容性最好", cpu_name: "libx264", family: "nvenc", max_bits: 8 },
    EncoderSpec { key: "h265", label: "H.265 (HEVC) — 体积小一半", cpu_name: "libx265", family: "nvenc", max_bits: 10 },
    EncoderSpec { key: "av1", label: "AV1 — 体积最小（新设备）", cpu_name: "libsvtav1", family: "nvenc", max_bits: 10 },
    EncoderSpec { key: "gif", label: "GIF — 调色板优化动图", cpu_name: "gif", family: "cpu", max_bits: 8 },
];

#[derive(Clone, Debug)]
pub struct Container {
    pub key: &'static str,
    pub label: &'static str,
    pub ext: &'static str,
    pub v_encoders: &'static [&'static str],
    pub extra_args: &'static [&'static str],
}

pub const CONTAINERS: &[Container] = &[
    Container { key: "mp4", label: "MP4", ext: ".mp4", v_encoders: &["h264", "h265", "av1"], extra_args: &["-movflags", "+faststart"] },
    Container { key: "mkv", label: "MKV", ext: ".mkv", v_encoders: &["h264", "h265", "av1"], extra_args: &[] },
    Container { key: "mov", label: "MOV", ext: ".mov", v_encoders: &["h264", "h265"], extra_args: &[] },
    Container { key: "avi", label: "AVI", ext: ".avi", v_encoders: &["h264"], extra_args: &[] },
    Container { key: "webm", label: "WebM", ext: ".webm", v_encoders: &["av1"], extra_args: &[] },
    Container { key: "flv", label: "FLV", ext: ".flv", v_encoders: &["h264"], extra_args: &[] },
    Container { key: "gif", label: "GIF 动图", ext: ".gif", v_encoders: &["gif"], extra_args: &[] },
];

#[derive(Clone, Debug)]
pub struct AudioFormat {
    pub key: &'static str,
    pub label: &'static str,
    pub ext: &'static str,
    pub codec: &'static str,
    pub default_bitrate: &'static str,
    pub extra_args: &'static [&'static str],
}

pub const AUDIO_FORMATS: &[AudioFormat] = &[
    AudioFormat { key: "mp3", label: "MP3", ext: ".mp3", codec: "libmp3lame", default_bitrate: "128k", extra_args: &[] },
    AudioFormat { key: "aac", label: "AAC", ext: ".m4a", codec: "aac", default_bitrate: "128k", extra_args: &[] },
    AudioFormat { key: "flac", label: "FLAC（无损）", ext: ".flac", codec: "flac", default_bitrate: "", extra_args: &[] },
    AudioFormat { key: "wav", label: "WAV（无损）", ext: ".wav", codec: "pcm_s16le", default_bitrate: "", extra_args: &[] },
    AudioFormat { key: "ogg", label: "OGG", ext: ".ogg", codec: "libvorbis", default_bitrate: "128k", extra_args: &[] },
    AudioFormat { key: "wma", label: "WMA", ext: ".wma", codec: "wmav2", default_bitrate: "128k", extra_args: &[] },
];

#[derive(Clone, Debug)]
pub struct ImageFormat {
    pub key: &'static str,
    pub label: &'static str,
    pub ext: &'static str,
    pub extra_args: &'static [&'static str],
    pub quality_arg: Option<&'static str>,
    pub default_quality: u32,
}

pub const IMAGE_FORMATS: &[ImageFormat] = &[
    ImageFormat { key: "jpg", label: "JPG", ext: ".jpg", extra_args: &[], quality_arg: Some("-q:v"), default_quality: 2 },
    ImageFormat { key: "png", label: "PNG", ext: ".png", extra_args: &["-compression_level", "6"], quality_arg: None, default_quality: 90 },
    ImageFormat { key: "webp", label: "WebP", ext: ".webp", extra_args: &[], quality_arg: Some("-q:v"), default_quality: 85 },
    ImageFormat { key: "bmp", label: "BMP", ext: ".bmp", extra_args: &[], quality_arg: None, default_quality: 90 },
    ImageFormat { key: "tiff", label: "TIFF", ext: ".tiff", extra_args: &[], quality_arg: None, default_quality: 90 },
];

pub fn quality_by_key(key: &str) -> &'static QualityLevel {
    QUALITY_LEVELS.iter().find(|q| q.key == key).unwrap_or(&QUALITY_LEVELS[1])
}

pub fn encoder_by_key(key: &str) -> &'static EncoderSpec {
    VIDEO_ENCODERS.iter().find(|e| e.key == key).unwrap_or(&VIDEO_ENCODERS[0])
}

pub fn container_by_key(key: &str) -> &'static Container {
    CONTAINERS.iter().find(|c| c.key == key).unwrap_or(&CONTAINERS[0])
}

pub fn audio_by_key(key: &str) -> &'static AudioFormat {
    AUDIO_FORMATS.iter().find(|a| a.key == key).unwrap_or(&AUDIO_FORMATS[0])
}

pub fn image_by_key(key: &str) -> &'static ImageFormat {
    IMAGE_FORMATS.iter().find(|f| f.key == key).unwrap_or(&IMAGE_FORMATS[0])
}

pub fn hw_encoder_name(enc_key: &str, family: &str) -> Option<&'static str> {
    match (enc_key, family) {
        ("h264", "nvenc") => Some("h264_nvenc"),
        ("h264", "amf") => Some("h264_amf"),
        ("h264", "qsv") => Some("h264_qsv"),
        ("h264", "mf") => Some("h264_mf"),
        ("h264", "cpu") => Some("libx264"),
        ("h265", "nvenc") => Some("hevc_nvenc"),
        ("265", "nvenc") => Some("hevc_nvenc"),
        ("h265", "amf") => Some("hevc_amf"),
        ("h265", "qsv") => Some("hevc_qsv"),
        ("h265", "mf") => Some("hevc_mf"),
        ("h265", "cpu") => Some("libx265"),
        ("av1", "nvenc") => Some("av1_nvenc"),
        ("av1", "amf") => Some("av1_amf"),
        ("av1", "qsv") => Some("av1_qsv"),
        ("av1", "cpu") => Some("libsvtav1"),
        _ => None,
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct HwCaps {
    pub nvenc: Vec<String>,
    pub amf: Vec<String>,
    pub qsv: Vec<String>,
    pub mf: Vec<String>,
}

impl HwCaps {
    pub fn get(&self, family: &str) -> &[String] {
        match family {
            "nvenc" => &self.nvenc,
            "amf" => &self.amf,
            "qsv" => &self.qsv,
            "mf" => &self.mf,
            _ => &[],
        }
    }

    pub fn total(&self) -> usize {
        self.nvenc.len() + self.amf.len() + self.qsv.len() + self.mf.len()
    }

    pub fn summary(&self) -> String {
        let mut parts = Vec::new();
        for (fam, list) in [("NVENC", &self.nvenc), ("AMF", &self.amf), ("QSV", &self.qsv), ("MF", &self.mf)] {
            if list.is_empty() {
                continue;
            }
            let names: Vec<&str> = list
                .iter()
                .map(|s| {
                    s.strip_suffix("_nvenc")
                        .or_else(|| s.strip_suffix("_amf"))
                        .or_else(|| s.strip_suffix("_qsv"))
                        .or_else(|| s.strip_suffix("_mf"))
                        .unwrap_or(s.as_str())
                })
                .collect();
            parts.push(format!("{fam}: {}", names.join(", ")));
        }
        if parts.is_empty() {
            "无（将用 CPU）".into()
        } else {
            parts.join(" ｜ ")
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct StreamInfo {
    pub index: usize,
    pub kind: String,
    pub codec: String,
    pub pix_fmt: String,
    pub width: u32,
    pub height: u32,
    pub fps: f64,
    pub bits: u8,
    pub language: String,
    pub title: String,
    pub channels: u32,
    pub bit_rate: u64,
    pub profile: String,
    pub sample_rate: u32,
    pub color_space: String,
    pub color_transfer: String,
    pub color_primaries: String,
}

impl StreamInfo {
    /// HDR 判定：PQ / HLG 传输特性，或 BT.2020 原色配合高bit位深。
    pub fn is_hdr(&self) -> bool {
        let tr = self.color_transfer.to_ascii_lowercase();
        let pr = self.color_primaries.to_ascii_lowercase();
        tr.contains("smpte2084")
            || tr.contains("arib-std-b67")
            || tr.contains("smpte428")
            || (pr.contains("bt2020") && self.bits >= 10)
    }
}

#[derive(Clone, Debug, Default)]
pub struct MediaInfo {
    pub path: String,
    pub duration: f64,
    pub size: u64,
    pub format_name: String,
    pub bit_rate: u64,
    pub streams: Vec<StreamInfo>,
}

impl MediaInfo {
    pub fn is_hdr(&self) -> bool {
        self.main_video().map(|v| v.is_hdr()).unwrap_or(false)
    }
    pub fn href_note(&self) -> String {
        match self.main_video() {
            Some(v) if v.is_hdr() => format!(
                "HDR（{}/{}/{}）",
                if v.color_transfer.is_empty() { "?" } else { &v.color_transfer },
                if v.color_primaries.is_empty() { "?" } else { &v.color_primaries },
                if v.color_space.is_empty() { "?" } else { &v.color_space }
            ),
            _ => String::new(),
        }
    }
    pub fn videos(&self) -> Vec<&StreamInfo> {
        self.streams.iter().filter(|s| s.kind == "video").collect()
    }
    pub fn audios(&self) -> Vec<&StreamInfo> {
        self.streams.iter().filter(|s| s.kind == "audio").collect()
    }
    pub fn subtitles(&self) -> Vec<&StreamInfo> {
        self.streams.iter().filter(|s| s.kind == "subtitle").collect()
    }
    pub fn main_video(&self) -> Option<&StreamInfo> {
        self.streams.iter().find(|s| s.kind == "video")
    }
    pub fn main_audio(&self) -> Option<&StreamInfo> {
        self.streams.iter().find(|s| s.kind == "audio")
    }
    pub fn source_bits(&self) -> u8 {
        self.main_video().map(|v| if v.bits == 0 { 8 } else { v.bits }).unwrap_or(8)
    }
}

pub fn describe_track(stream: &StreamInfo, ordinal: usize) -> String {
    let codec = stream.codec.to_ascii_uppercase();
    let mut details: Vec<String> = Vec::new();
    if !stream.title.is_empty() {
        details.push(stream.title.clone());
    } else if !stream.language.is_empty() {
        details.push(stream.language.clone());
    }
    if stream.kind == "audio" && stream.channels > 0 {
        details.push(format!("{}ch", stream.channels));
    }
    if details.is_empty() {
        format!("#{ordinal}  {codec}")
    } else {
        format!("#{ordinal}  {codec}  {}", details.join(" "))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum TaskState {
    Wait,
    Probing,
    Running,
    Paused,
    Done,
    Failed,
    Canceled,
    Skipped,
}

impl TaskState {
    pub fn label(self) -> &'static str {
        match self {
            TaskState::Wait => "等待中",
            TaskState::Probing => "分析中",
            TaskState::Running => "转换中",
            TaskState::Paused => "已暂停",
            TaskState::Done => "已完成",
            TaskState::Failed => "失败",
            TaskState::Canceled => "已取消",
            TaskState::Skipped => "已跳过",
        }
    }
    pub fn is_busy(self) -> bool {
        matches!(self, TaskState::Probing | TaskState::Running)
    }
    pub fn is_finished(self) -> bool {
        matches!(self, TaskState::Done | TaskState::Failed | TaskState::Canceled | TaskState::Skipped)
    }
}

#[derive(Clone, Debug)]
pub struct Task {
    pub uid: u64,
    pub src: PathBuf,
    pub src_root: Option<PathBuf>,
    pub dst: PathBuf,
    pub mode: Mode,
    pub options: EncodeOptions,
    pub audio_fmt: String,
    pub image_fmt: String,
    pub conflict: String,
    pub paused: bool,
    pub state: TaskState,
    pub percent: f32,
    pub speed: String,
    pub fps: f32,
    pub eta: Option<f64>,
    pub out_time: f64,
    pub total_duration: f64,
    pub out_size: u64,
    pub source_bits: u8,
    pub media: Option<MediaInfo>,
    pub encoder_note: String,
    pub error: String,
    pub log: Vec<String>,
    pub started_at: Option<f64>,
    pub finished_at: Option<f64>,
}

impl Task {
    pub fn name(&self) -> String {
        self.src.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| self.src.to_string_lossy().to_string())
    }
    pub fn out_name(&self) -> String {
        self.dst.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default()
    }
    pub fn elapsed(&self) -> f64 {
        match (self.started_at, self.finished_at) {
            (Some(s), Some(e)) => (e - s).max(0.0),
            (Some(s), None) => (now_ts() - s).max(0.0),
            _ => 0.0,
        }
    }
    pub fn reset_progress(&mut self) {
        self.percent = 0.0;
        self.speed.clear();
        self.fps = 0.0;
        self.eta = None;
        self.out_time = 0.0;
        self.out_size = 0;
        self.error.clear();
        self.encoder_note.clear();
        self.started_at = None;
        self.finished_at = None;
        self.paused = false;
    }
    pub fn push_log(&mut self, line: String) {
        if self.log.len() >= 3000 {
            let drop_n = self.log.len() - 2500;
            self.log.drain(0..drop_n);
        }
        self.log.push(line);
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Preset {
    pub name: String,
    pub mode: Mode,
    pub options: EncodeOptions,
    pub audio_fmt: String,
    pub image_fmt: String,
}

impl Default for Preset {
    fn default() -> Self {
        Self {
            name: String::new(),
            mode: Mode::Video,
            options: EncodeOptions::default(),
            audio_fmt: "mp3".into(),
            image_fmt: "jpg".into(),
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct PreflightReport {
    pub blocking: Vec<String>,
    pub warnings: Vec<String>,
    pub est_size: Option<u64>,
    pub est_note: String,
}

impl PreflightReport {
    pub fn is_ok(&self) -> bool {
        self.blocking.is_empty()
    }
    pub fn has_issues(&self) -> bool {
        !self.blocking.is_empty() || !self.warnings.is_empty()
    }
}

pub fn now_ts() -> f64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0)
}
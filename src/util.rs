//! 通用小工具：大小/时间格式化、文件分类与输出路径规划。

use crate::model::*;
use std::path::{Path, PathBuf};

pub fn fmt_size(bytes: u64) -> String {
    if bytes == 0 {
        return "-".into();
    }
    let b = bytes as f64;
    let units = ["B", "KB", "MB", "GB", "TB"];
    let mut v = b;
    let mut idx = 0;
    while v >= 1024.0 && idx < units.len() - 1 {
        v /= 1024.0;
        idx += 1;
    }
    if idx == 0 {
        format!("{} {}", bytes, units[0])
    } else {
        format!("{:.1} {}", v, units[idx])
    }
}

pub fn fmt_secs(sec: f64) -> String {
    if !sec.is_finite() || sec < 0.0 {
        return "--:--".into();
    }
    let s = sec.round() as u64;
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, (s / 60) % 60, s % 60)
    } else {
        format!("{:02}:{:02}", s / 60, s % 60)
    }
}

pub fn ext_lower(path: &Path) -> String {
    path.extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default()
}

pub const VIDEO_EXTS: &[&str] = &["mp4", "mkv", "mov", "avi", "flv", "webm", "ts", "m4v", "mpg", "mpeg", "wmv", "3gp"];
pub const AUDIO_EXTS: &[&str] = &["mp3", "flac", "wav", "m4a", "aac", "ogg", "wma", "opus"];
pub const IMAGE_EXTS: &[&str] = &["jpg", "jpeg", "png", "webp", "bmp", "tiff", "tif", "gif"];

pub fn guess_mode(path: &Path) -> Option<Mode> {
    let ext = ext_lower(path);
    if VIDEO_EXTS.contains(&ext.as_str()) {
        Some(Mode::Video)
    } else if AUDIO_EXTS.contains(&ext.as_str()) {
        Some(Mode::Audio)
    } else if IMAGE_EXTS.contains(&ext.as_str()) {
        Some(Mode::Image)
    } else {
        None
    }
}

pub fn extensions_for(mode: Mode) -> &'static [&'static str] {
    match mode {
        Mode::Video => VIDEO_EXTS,
        Mode::Audio => AUDIO_EXTS,
        Mode::Image => IMAGE_EXTS,
        Mode::Subtitle => &["srt", "ass", "ssa", "vtt"],
    }
}

pub fn unique_path(dst: &Path) -> PathBuf {
    if !dst.exists() {
        return dst.to_path_buf();
    }
    let parent = dst.parent().map(|p| p.to_path_buf()).unwrap_or_default();
    let stem = dst.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "output".into());
    let ext = dst.extension().map(|s| s.to_string_lossy().to_string());
    for i in 1..10000 {
        let name = match &ext {
            Some(e) => format!("{stem} ({i}).{e}"),
            None => format!("{stem} ({i})"),
        };
        let cand = parent.join(name);
        if !cand.exists() {
            return cand;
        }
    }
    dst.to_path_buf()
}

pub fn output_ext(mode: Mode, options: &EncodeOptions, audio_fmt: &str, image_fmt: &str) -> &'static str {
    match mode {
        Mode::Video => container_by_key(&options.container).ext,
        Mode::Audio => audio_by_key(audio_fmt).ext,
        Mode::Image => image_by_key(image_fmt).ext,
        Mode::Subtitle => ".srt",
    }
}

fn sanitize_filename(s: &str) -> String {
    let mut out = String::new();
    for ch in s.chars() {
        if matches!(ch, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') || (ch as u32) < 0x20 {
            out.push('_');
        } else {
            out.push(ch);
        }
    }
    let trimmed = out.trim().trim_end_matches(['.', ' ']).to_string();
    if trimmed.is_empty() {
        "output".to_string()
    } else {
        trimmed
    }
}

/// 按命名模板渲染输出文件名主干（不含扩展名）。
/// 可用占位符：{name} {ext} {container} {codec} {resolution} {mode} {date} {time}
pub fn render_stem(
    template: &str,
    src: &Path,
    mode: Mode,
    options: &EncodeOptions,
    audio_fmt: &str,
    image_fmt: &str,
) -> String {
    let name = src.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "output".into());
    let ext = ext_lower(src);
    let container = output_ext(mode, options, audio_fmt, image_fmt).trim_start_matches('.').to_string();
    let codec = match mode {
        Mode::Video => {
            if options.container == "gif" {
                "gif".to_string()
            } else {
                options.video_encoder.clone()
            }
        }
        Mode::Audio => audio_fmt.to_string(),
        Mode::Image => image_fmt.to_string(),
        Mode::Subtitle => "srt".to_string(),
    };
    let resolution = match mode {
        Mode::Video if options.container == "gif" => {
            let w = if options.scale_mode == "custom" && options.width > 0 { options.width } else { 480 };
            format!("{w}w")
        }
        Mode::Video if options.scale_mode == "custom" && options.width > 0 && options.height > 0 => {
            format!("{}x{}", options.width, options.height)
        }
        Mode::Image if options.image_width > 0 => {
            if options.image_height > 0 {
                format!("{}x{}", options.image_width, options.image_height)
            } else {
                format!("{}w", options.image_width)
            }
        }
        Mode::Image if options.image_thumb => "thumb".to_string(),
        _ => "原始".to_string(),
    };
    let now = chrono::Local::now();
    let date_s = now.format("%Y%m%d").to_string();
    let time_s = now.format("%H%M%S").to_string();
    let tpl = if template.trim().is_empty() { "{name}" } else { template.trim() };
    let mut s = tpl.to_string();
    for (k, v) in [
        ("{name}", name.as_str()),
        ("{ext}", ext.as_str()),
        ("{container}", container.as_str()),
        ("{codec}", codec.as_str()),
        ("{resolution}", resolution.as_str()),
        ("{mode}", mode.label()),
        ("{date}", date_s.as_str()),
        ("{time}", time_s.as_str()),
    ] {
        s = s.replace(k, v);
    }
    let mut stem = sanitize_filename(&s);
    if mode == Mode::Image && options.image_thumb && !stem.to_lowercase().ends_with("_thumb") && tpl == "{name}" {
        stem.push_str("_thumb");
    }
    stem
}

fn same_path_ci(a: &Path, b: &Path) -> bool {
    if a == b {
        return true;
    }
    a.to_string_lossy().to_lowercase() == b.to_string_lossy().to_lowercase()
}

/// 带命名模板与重名策略的输出路径规划。
/// conflict: rename（自动编号）/ overwrite（覆盖）/ skip（跳过已存在）/ timestamp（追加时间戳）。
pub fn plan_output_ex(
    src: &Path,
    src_root: Option<&Path>,
    out_dir: &Path,
    keep_structure: bool,
    mode: Mode,
    options: &EncodeOptions,
    audio_fmt: &str,
    image_fmt: &str,
    template: &str,
    conflict: &str,
) -> PathBuf {
    let ext = output_ext(mode, options, audio_fmt, image_fmt);
    let mut stem = render_stem(template, src, mode, options, audio_fmt, image_fmt);
    let mut dir = out_dir.to_path_buf();
    if keep_structure {
        if let Some(root) = src_root {
            if let Ok(rel) = src.strip_prefix(root) {
                if let Some(parent) = rel.parent() {
                    if !parent.as_os_str().is_empty() {
                        dir = out_dir.join(parent);
                    }
                }
            }
        }
    }
    let _ = std::fs::create_dir_all(&dir);
    let mut dst = dir.join(format!("{stem}{ext}"));
    if same_path_ci(&dst, src) {
        stem.push_str("_out");
        dst = dir.join(format!("{stem}{ext}"));
    }
    match conflict {
        "overwrite" | "skip" => dst,
        "timestamp" => {
            if dst.exists() {
                let stamp = chrono::Local::now().format("%Y%m%d_%H%M%S").to_string();
                dst = dir.join(format!("{stem}_{stamp}{ext}"));
                if dst.exists() {
                    dst = unique_path(&dst);
                }
            }
            dst
        }
        _ => unique_path(&dst),
    }
}

pub fn plan_output(
    src: &Path,
    src_root: Option<&Path>,
    out_dir: &Path,
    keep_structure: bool,
    mode: Mode,
    options: &EncodeOptions,
    audio_fmt: &str,
    image_fmt: &str,
) -> PathBuf {
    plan_output_ex(
        src,
        src_root,
        out_dir,
        keep_structure,
        mode,
        options,
        audio_fmt,
        image_fmt,
        "{name}",
        "rename",
    )
}

/// 递归扫描目录里受支持的文件，返回按扩展名判断的模式。
pub fn scan_supported(root: &Path) -> Vec<(PathBuf, Mode)> {
    let mut out = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        let mut entries: Vec<_> = rd.flatten().collect();
        entries.sort_by_key(|e| e.file_name());
        for e in entries {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
            } else if let Some(m) = guess_mode(&p) {
                out.push((p, m));
            }
        }
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

pub fn open_in_explorer(path: &Path) {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        let _ = std::process::Command::new("explorer")
            .arg(path)
            .creation_flags(0x08000000)
            .spawn();
    }
    #[cfg(target_os = "linux")]
    {
        let _ = std::process::Command::new("xdg-open").arg(path).spawn();
    }
    #[cfg(target_os = "macos")]
    {
        let _ = std::process::Command::new("open").arg(path).spawn();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_and_times() {
        assert_eq!(fmt_size(0), "-");
        assert_eq!(fmt_size(1024), "1.0 KB");
        assert_eq!(fmt_size(5 * 1024 * 1024), "5.0 MB");
        assert_eq!(fmt_secs(75.2), "01:15");
        assert_eq!(fmt_secs(3661.0), "1:01:01");
        assert_eq!(fmt_secs(-1.0), "--:--");
    }

    #[test]
    fn ext_guess() {
        assert_eq!(guess_mode(Path::new("a.MKV")), Some(Mode::Video));
        assert_eq!(guess_mode(Path::new("a.flac")), Some(Mode::Audio));
        assert_eq!(guess_mode(Path::new("a.webp")), Some(Mode::Image));
        assert_eq!(guess_mode(Path::new("a.txt")), None);
        assert_eq!(fmt_time_for_test(5.0), "00:00:05.000");
    }

    fn fmt_time_for_test(v: f64) -> String {
        crate::presets::fmt_time(v)
    }
}
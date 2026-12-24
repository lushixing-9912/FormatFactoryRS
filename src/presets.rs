//! ffmpeg 参数生成、预检与预设；逐项对应原版 presets.pyc 的逻辑并扩展常用转换能力。

use crate::model::*;
use crate::util::fmt_size;
use std::path::Path;

#[derive(Clone, Debug, Default)]
pub struct BuildInfo {
    pub encoder: String,
    pub family: String,
    pub is_hw: bool,
    pub note: String,
    pub audio_index: Option<usize>,
    pub subtitle_index: Option<usize>,
    pub subtitle_codec: Option<String>,
}

pub fn pick_encoder(family_pref: &str, enc_key: &str, hw_caps: &HwCaps) -> (String, String, bool) {
    if enc_key == "gif" {
        return ("gif".into(), "cpu".into(), false);
    }
    if enc_key != "h264" && enc_key != "h265" && enc_key != "av1" {
        return ("libx264".into(), "cpu".into(), false);
    }
    if !family_pref.is_empty() && family_pref != "cpu" {
        if let Some(name) = hw_encoder_name(enc_key, family_pref) {
            if hw_caps.get(family_pref).iter().any(|x| x == name) {
                return (name.to_string(), family_pref.to_string(), true);
            }
        }
    }
    for fam in ["nvenc", "amf", "qsv", "mf"] {
        if let Some(name) = hw_encoder_name(enc_key, fam) {
            if hw_caps.get(fam).iter().any(|x| x == name) {
                return (name.to_string(), fam.to_string(), true);
            }
        }
    }
    let cpu = hw_encoder_name(enc_key, "cpu").unwrap_or("libx264");
    (cpu.to_string(), "cpu".into(), false)
}

pub fn fmt_time(sec: f64) -> String {
    let total_ms = (sec.max(0.0) * 1000.0).round() as u64;
    let ms = total_ms % 1000;
    let total_s = total_ms / 1000;
    let s = total_s % 60;
    let m = (total_s / 60) % 60;
    let h = total_s / 3600;
    format!("{h:02}:{m:02}:{s:02}.{ms:03}")
}

fn push_pair(args: &mut Vec<String>, a: &str, b: impl Into<String>) {
    args.push(a.to_string());
    args.push(b.into());
}

fn trim_float(v: f64, decimals: usize) -> String {
    let s = format!("{v:.prec$}", prec = decimals);
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s.is_empty() { "0".into() } else { s.to_string() }
}

pub fn build_video_args(
    enc_name: &str,
    family: &str,
    quality: &QualityLevel,
    source_bits: u8,
    options: &EncodeOptions,
) -> Vec<String> {
    let mut args: Vec<String> = vec!["-c:v".into(), enc_name.into()];
    let is_hw = family != "cpu";
    if is_hw {
        match family {
            "nvenc" => {
                push_pair(&mut args, "-preset", quality.preset_hw);
                push_pair(&mut args, "-rc", "vbr");
                push_pair(&mut args, "-cq", quality.cq.to_string());
                push_pair(&mut args, "-spatial-aq", "1");
            }
            "amf" => {
                push_pair(&mut args, "-quality", "balanced");
                push_pair(&mut args, "-rc", "cqp");
                push_pair(&mut args, "-qp_i", quality.cq.to_string());
                push_pair(&mut args, "-qp_p", quality.cq.to_string());
            }
            "qsv" => {
                push_pair(&mut args, "-preset", "medium");
                push_pair(&mut args, "-global_quality", quality.cq.to_string());
            }
            "mf" => {
                push_pair(&mut args, "-rate_control", "quality");
                push_pair(&mut args, "-quality", quality.cq.to_string());
            }
            _ => {}
        }
        if quality.bitrate_mode == "bitrate" && quality.bitrate_kbps > 0 {
            push_pair(&mut args, "-b:v", format!("{}k", quality.bitrate_kbps));
        }
    } else if enc_name == "libx264" || enc_name == "libx265" {
        push_pair(&mut args, "-preset", quality.preset_cpu);
        push_pair(&mut args, "-crf", quality.crf.to_string());
    } else if enc_name == "libsvtav1" {
        push_pair(&mut args, "-preset", "6");
        push_pair(&mut args, "-crf", quality.crf.to_string());
    } else if enc_name == "libaom-av1" {
        push_pair(&mut args, "-cpu-used", "4");
        push_pair(&mut args, "-crf", quality.crf.to_string());
    } else {
        push_pair(&mut args, "-crf", quality.crf.to_string());
    }

    if source_bits >= 10 {
        let hw_h264_8bit = enc_name == "h264_nvenc"
            || (is_hw && matches!(family, "amf" | "qsv" | "mf") && enc_name.starts_with("h264"));
        if hw_h264_8bit {
            push_pair(&mut args, "-pix_fmt", "yuv420p");
        } else if is_hw {
            push_pair(&mut args, "-pix_fmt", "p010le");
            push_pair(&mut args, "-profile:v", "main10");
        }
    }
    if options.fps_mode == "custom" && options.fps > 0.0 {
        args.push("-r".into());
        args.push(trim_float(options.fps, 3));
    }
    args
}

pub fn build_audio_args(options: &EncodeOptions, quality: &QualityLevel) -> Vec<String> {
    if options.audio_mode == "none" {
        return vec!["-an".into()];
    }
    if options.audio_mode == "copy" {
        return vec!["-c:a".into(), "copy".into()];
    }
    let codec = if options.audio_codec.is_empty() { "aac" } else { options.audio_codec.as_str() };
    if codec == "flac" {
        return vec!["-c:a".into(), "flac".into()];
    }
    if codec == "pcm_s16le" {
        return vec!["-c:a".into(), "pcm_s16le".into()];
    }
    let br = if options.audio_bitrate.is_empty() {
        quality.audio_bitrate
    } else {
        options.audio_bitrate.as_str()
    };
    vec!["-c:a".into(), codec.into(), "-b:a".into(), br.into()]
}

/// 音频处理滤镜：变速（atempo）、音量、淡入淡出。
pub fn audio_filter_chain(options: &EncodeOptions) -> Vec<String> {
    let mut f: Vec<String> = Vec::new();
    let speed = if options.speed.is_finite() && options.speed > 0.0 { options.speed } else { 1.0 };
    if (speed - 1.0).abs() > 0.001 {
        let mut sp = speed;
        while sp > 2.0 {
            f.push("atempo=2.0".into());
            sp /= 2.0;
        }
        while sp < 0.5 {
            f.push("atempo=0.5".into());
            sp /= 0.5;
        }
        f.push(format!("atempo={}", trim_float(sp, 4)));
    }
    match options.volume_mode.as_str() {
        "normalize" => f.push("loudnorm=I=-16:TP=-1.5:LRA=11".into()),
        "boost" => {
            let db = options.volume_db.clamp(-30.0, 30.0);
            if db.abs() > 0.01 {
                f.push(format!("volume={}dB", trim_float(db, 2)));
            }
        }
        _ => {}
    }
    if options.audio_fade_in > 0.001 {
        f.push(format!("afade=t=in:st=0:d={}", trim_float(options.audio_fade_in.min(3600.0), 3)));
    }
    if options.audio_fade_out > 0.001 {
        // 反转 → 淡入 → 再反转，避免依赖总时长（对裁剪后的片段同样准确）
        f.push(format!(
            "areverse,afade=t=in:st=0:d={},areverse",
            trim_float(options.audio_fade_out.min(3600.0), 3)
        ));
    }
    f
}

fn sanitize_force_style(s: &str) -> String {
    s.chars()
        .filter(|c| !matches!(c, '\'' | ',' | '=' | ';' | '\n' | '\r') && !c.is_control())
        .collect::<String>()
        .trim()
        .to_string()
}

/// 烧录字幕的 ASS force_style 字符串（空字符串表示全部使用原字幕样式）。
pub fn subtitle_force_style(options: &EncodeOptions) -> String {
    let mut parts: Vec<String> = Vec::new();
    let font = sanitize_force_style(&options.sub_font_name);
    if !font.is_empty() {
        parts.push(format!("FontName={font}"));
    }
    if options.sub_font_size > 0 {
        parts.push(format!("FontSize={}", options.sub_font_size.clamp(6, 200)));
    }
    let align = match options.sub_align.as_str() {
        "top" => 8,
        "middle" => 5,
        _ => 2,
    };
    parts.push(format!("Alignment={align}"));
    parts.push(format!("Outline={}", trim_float(options.sub_outline.clamp(0.0, 10.0), 2)));
    parts.push(format!("Shadow={}", trim_float(options.sub_shadow.clamp(0.0, 10.0), 2)));
    parts.push(format!("MarginV={}", options.sub_margin_v.min(2000)));
    parts.join(",")
}

/// ASS 字幕整体时间偏移（毫秒，正数表示字幕延后出现）。
pub fn apply_ass_delay(path: &Path, delay_ms: i64) -> Result<usize, String> {
    if delay_ms == 0 {
        return Ok(0);
    }
    let text = std::fs::read_to_string(path).map_err(|e| format!("读取字幕文件失败：{e}"))?;
    let mut out = String::with_capacity(text.len() + 64);
    let mut changed = 0usize;
    let shift = delay_ms as f64 / 1000.0;
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("Dialogue:") {
            if let Some(sh) = shift_ass_dialogue(rest, shift) {
                out.push_str("Dialogue:");
                out.push_str(&sh);
                out.push('\n');
                changed += 1;
                continue;
            }
        }
        out.push_str(line);
        out.push('\n');
    }
    std::fs::write(path, out.as_bytes()).map_err(|e| format!("写入字幕文件失败：{e}"))?;
    Ok(changed)
}

fn shift_ass_dialogue(rest: &str, shift: f64) -> Option<String> {
    // Dialogue: layer,start,end,style,name,marginL,marginR,marginV,effect,text
    let mut parts: Vec<&str> = rest.splitn(10, ',').collect();
    if parts.len() < 10 {
        return None;
    }
    let start = parse_ass_time(parts[1].trim())?;
    let end = parse_ass_time(parts[2].trim())?;
    let new_start = format_ass_time((start + shift).max(0.0));
    let new_end = format_ass_time((end + shift).max(0.0));
    let mut out = String::new();
    for (i, p) in parts.iter_mut().enumerate() {
        if i > 0 {
            out.push(',');
        }
        match i {
            1 => out.push_str(&new_start),
            2 => out.push_str(&new_end),
            _ => out.push_str(p),
        }
    }
    Some(out)
}

fn parse_ass_time(s: &str) -> Option<f64> {
    let (hms, cs) = s.split_once('.')?;
    let mut it = hms.split(':');
    let h: f64 = it.next()?.parse().ok()?;
    let m: f64 = it.next()?.parse().ok()?;
    let sec: f64 = it.next()?.parse().ok()?;
    let cs: f64 = cs.parse().ok()?;
    Some(h * 3600.0 + m * 60.0 + sec + cs / 100.0)
}

fn format_ass_time(t: f64) -> String {
    let total_cs = (t.max(0.0) * 100.0).round() as u64;
    let cs = total_cs % 100;
    let total_s = total_cs / 100;
    let s = total_s % 60;
    let m = (total_s / 60) % 60;
    let h = total_s / 3600;
    format!("{h}:{m:02}:{s:02}.{cs:02}")
}

pub fn escape_filter_path(p: &str) -> String {
    let mut s = p.replace('\\', "/");
    s = s.replace(':', "\\\\:");
    s = s.replace('\'', "'\\''");
    s
}

/// 生成视频滤镜链（HDR 色调映射、裁切、旋转/翻转、变速、缩放、帧率、烧录字幕、GIF 调色板）。
fn video_filter_chain(
    src: &str,
    options: &EncodeOptions,
    subtitle_src: Option<&str>,
    sub_n: usize,
) -> Vec<String> {
    let mut vf: Vec<String> = Vec::new();
    let is_gif = options.container == "gif";
    if options.hdr_to_sdr {
        vf.push(
            "zscale=t=linear:npl=100,format=gbrpf32le,zscale=p=bt709,tonemap=tonemap=hable:desat=0,zscale=t=bt709:m=bt709:r=tv,format=yuv420p"
                .into(),
        );
    }
    if options.crop_w > 0 && options.crop_h > 0 {
        vf.push(format!("crop={}:{}:{}:{}", options.crop_w, options.crop_h, options.crop_x, options.crop_y));
    }
    match options.rotate.as_str() {
        "90" => vf.push("transpose=1".into()),
        "180" => vf.push("hflip,vflip".into()),
        "270" => vf.push("transpose=2".into()),
        _ => {}
    }
    match options.flip.as_str() {
        "h" => vf.push("hflip".into()),
        "v" => vf.push("vflip".into()),
        _ => {}
    }
    let speed = if options.speed.is_finite() && options.speed > 0.0 { options.speed } else { 1.0 };
    if (speed - 1.0).abs() > 0.001 {
        vf.push(format!("setpts=PTS/{}", trim_float(speed, 4)));
    }
    let gif_fps = if options.fps_mode == "custom" && options.fps > 0.0 { options.fps } else { 12.0 };
    if is_gif {
        vf.push(format!("fps={}", trim_float(gif_fps.clamp(1.0, 60.0), 3)));
        let scale = if options.scale_mode == "custom" && options.width > 0 && options.height > 0 {
            format!("scale={}:{}:flags=lanczos", options.width, options.height)
        } else if options.scale_mode == "custom" && options.width > 0 {
            format!("scale={}:-1:flags=lanczos", options.width)
        } else {
            "scale=480:-1:flags=lanczos".to_string()
        };
        vf.push(scale);
    } else if options.scale_mode == "custom" && options.width > 0 && options.height > 0 {
        vf.push(format!("scale={}:{}", options.width, options.height));
    }
    if options.subtitle_mode == "burn" {
        let style = subtitle_force_style(options);
        if let Some(sub) = subtitle_src.filter(|s| !s.is_empty()) {
            if style.is_empty() {
                vf.push(format!("subtitles={sub}"));
            } else {
                vf.push(format!("subtitles={sub}:force_style='{style}'"));
            }
        } else {
            let path = escape_filter_path(src);
            if style.is_empty() {
                vf.push(format!("subtitles={path}:si={sub_n}"));
            } else {
                vf.push(format!("subtitles={path}:si={sub_n}:force_style='{style}'"));
            }
        }
    }
    if is_gif {
        vf.push(
            "split[s0][s1];[s0]palettegen=max_colors=256:stats_mode=diff[p];[s1][p]paletteuse=dither=sierra2_4a".into(),
        );
    }
    vf
}

pub fn build_full_args(
    src: &str,
    dst: &str,
    options: &EncodeOptions,
    hw_caps: &HwCaps,
    source_bits: u8,
    has_video: bool,
    subtitle_src: Option<&str>,
) -> (Vec<String>, BuildInfo) {
    let mut args: Vec<String> = vec!["-y".into()];
    if options.start_time > 0.0 {
        push_pair(&mut args, "-ss", fmt_time(options.start_time));
    }
    push_pair(&mut args, "-i", src);
    if options.duration > 0.0 {
        push_pair(&mut args, "-t", fmt_time(options.duration));
    }

    let mut note = String::new();
    let mut info = BuildInfo::default();
    let is_gif = has_video && options.container == "gif";

    if is_gif {
        let sub_n = options.subtitle_index.max(0);
        let vf = video_filter_chain(src, options, subtitle_src, sub_n);
        if !vf.is_empty() {
            push_pair(&mut args, "-vf", vf.join(","));
        }
        args.extend(["-an".to_string(), "-loop".to_string(), "0".to_string()]);
        info.encoder = "gif".into();
        info.family = "cpu".into();
        info.is_hw = false;
        note = "GIF 动图 · 调色板优化".into();
        if options.subtitle_mode == "burn" {
            note.push_str(&format!(" ｜ 烧录字幕轨 #{sub_n}"));
        }
        if (options.speed - 1.0).abs() > 0.001 {
            note.push_str(&format!(" ｜ 变速 {}x", trim_float(options.speed, 3)));
        }
    } else if has_video {
        let enc_key = options.video_encoder.as_str();
        let (enc_name, family, is_hw) = pick_encoder(&options.force_family, enc_key, hw_caps);
        let q = quality_by_key(&options.quality);
        let sub_n = options.subtitle_index.max(0) as usize;
        let audio_n: i32 = if options.audio_mode == "none" {
            -1
        } else {
            options.audio_index.max(0) as i32
        };
        let soft_sub_codec: Option<&str> = if options.subtitle_mode == "copy" {
            match options.container.as_str() {
                "mkv" => Some("copy"),
                "webm" => Some("webvtt"),
                "mp4" | "mov" => Some("mov_text"),
                _ => None,
            }
        } else {
            None
        };
        let need_map = audio_n > 0 || soft_sub_codec.is_some();
        if need_map {
            args.extend(["-map".to_string(), "0:v:0".to_string()]);
            if options.audio_mode != "none" {
                args.extend(["-map".to_string(), format!("0:a:{}?", audio_n.max(0))]);
            }
            if soft_sub_codec.is_some() {
                args.extend(["-map".to_string(), format!("0:s:{sub_n}?")]);
            }
        }
        let vf = video_filter_chain(src, options, subtitle_src, sub_n);
        if !vf.is_empty() {
            push_pair(&mut args, "-vf", vf.join(","));
        }
        args.extend(build_video_args(&enc_name, &family, q, source_bits, options));
        args.extend(build_audio_args(options, q));
        if options.audio_mode == "encode" {
            let af = audio_filter_chain(options);
            if !af.is_empty() {
                push_pair(&mut args, "-af", af.join(","));
            }
        }
        if let Some(codec) = soft_sub_codec {
            push_pair(&mut args, "-c:s", codec);
        } else {
            args.push("-sn".into());
        }

        info.encoder = enc_name.clone();
        info.family = family.clone();
        info.is_hw = is_hw;
        if options.audio_index > 0 && options.audio_mode != "none" {
            info.audio_index = Some(options.audio_index);
        }
        let keep_sub = soft_sub_codec.is_some();
        if keep_sub {
            info.subtitle_index = Some(sub_n);
            info.subtitle_codec = soft_sub_codec.map(|s| s.to_string());
        }
        note = if is_hw {
            format!("硬件加速 · {}", family.to_uppercase())
        } else {
            "软件编码（无可用硬件）".into()
        };
        if source_bits >= 10 && enc_name.starts_with("h264") {
            note.push_str(" ｜ 10bit→8bit 已自动降位深");
        }
        if options.audio_index > 0 && options.audio_mode != "none" {
            note.push_str(&format!(" ｜ 音轨 #{}", options.audio_index));
        }
        if options.subtitle_mode == "burn" {
            note.push_str(&format!(" ｜ 烧录字幕轨 #{sub_n}"));
        } else if options.subtitle_mode == "copy" {
            if keep_sub {
                note.push_str(&format!(
                    " ｜ 保留字幕轨 #{}（{}）",
                    sub_n,
                    soft_sub_codec.unwrap_or("")
                ));
            } else {
                note.push_str(&format!(
                    " ｜ {} 容器不支持软字幕，已跳过字幕",
                    options.container.to_uppercase()
                ));
            }
        }
    } else {
        args.push("-vn".into());
        args.extend(build_audio_args(options, quality_by_key("medium")));
        if options.audio_mode == "encode" {
            let af = audio_filter_chain(options);
            if !af.is_empty() {
                push_pair(&mut args, "-af", af.join(","));
            }
        }
        info.encoder = "audio".into();
        info.family = "cpu".into();
        info.is_hw = false;
        note = "音频提取".into();
    }

    if !is_gif {
        if (options.speed - 1.0).abs() > 0.001 && options.audio_mode != "none" {
            note.push_str(&format!(" ｜ 变速 {}x", trim_float(options.speed, 3)));
        }
        if options.rotate != "none" || options.flip != "none" {
            note.push_str(" ｜ 画面旋转/翻转");
        }
        if options.crop_w > 0 && options.crop_h > 0 {
            note.push_str(&format!(" ｜ 裁切 {}×{}", options.crop_w, options.crop_h));
        }
        if options.hdr_to_sdr {
            note.push_str(" ｜ HDR→SDR");
        }
        match options.volume_mode.as_str() {
            "normalize" => note.push_str(" ｜ 响度标准化"),
            "boost" if options.volume_db.abs() > 0.01 => {
                note.push_str(&format!(" ｜ 音量 {:+.1}dB", options.volume_db))
            }
            _ => {}
        }
        if options.audio_fade_in > 0.001 || options.audio_fade_out > 0.001 {
            note.push_str(" ｜ 音频淡入淡出");
        }
    }

    if options.strip_metadata {
        args.extend(["-map_metadata".to_string(), "-1".to_string()]);
    }
    if !is_gif {
        let cont = container_by_key(&options.container);
        for a in cont.extra_args {
            args.push((*a).to_string());
        }
    }
    args.push(dst.to_string());
    info.note = note;
    (args, info)
}

/// 兼容旧调用：音频模式（无额外处理）的固定参数。
pub fn build_audio_only_args(src: &str, dst: &str, fmt_key: &str, bitrate: &str) -> Vec<String> {
    let fmt = audio_by_key(fmt_key);
    let mut args: Vec<String> = vec![
        "-y".into(),
        "-i".into(),
        src.into(),
        "-vn".into(),
        "-c:a".into(),
        fmt.codec.into(),
    ];
    if fmt.codec != "flac" && fmt.codec != "pcm_s16le" {
        let br = if bitrate.is_empty() { fmt.default_bitrate } else { bitrate };
        push_pair(&mut args, "-b:a", br);
    }
    for a in fmt.extra_args {
        args.push((*a).to_string());
    }
    args.push(dst.to_string());
    args
}

/// 音频模式（支持裁剪、音轨、淡入淡出、音量、无损切割）参数。
pub fn build_audio_only_args_ex(
    src: &str,
    dst: &str,
    fmt_key: &str,
    bitrate: &str,
    options: &EncodeOptions,
) -> Vec<String> {
    let fmt = audio_by_key(fmt_key);
    let mut args: Vec<String> = vec!["-y".into()];
    if options.start_time > 0.0 {
        push_pair(&mut args, "-ss", fmt_time(options.start_time));
    }
    push_pair(&mut args, "-i", src);
    if options.duration > 0.0 {
        push_pair(&mut args, "-t", fmt_time(options.duration));
    }
    if options.audio_index > 0 {
        push_pair(&mut args, "-map", format!("0:a:{}?", options.audio_index));
    }
    args.push("-vn".into());
    if options.audio_lossless {
        args.extend(["-c:a".to_string(), "copy".to_string()]);
    } else {
        args.extend(["-c:a".to_string(), fmt.codec.to_string()]);
        if fmt.codec != "flac" && fmt.codec != "pcm_s16le" {
            let br = if bitrate.is_empty() { fmt.default_bitrate } else { bitrate };
            push_pair(&mut args, "-b:a", br);
        }
        let af = audio_filter_chain(options);
        if !af.is_empty() {
            push_pair(&mut args, "-af", af.join(","));
        }
        for a in fmt.extra_args {
            args.push((*a).to_string());
        }
    }
    args.push(dst.to_string());
    args
}

/// 兼容旧调用：图片格式转换的默认参数。
pub fn build_image_args(src: &str, dst: &str, fmt_key: &str, scale: &str) -> Vec<String> {
    let fmt = image_by_key(fmt_key);
    let mut args: Vec<String> = vec!["-y".into(), "-i".into(), src.into()];
    if !scale.is_empty() {
        push_pair(&mut args, "-vf", format!("scale={scale}"));
    }
    if let Some(qarg) = fmt.quality_arg {
        push_pair(&mut args, qarg, fmt.default_quality.to_string());
    }
    for a in fmt.extra_args {
        args.push((*a).to_string());
    }
    args.push(dst.to_string());
    args
}

/// 图片模式（缩放、缩略图、旋转翻转、质量）。
pub fn build_image_args_ex(src: &str, dst: &str, fmt_key: &str, options: &EncodeOptions) -> Vec<String> {
    let fmt = image_by_key(fmt_key);
    let mut args: Vec<String> = vec!["-y".into(), "-i".into(), src.into()];
    let mut vf: Vec<String> = Vec::new();
    match options.image_rotate.as_str() {
        "90" => vf.push("transpose=1".into()),
        "180" => vf.push("hflip,vflip".into()),
        "270" => vf.push("transpose=2".into()),
        _ => {}
    }
    match options.image_flip.as_str() {
        "h" => vf.push("hflip".into()),
        "v" => vf.push("vflip".into()),
        _ => {}
    }
    if options.image_thumb {
        // 缩略图：等比缩进 320×320 的方框里，长边为 320
        vf.push("scale='min(320,iw)':'min(320,ih)':force_original_aspect_ratio=decrease".into());
    } else if options.image_width > 0 || options.image_height > 0 {
        let w = if options.image_width > 0 { options.image_width.to_string() } else { "-1".into() };
        let h = if options.image_height > 0 { options.image_height.to_string() } else { "-1".into() };
        vf.push(format!("scale={w}:{h}"));
    }
    if !vf.is_empty() {
        push_pair(&mut args, "-vf", vf.join(","));
    }
    if let Some(qarg) = fmt.quality_arg {
        let qval = if options.image_quality > 0 {
            let uq = options.image_quality.clamp(1, 100);
            if fmt_key == "webp" {
                uq
            } else if fmt_key == "jpg" {
                // 用户 1–100（高=好）映射到 ffmpeg mjpeg 的 1–31（低=好）
                (1 + ((100 - uq) * 30 + 49) / 99).clamp(1, 31)
            } else {
                fmt.default_quality
            }
        } else {
            fmt.default_quality
        };
        push_pair(&mut args, qarg, qval.to_string());
    }
    for a in fmt.extra_args {
        args.push((*a).to_string());
    }
    args.push(dst.to_string());
    args
}

/// 内置预设（视频/音频/图片各一个常用模板）。
pub fn builtin_presets() -> Vec<Preset> {
    let mut v1 = EncodeOptions::default();
    v1.container = "mp4".into();
    v1.video_encoder = "h264".into();
    v1.quality = "medium".into();
    v1.scale_mode = "custom".into();
    v1.width = 1920;
    v1.height = 1080;
    v1.audio_bitrate = "192k".into();

    let mut v2 = EncodeOptions::default();
    v2.container = "mp4".into();
    v2.video_encoder = "h265".into();
    v2.quality = "low".into();
    v2.scale_mode = "custom".into();
    v2.width = 1280;
    v2.height = 720;
    v2.audio_bitrate = "96k".into();

    let mut v3 = EncodeOptions::default();
    v3.container = "mkv".into();
    v3.video_encoder = "h265".into();
    v3.quality = "high".into();
    v3.audio_mode = "copy".into();

    let mut a1 = EncodeOptions::default();
    a1.audio_bitrate = "320k".into();

    let mut i1 = EncodeOptions::default();
    i1.image_quality = 85;

    vec![
        Preset {
            name: "1080p 投稿（H.264）".into(),
            mode: Mode::Video,
            options: v1,
            audio_fmt: "mp3".into(),
            image_fmt: "jpg".into(),
        },
        Preset {
            name: "小体积 720p（H.265）".into(),
            mode: Mode::Video,
            options: v2,
            audio_fmt: "mp3".into(),
            image_fmt: "jpg".into(),
        },
        Preset {
            name: "保留原音轨（MKV）".into(),
            mode: Mode::Video,
            options: v3,
            audio_fmt: "mp3".into(),
            image_fmt: "jpg".into(),
        },
        Preset {
            name: "高音质 MP3（320k）".into(),
            mode: Mode::Audio,
            options: a1,
            audio_fmt: "mp3".into(),
            image_fmt: "jpg".into(),
        },
        Preset {
            name: "WebP 85（体积小）".into(),
            mode: Mode::Image,
            options: i1,
            audio_fmt: "mp3".into(),
            image_fmt: "webp".into(),
        },
    ]
}

fn approx_audio_kbps(bitrate: &str, fallback: f64) -> f64 {
    let s = bitrate.trim().trim_end_matches(['k', 'K']);
    s.parse::<f64>().ok().filter(|v| *v > 0.0).unwrap_or(fallback)
}

/// 输出大小粗估（字节）。
pub fn estimate_output_size(
    mode: Mode,
    options: &EncodeOptions,
    media: Option<&MediaInfo>,
    audio_fmt: &str,
    image_fmt: &str,
) -> Option<u64> {
    let m = media?;
    let dur_total = if m.duration > 0.0 { m.duration } else { 0.0 };
    if dur_total <= 0.0 && mode != Mode::Image {
        return None;
    }
    let start = options.start_time.max(0.0).min(dur_total.max(0.0));
    let span = if options.duration > 0.0 { options.duration.min((dur_total - start).max(0.0)) } else { (dur_total - start).max(0.0) };
    match mode {
        Mode::Video => {
            if options.container == "gif" {
                let (tw, th) = match m.main_video() {
                    Some(v) if v.width > 0 && v.height > 0 => {
                        let w = if options.scale_mode == "custom" && options.width > 0 { options.width } else { 480 };
                        let h = if options.scale_mode == "custom" && options.width > 0 && options.height > 0 {
                            options.height
                        } else {
                            ((w as f64) * v.height as f64 / v.width as f64).round().max(1.0) as u32
                        };
                        (w as f64, h as f64)
                    }
                    _ => (480.0, 270.0),
                };
                let fps = if options.fps_mode == "custom" && options.fps > 0.0 { options.fps.clamp(1.0, 60.0) } else { 12.0 };
                let speed = options.speed.clamp(0.1, 8.0);
                let bytes = (tw * th * fps * 0.075 * (span / speed)).max(1024.0);
                return Some(bytes as u64);
            }
            let src_v = m.main_video();
            let qf = match options.quality.as_str() {
                "low" => 0.55,
                "high" => 1.15,
                "best" => 1.55,
                _ => 0.82,
            };
            let src_bits_total = if m.bit_rate > 0 {
                m.bit_rate as f64
            } else if m.size > 0 && dur_total > 0.0 {
                m.size as f64 * 8.0 / dur_total
            } else {
                0.0
            };
            let audio_src_bits = m.main_audio().map(|a| a.bit_rate as f64).unwrap_or(0.0).max(128_000.0 * 0.6);
            let src_video_bits = (src_bits_total - audio_src_bits).max(src_bits_total * 0.4).max(300_000.0);
            let (sw, sh, sfps) = match src_v {
                Some(v) if v.width > 0 && v.height > 0 => (v.width as f64, v.height as f64, if v.fps > 0.0 { v.fps } else { 30.0 }),
                _ => (1920.0, 1080.0, 30.0),
            };
            let (tw, th) = if options.scale_mode == "custom" && options.width > 0 && options.height > 0 {
                (options.width as f64, options.height as f64)
            } else {
                (sw, sh)
            };
            let tfps = if options.fps_mode == "custom" && options.fps > 0.0 { options.fps } else { sfps };
            let ratio = ((tw * th) / (sw * sh).max(1.0)) * (tfps / sfps.max(1.0)).clamp(0.1, 4.0);
            let speed = options.speed.clamp(0.1, 8.0);
            let out_dur = span / speed;
            let v_bytes = src_video_bits * qf * ratio.clamp(0.02, 8.0) * out_dur / 8.0;
            let a_kbps = match options.audio_mode.as_str() {
                "none" => 0.0,
                "copy" => m.main_audio().map(|a| a.bit_rate as f64 / 1000.0).filter(|v| *v > 0.0).unwrap_or(128.0),
                _ => approx_audio_kbps(&options.audio_bitrate, 128.0),
            };
            let a_bytes = a_kbps * 1000.0 * out_dur / 8.0;
            Some(((v_bytes + a_bytes).max(1024.0)) as u64)
        }
        Mode::Audio => {
            let fmt = audio_by_key(audio_fmt);
            let speed = options.speed.clamp(0.1, 8.0);
            let out_dur = span / speed;
            let kbps = if options.audio_lossless {
                m.main_audio().map(|a| a.bit_rate as f64 / 1000.0).filter(|v| *v > 0.0).unwrap_or(192.0)
            } else if fmt.default_bitrate.is_empty() {
                700.0
            } else {
                approx_audio_kbps(&options.audio_bitrate, 128.0)
            };
            Some(((kbps * 1000.0 * out_dur / 8.0).max(1024.0)) as u64)
        }
        Mode::Image => {
            let factor = match image_fmt {
                "jpg" => 0.55,
                "png" => 1.6,
                "webp" => 0.4,
                "bmp" => 3.0,
                "tiff" => 2.6,
                _ => 1.0,
            };
            let qf = if options.image_quality > 0 && matches!(image_fmt, "jpg" | "webp") {
                let q = options.image_quality.clamp(1, 100) as f64 / 100.0;
                0.35 + 0.9 * q
            } else {
                1.0
            };
            let sw = m.main_video().map(|v| v.width).unwrap_or(0) as f64;
            let sh = m.main_video().map(|v| v.height).unwrap_or(0) as f64;
            let mut tw = if options.image_width > 0 { options.image_width as f64 } else { sw };
            let mut th = if options.image_height > 0 { options.image_height as f64 } else { sh };
            if options.image_width > 0 && options.image_height == 0 && sw > 0.0 {
                th = sh * (options.image_width as f64 / sw);
            } else if options.image_height > 0 && options.image_width == 0 && sh > 0.0 {
                tw = sw * (options.image_height as f64 / sh);
            }
            let pr = if sw > 0.0 && sh > 0.0 { ((tw * th) / (sw * sh)).clamp(0.01, 4.0) } else { 1.0 };
            let src = if m.size > 0 { m.size as f64 } else { 0.0 };
            if src <= 0.0 {
                return None;
            }
            Some(((src * factor * qf * pr).max(1024.0)) as u64)
        }
        Mode::Subtitle => None,
    }
}

/// 转换前预检：返回阻断性问题、提醒，以及预计输出大小。
pub fn validate_options(
    mode: Mode,
    options: &EncodeOptions,
    media: Option<&MediaInfo>,
    audio_fmt: &str,
    image_fmt: &str,
    hw_caps: &HwCaps,
) -> PreflightReport {
    let mut rep = PreflightReport::default();
    let _ = hw_caps;
    match mode {
        Mode::Video => {
            let cont = container_by_key(&options.container);
            if !cont.v_encoders.contains(&options.video_encoder.as_str()) {
                rep.blocking.push(format!(
                    "{} 容器不支持编码器 {}",
                    cont.label,
                    options.video_encoder.to_ascii_uppercase()
                ));
            }
            if options.scale_mode == "custom" {
                if options.width < 16 || options.height < 16 {
                    rep.blocking.push("自定义分辨率宽高不能小于 16 像素".into());
                }
                if options.width > 7680 || options.height > 7680 {
                    rep.blocking.push("自定义分辨率不能超过 7680×7680".into());
                }
                if (options.width % 2 == 1 || options.height % 2 == 1) && options.container != "gif" {
                    rep.warnings.push("分辨率为奇数，H.264/H.265 可能编码失败，建议使用偶数宽高".into());
                }
            }
            if options.fps_mode == "custom" && (options.fps <= 0.0 || options.fps > 240.0) {
                rep.blocking.push("自定义帧率需在 1–240 之间".into());
            }
            if !(options.speed.is_finite() && options.speed >= 0.1 && options.speed <= 8.0) {
                rep.blocking.push("变速倍率需在 0.1x–8x 之间".into());
            }
            let crop_on = options.crop_w > 0 || options.crop_h > 0;
            if crop_on {
                if options.crop_w < 16 || options.crop_h < 16 {
                    rep.blocking.push("画面裁切的宽高至少 16 像素（0 表示不裁切）".into());
                }
                let src_w = media.and_then(|m| m.main_video()).map(|v| v.width).unwrap_or(0);
                let src_h = media.and_then(|m| m.main_video()).map(|v| v.height).unwrap_or(0);
                if src_w > 0 && src_h > 0 {
                    if options.crop_x.saturating_add(options.crop_w) > src_w
                        || options.crop_y.saturating_add(options.crop_h) > src_h
                    {
                        rep.blocking.push(format!(
                            "画面裁切区域超出源视频尺寸（源 {}×{}，裁切起点 {}+{}，大小 {}×{}）",
                            src_w, src_h, options.crop_x, options.crop_y, options.crop_w, options.crop_h
                        ));
                    }
                }
            }
            let needs_audio_filter = (options.speed - 1.0).abs() > 0.001
                || options.volume_mode != "keep"
                || options.audio_fade_in > 0.001
                || options.audio_fade_out > 0.001;
            if options.audio_mode == "copy" && needs_audio_filter {
                rep.blocking
                    .push("变速、音量处理或淡入淡出需要重新编码音频：请把音频从「直接复制」改为「重新编码」或无音频".into());
            }
            if options.container == "gif" {
                if options.audio_mode != "none" {
                    rep.warnings.push("GIF 动图不包含音频，音频设置会被忽略".into());
                }
                if options.subtitle_mode == "copy" {
                    rep.blocking.push("GIF 不支持保留软字幕，请改为「不处理」或「烧录进画面」".into());
                }
            }
            // 字幕检查
            if let Some(m) = media {
                let subs = m.subtitles();
                if options.subtitle_mode != "none" {
                    if subs.is_empty() {
                        if options.subtitle_mode == "burn" {
                            rep.warnings.push("源文件没有字幕轨，烧录会被跳过".into());
                        } else {
                            rep.warnings.push("源文件没有字幕轨，保留软字幕会被跳过".into());
                        }
                    } else if options.subtitle_mode == "burn" {
                        let idx = options.subtitle_index.min(subs.len().saturating_sub(1));
                        let c = subs[idx].codec.to_ascii_lowercase();
                        if c.contains("pgs")
                            || c.contains("hdmv")
                            || c.contains("dvd_subtitle")
                            || c.contains("dvb_subtitle")
                            || c.contains("dvb_teletext")
                            || c.contains("xsub")
                        {
                            rep.blocking.push(format!(
                                "字幕轨 #{} 是图形字幕（{}），无法直接烧录，请换文本字幕或改用软字幕",
                                idx, subs[idx].codec
                            ));
                        }
                    }
                }
                if options.subtitle_mode == "copy" {
                    if !matches!(options.container.as_str(), "mkv" | "webm" | "mp4" | "mov") {
                        rep.blocking.push(format!(
                            "{} 容器不支持保留软字幕，请改用「不处理」或换 MP4/MKV/MOV/WebM",
                            options.container.to_uppercase()
                        ));
                    }
                    if options.subtitle_index >= subs.len() && !subs.is_empty() {
                        rep.warnings.push(format!(
                            "选择的字幕轨 #{} 不存在，已回退到第 1 条",
                            options.subtitle_index + 1
                        ));
                    }
                }
                if options.sub_delay_ms != 0 && options.subtitle_mode == "copy" {
                    rep.warnings.push("字幕时间偏移只对「烧录进画面」生效，软字幕会忽略该偏移".into());
                }
                if options.audio_mode != "none" && options.audio_index >= m.audios().len() && !m.audios().is_empty() {
                    rep.warnings.push(format!(
                        "选择的音轨 #{} 不存在，已回退到第 1 条",
                        options.audio_index + 1
                    ));
                }
                if options.hdr_to_sdr && !m.is_hdr() {
                    rep.warnings.push("源视频不是 HDR，开启 HDR→SDR 不会改变画面".into());
                }
                if options.start_time > 0.0 && m.duration > 0.0 && options.start_time >= m.duration {
                    rep.blocking.push(format!(
                        "开始时间 {:.1}s 超出源文件时长 {:.1}s",
                        options.start_time, m.duration
                    ));
                }
                if options.duration > 0.0 && m.duration > 0.0 && options.start_time + options.duration > m.duration + 0.05 {
                    rep.warnings.push(format!(
                        "裁剪到 {:.1}s 超出源文件剩余时长，实际输出会按源文件结尾截断",
                        options.duration
                    ));
                }
            }
        }
        Mode::Audio => {
            let fmt = audio_by_key(audio_fmt);
            if options.audio_lossless {
                let src_ext = media
                    .map(|m| Path::new(&m.path).extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default())
                    .unwrap_or_default();
                let tgt_ext = fmt.ext.trim_start_matches('.');
                if !src_ext.is_empty() && src_ext != tgt_ext {
                    rep.blocking.push(format!(
                        "无损切割要求输出格式与源文件扩展名一致（源 .{}，当前输出 {}）；请改选 .{} 或取消无损切割",
                        src_ext, fmt.label, src_ext
                    ));
                }
                if options.speed != 1.0
                    || options.volume_mode != "keep"
                    || options.audio_fade_in > 0.001
                    || options.audio_fade_out > 0.001
                {
                    rep.blocking.push("无损切割不能叠加变速、音量处理或淡入淡出，请取消无损切割".into());
                }
            }
            if !(options.speed.is_finite() && options.speed >= 0.1 && options.speed <= 8.0) {
                rep.blocking.push("变速倍率需在 0.1x–8x 之间".into());
            }
            if options.start_time > 0.0 && options.start_time < 0.0 {
                rep.blocking.push("开始时间不能为负数".into());
            }
            if let Some(m) = media {
                if options.start_time > 0.0 && m.duration > 0.0 && options.start_time >= m.duration {
                    rep.blocking.push(format!(
                        "开始时间 {:.1}s 超出源文件时长 {:.1}s",
                        options.start_time, m.duration
                    ));
                }
                if options.duration > 0.0 && m.duration > 0.0 && options.start_time + options.duration > m.duration + 0.05 {
                    rep.warnings.push("裁剪时长超出源文件剩余时长，实际输出会按源文件结尾截断".into());
                }
            }
        }
        Mode::Image => {
            if options.image_width > 0 && options.image_width < 16 {
                rep.blocking.push("图片自定义宽度至少 16 像素（0 表示按比例自动）".into());
            }
            if options.image_height > 0 && options.image_height < 16 {
                rep.blocking.push("图片自定义高度至少 16 像素（0 表示按比例自动）".into());
            }
            if options.image_width > 16384 || options.image_height > 16384 {
                rep.blocking.push("图片输出尺寸不能超过 16384 像素".into());
            }
            if options.image_quality > 100 {
                rep.blocking.push("图片质量需在 0–100 之间".into());
            }
            if let Some(m) = media {
                if m.main_video().is_none() {
                    rep.warnings.push("源文件未检测到图片流".into());
                }
                if options.image_quality > 0 && matches!(image_fmt, "png" | "bmp" | "tiff") {
                    rep.warnings.push(format!("{} 为无损/无质量参数格式，质量设置不会生效", image_by_key(image_fmt).label));
                }
            }
        }
        Mode::Subtitle => {}
    }
    if let Some(est) = estimate_output_size(mode, options, media, audio_fmt, image_fmt) {
        rep.est_size = Some(est);
        rep.est_note = format!("预计输出约 {}（按源参数与所选选项粗估）", fmt_size(est));
    }
    rep
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cpu_h264_args_are_stable() {
        let hw = HwCaps::default();
        let mut opt = EncodeOptions::default();
        opt.quality = "medium".into();
        let (args, info) = build_full_args("in.mkv", "out.mp4", &opt, &hw, 8, true, None);
        assert_eq!(
            args,
            vec![
                "-y", "-i", "in.mkv", "-c:v", "libx264", "-preset", "medium", "-crf", "23",
                "-c:a", "aac", "-b:a", "128k", "-sn", "-movflags", "+faststart", "out.mp4"
            ]
        );
        assert_eq!(info.encoder, "libx264");
        assert_eq!(info.family, "cpu");
        assert!(!info.is_hw);
    }

    #[test]
    fn nvenc_10bit_burn_sub_works() {
        let hw = HwCaps { nvenc: vec!["hevc_nvenc".into()], ..Default::default() };
        let opt = EncodeOptions {
            container: "mkv".into(),
            video_encoder: "h265".into(),
            quality: "high".into(),
            force_family: "nvenc".into(),
            subtitle_mode: "burn".into(),
            subtitle_index: 1,
            audio_index: 1,
            audio_mode: "copy".into(),
            ..Default::default()
        };
        let (args, info) = build_full_args("in.mkv", "out.mkv", &opt, &hw, 10, true, Some("sub.ass"));
        let joined = args.join(" ");
        assert!(joined.contains("-map 0:v:0 -map 0:a:1?"));
        assert!(joined.contains("-vf subtitles=sub.ass"));
        assert!(joined.contains("-c:v hevc_nvenc -preset p6 -rc vbr -cq 21 -spatial-aq 1 -pix_fmt p010le -profile:v main10"));
        assert!(joined.contains("-c:a copy"));
        assert!(info.is_hw);
        assert_eq!(info.subtitle_index, None);
        assert!(info.note.contains("烧录字幕轨 #1"));
    }

    #[test]
    fn soft_subtitle_compat() {
        let hw = HwCaps::default();
        let opt = EncodeOptions {
            container: "mp4".into(),
            subtitle_mode: "copy".into(),
            subtitle_index: 2,
            ..Default::default()
        };
        let (args, info) = build_full_args("in.mkv", "out.mp4", &opt, &hw, 8, true, None);
        let joined = args.join(" ");
        assert!(joined.contains("-map 0:s:2?"));
        assert!(joined.contains("-c:s mov_text"));
        assert_eq!(info.subtitle_codec.as_deref(), Some("mov_text"));
    }

    #[test]
    fn audio_only_and_image_args() {
        let a = build_audio_only_args("in.mkv", "out.mp3", "mp3", "192k");
        assert_eq!(a, vec!["-y", "-i", "in.mkv", "-vn", "-c:a", "libmp3lame", "-b:a", "192k", "out.mp3"]);
        let i = build_image_args("in.png", "out.jpg", "jpg", "");
        assert_eq!(i, vec!["-y", "-i", "in.png", "-q:v", "2", "out.jpg"]);
    }

    #[test]
    fn transform_filters_and_audio_chain() {
        let hw = HwCaps::default();
        let opt = EncodeOptions {
            scale_mode: "custom".into(),
            width: 1280,
            height: 720,
            speed: 2.0,
            rotate: "90".into(),
            flip: "h".into(),
            crop_w: 640,
            crop_h: 360,
            crop_x: 10,
            crop_y: 20,
            volume_mode: "boost".into(),
            volume_db: 3.0,
            audio_fade_in: 1.0,
            audio_fade_out: 2.0,
            sub_font_name: "SimHei".into(),
            sub_font_size: 30,
            sub_align: "top".into(),
            sub_outline: 2.0,
            sub_shadow: 1.0,
            sub_margin_v: 30,
            subtitle_mode: "burn".into(),
            ..Default::default()
        };
        let (args, info) = build_full_args("in.mp4", "out.mp4", &opt, &hw, 8, true, Some("sub.ass"));
        let joined = args.join(" ");
        assert!(joined.contains("crop=640:360:10:20"));
        assert!(joined.contains("transpose=1"));
        assert!(joined.contains("hflip"));
        assert!(joined.contains("setpts=PTS/2"));
        assert!(joined.contains("scale=1280:720"));
        assert!(joined.contains("force_style='FontName=SimHei,FontSize=30,Alignment=8,Outline=2,Shadow=1,MarginV=30'"));
        assert!(joined.contains("atempo=2"));
        assert!(joined.contains("volume=3dB"));
        assert!(joined.contains("afade=t=in:st=0:d=1"));
        assert!(joined.contains("areverse,afade=t=in:st=0:d=2,areverse"));
        assert!(info.note.contains("变速 2x"));
    }

    #[test]
    fn gif_and_hdr_args() {
        let hw = HwCaps::default();
        let opt = EncodeOptions {
            container: "gif".into(),
            video_encoder: "gif".into(),
            fps_mode: "custom".into(),
            fps: 15.0,
            hdr_to_sdr: true,
            ..Default::default()
        };
        let (args, info) = build_full_args("in.mkv", "out.gif", &opt, &hw, 10, true, None);
        let joined = args.join(" ");
        assert!(joined.contains("palettegen"));
        assert!(joined.contains("fps=15"));
        assert!(joined.contains("scale=480:-1"));
        assert!(joined.contains("zscale=t=linear"));
        assert!(joined.contains(" -an "));
        assert!(joined.contains("-loop 0"));
        assert_eq!(info.encoder, "gif");
    }

    #[test]
    fn image_and_audio_extensions() {
        let opt = EncodeOptions {
            image_width: 640,
            image_height: 0,
            image_rotate: "90".into(),
            image_quality: 80,
            ..Default::default()
        };
        let args = build_image_args_ex("in.png", "out.jpg", "jpg", &opt);
        let joined = args.join(" ");
        assert!(joined.contains("-vf transpose=1,scale=640:-1"));
        assert!(joined.contains("-q:v 7"));
        let mut topt = EncodeOptions::default();
        topt.image_thumb = true;
        let targs = build_image_args_ex("in.png", "out.png", "png", &topt).join(" ");
        assert!(targs.contains("scale='min(320,iw)':'min(320,ih)':force_original_aspect_ratio=decrease"));
        let mut aopt = EncodeOptions::default();
        aopt.start_time = 2.0;
        aopt.duration = 3.0;
        aopt.audio_index = 1;
        aopt.audio_fade_in = 0.5;
        let a = build_audio_only_args_ex("in.mkv", "out.mp3", "mp3", "192k", &aopt);
        let aj = a.join(" ");
        assert!(aj.contains("-ss 00:00:02.000"));
        assert!(aj.contains("-t 00:00:03.000"));
        assert!(aj.contains("-map 0:a:1?"));
        assert!(aj.contains("-af afade=t=in:st=0:d=0.5"));
        let mut lopt = EncodeOptions::default();
        lopt.audio_lossless = true;
        lopt.duration = 5.0;
        let la = build_audio_only_args_ex("in.m4a", "out.m4a", "aac", "", &lopt).join(" ");
        assert!(la.contains("-c:a copy") && la.contains("-t 00:00:05.000"));
    }

    #[test]
    fn ass_delay_shifts_dialogue() {
        let p = std::env::temp_dir().join(format!("ffrs_ass_test_{}.ass", std::process::id()));
        std::fs::write(&p, "[Events]\nDialogue: 0,0:00:01.00,0:00:02.50,Default,,0,0,0,,Hello\n").unwrap();
        let n = apply_ass_delay(&p, 1500).unwrap();
        assert_eq!(n, 1);
        let t = std::fs::read_to_string(&p).unwrap();
        assert!(t.contains("0:00:02.50,0:00:04.00"));
        let _ = std::fs::remove_file(&p);
    }

    #[test]
    fn validation_catches_conflicts() {
        let hw = HwCaps::default();
        let mut opt = EncodeOptions::default();
        opt.speed = 2.0;
        opt.audio_mode = "copy".into();
        let r = validate_options(Mode::Video, &opt, None, "mp3", "jpg", &hw);
        assert!(!r.is_ok());
        assert!(r.blocking.iter().any(|s| s.contains("变速")));
        let mut aopt = EncodeOptions::default();
        aopt.audio_lossless = true;
        aopt.audio_fade_in = 1.0;
        let media = MediaInfo { path: "a.mp3".into(), duration: 10.0, size: 1000, ..Default::default() };
        let r2 = validate_options(Mode::Audio, &aopt, Some(&media), "mp3", "jpg", &hw);
        assert!(!r2.is_ok());
    }
}
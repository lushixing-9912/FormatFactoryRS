//! 单任务执行器：探测 → 准备字幕/输出 → 调 ffmpeg → 进度/日志事件 → 完成/失败/取消收尾。

use crate::engine::{append_daily_log, diagnose_error, FfmpegEngine, ProgressUpdate, RunOutcome};
use crate::model::{audio_by_key, image_by_key, EncodeOptions, HwCaps, MediaInfo, Mode, Task, TaskState};
use crate::presets::{
    apply_ass_delay, audio_filter_chain, build_audio_only_args_ex, build_full_args, build_image_args_ex, fmt_time,
};
use crate::util::unique_path;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::Arc;

#[derive(Clone, Debug)]
pub enum TaskEvent {
    Log { uid: u64, line: String },
    Progress { uid: u64, update: ProgressUpdate },
    Finished { uid: u64, finish: FinishInfo },
}

#[derive(Clone, Debug)]
pub struct FinishInfo {
    pub state: TaskState,
    pub error: String,
    pub encoder_note: String,
    pub out_size: u64,
    pub dst: PathBuf,
}

fn send_log(tx: &Sender<TaskEvent>, log_dir: &Path, uid: u64, text: impl Into<String>) {
    let text = text.into();
    let line = format!("[{}] {}", chrono::Local::now().format("%H:%M:%S"), text);
    append_daily_log(log_dir, &line);
    let _ = tx.send(TaskEvent::Log { uid, line });
}

fn now_ms() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0)
}

fn done_info(state: TaskState, error: String, note: String, out_size: u64, dst: &Path) -> FinishInfo {
    FinishInfo {
        state,
        error,
        encoder_note: note,
        out_size,
        dst: dst.to_path_buf(),
    }
}

fn expected_out_duration(total: f64, opts: &EncodeOptions) -> f64 {
    if total <= 0.0 {
        return if opts.duration > 0.0 { opts.duration } else { 0.0 };
    }
    let start = opts.start_time.max(0.0).min(total);
    let span = if opts.duration > 0.0 {
        opts.duration.min((total - start).max(0.0))
    } else {
        (total - start).max(0.0)
    };
    if span <= 0.0 {
        return total;
    }
    let speed = if opts.speed.is_finite() && opts.speed > 0.0 { opts.speed } else { 1.0 };
    (span / speed).max(0.01)
}

/// App 调用这个入口。hw_caps 在入队/执行时由 App 传入当前探测结果。
/// paused 置位时挂起 ffmpeg 进程；取消仍可立即生效。
#[allow(clippy::too_many_arguments)]
pub fn run_task(
    task: Task,
    hw_caps: HwCaps,
    engine: FfmpegEngine,
    log_dir: PathBuf,
    cancel: Arc<AtomicBool>,
    paused: Arc<AtomicBool>,
    tx: Sender<TaskEvent>,
) {
    let uid = task.uid;
    let mut temp_dir: Option<PathBuf> = None;
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        execute(&task, &hw_caps, &engine, &log_dir, &cancel, &paused, &tx, &mut temp_dir)
    }));
    let finish = match result {
        Ok(f) => f,
        Err(_) => {
            send_log(&tx, &log_dir, uid, "[ERROR] 任务执行线程异常退出");
            done_info(TaskState::Failed, "内部错误：任务线程异常退出".into(), String::new(), 0, &task.dst)
        }
    };
    if let Some(d) = temp_dir {
        let _ = std::fs::remove_dir_all(d);
    }
    let _ = tx.send(TaskEvent::Finished { uid, finish });
}

#[allow(clippy::too_many_arguments)]
fn execute(
    task: &Task,
    hw_caps: &HwCaps,
    engine: &FfmpegEngine,
    log_dir: &Path,
    cancel: &Arc<AtomicBool>,
    paused: &Arc<AtomicBool>,
    tx: &Sender<TaskEvent>,
    temp_dir: &mut Option<PathBuf>,
) -> FinishInfo {
    let uid = task.uid;
    let src_str = task.src.to_string_lossy().to_string();
    let mut dst = task.dst.clone();
    if dst.exists() {
        match task.conflict.as_str() {
            "overwrite" => {}
            "skip" => {
                let sz = std::fs::metadata(&dst).map(|m| m.len()).unwrap_or(0);
                send_log(tx, log_dir, uid, "[INFO] 目标文件已存在，按重名策略跳过");
                return done_info(TaskState::Skipped, String::new(), "目标已存在，已跳过".into(), sz, &dst);
            }
            _ => {
                dst = unique_path(&dst);
            }
        }
    }
    if let Some(parent) = dst.parent() {
        if let Err(e) = std::fs::create_dir_all(parent) {
            let msg = format!("无法创建输出目录：{e}");
            send_log(tx, log_dir, uid, format!("[ERROR] {msg}"));
            return done_info(TaskState::Failed, msg, String::new(), 0, &dst);
        }
    }
    let dst_str = dst.to_string_lossy().to_string();

    match task.mode {
        Mode::Image => {
            let fmt = image_by_key(&task.image_fmt);
            send_log(tx, log_dir, uid, format!("[INFO] 图片转换: {} → {}", task.name(), fmt.label));
            let args = build_image_args_ex(&src_str, &dst_str, &task.image_fmt, &task.options);
            let mut note = format!("图片 → {}", fmt.label);
            if task.options.image_thumb {
                note.push_str(" ｜ 缩略图（长边 320）");
            } else if task.options.image_width > 0 || task.options.image_height > 0 {
                note.push_str(&format!(" ｜ 缩放 {}×{}", task.options.image_width, task.options.image_height));
            }
            if task.options.image_rotate != "none" || task.options.image_flip != "none" {
                note.push_str(" ｜ 旋转/翻转");
            }
            let outcome = run_engine(engine, &args, None, 0.0, cancel, paused, tx, log_dir, uid);
            return finalize(outcome, cancel, &dst, tx, log_dir, uid, note);
        }
        Mode::Audio => {
            let fmt = audio_by_key(&task.audio_fmt);
            send_log(tx, log_dir, uid, format!("[INFO] 音频提取: {} → {}", task.name(), fmt.label));
            let mut info_opt: Option<MediaInfo> = None;
            let mut total = 0.0;
            if let Ok(info) = engine.probe(&task.src) {
                total = info.duration;
                if total > 0.0 {
                    send_log(tx, log_dir, uid, format!("[INFO] 时长: {:.1}s", total));
                }
                info_opt = Some(info);
            }
            let out_total = expected_out_duration(total, &task.options);
            let audio_count = info_opt.as_ref().map(|m| m.audios().len()).unwrap_or(0);
            let mut note = format!("音频 → {}", fmt.label);
            if task.options.audio_lossless {
                note.push_str(" ｜ 无损切割（不重编码）");
            }
            if task.options.start_time > 0.0 || task.options.duration > 0.0 {
                note.push_str(&format!(
                    " ｜ 裁剪 {:.1}s 起{}",
                    task.options.start_time,
                    if task.options.duration > 0.0 { format!("，时长 {:.1}s", task.options.duration) } else { String::new() }
                ));
            }
            if task.options.audio_fade_in > 0.001 || task.options.audio_fade_out > 0.001 {
                note.push_str(&format!(" ｜ 淡入 {:.1}s / 淡出 {:.1}s", task.options.audio_fade_in, task.options.audio_fade_out));
            }
            if task.options.audio_all_tracks && audio_count > 1 {
                let audios = info_opt.as_ref().unwrap().audios();
                let mut outputs: Vec<PathBuf> = Vec::new();
                let base_stem = dst.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "audio".into());
                let ext = dst.extension().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "mp3".into());
                for (i, a) in audios.iter().enumerate() {
                    let lang: String = a
                        .language
                        .chars()
                        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
                        .collect();
                    let mut stem = format!("{base_stem}_音轨{}", i + 1);
                    if !lang.is_empty() && !lang.eq_ignore_ascii_case("und") {
                        stem.push_str(&format!("_{lang}"));
                    }
                    let mut p = dst.with_file_name(format!("{stem}.{ext}"));
                    if p.exists() && task.conflict != "overwrite" {
                        p = unique_path(&p);
                    }
                    outputs.push(p);
                }
                let mut args: Vec<String> = vec!["-y".into()];
                if task.options.start_time > 0.0 {
                    args.extend(["-ss".into(), fmt_time(task.options.start_time)]);
                }
                args.extend(["-i".into(), src_str.clone()]);
                if task.options.duration > 0.0 {
                    args.extend(["-t".into(), fmt_time(task.options.duration)]);
                }
                let af = audio_filter_chain(&task.options);
                for (i, out) in outputs.iter().enumerate() {
                    args.extend(["-map".into(), format!("0:a:{i}"), "-vn".into()]);
                    if task.options.audio_lossless {
                        args.extend(["-c:a".into(), "copy".into()]);
                    } else {
                        args.extend(["-c:a".into(), fmt.codec.into()]);
                        if fmt.codec != "flac" && fmt.codec != "pcm_s16le" {
                            let br = if task.options.audio_bitrate.trim().is_empty() {
                                fmt.default_bitrate
                            } else {
                                task.options.audio_bitrate.trim()
                            };
                            args.extend(["-b:a".into(), br.into()]);
                        }
                        if !af.is_empty() {
                            args.extend(["-af".into(), af.join(",")]);
                        }
                        for extra in fmt.extra_args {
                            args.push((*extra).to_string());
                        }
                    }
                    args.push(out.to_string_lossy().to_string());
                }
                let preview: Vec<&str> = args.iter().take(28).map(|s| s.as_str()).collect();
                send_log(tx, log_dir, uid, format!("[DEBUG] ffmpeg {}", preview.join(" ")));
                let outcome = run_engine(engine, &args, None, out_total, cancel, paused, tx, log_dir, uid);
                note.push_str(&format!(" ｜ {} 条音轨分别导出", outputs.len()));
                return finalize_multi(outcome, cancel, &outputs, tx, log_dir, uid, note);
            }
            let br = if task.options.audio_bitrate.trim().is_empty() {
                ""
            } else {
                task.options.audio_bitrate.trim()
            };
            let args = build_audio_only_args_ex(&src_str, &dst_str, &task.audio_fmt, br, &task.options);
            let preview: Vec<&str> = args.iter().take(30).map(|s| s.as_str()).collect();
            send_log(tx, log_dir, uid, format!("[DEBUG] ffmpeg {}", preview.join(" ")));
            let outcome = run_engine(engine, &args, None, out_total, cancel, paused, tx, log_dir, uid);
            return finalize(outcome, cancel, &dst, tx, log_dir, uid, note);
        }
        Mode::Subtitle => {
            let media: MediaInfo = match engine.probe(&task.src) {
                Ok(m) => m,
                Err(e) => {
                    let msg = format!("读取媒体信息失败：{e}");
                    send_log(tx, log_dir, uid, format!("[ERROR] {msg}"));
                    return done_info(TaskState::Failed, msg, String::new(), 0, &dst);
                }
            };
            let subs = media.subtitles();
            if subs.is_empty() {
                let msg = "源文件没有可提取的字幕轨".to_string();
                send_log(tx, log_dir, uid, format!("[ERROR] {msg}"));
                return done_info(TaskState::Failed, msg, String::new(), 0, &dst);
            }
            let idx = task.options.subtitle_index.min(subs.len() - 1);
            send_log(tx, log_dir, uid, format!("[INFO] 提取字幕轨 #{}（{}）→ SRT", idx, subs[idx].codec));
            if cancel.load(Ordering::Relaxed) {
                return done_info(TaskState::Canceled, "已取消".into(), String::new(), 0, &dst);
            }
            return match engine.extract_subtitle_to(&task.src, idx, &dst, "srt") {
                Ok(()) => {
                    if cancel.load(Ordering::Relaxed) {
                        let _ = std::fs::remove_file(&dst);
                        return done_info(TaskState::Canceled, "已取消".into(), String::new(), 0, &dst);
                    }
                    let sz = std::fs::metadata(&dst).map(|m| m.len()).unwrap_or(0);
                    send_log(tx, log_dir, uid, format!("[INFO] 完成：{}（{}）", dst.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default(), crate::util::fmt_size(sz)));
                    done_info(TaskState::Done, String::new(), format!("字幕轨 #{} → SRT", idx), sz, &dst)
                }
                Err(e) => {
                    let msg = format!("字幕提取失败：{e}");
                    send_log(tx, log_dir, uid, format!("[ERROR] {msg}"));
                    done_info(TaskState::Failed, msg, String::new(), 0, &dst)
                }
            };
        }
        Mode::Video => {}
    }

    send_log(tx, log_dir, uid, format!("[INFO] 分析文件: {}", task.name()));
    let media: MediaInfo = match engine.probe(&task.src) {
        Ok(m) => m,
        Err(e) => {
            let msg = format!("读取媒体信息失败：{e}");
            send_log(tx, log_dir, uid, format!("[ERROR] {msg}"));
            return done_info(TaskState::Failed, msg, String::new(), 0, &dst);
        }
    };
    let has_video = media.main_video().is_some();
    if let Some(v) = media.main_video() {
        let mut extra = String::new();
        if !v.profile.is_empty() {
            extra.push_str(&format!(" {}", v.profile));
        }
        if v.bit_rate > 0 {
            extra.push_str(&format!(" {}kbps", v.bit_rate / 1000));
        }
        let hdr = media.href_note();
        if !hdr.is_empty() {
            extra.push_str(&format!(" {}", hdr));
        }
        send_log(
            tx,
            log_dir,
            uid,
            format!(
                "[INFO] 视频: {} {}x{} {}fps {}bit {}",
                v.codec,
                v.width,
                v.height,
                if v.fps > 0.0 { format!("{:.2}", v.fps) } else { "-".into() },
                if v.bits == 0 { 8 } else { v.bits },
                format!("{}{}", v.pix_fmt, extra).trim()
            ),
        );
    } else {
        send_log(tx, log_dir, uid, "[WARN] 未发现视频流，将按音频模式提取");
    }
    let audios = media.audios();
    if let Some(a) = audios.first() {
        let mut extra = String::new();
        if a.sample_rate > 0 {
            extra.push_str(&format!(" {}Hz", a.sample_rate));
        }
        if a.bit_rate > 0 {
            extra.push_str(&format!(" {}kbps", a.bit_rate / 1000));
        }
        send_log(
            tx,
            log_dir,
            uid,
            format!(
                "[INFO] 音频: {} {}ch{} {}",
                a.codec,
                a.channels,
                if a.language.is_empty() { String::new() } else { format!(" ({})", a.language) },
                extra.trim()
            ),
        );
    }
    if audios.len() > 1 {
        send_log(tx, log_dir, uid, format!("[INFO] 音轨数: {}", audios.len()));
    }
    let subs = media.subtitles();
    if !subs.is_empty() {
        send_log(tx, log_dir, uid, format!("[INFO] 字幕轨数: {}", subs.len()));
    }

    let mut opts = task.options.clone();
    if opts.audio_mode != "none" && !audios.is_empty() && opts.audio_index >= audios.len() {
        send_log(tx, log_dir, uid, format!("[WARN] 选择的音轨 #{} 不存在，已回退到第 1 条", opts.audio_index));
        opts.audio_index = 0;
    }

    let mut subtitle_src: Option<String> = None;
    let mut run_cwd: Option<PathBuf> = None;
    if has_video && opts.subtitle_mode == "burn" {
        if subs.is_empty() {
            send_log(tx, log_dir, uid, "[WARN] 文件没有字幕轨，已跳过字幕烧录");
            opts.subtitle_mode = "none".into();
        } else {
            let idx = opts.subtitle_index.min(subs.len() - 1);
            if idx != opts.subtitle_index {
                send_log(tx, log_dir, uid, format!("[WARN] 字幕轨 #{} 不存在，已改用字幕轨 #{}", opts.subtitle_index, idx));
                opts.subtitle_index = idx;
            }
            let codec = subs[idx].codec.to_lowercase();
            let graphical = codec.contains("pgs")
                || codec.contains("hdmv")
                || codec.contains("dvd_subtitle")
                || codec.contains("dvb_subtitle")
                || codec.contains("dvb_teletext")
                || codec.contains("xsub");
            if graphical {
                let msg = format!("字幕轨 #{} 是图形字幕（{}），无法直接烧录；请改用软字幕或换成文本字幕", idx, subs[idx].codec);
                send_log(tx, log_dir, uid, format!("[ERROR] {msg}"));
                return done_info(TaskState::Failed, msg, String::new(), 0, &dst);
            }
            let dir = std::env::temp_dir().join(format!("ffrs_sub_{}_{}", uid, now_ms()));
            if let Err(e) = std::fs::create_dir_all(&dir) {
                let msg = format!("创建字幕临时目录失败：{e}");
                send_log(tx, log_dir, uid, format!("[ERROR] {msg}"));
                return done_info(TaskState::Failed, msg, String::new(), 0, &dst);
            }
            let out_ass = dir.join("_ff_burn_sub.ass");
            send_log(tx, log_dir, uid, format!("[INFO] 抽取字幕轨 #{} 用于烧录…", idx));
            match engine.extract_subtitle(&task.src, idx, &out_ass) {
                Ok(()) => {
                    if opts.sub_delay_ms != 0 {
                        match apply_ass_delay(&out_ass, opts.sub_delay_ms) {
                            Ok(n) => send_log(
                                tx,
                                log_dir,
                                uid,
                                format!("[INFO] 字幕时间偏移 {:+.0}ms（{} 条对白）", opts.sub_delay_ms, n),
                            ),
                            Err(e) => send_log(tx, log_dir, uid, format!("[WARN] 字幕时间偏移应用失败：{e}")),
                        }
                    }
                    let style = crate::presets::subtitle_force_style(&opts);
                    send_log(tx, log_dir, uid, format!("[INFO] 字幕样式: {style}"));
                    *temp_dir = Some(dir.clone());
                    run_cwd = Some(dir);
                    subtitle_src = Some("_ff_burn_sub.ass".into());
                    send_log(tx, log_dir, uid, "[INFO] 字幕抽取完成");
                }
                Err(e) => {
                    let _ = std::fs::remove_dir_all(&dir);
                    let msg = format!("字幕提取失败：{e}");
                    send_log(tx, log_dir, uid, format!("[ERROR] {msg}"));
                    return done_info(TaskState::Failed, msg, String::new(), 0, &dst);
                }
            }
        }
    }

    let source_bits = media.source_bits();
    let (args, info) = build_full_args(&src_str, &dst_str, &opts, hw_caps, source_bits, has_video, subtitle_src.as_deref());
    let note = info.note.clone();
    send_log(tx, log_dir, uid, format!("[INFO] 编码方案: {note}"));
    if let Some(aidx) = info.audio_index {
        send_log(tx, log_dir, uid, format!("[INFO] 使用音轨 #{}", aidx));
    }
    if let Some(sidx) = info.subtitle_index {
        if let Some(codec) = &info.subtitle_codec {
            send_log(tx, log_dir, uid, format!("[INFO] 保留字幕轨 #{}（{}）", sidx, codec));
        }
    }
    let preview: Vec<&str> = args.iter().take(28).map(|s| s.as_str()).collect();
    send_log(tx, log_dir, uid, format!("[DEBUG] ffmpeg {}", preview.join(" ")));

    let total_duration = if media.duration > 0.0 {
        expected_out_duration(media.duration, &opts)
    } else if opts.duration > 0.0 {
        expected_out_duration(opts.duration, &opts)
    } else {
        0.0
    };
    let outcome = run_engine(engine, &args, run_cwd.as_deref(), total_duration, cancel, paused, tx, log_dir, uid);
    finalize(outcome, cancel, &dst, tx, log_dir, uid, note)
}

#[allow(clippy::too_many_arguments)]
fn run_engine(
    engine: &FfmpegEngine,
    args: &[String],
    cwd: Option<&Path>,
    total_duration: f64,
    cancel: &Arc<AtomicBool>,
    paused: &Arc<AtomicBool>,
    tx: &Sender<TaskEvent>,
    log_dir: &Path,
    uid: u64,
) -> RunOutcome {
    let cancel2 = cancel.clone();
    let paused2 = paused.clone();
    let tx_p = tx.clone();
    let tx_l = tx.clone();
    let log_dir2 = log_dir.to_path_buf();
    engine.run_with_progress_ctl(
        args,
        cwd,
        total_duration,
        cancel2,
        paused2,
        move |u| {
            let _ = tx_p.send(TaskEvent::Progress { uid, update: u });
        },
        move |line| {
            send_log(&tx_l, &log_dir2, uid, format!("[FFMPEG] {line}"));
        },
    )
}

fn finalize(
    outcome: RunOutcome,
    cancel: &Arc<AtomicBool>,
    dst: &Path,
    tx: &Sender<TaskEvent>,
    log_dir: &Path,
    uid: u64,
    note: String,
) -> FinishInfo {
    if outcome.canceled || cancel.load(Ordering::Relaxed) {
        let _ = std::fs::remove_file(dst);
        send_log(tx, log_dir, uid, "[WARN] 任务已取消，已清理未完成文件");
        return done_info(TaskState::Canceled, "已取消".into(), note, 0, dst);
    }
    if outcome.success && dst.is_file() {
        let out_size = std::fs::metadata(dst).map(|m| m.len()).unwrap_or(0);
        send_log(
            tx,
            log_dir,
            uid,
            format!(
                "[INFO] 完成：{}（{}）",
                dst.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default(),
                crate::util::fmt_size(out_size)
            ),
        );
        done_info(TaskState::Done, String::new(), note, out_size, dst)
    } else {
        let _ = std::fs::remove_file(dst);
        let msg = if outcome.success {
            "ffmpeg 返回成功但未生成输出文件".to_string()
        } else {
            diagnose_error(&outcome)
        };
        send_log(tx, log_dir, uid, format!("[ERROR] {msg}"));
        done_info(TaskState::Failed, msg, note, 0, dst)
    }
}

fn finalize_multi(
    outcome: RunOutcome,
    cancel: &Arc<AtomicBool>,
    outputs: &[PathBuf],
    tx: &Sender<TaskEvent>,
    log_dir: &Path,
    uid: u64,
    note: String,
) -> FinishInfo {
    let first = outputs.first().cloned().unwrap_or_default();
    if outcome.canceled || cancel.load(Ordering::Relaxed) {
        for p in outputs {
            let _ = std::fs::remove_file(p);
        }
        send_log(tx, log_dir, uid, "[WARN] 任务已取消，已清理未完成文件");
        return done_info(TaskState::Canceled, "已取消".into(), note, 0, &first);
    }
    let missing: Vec<&PathBuf> = outputs.iter().filter(|p| !p.is_file()).collect();
    if outcome.success && missing.is_empty() {
        let mut total = 0u64;
        for p in outputs {
            let sz = std::fs::metadata(p).map(|m| m.len()).unwrap_or(0);
            total += sz;
            send_log(
                tx,
                log_dir,
                uid,
                format!(
                    "[INFO] 完成：{}（{}）",
                    p.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default(),
                    crate::util::fmt_size(sz)
                ),
            );
        }
        done_info(TaskState::Done, String::new(), note, total, &first)
    } else {
        for p in outputs {
            let _ = std::fs::remove_file(p);
        }
        let msg = if outcome.success {
            "ffmpeg 返回成功但部分输出文件未生成".to_string()
        } else {
            diagnose_error(&outcome)
        };
        send_log(tx, log_dir, uid, format!("[ERROR] {msg}"));
        done_info(TaskState::Failed, msg, note, 0, &first)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{EncodeOptions, TaskState};
    use crate::util::fmt_size;
    use std::process::Command;
    use std::sync::mpsc;

    fn test_ffmpeg() -> Option<PathBuf> {
        if let Ok(p) = std::env::var("FORMATFACTORY_TEST_FFMPEG") {
            let p = PathBuf::from(p);
            if p.is_file() {
                return Some(p);
            }
        }
        for cand in ["/usr/bin/ffmpeg", "/usr/local/bin/ffmpeg"] {
            let p = PathBuf::from(cand);
            if p.is_file() {
                return Some(p);
            }
        }
        None
    }

    fn ffmpeg_ok(exe: &Path, args: &[&str]) -> bool {
        matches!(
            Command::new(exe)
                .args(["-y", "-hide_banner", "-loglevel", "error"])
                .args(args)
                .status(),
            Ok(s) if s.success()
        )
    }

    fn make_task(uid: u64, src: &Path, dst: &Path, mode: Mode) -> Task {
        Task {
            uid,
            src: src.to_path_buf(),
            src_root: None,
            dst: dst.to_path_buf(),
            mode,
            options: EncodeOptions::default(),
            audio_fmt: "mp3".into(),
            image_fmt: "png".into(),
            conflict: "rename".into(),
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
        }
    }

    fn run_sync(task: Task, engine: &FfmpegEngine, log_dir: &Path, cancel_before_start: bool) -> (FinishInfo, Vec<String>) {
        let (tx, rx) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(cancel_before_start));
        let paused = Arc::new(AtomicBool::new(false));
        run_task(task, HwCaps::default(), engine.clone(), log_dir.to_path_buf(), cancel, paused, tx);
        let mut logs = Vec::new();
        loop {
            match rx.recv_timeout(std::time::Duration::from_secs(90)) {
                Ok(TaskEvent::Log { line, .. }) => logs.push(line),
                Ok(TaskEvent::Progress { .. }) => {}
                Ok(TaskEvent::Finished { finish, .. }) => return (finish, logs),
                Err(e) => panic!("等待任务结束超时/失败: {e}"),
            }
        }
    }

    fn gen_test_video(ffmpeg: &Path, video: &Path, srt: &Path) {
        assert!(
            ffmpeg_ok(ffmpeg, &[
                "-f", "lavfi", "-i", "testsrc2=size=320x240:rate=10:duration=2",
                "-f", "lavfi", "-i", "sine=frequency=440:duration=2",
                "-i", srt.to_str().unwrap(),
                "-c:v", "libx264", "-preset", "ultrafast", "-crf", "30", "-pix_fmt", "yuv420p",
                "-c:a", "aac", "-b:a", "64k",
                "-c:s", "srt", "-t", "2", video.to_str().unwrap(),
            ]),
            "生成测试视频失败"
        );
    }

    #[test]
    fn end_to_end_real_ffmpeg_jobs() {
        let Some(ffmpeg) = test_ffmpeg() else {
            return;
        };
        let tmp = std::env::temp_dir().join(format!("ffrs_tasks_e2e_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let src_dir = tmp.join("src");
        let out_dir = tmp.join("out");
        let log_dir = tmp.join("logs");
        std::fs::create_dir_all(&src_dir).unwrap();
        std::fs::create_dir_all(&out_dir).unwrap();
        std::fs::create_dir_all(&log_dir).unwrap();

        let srt = src_dir.join("sample.srt");
        std::fs::write(&srt, "1\n00:00:00,000 --> 00:00:01,800\nHello FFRS 字幕测试\n").unwrap();
        let video = src_dir.join("sample.mkv");
        gen_test_video(&ffmpeg, &video, &srt);
        let image_src = src_dir.join("sample.jpg");
        assert!(
            ffmpeg_ok(&ffmpeg, &[
                "-f", "lavfi", "-i", "color=c=0x2f7be3:s=96x64:d=1",
                "-frames:v", "1", image_src.to_str().unwrap(),
            ]),
            "生成测试图片失败"
        );

        let engine = FfmpegEngine::new(ffmpeg);

        // 1) 视频转码 + 字幕烧录（带样式与时间偏移）+ 自定义分辨率 + AAC 编码
        let mut t = make_task(101, &video, &out_dir.join("burn.mp4"), Mode::Video);
        t.options.container = "mp4".into();
        t.options.video_encoder = "h264".into();
        t.options.quality = "low".into();
        t.options.force_family = "cpu".into();
        t.options.scale_mode = "custom".into();
        t.options.width = 160;
        t.options.height = 120;
        t.options.audio_mode = "encode".into();
        t.options.audio_codec = "aac".into();
        t.options.audio_bitrate = "96k".into();
        t.options.subtitle_mode = "burn".into();
        t.options.subtitle_index = 0;
        t.options.sub_font_size = 18;
        t.options.sub_align = "bottom".into();
        t.options.sub_delay_ms = 200;
        let (fin, logs) = run_sync(t, &engine, &log_dir, false);
        assert_eq!(fin.state, TaskState::Done, "烧录任务失败: {} | {}", fin.error, logs.join("\n"));
        assert!(fin.dst.is_file() && fin.out_size > 0);
        assert!(logs.iter().any(|l| l.contains("字幕时间偏移 +200ms")), "应记录字幕偏移日志");
        let info = engine.probe(&fin.dst).unwrap();
        let v = info.main_video().expect("输出缺少视频流");
        assert_eq!((v.width, v.height), (160, 120));
        assert!(info.main_audio().is_some(), "输出缺少音频流");

        // 2) 视频转码 + 保留软字幕（MP4 mov_text）+ 复制音轨
        let mut t = make_task(102, &video, &out_dir.join("soft.mp4"), Mode::Video);
        t.options.container = "mp4".into();
        t.options.video_encoder = "h264".into();
        t.options.quality = "low".into();
        t.options.force_family = "cpu".into();
        t.options.audio_mode = "copy".into();
        t.options.subtitle_mode = "copy".into();
        t.options.subtitle_index = 0;
        let (fin, logs) = run_sync(t, &engine, &log_dir, false);
        assert_eq!(fin.state, TaskState::Done, "软字幕任务失败: {} | {}", fin.error, logs.join("\n"));
        let info = engine.probe(&fin.dst).unwrap();
        assert_eq!(info.subtitles().len(), 1, "输出应保留 1 条软字幕");
        assert_eq!(info.subtitles()[0].codec, "mov_text");

        // 3) 音频提取（MP3）
        let mut t = make_task(103, &video, &out_dir.join("audio.mp3"), Mode::Audio);
        t.audio_fmt = "mp3".into();
        t.options.audio_bitrate = "128k".into();
        let (fin, logs) = run_sync(t, &engine, &log_dir, false);
        assert_eq!(fin.state, TaskState::Done, "音频任务失败: {} | {}", fin.error, logs.join("\n"));
        let info = engine.probe(&fin.dst).unwrap();
        assert!(info.main_video().is_none(), "音频输出不应包含视频流");
        assert!(info.main_audio().is_some());
        assert!((info.duration - 2.0).abs() < 0.4, "音频时长异常: {}", info.duration);

        // 4) 图片格式转换 JPG -> PNG
        let mut t = make_task(104, &image_src, &out_dir.join("image.png"), Mode::Image);
        t.image_fmt = "png".into();
        let (fin, logs) = run_sync(t, &engine, &log_dir, false);
        assert_eq!(fin.state, TaskState::Done, "图片任务失败: {} | {}", fin.error, logs.join("\n"));
        assert!(fin.dst.is_file() && fin.out_size > 0);
        assert!(std::fs::metadata(&fin.dst).unwrap().len() > 100);

        // 5) 取消：开始时即触发取消，应返回 Canceled 且不留下半成品
        let t = make_task(105, &video, &out_dir.join("canceled.mp4"), Mode::Video);
        let (fin, logs) = run_sync(t, &engine, &log_dir, true);
        assert_eq!(fin.state, TaskState::Canceled, "取消任务状态异常: {:?} | {}", fin.state, logs.join("\n"));
        assert!(!fin.dst.exists(), "取消后应清理未完成文件");

        // 汇总证据
        println!(
            "E2E OK: burn={} soft={} audio={} image={} canceled={}",
            std::fs::metadata(out_dir.join("burn.mp4")).map(|m| fmt_size(m.len())).unwrap_or_default(),
            std::fs::metadata(out_dir.join("soft.mp4")).map(|m| fmt_size(m.len())).unwrap_or_default(),
            std::fs::metadata(out_dir.join("audio.mp3")).map(|m| fmt_size(m.len())).unwrap_or_default(),
            std::fs::metadata(out_dir.join("image.png")).map(|m| fmt_size(m.len())).unwrap_or_default(),
            fin.state.label()
        );
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn end_to_end_new_features() {
        let Some(ffmpeg) = test_ffmpeg() else {
            return;
        };
        let tmp = std::env::temp_dir().join(format!("ffrs_tasks_new_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let src_dir = tmp.join("src");
        let out_dir = tmp.join("out");
        let log_dir = tmp.join("logs");
        std::fs::create_dir_all(&src_dir).unwrap();
        std::fs::create_dir_all(&out_dir).unwrap();
        std::fs::create_dir_all(&log_dir).unwrap();
        let srt = src_dir.join("sample.srt");
        std::fs::write(&srt, "1\n00:00:00,000 --> 00:00:01,800\nHello FFRS 字幕测试\n").unwrap();
        let video = src_dir.join("sample.mkv");
        gen_test_video(&ffmpeg, &video, &srt);
        let image_src = src_dir.join("sample.jpg");
        assert!(ffmpeg_ok(&ffmpeg, &[
            "-f", "lavfi", "-i", "color=c=0x2f7be3:s=96x64:d=1",
            "-frames:v", "1", image_src.to_str().unwrap(),
        ]));
        let big_src = src_dir.join("big.png");
        assert!(ffmpeg_ok(&ffmpeg, &[
            "-f", "lavfi", "-i", "color=c=0xe35b2f:s=640x360:d=1",
            "-frames:v", "1", big_src.to_str().unwrap(),
        ]));
        let engine = FfmpegEngine::new(ffmpeg);

        // 变速 2x + 旋转 90° + 缩放 160x120（旋转后源为 240x320）
        let mut t = make_task(201, &video, &out_dir.join("fast_rot.mp4"), Mode::Video);
        t.options.video_encoder = "h264".into();
        t.options.quality = "low".into();
        t.options.force_family = "cpu".into();
        t.options.speed = 2.0;
        t.options.rotate = "90".into();
        t.options.scale_mode = "custom".into();
        t.options.width = 120;
        t.options.height = 160;
        let (fin, logs) = run_sync(t, &engine, &log_dir, false);
        assert_eq!(fin.state, TaskState::Done, "变速旋转任务失败: {} | {}", fin.error, logs.join("\n"));
        let info = engine.probe(&fin.dst).unwrap();
        let v = info.main_video().unwrap();
        assert_eq!((v.width, v.height), (120, 160));
        assert!(info.duration > 0.7 && info.duration < 1.5, "2x 变速后时长应约 1s，实际 {}", info.duration);

        // GIF 动图
        let mut t = make_task(202, &video, &out_dir.join("anim.gif"), Mode::Video);
        t.options.container = "gif".into();
        t.options.video_encoder = "gif".into();
        t.options.audio_mode = "none".into();
        let (fin, logs) = run_sync(t, &engine, &log_dir, false);
        assert_eq!(fin.state, TaskState::Done, "GIF 任务失败: {} | {}", fin.error, logs.join("\n"));
        let bytes = std::fs::read(&fin.dst).unwrap();
        assert!(bytes.len() > 100 && &bytes[..3] == b"GIF");

        // 音频裁剪 + 淡入（0.5s 起 1s）
        let mut t = make_task(203, &video, &out_dir.join("cut.mp3"), Mode::Audio);
        t.audio_fmt = "mp3".into();
        t.options.audio_bitrate = "128k".into();
        t.options.start_time = 0.5;
        t.options.duration = 1.0;
        t.options.audio_fade_in = 0.2;
        let (fin, logs) = run_sync(t, &engine, &log_dir, false);
        assert_eq!(fin.state, TaskState::Done, "音频裁剪任务失败: {} | {}", fin.error, logs.join("\n"));
        let info = engine.probe(&fin.dst).unwrap();
        assert!((info.duration - 1.0).abs() < 0.35, "裁剪后时长异常: {}", info.duration);

        // 图片缩放 + 旋转（源 96x64，旋转 90° 得 64x96，按宽 48 缩放应得 48x72）
        let mut t = make_task(204, &image_src, &out_dir.join("thumb.jpg"), Mode::Image);
        t.image_fmt = "jpg".into();
        t.options.image_width = 48;
        t.options.image_height = 0;
        t.options.image_rotate = "90".into();
        t.options.image_quality = 80;
        let (fin, logs) = run_sync(t, &engine, &log_dir, false);
        assert_eq!(fin.state, TaskState::Done, "图片缩放任务失败: {} | {}", fin.error, logs.join("\n"));
        let info = engine.probe(&fin.dst).unwrap();
        let v = info.main_video().unwrap();
        assert_eq!(v.width, 48);
        assert_eq!(v.height, 72, "旋转后 64x96 按宽 48 缩放应得 48x72");

        // 缩略图：640x360 源图 → 长边 320（320x180）
        let mut t = make_task(207, &big_src, &out_dir.join("big_thumb.png"), Mode::Image);
        t.image_fmt = "png".into();
        t.options.image_thumb = true;
        let (fin, logs) = run_sync(t, &engine, &log_dir, false);
        assert_eq!(fin.state, TaskState::Done, "缩略图任务失败: {} | {}", fin.error, logs.join("\n"));
        let info = engine.probe(&fin.dst).unwrap();
        let v = info.main_video().unwrap();
        assert_eq!((v.width, v.height), (320, 180), "缩略图长边应为 320");
        assert!(fin.encoder_note.contains("缩略图"), "任务说明应标明缩略图: {}", fin.encoder_note);

        // 提取字幕 SRT
        let mut t = make_task(205, &video, &out_dir.join("sub.srt"), Mode::Subtitle);
        t.options.subtitle_index = 0;
        let (fin, logs) = run_sync(t, &engine, &log_dir, false);
        assert_eq!(fin.state, TaskState::Done, "字幕提取任务失败: {} | {}", fin.error, logs.join("\n"));
        let text = std::fs::read_to_string(&fin.dst).unwrap();
        assert!(text.contains("Hello FFRS"), "SRT 内容异常: {text}");
        assert!(text[..text.len().min(40)].contains("-->"), "SRT 应为带时间轴的字幕: {text}");

        // 重名跳过策略
        let existing = out_dir.join("exists.png");
        std::fs::write(&existing, b"KEEP").unwrap();
        let mut t = make_task(206, &image_src, &existing, Mode::Image);
        t.image_fmt = "png".into();
        t.conflict = "skip".into();
        let (fin, _logs) = run_sync(t, &engine, &log_dir, false);
        assert_eq!(fin.state, TaskState::Skipped);
        assert_eq!(std::fs::read(&existing).unwrap(), b"KEEP");

        let _ = std::fs::remove_dir_all(&tmp);
    }
}
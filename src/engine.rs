//! ffmpeg / ffprobe 引擎：定位、硬件编码检测、媒体探测、字幕抽取、任务执行与进度解析。

use crate::config::{AppConfig, AppPaths};
use crate::model::{HwCaps, MediaInfo, StreamInfo};
use serde_json::Value;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

#[derive(Clone, Debug, Default)]
pub struct ProgressUpdate {
    pub percent: f32,
    pub out_time: f64,
    pub speed: String,
    pub speed_value: f64,
    pub fps: f32,
    pub eta: Option<f64>,
    pub out_size: u64,
    pub frame: u64,
}

#[derive(Clone, Debug, Default)]
pub struct RunOutcome {
    pub code: i32,
    pub success: bool,
    pub canceled: bool,
    pub stderr_tail: Vec<String>,
    pub spawn_error: Option<String>,
}

#[derive(Clone, Debug)]
pub struct FfmpegEngine {
    pub ffmpeg: PathBuf,
    pub ffprobe: Option<PathBuf>,
}

pub fn configure_hidden(cmd: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
}

fn exe_name(base: &str) -> String {
    if cfg!(windows) {
        format!("{base}.exe")
    } else {
        base.to_string()
    }
}

pub fn find_ffmpeg(paths: &AppPaths, cfg: &AppConfig) -> Option<PathBuf> {
    if !cfg.ffmpeg.trim().is_empty() {
        let p = PathBuf::from(cfg.ffmpeg.trim());
        if p.is_file() {
            return Some(p);
        }
    }
    if let Ok(envp) = std::env::var("FORMATFACTORY_FFMPEG") {
        let p = PathBuf::from(envp.trim());
        if p.is_file() {
            return Some(p);
        }
    }
    let name = exe_name("ffmpeg");
    // 1) ffmpeg.ini（原版兼容）
    for ini in [
        paths.program_dir.join("ffmpeg.ini"),
        paths.root.join("ffmpeg.ini"),
        paths.legacy_program_dir().join("ffmpeg.ini"),
    ] {
        if let Ok(text) = std::fs::read_to_string(&ini) {
            let base = ini.parent().unwrap_or(Path::new("."));
            for line in text.lines() {
                let t = line.trim();
                if t.is_empty() || t.starts_with('#') || t.starts_with(';') {
                    continue;
                }
                let val = if let Some((k, v)) = t.split_once('=') {
                    if k.trim().eq_ignore_ascii_case("ffmpeg") {
                        v.trim().trim_matches('"')
                    } else {
                        continue;
                    }
                } else {
                    t.trim_matches('"')
                };
                let p = PathBuf::from(val);
                let p = if p.is_absolute() { p } else { base.join(p) };
                if p.is_file() {
                    return Some(p);
                }
            }
        }
    }
    // 2) 程序目录/根目录常见布局
    let mut cands = vec![
        paths.program_dir.join("引擎").join(&name),
        paths.program_dir.join(&name),
        paths.program_dir.join("ffmpeg").join(&name),
        paths.program_dir.join("ffmpeg").join("bin").join(&name),
        paths.program_dir.join("bin").join(&name),
        paths.root.join("程序").join("引擎").join(&name),
        paths.root.join(&name),
        paths.root.join("bin").join(&name),
        paths.root.join("ffmpeg").join("bin").join(&name),
    ];
    if let Some(parent) = paths.root.parent() {
        cands.push(parent.join("新格式工厂").join("程序").join("引擎").join(&name));
        cands.push(parent.join("新格式工厂").join("程序").join("ffmpeg").join(&name));
    }
    for c in cands {
        if c.is_file() {
            return Some(c);
        }
    }
    // 3) PATH
    if let Some(path_var) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path_var) {
            let p = dir.join(&name);
            if p.is_file() {
                return Some(p);
            }
        }
    }
    None
}

impl FfmpegEngine {
    pub fn new(ffmpeg: PathBuf) -> Self {
        let probe_name = exe_name("ffprobe");
        let ffprobe = ffmpeg
            .parent()
            .map(|d| d.join(&probe_name))
            .filter(|p| p.is_file());
        Self { ffmpeg, ffprobe }
    }

    fn run_capture(&self, program: &Path, args: &[String]) -> Result<(i32, String, String), String> {
        let mut cmd = Command::new(program);
        configure_hidden(&mut cmd);
        cmd.args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let out = cmd.output().map_err(|e| format!("无法启动 {}：{e}", program.display()))?;
        let code = out.status.code().unwrap_or(-1);
        let stdout = String::from_utf8_lossy(&out.stdout).to_string();
        let stderr = String::from_utf8_lossy(&out.stderr).to_string();
        Ok((code, stdout, stderr))
    }

    fn run_capture_timeout(
        &self,
        program: &Path,
        args: &[String],
        timeout: Duration,
    ) -> Result<(i32, String, String), String> {
        let mut cmd = Command::new(program);
        configure_hidden(&mut cmd);
        cmd.args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = cmd.spawn().map_err(|e| format!("无法启动 {}：{e}", program.display()))?;
        let start = Instant::now();
        loop {
            match child.try_wait() {
                Ok(Some(_)) => break,
                Ok(None) => {
                    if start.elapsed() > timeout {
                        let _ = child.kill();
                        let _ = child.wait();
                        return Ok((-999, String::new(), "TIMEOUT".into()));
                    }
                    thread::sleep(Duration::from_millis(20));
                }
                Err(e) => return Err(format!("等待进程失败：{e}")),
            }
        }
        let out = child.wait_with_output().map_err(|e| format!("读取输出失败：{e}"))?;
        let code = out.status.code().unwrap_or(-1);
        Ok((
            code,
            String::from_utf8_lossy(&out.stdout).to_string(),
            String::from_utf8_lossy(&out.stderr).to_string(),
        ))
    }

    pub fn detect_hwaccel(&self) -> HwCaps {
        let mut caps = HwCaps::default();
        let Ok((_, enc_out, _)) = self.run_capture(
            &self.ffmpeg,
            &["-hide_banner".into(), "-encoders".into()],
        ) else {
            return caps;
        };
        let has = |name: &str| -> bool {
            enc_out
                .lines()
                .any(|l| l.split_whitespace().nth(1).map(|x| x == name).unwrap_or(false))
        };
        let families: [(&str, &[&str]); 4] = [
            ("nvenc", &["h264_nvenc", "hevc_nvenc", "av1_nvenc"]),
            ("amf", &["h264_amf", "hevc_amf", "av1_amf"]),
            ("qsv", &["h264_qsv", "hevc_qsv", "av1_qsv"]),
            ("mf", &["h264_mf", "hevc_mf"]),
        ];
        for (fam, names) in families {
            let mut ok_list = Vec::new();
            for enc in names {
                if !has(enc) {
                    continue;
                }
                let args: Vec<String> = vec![
                    "-hide_banner".into(),
                    "-v".into(),
                    "error".into(),
                    "-f".into(),
                    "lavfi".into(),
                    "-i".into(),
                    "color=c=black:s=256x144:d=0.2".into(),
                    "-frames:v".into(),
                    "2".into(),
                    "-pix_fmt".into(),
                    "yuv420p".into(),
                    "-c:v".into(),
                    (*enc).into(),
                    "-f".into(),
                    "null".into(),
                    "-".into(),
                ];
                if let Ok((code, _, _)) = self.run_capture_timeout(&self.ffmpeg, &args, Duration::from_secs(6)) {
                    if code == 0 {
                        ok_list.push((*enc).to_string());
                    }
                }
            }
            match fam {
                "nvenc" => caps.nvenc = ok_list,
                "amf" => caps.amf = ok_list,
                "qsv" => caps.qsv = ok_list,
                "mf" => caps.mf = ok_list,
                _ => {}
            }
        }
        caps
    }

    pub fn probe(&self, path: &Path) -> Result<MediaInfo, String> {
        let src = path.to_string_lossy().to_string();
        let size = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
        if let Some(probe) = &self.ffprobe {
            let args: Vec<String> = vec![
                "-v".into(),
                "error".into(),
                "-print_format".into(),
                "json".into(),
                "-show_format".into(),
                "-show_streams".into(),
                src.clone(),
            ];
            if let Ok((code, stdout, _)) = self.run_capture_timeout(probe, &args, Duration::from_secs(20)) {
                if code == 0 {
                    if let Ok(info) = parse_ffprobe_json(&stdout, &src, size) {
                        if !info.streams.is_empty() {
                            return Ok(info);
                        }
                    }
                }
            }
        }
        // 回退：解析 ffmpeg -i 的 stderr
        let args: Vec<String> = vec!["-hide_banner".into(), "-i".into(), src.clone()];
        let (_, _, stderr) = self.run_capture(&self.ffmpeg, &args)?;
        let info = parse_ffmpeg_stderr(&stderr, &src, size);
        if info.streams.is_empty() && info.duration <= 0.0 {
            let tail: String = stderr.lines().rev().take(4).collect::<Vec<_>>().into_iter().rev().collect::<Vec<_>>().join(" | ");
            Err(if tail.trim().is_empty() { "无法识别该媒体文件".into() } else { tail })
        } else {
            Ok(info)
        }
    }

    pub fn extract_subtitle(&self, src: &Path, index: usize, out: &Path) -> Result<(), String> {
        self.extract_subtitle_to(src, index, out, "ass")
    }

    /// 抽取指定字幕轨并转成文本字幕格式（codec: "ass" 用于烧录，或 "srt" 用于导出）。
    pub fn extract_subtitle_to(&self, src: &Path, index: usize, out: &Path, codec: &str) -> Result<(), String> {
        if let Some(parent) = out.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let args: Vec<String> = vec![
            "-y".into(),
            "-hide_banner".into(),
            "-loglevel".into(),
            "error".into(),
            "-i".into(),
            src.to_string_lossy().to_string(),
            "-map".into(),
            format!("0:s:{index}"),
            "-c:s".into(),
            codec.to_string(),
            out.to_string_lossy().to_string(),
        ];
        let (code, _, stderr) = self.run_capture(&self.ffmpeg, &args)?;
        if code == 0 && out.is_file() && std::fs::metadata(out).map(|m| m.len() > 0).unwrap_or(false) {
            Ok(())
        } else {
            let msg = stderr.lines().rev().take(3).collect::<Vec<_>>().into_iter().rev().collect::<Vec<_>>().join(" | ");
            Err(if msg.trim().is_empty() { format!("字幕抽取失败（退出码 {code}）") } else { msg })
        }
    }

    /// 执行 ffmpeg，实时解析 `-progress pipe:1` 输出。
    /// 进度与日志回调在执行线程里串行调用；取消时由看门狗杀掉整个进程树。
    pub fn run_with_progress<FP, FL>(
        &self,
        args: &[String],
        cwd: Option<&Path>,
        total_duration: f64,
        cancel: Arc<AtomicBool>,
        on_progress: FP,
        on_log: FL,
    ) -> RunOutcome
    where
        FP: FnMut(ProgressUpdate),
        FL: FnMut(String),
    {
        self.run_with_progress_ctl(args, cwd, total_duration, cancel, Arc::new(AtomicBool::new(false)), on_progress, on_log)
    }

    /// 支持暂停/继续的执行入口：paused 置位时挂起 ffmpeg 进程树，取消时仍可杀掉。
    pub fn run_with_progress_ctl<FP, FL>(
        &self,
        args: &[String],
        cwd: Option<&Path>,
        total_duration: f64,
        cancel: Arc<AtomicBool>,
        paused: Arc<AtomicBool>,
        mut on_progress: FP,
        mut on_log: FL,
    ) -> RunOutcome
    where
        FP: FnMut(ProgressUpdate),
        FL: FnMut(String),
    {
        let mut cmd = Command::new(&self.ffmpeg);
        configure_hidden(&mut cmd);
        cmd.args([
            "-hide_banner",
            "-nostdin",
            "-loglevel",
            "warning",
            "-nostats",
            "-stats_period",
            "0.3",
            "-progress",
            "pipe:1",
        ]);
        cmd.args(args);
        if let Some(dir) = cwd {
            cmd.current_dir(dir);
        }
        cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut child = match cmd.spawn() {
            Ok(c) => c,
            Err(e) => {
                return RunOutcome {
                    code: -1,
                    success: false,
                    canceled: false,
                    stderr_tail: vec![],
                    spawn_error: Some(format!("无法启动 ffmpeg：{e}")),
                }
            }
        };
        let pid = child.id();
        let stdout = child.stdout.take();
        let stderr = child.stderr.take();
        let (line_tx, line_rx) = mpsc::channel::<(u8, String)>();
        let mut readers = Vec::new();
        if let Some(out) = stdout {
            let tx = line_tx.clone();
            readers.push(thread::spawn(move || {
                let reader = BufReader::new(out);
                for line in reader.lines().map_while(Result::ok) {
                    let _ = tx.send((0, line));
                }
            }));
        }
        if let Some(err) = stderr {
            let tx = line_tx.clone();
            readers.push(thread::spawn(move || {
                let reader = BufReader::new(err);
                for line in reader.lines().map_while(Result::ok) {
                    let _ = tx.send((1, line));
                }
            }));
        }
        drop(line_tx);

        let done = Arc::new(AtomicBool::new(false));
        let done_wd = done.clone();
        let cancel_wd = cancel.clone();
        let paused_wd = paused.clone();
        let watchdog = thread::spawn(move || {
            let mut was_paused = false;
            while !done_wd.load(Ordering::Relaxed) {
                if cancel_wd.load(Ordering::Relaxed) {
                    kill_process_tree(pid);
                    break;
                }
                let now_paused = paused_wd.load(Ordering::Relaxed);
                if now_paused != was_paused {
                    set_process_paused(pid, now_paused);
                    was_paused = now_paused;
                }
                thread::sleep(Duration::from_millis(30));
            }
        });

        let mut stderr_tail: Vec<String> = Vec::new();
        let mut out_time: f64 = 0.0;
        let mut speed_str = String::new();
        let mut speed_val: f64 = 0.0;
        let mut fps_val: f32 = 0.0;
        let mut out_size: u64 = 0;
        let mut frame: u64 = 0;
        let mut last_pct: f32 = 0.0;

        while let Ok((tag, raw_line)) = line_rx.recv() {
            if tag == 0 {
                // stdout: key=value 进度字段
                if let Some((k, v)) = raw_line.split_once('=') {
                    let k = k.trim();
                    let v = v.trim();
                    match k {
                        "out_time_us" | "out_time_ms" => {
                            if let Ok(us) = v.parse::<f64>() {
                                out_time = us / 1_000_000.0;
                            }
                        }
                        "out_time" => {
                            if let Some(sec) = parse_hms(v) {
                                out_time = sec;
                            }
                        }
                        "speed" => {
                            speed_str = v.trim_end_matches('x').to_string();
                            speed_val = speed_str.parse::<f64>().unwrap_or(0.0);
                        }
                        "fps" => {
                            fps_val = v.parse::<f32>().unwrap_or(0.0);
                        }
                        "total_size" => {
                            out_size = v.parse::<u64>().unwrap_or(0);
                        }
                        "frame" => {
                            frame = v.parse::<u64>().unwrap_or(0);
                        }
                        "progress" => {
                            let pct = if total_duration > 0.0 {
                                let raw = (out_time / total_duration * 100.0) as f32;
                                let ceiling = if v == "end" { 100.0 } else { 99.5 };
                                raw.clamp(0.0, ceiling)
                            } else if v == "end" {
                                100.0
                            } else {
                                last_pct
                            };
                            last_pct = pct;
                            let eta = if speed_val > 0.0 && total_duration > out_time {
                                Some(((total_duration - out_time) / speed_val).max(0.0))
                            } else {
                                None
                            };
                            on_progress(ProgressUpdate {
                                percent: pct,
                                out_time,
                                speed: if speed_str.is_empty() {
                                    String::new()
                                } else {
                                    format!("{speed_str}x")
                                },
                                speed_value: speed_val,
                                fps: fps_val,
                                eta,
                                out_size,
                                frame,
                            });
                        }
                        _ => {}
                    }
                }
            } else {
                let line = raw_line.trim_end().to_string();
                if line.trim().is_empty() {
                    continue;
                }
                stderr_tail.push(line.clone());
                if stderr_tail.len() > 300 {
                    stderr_tail.remove(0);
                }
                on_log(line);
            }
        }
        for h in readers {
            let _ = h.join();
        }
        let status = child.wait();
        done.store(true, Ordering::Relaxed);
        let _ = watchdog.join();
        let canceled = cancel.load(Ordering::Relaxed);
        let (code, success) = match status {
            Ok(s) => (s.code().unwrap_or(-1), s.success()),
            Err(_) => (-1, false),
        };
        if canceled {
            let _ = kill_process_tree(pid);
        }
        RunOutcome {
            code,
            success: success && !canceled,
            canceled,
            stderr_tail,
            spawn_error: None,
        }
    }
}

#[cfg(windows)]
fn set_process_paused(pid: u32, paused: bool) -> bool {
    use std::ffi::c_void;
    // 只显式链接 kernel32（Rust 标准库本来就依赖它），
    // NtSuspendProcess / NtResumeProcess 用 GetProcAddress 从已加载的 ntdll 动态取，
    // 避免交叉编译环境缺少 libntdll.a 时链接失败。
    #[link(name = "kernel32")]
    extern "system" {
        fn OpenProcess(access: u32, inherit: i32, pid: u32) -> *mut c_void;
        fn CloseHandle(h: *mut c_void) -> i32;
        fn GetModuleHandleW(name: *const u16) -> *mut c_void;
        fn GetProcAddress(module: *mut c_void, name: *const u8) -> *mut c_void;
    }
    const PROCESS_SUSPEND_RESUME: u32 = 0x0800;
    unsafe {
        let h = OpenProcess(PROCESS_SUSPEND_RESUME, 0, pid);
        if h.is_null() {
            return false;
        }
        let ntdll_name: Vec<u16> = "ntdll.dll".encode_utf16().chain(std::iter::once(0)).collect();
        let ntdll = GetModuleHandleW(ntdll_name.as_ptr());
        let sym: &[u8] = if paused {
            b"NtSuspendProcess\0"
        } else {
            b"NtResumeProcess\0"
        };
        let proc = if ntdll.is_null() {
            std::ptr::null_mut()
        } else {
            GetProcAddress(ntdll, sym.as_ptr())
        };
        if proc.is_null() {
            CloseHandle(h);
            return false;
        }
        let f: unsafe extern "system" fn(*mut c_void) -> i32 = std::mem::transmute(proc);
        f(h);
        CloseHandle(h);
        true
    }
}

#[cfg(not(windows))]
fn set_process_paused(pid: u32, paused: bool) -> bool {
    let sig = if paused { "-STOP" } else { "-CONT" };
    Command::new("kill")
        .arg(sig)
        .arg(pid.to_string())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

fn parse_hms(s: &str) -> Option<f64> {
    let parts: Vec<&str> = s.trim().split(':').collect();
    if parts.len() != 3 {
        return None;
    }
    let h: f64 = parts[0].parse().ok()?;
    let m: f64 = parts[1].parse().ok()?;
    let sec: f64 = parts[2].parse().ok()?;
    Some(h * 3600.0 + m * 60.0 + sec)
}

fn kill_process_tree(pid: u32) {
    #[cfg(windows)]
    {
        let mut cmd = Command::new("taskkill");
        configure_hidden(&mut cmd);
        let _ = cmd
            .args(["/F", "/T", "/PID", &pid.to_string()])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    #[cfg(not(windows))]
    {
        let _ = Command::new("kill")
            .args(["-9", &pid.to_string()])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
}

fn parse_fps_ratio(s: &str) -> f64 {
    if let Some((a, b)) = s.split_once('/') {
        let n: f64 = a.parse().unwrap_or(0.0);
        let d: f64 = b.parse().unwrap_or(0.0);
        if d > 0.0 {
            return n / d;
        }
    }
    s.parse().unwrap_or(0.0)
}

fn bits_from_pix_fmt(pix: &str) -> u8 {
    let p = pix.to_ascii_lowercase();
    if p.contains("12") {
        12
    } else if p.contains("10") || p.contains("p010") || p.contains("p016") {
        10
    } else {
        8
    }
}

fn parse_ffprobe_json(text: &str, src: &str, size: u64) -> Result<MediaInfo, String> {
    let val: Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
    let mut info = MediaInfo {
        path: src.to_string(),
        size,
        ..Default::default()
    };
    if let Some(fmt) = val.get("format") {
        info.duration = fmt
            .get("duration")
            .and_then(|x| x.as_str())
            .and_then(|s| s.parse::<f64>().ok())
            .unwrap_or(0.0);
        info.format_name = fmt
            .get("format_name")
            .and_then(|x| x.as_str())
            .unwrap_or("")
            .to_string();
        if let Some(sz) = fmt.get("size").and_then(|x| x.as_str()).and_then(|s| s.parse::<u64>().ok()) {
            if info.size == 0 {
                info.size = sz;
            }
        }
        info.bit_rate = fmt
            .get("bit_rate")
            .and_then(|x| x.as_str())
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or(0);
    }
    if let Some(arr) = val.get("streams").and_then(|x| x.as_array()) {
        for st in arr {
            let kind = st.get("codec_type").and_then(|x| x.as_str()).unwrap_or("");
            if kind != "video" && kind != "audio" && kind != "subtitle" {
                continue;
            }
            if kind == "video" {
                let attached = st
                    .get("disposition")
                    .and_then(|d| d.get("attached_pic"))
                    .and_then(|x| x.as_i64())
                    .unwrap_or(0);
                if attached == 1 {
                    continue;
                }
            }
            let codec = st.get("codec_name").and_then(|x| x.as_str()).unwrap_or("").to_string();
            let pix_fmt = st.get("pix_fmt").and_then(|x| x.as_str()).unwrap_or("").to_string();
            let width = st.get("width").and_then(|x| x.as_u64()).unwrap_or(0) as u32;
            let height = st.get("height").and_then(|x| x.as_u64()).unwrap_or(0) as u32;
            let fps = st
                .get("avg_frame_rate")
                .and_then(|x| x.as_str())
                .filter(|s| *s != "0/0")
                .or_else(|| st.get("r_frame_rate").and_then(|x| x.as_str()))
                .map(parse_fps_ratio)
                .unwrap_or(0.0);
            let bits = st
                .get("bits_per_raw_sample")
                .and_then(|x| x.as_str())
                .and_then(|s| s.parse::<u8>().ok())
                .filter(|b| *b > 0)
                .unwrap_or_else(|| if kind == "video" { bits_from_pix_fmt(&pix_fmt) } else { 0 });
            let tags = st.get("tags");
            let language = tags
                .and_then(|t| t.get("language"))
                .and_then(|x| x.as_str())
                .unwrap_or("")
                .to_string();
            let title = tags
                .and_then(|t| t.get("title"))
                .and_then(|x| x.as_str())
                .unwrap_or("")
                .to_string();
            let channels = st.get("channels").and_then(|x| x.as_u64()).unwrap_or(0) as u32;
            let index = st.get("index").and_then(|x| x.as_u64()).unwrap_or(0) as usize;
            let bit_rate = st
                .get("bit_rate")
                .and_then(|x| x.as_str())
                .and_then(|s| s.parse::<u64>().ok())
                .unwrap_or(0);
            let str_field = |key: &str| -> String {
                st.get(key).and_then(|x| x.as_str()).unwrap_or("").to_string()
            };
            let sample_rate = st
                .get("sample_rate")
                .and_then(|x| x.as_str())
                .and_then(|s| s.parse::<u32>().ok())
                .unwrap_or(0);
            info.streams.push(StreamInfo {
                index,
                kind: kind.to_string(),
                codec,
                pix_fmt,
                width,
                height,
                fps,
                bits,
                language,
                title,
                channels,
                bit_rate,
                profile: str_field("profile"),
                sample_rate,
                color_space: str_field("color_space"),
                color_transfer: str_field("color_transfer"),
                color_primaries: str_field("color_primaries"),
            });
        }
    }
    Ok(info)
}

fn parse_ffmpeg_stderr(text: &str, src: &str, size: u64) -> MediaInfo {
    let mut info = MediaInfo {
        path: src.to_string(),
        size,
        ..Default::default()
    };
    let mut current_stream: Option<usize> = None;
    let mut in_metadata = false;
    for raw in text.lines() {
        let line = raw.trim_end();
        let t = line.trim();
        if t.is_empty() {
            continue;
        }
        if t.starts_with("Duration:") {
            let rest = t.trim_start_matches("Duration:").trim();
            if let Some(dur) = rest.split(',').next() {
                if let Some(sec) = parse_hms(dur.trim()) {
                    info.duration = sec;
                }
            }
            if let Some(pos) = rest.to_ascii_lowercase().find("bitrate:") {
                let after = &rest[pos + 8..];
                let num: String = after.chars().skip_while(|c| c.is_whitespace()).take_while(|c| c.is_ascii_digit()).collect();
                if let Ok(kb) = num.parse::<u64>() {
                    info.bit_rate = kb * 1000;
                }
            }
            continue;
        }
        if t.starts_with("Input #0,") && info.format_name.is_empty() {
            if let Some((_, right)) = t.split_once(',') {
                let name = right.split(" from ").next().unwrap_or("").trim();
                info.format_name = name.to_string();
            }
            continue;
        }
        if t.starts_with("Stream #0:") {
            in_metadata = false;
            current_stream = None;
            let rest = t.trim_start_matches("Stream #0:");
            let Some(colon) = rest.find(':') else { continue };
            let idx_part = rest[..colon].trim();
            let digit_len = idx_part.chars().take_while(|c| c.is_ascii_digit()).count();
            let index = idx_part[..digit_len].parse::<usize>().unwrap_or(info.streams.len());
            let mut language = String::new();
            let after_idx = idx_part[digit_len..].trim();
            if after_idx.starts_with('(') {
                if let Some(end) = after_idx.find(')') {
                    let lang = &after_idx[1..end];
                    if !lang.is_empty() && lang.len() <= 12 {
                        language = lang.to_string();
                    }
                }
            }
            let rest2 = rest[colon + 1..].trim();
            let mut after_lang = rest2;
            if after_lang.starts_with('(') {
                if let Some(end) = after_lang.find(')') {
                    let lang = &after_lang[1..end];
                    if language.is_empty() && !lang.contains(':') && lang.len() <= 12 {
                        language = lang.to_string();
                    }
                    after_lang = after_lang[end + 1..].trim();
                }
            }
            let (kind, after) = if let Some(p) = after_lang.find("Video:") {
                ("video", &after_lang[p + 6..])
            } else if let Some(p) = after_lang.find("Audio:") {
                ("audio", &after_lang[p + 6..])
            } else if let Some(p) = after_lang.find("Subtitle:") {
                ("subtitle", &after_lang[p + 9..])
            } else {
                continue;
            };
            if kind == "video" && after_lang.contains("attached pic") {
                continue;
            }
            let codec = after
                .trim_start()
                .split(|c: char| c.is_whitespace() || c == ',' || c == '(')
                .next()
                .unwrap_or("")
                .trim()
                .to_string();
            let mut pix_fmt = String::new();
            let mut width = 0u32;
            let mut height = 0u32;
            let mut fps = 0.0f64;
            let mut channels = 0u32;
            let mut sample_rate = 0u32;
            let mut profile = String::new();
            if let Some(pstart) = after.find('(') {
                if let Some(pend_rel) = after[pstart + 1..].find(')') {
                    let inner = &after[pstart + 1..pstart + 1 + pend_rel];
                    if !inner.is_empty() && inner.len() <= 24 && !inner.contains('(') && !inner.contains(':') {
                        profile = inner.trim().to_string();
                    }
                }
            }
            let low_after = after.to_ascii_lowercase();
            let mut color_space = String::new();
            let mut color_transfer = String::new();
            let mut color_primaries = String::new();
            if low_after.contains("smpte2084") {
                color_transfer = "smpte2084".into();
            } else if low_after.contains("arib-std-b67") {
                color_transfer = "arib-std-b67".into();
            } else if kind == "video" && low_after.contains("bt709") {
                color_transfer = "bt709".into();
            }
            if kind == "video" && low_after.contains("bt2020") {
                color_primaries = "bt2020".into();
                color_space = if low_after.contains("bt2020nc") { "bt2020nc".into() } else { "bt2020c".into() };
            } else if kind == "video" && low_after.contains("bt709") {
                color_primaries = "bt709".into();
                color_space = "bt709".into();
            }
            if kind == "audio" && !low_after.contains("hz") {
                // 保持 0，由 tokens 解析
            }
            let tokens: Vec<&str> = after.split_whitespace().collect();
            for (i, tok) in tokens.iter().enumerate() {
                if pix_fmt.is_empty() {
                    let low = tok.to_ascii_lowercase();
                    if low.contains("yuv") || low.contains("rgb") || low.contains("gray") || low.contains("gbr") || low.contains("p010") {
                        pix_fmt = tok.trim_matches(|c| c == ',' || c == '(' || c == ')').to_string();
                    }
                }
                if width == 0 {
                    let clean = tok.trim_matches(|c| c == ',' || c == '[' || c == ']');
                    if let Some((a, b)) = clean.split_once('x') {
                        if let (Ok(w), Ok(h)) = (a.parse::<u32>(), b.parse::<u32>()) {
                            if w >= 8 && h >= 8 && w <= 16384 && h <= 16384 {
                                width = w;
                                height = h;
                            }
                        }
                    }
                }
                if fps == 0.0 && tok.starts_with("fps") && i > 0 {
                    fps = tokens[i - 1]
                        .trim_matches(|c| c == ',' || c == 'p')
                        .parse::<f64>()
                        .unwrap_or(0.0);
                }
                if sample_rate == 0 && tok.eq_ignore_ascii_case("Hz") && i > 0 {
                    sample_rate = tokens[i - 1].parse::<u32>().unwrap_or(0);
                }
            }
            if kind == "audio" {
                let low = after.to_ascii_lowercase();
                channels = if low.contains("7.1") {
                    8
                } else if low.contains("5.1") {
                    6
                } else if low.contains("quad") {
                    4
                } else if low.contains("stereo") {
                    2
                } else if low.contains("mono") {
                    1
                } else {
                    0
                };
            }
            let bits = if kind == "video" { bits_from_pix_fmt(&pix_fmt) } else { 0 };
            let stream = StreamInfo {
                index,
                kind: kind.to_string(),
                codec,
                pix_fmt,
                width,
                height,
                fps,
                bits,
                language,
                title: String::new(),
                channels,
                bit_rate: 0,
                profile,
                sample_rate,
                color_space,
                color_transfer,
                color_primaries,
            };
            info.streams.push(stream);
            current_stream = Some(info.streams.len() - 1);
            continue;
        }
        if t.starts_with("Metadata:") {
            in_metadata = true;
            continue;
        }
        if in_metadata {
            if let Some(idx) = current_stream {
                if let Some((k, v)) = t.split_once(':') {
                    let k = k.trim();
                    let v = v.trim();
                    if k.eq_ignore_ascii_case("title") {
                        if let Some(s) = info.streams.get_mut(idx) {
                            s.title = v.to_string();
                        }
                    } else if k.eq_ignore_ascii_case("language") {
                        if let Some(s) = info.streams.get_mut(idx) {
                            if s.language.is_empty() {
                                s.language = v.to_string();
                            }
                        }
                    }
                }
                continue;
            }
        }
    }
    if info.duration <= 0.0 {
        // 有些单流文件只在流行显示时长
        // 不再二次扫描；交给 worker 使用 0 时长处理
    }
    info
}

pub fn diagnose_error(outcome: &RunOutcome) -> String {
    if let Some(e) = &outcome.spawn_error {
        return e.clone();
    }
    let joined = outcome.stderr_tail.join("\n").to_ascii_lowercase();
    let base = if joined.contains("no space left on device") {
        "磁盘空间不足，无法写出输出文件"
    } else if joined.contains("permission denied") {
        "没有访问权限（输出目录不可写或文件被占用）"
    } else if joined.contains("no such file or directory") {
        "找不到文件或路径"
    } else if joined.contains("invalid data found") || joined.contains("could not find codec parameters") {
        "文件损坏或不是受支持的媒体格式"
    } else if joined.contains("unknown encoder") || joined.contains("encoder") && joined.contains("not found") {
        "当前 ffmpeg 不支持所选的编码器"
    } else if joined.contains("unknown decoder") || joined.contains("decoder") && joined.contains("not found") {
        "当前 ffmpeg 不支持源文件的解码格式"
    } else if joined.contains("error opening output") || joined.contains("could not open file") {
        "无法创建输出文件"
    } else if joined.contains("conversion failed") || joined.contains("error while opening encoder") {
        "编码器初始化失败（可能是硬件编码器不可用）"
    } else if joined.contains("invalid argument") {
        "ffmpeg 参数被拒绝（滤镜、字幕或所选编码器可能不兼容）"
    } else if joined.contains("subtitle") && joined.contains("error") {
        "字幕处理失败（字幕轨格式异常或烧录滤镜失败）"
    } else {
        match outcome.code {
            1 => "ffmpeg 执行失败",
            2 => "ffmpeg 参数错误",
            128 => "ffmpeg 无法初始化编码器",
            _ => "ffmpeg 执行失败",
        }
    };
    let last = outcome
        .stderr_tail
        .iter()
        .rev()
        .find(|l| !l.trim().is_empty())
        .map(|s| s.trim().to_string())
        .unwrap_or_default();
    if last.is_empty() || joined.contains("no space left on device") && !last.is_empty() && last.len() > 100 {
        format!("{base}（退出码 {}）", outcome.code)
    } else {
        let short: String = last.chars().take(120).collect();
        format!("{base}（退出码 {}）：{short}", outcome.code)
    }
}

static LOG_LOCK: Mutex<()> = Mutex::new(());

pub fn append_daily_log(log_dir: &Path, line: &str) {
    let _guard = LOG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let _ = std::fs::create_dir_all(log_dir);
    let day = chrono::Local::now().format("%Y%m%d").to_string();
    let path = log_dir.join(format!("运行日志-{day}.txt"));
    use std::io::Write;
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(f, "{line}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_ffmpeg_stderr_basic() {
        let sample = r#"
Input #0, matroska,webm, from 'demo.mkv':
  Duration: 00:01:23.45, start: 0.000000, bitrate: 1200 kb/s
  Stream #0:0: Video: h264 (High), yuv420p10le(tv, progressive), 1920x1080, 30 fps, 30 tbr, 1k tbn
  Stream #0:1(jpn): Audio: aac (LC), 48000 Hz, stereo, fltp (default)
    Metadata:
      title           : 日语原声
  Stream #0:2(chi): Subtitle: ass (ssa)
"#;
        let info = parse_ffmpeg_stderr(sample, "demo.mkv", 1234);
        assert!((info.duration - 83.45).abs() < 0.01);
        assert_eq!(info.streams.len(), 3);
        let v = info.main_video().unwrap();
        assert_eq!(v.codec, "h264");
        assert_eq!(v.width, 1920);
        assert_eq!(v.height, 1080);
        assert_eq!(v.bits, 10);
        assert!((v.fps - 30.0).abs() < 0.01);
        let a = info.main_audio().unwrap();
        assert_eq!(a.codec, "aac");
        assert_eq!(a.channels, 2);
        assert_eq!(a.language, "jpn");
        let s = info.subtitles();
        assert_eq!(s.len(), 1);
        assert_eq!(s[0].codec, "ass");
    }

    #[test]
    fn probe_real_ffmpeg_if_available() {
        if !Path::new("/usr/bin/ffmpeg").is_file() {
            return;
        }
        let tmp = std::env::temp_dir().join("ffrs_engine_probe_test");
        let _ = std::fs::create_dir_all(&tmp);
        let wav = tmp.join("t.wav");
        let gen = Command::new("/usr/bin/ffmpeg")
            .args([
                "-y", "-hide_banner", "-loglevel", "error", "-f", "lavfi", "-i", "sine=frequency=440:duration=1",
                "-c:a", "pcm_s16le", wav.to_str().unwrap(),
            ])
            .status();
        if !matches!(gen, Ok(s) if s.success()) {
            return;
        }
        let eng = FfmpegEngine::new(PathBuf::from("/usr/bin/ffmpeg"));
        let info = eng.probe(&wav).unwrap();
        assert!(!info.audios().is_empty());
        assert!((info.duration - 1.0).abs() < 0.2);
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
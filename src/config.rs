//! 路径与配置持久化（对应原版 paths.pyc / config.pyc 的布局与容错）。

use crate::model::{EncodeOptions, Preset};
use serde::{Deserialize, Serialize};
use std::fs::File;
use std::io::Write;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug)]
pub struct AppPaths {
    pub root: PathBuf,
    pub program_dir: PathBuf,
    pub config_dir: PathBuf,
    pub config_file: PathBuf,
    pub log_dir: PathBuf,
    pub default_output_dir: PathBuf,
}

impl AppPaths {
    pub fn resolve() -> Self {
        let exe_dir = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|x| x.to_path_buf()))
            .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));
        if let Ok(home) = std::env::var("FORMATFACTORY_HOME") {
            if !home.trim().is_empty() {
                let root = PathBuf::from(home);
                let program_dir = root.join("程序");
                return Self::from_root(root, program_dir);
            }
        }
        let is_program_dir = exe_dir.file_name().map(|n| n == "程序").unwrap_or(false);
        let root = if is_program_dir {
            exe_dir.parent().map(|p| p.to_path_buf()).unwrap_or_else(|| exe_dir.clone())
        } else {
            exe_dir.clone()
        };
        let sub_program = root.join("程序");
        let program_dir = if sub_program.is_dir() { sub_program } else { exe_dir };
        Self::from_root(root, program_dir)
    }

    pub fn from_root(root: PathBuf, program_dir: PathBuf) -> Self {
        let config_dir = root.join("配置");
        let config_file = config_dir.join("配置.json");
        let log_dir = root.join("日志");
        let default_output_dir = root.join("FFOutput");
        Self {
            root,
            program_dir,
            config_dir,
            config_file,
            log_dir,
            default_output_dir,
        }
    }

    pub fn legacy_program_dir(&self) -> PathBuf {
        self.root.join("程序")
    }

    /// 上一版有效配置的备份；主配置损坏或丢失时回退读取它。
    pub fn backup_file(&self) -> PathBuf {
        self.config_dir.join("配置.bak")
    }
}

fn default_three() -> usize {
    3
}
fn default_true() -> bool {
    true
}
fn default_window() -> [f32; 2] {
    [1180.0, 760.0]
}
fn default_audio_fmt() -> String {
    "mp3".into()
}
fn default_image_fmt() -> String {
    "jpg".into()
}
fn default_after_action() -> String {
    "none".into()
}
fn default_conflict() -> String {
    "rename".into()
}
fn default_template() -> String {
    "{name}".into()
}
fn default_theme() -> String {
    "paper".into()
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct DefaultOptions {
    pub video: EncodeOptions,
    /// 默认音频输出参数（格式键仍由 `AppConfig::audio_fmt` 保存）。
    pub audio: EncodeOptions,
    /// 默认图片输出参数（格式键仍由 `AppConfig::image_fmt` 保存）。
    pub image: EncodeOptions,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    pub version: u32,
    pub output_dir: String,
    #[serde(default = "default_three")]
    pub max_parallel: usize,
    #[serde(default)]
    pub auto_open: bool,
    #[serde(default = "default_true")]
    pub keep_structure: bool,
    #[serde(default = "default_after_action")]
    pub after_action: String,
    #[serde(default = "default_window")]
    pub window_size: [f32; 2],
    /// 上次退出时的窗口左上角（逻辑点）。None 表示首次启动居中。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window_pos: Option<[f32; 2]>,
    #[serde(default = "default_theme")]
    pub theme: String,
    #[serde(default)]
    pub ffmpeg: String,
    #[serde(default = "default_audio_fmt")]
    pub audio_fmt: String,
    #[serde(default = "default_image_fmt")]
    pub image_fmt: String,
    #[serde(default = "default_conflict")]
    pub conflict_mode: String,
    #[serde(default = "default_template")]
    pub naming_template: String,
    #[serde(default)]
    pub presets: Vec<Preset>,
    #[serde(default)]
    pub defaults: DefaultOptions,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            version: 1,
            output_dir: String::new(),
            max_parallel: 3,
            auto_open: false,
            keep_structure: true,
            after_action: "none".into(),
            window_size: [1180.0, 760.0],
            window_pos: None,
            theme: default_theme(),
            ffmpeg: String::new(),
            audio_fmt: "mp3".into(),
            image_fmt: "jpg".into(),
            conflict_mode: "rename".into(),
            naming_template: "{name}".into(),
            presets: Vec::new(),
            defaults: DefaultOptions::default(),
        }
    }
}

impl AppConfig {
    pub fn with_paths(paths: &AppPaths) -> Self {
        let mut c = Self::default();
        c.output_dir = paths.default_output_dir.to_string_lossy().to_string();
        c
    }

    pub fn output_path(&self, paths: &AppPaths) -> PathBuf {
        if self.output_dir.trim().is_empty() {
            paths.default_output_dir.clone()
        } else {
            PathBuf::from(&self.output_dir)
        }
    }

    pub fn clamp(&mut self) {
        self.max_parallel = self.max_parallel.clamp(1, 8);
        self.window_size[0] = self.window_size[0].clamp(900.0, 3840.0);
        self.window_size[1] = self.window_size[1].clamp(560.0, 2160.0);
        if let Some(pos) = self.window_pos {
            if !pos[0].is_finite() || !pos[1].is_finite() || pos[0].abs() > 1_000_000.0 || pos[1].abs() > 1_000_000.0 {
                self.window_pos = None;
            }
        }
        if self.audio_fmt.is_empty() {
            self.audio_fmt = "mp3".into();
        }
        if self.image_fmt.is_empty() {
            self.image_fmt = "jpg".into();
        }
        if !["none", "open_dir", "shutdown"].contains(&self.after_action.as_str()) {
            self.after_action = "none".into();
        }
        self.theme = crate::theme::AppTheme::from_key(&self.theme).key().to_string();
        if !["rename", "overwrite", "skip", "timestamp"].contains(&self.conflict_mode.as_str()) {
            self.conflict_mode = "rename".into();
        }
        if self.naming_template.trim().is_empty() {
            self.naming_template = "{name}".into();
        }
        for p in self.presets.iter_mut() {
            p.name = p.name.trim().to_string();
            p.options.speed = p.options.speed.clamp(0.1, 8.0);
        }
        self.presets.retain(|p| !p.name.is_empty());
    }

    pub fn load(paths: &AppPaths) -> Self {
        let mut cfg = Self::with_paths(paths);
        // 主配置 -> 上一版备份 -> 旧版位置。损坏的文件改名留档后再继续尝试下一个候选。
        let candidates = [
            paths.config_file.clone(),
            paths.backup_file(),
            paths.root.join("config.json"),
            paths.root.join("配置.json"),
        ];
        for p in candidates {
            match read_config_value(&p) {
                ConfigFileState::Missing => continue,
                ConfigFileState::Valid(v) => {
                    cfg.merge_value(&v, paths);
                    break;
                }
                ConfigFileState::Broken(_) => {
                    let _ = quarantine_broken_file(&p);
                    continue;
                }
            }
        }
        if cfg.output_dir.trim().is_empty() {
            cfg.output_dir = paths.default_output_dir.to_string_lossy().to_string();
        }
        cfg.clamp();
        cfg
    }

    fn merge_value(&mut self, v: &serde_json::Value, paths: &AppPaths) {
        let Some(obj) = v.as_object() else { return };
        if let Some(x) = obj.get("version").and_then(|x| x.as_u64()) {
            self.version = x as u32;
        }
        if let Some(x) = obj.get("output_dir").and_then(|x| x.as_str()) {
            self.output_dir = x.to_string();
        }
        if let Some(x) = obj.get("max_parallel").and_then(|x| x.as_u64()) {
            self.max_parallel = x as usize;
        }
        if let Some(x) = obj.get("auto_open").and_then(|x| x.as_bool()) {
            self.auto_open = x;
        }
        if let Some(x) = obj.get("keep_structure").and_then(|x| x.as_bool()) {
            self.keep_structure = x;
        }
        if let Some(x) = obj.get("after_action").and_then(|x| x.as_str()) {
            self.after_action = x.to_string();
        }
        if let Some(arr) = obj.get("window_size").and_then(|x| x.as_array()) {
            if arr.len() == 2 {
                let w = arr[0].as_f64().unwrap_or(self.window_size[0] as f64);
                let h = arr[1].as_f64().unwrap_or(self.window_size[1] as f64);
                self.window_size = [w as f32, h as f32];
            }
        }
        if let Some(arr) = obj.get("window_pos").and_then(|x| x.as_array()) {
            if arr.len() == 2 {
                if let (Some(x), Some(y)) = (arr[0].as_f64(), arr[1].as_f64()) {
                    self.window_pos = Some([x as f32, y as f32]);
                }
            }
        }
        if let Some(x) = obj.get("theme").and_then(|x| x.as_str()) {
            self.theme = x.to_string();
        }
        if let Some(x) = obj.get("ffmpeg").and_then(|x| x.as_str()) {
            self.ffmpeg = x.to_string();
        }
        if let Some(x) = obj.get("audio_fmt").and_then(|x| x.as_str()) {
            self.audio_fmt = x.to_string();
        }
        if let Some(x) = obj.get("image_fmt").and_then(|x| x.as_str()) {
            self.image_fmt = x.to_string();
        }
        if let Some(x) = obj.get("conflict_mode").and_then(|x| x.as_str()) {
            self.conflict_mode = x.to_string();
        }
        if let Some(x) = obj.get("naming_template").and_then(|x| x.as_str()) {
            self.naming_template = x.to_string();
        }
        if let Some(arr) = obj.get("presets").and_then(|x| x.as_array()) {
            let mut list = Vec::new();
            for it in arr {
                if let Ok(p) = serde_json::from_value::<Preset>(it.clone()) {
                    list.push(p);
                }
            }
            self.presets = list;
        }
        if let Some(def) = obj.get("defaults").and_then(|x| x.as_object()) {
            if let Some(video) = def.get("video") {
                if let Ok(vopt) = serde_json::from_value::<EncodeOptions>(video.clone()) {
                    self.defaults.video = vopt;
                }
            }
            if let Some(audio) = def.get("audio") {
                if let Ok(aopt) = serde_json::from_value::<EncodeOptions>(audio.clone()) {
                    self.defaults.audio = aopt;
                }
            }
            if let Some(image) = def.get("image") {
                if let Ok(iopt) = serde_json::from_value::<EncodeOptions>(image.clone()) {
                    self.defaults.image = iopt;
                }
            }
        }
        if self.output_dir.is_empty() {
            self.output_dir = paths.default_output_dir.to_string_lossy().to_string();
        }
    }

    pub fn save(&self, paths: &AppPaths) -> Result<(), String> {
        std::fs::create_dir_all(&paths.config_dir).map_err(|e| format!("无法创建配置目录：{e}"))?;
        let text = serde_json::to_string_pretty(self).map_err(|e| format!("序列化配置失败：{e}"))?;
        let tmp = paths.config_file.with_extension("json.tmp");
        if let Err(e) = write_synced_file(&tmp, text.as_bytes()) {
            let _ = std::fs::remove_file(&tmp);
            return Err(format!("写入配置临时文件失败：{e}"));
        }
        // 只有当现有主配置是有效配置时才滚动备份，避免拿坏文件覆盖上一版好备份。
        if let Err(e) = update_backup_from_current(paths) {
            let _ = std::fs::remove_file(&tmp);
            return Err(e);
        }
        if let Err(e) = atomic_replace(&tmp, &paths.config_file) {
            let _ = std::fs::remove_file(&tmp);
            return Err(format!("保存配置失败：{e}"));
        }
        Ok(())
    }

    pub fn restore_defaults(&mut self, paths: &AppPaths) {
        let preserve_out = self.output_dir.clone();
        let preserve_ff = self.ffmpeg.clone();
        let preserve_window = self.window_size;
        let preserve_window_pos = self.window_pos;
        let preserve_theme = self.theme.clone();
        let preserve_parallel = self.max_parallel;
        let preserve_auto = self.auto_open;
        let preserve_struct = self.keep_structure;
        let preserve_action = self.after_action.clone();
        let preserve_conflict = self.conflict_mode.clone();
        let preserve_tpl = self.naming_template.clone();
        let preserve_presets = self.presets.clone();
        *self = Self::default();
        self.conflict_mode = preserve_conflict;
        self.naming_template = preserve_tpl;
        self.presets = preserve_presets;
        self.output_dir = if preserve_out.is_empty() {
            paths.default_output_dir.to_string_lossy().to_string()
        } else {
            preserve_out
        };
        self.ffmpeg = preserve_ff;
        self.window_size = preserve_window;
        self.window_pos = preserve_window_pos;
        self.theme = preserve_theme;
        self.max_parallel = preserve_parallel;
        self.auto_open = preserve_auto;
        self.keep_structure = preserve_struct;
        self.after_action = preserve_action;
    }

    pub fn factory_reset_file(paths: &AppPaths) {
        let _ = std::fs::remove_file(&paths.config_file);
        let _ = std::fs::remove_file(paths.backup_file());
        let _ = std::fs::remove_file(paths.config_file.with_extension("json.tmp"));
        let _ = std::fs::remove_file(paths.backup_file().with_extension("bak.tmp"));
    }
}

enum ConfigFileState {
    Missing,
    Valid(serde_json::Value),
    Broken(String),
}

fn read_config_value(path: &Path) -> ConfigFileState {
    if !path.is_file() {
        return ConfigFileState::Missing;
    }
    let bytes = match std::fs::read(path) {
        Ok(b) => b,
        Err(e) => return ConfigFileState::Broken(format!("读取失败：{e}")),
    };
    let text = match String::from_utf8(bytes) {
        Ok(t) => t,
        Err(_) => return ConfigFileState::Broken("不是有效的 UTF-8 文本".into()),
    };
    match serde_json::from_str::<serde_json::Value>(&text) {
        Ok(v) if v.is_object() => ConfigFileState::Valid(v),
        Ok(_) => ConfigFileState::Broken("顶层不是 JSON 对象".into()),
        Err(e) => ConfigFileState::Broken(format!("JSON 解析失败：{e}")),
    }
}

fn broken_archive_path(path: &Path) -> PathBuf {
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("配置");
    let ext = path.extension().and_then(|s| s.to_str());
    for n in 1..=9999 {
        let name = match (n, ext) {
            (1, Some(ext)) => format!("{stem}.broken.{ext}"),
            (1, None) => format!("{stem}.broken"),
            (_, Some(ext)) => format!("{stem}.broken.{n}.{ext}"),
            (_, None) => format!("{stem}.broken.{n}"),
        };
        let cand = parent.join(name);
        if !cand.exists() {
            return cand;
        }
    }
    parent.join(format!("{stem}.broken.9999"))
}

fn quarantine_broken_file(path: &Path) -> Option<PathBuf> {
    let dst = broken_archive_path(path);
    std::fs::rename(path, &dst).ok().map(|_| dst)
}

fn write_synced_file(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut f = File::create(path)?;
    f.write_all(bytes)?;
    f.sync_all()?;
    Ok(())
}

#[cfg(windows)]
fn atomic_replace(tmp: &Path, dst: &Path) -> std::io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    #[link(name = "kernel32")]
    extern "system" {
        fn MoveFileExW(lp_existing_file_name: *const u16, lp_new_file_name: *const u16, dw_flags: u32) -> i32;
    }
    const MOVEFILE_REPLACE_EXISTING: u32 = 0x1;
    const MOVEFILE_WRITE_THROUGH: u32 = 0x8;
    let from: Vec<u16> = tmp.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
    let to: Vec<u16> = dst.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
    let ok = unsafe {
        MoveFileExW(
            from.as_ptr(),
            to.as_ptr(),
            MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
        )
    };
    if ok == 0 {
        Err(std::io::Error::last_os_error())
    } else {
        Ok(())
    }
}

#[cfg(not(windows))]
fn atomic_replace(tmp: &Path, dst: &Path) -> std::io::Result<()> {
    std::fs::rename(tmp, dst)
}

fn update_backup_from_current(paths: &AppPaths) -> Result<(), String> {
    if !paths.config_file.is_file() {
        return Ok(());
    }
    if !matches!(read_config_value(&paths.config_file), ConfigFileState::Valid(_)) {
        return Ok(());
    }
    let old_bytes =
        std::fs::read(&paths.config_file).map_err(|e| format!("读取现有配置以创建备份失败：{e}"))?;
    let backup = paths.backup_file();
    let bak_tmp = backup.with_extension("bak.tmp");
    if let Err(e) = write_synced_file(&bak_tmp, &old_bytes) {
        let _ = std::fs::remove_file(&bak_tmp);
        return Err(format!("写入配置备份失败：{e}"));
    }
    if let Err(e) = atomic_replace(&bak_tmp, &backup) {
        let _ = std::fs::remove_file(&bak_tmp);
        return Err(format!("更新配置备份失败：{e}"));
    }
    Ok(())
}

/// 把窗口矩形 `[x, y, w, h]`（逻辑点）校正回可用显示器范围。
/// 返回 None 表示当前位置已经可用；显示器列表为空或输入非法时也返回 None。
pub fn normalize_window_rect(window: [f32; 4], monitors: &[[f32; 4]]) -> Option<[f32; 4]> {
    if !window.iter().all(|v| v.is_finite()) || window[2] <= 0.0 || window[3] <= 0.0 {
        return None;
    }
    let valid: Vec<[f32; 4]> = monitors
        .iter()
        .copied()
        .filter(|m| m.iter().all(|v| v.is_finite()) && m[2] > 0.0 && m[3] > 0.0)
        .collect();
    if valid.is_empty() {
        return None;
    }
    let (wx, wy, ww, wh) = (window[0], window[1], window[2], window[3]);
    let overlap = |m: &[f32; 4]| -> (f32, f32) {
        let x0 = wx.max(m[0]);
        let x1 = (wx + ww).min(m[0] + m[2]);
        let y0 = wy.max(m[1]);
        let y1 = (wy + wh).min(m[1] + m[3]);
        ((x1 - x0).max(0.0), (y1 - y0).max(0.0))
    };
    let fully_inside = valid.iter().any(|m| {
        wx >= m[0] - 2.0
            && wy >= m[1] - 2.0
            && wx + ww <= m[0] + m[2] + 2.0
            && wy + wh <= m[1] + m[3] + 2.0
    });
    if fully_inside {
        return None;
    }
    // 窗口若跨屏但顶栏在其中一块屏上有足够大且完整的可见区域，也视为可操作。
    let usable_topbar = valid.iter().any(|m| {
        let x0 = wx.max(m[0]);
        let x1 = (wx + ww).min(m[0] + m[2]);
        let vis_w = (x1 - x0).max(0.0);
        vis_w >= ww.min(320.0)
            && wy >= m[1] - 2.0
            && wy + 48.0 <= m[1] + m[3] + 2.0
            && ww <= m[2] + 2.0
            && wh <= m[3] + 2.0
    });
    if usable_topbar {
        return None;
    }
    let (cx, cy) = (wx + ww * 0.5, wy + wh * 0.5);
    let best = valid
        .iter()
        .max_by(|a, b| {
            let (aw, ah) = overlap(a);
            let (bw, bh) = overlap(b);
            let ia = aw * ah;
            let ib = bw * bh;
            if (ia - ib).abs() > 0.5 {
                return ia.partial_cmp(&ib).unwrap_or(std::cmp::Ordering::Equal);
            }
            let da = {
                let dx = cx - (a[0] + a[2] * 0.5);
                let dy = cy - (a[1] + a[3] * 0.5);
                dx * dx + dy * dy
            };
            let db = {
                let dx = cx - (b[0] + b[2] * 0.5);
                let dy = cy - (b[1] + b[3] * 0.5);
                dx * dx + dy * dy
            };
            // 距离越小越优先（max_by 里反转比较方向）
            db.partial_cmp(&da).unwrap_or(std::cmp::Ordering::Equal)
        })
        .unwrap();
    let new_w = ww.min(best[2]);
    let new_h = wh.min(best[3]);
    let max_x = (best[0] + best[2] - new_w).max(best[0]);
    let max_y = (best[1] + best[3] - new_h).max(best[1]);
    let x = wx.clamp(best[0], max_x);
    let y = wy.clamp(best[1], max_y);
    let out = [x, y, new_w, new_h];
    if (0..4).all(|i| (out[i] - window[i]).abs() < 0.5) {
        None
    } else {
        Some(out)
    }
}

pub fn ensure_dirs(paths: &AppPaths) {
    let _ = std::fs::create_dir_all(&paths.config_dir);
    let _ = std::fs::create_dir_all(&paths.log_dir);
    let _ = std::fs::create_dir_all(&paths.default_output_dir);
}

pub fn config_dir_display(p: &Path) -> String {
    p.to_string_lossy().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_paths(tag: &str) -> AppPaths {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!(
            "ff_cfg_test_{tag}_{}_{nanos}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        let paths = AppPaths::from_root(root.clone(), root.join("程序"));
        std::fs::create_dir_all(&paths.config_dir).unwrap();
        paths
    }

    #[test]
    fn save_keeps_previous_config_as_backup() {
        let paths = temp_paths("backup");
        let mut c = AppConfig::with_paths(&paths);
        c.max_parallel = 2;
        c.window_pos = Some([120.5, 88.0]);
        c.save(&paths).unwrap();
        assert!(paths.config_file.is_file());
        assert!(!paths.backup_file().exists());
        assert!(!paths.config_file.with_extension("json.tmp").exists());

        c.max_parallel = 6;
        c.window_pos = Some([200.0, 140.0]);
        c.save(&paths).unwrap();
        let main: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&paths.config_file).unwrap()).unwrap();
        assert_eq!(main["max_parallel"].as_u64(), Some(6));
        assert_eq!(main["window_pos"][0].as_f64(), Some(200.0));
        let bak: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(paths.backup_file()).unwrap()).unwrap();
        assert_eq!(bak["max_parallel"].as_u64(), Some(2));
        assert_eq!(bak["window_pos"][0].as_f64(), Some(120.5));
        assert!(!paths.config_file.with_extension("json.tmp").exists());
        assert!(!paths.backup_file().with_extension("bak.tmp").exists());

        let loaded = AppConfig::load(&paths);
        assert_eq!(loaded.max_parallel, 6);
        assert_eq!(loaded.window_pos, Some([200.0, 140.0]));
        let _ = std::fs::remove_dir_all(&paths.root);
    }

    #[test]
    fn broken_primary_is_quarantined_and_backup_is_loaded() {
        let paths = temp_paths("broken_primary");
        let mut c = AppConfig::with_paths(&paths);
        c.max_parallel = 2;
        c.save(&paths).unwrap();
        c.max_parallel = 5;
        c.save(&paths).unwrap();
        std::fs::write(&paths.config_file, "{ 坏掉的 json").unwrap();

        let loaded = AppConfig::load(&paths);
        assert_eq!(loaded.max_parallel, 2);
        assert!(!paths.config_file.exists());
        let broken = paths.config_dir.join("配置.broken.json");
        assert_eq!(std::fs::read_to_string(&broken).unwrap(), "{ 坏掉的 json");
        assert!(paths.backup_file().is_file());
        let _ = std::fs::remove_dir_all(&paths.root);
    }

    #[test]
    fn repeated_broken_files_get_unique_archive_names() {
        let paths = temp_paths("broken_unique");
        std::fs::write(&paths.config_file, "[]").unwrap();
        let _ = AppConfig::load(&paths);
        assert!(paths.config_dir.join("配置.broken.json").is_file());

        std::fs::write(&paths.config_file, "\"not-an-object\"").unwrap();
        let _ = AppConfig::load(&paths);
        assert!(paths.config_dir.join("配置.broken.2.json").is_file());
        assert_eq!(
            std::fs::read_to_string(paths.config_dir.join("配置.broken.json")).unwrap(),
            "[]"
        );
        let _ = std::fs::remove_dir_all(&paths.root);
    }

    #[test]
    fn missing_primary_loads_backup_and_broken_backup_falls_back_to_defaults() {
        let paths = temp_paths("backup_fallback");
        std::fs::write(
            paths.backup_file(),
            r#"{"max_parallel":7,"window_pos":[10.0,20.0]}"#,
        )
        .unwrap();
        let loaded = AppConfig::load(&paths);
        assert_eq!(loaded.max_parallel, 7);
        assert_eq!(loaded.window_pos, Some([10.0, 20.0]));
        assert!(paths.backup_file().is_file());

        let paths2 = temp_paths("backup_broken");
        std::fs::write(paths2.backup_file(), "{oops").unwrap();
        let loaded2 = AppConfig::load(&paths2);
        assert_eq!(loaded2.max_parallel, 3);
        assert_eq!(loaded2.window_pos, None);
        assert!(paths2.config_dir.join("配置.broken.bak").is_file());
        let _ = std::fs::remove_dir_all(&paths.root);
        let _ = std::fs::remove_dir_all(&paths2.root);
    }

    #[test]
    fn saving_after_broken_primary_does_not_clobber_good_backup() {
        let paths = temp_paths("keep_backup");
        let mut c = AppConfig::with_paths(&paths);
        c.max_parallel = 2;
        c.save(&paths).unwrap();
        c.max_parallel = 5;
        c.save(&paths).unwrap();
        std::fs::write(&paths.config_file, "{broken").unwrap();

        let mut loaded = AppConfig::load(&paths);
        assert_eq!(loaded.max_parallel, 2);
        loaded.max_parallel = 7;
        loaded.save(&paths).unwrap();

        let bak: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(paths.backup_file()).unwrap()).unwrap();
        assert_eq!(bak["max_parallel"].as_u64(), Some(2));
        let again = AppConfig::load(&paths);
        assert_eq!(again.max_parallel, 7);
        let _ = std::fs::remove_dir_all(&paths.root);
    }

    #[test]
    fn invalid_window_pos_is_dropped() {
        let paths = temp_paths("bad_pos");
        std::fs::write(&paths.config_file, r#"{"window_pos":"oops","window_size":[1180,760]}"#).unwrap();
        let loaded = AppConfig::load(&paths);
        assert_eq!(loaded.window_pos, None);

        std::fs::write(
            &paths.config_file,
            r#"{"window_pos":[1e30,-1e30],"window_size":[1180,760]}"#,
        )
        .unwrap();
        let loaded = AppConfig::load(&paths);
        assert_eq!(loaded.window_pos, None);
        let _ = std::fs::remove_dir_all(&paths.root);
    }

    #[test]
    fn normalize_window_rect_handles_onscreen_offscreen_and_multimonitor() {
        let primary = [0.0, 0.0, 1920.0, 1080.0];
        assert_eq!(normalize_window_rect([100.0, 80.0, 1180.0, 760.0], &[primary]), None);
        assert_eq!(
            normalize_window_rect(
                [2000.0, 100.0, 1180.0, 760.0],
                &[primary, [1920.0, 0.0, 1920.0, 1080.0]]
            ),
            None
        );
        assert_eq!(
            normalize_window_rect([2500.0, 100.0, 1180.0, 760.0], &[primary]),
            Some([740.0, 100.0, 1180.0, 760.0])
        );
        assert_eq!(
            normalize_window_rect([100.0, -300.0, 1180.0, 760.0], &[primary]),
            Some([100.0, 0.0, 1180.0, 760.0])
        );
        assert_eq!(
            normalize_window_rect([-1100.0, 100.0, 1180.0, 760.0], &[primary]),
            Some([0.0, 100.0, 1180.0, 760.0])
        );
        assert_eq!(
            normalize_window_rect(
                [-1800.0, 100.0, 1180.0, 760.0],
                &[[-1920.0, 0.0, 1920.0, 1080.0], primary]
            ),
            None
        );
        assert_eq!(
            normalize_window_rect([100.0, 100.0, 3840.0, 2160.0], &[primary]),
            Some([0.0, 0.0, 1920.0, 1080.0])
        );
        assert_eq!(normalize_window_rect([100.0, 100.0, 1180.0, 760.0], &[]), None);
        assert_eq!(normalize_window_rect([f32::NAN, 0.0, 1180.0, 760.0], &[primary]), None);
    }
}
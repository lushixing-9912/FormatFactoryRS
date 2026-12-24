//! 任务队列持久化：退出/修改时保存，下次启动恢复未完成任务。

use crate::model::{EncodeOptions, Mode, Task, TaskState};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Serialize, Deserialize)]
struct TaskRecord {
    uid: u64,
    src: PathBuf,
    #[serde(default)]
    src_root: Option<PathBuf>,
    dst: PathBuf,
    mode: Mode,
    #[serde(default)]
    options: EncodeOptions,
    #[serde(default)]
    audio_fmt: String,
    #[serde(default = "default_image_fmt")]
    image_fmt: String,
    #[serde(default = "default_conflict")]
    conflict: String,
    state: TaskState,
    #[serde(default)]
    percent: f32,
    #[serde(default)]
    total_duration: f64,
    #[serde(default)]
    out_size: u64,
    #[serde(default)]
    encoder_note: String,
    #[serde(default)]
    error: String,
    #[serde(default)]
    started_at: Option<f64>,
    #[serde(default)]
    finished_at: Option<f64>,
}

fn default_image_fmt() -> String {
    "jpg".into()
}
fn default_conflict() -> String {
    "rename".into()
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct QueueFile {
    version: u32,
    tasks: Vec<TaskRecord>,
}

pub fn queue_file_path(config_dir: &Path) -> PathBuf {
    config_dir.join("队列.json")
}

pub fn save_queue(path: &Path, tasks: &[Task]) -> Result<(), String> {
    let records: Vec<TaskRecord> = tasks
        .iter()
        .map(|t| TaskRecord {
            uid: t.uid,
            src: t.src.clone(),
            src_root: t.src_root.clone(),
            dst: t.dst.clone(),
            mode: t.mode,
            options: t.options.clone(),
            audio_fmt: t.audio_fmt.clone(),
            image_fmt: t.image_fmt.clone(),
            conflict: if t.conflict.is_empty() { "rename".into() } else { t.conflict.clone() },
            state: t.state,
            percent: t.percent,
            total_duration: t.total_duration,
            out_size: t.out_size,
            encoder_note: t.encoder_note.clone(),
            error: t.error.clone(),
            started_at: t.started_at,
            finished_at: t.finished_at,
        })
        .collect();
    let file = QueueFile { version: 1, tasks: records };
    let text = serde_json::to_string_pretty(&file).map_err(|e| format!("序列化任务队列失败：{e}"))?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("创建队列目录失败：{e}"))?;
    }
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, text.as_bytes()).map_err(|e| format!("写入任务队列失败：{e}"))?;
    if path.exists() {
        let _ = std::fs::remove_file(path);
    }
    std::fs::rename(&tmp, path).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        format!("保存任务队列失败：{e}")
    })
}

pub fn load_queue(path: &Path) -> Vec<Task> {
    let Ok(text) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    let Ok(file) = serde_json::from_str::<QueueFile>(&text) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for r in file.tasks {
        let mut state = r.state;
        let mut percent = r.percent.clamp(0.0, 100.0);
        let mut out_size = r.out_size;
        let mut error = r.error;
        let mut encoder_note = r.encoder_note;
        let mut started_at = r.started_at;
        let mut finished_at = r.finished_at;
        let mut total_duration = r.total_duration;
        if state.is_busy() {
            // 上次退出时还在跑的任务：恢复为等待，重新开始
            state = TaskState::Wait;
            percent = 0.0;
            out_size = 0;
            error.clear();
            encoder_note.clear();
            started_at = None;
            finished_at = None;
            total_duration = 0.0;
        } else if state == TaskState::Done && !r.dst.is_file() {
            // 输出文件已被移走/删除，重新排队
            state = TaskState::Wait;
            percent = 0.0;
            out_size = 0;
            error.clear();
            encoder_note.clear();
            started_at = None;
            finished_at = None;
        } else if matches!(state, TaskState::Failed | TaskState::Canceled | TaskState::Skipped) {
            percent = 0.0;
            started_at = None;
            finished_at = None;
        }
        out.push(Task {
            uid: r.uid,
            src: r.src,
            src_root: r.src_root,
            dst: r.dst,
            mode: r.mode,
            options: r.options,
            audio_fmt: if r.audio_fmt.is_empty() { "mp3".into() } else { r.audio_fmt },
            image_fmt: if r.image_fmt.is_empty() { "jpg".into() } else { r.image_fmt },
            conflict: if r.conflict.is_empty() { "rename".into() } else { r.conflict },
            paused: false,
            state,
            percent,
            speed: String::new(),
            fps: 0.0,
            eta: None,
            out_time: 0.0,
            total_duration,
            out_size,
            source_bits: 8,
            media: None,
            encoder_note,
            error,
            log: Vec::new(),
            started_at,
            finished_at,
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::EncodeOptions;

    fn sample_task(uid: u64, dst: PathBuf, state: TaskState) -> Task {
        Task {
            uid,
            src: PathBuf::from(format!("C:/in/{uid}.mp4")),
            src_root: None,
            dst,
            mode: Mode::Video,
            options: EncodeOptions { speed: 1.5, crop_w: 640, crop_h: 360, ..Default::default() },
            audio_fmt: "mp3".into(),
            image_fmt: "jpg".into(),
            conflict: "skip".into(),
            paused: false,
            state,
            percent: 50.0,
            speed: "1.2x".into(),
            fps: 30.0,
            eta: Some(3.0),
            out_time: 2.0,
            total_duration: 4.0,
            out_size: 1234,
            source_bits: 8,
            media: None,
            encoder_note: "note".into(),
            error: if state == TaskState::Failed { "boom".into() } else { String::new() },
            log: vec!["log".into()],
            started_at: Some(1.0),
            finished_at: Some(2.0),
        }
    }

    #[test]
    fn queue_roundtrip_restores_unfinished_as_wait() {
        let dir = std::env::temp_dir().join(format!("ffrs_queue_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("队列.json");
        let done_file = dir.join("done.mp4");
        std::fs::write(&done_file, b"ok").unwrap();
        let tasks = vec![
            sample_task(1, done_file.clone(), TaskState::Done),
            sample_task(2, dir.join("running.mp4"), TaskState::Running),
            sample_task(3, dir.join("missing.mp4"), TaskState::Done),
            sample_task(4, dir.join("failed.mp4"), TaskState::Failed),
        ];
        save_queue(&path, &tasks).unwrap();
        let loaded = load_queue(&path);
        assert_eq!(loaded.len(), 4);
        assert_eq!(loaded[0].state, TaskState::Done);
        assert_eq!(loaded[0].options.speed, 1.5);
        assert_eq!(loaded[0].conflict, "skip");
        assert_eq!(loaded[1].state, TaskState::Wait);
        assert_eq!(loaded[1].percent, 0.0);
        assert_eq!(loaded[2].state, TaskState::Wait, "已不存在的 Done 输出应重新排队");
        assert_eq!(loaded[3].state, TaskState::Failed);
        assert_eq!(loaded[3].error, "boom");
        assert!(loaded.iter().all(|t| t.log.is_empty()));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
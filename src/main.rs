#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod app;
mod archive;
mod archive_ui;
mod config;
mod dialogs;
mod engine;
mod fonts;
mod icon;
mod model;
mod presets;
mod queue;
mod tasks;
mod theme;
mod ui;
mod util;

use std::sync::Arc;

fn main() -> eframe::Result<()> {
    let paths = config::AppPaths::resolve();
    config::ensure_dirs(&paths);
    let cfg = config::AppConfig::load(&paths);
    let icon = icon::app_icon();
    // 命令行：普通文件作为待转换任务；--archive <压缩包> 打开解压页；--compress <路径...> 打开压缩页
    let mut startup_files: Vec<std::path::PathBuf> = Vec::new();
    let mut startup_archive: Option<std::path::PathBuf> = None;
    let mut startup_compress: Vec<std::path::PathBuf> = Vec::new();
    let mut args = std::env::args().skip(1).peekable();
    while let Some(a) = args.next() {
        match a.as_str() {
            "--archive" => {
                if let Some(p) = args.next() {
                    let p = std::path::PathBuf::from(p);
                    if p.exists() {
                        startup_archive = Some(p);
                    }
                }
            }
            "--compress" => {
                while let Some(p) = args.peek() {
                    if p.starts_with('-') {
                        break;
                    }
                    let p = std::path::PathBuf::from(args.next().unwrap());
                    if p.exists() {
                        startup_compress.push(p);
                    }
                }
            }
            other if !other.starts_with('-') => {
                let p = std::path::PathBuf::from(other);
                if p.exists() {
                    startup_files.push(p);
                }
            }
            _ => {}
        }
    }
    let saved_pos = cfg.window_pos;
    let mut viewport = eframe::egui::ViewportBuilder::default()
        .with_title("格式工厂 · Rust 版")
        .with_inner_size(cfg.window_size)
        .with_min_inner_size([940.0, 600.0])
        // 去掉系统标题栏：标题 / 最小化 / 最大化 / 关闭全部并入应用自己的顶栏，窗口成为一个整体
        .with_decorations(false)
        .with_app_id("formatfactory-rs")
        .with_icon(Arc::new(icon));
    if let Some(pos) = saved_pos {
        viewport = viewport.with_position(eframe::egui::pos2(pos[0], pos[1]));
    }
    let options = eframe::NativeOptions {
        viewport,
        centered: saved_pos.is_none(),
        persist_window: false,
        ..Default::default()
    };
    eframe::run_native(
        "FormatFactory",
        options,
        Box::new(move |cc| {
            theme::set_theme(theme::AppTheme::from_key(&cfg.theme));
            theme::setup(&cc.egui_ctx);
            Ok(Box::new(app::FormatFactoryApp::new(
                cc,
                paths,
                startup_files,
                startup_archive,
                startup_compress,
            )))
        }),
    )
}
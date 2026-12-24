//! 程序图标：从内嵌的 assets/app.ico 解码，供窗口标题栏和任务栏使用。

use eframe::egui;

pub fn app_icon() -> egui::IconData {
    let bytes = include_bytes!("../assets/app.ico");
    if let Ok(img) = image::load_from_memory_with_format(bytes, image::ImageFormat::Ico) {
        let rgba = img
            .resize_exact(128, 128, image::imageops::FilterType::Lanczos3)
            .to_rgba8();
        return egui::IconData {
            width: 128,
            height: 128,
            rgba: rgba.into_raw(),
        };
    }
    egui::IconData {
        width: 1,
        height: 1,
        rgba: vec![0x1e, 0x78, 0xe0, 0xff],
    }
}

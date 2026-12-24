# 格式工厂 · Rust 版（FormatFactoryRS）

> 把原 Python/Tkinter 版按原功能、原目录布局重写为 Rust 原生桌面程序。

一款 Windows 本地批量音视频 / 图片转换与压缩解压工具：**Rust + egui/eframe 0.38.1** 构建界面与任务系统，调用 **FFmpeg** 完成转码。无广告、无联网请求、无捆绑，所有转换、压缩、解压都在本机完成。

当前版本：**v1.1.0**（Windows 10/11 x64）

![格式工厂图标](assets/app.png)

## 功能特性

### 批量转换

- 视频 / 音频 / 图片三种模式，支持「添加文件（批量）」「添加文件夹（批量）」，也可以把文件或文件夹直接拖进窗口。
- 任务队列支持多任务并行（默认 3 路，可在「设置」中调整为 1~8 路），支持开始、停止、重试、删除、清空、批量设置与单任务设置。
- 默认输出配置对齐原版格式工厂：MP4 / H.264 / 中等画质 / 保持原分辨率 / AAC 128kbps；视频、音频、图片三类默认参数可分别修改、保存、恢复内置默认或恢复出厂设置。
- 自动探测硬件编码器：NVIDIA NVENC、AMD AMF、Intel QSV、Windows Media Foundation。
- 视频可调输出格式、编码器、画质、硬件加速、分辨率、音轨与字幕；字幕支持烧录进画面或保留软字幕，AVI / FLV 等不支持软字幕的容器会自动禁用该选项。
- 支持多音轨 / 多字幕轨选择；字幕字体自动枚举系统已安装字体并支持搜索，文件名含方括号、逗号、撇号等特殊字符时也能正常烧录字幕。
- 支持自定义输出目录、保留原文件夹结构、完成后打开目录、完成后关机等选项。
- 音频与图片支持独立默认配置：音频可选 MP3 / AAC / FLAC / WAV / OGG / WMA，并调整码率、截取与音量；图片可选 JPG / PNG / WebP / BMP / TIFF，并调整画质、尺寸、旋转翻转与缩略图。

### 压缩与解压

- 内置压缩 / 解压界面，可直接把压缩包拖入。
- 解压支持：ZIP / 7Z / RAR / TAR / TAR.GZ / TAR.BZ2 / TAR.XZ / GZ / BZ2 / XZ。
- 压缩支持：ZIP / 7Z / TAR.GZ / TAR.XZ / TAR（RAR 仅支持解压）。
- ZIP / 7Z / RAR 格式支持密码；解压时自动防护路径穿越与符号链接。

### 界面与配置

- 提供纸白、夜幕、松雾青三套主题，支持即时切换与悬停 / 选中 / 下拉动效。
- 自绘下拉框按内容自适应宽度，超长选项省略显示并提供悬停提示。
- 绿色便携配置：`配置\配置.json` 保存设置与队列，`日志\` 保存运行日志，默认输出目录为 `FFOutput\`。
- Inno Setup 6 现代安装向导，安装 / 卸载带目录安全校验；卸载默认保留用户数据与 `FFOutput` 输出文件。

## 支持的格式

| 类型 | 支持格式 |
| --- | --- |
| 视频输入 | MP4、MKV、MOV、AVI、FLV、WebM、TS、M4V、MPG、MPEG、WMV、3GP |
| 音频输入 | MP3、FLAC、WAV、M4A、AAC、OGG、WMA、OPUS |
| 图片输入 | JPG、JPEG、PNG、WebP、BMP、TIFF、TIF、GIF |
| 压缩包 | ZIP、7Z、RAR、TAR、TAR.GZ、TAR.BZ2、TAR.XZ、GZ、BZ2、XZ |

视频输出支持 MP4、MKV、MOV、AVI、WebM、FLV、GIF 等常见格式，具体可用编码取决于本机 FFmpeg 构建。

## 工程结构

```text
FormatFactoryRS/
├─ Cargo.toml / Cargo.lock / build.rs     # 依赖与 Windows 资源编译脚本
├─ build_local.ps1                       # 本机一键构建脚本（成功后回填 dist\win）
├─ src/
│  ├─ main.rs / app.rs / ui.rs           # 入口、应用状态与主界面
│  ├─ dialogs.rs / theme.rs / fonts.rs   # 设置弹窗、主题、系统字体枚举
│  ├─ model.rs / presets.rs / queue.rs   # 任务模型、预设与任务队列
│  ├─ tasks.rs / engine.rs / util.rs     # 任务执行、FFmpeg 探测与工具函数
│  └─ archive.rs / archive_ui.rs         # 压缩 / 解压核心与界面
├─ assets/                               # app.ico / app.rc / app.png / app_res.o / 测试夹具
├─ installer/                            # Inno Setup 6 安装脚本、向导素材、许可与说明
├─ 使用说明.txt                           # 面向用户的完整使用说明
└─ 交接_底部工具栏修复.md                 # 历史交接与修复记录
```

`target/`、`dist/`、`.toolchain/` 及运行时 `ffmpeg.exe` / `ffprobe.exe` 属于构建产物或运行库，不入库。

## 本地构建（Windows 10/11 x64）

### 前置条件

- Rust 工具链（Cargo；本工程原使用 `x86_64-pc-windows-gnu` 工具链）
- MinGW-w64（`gcc.exe`、`windres.exe`）。`build.rs` 会优先用 `windres` 编译 `assets/app.rc`；若 `windres` 不可用，会回退到预编译资源对象 `assets/app_res.o`，请不要删除该文件。
- `build_local.ps1` 中默认按本机路径配置 `C:\Users\10290\.cargo\bin` 和 `%LOCALAPPDATA%\fftools\winlibs\mingw64\bin`；换机器时请按实际路径修改后运行，或直接用 `cargo build --release`。
- 转码运行时需要 `ffmpeg.exe`（可选 `ffprobe.exe`）。仓库不打包 FFmpeg，请放到安装目录的 `程序\引擎\ffmpeg.exe`，或通过「设置」、环境变量 `FORMATFACTORY_FFMPEG`、`ffmpeg.ini` 指定路径。

### 构建命令

```powershell
# Release 构建；中文/空格路径会自动镜像到纯 ASCII 构建目录，成功后回填 dist\win
pwsh -NoProfile -ExecutionPolicy Bypass -File .\build_local.ps1

# 仅检查语法
pwsh -NoProfile -ExecutionPolicy Bypass -File .\build_local.ps1 check

# 单元测试与端到端测试（FFmpeg 路径按本机实际情况替换）
$env:FORMATFACTORY_TEST_FFMPEG = 'C:\path\to\ffmpeg.exe'
pwsh -NoProfile -ExecutionPolicy Bypass -File .\build_local.ps1 test --release
```

构建产物：`target\release\FormatFactory.exe`，脚本同时复制为 `dist\win\FormatFactory.exe`。

## 打包安装程序

使用 Inno Setup 6，并先准备：

- `dist\win\FormatFactory.exe`
- `dist\win\程序\引擎\ffmpeg.exe`
- `dist\win\程序\引擎\ffprobe.exe`

```powershell
& 'C:\Program Files (x86)\Inno Setup 6\ISCC.exe' .\installer\installer.iss
```

输出：`dist\installer\FormatFactory-Setup-1.1.0.exe`。

## 运行目录布局

```text
格式工厂.exe                 # 主程序入口
使用说明.txt                 # 用户说明
许可协议.txt                 # 软件许可协议
第三方组件许可.txt           # 第三方组件许可
程序\
└─ 引擎\
   ├─ ffmpeg.exe             # 转码引擎
   └─ ffprobe.exe            # 可选，用于读取媒体信息
配置\配置.json               # 用户设置
日志\                        # 运行日志
FFOutput\                    # 默认输出目录
```

## 许可与第三方组件

- 项目主体源码采用 **MIT License**，许可全文见 `installer\LICENSE.txt`。
- 运行时使用的 FFmpeg / FFprobe 来自 gyan.dev FFmpeg essentials build，按 GPLv3 授权；Rust 依赖（egui/eframe、zip、sevenz-rust2、unrar、tar、flate2、bzip2、xz2 等）与 UnRAR 许可说明见 `installer\THIRD-PARTY.txt` 与 `installer\LICENSE.txt`。
- 本软件不联网、不收集、不上传用户文件或个人信息。
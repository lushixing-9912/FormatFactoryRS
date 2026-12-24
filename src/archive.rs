//! 内置压缩 / 解压核心引擎（纯 Rust 实现，不依赖外部 WinRAR / 7-Zip 程序）。
//!
//! 安全原则：
//!   · 解压时所有条目路径先经 `sanitize_entry_path` 清洗：拒绝绝对路径、盘符、UNC、`..`；
//!   · 符号链接 / 硬链接 / 设备文件一律跳过，不跟随、不创建链接；
//!   · 覆盖只删除同名普通文件，遇到同名文件夹自动改名，绝不递归删除目标目录；
//!   · 单个文件先写同目录临时文件，成功后再原子改名，取消或失败不会留下半截文件；
//!   · 解压总量上限 512 GiB，避免压缩炸弹拖垮磁盘。

use std::collections::HashSet;
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use bzip2::read::BzDecoder;
use bzip2::write::BzEncoder;
use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use flate2::Compression;
use xz2::read::XzDecoder;
use xz2::write::XzEncoder;

pub const MAX_EXTRACT_BYTES: u64 = 512 * 1024 * 1024 * 1024;
const MAX_LIST_ENTRIES: usize = 3000;
const MAX_WARNINGS: usize = 8;
pub const CANCEL_MSG: &str = "已取消操作";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArchiveKind {
    Zip,
    SevenZ,
    Rar,
    Tar,
    TarGz,
    TarBz2,
    TarXz,
    Gz,
    Bz2,
    Xz,
}

impl ArchiveKind {
    pub fn label(self) -> &'static str {
        match self {
            ArchiveKind::Zip => "ZIP",
            ArchiveKind::SevenZ => "7Z",
            ArchiveKind::Rar => "RAR",
            ArchiveKind::Tar => "TAR",
            ArchiveKind::TarGz => "TAR.GZ",
            ArchiveKind::TarBz2 => "TAR.BZ2",
            ArchiveKind::TarXz => "TAR.XZ",
            ArchiveKind::Gz => "GZ",
            ArchiveKind::Bz2 => "BZ2",
            ArchiveKind::Xz => "XZ",
        }
    }

    pub fn can_list(self) -> bool {
        matches!(self, ArchiveKind::Zip | ArchiveKind::SevenZ | ArchiveKind::Rar | ArchiveKind::Tar)
    }

    pub fn can_compress(self) -> bool {
        matches!(
            self,
            ArchiveKind::Zip | ArchiveKind::SevenZ | ArchiveKind::Tar | ArchiveKind::TarGz | ArchiveKind::TarXz | ArchiveKind::TarBz2
        )
    }
}

/// 压缩时可选择的目标格式（RAR 为专有压缩算法，只支持解压，不提供创建）。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CompressFormat {
    Zip,
    SevenZ,
    TarGz,
    TarXz,
    Tar,
}

impl CompressFormat {
    pub const ALL: [CompressFormat; 5] = [
        CompressFormat::Zip,
        CompressFormat::SevenZ,
        CompressFormat::TarGz,
        CompressFormat::TarXz,
        CompressFormat::Tar,
    ];

    pub fn key(self) -> &'static str {
        match self {
            CompressFormat::Zip => "zip",
            CompressFormat::SevenZ => "7z",
            CompressFormat::TarGz => "tar.gz",
            CompressFormat::TarXz => "tar.xz",
            CompressFormat::Tar => "tar",
        }
    }

    pub fn from_key(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "7z" | "sevenz" => CompressFormat::SevenZ,
            "tar.gz" | "tgz" | "gz" => CompressFormat::TarGz,
            "tar.xz" | "txz" | "xz" => CompressFormat::TarXz,
            "tar" => CompressFormat::Tar,
            _ => CompressFormat::Zip,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            CompressFormat::Zip => "ZIP",
            CompressFormat::SevenZ => "7Z",
            CompressFormat::TarGz => "TAR.GZ",
            CompressFormat::TarXz => "TAR.XZ",
            CompressFormat::Tar => "TAR",
        }
    }

    pub fn ext(self) -> &'static str {
        match self {
            CompressFormat::Zip => "zip",
            CompressFormat::SevenZ => "7z",
            CompressFormat::TarGz => "tar.gz",
            CompressFormat::TarXz => "tar.xz",
            CompressFormat::Tar => "tar",
        }
    }

    pub fn hint(self) -> &'static str {
        match self {
            CompressFormat::Zip => "兼容性最好，Windows 双击即可打开",
            CompressFormat::SevenZ => "压缩率更高，支持 AES-256 密码",
            CompressFormat::TarGz => "Linux / 跨平台常用，不支持密码",
            CompressFormat::TarXz => "高压缩率，速度较慢，不支持密码",
            CompressFormat::Tar => "仅打包不压缩，速度最快，不支持密码",
        }
    }

    pub fn supports_password(self) -> bool {
        matches!(self, CompressFormat::Zip | CompressFormat::SevenZ)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CompressLevel {
    Fast,
    Balanced,
    Max,
}

impl CompressLevel {
    pub const ALL: [CompressLevel; 3] = [
        CompressLevel::Fast,
        CompressLevel::Balanced,
        CompressLevel::Max,
    ];

    pub fn key(self) -> &'static str {
        match self {
            CompressLevel::Fast => "fast",
            CompressLevel::Balanced => "balanced",
            CompressLevel::Max => "max",
        }
    }

    pub fn from_key(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "fast" => CompressLevel::Fast,
            "max" => CompressLevel::Max,
            _ => CompressLevel::Balanced,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            CompressLevel::Fast => "快速",
            CompressLevel::Balanced => "标准",
            CompressLevel::Max => "极限",
        }
    }

    pub fn zip_level(self) -> i64 {
        match self {
            CompressLevel::Fast => 1,
            CompressLevel::Balanced => 6,
            CompressLevel::Max => 9,
        }
    }

    pub fn sevenz_level(self) -> u32 {
        match self {
            CompressLevel::Fast => 3,
            CompressLevel::Balanced => 5,
            CompressLevel::Max => 9,
        }
    }

    pub fn gz_level(self) -> u32 {
        match self {
            CompressLevel::Fast => 1,
            CompressLevel::Balanced => 6,
            CompressLevel::Max => 9,
        }
    }

    pub fn xz_level(self) -> u32 {
        match self {
            CompressLevel::Fast => 1,
            CompressLevel::Balanced => 6,
            CompressLevel::Max => 9,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ConflictPolicy {
    Rename,
    Overwrite,
    Skip,
}

impl ConflictPolicy {
    pub const ALL: [ConflictPolicy; 3] = [
        ConflictPolicy::Rename,
        ConflictPolicy::Overwrite,
        ConflictPolicy::Skip,
    ];

    pub fn key(self) -> &'static str {
        match self {
            ConflictPolicy::Rename => "rename",
            ConflictPolicy::Overwrite => "overwrite",
            ConflictPolicy::Skip => "skip",
        }
    }

    pub fn from_key(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "overwrite" => ConflictPolicy::Overwrite,
            "skip" => ConflictPolicy::Skip,
            _ => ConflictPolicy::Rename,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            ConflictPolicy::Rename => "自动编号",
            ConflictPolicy::Overwrite => "直接覆盖",
            ConflictPolicy::Skip => "跳过已存在",
        }
    }

    pub fn hint(self) -> &'static str {
        match self {
            ConflictPolicy::Rename => "遇到同名文件自动追加 _1、_2…（最安全，推荐）",
            ConflictPolicy::Overwrite => "仅覆盖同名普通文件；遇到同名文件夹会自动改名",
            ConflictPolicy::Skip => "目标文件已存在时跳过该文件，不覆盖",
        }
    }
}

#[derive(Clone, Debug)]
pub struct CompressOptions {
    pub format: CompressFormat,
    pub level: CompressLevel,
    pub password: String,
    /// 输出压缩包已存在时是否允许覆盖
    pub overwrite: bool,
}

impl Default for CompressOptions {
    fn default() -> Self {
        Self {
            format: CompressFormat::Zip,
            level: CompressLevel::Balanced,
            password: String::new(),
            overwrite: false,
        }
    }
}

#[derive(Clone, Debug)]
pub struct ExtractOptions {
    pub password: String,
    pub conflict: ConflictPolicy,
}

impl Default for ExtractOptions {
    fn default() -> Self {
        Self {
            password: String::new(),
            conflict: ConflictPolicy::Rename,
        }
    }
}

#[derive(Clone, Debug)]
pub struct EntryInfo {
    pub name: String,
    pub size: u64,
    pub is_dir: bool,
    pub encrypted: bool,
}

#[derive(Clone, Debug)]
pub struct ArchiveInfo {
    pub kind: ArchiveKind,
    pub entries: Vec<EntryInfo>,
    pub total_size: u64,
    pub file_count: usize,
    pub dir_count: usize,
    pub encrypted: bool,
    pub listing_supported: bool,
    pub entries_truncated: bool,
    pub file_size: u64,
    pub note: String,
}

#[derive(Clone, Debug, Default)]
pub struct Progress {
    pub done: u64,
    pub total: u64,
    pub current: String,
    pub files_done: usize,
    pub files_total: usize,
}

#[derive(Clone, Debug, Default)]
pub struct ExtractSummary {
    pub files: usize,
    pub dirs: usize,
    pub bytes: u64,
    pub skipped: usize,
    pub warnings: Vec<String>,
}

#[derive(Clone, Debug, Default)]
pub struct CompressSummary {
    pub entries: usize,
    pub files: usize,
    pub source_bytes: u64,
    pub output_bytes: u64,
    pub skipped_symlinks: usize,
}

// ───────────────────────────── 格式识别 ─────────────────────────────

/// 仅按魔数（文件头）识别，不依赖扩展名；GZ/BZ2/XZ 会探测内部是否为 TAR。
pub fn detect_kind(path: &Path) -> Result<ArchiveKind, String> {
    let mut f = File::open(path).map_err(|e| format!("无法打开文件：{e}"))?;
    let mut head = [0u8; 512];
    let mut n = 0usize;
    while n < head.len() {
        match f.read(&mut head[n..]) {
            Ok(0) => break,
            Ok(k) => n += k,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(format!("读取文件头失败：{e}")),
        }
    }
    let magic = &head[..n];
    let name = path
        .file_name()
        .map(|s| s.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();

    if magic.starts_with(b"PK\x03\x04")
        || magic.starts_with(b"PK\x05\x06")
        || magic.starts_with(b"PK\x07\x08")
    {
        return Ok(ArchiveKind::Zip);
    }
    if magic.starts_with(&[0x37, 0x7A, 0xBC, 0xAF, 0x27, 0x1C]) {
        return Ok(ArchiveKind::SevenZ);
    }
    if magic.starts_with(b"Rar!\x1A\x07") {
        return Ok(ArchiveKind::Rar);
    }
    if magic.starts_with(&[0x1F, 0x8B]) {
        let tar_ext = name.ends_with(".tar.gz") || name.ends_with(".tgz");
        if tar_ext || probe_tar_in_gz(path) {
            return Ok(ArchiveKind::TarGz);
        }
        return Ok(ArchiveKind::Gz);
    }
    if magic.starts_with(b"BZh") {
        let tar_ext = name.ends_with(".tar.bz2") || name.ends_with(".tbz2") || name.ends_with(".tbz");
        if tar_ext || probe_tar_in_bz2(path) {
            return Ok(ArchiveKind::TarBz2);
        }
        return Ok(ArchiveKind::Bz2);
    }
    if magic.starts_with(&[0xFD, 0x37, 0x7A, 0x58, 0x5A, 0x00]) {
        let tar_ext = name.ends_with(".tar.xz") || name.ends_with(".txz");
        if tar_ext || probe_tar_in_xz(path) {
            return Ok(ArchiveKind::TarXz);
        }
        return Ok(ArchiveKind::Xz);
    }
    if n >= 262 && &magic[257..262] == b"ustar" {
        return Ok(ArchiveKind::Tar);
    }
    // 最后才用扩展名兜底（例如空 TAR / 极小文件）
    if name.ends_with(".tar") {
        return Ok(ArchiveKind::Tar);
    }
    if name.ends_with(".zip") {
        return Ok(ArchiveKind::Zip);
    }
    if name.ends_with(".7z") {
        return Ok(ArchiveKind::SevenZ);
    }
    if name.ends_with(".rar") {
        return Ok(ArchiveKind::Rar);
    }
    Err("未识别为受支持的压缩包（支持 ZIP / 7Z / RAR / TAR / TAR.GZ / TAR.BZ2 / TAR.XZ / GZ / BZ2 / XZ）".into())
}

fn looks_like_tar(header: &[u8]) -> bool {
    header.len() >= 262 && &header[257..262] == b"ustar"
}

fn read_header_prefix<R: Read>(mut r: R) -> Option<[u8; 512]> {
    let mut buf = [0u8; 512];
    let mut n = 0;
    while n < buf.len() {
        match r.read(&mut buf[n..]) {
            Ok(0) => break,
            Ok(k) => n += k,
            Err(_) => return None,
        }
    }
    Some(buf)
}

fn probe_tar_in_gz(path: &Path) -> bool {
    File::open(path)
        .ok()
        .and_then(|f| read_header_prefix(GzDecoder::new(f)))
        .map(|h| looks_like_tar(&h))
        .unwrap_or(false)
}

fn probe_tar_in_bz2(path: &Path) -> bool {
    File::open(path)
        .ok()
        .and_then(|f| read_header_prefix(BzDecoder::new(f)))
        .map(|h| looks_like_tar(&h))
        .unwrap_or(false)
}

fn probe_tar_in_xz(path: &Path) -> bool {
    File::open(path)
        .ok()
        .and_then(|f| read_header_prefix(XzDecoder::new(f)))
        .map(|h| looks_like_tar(&h))
        .unwrap_or(false)
}

/// 去掉压缩包扩展名后的基名，用于生成默认解压文件夹名 / 压缩包默认名。
pub fn archive_stem(path: &Path) -> String {
    let name = path
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default();
    let lower = name.to_ascii_lowercase();
    for suf in [
        ".tar.gz", ".tar.bz2", ".tar.xz", ".tgz", ".tbz2", ".tbz", ".txz", ".zip", ".7z", ".rar", ".tar",
        ".gz", ".bz2", ".xz",
    ] {
        if lower.ends_with(suf) && name.len() > suf.len() {
            return name[..name.len() - suf.len()].to_string();
        }
    }
    if name.is_empty() {
        "未命名压缩包".into()
    } else {
        name
    }
}

/// 单文件 GZ/BZ2/XZ 解压后的默认文件名（去掉压缩扩展名）。
pub fn single_file_output_name(path: &Path) -> String {
    let stem = archive_stem(path);
    let clean = sanitize_component(&stem);
    if clean.is_empty() || clean == "_" {
        "解压文件".into()
    } else {
        clean
    }
}

/// 生成默认解压目标目录：压缩包同级的「同名文件夹」。
pub fn default_extract_dir(archive: &Path) -> PathBuf {
    let parent = archive.parent().unwrap_or_else(|| Path::new("."));
    let base = archive_stem(archive);
    let clean = sanitize_component(&base);
    let name = if clean.is_empty() || clean == "_" {
        "解压文件".to_string()
    } else {
        clean
    };
    parent.join(name)
}

// ───────────────────────────── 路径清洗（Zip Slip / 绝对路径防护）─────────────────────────────

fn replace_invalid_chars(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        let bad = (ch as u32) < 0x20
            || matches!(ch, '<' | '>' | ':' | '"' | '|' | '?' | '*' | '/' | '\\');
        if bad {
            out.push('_');
        } else {
            out.push(ch);
        }
    }
    out
}

/// 清洗单个文件名段：替换 Windows 非法字符、去掉末尾点与空格、规避 CON/NUL 等保留设备名。
pub fn sanitize_component(raw: &str) -> String {
    let mut s = replace_invalid_chars(raw);
    while s.ends_with(' ') || s.ends_with('.') {
        s.pop();
    }
    let s = s.trim().to_string();
    if s.is_empty() || s == "." || s == ".." {
        return "_".into();
    }
    let upper = s.to_ascii_uppercase();
    let base = upper.split('.').next().unwrap_or("");
    let reserved = matches!(base, "CON" | "PRN" | "AUX" | "NUL")
        || (base.len() == 4
            && (base.starts_with("COM") || base.starts_with("LPT"))
            && base.as_bytes()[3].is_ascii_digit());
    if reserved {
        format!("_{s}")
    } else {
        s
    }
}

/// 把压缩包内路径转成安全的相对路径。
/// 返回 `None` 表示该条目路径不安全或为空，应跳过（绝不写出目标目录之外）。
pub fn sanitize_entry_path(raw: &str) -> Option<PathBuf> {
    if raw.is_empty() || raw.contains('\0') {
        return None;
    }
    let norm = raw.replace('\\', "/");
    if norm.starts_with('/') {
        return None;
    }
    let bytes = norm.as_bytes();
    if bytes.len() >= 2 && bytes[1] == b':' {
        return None;
    }
    let mut out = PathBuf::new();
    for part in norm.split('/') {
        if part.is_empty() || part == "." {
            continue;
        }
        if part == ".." {
            return None;
        }
        let clean = sanitize_component(part);
        out.push(clean);
    }
    if out.as_os_str().is_empty() {
        None
    } else {
        Some(out)
    }
}

// ───────────────────────────── 归档信息读取 ─────────────────────────────

fn io_msg(e: impl std::fmt::Display, ctx: &str) -> String {
    format!("{ctx}：{e}")
}

pub fn map_zip_err(e: impl std::fmt::Display) -> String {
    let s = e.to_string();
    let lower = s.to_ascii_lowercase();
    if lower.contains("password") || lower.contains("encrypted") || lower.contains("invalid password") {
        "密码错误，或该压缩包已加密（请在密码栏输入正确密码）".into()
    } else {
        format!("ZIP 操作失败：{s}")
    }
}

pub fn map_sevenz_err(e: &sevenz_rust2::Error) -> String {
    use sevenz_rust2::Error as E;
    match e {
        E::PasswordRequired => "该压缩包已加密，请输入密码".into(),
        E::MaybeBadPassword(_) | E::ChecksumVerificationFailed => "密码错误或压缩包已损坏".into(),
        E::BadSignature(_) => "不是有效的 7Z 压缩包".into(),
        E::UnsupportedCompressionMethod(m) => format!("压缩包使用了暂不支持的压缩算法：{m}"),
        _ => format!("7Z 操作失败：{e}"),
    }
}

pub fn map_rar_err(e: impl std::fmt::Display) -> String {
    let s = e.to_string();
    let lower = s.to_ascii_lowercase();
    if lower.contains("password") || lower.contains("encrypted") || lower.contains("crc") || lower.contains("bad data") {
        "密码错误，或压缩包已损坏（需要密码时请在密码栏输入）".into()
    } else {
        format!("RAR 操作失败：{s}")
    }
}

/// 读取压缩包概要信息（含可浏览的条目列表）；加密包需要提供密码才能列出加密的 7Z/RAR。
pub fn inspect_archive(path: &Path, password: &str) -> Result<ArchiveInfo, String> {
    let kind = detect_kind(path)?;
    let file_size = fs::metadata(path).map(|m| m.len()).unwrap_or(0);
    let mut info = ArchiveInfo {
        kind,
        entries: Vec::new(),
        total_size: 0,
        file_count: 0,
        dir_count: 0,
        encrypted: false,
        listing_supported: kind.can_list(),
        entries_truncated: false,
        file_size,
        note: String::new(),
    };
    match kind {
        ArchiveKind::Zip => inspect_zip(path, &mut info)?,
        ArchiveKind::SevenZ => inspect_sevenz(path, password, &mut info)?,
        ArchiveKind::Rar => inspect_rar(path, password, &mut info)?,
        ArchiveKind::Tar => inspect_tar(path, &mut info)?,
        ArchiveKind::TarGz | ArchiveKind::TarBz2 | ArchiveKind::TarXz => {
            info.note = "TAR 系列为流式归档，解压时逐项读取；不预先展开列表以节省时间。".into();
        }
        ArchiveKind::Gz | ArchiveKind::Bz2 | ArchiveKind::Xz => {
            info.note = format!("单文件压缩，将解压为：{}", single_file_output_name(path));
        }
    }
    Ok(info)
}

fn push_entry(info: &mut ArchiveInfo, name: String, size: u64, is_dir: bool, encrypted: bool) {
    if is_dir {
        info.dir_count += 1;
    } else {
        info.file_count += 1;
        info.total_size = info.total_size.saturating_add(size);
    }
    if encrypted {
        info.encrypted = true;
    }
    if info.entries.len() < MAX_LIST_ENTRIES {
        info.entries.push(EntryInfo {
            name,
            size,
            is_dir,
            encrypted,
        });
    } else {
        info.entries_truncated = true;
    }
}

fn inspect_zip(path: &Path, info: &mut ArchiveInfo) -> Result<(), String> {
    let file = File::open(path).map_err(|e| io_msg(e, "无法打开 ZIP"))?;
    let mut z = zip::ZipArchive::new(file).map_err(map_zip_err)?;
    for i in 0..z.len() {
        let f = z.by_index_raw(i).map_err(map_zip_err)?;
        let name = f.name().map(|s| s.to_string()).unwrap_or_else(|_| format!("条目 {}", i + 1));
        let size = f.size();
        let is_dir = f.is_dir();
        let encrypted = f.encrypted();
        let symlink = f.is_symlink();
        drop(f);
        if symlink {
            push_entry(info, name, 0, true, encrypted);
            continue;
        }
        push_entry(info, name, size, is_dir, encrypted);
    }
    Ok(())
}

fn inspect_sevenz(path: &Path, password: &str, info: &mut ArchiveInfo) -> Result<(), String> {
    let pw = sevenz_rust2::Password::from(password);
    let reader = sevenz_rust2::ArchiveReader::open(path, pw).map_err(|e| map_sevenz_err(&e))?;
    for e in &reader.archive().files {
        if e.is_anti_item {
            continue;
        }
        push_entry(info, e.name.clone(), e.size, e.is_directory, false);
    }
    Ok(())
}

fn inspect_rar(path: &Path, password: &str, info: &mut ArchiveInfo) -> Result<(), String> {
    let mut entries_ok = true;
    let listing = if password.is_empty() {
        unrar::Archive::new(path).open_for_listing()
    } else {
        unrar::Archive::with_password(path, password).open_for_listing()
    };
    match listing {
        Ok(it) => {
            for item in it {
                match item {
                    Ok(h) => {
                        let name = h.filename.to_string_lossy().replace('\\', "/");
                        let size = h.unpacked_size;
                        let is_dir = h.is_directory();
                        let encrypted = h.is_encrypted();
                        push_entry(info, name, size, is_dir, encrypted);
                    }
                    Err(e) => {
                        entries_ok = false;
                        let _ = e;
                        break;
                    }
                }
            }
        }
        Err(e) => {
            let msg = map_rar_err(e);
            if password.is_empty() {
                // 加密头部的 RAR 在无密码时可能无法列出内容：明确提示用户输入密码
                info.encrypted = true;
                info.note = "该 RAR 的目录已加密，请输入密码后重新读取。".into();
                let _ = msg;
                return Ok(());
            }
            return Err(msg);
        }
    }
    if !entries_ok {
        return Err("读取 RAR 目录失败：密码错误或压缩包已损坏".into());
    }
    if info.encrypted && password.is_empty() {
        info.note = "该 RAR 含加密内容，解压前请在密码栏输入密码。".into();
    }
    Ok(())
}

fn inspect_tar(path: &Path, info: &mut ArchiveInfo) -> Result<(), String> {
    let file = File::open(path).map_err(|e| io_msg(e, "无法打开 TAR"))?;
    let mut ar = tar::Archive::new(BufReader::new(file));
    let entries = ar.entries().map_err(|e| format!("读取 TAR 目录失败：{e}"))?;
    for item in entries {
        let entry = item.map_err(|e| format!("读取 TAR 目录失败：{e}"))?;
        let header = entry.header();
        let is_dir = header.entry_type().is_dir();
        let size = header.size().unwrap_or(0);
        let name = entry
            .path()
            .map(|p| p.to_string_lossy().replace('\\', "/"))
            .unwrap_or_else(|_| "?".into());
        push_entry(info, name, size, is_dir, false);
    }
    Ok(())
}

// ───────────────────────────── 进度与取消 ─────────────────────────────

struct Meter {
    done: u64,
    total: u64,
    current: String,
    files_done: usize,
    files_total: usize,
    next_emit: u64,
}

impl Meter {
    fn new(total: u64, files_total: usize) -> Self {
        Self {
            done: 0,
            total,
            current: String::new(),
            files_done: 0,
            files_total,
            next_emit: 0,
        }
    }

    fn emit(&mut self, cb: &mut dyn FnMut(Progress), force: bool) {
        if force || self.done >= self.next_emit {
            cb(Progress {
                done: self.done.min(self.total.max(self.done)),
                total: self.total,
                current: self.current.clone(),
                files_done: self.files_done,
                files_total: self.files_total,
            });
            self.next_emit = self.done.saturating_add(192 * 1024);
        }
    }
}

fn check_cancel(cancel: &AtomicBool) -> Result<(), String> {
    if cancel.load(Ordering::Relaxed) {
        Err(CANCEL_MSG.into())
    } else {
        Ok(())
    }
}

struct CountReader<'a, R: Read> {
    inner: R,
    meter: &'a mut Meter,
    cb: &'a mut dyn FnMut(Progress),
    cancel: &'a AtomicBool,
}

impl<R: Read> Read for CountReader<'_, R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.cancel.load(Ordering::Relaxed) {
            return Err(io::Error::new(io::ErrorKind::Interrupted, CANCEL_MSG));
        }
        let n = self.inner.read(buf)?;
        if n > 0 {
            self.meter.done = self.meter.done.saturating_add(n as u64);
            let cb = &mut *self.cb;
            self.meter.emit(cb, false);
        }
        Ok(n)
    }
}

fn copy_stream(
    reader: &mut dyn Read,
    writer: &mut File,
    meter: &mut Meter,
    cb: &mut dyn FnMut(Progress),
    cancel: &AtomicBool,
    limit: Option<u64>,
) -> Result<u64, String> {
    let mut buf = vec![0u8; 128 * 1024];
    let mut written = 0u64;
    loop {
        check_cancel(cancel)?;
        let n = match reader.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {
                if cancel.load(Ordering::Relaxed) {
                    return Err(CANCEL_MSG.into());
                }
                continue;
            }
            Err(e) => return Err(format!("读取压缩数据失败：{e}")),
        };
        written = written.saturating_add(n as u64);
        if let Some(lim) = limit {
            if written > lim {
                return Err("条目实际大小超过声明大小，已停止解压以保护磁盘".into());
            }
        }
        if meter.done.saturating_add(n as u64) > MAX_EXTRACT_BYTES {
            return Err("解压内容超过 512 GiB 安全上限，已停止".into());
        }
        writer
            .write_all(&buf[..n])
            .map_err(|e| format!("写入解压文件失败（磁盘已满或无权限）：{e}"))?;
        meter.done = meter.done.saturating_add(n as u64);
        meter.emit(cb, false);
    }
    Ok(written)
}

// ───────────────────────────── 临时文件与目标冲突处理 ─────────────────────────────

fn unique_path(parent: &Path, file_name: &str) -> PathBuf {
    let p = Path::new(file_name);
    let stem = p.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| file_name.to_string());
    let ext = p.extension().map(|s| s.to_string_lossy().to_string());
    for i in 1..=9999u32 {
        let cand = match &ext {
            Some(ext) if !stem.is_empty() => parent.join(format!("{stem}_{i}.{ext}")),
            _ => parent.join(format!("{file_name}_{i}")),
        };
        if fs::symlink_metadata(&cand).is_err() {
            return cand;
        }
    }
    let ts = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    parent.join(format!("{file_name}_{ts}"))
}

enum TargetDecision {
    Skip,
    Write(PathBuf),
}

/// 决定一个文件的最终落盘路径；不会删除任何已有内容。
fn decide_file_target(dest: &Path, rel: &Path, policy: ConflictPolicy) -> Result<TargetDecision, String> {
    let final_path = dest.join(rel);
    let parent = final_path
        .parent()
        .ok_or_else(|| "无效的目标路径".to_string())?
        .to_path_buf();
    match fs::symlink_metadata(&final_path) {
        Err(_) => Ok(TargetDecision::Write(final_path)),
        Ok(md) => {
            let is_dir = md.is_dir();
            match (policy, is_dir) {
                (ConflictPolicy::Skip, _) => Ok(TargetDecision::Skip),
                (ConflictPolicy::Overwrite, false) => Ok(TargetDecision::Write(final_path)),
                (ConflictPolicy::Rename, _) | (ConflictPolicy::Overwrite, true) => {
                    let name = final_path
                        .file_name()
                        .map(|s| s.to_string_lossy().to_string())
                        .unwrap_or_else(|| "file".into());
                    Ok(TargetDecision::Write(unique_path(&parent, &name)))
                }
            }
        }
    }
}

fn make_parent(path: &Path) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("无法创建输出目录 {}：{e}", parent.display()))?;
    }
    Ok(())
}

fn open_temp(final_path: &Path, counter: &mut u64) -> Result<(PathBuf, File), String> {
    make_parent(final_path)?;
    let parent = final_path.parent().ok_or_else(|| "无效目标路径".to_string())?;
    let pid = std::process::id();
    for _ in 0..64 {
        *counter += 1;
        let tmp = parent.join(format!(".ffpart-{pid}-{}.tmp", *counter));
        match OpenOptions::new().write(true).create_new(true).open(&tmp) {
            Ok(f) => return Ok((tmp, f)),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(format!("无法创建临时文件：{e}")),
        }
    }
    Err("无法创建临时文件：临时文件名冲突".into())
}

fn commit_temp(tmp: &Path, final_path: &Path) -> Result<(), String> {
    if let Ok(md) = fs::symlink_metadata(final_path) {
        if md.is_dir() {
            let _ = fs::remove_file(tmp);
            return Err("目标位置是文件夹，已取消写入".into());
        }
        fs::remove_file(final_path).map_err(|e| {
            let _ = fs::remove_file(tmp);
            format!("无法替换已存在的文件：{e}")
        })?;
    }
    fs::rename(tmp, final_path).map_err(|e| {
        let _ = fs::remove_file(tmp);
        format!("写入目标文件失败：{e}")
    })
}

fn ensure_dir_target(dest: &Path, rel: &Path, policy: ConflictPolicy) -> Result<PathBuf, String> {
    let mut target = dest.join(rel);
    if let Ok(md) = fs::symlink_metadata(&target) {
        if !md.is_dir() {
            // 目标位置是个文件：绝不在没有确认的情况下删除它，改为改名新建目录
            let parent = target.parent().map(|p| p.to_path_buf()).unwrap_or_else(|| dest.to_path_buf());
            let name = target
                .file_name()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_else(|| "folder".into());
            let _ = policy;
            target = unique_path(&parent, &name);
        }
    }
    fs::create_dir_all(&target).map_err(|e| format!("无法创建文件夹 {}：{e}", target.display()))?;
    Ok(target)
}

fn note_skip(summary: &mut ExtractSummary, raw: &str, why: &str) {
    summary.skipped += 1;
    if summary.warnings.len() < MAX_WARNINGS {
        summary.warnings.push(format!("已跳过 {raw}（{why}）"));
    }
}

const ABORT_SENTINEL: &str = "__FF_ARCHIVE_ABORT__";

// ───────────────────────────── 解压入口 ─────────────────────────────

pub fn extract_archive(
    archive: &Path,
    dest_dir: &Path,
    opts: &ExtractOptions,
    cancel: &AtomicBool,
    cb: &mut dyn FnMut(Progress),
) -> Result<ExtractSummary, String> {
    check_cancel(cancel)?;
    let meta = fs::metadata(archive).map_err(|e| io_msg(e, "无法打开压缩包"))?;
    if !meta.is_file() {
        return Err("请选择一个压缩包文件".into());
    }
    if let Ok(md) = fs::symlink_metadata(dest_dir) {
        if !md.is_dir() {
            return Err("输出位置不是文件夹，请重新选择解压目录".into());
        }
    }
    fs::create_dir_all(dest_dir).map_err(|e| format!("无法创建解压目录：{e}"))?;
    let kind = detect_kind(archive)?;
    let mut summary = ExtractSummary::default();
    match kind {
        ArchiveKind::Zip => extract_zip(archive, dest_dir, opts, cancel, cb, &mut summary)?,
        ArchiveKind::SevenZ => extract_sevenz(archive, dest_dir, opts, cancel, cb, &mut summary)?,
        ArchiveKind::Rar => extract_rar(archive, dest_dir, opts, cancel, cb, &mut summary)?,
        ArchiveKind::Tar => {
            let f = File::open(archive).map_err(|e| io_msg(e, "无法打开 TAR"))?;
            extract_tar_stream(BufReader::new(f), dest_dir, opts, cancel, cb, &mut summary)?;
        }
        ArchiveKind::TarGz => {
            let f = File::open(archive).map_err(|e| io_msg(e, "无法打开 TAR.GZ"))?;
            extract_tar_stream(BufReader::new(GzDecoder::new(f)), dest_dir, opts, cancel, cb, &mut summary)?;
        }
        ArchiveKind::TarBz2 => {
            let f = File::open(archive).map_err(|e| io_msg(e, "无法打开 TAR.BZ2"))?;
            extract_tar_stream(BufReader::new(BzDecoder::new(f)), dest_dir, opts, cancel, cb, &mut summary)?;
        }
        ArchiveKind::TarXz => {
            let f = File::open(archive).map_err(|e| io_msg(e, "无法打开 TAR.XZ"))?;
            extract_tar_stream(BufReader::new(XzDecoder::new(f)), dest_dir, opts, cancel, cb, &mut summary)?;
        }
        ArchiveKind::Gz => extract_single_stream(
            Box::new(GzDecoder::new(File::open(archive).map_err(|e| io_msg(e, "无法打开 GZ"))?)),
            archive,
            dest_dir,
            opts,
            cancel,
            cb,
            &mut summary,
        )?,
        ArchiveKind::Bz2 => extract_single_stream(
            Box::new(BzDecoder::new(File::open(archive).map_err(|e| io_msg(e, "无法打开 BZ2"))?)),
            archive,
            dest_dir,
            opts,
            cancel,
            cb,
            &mut summary,
        )?,
        ArchiveKind::Xz => extract_single_stream(
            Box::new(XzDecoder::new(File::open(archive).map_err(|e| io_msg(e, "无法打开 XZ"))?)),
            archive,
            dest_dir,
            opts,
            cancel,
            cb,
            &mut summary,
        )?,
    }
    Ok(summary)
}

fn extract_zip(
    archive: &Path,
    dest: &Path,
    opts: &ExtractOptions,
    cancel: &AtomicBool,
    cb: &mut dyn FnMut(Progress),
    summary: &mut ExtractSummary,
) -> Result<(), String> {
    let file = File::open(archive).map_err(|e| io_msg(e, "无法打开 ZIP"))?;
    let mut z = zip::ZipArchive::new(file).map_err(map_zip_err)?;
    let mut total = 0u64;
    let mut files_total = 0usize;
    let mut any_encrypted = false;
    for i in 0..z.len() {
        let f = z.by_index_raw(i).map_err(map_zip_err)?;
        any_encrypted |= f.encrypted();
        if !f.is_dir() && !f.is_symlink() {
            total = total.saturating_add(f.size());
            files_total += 1;
        }
    }
    if total > MAX_EXTRACT_BYTES {
        return Err("压缩包声明的解压总量超过 512 GiB 安全上限".into());
    }
    if any_encrypted && opts.password.is_empty() {
        return Err("该 ZIP 已加密，请在密码栏输入密码后再解压".into());
    }
    let mut meter = Meter::new(total, files_total);
    meter.emit(cb, true);
    let mut counter = 0u64;

    for i in 0..z.len() {
        check_cancel(cancel)?;
        let (encrypted, is_symlink, raw_name) = {
            let raw = z.by_index_raw(i).map_err(map_zip_err)?;
            let name = raw.name().map(|s| s.to_string()).unwrap_or_default();
            (raw.encrypted(), raw.is_symlink(), name)
        };
        if is_symlink {
            note_skip(summary, &raw_name, "符号链接不自动解压");
            continue;
        }
        let mut f = if encrypted {
            z.by_index_decrypt(i, opts.password.as_bytes()).map_err(map_zip_err)?
        } else {
            z.by_index(i).map_err(map_zip_err)?
        };
        let name = f.name().map(|s| s.to_string()).unwrap_or(raw_name.clone());
        let Some(rel) = sanitize_entry_path(&name) else {
            note_skip(summary, &name, "路径不安全或为空");
            continue;
        };
        if f.is_dir() {
            ensure_dir_target(dest, &rel, opts.conflict)?;
            summary.dirs += 1;
            continue;
        }
        meter.current = name.clone();
        let TargetDecision::Write(final_path) = decide_file_target(dest, &rel, opts.conflict)? else {
            note_skip(summary, &name, "目标已存在且策略为跳过");
            continue;
        };
        let (tmp, mut out) = open_temp(&final_path, &mut counter)?;
        let declared = f.size();
        let res = copy_stream(&mut f, &mut out, &mut meter, cb, cancel, Some(declared));
        drop(out);
        if let Err(e) = res {
            let _ = fs::remove_file(&tmp);
            return Err(e);
        }
        commit_temp(&tmp, &final_path)?;
        summary.files += 1;
        summary.bytes = summary.bytes.saturating_add(declared);
        meter.files_done += 1;
        meter.emit(cb, true);
    }
    Ok(())
}

fn extract_sevenz(
    archive: &Path,
    dest: &Path,
    opts: &ExtractOptions,
    cancel: &AtomicBool,
    cb: &mut dyn FnMut(Progress),
    summary: &mut ExtractSummary,
) -> Result<(), String> {
    let pw = sevenz_rust2::Password::from(opts.password.as_str());
    let mut reader = sevenz_rust2::ArchiveReader::open(archive, pw).map_err(|e| map_sevenz_err(&e))?;
    let mut total = 0u64;
    let mut files_total = 0usize;
    for e in &reader.archive().files {
        if e.is_anti_item {
            continue;
        }
        if e.is_directory {
            summary.dirs += 0;
        } else {
            total = total.saturating_add(e.size);
            files_total += 1;
        }
    }
    if total > MAX_EXTRACT_BYTES {
        return Err("压缩包声明的解压总量超过 512 GiB 安全上限".into());
    }
    let mut meter = Meter::new(total, files_total);
    meter.emit(cb, true);
    let mut counter = 0u64;
    let mut my_err: Option<String> = None;

    let result = reader.for_each_entries(|entry, r| {
        if cancel.load(Ordering::Relaxed) {
            my_err = Some(CANCEL_MSG.into());
            return Err(sevenz_rust2::Error::Other(ABORT_SENTINEL.into()));
        }
        if entry.is_anti_item {
            return Ok(true);
        }
        let name = entry.name.clone();
        let Some(rel) = sanitize_entry_path(&name) else {
            note_skip(summary, &name, "路径不安全或为空");
            return Ok(true);
        };
        if entry.is_directory {
            if let Err(e) = ensure_dir_target(dest, &rel, opts.conflict) {
                my_err = Some(e);
                return Err(sevenz_rust2::Error::Other(ABORT_SENTINEL.into()));
            }
            summary.dirs += 1;
            return Ok(true);
        }
        meter.current = name.clone();
        let target = match decide_file_target(dest, &rel, opts.conflict) {
            Ok(TargetDecision::Write(p)) => p,
            Ok(TargetDecision::Skip) => {
                note_skip(summary, &name, "目标已存在且策略为跳过");
                return Ok(true);
            }
            Err(e) => {
                my_err = Some(e);
                return Err(sevenz_rust2::Error::Other(ABORT_SENTINEL.into()));
            }
        };
        let (tmp, mut out) = match open_temp(&target, &mut counter) {
            Ok(x) => x,
            Err(e) => {
                my_err = Some(e);
                return Err(sevenz_rust2::Error::Other(ABORT_SENTINEL.into()));
            }
        };
        let res = copy_stream(r, &mut out, &mut meter, cb, cancel, None);
        drop(out);
        if let Err(e) = res {
            let _ = fs::remove_file(&tmp);
            my_err = Some(e);
            return Err(sevenz_rust2::Error::Other(ABORT_SENTINEL.into()));
        }
        if let Err(e) = commit_temp(&tmp, &target) {
            my_err = Some(e);
            return Err(sevenz_rust2::Error::Other(ABORT_SENTINEL.into()));
        }
        summary.files += 1;
        summary.bytes = summary.bytes.saturating_add(entry.size);
        meter.files_done += 1;
        meter.emit(cb, true);
        Ok(true)
    });

    if let Some(e) = my_err {
        return Err(e);
    }
    check_cancel(cancel)?;
    result.map_err(|e| map_sevenz_err(&e))?;
    Ok(())
}

fn extract_rar(
    archive: &Path,
    dest: &Path,
    opts: &ExtractOptions,
    cancel: &AtomicBool,
    cb: &mut dyn FnMut(Progress),
    summary: &mut ExtractSummary,
) -> Result<(), String> {
    // 先尝试列出条目（未加密头部无需密码）；如果含加密条目但没填密码，提前给出清晰提示
    if opts.password.is_empty() {
        if let Ok(it) = unrar::Archive::new(archive).open_for_listing() {
            for h in it.flatten() {
                if h.is_encrypted() && !h.is_directory() {
                    return Err("该 RAR 含加密内容，请在密码栏输入密码后再解压".into());
                }
            }
        }
    }
    let mut opened = if opts.password.is_empty() {
        unrar::Archive::new(archive).open_for_processing().map_err(map_rar_err)?
    } else {
        unrar::Archive::with_password(archive, opts.password.as_str())
            .open_for_processing()
            .map_err(map_rar_err)?
    };

    let mut total = 0u64;
    let mut files_total = 0usize;
    if let Ok(it) = unrar::Archive::new(archive).open_for_listing() {
        for h in it.flatten() {
            if !h.is_directory() {
                total = total.saturating_add(h.unpacked_size);
                files_total += 1;
            }
        }
    }
    if total > MAX_EXTRACT_BYTES {
        return Err("压缩包声明的解压总量超过 512 GiB 安全上限".into());
    }
    let mut meter = Meter::new(total, files_total);
    meter.emit(cb, true);
    let mut counter = 0u64;
    let mut extracted_bytes = 0u64;

    loop {
        check_cancel(cancel)?;
        let header = match opened.read_header() {
            Ok(Some(h)) => h,
            Ok(None) => break,
            Err(e) => return Err(map_rar_err(e)),
        };
        let (name, is_dir, size, encrypted, is_split, file_attr) = {
            let e = header.entry();
            (
                e.filename.to_string_lossy().replace('\\', "/"),
                e.is_directory(),
                e.unpacked_size,
                e.is_encrypted(),
                e.is_split(),
                e.file_attr,
            )
        };
        if encrypted && opts.password.is_empty() {
            return Err("该 RAR 含加密内容，请在密码栏输入密码后再解压".into());
        }
        // 跳过符号链接 / 重解析点与分卷残缺片段
        if file_attr & 0x400 != 0 {
            note_skip(summary, &name, "符号链接/重解析点不自动解压");
            opened = header.skip().map_err(map_rar_err)?;
            continue;
        }
        let _ = is_split;
        let Some(rel) = sanitize_entry_path(&name) else {
            note_skip(summary, &name, "路径不安全或为空");
            opened = header.skip().map_err(map_rar_err)?;
            continue;
        };
        if is_dir {
            ensure_dir_target(dest, &rel, opts.conflict)?;
            summary.dirs += 1;
            opened = header.skip().map_err(map_rar_err)?;
            continue;
        }
        if extracted_bytes.saturating_add(size) > MAX_EXTRACT_BYTES {
            return Err("解压内容超过 512 GiB 安全上限，已停止".into());
        }
        meter.current = name.clone();
        let target = match decide_file_target(dest, &rel, opts.conflict)? {
            TargetDecision::Write(p) => p,
            TargetDecision::Skip => {
                note_skip(summary, &name, "目标已存在且策略为跳过");
                opened = header.skip().map_err(map_rar_err)?;
                continue;
            }
        };
        let (tmp, out) = open_temp(&target, &mut counter)?;
        drop(out); // 先关闭临时句柄，交由 unrar 写入
        if let Err(e) = fs::remove_file(&tmp) {
            // 极端情况下无法删除占位文件：直接报错，避免覆盖不确定状态
            return Err(format!("无法准备解压临时文件：{e}"));
        }
        let res = header.extract_to(&tmp);
        match res {
            Ok(next) => {
                opened = next;
                commit_temp(&tmp, &target)?;
                summary.files += 1;
                summary.bytes = summary.bytes.saturating_add(size);
                extracted_bytes = extracted_bytes.saturating_add(size);
                meter.done = extracted_bytes.min(meter.total.max(extracted_bytes));
                meter.files_done += 1;
                meter.emit(cb, true);
            }
            Err(e) => {
                let _ = fs::remove_file(&tmp);
                return Err(map_rar_err(e));
            }
        }
    }
    Ok(())
}

fn extract_tar_stream<R: Read>(
    reader: R,
    dest: &Path,
    opts: &ExtractOptions,
    cancel: &AtomicBool,
    cb: &mut dyn FnMut(Progress),
    summary: &mut ExtractSummary,
) -> Result<(), String> {
    let mut ar = tar::Archive::new(reader);
    let entries = ar.entries().map_err(|e| format!("读取 TAR 失败：{e}"))?;
    let mut meter = Meter::new(0, 0);
    meter.emit(cb, true);
    let mut counter = 0u64;
    for item in entries {
        check_cancel(cancel)?;
        let mut entry = item.map_err(|e| format!("读取 TAR 条目失败：{e}"))?;
        let et = entry.header().entry_type();
        let raw = entry
            .path()
            .map(|p| p.to_string_lossy().replace('\\', "/"))
            .unwrap_or_default();
        if et.is_dir() {
            if let Some(rel) = sanitize_entry_path(&raw) {
                ensure_dir_target(dest, &rel, opts.conflict)?;
                summary.dirs += 1;
            }
            continue;
        }
        if !et.is_file() {
            note_skip(summary, &raw, "链接或特殊文件不自动解压");
            continue;
        }
        let Some(rel) = sanitize_entry_path(&raw) else {
            note_skip(summary, &raw, "路径不安全或为空");
            continue;
        };
        meter.current = raw.clone();
        let target = match decide_file_target(dest, &rel, opts.conflict)? {
            TargetDecision::Write(p) => p,
            TargetDecision::Skip => {
                note_skip(summary, &raw, "目标已存在且策略为跳过");
                continue;
            }
        };
        let (tmp, mut out) = open_temp(&target, &mut counter)?;
        let res = copy_stream(&mut entry, &mut out, &mut meter, cb, cancel, None);
        drop(out);
        if let Err(e) = res {
            let _ = fs::remove_file(&tmp);
            return Err(e);
        }
        commit_temp(&tmp, &target)?;
        summary.files += 1;
        meter.files_done += 1;
        meter.emit(cb, true);
    }
    summary.bytes = meter.done;
    Ok(())
}

fn extract_single_stream(
    mut decoder: Box<dyn Read>,
    archive: &Path,
    dest: &Path,
    opts: &ExtractOptions,
    cancel: &AtomicBool,
    cb: &mut dyn FnMut(Progress),
    summary: &mut ExtractSummary,
) -> Result<(), String> {
    let name = single_file_output_name(archive);
    let rel = PathBuf::from(&name);
    let mut meter = Meter::new(0, 1);
    meter.current = name.clone();
    meter.emit(cb, true);
    let target = match decide_file_target(dest, &rel, opts.conflict)? {
        TargetDecision::Write(p) => p,
        TargetDecision::Skip => {
            note_skip(summary, &name, "目标已存在且策略为跳过");
            return Ok(());
        }
    };
    let mut counter = 0u64;
    let (tmp, mut out) = open_temp(&target, &mut counter)?;
    let res = copy_stream(&mut decoder, &mut out, &mut meter, cb, cancel, None);
    drop(out);
    if let Err(e) = res {
        let _ = fs::remove_file(&tmp);
        return Err(e);
    }
    commit_temp(&tmp, &target)?;
    summary.files = 1;
    summary.bytes = meter.done;
    meter.files_done = 1;
    meter.emit(cb, true);
    Ok(())
}

// ───────────────────────────── 压缩入口 ─────────────────────────────

#[derive(Clone, Debug)]
struct PlanEntry {
    src: PathBuf,
    rel: String,
    is_dir: bool,
    size: u64,
}

fn clean_root_name(raw: &str) -> String {
    let s = replace_invalid_chars(raw).trim().trim_matches('.').to_string();
    if s.is_empty() {
        "_".into()
    } else {
        s
    }
}

fn walk_dir(
    root: &Path,
    root_name: &str,
    rel_prefix: &str,
    out_abs: Option<&PathBuf>,
    depth: usize,
    plan: &mut Vec<PlanEntry>,
    skipped: &mut usize,
) -> Result<u64, String> {
    if depth > 64 {
        return Err("文件夹层级过深（超过 64 层），已停止".into());
    }
    let mut total = 0u64;
    let rd = fs::read_dir(root).map_err(|e| format!("无法读取文件夹 {}：{e}", root.display()))?;
    let mut children: Vec<PathBuf> = Vec::new();
    for ent in rd {
        let ent = ent.map_err(|e| format!("读取文件夹失败：{e}"))?;
        children.push(ent.path());
    }
    children.sort();
    for child in children {
        let meta = match fs::symlink_metadata(&child) {
            Ok(m) => m,
            Err(_) => continue,
        };
        if meta.file_type().is_symlink() {
            *skipped += 1;
            continue;
        }
        let Some(fname) = child.file_name().map(|s| s.to_string_lossy().to_string()) else {
            continue;
        };
        let clean = replace_invalid_chars(&fname);
        let rel = format!("{rel_prefix}/{clean}");
        if meta.is_dir() {
            plan.push(PlanEntry {
                src: child.clone(),
                rel: rel.clone(),
                is_dir: true,
                size: 0,
            });
            total = total.saturating_add(walk_dir(&child, root_name, &rel, out_abs, depth + 1, plan, skipped)?);
        } else if meta.is_file() {
            if let Some(oa) = out_abs {
                if fs::canonicalize(&child).ok().as_deref() == Some(oa.as_path()) {
                    continue;
                }
            }
            let size = meta.len();
            plan.push(PlanEntry {
                src: child,
                rel,
                is_dir: false,
                size,
            });
            total = total.saturating_add(size);
        } else {
            *skipped += 1;
        }
    }
    Ok(total)
}

fn build_plan(roots: &[PathBuf], out: &Path) -> Result<(Vec<PlanEntry>, u64, usize), String> {
    if roots.is_empty() {
        return Err("请先添加要压缩的文件或文件夹".into());
    }
    let out_abs = fs::canonicalize(out).ok().or_else(|| {
        let parent = out.parent()?;
        let p = if parent.as_os_str().is_empty() { Path::new(".") } else { parent };
        Some(fs::canonicalize(p).ok()?.join(out.file_name()?))
    });
    let mut plan = Vec::new();
    let mut skipped = 0usize;
    let mut total = 0u64;
    let mut used_names: HashSet<String> = HashSet::new();

    for root in roots {
        let meta = fs::symlink_metadata(root).map_err(|e| format!("无法读取 {}：{e}", root.display()))?;
        if meta.file_type().is_symlink() {
            skipped += 1;
            continue;
        }
        let Some(raw_name) = root.file_name().map(|s| s.to_string_lossy().to_string()) else {
            return Err(format!("无法作为压缩条目的路径：{}", root.display()));
        };
        let base0 = clean_root_name(&raw_name);
        let mut base = base0.clone();
        let mut n = 2u32;
        while used_names.contains(&base.to_ascii_lowercase()) {
            base = format!("{base0}_{n}");
            n += 1;
        }
        used_names.insert(base.to_ascii_lowercase());

        if meta.is_dir() {
            plan.push(PlanEntry {
                src: root.clone(),
                rel: base.clone(),
                is_dir: true,
                size: 0,
            });
            total = total.saturating_add(walk_dir(root, &base, &base, out_abs.as_ref(), 0, &mut plan, &mut skipped)?);
        } else if meta.is_file() {
            if let Some(oa) = &out_abs {
                if fs::canonicalize(root).ok().as_deref() == Some(oa.as_path()) {
                    continue;
                }
            }
            let size = meta.len();
            plan.push(PlanEntry {
                src: root.clone(),
                rel: base,
                is_dir: false,
                size,
            });
            total = total.saturating_add(size);
        } else {
            skipped += 1;
        }
    }
    if plan.iter().all(|p| p.is_dir) && plan.is_empty() {
        return Err("没有可压缩的文件（符号链接与特殊文件会自动跳过）".into());
    }
    Ok((plan, total, skipped))
}

pub fn compress_paths(
    roots: &[PathBuf],
    out: &Path,
    opts: &CompressOptions,
    cancel: &AtomicBool,
    cb: &mut dyn FnMut(Progress),
) -> Result<CompressSummary, String> {
    check_cancel(cancel)?;
    if out.as_os_str().is_empty() {
        return Err("请填写输出压缩包路径".into());
    }
    if let Ok(md) = fs::symlink_metadata(out) {
        if md.is_dir() {
            return Err("输出路径是一个文件夹，请填写完整的压缩包文件名".into());
        }
        if !opts.overwrite {
            return Err("目标压缩包已存在，请更换文件名或勾选「覆盖已存在的压缩包」".into());
        }
    }
    if !opts.format.supports_password() && !opts.password.is_empty() {
        return Err(format!("{} 格式不支持密码加密，请改用 ZIP / 7Z 或清空密码", opts.format.label()));
    }
    let (plan, total, skipped) = build_plan(roots, out)?;
    let files: Vec<&PlanEntry> = plan.iter().filter(|p| !p.is_dir).collect();
    let files_total = files.len();
    let entries_total = plan.len();
    let _ = files;

    let out_parent = out.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(out_parent).map_err(|e| format!("无法创建输出目录：{e}"))?;
    let pid = std::process::id();
    let mut tmp_out = None;
    for n in 0..64u32 {
        let cand = out_parent.join(format!(".ffpart-out-{pid}-{n}.tmp"));
        if fs::symlink_metadata(&cand).is_err() {
            tmp_out = Some(cand);
            break;
        }
    }
    let tmp_out = tmp_out.ok_or_else(|| "无法创建输出临时文件：临时文件名冲突".to_string())?;
    // 清理可能残留的同名临时文件（仅可能是上一次异常中断留下的，且名字由本进程 pid 唯一生成）
    if tmp_out.exists() {
        let _ = fs::remove_file(&tmp_out);
    }

    let mut meter = Meter::new(total, files_total);
    meter.emit(cb, true);
    let result = match opts.format {
        CompressFormat::Zip => write_zip(&plan, &tmp_out, opts, cancel, &mut meter, cb),
        CompressFormat::SevenZ => write_sevenz(&plan, &tmp_out, opts, cancel, &mut meter, cb),
        CompressFormat::Tar => write_tar_family(&plan, &tmp_out, opts, cancel, &mut meter, cb),
        CompressFormat::TarGz => write_tar_family(&plan, &tmp_out, opts, cancel, &mut meter, cb),
        CompressFormat::TarXz => write_tar_family(&plan, &tmp_out, opts, cancel, &mut meter, cb),
    };
    if let Err(e) = result {
        let _ = fs::remove_file(&tmp_out);
        return Err(e);
    }
    if let Ok(md) = fs::symlink_metadata(out) {
        if md.is_dir() {
            let _ = fs::remove_file(&tmp_out);
            return Err("输出路径是一个文件夹，已取消写入".into());
        }
        fs::remove_file(out).map_err(|e| {
            let _ = fs::remove_file(&tmp_out);
            format!("无法替换已存在的压缩包：{e}")
        })?;
    }
    fs::rename(&tmp_out, out).map_err(|e| {
        let _ = fs::remove_file(&tmp_out);
        format!("保存压缩包失败：{e}")
    })?;
    let output_bytes = fs::metadata(out).map(|m| m.len()).unwrap_or(0);
    Ok(CompressSummary {
        entries: entries_total,
        files: files_total,
        source_bytes: total,
        output_bytes,
        skipped_symlinks: skipped,
    })
}

fn write_zip(
    plan: &[PlanEntry],
    tmp: &Path,
    opts: &CompressOptions,
    cancel: &AtomicBool,
    meter: &mut Meter,
    cb: &mut dyn FnMut(Progress),
) -> Result<(), String> {
    let file = File::create(tmp).map_err(|e| format!("创建压缩包失败：{e}"))?;
    let mut zipw = zip::ZipWriter::new(file);
    let level = Some(opts.level.zip_level());
    let method = zip::CompressionMethod::Deflated;
    for pe in plan {
        check_cancel(cancel)?;
        if pe.is_dir {
            let name = format!("{}/", pe.rel.trim_end_matches('/'));
            let opt = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Stored)
                .large_file(true);
            zipw.add_directory(name, opt).map_err(map_zip_err)?;
            continue;
        }
        meter.current = pe.rel.clone();
        meter.emit(cb, true);
        let src = File::open(&pe.src).map_err(|e| format!("无法读取 {}：{e}", pe.src.display()))?;
        if opts.password.is_empty() {
            let opt = zip::write::SimpleFileOptions::default()
                .compression_method(method)
                .compression_level(level)
                .large_file(pe.size >= 3_900_000_000);
            zipw.start_file(pe.rel.clone(), opt).map_err(map_zip_err)?;
            let mut rdr = CountReader { inner: src, meter: &mut *meter, cb: &mut *cb, cancel };
            io::copy(&mut rdr, &mut zipw).map_err(|e| zip_io_err(e, cancel))?;
        } else {
            let opt = zip::write::SimpleFileOptions::default()
                .compression_method(method)
                .compression_level(level)
                .large_file(pe.size >= 3_900_000_000)
                .with_aes_encryption(zip::AesMode::Aes256, &opts.password);
            zipw.start_file(pe.rel.clone(), opt).map_err(map_zip_err)?;
            let mut rdr = CountReader { inner: src, meter: &mut *meter, cb: &mut *cb, cancel };
            io::copy(&mut rdr, &mut zipw).map_err(|e| zip_io_err(e, cancel))?;
        }
        meter.files_done += 1;
        meter.emit(cb, true);
    }
    let f = zipw.finish().map_err(map_zip_err)?;
    f.sync_all().map_err(|e| format!("写入压缩包失败：{e}"))?;
    Ok(())
}

fn zip_io_err(e: io::Error, cancel: &AtomicBool) -> String {
    if cancel.load(Ordering::Relaxed) || e.kind() == io::ErrorKind::Interrupted {
        CANCEL_MSG.into()
    } else {
        format!("写入 ZIP 失败：{e}")
    }
}

fn write_sevenz(
    plan: &[PlanEntry],
    tmp: &Path,
    opts: &CompressOptions,
    cancel: &AtomicBool,
    meter: &mut Meter,
    cb: &mut dyn FnMut(Progress),
) -> Result<(), String> {
    use sevenz_rust2::{encoder_options, ArchiveEntry, ArchiveWriter, Password};
    let mut writer = ArchiveWriter::create(tmp).map_err(|e| map_sevenz_err(&e))?;
    let lv = opts.level.sevenz_level();
    if opts.password.is_empty() {
        writer.set_content_methods(vec![encoder_options::Lzma2Options::from_level(lv).into()]);
    } else {
        writer.set_encrypt_header(true);
        writer.set_content_methods(vec![
            encoder_options::AesEncoderOptions::new(Password::from(opts.password.as_str())).into(),
            encoder_options::Lzma2Options::from_level(lv).into(),
        ]);
    }
    for pe in plan {
        check_cancel(cancel)?;
        if pe.is_dir {
            let entry = ArchiveEntry::from_path(&pe.src, pe.rel.clone());
            writer
                .push_archive_entry(entry, None::<io::Empty>)
                .map_err(|e| map_sevenz_err(&e))?;
            continue;
        }
        meter.current = pe.rel.clone();
        meter.emit(cb, true);
        let src = File::open(&pe.src).map_err(|e| format!("无法读取 {}：{e}", pe.src.display()))?;
        let entry = ArchiveEntry::from_path(&pe.src, pe.rel.clone());
        let rdr = CountReader { inner: src, meter: &mut *meter, cb: &mut *cb, cancel };
        let res = writer.push_archive_entry(entry, Some(rdr));
        if let Err(e) = res {
            if cancel.load(Ordering::Relaxed) {
                return Err(CANCEL_MSG.into());
            }
            if let sevenz_rust2::Error::Io(io_e, _) = &e {
                if io_e.kind() == io::ErrorKind::Interrupted {
                    return Err(CANCEL_MSG.into());
                }
            }
            return Err(map_sevenz_err(&e));
        }
        meter.files_done += 1;
        meter.emit(cb, true);
    }
    writer.finish().map_err(|e| format!("写入 7Z 失败：{e}"))?;
    Ok(())
}

fn write_tar_family(
    plan: &[PlanEntry],
    tmp: &Path,
    opts: &CompressOptions,
    cancel: &AtomicBool,
    meter: &mut Meter,
    cb: &mut dyn FnMut(Progress),
) -> Result<(), String> {
    let file = File::create(tmp).map_err(|e| format!("创建压缩包失败：{e}"))?;
    let finish_file = |f: File| -> Result<(), String> {
        f.sync_all().map_err(|e| format!("写入压缩包失败：{e}"))
    };
    match opts.format {
        CompressFormat::Tar => {
            let f = write_tar_stream(file, plan, cancel, meter, cb)?;
            finish_file(f)?;
        }
        CompressFormat::TarGz => {
            let enc = GzEncoder::new(file, Compression::new(opts.level.gz_level()));
            let enc = write_tar_stream(enc, plan, cancel, meter, cb)?;
            let f = enc.finish().map_err(|e| format!("写入 TAR.GZ 失败：{e}"))?;
            finish_file(f)?;
        }
        CompressFormat::TarXz => {
            let enc = XzEncoder::new(file, opts.level.xz_level());
            let enc = write_tar_stream(enc, plan, cancel, meter, cb)?;
            let f = enc.finish().map_err(|e| format!("写入 TAR.XZ 失败：{e}"))?;
            finish_file(f)?;
        }
        CompressFormat::Zip | CompressFormat::SevenZ => unreachable!(),
    }
    Ok(())
}

fn write_tar_stream<W: Write>(
    writer: W,
    plan: &[PlanEntry],
    cancel: &AtomicBool,
    meter: &mut Meter,
    cb: &mut dyn FnMut(Progress),
) -> Result<W, String> {
    let mut builder = tar::Builder::new(writer);
    for pe in plan {
        check_cancel(cancel)?;
        if pe.is_dir {
            let mut header = tar::Header::new_gnu();
            header.set_entry_type(tar::EntryType::Directory);
            header.set_size(0);
            header.set_mode(0o755);
            header.set_mtime(file_mtime(&pe.src));
            header.set_cksum();
            let name = format!("{}/", pe.rel.trim_end_matches('/'));
            builder
                .append_data(&mut header, &name, io::empty())
                .map_err(|e| format!("写入 TAR 失败：{e}"))?;
            continue;
        }
        meter.current = pe.rel.clone();
        meter.emit(cb, true);
        let src = File::open(&pe.src).map_err(|e| format!("无法读取 {}：{e}", pe.src.display()))?;
        let mut header = tar::Header::new_gnu();
        header.set_entry_type(tar::EntryType::Regular);
        header.set_size(pe.size);
        header.set_mode(0o644);
        header.set_mtime(file_mtime(&pe.src));
        header.set_cksum();
        {
            let mut rdr = CountReader { inner: src, meter: &mut *meter, cb: &mut *cb, cancel };
            builder
                .append_data(&mut header, &pe.rel, &mut rdr)
                .map_err(|e| zip_io_err(e, cancel))?;
        }
        meter.files_done += 1;
        meter.emit(cb, true);
    }
    let inner = builder.into_inner().map_err(|e| format!("写入 TAR 失败：{e}"))?;
    Ok(inner)
}

fn file_mtime(path: &Path) -> u64 {
    fs::metadata(path)
        .ok()
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

// ───────────────────────────── 测试 ─────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    fn tmpdir(name: &str) -> PathBuf {
        let base = std::env::temp_dir().join(format!(
            "ff_archive_test_{}_{}_{}",
            name,
            std::process::id(),
            SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()
        ));
        fs::create_dir_all(&base).unwrap();
        base
    }

    fn make_sources(root: &Path) -> Vec<PathBuf> {
        let a = root.join("资料");
        fs::create_dir_all(a.join("空目录")).unwrap();
        fs::write(a.join("hello.txt"), b"hello archive world\n".repeat(200)).unwrap();
        fs::write(a.join("中文 名.txt"), b"nested content 1234567890\n".repeat(120)).unwrap();
        let b = root.join("single.bin");
        fs::write(&b, vec![7u8; 4096]).unwrap();
        vec![a, b]
    }

    #[test]
    fn sanitize_blocks_traversal_and_absolute_paths() {
        assert!(sanitize_entry_path("../../etc/passwd").is_none());
        assert!(sanitize_entry_path("/etc/passwd").is_none());
        assert!(sanitize_entry_path("\\Windows\\System32\\evil.dll").is_none());
        assert!(sanitize_entry_path("C:\\Users\\a\\b.txt").is_none());
        assert!(sanitize_entry_path("\\\\server\\share\\x").is_none());
        assert!(sanitize_entry_path("a/../../b").is_none());
        assert_eq!(sanitize_entry_path("dir/./ok.txt").unwrap(), PathBuf::from("dir").join("ok.txt"));
        assert!(sanitize_entry_path("a:b.txt").is_none());
        assert_eq!(sanitize_entry_path("a?b*.txt").unwrap(), PathBuf::from("a_b_.txt"));
        assert_eq!(sanitize_entry_path("CON.txt").unwrap(), PathBuf::from("_CON.txt"));
        assert_eq!(sanitize_entry_path("目录/子目录/文件.txt").unwrap(), PathBuf::from("目录/子目录/文件.txt"));
    }

    #[test]
    fn roundtrip_zip_7z_tars() {
        let base = tmpdir("roundtrip");
        let src_root = base.join("src");
        fs::create_dir_all(&src_root).unwrap();
        let roots = make_sources(&src_root);
        for fmt in CompressFormat::ALL {
            let out = base.join(format!("pack.{}", fmt.ext()));
            let opts = CompressOptions {
                format: fmt,
                level: CompressLevel::Fast,
                password: String::new(),
                overwrite: false,
            };
            let cancel = Arc::new(AtomicBool::new(false));
            let mut saw_progress = false;
            let sum = compress_paths(&roots, &out, &opts, &cancel, &mut |_p| saw_progress = true)
                .unwrap_or_else(|e| panic!("压缩 {} 失败：{e}", fmt.label()));
            assert!(out.is_file());
            assert_eq!(sum.files, 3, "{}", fmt.label());
            assert!(sum.output_bytes > 0);
            assert!(saw_progress, "{} 应有进度回调", fmt.label());

            let info = inspect_archive(&out, "").unwrap_or_else(|e| panic!("读取 {} 失败：{e}", fmt.label()));
            assert_eq!(info.kind.label(), fmt.label());
            let dest = base.join(format!("out_{}", fmt.key().replace('.', "_")));
            let mut eopts = ExtractOptions::default();
            eopts.conflict = ConflictPolicy::Overwrite;
            let res = extract_archive(&out, &dest, &eopts, &cancel, &mut |_p| {})
                .unwrap_or_else(|e| panic!("解压 {} 失败：{e}", fmt.label()));
            assert_eq!(res.files, 3);
            assert_eq!(
                fs::read(dest.join("资料").join("hello.txt")).unwrap(),
                fs::read(src_root.join("资料").join("hello.txt")).unwrap()
            );
            assert!(dest.join("资料").join("空目录").is_dir());
            assert_eq!(fs::read(dest.join("single.bin")).unwrap().len(), 4096);
        }
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn password_zip_and_7z_roundtrip() {
        let base = tmpdir("password");
        let src = base.join("secret.txt");
        fs::write(&src, b"top secret data 0123456789".repeat(100)).unwrap();
        for fmt in [CompressFormat::Zip, CompressFormat::SevenZ] {
            let out = base.join(format!("secret.{}", fmt.ext()));
            let opts = CompressOptions {
                format: fmt,
                level: CompressLevel::Fast,
                password: "p@ssw0rd-测试".into(),
                overwrite: true,
            };
            let cancel = Arc::new(AtomicBool::new(false));
            compress_paths(&[src.clone()], &out, &opts, &cancel, &mut |_| {}).unwrap();

            let mut bad = ExtractOptions::default();
            bad.password = "wrong".into();
            assert!(extract_archive(&out, &base.join("bad"), &bad, &cancel, &mut |_| {}).is_err());
            let mut good = ExtractOptions::default();
            good.password = opts.password.clone();
            let dest = base.join(format!("ok_{}", fmt.key()));
            extract_archive(&out, &dest, &good, &cancel, &mut |_| {}).unwrap();
            assert_eq!(fs::read(dest.join("secret.txt")).unwrap(), fs::read(&src).unwrap());
        }
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn single_stream_gz_bz2_xz() {
        let base = tmpdir("single");
        let data = b"single stream payload 1234567890\n".repeat(300);
        let src = base.join("payload.bin");
        fs::write(&src, &data).unwrap();
        // 通过创建临时 tar 只含一个文件的压缩包，再分别构造单文件流测试
        let tar_path = base.join("p.tar");
        let roots = vec![src.clone()];
        let opts = CompressOptions { format: CompressFormat::Tar, level: CompressLevel::Fast, password: String::new(), overwrite: true };
        let cancel = Arc::new(AtomicBool::new(false));
        compress_paths(&roots, &tar_path, &opts, &cancel, &mut |_| {}).unwrap();
        assert!(inspect_archive(&tar_path, "").unwrap().file_count == 1);

        for (name, kind) in [("a.gz", ArchiveKind::Gz), ("a.bz2", ArchiveKind::Bz2), ("a.xz", ArchiveKind::Xz)] {
            let out = base.join(name);
            let f = File::create(&out).unwrap();
            match kind {
                ArchiveKind::Gz => { let mut e = GzEncoder::new(f, Compression::fast()); e.write_all(&data).unwrap(); e.finish().unwrap(); }
                ArchiveKind::Bz2 => { let mut e = BzEncoder::new(f, bzip2::Compression::fast()); e.write_all(&data).unwrap(); e.finish().unwrap(); }
                ArchiveKind::Xz => { let mut e = XzEncoder::new(f, 1); e.write_all(&data).unwrap(); e.finish().unwrap(); }
                _ => unreachable!(),
            }
            assert_eq!(detect_kind(&out).unwrap(), kind);
            let dest = base.join(format!("out_{}", kind.label()));
            let res = extract_archive(&out, &dest, &ExtractOptions::default(), &cancel, &mut |_| {}).unwrap();
            assert_eq!(res.files, 1);
            assert_eq!(fs::read(dest.join("a")).unwrap(), data);
        }
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn conflict_policies_and_cancel() {
        let base = tmpdir("conflict");
        let src = base.join("doc.txt");
        fs::write(&src, b"new-value").unwrap();
        let out = base.join("d.zip");
        let opts = CompressOptions { format: CompressFormat::Zip, level: CompressLevel::Fast, password: String::new(), overwrite: true };
        let cancel = Arc::new(AtomicBool::new(false));
        compress_paths(&[src], &out, &opts, &cancel, &mut |_| {}).unwrap();

        let dest = base.join("dest");
        fs::create_dir_all(&dest).unwrap();
        fs::write(dest.join("doc.txt"), b"old").unwrap();
        let mut o = ExtractOptions::default();
        o.conflict = ConflictPolicy::Skip;
        extract_archive(&out, &dest, &o, &cancel, &mut |_| {}).unwrap();
        assert_eq!(fs::read(dest.join("doc.txt")).unwrap(), b"old");
        o.conflict = ConflictPolicy::Rename;
        extract_archive(&out, &dest, &o, &cancel, &mut |_| {}).unwrap();
        assert_eq!(fs::read(dest.join("doc_1.txt")).unwrap(), b"new-value");
        o.conflict = ConflictPolicy::Overwrite;
        extract_archive(&out, &dest, &o, &cancel, &mut |_| {}).unwrap();
        assert_eq!(fs::read(dest.join("doc.txt")).unwrap(), b"new-value");

        let cflag = Arc::new(AtomicBool::new(true));
        assert_eq!(extract_archive(&out, &dest, &o, &cflag, &mut |_| {}).unwrap_err(), CANCEL_MSG);
        assert_eq!(compress_paths(&[base.join("doc.txt")], &base.join("x.zip"), &opts, &cflag, &mut |_| {}).unwrap_err(), CANCEL_MSG);
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn zip_slip_archive_is_skipped() {
        let base = tmpdir("slip");
        let out = base.join("evil.zip");
        {
            let f = File::create(&out).unwrap();
            let mut zw = zip::ZipWriter::new(f);
            let opt = zip::write::SimpleFileOptions::default();
            zw.start_file("../../escape.txt", opt).unwrap();
            zw.write_all(b"bad").unwrap();
            zw.start_file("/abs.txt", opt).unwrap();
            zw.write_all(b"bad").unwrap();
            zw.start_file("safe/good.txt", opt).unwrap();
            zw.write_all(b"good").unwrap();
            zw.finish().unwrap();
        }
        let dest = base.join("dest");
        let cancel = Arc::new(AtomicBool::new(false));
        let res = extract_archive(&out, &dest, &ExtractOptions::default(), &cancel, &mut |_| {}).unwrap();
        assert_eq!(res.files, 1);
        assert_eq!(res.skipped, 2);
        assert!(dest.join("safe/good.txt").is_file());
        assert!(!base.join("escape.txt").exists());
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn rar_fixture_extract_if_present() {
        let base = tmpdir("rar");
        let fixture = base.join("crypted.rar");
        // 使用项目内附带的小样本（来自 unrar crate 测试数据）验证 RAR 引擎能正确解压
        let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets").join("testdata").join("crypted.rar");
        if !src.is_file() {
            return;
        }
        fs::copy(&src, &fixture).unwrap();
        let info = inspect_archive(&fixture, "").unwrap();
        assert_eq!(info.kind, ArchiveKind::Rar);
        assert!(info.encrypted);
        let cancel = Arc::new(AtomicBool::new(false));
        let mut o = ExtractOptions::default();
        o.password = "unrar".into();
        let res = extract_archive(&fixture, &base.join("out"), &o, &cancel, &mut |_| {}).unwrap();
        assert!(res.files >= 1);
        let _ = fs::remove_dir_all(&base);
    }
}
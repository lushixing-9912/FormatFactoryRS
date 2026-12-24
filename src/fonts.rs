//! 读取本机已安装字体家族名（纯 Rust 解析 SFNT / TTC 的 `name` 表）。
//!
//! 不依赖 GDI / DirectWrite / 外部命令，Windows 与 Linux 都可运行；
//! 字幕烧录下拉直接使用这些真实存在的字体家族名，避免列出未安装字体的“假选项”。

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// 排序优先级：常用中文字体 + 常见英文字体放前面，其余按字母排序。
const PREFERRED: &[&str] = &[
    "Microsoft YaHei",
    "DengXian",
    "SimHei",
    "SimSun",
    "KaiTi",
    "FangSong",
    "Noto Sans SC",
    "Noto Serif SC",
    "Noto Sans CJK SC",
    "Noto Serif CJK SC",
    "Source Han Sans SC",
    "Source Han Serif SC",
    "STKaiti",
    "STSong",
    "STXihei",
    "STFangsong",
    "STXingkai",
    "STXinwei",
    "STZhongsong",
    "STLiti",
    "STHupo",
    "STCaiyun",
    "FZShuTi",
    "FZYaoTi",
    "YouYuan",
    "LiSu",
    "Arial",
    "Arial Black",
    "Segoe UI",
    "Calibri",
    "Georgia",
    "Times New Roman",
    "Verdana",
    "Consolas",
];

/// 本机可用字体家族（带缓存，借用静态切片，避免每帧克隆）。
pub fn installed_families_ref() -> &'static [String] {
    static CACHE: OnceLock<Vec<String>> = OnceLock::new();
    CACHE.get_or_init(load_installed_families).as_slice()
}

/// 本机可用字体家族（独立 Vec）。
pub fn installed_families() -> Vec<String> {
    installed_families_ref().to_vec()
}

/// 供测试/诊断使用：不读缓存重新扫描。
pub fn scan_installed_families() -> Vec<String> {
    load_installed_families()
}

fn load_installed_families() -> Vec<String> {
    let mut found: BTreeSet<String> = BTreeSet::new();
    let mut files: Vec<PathBuf> = Vec::new();
    for dir in font_dirs() {
        if dir.is_file() {
            files.push(dir);
        } else if let Ok(rd) = std::fs::read_dir(&dir) {
            for entry in rd.flatten() {
                let path = entry.path();
                if path.is_file() {
                    files.push(path);
                }
            }
        }
    }
    for path in files {
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_ascii_lowercase())
            .unwrap_or_default();
        if !matches!(ext.as_str(), "ttf" | "ttc" | "otf" | "otc") {
            continue;
        }
        if let Ok(bytes) = std::fs::read(&path) {
            for fam in families_from_font_bytes(&bytes) {
                if is_user_facing_family(&fam) {
                    found.insert(fam);
                }
            }
        }
    }
    // 某些精简环境读不到字体目录时，仍然给出常用中文字体候选，保证下拉可用。
    if found.is_empty() {
        for f in [
            "Microsoft YaHei",
            "SimHei",
            "SimSun",
            "KaiTi",
            "FangSong",
            "Noto Sans SC",
            "Source Han Sans SC",
            "Arial",
        ] {
            found.insert(f.to_string());
        }
    }
    let mut list: Vec<String> = found.into_iter().collect();
    list.sort_by(|a, b| {
        let pa = preferred_rank(a);
        let pb = preferred_rank(b);
        pa.cmp(&pb)
            .then_with(|| a.to_lowercase().cmp(&b.to_lowercase()))
    });
    list.dedup();
    list
}

fn font_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    #[cfg(windows)]
    {
        let windir = std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".into());
        dirs.push(PathBuf::from(windir).join("Fonts"));
        if let Ok(local) = std::env::var("LOCALAPPDATA") {
            dirs.push(PathBuf::from(local).join("Microsoft").join("Windows").join("Fonts"));
        }
    }
    #[cfg(not(windows))]
    {
        dirs.push(PathBuf::from("/usr/share/fonts"));
        dirs.push(PathBuf::from("/usr/local/share/fonts"));
        if let Ok(home) = std::env::var("HOME") {
            dirs.push(PathBuf::from(home).join(".fonts"));
            dirs.push(PathBuf::from(home).join(".local/share/fonts"));
        }
        // Linux 字体目录通常有多层子目录，这里递归收集文件。
        let mut out = Vec::new();
        for d in dirs {
            collect_font_files(&d, &mut out);
        }
        return out;
    }
    dirs
}

#[cfg(not(windows))]
fn collect_font_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for entry in rd.flatten() {
        let p = entry.path();
        if p.is_dir() {
            collect_font_files(&p, out);
        } else {
            out.push(p);
        }
    }
}

fn preferred_rank(name: &str) -> usize {
    PREFERRED
        .iter()
        .position(|p| p.eq_ignore_ascii_case(name))
        .unwrap_or(PREFERRED.len())
}

fn is_user_facing_family(name: &str) -> bool {
    let n = name.trim();
    if n.is_empty() || n.len() > 80 {
        return false;
    }
    let lower = n.to_ascii_lowercase();
    // 图标/符号/数学专用字体不适合做字幕字体，混进列表只会干扰选择。
    let blocked = [
        "wingdings",
        "webdings",
        "marlett",
        "mdl2",
        "emoji",
        "symbol",
        "holo",
        "bookshelf",
        "reference specialty",
        "ms sans serif",
        "ms serif",
        "small fonts",
        "courier 10",
        "office preview",
        "cambria math",
    ];
    if blocked.iter().any(|b| lower.contains(b)) {
        return false;
    }
    !n.chars().any(|c| c.is_control())
}

/// 从一个字体文件字节流中解析所有 face 的家族名（TTC 会返回多个）。
pub fn families_from_font_bytes(data: &[u8]) -> Vec<String> {
    if data.len() < 12 {
        return Vec::new();
    }
    let mut offsets = Vec::new();
    if &data[0..4] == b"ttcf" {
        let n = read_u32(data, 8).unwrap_or(0) as usize;
        for i in 0..n.min(64) {
            if let Some(off) = read_u32(data, 12 + i * 4) {
                offsets.push(off as usize);
            }
        }
    } else {
        offsets.push(0);
    }
    let mut out = Vec::new();
    for off in offsets {
        if let Some(name) = family_name_from_face(data, off) {
            if !out.iter().any(|x: &String| x.eq_ignore_ascii_case(&name)) {
                out.push(name);
            }
        }
    }
    out
}

fn family_name_from_face(data: &[u8], face_off: usize) -> Option<String> {
    if face_off + 12 > data.len() {
        return None;
    }
    let num_tables = read_u16(data, face_off + 4)? as usize;
    let mut name_off = None;
    let mut name_len = 0usize;
    for i in 0..num_tables.min(256) {
        let rec = face_off + 12 + i * 16;
        if rec + 16 > data.len() {
            break;
        }
        if &data[rec..rec + 4] == b"name" {
            name_off = read_u32(data, rec + 8).map(|v| v as usize);
            name_len = read_u32(data, rec + 12).unwrap_or(0) as usize;
            break;
        }
    }
    let name_off = name_off?;
    if name_off + 6 > data.len() {
        return None;
    }
    let table = &data[name_off..data.len().min(name_off.saturating_add(name_len.max(6)))];
    parse_name_table(table)
}

fn parse_name_table(table: &[u8]) -> Option<String> {
    if table.len() < 6 {
        return None;
    }
    let count = read_u16(table, 2)? as usize;
    let string_off = read_u16(table, 4)? as usize;
    // (name_id, platform, language, score, text)
    let mut candidates: Vec<(u16, u16, u16, u8, String)> = Vec::new();
    for i in 0..count.min(4096) {
        let rec = 6 + i * 12;
        if rec + 12 > table.len() {
            break;
        }
        let platform = read_u16(table, rec)?;
        let encoding = read_u16(table, rec + 2)?;
        let language = read_u16(table, rec + 4)?;
        let name_id = read_u16(table, rec + 6)?;
        if !matches!(name_id, 1 | 16) {
            continue;
        }
        let len = read_u16(table, rec + 8)? as usize;
        let off = read_u16(table, rec + 10)? as usize;
        let start = string_off.saturating_add(off);
        let end = start.saturating_add(len).min(table.len());
        if start >= end || start >= table.len() {
            continue;
        }
        let raw = &table[start..end];
        let text = decode_name_string(raw, platform, encoding, language);
        let text = clean_family_text(&text);
        if text.is_empty() {
            continue;
        }
        // 打分：nameID 16 优先于 1；Windows 英文 > Windows 其它语言 > Mac Roman。
        let mut score = 0u8;
        if name_id == 16 {
            score += 80;
        }
        if platform == 3 {
            score += 40;
            if language == 0x0409 {
                score += 25;
            } else if language & 0x3FF == 0x09 {
                score += 15;
            }
        } else if platform == 0 {
            score += 30;
        } else if platform == 1 {
            score += 10;
            if language == 0 {
                score += 10;
            }
        }
        // 跳过纯符号名
        candidates.push((name_id, platform, language, score, text));
    }
    candidates.sort_by(|a, b| b.3.cmp(&a.3));
    candidates.into_iter().map(|x| x.4).next()
}

fn decode_name_string(raw: &[u8], platform: u16, _encoding: u16, _language: u16) -> String {
    if matches!(platform, 0 | 3) {
        let units: Vec<u16> = raw
            .chunks_exact(2)
            .map(|c| u16::from_be_bytes([c[0], c[1]]))
            .collect();
        String::from_utf16_lossy(&units)
    } else {
        // Mac Roman 的 ASCII 部分直接兼容；高位按 Latin-1 近似处理，足够覆盖常见字体名。
        raw.iter().map(|&b| b as char).collect()
    }
}

fn clean_family_text(s: &str) -> String {
    let mut out = String::new();
    for ch in s.chars() {
        if ch == '\0' || ch.is_control() {
            continue;
        }
        out.push(ch);
    }
    let mut t = out.trim().trim_start_matches('@').trim().to_string();
    // 某些旧字体把 "Regular" / "Bold" 拼进家族名，去掉尾部的字重字样。
    for suffix in [" Regular", " Bold", " Italic", " Light", " Medium", " Semibold", " Semilight"] {
        if t.len() > suffix.len() && t.to_ascii_lowercase().ends_with(&suffix.to_ascii_lowercase()) {
            let new_len = t.len() - suffix.len();
            t.truncate(new_len);
        }
    }
    t.trim().to_string()
}

fn read_u16(data: &[u8], off: usize) -> Option<u16> {
    let b = data.get(off..off + 2)?;
    Some(u16::from_be_bytes([b[0], b[1]]))
}

fn read_u32(data: &[u8], off: usize) -> Option<u32> {
    let b = data.get(off..off + 4)?;
    Some(u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scans_windows_or_fallback_fonts() {
        let fonts = scan_installed_families();
        assert!(!fonts.is_empty(), "字体列表不应为空");
        assert!(
            fonts.iter().any(|f| f.contains("YaHei") || f.contains("Noto") || f == "SimHei" || f == "Arial"),
            "应包含常见字体，实际：{fonts:?}"
        );
        // 打印出来供人工核对字体家族名
        println!("字体数量={} 前40项={:?}", fonts.len(), &fonts.iter().take(40).collect::<Vec<_>>());
    }
}
//! 系统字体目录在工作线程中枚举。Windows 以 DirectWrite 为主，
//! 以当前用户字体注册表补全遗漏的文件，同时保留旧版 GDI 可见的族名。

#[cfg(windows)]
mod directwrite;
#[cfg(windows)]
mod registered;

use crate::dto::FontFamily;
use std::collections::BTreeSet;
use std::sync::{Mutex, OnceLock};

/// 进程内枚举缓存（含 is_monospace/has_cjk 属性）
static SYSTEM_FONTS_CACHE: OnceLock<Mutex<Option<Vec<FontFamily>>>> = OnceLock::new();

fn system_fonts_cache() -> &'static Mutex<Option<Vec<FontFamily>>> {
    SYSTEM_FONTS_CACHE.get_or_init(|| Mutex::new(None))
}

pub mod commands {
    use super::*;

    /// 枚举本机真实安装的系统字体（不掺杂未安装的虚假推荐项）
    /// force_refresh 跳过进程缓存，供重新打开字体选择器时使用。
    #[tauri::command]
    pub async fn list_system_fonts(force_refresh: Option<bool>) -> Result<Vec<FontFamily>, String> {
        tauri::async_runtime::spawn_blocking(move || {
            // A refresh holds the lock through enumeration, so overlapping requests
            // cannot publish an older snapshot after a newer one.
            let mut cache = system_fonts_cache().lock().unwrap();
            if !force_refresh.unwrap_or(false) {
                if let Some(fonts) = cache.as_ref() {
                    return Ok(fonts.clone());
                }
            }
            let fonts = super::enumerate_and_classify()
                .map_err(|error| format!("system_font_error:{error}"))?;
            *cache = Some(fonts.clone());
            Ok(fonts)
        })
        .await
        .map_err(|error| format!("system_font_error:{error}"))?
    }
}

fn enumerate_and_classify() -> Result<Vec<FontFamily>, String> {
    let mut fonts = enumerate_system_fonts();
    if fonts.is_empty() {
        fonts = classify_names(fallback_font_kit_enumeration());
    }
    if fonts.is_empty() {
        return Err("empty".into());
    }
    fonts.sort_unstable_by(|left, right| left.family.cmp(&right.family));
    Ok(fonts)
}

fn classify_names(raw_names: Vec<String>) -> Vec<FontFamily> {
    raw_names
        .iter()
        .map(|name| name.trim())
        .filter(|name| !name.is_empty() && !name.starts_with('@'))
        .collect::<BTreeSet<_>>()
        .into_iter()
        .map(|name| {
            let lower = name.to_lowercase();
            let is_monospace = lower.contains("mono")
                || lower.contains("code")
                || lower.contains("consolas")
                || lower.contains("courier")
                || lower.contains("typewriter")
                || lower.contains("terminal")
                || lower.contains("fixed")
                || lower.contains("source code pro")
                || lower.contains("fira code")
                || lower.contains("jetbrains mono")
                || lower.contains("maple mono")
                || lower.contains("cascadia");
            let has_cjk = name
                .chars()
                .any(|c| (c as u32) >= 0x4E00 && (c as u32) <= 0x9FFF)
                || lower.contains("yahei")
                || lower.contains("simsun")
                || lower.contains("simhei")
                || lower.contains("kaiti")
                || lower.contains("fangsong")
                || lower.contains("dengxian")
                || lower.contains("noto sans sc")
                || lower.contains("noto serif sc")
                || lower.contains("source han")
                || lower.contains("pingfang")
                || lower.contains("songti")
                || lower.contains("heiti")
                || lower.contains("yu gothic")
                || lower.contains("meiryo")
                || lower.contains("malgun")
                || lower.contains("jhenghei")
                || lower.contains("mingliu")
                || lower.contains("lxgw")
                || lower.contains("xiawu")
                || lower.contains("sarasa")
                || lower.contains("maple")
                || lower.contains("wenquanyi");
            FontFamily {
                family: name.into(),
                aliases: Vec::new(),
                user_faces: Vec::new(),
                is_monospace,
                has_cjk,
            }
        })
        .collect()
}

#[cfg(windows)]
fn enumerate_system_fonts() -> Vec<FontFamily> {
    let mut fonts = directwrite::enumerate().unwrap_or_default();
    registered::complete_catalog(&mut fonts);
    let known_names: BTreeSet<_> = fonts
        .iter()
        .flat_map(|font| std::iter::once(&font.family).chain(&font.aliases))
        .map(|name| name.to_lowercase())
        .collect();
    fonts.extend(
        classify_names(enumerate_system_fonts_gdi())
            .into_iter()
            .filter(|font| !known_names.contains(&font.family.to_lowercase())),
    );
    fonts
}

/// GDI EnumFontFamiliesExW 原生枚举。
/// 行为与原 PowerShell 方案一致：族内任一非 SYMBOL_CHARSET 字体即列出（纯符号字体剔除）。
#[cfg(windows)]
fn enumerate_system_fonts_gdi() -> Vec<String> {
    use std::collections::HashMap;
    use windows::Win32::Foundation::LPARAM;
    use windows::Win32::Graphics::Gdi::{FONT_CHARSET, LOGFONTW};

    const SYMBOL_CHARSET: u8 = 2; // wingdi.h
    const DEFAULT_CHARSET: u8 = 1; // wingdi.h

    /// 回调收集状态：族名 → 是否存在非符号字符集的字体
    struct EnumContext {
        has_text: HashMap<String, bool>,
    }

    // GDI 回调：每个已安装字体调用一次；同族多字重/斜体会多次回调
    unsafe extern "system" fn enum_font_proc(
        lpelfw: *const LOGFONTW,
        _lpntm: *const windows::Win32::Graphics::Gdi::TEXTMETRICW,
        _font_type: u32,
        lparam: LPARAM,
    ) -> i32 {
        if lpelfw.is_null() {
            return 1;
        }
        let face = &*lpelfw;
        let name_len = face.lfFaceName.iter().position(|&c| c == 0).unwrap_or(32);
        if name_len == 0 {
            return 1;
        }
        let name = String::from_utf16_lossy(&face.lfFaceName[..name_len]);
        if name.starts_with('@') {
            return 1;
        }
        let ctx = &mut *(lparam.0 as *mut EnumContext);
        let entry = ctx.has_text.entry(name).or_insert(false);
        if face.lfCharSet != FONT_CHARSET(SYMBOL_CHARSET) {
            *entry = true;
        }
        1
    }

    unsafe {
        use windows::Win32::Graphics::Gdi::{CreateCompatibleDC, DeleteDC, EnumFontFamiliesExW};

        let hdc = CreateCompatibleDC(None);
        if hdc.is_invalid() {
            return Vec::new();
        }
        let mut logfont: LOGFONTW = std::mem::zeroed();
        logfont.lfCharSet = FONT_CHARSET(DEFAULT_CHARSET);

        let mut ctx = EnumContext {
            has_text: HashMap::new(),
        };
        let ctx_ptr = &mut ctx as *mut EnumContext;

        // EnumFontFamiliesExW 遍历所有字符集的字体族
        let _ = EnumFontFamiliesExW(
            hdc,
            &logfont,
            Some(enum_font_proc),
            LPARAM(ctx_ptr as isize),
            0,
        );
        let _ = DeleteDC(hdc);

        ctx.has_text
            .into_iter()
            .filter(|(_, has_text)| *has_text)
            .map(|(name, _)| name)
            .collect()
    }
}

#[cfg(not(windows))]
fn enumerate_system_fonts() -> Vec<FontFamily> {
    if let Ok(output) = std::process::Command::new("fc-list")
        .args([":", "family"])
        .output()
    {
        if output.status.success() {
            let text = String::from_utf8_lossy(&output.stdout);
            return classify_names(
                text.lines()
                    .filter_map(|line| line.split(',').next().map(str::to_owned))
                    .collect(),
            );
        }
    }
    Vec::new()
}

/// font-kit 兜底枚举
fn fallback_font_kit_enumeration() -> Vec<String> {
    let mut list = Vec::new();
    let source = font_kit::source::SystemSource::new();
    if let Ok(handles) = source.all_fonts() {
        for handle in handles {
            if let Ok(font) = handle.load() {
                let name = font.family_name();
                if !name.is_empty() && !name.starts_with('@') {
                    list.push(name);
                }
            }
        }
    }
    list
}

#[cfg(test)]
mod tests {
    /// GDI 枚举在本机应返回非空列表且包含常见中文字体族
    #[test]
    #[cfg(windows)]
    fn gdi_enumeration_returns_common_families() {
        let fonts = super::enumerate_system_fonts_gdi();
        assert!(!fonts.is_empty(), "GDI 枚举不应为空");
        // Windows 一定存在 Segoe UI
        let has_segoe = fonts.iter().any(|f| f.eq_ignore_ascii_case("Segoe UI"));
        assert!(
            has_segoe,
            "应包含 Segoe UI，实际样例: {:?}",
            &fonts[..fonts.len().min(5)]
        );
    }
}

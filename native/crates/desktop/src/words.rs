//! App-specific compounds that the general Chinese dictionary splits into
//! short words (e.g. 文件 + 夹). Only inspect the vicinity of the hit.
use std::ops::Range;

const TERMS: &[&str] = &[
    "资源管理器",
    "文件夹",
    "输入法",
    "剪贴板",
    "滚动条",
    "编辑器",
    "快捷键",
    "工具栏",
    "侧边栏",
    "状态栏",
    "标签页",
    "代码块",
    "引用块",
    "提示块",
    "折叠块",
    "命令面板",
    "思维导图",
    "多维表格",
    "工作区",
    "可视化",
    "源代码",
    "复选框",
    "选项卡",
];

pub(crate) fn at(text: &str, byte: usize) -> Range<usize> {
    if text.is_empty() {
        return 0..0;
    }
    let byte = text.floor_char_boundary(byte.min(text.len() - 1));
    if !text.as_bytes()[byte].is_ascii() {
        for term in TERMS {
            let start = text.ceil_char_boundary((byte + 1).saturating_sub(term.len()));
            let end = text.floor_char_boundary((byte + term.len()).min(text.len()));
            if let Some(offset) = text[start..end].find(term) {
                return start + offset..start + offset + term.len();
            }
        }
    }
    cpui::words::at(text, byte)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dictionary_and_document_terms_select_whole_words_without_splitting_graphemes() {
        for (line, word) in [
            ("打开资源管理器里的文件夹", "资源管理器"),
            ("打开资源管理器里的文件夹", "文件夹"),
            ("中文输入法", "输入法"),
            ("我喜欢自然语言", "喜欢"),
            ("写作不必来回切换工具", "切换"),
            ("山间，清晨", "，"),
            ("let user_name = data;", "user_name"),
            ("I don't know", "don't"),
            ("我的👩‍💻笔记", "👩‍💻"),
            ("cafe\u{301} au lait", "cafe\u{301}"),
        ] {
            let first = line.find(word).unwrap();
            for pos in first..first + word.len() {
                assert_eq!(&line[at(line, pos)], word, "{line} at {pos}");
            }
        }
        assert_eq!(at("", 0), 0..0);
        assert_eq!(at("你好", 6), 0..6);
    }
}

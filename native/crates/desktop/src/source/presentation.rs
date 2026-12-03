use super::{Indentation, ROW_HEIGHT, SourceEditor, TOP_PAD};

#[derive(Clone, Copy)]
pub(crate) struct Presentation {
    pub(super) font_size: f32,
    pub(super) row_height: f32,
    pub(super) numbers: bool,
    pub(super) whitespace: bool,
    pub(super) endings: bool,
    pub(super) guides: bool,
    pub(super) markdown: Option<crate::rich::Presentation>,
    indentation: Indentation,
}

impl Presentation {
    pub(crate) fn new(settings: &noteboard_settings::Settings) -> Self {
        let editor = &settings.editor;
        let typography = &settings.typography;
        let font_size = typography.mono_font_size.clamp(8, 48) as f32;
        let line_height = typography.mono_line_height.clamp(1.0, 3.0) as f32;
        Self {
            font_size,
            row_height: (font_size * line_height).ceil(),
            numbers: editor.show_line_numbers,
            whitespace: editor.show_whitespace,
            endings: editor.show_line_endings,
            guides: editor.show_indent_guides,
            markdown: None,
            indentation: Indentation {
                width: editor.tab_size.clamp(1, 8) as usize,
                spaces: editor.insert_spaces,
            },
        }
    }

    pub(crate) fn for_markdown(mut self, presentation: crate::rich::Presentation) -> Self {
        self.markdown = Some(presentation);
        self
    }

    pub(super) fn top_pad(self) -> f32 {
        if self.markdown.is_some() {
            4.0
        } else {
            TOP_PAD
        }
    }
}

impl Default for Presentation {
    fn default() -> Self {
        Self {
            font_size: 14.0,
            row_height: ROW_HEIGHT,
            numbers: true,
            whitespace: false,
            endings: false,
            guides: true,
            markdown: None,
            indentation: Indentation::default(),
        }
    }
}

impl SourceEditor {
    pub(crate) fn configure(&mut self, presentation: Presentation) {
        let previous = self.presentation;
        if previous.row_height != presentation.row_height {
            self.view.top *= f64::from(presentation.row_height / previous.row_height);
        }
        if previous.font_size != presentation.font_size {
            self.display.reset_rows();
            self.lines.invalidate_from(0);
            self.view.reveal = true;
        }
        if !self.custom_indentation && presentation.indentation != self.buffer.indentation {
            self.apply_indentation(presentation.indentation);
        }
        self.presentation = presentation;
    }
}

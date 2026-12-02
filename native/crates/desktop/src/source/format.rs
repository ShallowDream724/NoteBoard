#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum LineEnding {
    Lf,
    Crlf,
    Cr,
}

impl LineEnding {
    pub fn detect(text: &str) -> Self {
        match text.find(['\r', '\n']).map(|i| &text[i..]) {
            Some(rest) if rest.starts_with("\r\n") => Self::Crlf,
            Some(rest) if rest.starts_with('\r') => Self::Cr,
            _ => Self::Lf,
        }
    }

    pub fn detect_rope(text: &ropey::Rope) -> Self {
        let mut bytes = text.bytes();
        match bytes.find(|byte| matches!(byte, b'\r' | b'\n')) {
            Some(b'\r') if bytes.next() == Some(b'\n') => Self::Crlf,
            Some(b'\r') => Self::Cr,
            _ => Self::Lf,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Lf => "LF",
            Self::Crlf => "CRLF",
            Self::Cr => "CR",
        }
    }

    pub(super) fn separator(self) -> &'static str {
        match self {
            Self::Lf => "\n",
            Self::Crlf => "\r\n",
            Self::Cr => "\r",
        }
    }

    pub fn normalize(self, text: &str) -> String {
        let lf = text.replace("\r\n", "\n").replace('\r', "\n");
        if self == Self::Lf {
            lf
        } else {
            lf.replace('\n', self.separator())
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Indentation {
    pub width: usize,
    pub spaces: bool,
}

impl Default for Indentation {
    fn default() -> Self {
        Self {
            width: 2,
            spaces: true,
        }
    }
}

impl Indentation {
    pub(super) fn column(self, bytes: impl Iterator<Item = u8>) -> usize {
        bytes.fold(0, |column, byte| self.advance(column, byte))
    }

    pub(super) fn advance(self, column: usize, byte: u8) -> usize {
        if byte == b'\t' {
            column + self.width - column % self.width
        } else {
            column + 1
        }
    }

    pub(super) fn prefix(self, width: usize) -> String {
        if self.spaces {
            " ".repeat(width)
        } else {
            "\t".repeat(width / self.width) + &" ".repeat(width % self.width)
        }
    }
}

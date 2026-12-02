//! System dialogs to open files or folders and to save files.

use std::hash::Hash;
use std::path::PathBuf;

use crate::id::Id;
use crate::ui::Ui;

/// The kind of a file dialog.
///
/// # Examples
///
/// ```
/// use cpui::{FileDialog, FileDialogKind};
///
/// assert_eq!(FileDialog::open_folder().kind, FileDialogKind::OpenFolder);
/// assert_eq!(FileDialog::save_file().kind, FileDialogKind::SaveFile);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum FileDialogKind {
    /// Chooses one file.
    OpenFile,
    /// Chooses one or more files.
    OpenFiles,
    /// Chooses one folder.
    OpenFolder,
    /// Chooses where to save and under which name.
    SaveFile,
}

/// A file type filter: a name and extensions without the dot.
///
/// Add one with [`FileDialog::filter`].
///
/// # Examples
///
/// ```
/// use cpui::FileDialog;
///
/// let dialog = FileDialog::open_file().filter("Images", &["png", "jpg"]);
/// let filter = &dialog.filters[0];
/// assert_eq!(filter.name, "Images");
/// assert_eq!(filter.extensions, ["png", "jpg"]);
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct FileFilter {
    /// The name shown, such as “Images”.
    pub name: String,
    /// Extensions without the dot, such as `png`.
    pub extensions: Vec<String>,
}

/// A system file dialog, opened with [`Ui::show_file_dialog`].
///
/// Linux needs `zenity` or `kdialog`, else nothing shows. iOS and Android are unsupported and never
/// produce a result.
///
/// # Examples
///
/// ```
/// use cpui::FileDialog;
///
/// let dialog = FileDialog::open_files()
///     .title("Choose images")
///     .filter("Images", &["png", "jpg"])
///     .directory("/tmp");
/// assert_eq!(dialog.filters[0].extensions, ["png", "jpg"]);
///
/// let save = FileDialog::save_file().file_name("Untitled.txt");
/// assert_eq!(save.file_name.as_deref(), Some("Untitled.txt"));
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct FileDialog {
    /// The kind.
    pub kind: FileDialogKind,
    /// The title. `None` lets the system decide.
    pub title: Option<String>,
    /// The folder the dialog opens in. `None` lets the system decide.
    pub directory: Option<PathBuf>,
    /// The file name filled in when saving.
    pub file_name: Option<String>,
    /// The file types to choose from. Empty allows any. On macOS all filters are merged into one.
    pub filters: Vec<FileFilter>,
}

impl FileDialog {
    fn new(kind: FileDialogKind) -> FileDialog {
        FileDialog {
            kind,
            title: None,
            directory: None,
            file_name: None,
            filters: Vec::new(),
        }
    }

    /// Creates a dialog that chooses one file.
    ///
    /// # Examples
    ///
    /// ```
    /// # use cpui::FileDialog;
    /// # let mut document = None;
    /// # cpui::doctest::show(move |ui| {
    /// if ui.button("Open…").clicked() {
    ///     ui.show_file_dialog("open", FileDialog::open_file());
    /// }
    /// if let Some([path]) = ui.file_dialog_result("open") {
    ///     document = Some(path.clone());
    /// }
    /// # });
    /// ```
    pub fn open_file() -> FileDialog {
        FileDialog::new(FileDialogKind::OpenFile)
    }

    /// Creates a dialog that chooses one or more files.
    ///
    /// # Examples
    ///
    /// ```
    /// # use cpui::FileDialog;
    /// # let mut photos = Vec::new();
    /// # cpui::doctest::show(move |ui| {
    /// if ui.button("Add photos…").clicked() {
    ///     let dialog = FileDialog::open_files().filter("Photos", &["jpg", "heic"]);
    ///     ui.show_file_dialog("photos", dialog);
    /// }
    /// if let Some(paths) = ui.file_dialog_result("photos") {
    ///     photos.extend_from_slice(paths);
    /// }
    /// # });
    /// ```
    pub fn open_files() -> FileDialog {
        FileDialog::new(FileDialogKind::OpenFiles)
    }

    /// Creates a dialog that chooses one folder.
    ///
    /// # Examples
    ///
    /// ```
    /// # use cpui::FileDialog;
    /// # cpui::doctest::show(move |ui| {
    /// if ui.button("Choose folder…").clicked() {
    ///     ui.show_file_dialog("folder", FileDialog::open_folder());
    /// }
    /// # });
    /// ```
    pub fn open_folder() -> FileDialog {
        FileDialog::new(FileDialogKind::OpenFolder)
    }

    /// Creates a dialog that chooses where to save and under which name.
    ///
    /// The system asks before replacing an existing file.
    ///
    /// # Examples
    ///
    /// ```
    /// # use cpui::FileDialog;
    /// # let text = String::from("Content");
    /// # cpui::doctest::show(move |ui| {
    /// if ui.button("Save as…").clicked() {
    ///     ui.show_file_dialog("save", FileDialog::save_file().file_name("Untitled.txt"));
    /// }
    /// if let Some([path]) = ui.file_dialog_result("save") {
    ///     let _ = std::fs::write(path, &text);
    /// }
    /// # });
    /// ```
    pub fn save_file() -> FileDialog {
        FileDialog::new(FileDialogKind::SaveFile)
    }

    /// Sets the title.
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::FileDialog;
    ///
    /// let dialog = FileDialog::open_folder().title("Choose a backup location");
    /// assert_eq!(dialog.title.as_deref(), Some("Choose a backup location"));
    /// ```
    #[must_use]
    pub fn title(mut self, title: impl Into<String>) -> FileDialog {
        self.title = Some(title.into());
        self
    }

    /// Sets the folder the dialog opens in.
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::FileDialog;
    ///
    /// let home = std::env::home_dir().unwrap_or_default();
    /// let dialog = FileDialog::open_file().directory(home.join("Downloads"));
    /// assert!(dialog.directory.is_some());
    /// ```
    #[must_use]
    pub fn directory(mut self, directory: impl Into<PathBuf>) -> FileDialog {
        self.directory = Some(directory.into());
        self
    }

    /// Sets the file name filled in when saving.
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::FileDialog;
    ///
    /// let dialog = FileDialog::save_file().file_name("Report.pdf");
    /// assert_eq!(dialog.file_name.as_deref(), Some("Report.pdf"));
    /// ```
    #[must_use]
    pub fn file_name(mut self, name: impl Into<String>) -> FileDialog {
        self.file_name = Some(name.into());
        self
    }

    /// Appends a file type: its name and extensions without the dot.
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::FileDialog;
    ///
    /// let dialog = FileDialog::open_files()
    ///     .filter("Images", &["png", "jpg"])
    ///     .filter("Documents", &["pdf"]);
    /// assert_eq!(dialog.filters.len(), 2);
    /// ```
    #[must_use]
    pub fn filter(mut self, name: impl Into<String>, extensions: &[&str]) -> FileDialog {
        let extensions = extensions.iter().map(|e| (*e).to_owned()).collect();
        let name = name.into();
        self.filters.push(FileFilter { name, extensions });
        self
    }
}

fn dialog_id(key: impl Hash) -> Id {
    Id::ROOT.with(("file dialog", key))
}

impl Ui<'_> {
    /// Opens the file dialog `dialog` after this frame.
    ///
    /// [`Ui::file_dialog_result`] returns its result for the same `key`.
    ///
    /// Non-blocking: the result comes in a later frame. Ignored while a dialog is open.
    ///
    /// # Examples
    ///
    /// ```
    /// # use cpui::FileDialog;
    /// # let mut opened = Vec::new();
    /// # cpui::doctest::show(move |ui| {
    /// if ui.button("Open…").clicked() {
    ///     ui.show_file_dialog("open", FileDialog::open_files().filter("Text", &["txt", "md"]));
    /// }
    /// if let Some(paths) = ui.file_dialog_result("open") {
    ///     opened.extend_from_slice(paths);
    /// }
    /// # });
    /// ```
    pub fn show_file_dialog(&mut self, key: impl Hash, dialog: FileDialog) {
        self.ctx.file_dialog = Some((dialog_id(key), dialog));
    }

    /// Returns this frame's result of the file dialog opened with `key`.
    ///
    /// Returns the chosen paths (one when saving), an empty slice on cancellation, or `None`
    /// when this frame has no result for `key`.
    ///
    /// # Examples
    ///
    /// ```
    /// # use cpui::FileDialog;
    /// # let mut folder = None;
    /// # cpui::doctest::show(move |ui| {
    /// if ui.button("Choose folder…").clicked() {
    ///     ui.show_file_dialog("folder", FileDialog::open_folder());
    /// }
    /// if let Some([path]) = ui.file_dialog_result("folder") {
    ///     folder = Some(path.clone());
    /// }
    /// # });
    /// ```
    pub fn file_dialog_result(&self, key: impl Hash) -> Option<&[PathBuf]> {
        let (id, paths) = self.ctx.input.file_dialog.as_ref()?;
        (*id == dialog_id(key)).then_some(paths.as_slice())
    }
}

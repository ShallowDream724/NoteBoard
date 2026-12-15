use std::path::{Path, PathBuf};

use std::sync::mpsc;
#[cfg(windows)]
use std::{
    collections::HashMap,
    os::windows::process::CommandExt,
    process::Command,
    sync::{Mutex, OnceLock},
};

use cpui::{FileDialog, FontSpec, Ui};
use noteboard_workspace::font_pack as shared;

use super::layout;

const PICKER: &str = "preferences-font-pack";

#[derive(Clone, Copy)]
enum Status {
    Missing,
    Invalid,
    Ready,
}

fn version_directory() -> PathBuf {
    shared::pack_version_dir(&shared::root(&noteboard_settings::app_data_dir()))
}

fn probe() -> Status {
    let path = version_directory();
    if !path.exists() {
        Status::Missing
    } else if shared::verify_installed_pack(&path).is_ok() {
        Status::Ready
    } else {
        Status::Invalid
    }
}

pub(super) fn specs(name: &str) -> Vec<FontSpec> {
    #[cfg(windows)]
    if let Some(family) = shared::FONT_FILES
        .iter()
        .find(|font| font.family.eq_ignore_ascii_case(name))
    {
        static FONTS: OnceLock<HashMap<&'static str, Vec<FontSpec>>> = OnceLock::new();
        let path = version_directory();
        let fonts = FONTS.get_or_init(|| load_native_faces(&path));
        if let Some(faces) = fonts.get(family.family) {
            let mut configured = faces.clone();
            configured.push(FontSpec::Name(name.to_owned()));
            return configured;
        }
    }
    vec![FontSpec::Name(name.to_owned())]
}

#[cfg(windows)]
fn load_native_faces(root: &Path) -> HashMap<&'static str, Vec<FontSpec>> {
    let mut faces = HashMap::<_, Vec<_>>::new();
    if shared::verify_installed_pack(root).is_err() {
        return faces;
    }
    for font in shared::FONT_FILES {
        let path = root.join("fonts").join(font.name);
        let spec = if path
            .extension()
            .is_some_and(|extension| extension == "woff2")
        {
            match std::fs::read(&path)
                .map_err(|error| error.to_string())
                .and_then(|bytes| shared::unpack_woff2(&bytes))
            {
                // CPUI keeps font bytes for the life of the process. This cache is initialized once.
                Ok(bytes) => FontSpec::Bytes(Box::leak(bytes.into_boxed_slice())),
                Err(_) => continue,
            }
        } else {
            FontSpec::Path(path)
        };
        faces.entry(font.family).or_default().push(spec);
    }
    faces
}

enum Action {
    Probe,
    Download,
    Import(PathBuf),
    Remove,
}

impl Action {
    fn run(self) -> Result<Status, String> {
        if matches!(self, Self::Probe) {
            return Ok(probe());
        }
        #[cfg(windows)]
        {
            static OPERATION: Mutex<()> = Mutex::new(());
            let _guard = OPERATION
                .try_lock()
                .map_err(|_| "另一窗口正在处理字体包".to_owned())?;
            let exe = noteboard_web_surface::companion_executable(None)?;
            let mut command = Command::new(exe);
            command.arg("--native-font-pack");
            match self {
                Self::Download => {
                    command.arg("download");
                }
                Self::Import(path) => {
                    command.arg("import").arg(path);
                }
                Self::Remove => {
                    command.arg("remove");
                }
                Self::Probe => unreachable!(),
            }
            let output = command
                .creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW)
                .output()
                .map_err(|error| error.to_string())?;
            let reply: Result<String, String> = serde_json::from_slice(&output.stdout)
                .map_err(|_| format!("字体包服务未返回结果（{}）", output.status))?;
            return reply
                .map(|state| match state.as_str() {
                    "ready" => Status::Ready,
                    "missing" => Status::Missing,
                    _ => Status::Invalid,
                })
                .map_err(|error| describe_error(&error));
        }
        #[cfg(not(windows))]
        Err("请从 Windows 版管理应用字体包。".into())
    }
}

#[cfg(windows)]
fn describe_error(error: &str) -> String {
    let Some(error) = error.strip_prefix("font_pack_error:") else {
        return error.to_owned();
    };
    let (code, detail) = error.split_once(':').unwrap_or((error, ""));
    let action = match code {
        "download" => "无法下载字体包",
        "invalid_archive" | "archive_size" => "请选择有效的 NoteBoard 字体包 ZIP",
        "missing_file" | "invalid_file" => "字体包未通过完整性校验",
        "remove" => "无法卸载字体包",
        _ => "无法安装字体包",
    };
    if detail.is_empty() {
        action.to_owned()
    } else {
        format!("{action}：{detail}")
    }
}

#[derive(Default)]
pub(super) struct Editor {
    status: Option<Status>,
    pending: Option<mpsc::Receiver<Result<Status, String>>>,
    error: Option<String>,
    selecting: bool,
    confirm_remove: bool,
}

impl Editor {
    pub(super) fn ui(&mut self, ui: &mut Ui<'_>) {
        if let Some(pending) = &self.pending {
            match pending.try_recv() {
                Ok(Ok(status)) => {
                    self.status = Some(status);
                    self.pending = None;
                }
                Ok(Err(error)) => {
                    self.error = Some(error);
                    self.pending = None;
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.error = Some("字体包操作已中断".into());
                    self.pending = None;
                }
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }
        if self.status.is_none() && self.pending.is_none() && self.error.is_none() {
            self.start(ui, Action::Probe);
        }
        layout::section(ui, "应用字体包", |ui| {
            ui.column().w_fill().gap(9).children(|ui| {
                ui.text("JetBrains Mono · Maple Mono Normal NF CN").w_fill();
                match (self.pending.is_some(), self.status) {
                    (true, None) => layout::hint(ui, "正在检测字体包…"),
                    (true, _) => layout::hint(ui, "正在处理字体包…"),
                    (_, Some(Status::Ready)) => {
                        layout::hint(ui, "已安装。重启后可使用这两款代码字体。")
                    }
                    (_, Some(Status::Invalid)) => {
                        layout::hint(ui, "字体包不完整，请重新安装或导入。")
                    }
                    (_, Some(Status::Missing)) => {
                        layout::hint(ui, "尚未安装。可在线安装这两款代码字体，或导入本地字体包。")
                    }
                    (_, None) => {}
                }
                self.actions(ui);
                if let Some(error) = &self.error {
                    let danger = ui.theme().danger;
                    ui.text(error).text_sm().text_color(danger).w_fill();
                }
            });
        });
        if self.selecting
            && let Some(paths) = ui.file_dialog_result(PICKER)
        {
            self.selecting = false;
            if let Some(path) = paths.into_iter().next() {
                self.start(ui, Action::Import(path.to_owned()));
            }
        }
    }

    fn actions(&mut self, ui: &mut Ui<'_>) {
        let pending = self.pending.is_some() || self.selecting;
        ui.row()
            .w_fill()
            .items_center()
            .flex_wrap()
            .gap(6)
            .children(|ui| {
                if self.confirm_remove {
                    if ui
                        .button("确认卸载字体包")
                        .small()
                        .danger()
                        .disabled(pending)
                        .clicked()
                    {
                        self.start(ui, Action::Remove);
                    }
                    if ui.button("保留字体包").small().ghost().clicked() {
                        self.confirm_remove = false;
                    }
                    return;
                }
                if !matches!(self.status, Some(Status::Ready))
                    && ui
                        .button("安装字体包")
                        .small()
                        .outline()
                        .disabled(pending)
                        .clicked()
                {
                    self.start(ui, Action::Download);
                }
                if ui
                    .button("导入 ZIP")
                    .small()
                    .outline()
                    .disabled(pending)
                    .clicked()
                {
                    self.selecting = true;
                    ui.show_file_dialog(
                        PICKER,
                        FileDialog::open_file()
                            .title("导入 NoteBoard 字体包")
                            .filter("字体包 ZIP", &["zip"]),
                    );
                }
                if ui
                    .button("重新检测")
                    .small()
                    .ghost()
                    .disabled(pending)
                    .clicked()
                {
                    self.start(ui, Action::Probe);
                }
                if matches!(self.status, Some(Status::Ready | Status::Invalid))
                    && ui
                        .button("卸载字体包")
                        .small()
                        .ghost()
                        .disabled(pending)
                        .clicked()
                {
                    self.confirm_remove = true;
                }
            });
    }

    fn start(&mut self, ui: &Ui<'_>, action: Action) {
        self.error = None;
        self.confirm_remove = false;
        let (sender, receiver) = mpsc::channel();
        let wake = ui.waker();
        match std::thread::Builder::new()
            .name("NoteBoard font pack".into())
            .spawn(move || {
                if sender.send(action.run()).is_ok() {
                    wake.wake();
                }
            }) {
            Ok(_) => self.pending = Some(receiver),
            Err(error) => self.error = Some(error.to_string()),
        }
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn verified_old_font_pack_exposes_native_jetbrains_and_maple_faces() {
        let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../src/assets");
        let loaded = load_native_faces(&assets);
        let jetbrains = &loaded["JetBrains Mono"];
        assert_eq!(jetbrains.len(), 4);
        assert!(
            jetbrains
                .iter()
                .all(|spec| matches!(spec, FontSpec::Bytes(bytes)
            if bytes.starts_with(&[0, 1, 0, 0]) || bytes.starts_with(b"OTTO")))
        );
        let maple = &loaded["Maple Mono Normal NF CN"];
        assert_eq!(maple.len(), 2);
        assert!(
            maple
                .iter()
                .all(|spec| matches!(spec, FontSpec::Path(path) if path.is_file()))
        );

        let mut configuration = cpui::FontSet::default();
        configuration
            .mono
            .extend(jetbrains.iter().chain(maple).cloned());
        let mut target = cpui::Offscreen::with_fonts(180., 40., 1., &configuration).unwrap();
        let mut context = cpui::Context::new(cpui::Theme::light());
        struct Sample;
        impl cpui::App for Sample {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                ui.text("JetBrains 测试").font(cpui::FontKind::Mono);
            }
        }
        assert!(context.frame(&mut target, &mut Sample).drawn);
    }
}

#[path = "build/file_icons.rs"]
mod file_icons;
#[path = "build/palette.rs"]
mod palette;

fn main() {
    code_languages();
    file_icons::build();
    palette::build();
    #[cfg(windows)]
    windows_resources();
}

fn code_languages() {
    use std::{env, fmt::Write, fs, path::PathBuf};
    const CATALOG: &str = "../../../src/core/codeLanguageCatalog.json";
    println!("cargo:rerun-if-changed={CATALOG}");
    let catalog: serde_json::Map<String, serde_json::Value> =
        serde_json::from_str(include_str!("../../../src/core/codeLanguageCatalog.json")).expect("code languages");
    let mut out = String::from("&[\n");
    for (id, entry) in catalog {
        let label = entry["label"].as_str().expect("language label");
        let aliases: Vec<_> = entry["aliases"].as_array().expect("aliases").iter()
            .map(|v| v.as_str().expect("alias")).collect();
        writeln!(out, "Language {{ id: {id:?}, label: {label:?}, aliases: &{aliases:?} }},").unwrap();
    }
    out.push(']');
    fs::write(PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("code_languages.rs"), out).unwrap();
}

#[cfg(windows)]
fn windows_resources() {
    use tauri_winres::{VersionInfo, WindowsResource};
    const MANIFEST: &str = "../../../package.json";
    const ICON: &str = "../../../src-tauri/icons/icon.ico";
    println!("cargo:rerun-if-changed={MANIFEST}");
    println!("cargo:rerun-if-changed={ICON}");
    let manifest: serde_json::Value = serde_json::from_str(include_str!("../../../package.json")).unwrap();
    let version = manifest["version"].as_str().expect("NoteBoard package version");
    let core = version.split(['-', '+']).next().unwrap();
    let numbers = core.split('.').map(|v| v.parse::<u16>().expect("numeric application version")).collect::<Vec<_>>();
    assert_eq!(numbers.len(), 3, "expected major.minor.patch");
    let quad = ((numbers[0] as u64) << 48) | ((numbers[1] as u64) << 32) | ((numbers[2] as u64) << 16);
    WindowsResource::new()
        .set_icon(ICON)
        .set("ProductName", "NoteBoard")
        .set("FileDescription", "NoteBoard")
        .set("OriginalFilename", "noteboard.exe")
        .set("ProductVersion", version)
        .set("FileVersion", version)
        .set_version_info(VersionInfo::PRODUCTVERSION, quad)
        .set_version_info(VersionInfo::FILEVERSION, quad)
        .compile().expect("compile NoteBoard Windows application resources");
}
